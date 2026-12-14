//! 908 step G ground surface vs from_window_sources region-5 `terrain/ground-surface.bin`.
//! 1. The region assembly through the port must be byte-equal to the oracle file.
//! 2. Each piece 0..4 (Rust assembly -> PieceRecord -> piece_ground) must equal
//!    the oracle triangles restricted to that piece (region receipts whose
//!    placement belongs to the piece; physics ranges first, then terrain).
//! Reads original/derived data from the main repo at run time; skips if absent.
use d2r_map::generation::assembly::*;
use d2r_map::generation::ground::*;
use d2r_map::generation::world::PieceRecord;
use serde_json::Value;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}
fn read(p: PathBuf) -> Value {
    serde_json::from_slice(&std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap()
}
/// from_window_sources extraction roots, then the full extraction (models imported by
/// earlier fixtures land13/land14/region-4 whose source trees are not retained).
fn roots(r: &std::path::Path) -> Roots {
    d2r_assets::gamefiles::require();
    let mut x = Roots::from_window_sources(r).unwrap();
    x.0.push(d2r_assets::source::ExtractedFolder::new(PathBuf::new()).unwrap());
    x
}
fn piece_of(kind: ReceiptKind, prov: &Value) -> i64 {
    match kind {
        ReceiptKind::RoomGround => prov[0].as_i64().unwrap().div_euclid(8),
        _ => match prov["kind"].as_str().unwrap() {
            "preset" => prov["cell"][0].as_i64().unwrap().div_euclid(8),
            _ => (prov["room"][0].as_i64().unwrap() - 1024).div_euclid(64),
        },
    }
}
fn bits(t: &[[f32; 3]; 3]) -> [u32; 9] {
    std::array::from_fn(|i| t[i / 3][i % 3].to_bits())
}

#[test]
#[ignore = "reads the retained region-5 world capture outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn ground_surface_matches_region5() {
    let r = root();
    let e = r.join("artifacts/blood-moor-endless151");
    let reg = e.join("pipeline17/region-5");
    let oracle = reg.join("terrain/ground-surface.bin");
    assert!(oracle.exists(), "missing private input: {} absent", oracle.display());
    let want_raw = std::fs::read(&oracle).unwrap();
    let (want, want_phys) = parse_bytes(&want_raw).unwrap();
    let shared = GroundShared::load(&r).unwrap();
    let mut src = roots(&r);

    // 1. Whole region assembly.
    let region = read(reg.join("assembly.json"));
    let t = Instant::now();
    let got = ground_surface(&region, &shared, &mut src).unwrap();
    eprintln!(
        "region: {} triangles ({} physics, {} unsupported fixtures) in {:?} (cold caches)",
        got.triangles.len(),
        got.physics_triangles,
        got.unsupported_fixtures,
        t.elapsed()
    );
    let t = Instant::now();
    let again = ground_surface(&region, &shared, &mut src).unwrap();
    eprintln!("region warm rerun in {:?}", t.elapsed());
    assert_eq!(again.to_bytes(), got.to_bytes(), "warm rerun deterministic");
    let mut diff = 0usize;
    for (k, (g, w)) in got.triangles.iter().zip(&want).enumerate() {
        if bits(g) != bits(w) {
            if diff < 8 {
                let rc = got.receipts.iter().find(|x| (x.first..x.first + x.count).contains(&k));
                eprintln!("tri {k}: got {g:?} want {w:?} ({:?})", rc.map(|x| (&x.source, x.kind)));
            }
            diff += 1;
        }
    }
    eprintln!("region triangle bit mismatches: {diff}");
    assert_eq!((got.triangles.len(), got.physics_triangles), (want.len(), want_phys), "region counts");
    assert_eq!(diff, 0, "region triangles");
    assert!(got.to_bytes() == want_raw, "region bytes");
    eprintln!("region ground-surface.bin byte-equal ({} bytes)", want_raw.len());

    // 2. Pieces 0..4 from the Rust assembly.
    let catalog = InstalledCatalog::from_paths(d2r_assets::gamefiles::require().paths().map(str::to_owned));
    let presets = PresetFiles::from_lvlprest_txt(
        &String::from_utf8(d2r_assets::gamefiles::require().read_io("data/global/excel/lvlprest.txt").unwrap()).unwrap(),
    )
    .unwrap();
    let inputs = AssemblyInputs { catalog: &catalog, presets: &presets };
    let mut aroots = Roots::from_window_sources(&r).unwrap();
    let mut reader = DefinitionReader::new(&mut aroots);
    for i in 0..5i64 {
        let chunk = read(e.join(format!("pipeline17/source-world/pieces/chunk-{i}.json")));
        let assembly = std::sync::Arc::new(assemble_typed(&join_piece(&chunk["layout"], i), [1024, 1024], &inputs, &mut reader).unwrap());
        let rec = PieceRecord {
            index: i,
            layout_seed: chunk["layout"]["seed"].as_u64().unwrap_or(0) as u32,
            attempt: 0,
            rejected: vec![],
            layout: chunk["layout"].clone(),
            layout_sha256: chunk["layoutSHA256"].as_str().unwrap_or("").into(),
            assembly: Some(assembly),
            layout_time: Duration::ZERO,
            assembly_time: Duration::ZERO,
        };
        let t = Instant::now();
        let piece = piece_ground(&rec, &shared, &mut src).unwrap();
        let dt = t.elapsed();
        if i == 0 {
            let cold = GroundShared::load(&r).unwrap();
            let t = Instant::now();
            let c = piece_ground(&rec, &cold, &mut src).unwrap();
            assert_eq!(c.to_bytes(), piece.to_bytes(), "cold/warm piece 0");
            eprintln!("piece 0 with cold model/physics caches: {:?}", t.elapsed());
        }
        let mut expect: Vec<[[f32; 3]; 3]> = Vec::new();
        let mut phys = 0;
        for rc in got.receipts.iter().filter(|x| piece_of(x.kind, &x.provenance) == i) {
            expect.extend_from_slice(&want[rc.first..rc.first + rc.count]);
            if rc.kind == ReceiptKind::Physics {
                phys += rc.count;
            }
        }
        assert_eq!(piece.physics_triangles, phys, "piece {i} physics count");
        assert_eq!(piece.triangles.len(), expect.len(), "piece {i} count");
        let bad = piece.triangles.iter().zip(&expect).filter(|(a, b)| bits(a) != bits(b)).count();
        assert_eq!(bad, 0, "piece {i} triangle bit mismatches");
        eprintln!(
            "piece {i}: {} triangles ({} physics) bit-equal to region restriction in {dt:?} (warm caches)",
            piece.triangles.len(),
            piece.physics_triangles
        );
    }
}
