//! Value-equality of the Rust PieceGenerator port against the C++ reference.
//!
//! The tables come from the installed game files (`D2R_GAME_FILES`); the retained pieces and oracle are read at
//! runtime from the main checkout (`D2R_WINDOW_FIXTURE_ROOT`, default three levels above the crate manifest) by the ignored
//! checks. Nothing derived from game data is committed.

use d2r_map::generation::layout::{generate_piece, python_json_sha256, LayoutTables};
use d2r_map::generation::piece::{select_piece, stable_seed, validate_ports, LAND_MAX_ATTEMPTS};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

fn tables() -> Arc<LayoutTables> {
    static T: OnceLock<Arc<LayoutTables>> = OnceLock::new();
    T.get_or_init(|| {
        d2r_assets::gamefiles::require();
        let t0 = Instant::now();
        let mut folder = d2r_map::generation::assembly::Roots::layout(&root()).expect("installed game roots");
        let t = LayoutTables::load(&mut folder).expect("load original tables");
        println!("tables loaded in {:?} from {} original files", t0.elapsed(), t.sources.len());
        Arc::new(t)
    })
    .clone()
}

fn read_json(p: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).expect("json")
}

#[test]
#[ignore = "reads the retained region-5 world capture outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn chunks_value_and_sha_equal() {
    let t = tables();
    let dir = root().join("artifacts/blood-moor-endless151/pipeline17/source-world/pieces");
    assert!(dir.join("chunk-0.json").exists(), "missing private input: chunks absent at {}", dir.display());
    for i in 0..5 {
        let a = read_json(&dir.join(format!("chunk-{i}.json")));
        let seed = a["layoutSeed"].as_u64().unwrap() as u32;
        let t0 = Instant::now();
        let layout = generate_piece(&t, seed, false).unwrap_or_else(|e| panic!("chunk {i} seed {seed}: {e}"));
        let dt = t0.elapsed();
        let v = layout.to_value();
        assert_eq!(v, a["layout"], "chunk {i} layout value");
        assert_eq!(python_json_sha256(&v), a["layoutSHA256"].as_str().unwrap(), "chunk {i} layoutSHA256");
        assert_eq!(python_json_sha256(&a["layout"]), a["layoutSHA256"].as_str().unwrap(), "hash of oracle value");
        validate_ports(&layout).expect("ports");
        println!("chunk {i}: seed {seed} equal (value + layoutSHA256) in {dt:?}");
    }
}

#[test]
#[ignore = "reads the retained region-5 world capture outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn stable_seed_reproduces_chunk_selection() {
    let t = tables();
    let dir = root().join("artifacts/blood-moor-endless151/pipeline17/source-world/pieces");
    assert!(dir.join("chunk-0.json").exists(), "missing private input: chunks absent at {}", dir.display());
    for i in 0..5i64 {
        let a = read_json(&dir.join(format!("chunk-{i}.json")));
        let world = a["worldSeed"].as_u64().unwrap();
        assert_eq!(world, 151);
        let t0 = Instant::now();
        let s = select_piece(&t, world, i, LAND_MAX_ATTEMPTS, false).expect("selection");
        assert_eq!(s.layout_seed as u64, a["layoutSeed"].as_u64().unwrap(), "chunk {i} layoutSeed");
        assert_eq!(s.attempt as u64, a["selectionAttempt"].as_u64().unwrap_or(0), "chunk {i} attempt");
        let rejected: Vec<u64> = a["rejectedCandidates"]
            .as_array()
            .map(|r| r.iter().map(|x| x["seed"].as_u64().unwrap()).collect())
            .unwrap_or_default();
        assert_eq!(s.rejected.iter().map(|r| r.0 as u64).collect::<Vec<_>>(), rejected, "chunk {i} rejected");
        assert_eq!(stable_seed(world, i, s.attempt), s.layout_seed);
        println!(
            "chunk {i}: stable seed {} attempt {} rejected {:?} in {:?}",
            s.layout_seed,
            s.attempt,
            s.rejected.iter().map(|r| (r.0, r.1.to_string())).collect::<Vec<_>>(),
            t0.elapsed()
        );
    }
}

