//! Reads every catalogue file of the installed storage through the
//! [`d2r_assets::casc::CascSource`] facade and writes one line per file, sorted by path:
//! `sha256 size content-key available md5-matches path` (or `ERROR <message> path`), after a `# entries N` line.
//! The facade is the same before and after the switch to casc-reader, so the lines of two builds compare the old and
//! the new reader byte for byte (`diff`). The first five columns follow casc-reader's reference format.
//!
//! Usage: `casc_hash_list <out file> [threads] [path prefix ...]` (game folder `D2R_GAME` as for the client).
//! Prints the catalogue time, the read time and the throughput.
use sha2::{Digest, Sha256};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().expect("usage: casc_hash_list <out file> [threads] [prefix ...]");
    let threads: usize = args.next().and_then(|v| v.parse().ok()).unwrap_or(8).max(1);
    let prefixes: Vec<String> = args.map(|p| p.replace('\\', "/").to_ascii_lowercase()).collect();
    let game = d2r_assets::casc::CascSource::locate_game();
    let t = std::time::Instant::now();
    let mut casc = d2r_assets::casc::CascSource::open_media(&game).expect("open the installed storage");
    let open_s = t.elapsed().as_secs_f64();
    let t = std::time::Instant::now();
    let list = casc.list().expect("catalogue");
    let list_s = t.elapsed().as_secs_f64();
    let total = list.len();
    let entries: Vec<_> =
        list.into_iter().filter(|e| prefixes.is_empty() || prefixes.iter().any(|p| e.path.starts_with(p.as_str()))).collect();
    eprintln!("HASHLIST open {open_s:.3} s, catalogue {total} entries in {list_s:.3} s, {} selected", entries.len());
    let lines = Mutex::new(Vec::with_capacity(entries.len()));
    let next = AtomicUsize::new(0);
    let bytes = AtomicU64::new(0);
    let errors = AtomicU64::new(0);
    let t = std::time::Instant::now();
    std::thread::scope(|s| {
        for _ in 0..threads {
            let mut own = casc.share();
            let (entries, lines, next, bytes, errors) = (&entries, &lines, &next, &bytes, &errors);
            s.spawn(move || {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(e) = entries.get(i) else { break };
                    let line = match own.read_raw(&e.path) {
                        Ok(b) => {
                            bytes.fetch_add(b.len() as u64, Ordering::Relaxed);
                            let md5: [u8; 16] = md5::Md5::digest(&b).into();
                            format!(
                                "{} {} {} {} {} {}",
                                hex(&Sha256::digest(&b)),
                                b.len(),
                                hex(&e.ckey),
                                u8::from(e.available),
                                u8::from(md5 == e.ckey),
                                e.path
                            )
                        }
                        Err(err) => {
                            errors.fetch_add(1, Ordering::Relaxed);
                            format!("ERROR {} {} {} {}", e.size, u8::from(e.available), err.0.replace(['\n', ' '], "_"), e.path)
                        }
                    };
                    lines.lock().unwrap().push((e.path.clone(), line));
                }
            });
        }
    });
    let read_s = t.elapsed().as_secs_f64();
    let mut lines = lines.into_inner().unwrap();
    lines.sort();
    let mut text = format!("# entries {total}\n");
    for (_, l) in &lines {
        text.push_str(l);
        text.push('\n');
    }
    std::fs::write(&out, text).expect("write the list");
    let mib = bytes.into_inner() as f64 / 1048576.0;
    eprintln!(
        "HASHLIST read {} files ({} errors) {mib:.1} MiB in {read_s:.3} s = {:.0} MiB/s with {threads} threads -> {out}",
        lines.len(),
        errors.into_inner(),
        mib / read_s
    );
}
