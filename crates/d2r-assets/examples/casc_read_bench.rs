//! loadperf Report 90 (CPU only): read installed game files whose lower-case path contains every pattern and
//! report the decode throughput. Usage: `casc_read_bench <threads> <max MiB> <pattern> [<pattern> ...]`
//! (D2R_GAME_FILES as for the client). casc-reader-switch: the reader is casc-reader;
//! D2R_CASC_VERIFY=1, D2R_CASC_HANDLES=<n> and D2R_CASC_CONTEXT=metadata|full|never select the casc-reader options; D2R_BLTE_FAST and D2R_BLTE_ZLIBRS are gone.
fn main() {
    let mut args = std::env::args().skip(1);
    let threads: usize = args.next().and_then(|v| v.parse().ok()).unwrap_or(1);
    let max_mib: u64 = args.next().and_then(|v| v.parse().ok()).unwrap_or(400);
    let pats: Vec<String> = args.map(|p| p.to_ascii_lowercase()).collect();
    let gf = d2r_assets::gamefiles::require();
    let mut paths: Vec<String> = gf.paths().filter(|p| { let l = p.to_ascii_lowercase(); pats.iter().all(|q| l.contains(q.as_str())) }).map(|p| p.to_string()).collect();
    paths.sort();
    // warm-up: storage open (the first read waits for it); not timed
    let _ = paths.first().map(|p| gf.read(p));
    let t = std::time::Instant::now();
    let next = std::sync::atomic::AtomicUsize::new(1);
    let bytes = std::sync::atomic::AtomicU64::new(0);
    let files = std::sync::atomic::AtomicU64::new(0);
    let fails = std::sync::atomic::AtomicU64::new(0);
    std::thread::scope(|s| {
        for _ in 0..threads.max(1) {
            s.spawn(|| loop {
                if bytes.load(std::sync::atomic::Ordering::Relaxed) >= max_mib << 20 { break; }
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(p) = paths.get(i) else { break };
                match gf.read(p) {
                    Ok(b) => { bytes.fetch_add(b.len() as u64, std::sync::atomic::Ordering::Relaxed); files.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
                    Err(_) => { fails.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
                }
            });
        }
    });
    let s = t.elapsed().as_secs_f64();
    let mib = bytes.into_inner() as f64 / 1048576.;
    println!("CASCBENCH threads {threads} files {} fails {} {mib:.1} MiB in {:.3} s = {:.0} MiB/s (of {} matches)", files.into_inner(), fails.into_inner(), s, mib / s, paths.len());
}