/// Oracle directories: `S/endless908/oracle` and each subdirectory with an `index.json`
/// (`p-<seed>.json` = PieceGenerator.exe stdout, `index.json.failures` = aborts).
fn oracle_dirs() -> Vec<PathBuf> {
    let base = root().join("S/endless908/oracle");
    let mut dirs = Vec::new();
    if base.join("index.json").exists() {
        dirs.push(base.clone());
    }
    if let Ok(rd) = std::fs::read_dir(&base) {
        let mut subs: Vec<PathBuf> = rd.map(|e| e.unwrap().path()).filter(|p| p.join("index.json").exists()).collect();
        subs.sort();
        dirs.extend(subs);
    }
    dirs
}

#[test]
#[ignore = "reads the private endless oracle outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn oracle_successes_and_aborts() {
    let t = tables();
    let dirs = oracle_dirs();
    assert!(!(dirs.is_empty()), "missing private input: oracle absent under {}", root().join("S/endless908/oracle").display());
    let (mut equal, mut successes, mut aborts, mut failures) = (0usize, 0usize, 0usize, 0usize);
    let mut total_time = std::time::Duration::ZERO;
    let mut max_time = std::time::Duration::ZERO;
    let mut mismatches = Vec::new();
    let mut causes = std::collections::BTreeMap::<String, usize>::new();
    for dir in &dirs {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| {
                let n = p.file_name().unwrap().to_string_lossy();
                n.starts_with("p-") && n.ends_with(".json")
            })
            .collect();
        entries.sort();
        for p in &entries {
            successes += 1;
            let expected = read_json(p);
            let seed = expected["seed"].as_u64().unwrap() as u32;
            let t0 = Instant::now();
            let got = generate_piece(&t, seed, false);
            let dt = t0.elapsed();
            total_time += dt;
            max_time = max_time.max(dt);
            match got {
                Ok(l) if l.to_value() == expected => equal += 1,
                Ok(_) => mismatches.push(format!("{seed}: value differs")),
                Err(e) => mismatches.push(format!("{seed}: Rust Err {e}, C++ success")),
            }
        }
        let index = read_json(&dir.join("index.json"));
        for f in index["failures"].as_array().unwrap() {
            failures += 1;
            let seed = f["seed"].as_u64().unwrap() as u32;
            let t0 = Instant::now();
            let got = generate_piece(&t, seed, false);
            let dt = t0.elapsed();
            total_time += dt;
            max_time = max_time.max(dt);
            match got {
                Err(e) => {
                    aborts += 1;
                    *causes.entry(e.to_string()).or_default() += 1;
                }
                Ok(_) => mismatches.push(format!("{seed}: Rust Ok, C++ abort")),
            }
        }
    }
    let n = successes + failures;
    println!(
        "oracle ({} dirs): {equal}/{successes} successes equal, {aborts}/{failures} aborts matched, mean {:?}, max {:?} per piece",
        dirs.len(),
        total_time / n.max(1) as u32,
        max_time
    );
    for (c, k) in &causes {
        println!("  abort cause x{k}: {c}");
    }
    for m in mismatches.iter().take(20) {
        println!("  MISMATCH {m}");
    }
    assert!(mismatches.is_empty(), "{} oracle mismatches", mismatches.len());
}

#[test]
#[ignore = "reads the private endless oracle outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn preset_rooms_variant_matches_piece_seed_reference() {
    let t = tables();
    let dir = root().join("S/endless908/oracle");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|d| {
            d.map(|e| e.unwrap().path())
                .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("seeds-"))
                .collect()
        })
        .unwrap_or_default();
    assert!(!(files.is_empty()), "missing private input: no PieceSeeds oracle files (seeds-<seed>.json) in {}", dir.display());
    files.sort();
    for p in &files {
        let expected = read_json(p);
        let seed = expected["seed"].as_u64().unwrap() as u32;
        let l = generate_piece(&t, seed, true).expect("PieceSeeds success seed");
        assert_eq!(l.to_value(), expected, "PieceSeeds seed {seed}");
        let plain = generate_piece(&t, seed, false).unwrap().to_value();
        assert!(plain.get("presetRooms").is_none());
    }
    println!("PieceSeeds: {} seeds equal", files.len());
}

#[test]
fn python_json_dumps_matches_python_format() {
    use d2r_map::generation::layout::python_json_dumps;
    let v: Value = serde_json::json!({"b": [1, -2, true, null], "a": "x\"\\\n\u{e9}\u{1F600}", "c": {"z": 1, "y": 2.5}});
    assert_eq!(
        python_json_dumps(&v),
        r#"{"a": "x\"\\\n\u00e9\ud83d\ude00", "b": [1, -2, true, null], "c": {"y": 2.5, "z": 1}}"#
    );
}
