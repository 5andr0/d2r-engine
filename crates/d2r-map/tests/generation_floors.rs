//! 908 step F (floors) vs from_window_sources region-5 `floors/*.json`, per piece.
//! Reads original/derived data from the main repo at run time; skips if absent.
use d2r_map::generation::assembly::Roots;
use d2r_map::generation::floors::*;
use d2r_map::generation::layout::LayoutTables;
use serde_json::Value;
use std::path::PathBuf;
use std::time::Instant;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}
fn read(p: PathBuf) -> Value {
    serde_json::from_slice(&std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap()
}
fn arr(v: &Value) -> &Vec<Value> {
    v.as_array().unwrap()
}
fn assert_rows<T: serde::Serialize>(i: i64, what: &str, got: &[T], want: &[&Value]) {
    assert_eq!(got.len(), want.len(), "piece {i} {what} count");
    for (k, (g, w)) in got.iter().zip(want).enumerate() {
        let g = serde_json::to_value(g).unwrap();
        assert_eq!(&g, *w, "piece {i} {what}[{k}]");
    }
}

#[test]
fn role_packer_first_layer_per_bit() {
    // Role packer: first layer per bit, 0 when absent.
    assert_eq!(layer_roles(&[1, 2, 4]), [0, 1, 2]);
    assert_eq!(layer_roles(&[2, 1, 1]), [1, 0, 0]);
}

#[test]
#[ignore = "reads the retained region-5 world capture outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn pieces_match_region5_floors() {
    // The from_window_sources references were made with the initial-seed writer input; this test keeps
    // checking that input (the post-build input is tested in floor_writer.rs).
    // SAFETY: the other test of this binary does not read the variable.
    unsafe { std::env::set_var(d2r_map::generation::floor_writer_room::FLOOR_WRITER_ENV, "0") };
    let r = root();
    let e = r.join("artifacts/blood-moor-endless151");
    let f = e.join("pipeline17/region-5/floors");
    assert!(f.join("combined-floor-records.json").exists(), "missing private input: {} absent", f.display());
    let t = Instant::now();
    let mut roots = Roots::from_window_sources(&r).unwrap();
    let tables = FloorTables::load(&mut roots).unwrap();
    assert_eq!(tables.roles, [0, 1, 2]);
    let mut folder = Roots::layout(&r).unwrap();
    let layout_tables = LayoutTables::load(&mut folder).unwrap();
    eprintln!("tables loaded in {:?}", t.elapsed());
    let t = Instant::now();
    let ident = read(f.join("source-tile-identities.json"));
    let preset = read(f.join("preset-identities.json"));
    let map = read(f.join("map-floor-records.json"));
    let pre = read(f.join("preset-floor-records.json"));
    let comb = read(f.join("combined-floor-records.json"));
    eprintln!("region floors parsed in {:?}", t.elapsed());
    let mut reader = FloorReader::new(&mut roots);
    let (mut total, mut unresolved) = (0, 0);
    for i in 0..5i64 {
        let chunk = read(e.join(format!("pipeline17/source-world/pieces/chunk-{i}.json")));
        let t = Instant::now();
        let layout = ensure_preset_rooms(&chunk["layout"], &layout_tables).unwrap();
        let tp = t.elapsed();
        let p = piece_floors(&layout, i, [1024, 1024], &tables, &mut reader).unwrap();
        let dt = t.elapsed();
        let cell = |v: &Value| (8 * i..8 * i + 8).contains(&v.as_i64().unwrap());
        let tile = |v: &Value| (64 * i..64 * i + 64).contains(&v["tile"][0].as_i64().unwrap());
        let want: Vec<&Value> = arr(&ident["rooms"]).iter().filter(|x| cell(&x["cell"][0])).collect();
        assert_rows(i, "interiorRooms", &p.interior_rooms, &want);
        for (name, got) in [("ambiguous", &p.ambiguous), ("missing", &p.missing)] {
            let want: Vec<&Value> = arr(&ident[name]).iter().filter(|x| cell(&x["room"][0])).collect();
            assert_rows(i, name, got, &want);
        }
        let want: Vec<&Value> = arr(&preset["rooms"]).iter().filter(|x| cell(&x["cell"][0])).collect();
        assert_rows(i, "presetRooms", &p.preset_rooms, &want);
        let want: Vec<&Value> = arr(&preset["unresolved"]).iter().filter(|x| cell(&x["cell"][0])).collect();
        assert_rows(i, "unresolved", &p.unresolved, &want);
        for (name, got, region) in
            [("map", &p.map_records, &map), ("preset", &p.preset_records, &pre), ("combined", &p.combined, &comb)]
        {
            let want: Vec<&Value> = arr(region).iter().filter(|x| tile(x)).collect();
            assert_rows(i, name, got, &want);
        }
        total += p.combined.len();
        unresolved += p.unresolved.len();
        eprintln!(
            "piece {i}: {} interior rooms, {} preset rooms, {} map + {} preset = {} combined records, {} unresolved; equal; floors {:?} (+ preset-seed regeneration {tp:?})",
            p.interior_rooms.len(),
            p.preset_rooms.len(),
            p.map_records.len(),
            p.preset_records.len(),
            p.combined.len(),
            p.unresolved.len(),
            dt - tp
        );
    }
    assert_eq!(total, arr(&comb).len(), "all region records covered");
    eprintln!("total combined records equal: {total} (region {}), unresolved {unresolved}", arr(&comb).len());
    // Warm caches replay identically.
    let chunk = read(e.join("pipeline17/source-world/pieces/chunk-0.json"));
    let t = Instant::now();
    let layout = ensure_preset_rooms(&chunk["layout"], &layout_tables).unwrap();
    let a = piece_floors(&layout, 0, [1024, 1024], &tables, &mut reader).unwrap();
    let b = piece_floors(&layout, 0, [1024, 1024], &tables, &mut reader).unwrap();
    assert_eq!(a.combined, b.combined);
    eprintln!("warm piece 0 x2 in {:?}", t.elapsed());
}
