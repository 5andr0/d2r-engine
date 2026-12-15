//! The catalogue caches keep at most the cap (least recently used first out), are
//! released after the idle time, and a later load of a released or evicted key counts as a
//! re-read; the bytes a caller holds stay valid.
use super::*;

fn mesh(fill: u8, n: usize) -> Arc<Vec<RawMesh>> {
    Arc::new(vec![RawMesh { name: "m".into(), vertices: Some(RawVertices { count: 1, stride: 4, bytes: vec![fill; n] }) }])
}
fn reads() -> i64 {
    let c = source_cache_census();
    c.split("re-read ").nth(1).and_then(|r| r.split(' ').next()).and_then(|n| n.parse().ok()).unwrap()
}

#[test]
fn srccache_cap_evicts_least_recently_used_then_idle_release_empties_and_counts_re_reads() {
    // Cache settings, registered catalogues and re-read counters are process-wide.
    // Run only this fixture in a fresh process with its settings in place at startup.
    const CHILD: &str = "D2R_SRCCACHE_TEST_CHILD";
    const DONE: &str = "srccache eviction fixture complete";
    if std::env::var(CHILD).as_deref() != Ok("1") {
        let module = module_path!().split_once("::").unwrap().1;
        let test = format!("{module}::srccache_cap_evicts_least_recently_used_then_idle_release_empties_and_counts_re_reads");
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &test, "--nocapture"])
            .env(CHILD, "1")
            .env("D2R_SRCCACHE_RELEASE", "1")
            .env("D2R_SRCCACHE_IDLE_S", "0")
            .env("D2R_SRCCACHE_CAP_MIB", "1")
            .output()
            .expect("run isolated source cache test");
        let stdout = String::from_utf8_lossy(&output.stdout);
        // libtest also exits successfully when an exact filter matches zero tests.
        assert!(
            output.status.success() && stdout.contains(DONE),
            "{test} exited with {}\n{stdout}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }

    let caches = SourceCaches::registered();
    let t0 = std::time::Instant::now();
    let kib = 300 << 10;
    // Four 300 KiB entries pass the 1 MiB cap; entry a is used again before d arrives, so b and c
    // (least recently used) leave until at most 768 KiB is cached.
    let a = caches.raw.insert(srccache::RAW, "srccache-test/a", mesh(1, kib), kib as i64, t0);
    caches.raw.insert(srccache::RAW, "srccache-test/b", mesh(2, kib), kib as i64, t0);
    caches.raw.insert(srccache::RAW, "srccache-test/c", mesh(3, kib), kib as i64, t0);
    srccache::enforce_cap();
    assert!(caches.raw.get("srccache-test/a").is_some());
    caches.raw.insert(srccache::RAW, "srccache-test/d", mesh(4, kib), kib as i64, t0);
    srccache::enforce_cap();
    let left: Vec<String> = {
        let mut k: Vec<String> = caches.raw.lock().keys().cloned().collect();
        k.sort();
        k
    };
    assert_eq!(left, ["srccache-test/a", "srccache-test/d"]);

    // A re-load of an evicted key is a re-read; a key never cached is not.
    let before = reads();
    caches.raw.insert(srccache::RAW, "srccache-test/b", mesh(2, 16), 16, std::time::Instant::now());
    assert_eq!(reads(), before + 1);
    caches.raw.insert(srccache::RAW, "srccache-test/new", mesh(5, 16), 16, std::time::Instant::now());
    assert_eq!(reads(), before + 1);

    // Idle release (idle time 0) empties every map; the caller's Arc keeps the exact bytes.
    let tex = Arc::new(TextureFile { bytes: vec![1u8; 8192], tag: 0, width: 1, height: 1, levels: vec![], omitted_bc3_opaque: true, bc3_opaque: std::sync::OnceLock::new() });
    caches.textures.insert(srccache::TEXTURES, "srccache-test/tex", tex, 8192, t0);
    assert!(source_cache_idle_tick(false).is_none(), "no release while windows are wanted");
    let line = source_cache_idle_tick(true).expect("a release with idle time 0");
    assert!(line.starts_with("srccache: released"), "{line}");
    assert!(caches.raw.lock().is_empty() && caches.textures.lock().is_empty());
    assert_eq!(a[0].vertices.as_ref().unwrap().bytes, vec![1u8; kib]);
    caches.textures.insert(srccache::TEXTURES, "srccache-test/tex", Arc::new(TextureFile { bytes: vec![], tag: 0, width: 1, height: 1, levels: vec![], omitted_bc3_opaque: true, bc3_opaque: std::sync::OnceLock::new() }), 0, t0);
    assert_eq!(reads(), before + 2);
    drop(caches);
    println!("{DONE}");
}

#[test]
fn source_cache_use_epoch_advances_on_activity() {
    let e0 = source_cache_use_epoch();
    srccache::touch();
    let e1 = source_cache_use_epoch();
    assert!(e1 > e0, "touch must advance use epoch ({e0} -> {e1})");
    srccache::touch();
    assert!(source_cache_use_epoch() > e1);
}
