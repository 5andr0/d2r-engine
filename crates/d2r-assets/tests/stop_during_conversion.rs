//! exit (root 21:43): the viewer leaving during a background conversion (castbg).
//!
//! An exit requested while a preparer converts ends the conversion within a bounded time, and
//! nothing usable is left: no published entry, no temporary folder. Its own test binary, because
//! the stop request (`d2r_assets::stop`) is process-wide and never cleared.

use d2r_assets::prepared::{Cache, ExtractedRoots, Inputs, Mode, Outputs, Preparer};
use std::path::Path;
use std::time::{Duration, Instant};

/// A conversion of ITEMS items of STEP each (50 s in all), checking the stop request per item like
/// the cast entry's programs and simulation frames (cast / packaging).
struct Slow;
const ITEMS: usize = 10_000;
const STEP: Duration = Duration::from_millis(5);

impl Preparer for Slow {
    fn kind(&self) -> String {
        "test-slow".into()
    }
    fn version(&self) -> u32 {
        1
    }
    fn prepare(&self, input: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
        let a = input.game("data/a.txt")?;
        for i in 0..ITEMS {
            input.stopped()?;
            input.progress(i, ITEMS, "item");
            if i % 20 == 0 {
                // Streamed outputs land in the temporary folder at once, like the packs.
                out.put_streamed(&format!("part{i:05}"), a.to_vec())?;
            }
            std::thread::sleep(STEP);
        }
        out.put("done", b"1".to_vec())
    }
}

fn names(dir: &Path, found: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        found.push(e.file_name().to_string_lossy().into_owned());
        if e.path().is_dir() {
            names(&e.path(), found);
        }
    }
}

#[test]
fn exit_during_conversion_returns_bounded_and_leaves_no_entry() {
    let root = std::env::temp_dir().join(format!("exit-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let game = root.join("game");
    std::fs::create_dir_all(game.join("data")).unwrap();
    std::fs::write(game.join("data/a.txt"), b"abc").unwrap();
    let cache_dir = root.join("cache");

    let (g, c) = (game.clone(), cache_dir.clone());
    let job = std::thread::spawn(move || Cache::open(&c, Mode::On).unwrap().ensure(&Slow, &ExtractedRoots(vec![g])).map(|_| ()));

    // The conversion is running and has streamed parts into its temporary folder.
    let t = Instant::now();
    let mut seen_tmp = false;
    while t.elapsed() < Duration::from_secs(20) && !seen_tmp {
        std::thread::sleep(Duration::from_millis(50));
        let mut n = Vec::new();
        names(&cache_dir, &mut n);
        seen_tmp = n.iter().any(|n| n.starts_with(".tmp-")) && n.iter().any(|n| n.starts_with("part"));
    }
    assert!(seen_tmp, "the conversion streams into its temporary folder before the stop");
    assert!(!job.is_finished(), "the conversion is still running when the exit is requested");

    // The viewer leaves (main.rs exit_stop).
    d2r_assets::stop::request();
    let asked = Instant::now();
    let r = job.join().unwrap();
    let took = asked.elapsed();
    assert!(took < Duration::from_secs(2), "the conversion ends within 2 s of the request (took {took:?}; the whole conversion is 50 s)");
    let e = r.expect_err("a stopped conversion is an error, not an entry");
    assert!(e.0.contains(d2r_assets::stop::STOPPED) && e.0.contains("not published"), "{}", e.0);

    // Nothing usable is left: the next start finds no entry and no temporary folder.
    let mut n = Vec::new();
    names(&cache_dir, &mut n);
    assert!(!n.iter().any(|n| n.starts_with(".tmp-") || n.starts_with("part") || n == "done"), "no temporary folder or output left: {n:?}");
    let next = Cache::open(&cache_dir, Mode::On).unwrap();
    assert!(next.cached(&Slow, &ExtractedRoots(vec![game])).unwrap().is_none(), "the next start converts again");
    let _ = std::fs::remove_dir_all(&root);
}
