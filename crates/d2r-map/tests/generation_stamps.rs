//! 908 step S (terrain stamps) vs from_window_sources region-5 `terrain/stamps-X-Z.bin`.
//! Input is the Rust upstream: layout generator (`world::select_piece`) and assembly
//! (`world::assemble_piece`) for pieces 0..4. Reads original/derived data from the main
//! repo at run time; skips if absent.
use d2r_map::generation::assembly::{DefinitionReader, InstalledCatalog, PresetFiles, Roots};
use d2r_map::generation::layout::LayoutTables;
use d2r_map::generation::stamps::*;
use d2r_map::generation::world::{AssemblyShared, WorldConfig, assemble_piece, select_piece};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}
fn read(p: PathBuf) -> Value {
    serde_json::from_slice(&std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap()
}
fn region() -> PathBuf {
    root().join("artifacts/blood-moor-endless151/pipeline17/region-5")
}
fn anchor() -> [f32; 3] {
    let p = root().join("artifacts/developer-update43/bank45/shore27/anchor-proof.json");
    anchor_from_proof_json(&std::fs::read(p).unwrap()).unwrap()
}

/// Every window of the receipt: matrices, used stamps, tile counts and bytes.
fn check_region(set: &StampSet, label: &str) {
    let d = region();
    let receipt = read(d.join("terrain/stamp-windows.json"));
    let want = receipt["stamps"].as_array().unwrap();
    assert_eq!(set.stamps.len(), want.len(), "{label}: stamp count");
    for (k, (s, w)) in set.stamps.iter().zip(want).enumerate() {
        assert_eq!(s.entity, w["entity"].as_str().unwrap(), "{label}: stamp {k} entity");
        assert_eq!(&s.placement, &w["instance"], "{label}: stamp {k} placement");
        let ww: Vec<u32> =
            w["world"].as_array().unwrap().iter().map(|v| (v.as_f64().unwrap() as f32).to_bits()).collect();
        let sw: Vec<u32> = s.world.iter().map(|v| v.to_bits()).collect();
        assert_eq!(sw, ww, "{label}: stamp {k} world matrix bits");
        assert_eq!(s.handles, [3 * k as u32, 3 * k as u32 + 1, 3 * k as u32 + 2]);
    }
    let mut times = Vec::new();
    let mut stamped = 0;
    let windows = receipt["windows"].as_array().unwrap();
    for w in windows {
        let key = [w["offset"][0].as_i64().unwrap(), w["offset"][1].as_i64().unwrap()];
        let abs = set.absolute_origin(key);
        assert_eq!(
            [abs[0] as i64, abs[1] as i64],
            [w["absoluteOrigin"][0].as_i64().unwrap(), w["absoluteOrigin"][1].as_i64().unwrap()]
        );
        let t = Instant::now();
        let got = set.window_records(key);
        times.push(t.elapsed().as_secs_f64() * 1e3);
        let want = std::fs::read(d.join(w["file"].as_str().unwrap())).unwrap();
        assert_eq!(got.len(), WINDOW_BYTES);
        if got != want {
            let first = got.iter().zip(&want).position(|(a, b)| a != b).unwrap();
            panic!("{label}: window {key:?} differs at byte {first} (tile {}, offset {})", first / 240, first % 240);
        }
        let tiles = tile_counts(&got).iter().filter(|&&c| c > 0).count();
        assert_eq!(tiles as u64, w["stampTiles"].as_u64().unwrap());
        let used: Vec<u64> = used_ranks(&got).into_iter().map(u64::from).collect();
        let want_used: Vec<u64> = w["usedStamps"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
        assert_eq!(used, want_used, "{label}: window {key:?} used stamps");
        stamped += tiles;
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let total: f64 = times.iter().sum();
    eprintln!(
        "{label}: {} stamps (world bits equal), {} windows byte-equal, {stamped} stamped cache tiles; window ms median {:.3} max {:.3} total {:.1}",
        set.stamps.len(),
        windows.len(),
        times[times.len() / 2],
        times[times.len() - 1],
        total
    );
    assert_eq!(stamped as u64, receipt["summary"]["stampedCacheTiles"].as_u64().unwrap());
}

#[test]
#[ignore = "reads the retained region-5 world capture outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn region5_assembly_json_windows_byte_equal() {
    // The from_window_sources stamp windows were made with the forward visit order.
    d2r_map::generation::stamp_order::pin_forward();
    let p = region().join("assembly.json");
    assert!(p.exists(), "missing private input: {} absent", p.display());
    let a = read(p);
    let t = Instant::now();
    let set = StampSet::from_assemblies(&[&a], ORIGIN_TILE, anchor(), 0).unwrap();
    eprintln!("prepared {} stamps from region assembly.json in {:?}", set.stamps.len(), t.elapsed());
    check_region(&set, "region assembly.json");
}

#[test]
#[ignore = "reads the retained region-5 world capture outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn rust_upstream_pieces_windows_byte_equal() {
    // The from_window_sources stamp windows were made with the forward visit order.
    d2r_map::generation::stamp_order::pin_forward();
    let r = root();
    d2r_assets::gamefiles::require();
    assert!(region().join("terrain/stamp-windows.json").exists(), "missing private input: pipeline17 region-5 absent");
    let t = Instant::now();
    let tables = LayoutTables::load(&mut Roots::layout(&r).unwrap()).unwrap();
    let shared = Arc::new(AssemblyShared {
        catalog: InstalledCatalog::from_paths(d2r_assets::gamefiles::require().paths().map(str::to_owned)),
        presets: PresetFiles::from_lvlprest_txt(
            &String::from_utf8(d2r_assets::gamefiles::require().read_io("data/global/excel/lvlprest.txt").unwrap()).unwrap(),
        )
        .unwrap(),
    });
    let mut roots = Roots::from_window_sources(&r).unwrap();
    let mut reader = DefinitionReader::new(&mut roots);
    eprintln!("inputs loaded in {:?}", t.elapsed());
    let cfg = WorldConfig::default();
    let mut pieces = Vec::new();
    for i in 0..5i64 {
        let mut rec = select_piece(&tables, &cfg, i).unwrap();
        let chunk =
            read(r.join(format!("artifacts/blood-moor-endless151/pipeline17/source-world/pieces/chunk-{i}.json")));
        assert_eq!(Some(rec.layout_sha256.as_str()), chunk["layoutSHA256"].as_str(), "piece {i} layout identity");
        assemble_piece(&mut rec, &shared, &mut reader).unwrap();
        eprintln!("piece {i}: layout {:?}, assembly {:?}", rec.layout_time, rec.assembly_time);
        pieces.push(rec.assembly.unwrap());
    }
    let refs: Vec<&d2r_map::generation::assembled::AssembledPiece> = pieces.iter().map(|p| &**p).collect();
    let t = Instant::now();
    let set = StampSet::from_pieces(&refs, ORIGIN_TILE, anchor(), 0).unwrap();
    eprintln!("prepared {} stamps from Rust pieces 0..4 in {:?}", set.stamps.len(), t.elapsed());
    check_region(&set, "Rust upstream pieces 0..4");

    // Per-piece sets (endless use): a window only sees its own piece's stamps here, so
    // only check determinism, block size and the two-per-tile limit, including negative X.
    let one = StampSet::from_pieces(&refs[2..3], ORIGIN_TILE, anchor(), 0).unwrap();
    let shared_set = Arc::new(one);
    let handles: Vec<_> = [[-16i64, 0], [128, 16], [144, 32]]
        .into_iter()
        .map(|k| {
            let s = Arc::clone(&shared_set);
            std::thread::spawn(move || (k, s.window_records(k)))
        })
        .collect();
    for h in handles {
        let (k, block) = h.join().unwrap();
        assert_eq!(block, shared_set.window_records(k), "window {k:?} deterministic across threads");
        assert!(tile_counts(&block).iter().all(|&c| c <= MAX_PER_TILE));
    }
}

/// Emulator reference cases (synthetic stamps: isolated snap bits, negative
/// scales, tilted orientations, presets with the anchor, saturated tiles, negative
/// window keys and negative absolute origins). Produced by a local harness outside git.
#[test]
#[ignore = "reads the private emulator reference cases outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn reference_fixture_cases() {
    // The from_window_sources stamp windows were made with the forward visit order.
    d2r_map::generation::stamp_order::pin_forward();
    let dir = root().join("S/endless908/stamps-private/emu-cases");
    assert!(dir.exists(), "missing private input: {} absent", dir.display());
    let mut cases = 0;
    let mut windows = 0;
    for seed in 1.. {
        let p = dir.join(format!("case{seed}.json"));
        if !p.exists() {
            break;
        }
        let doc = read(p);
        let origin = [doc["originTile"][0].as_i64().unwrap(), doc["originTile"][1].as_i64().unwrap()];
        let set = StampSet::from_assemblies(&[&doc["assembly"]], origin, anchor(), 0).unwrap();
        let worlds = doc["worlds"].as_array().unwrap();
        assert_eq!(set.stamps.len(), worlds.len());
        for (k, (s, w)) in set.stamps.iter().zip(worlds).enumerate() {
            let ww: Vec<u32> = w.as_array().unwrap().iter().map(|v| (v.as_f64().unwrap() as f32).to_bits()).collect();
            let sw: Vec<u32> = s.world.iter().map(|v| v.to_bits()).collect();
            assert_eq!(sw, ww, "case {seed} stamp {k} world bits");
        }
        for w in doc["windows"].as_array().unwrap() {
            let key = [w["key"][0].as_i64().unwrap(), w["key"][1].as_i64().unwrap()];
            let want = std::fs::read(dir.join(w["file"].as_str().unwrap())).unwrap();
            let got = set.window_records(key);
            if got != want {
                let first = got.iter().zip(&want).position(|(a, b)| a != b).unwrap();
                panic!(
                    "case {seed} window {key:?} differs at byte {first} (tile {}, offset {})",
                    first / 240,
                    first % 240
                );
            }
            windows += 1;
        }
        cases += 1;
    }
    eprintln!("private emulator cases: {cases} cases, {windows} windows byte-equal");
}
