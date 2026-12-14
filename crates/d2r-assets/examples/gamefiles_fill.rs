//! engine-hygiene 2026-12-10: fills the GameFiles disk mirror (`<cache>/game/data/...`) with the complete installed
//! catalogue, so an offline run (`D2R_GAME_FILES_OFFLINE=1`) sees the same files as an online run.
//!
//! Offline, the mirror's `manifest.tsv` is the whole catalogue ([`d2r_assets::gamefiles::init`]): a file the mirror
//! does not list is absent ("OFFLINE MISSING"). The mirror used to grow only as runs in mirror mode read files
//! (`D2R_GAME_FILES_MIRROR=1`, off by default since the direct in-memory reads), so it held what those earlier runs
//! happened to read. This tool extracts every available catalogue path through the CASC reader (casc-reader)
//! ([`d2r_assets::gamefiles::GameFiles::ensure`]: size and content-key checked, a stale entry is extracted again),
//! then rewrites `manifest.tsv` as exactly the current catalogue (one row per path, sorted): the offline catalogue
//! then equals the online one. Game files stay in the cache folder (outside any repository).
//!
//! Usage: `D2R_GAME_FILES=<cache dir> cargo run --release -p d2r-assets --example gamefiles_fill [-- <prefix> ...]`
//! - no prefix: every catalogue path, then the manifest is rewritten;
//! - prefixes (lower case, `data/...`): only the paths that start with one of them; the manifest is appended to as
//!   by any mirror-mode read and not rewritten.
//!
//! `GAMEFILES_FILL_THREADS`: extraction threads (default: the available parallelism, at most 8).
//! Exit code: 0 when every selected path is in the mirror, 1 when some failed (listed), 2 on a setup error.
use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use d2r_assets::gamefiles;

fn main() {
    // Before any thread starts: mirror mode, as for `D2R_GAME_FILES_MIRROR=1` (no legacy-path warning per file).
    unsafe { std::env::set_var(gamefiles::MIRROR_ENV, "1") };
    if gamefiles::offline() {
        eprintln!("gamefiles_fill: D2R_GAME_FILES_OFFLINE is set; the fill reads the installed storage");
        std::process::exit(2);
    }
    let gf = match gamefiles::init_from_env() {
        Ok(Some(g)) => g,
        Ok(None) => {
            eprintln!("gamefiles_fill: set {} to the cache folder", gamefiles::ENV);
            std::process::exit(2);
        }
        Err(e) => {
            eprintln!("gamefiles_fill: {e}");
            std::process::exit(2);
        }
    };
    let prefixes: Vec<String> = std::env::args().skip(1).map(|p| p.replace('\\', "/").to_ascii_lowercase()).collect();
    let catalogue = gf.paths().count();
    let mut paths: Vec<&str> = gf.paths().filter(|p| prefixes.is_empty() || prefixes.iter().any(|x| p.starts_with(x.as_str()))).collect();
    paths.sort_unstable();
    let threads = std::env::var("GAMEFILES_FILL_THREADS")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get()).min(8))
        .max(1);
    eprintln!("gamefiles_fill: mirror {}; catalogue {catalogue} paths, {} selected, {threads} threads", gf.mirror().display(), paths.len());

    let t = std::time::Instant::now();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let failed = Mutex::new(Vec::<String>::new());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(p) = paths.get(i) else { break };
                if gf.ensure(p).is_none() {
                    failed.lock().unwrap().push((*p).to_owned());
                }
                let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                if d % 5000 == 0 {
                    let st = gf.stats();
                    eprintln!("gamefiles_fill: {d}/{} ({} extracted, {:.1} GB, {:.0} s)", paths.len(), st.extracted, st.extracted_bytes as f64 / 1e9, t.elapsed().as_secs_f64());
                }
            });
        }
    });
    let mut failed = failed.into_inner().unwrap();
    failed.sort_unstable();
    let st = gf.stats();
    eprintln!(
        "gamefiles_fill: {} selected: {} already listed, {} extracted ({:.2} GB), {} stale re-extracted, {} failed, {:.0} s",
        paths.len(),
        st.hits,
        st.extracted,
        st.extracted_bytes as f64 / 1e9,
        st.stale,
        failed.len(),
        t.elapsed().as_secs_f64()
    );
    for f in failed.iter().take(100) {
        eprintln!("gamefiles_fill: FAILED {f}");
    }

    if prefixes.is_empty() {
        // The offline catalogue = the installed catalogue: one row per path in the mirror, with its current key.
        let bad: HashSet<&str> = failed.iter().map(String::as_str).collect();
        let mut text = String::new();
        let mut rows = 0usize;
        for p in &paths {
            if bad.contains(p) {
                continue;
            }
            if let Some(k) = gf.content_key(p) {
                text.push_str(p);
                text.push('\t');
                text.push_str(&k);
                text.push('\n');
                rows += 1;
            }
        }
        let manifest = gf.mirror().join("manifest.tsv");
        let tmp = gf.mirror().join("manifest.tsv.fill~");
        if let Err(e) = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &manifest)) {
            eprintln!("gamefiles_fill: {}: {e}", manifest.display());
            std::process::exit(2);
        }
        eprintln!("gamefiles_fill: {} rewritten: {rows} rows", manifest.display());
    }
    std::process::exit(if failed.is_empty() { 0 } else { 1 });
}
