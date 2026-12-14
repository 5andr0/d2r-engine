//! The HD floor mask writer's input after the room tile build (seed 3101, joined camp + Blood Moor).
//!
//! The camp exit's path tiles (plan tiles x 60..80, z 36..48: the camp's south rooms and the Blood Moor's Town 1
//! Transition S preset) are printed with the previous input (initial seed, 8 x 8 row-major list) and with the
//! post-build input (room seed after the floor, wall and shadow layers; entries in build order with border and
//! filler entries). The game capture at the camp exit shows mask 91 at plan tiles (69, 40) and (69, 41), where the
//! previous input gives mask 24 (h6 floor-word dump; rule 24 = masks 24 / 91 / 103). Printed, not asserted against
//! the capture: the border policy (room activation order) stays a hypothesis.
//!
//! GameFiles test (fails without `D2R_GAME_FILES`), CPU only.
use d2r_map::generation::assembly::Roots;
use d2r_map::generation::floor_writer_room::FLOOR_WRITER_ENV;
use d2r_map::generation::floors::{FloorReader, FloorTables, piece_floors};
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

type Records = BTreeMap<[i64; 2], [u32; 4]>;

fn records(layout: &serde_json::Value, on: bool) -> (Records, Vec<serde_json::Value>) {
    // SAFETY: this test binary runs this one test; nothing else reads the variable concurrently.
    unsafe { std::env::set_var(FLOOR_WRITER_ENV, if on { "1" } else { "0" }) };
    let r = root();
    let mut roots = Roots::from_window_sources(&r).expect("roots");
    let tables = FloorTables::load(&mut roots).expect("tables");
    let mut reader = FloorReader::new(&mut roots);
    let f = piece_floors(layout, 0, [1024, 1024], &tables, &mut reader).expect("floors");
    (f.combined.iter().map(|c| (c.tile, c.record)).collect(), f.unresolved)
}

#[test]
fn camp_exit_floor_writer_input() {
    d2r_assets::gamefiles::require();
    let r = root();
    let mut g = SeedGenerator::open(&r).expect("generator");
    let j = g.joined_plan(UserSeed::CommandLine(3101), 0, &[1, 2], &PlanOptions::default()).expect("joined plan");
    let layout = serde_json::to_value(j.plan.to_layout(g.tables()).expect("layout")).unwrap();
    let (old, _) = records(&layout, false);
    let (new, unresolved) = records(&layout, true);
    let writer_unresolved: Vec<_> = unresolved.iter().filter(|u| u["reason"].as_str().is_some_and(|s| s.starts_with("floor writer input"))).collect();
    for u in &writer_unresolved {
        eprintln!("UNRESOLVED room: {u}");
    }
    let changed = old.iter().filter(|(t, r)| new.get(*t) != Some(r)).count();
    eprintln!("records: previous {} post-build {}; changed or dropped {changed}; rooms UNRESOLVED {}", old.len(), new.len(), writer_unresolved.len());
    eprintln!("mask type per tile, previous / post-build (x 60..80, z 36..48):");
    for z in 36..48 {
        let row: Vec<String> = (60..80)
            .map(|x| {
                let m = |r: &Records| r.get(&[x, z]).map_or("-".to_string(), |v| if v[0] == 1 { v[1].to_string() } else { ".".into() });
                format!("{:>3}/{:<3}", m(&old), m(&new))
            })
            .collect();
        eprintln!("z {z:>2} {}", row.join(" "));
    }
    for t in [[69, 40], [69, 41]] {
        eprintln!("tile {t:?}: previous {:?}, post-build {:?} (game capture: mask 91)", old.get(&t), new.get(&t));
    }
    // The camp exit records exist in both inputs.
    assert!(old.contains_key(&[69, 40]) && new.contains_key(&[69, 40]));
}

/// The from_window_sources region-5 Blood Moor pieces with the post-build input: UNRESOLVED rooms by reason (printed) and
/// the records the input changes. Skips without the region-5 artifacts.
#[test]
#[ignore = "reads the retained region-5 world capture outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn region5_floor_writer_unresolved_rooms() {
    use d2r_map::generation::floors::ensure_preset_rooms;
    use d2r_map::generation::layout::LayoutTables;
    let r = root();
    let e = r.join("artifacts/blood-moor-endless151");
    assert!(e.join("pipeline17/source-world/pieces/chunk-0.json").exists(), "missing private input: region-5 pieces absent");
    let layout_tables = LayoutTables::load(&mut Roots::layout(&r).unwrap()).unwrap();
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    let (mut total, mut changed) = (0, 0);
    for i in 0..5i64 {
        let chunk: serde_json::Value = serde_json::from_slice(&std::fs::read(e.join(format!("pipeline17/source-world/pieces/chunk-{i}.json"))).unwrap()).unwrap();
        let layout = ensure_preset_rooms(&chunk["layout"], &layout_tables).unwrap();
        let run = |on: bool| {
            unsafe { std::env::set_var(FLOOR_WRITER_ENV, if on { "1" } else { "0" }) };
            let mut roots = Roots::from_window_sources(&r).unwrap();
            let tables = FloorTables::load(&mut roots).unwrap();
            let mut reader = FloorReader::new(&mut roots);
            piece_floors(&layout, i, [1024, 1024], &tables, &mut reader).unwrap()
        };
        let (old, new) = (run(false), run(true));
        let old: Records = old.combined.iter().map(|c| (c.tile, c.record)).collect();
        total += old.len();
        changed += new.combined.iter().filter(|c| old.get(&c.tile) != Some(&c.record)).count();
        for u in &new.unresolved {
            let s = u["reason"].as_str().unwrap_or("");
            if let Some(x) = s.strip_prefix("floor writer input UNRESOLVED (") {
                let key = x.split(": ").skip(1).collect::<Vec<_>>().join(": ");
                *reasons.entry(format!("{} {}", u["source"].as_str().unwrap_or(""), key)).or_default() += 1;
            }
        }
    }
    eprintln!("region-5: {total} records, {changed} changed by the post-build input");
    for (k, n) in &reasons {
        eprintln!("UNRESOLVED x{n}: {k}");
    }
}
