//! objcol: the camp's DS1 preset objects stamped into the 16-bit grid by the objects.txt port.
//! Seed 3101, Rogue Encampment + Blood Moor joined, static gate `piece_gate(0)` (the grid
//! `generated::plan_collision()` hands to the play layer). Every type-2 preset unit with an objects
//! record spawns in mode 0 (D2MOO DrlgPreset, SOURCE) and blocks its `SizeX x SizeY` box iff
//! `HasCollision0` (SUnit / Units / D2Collision, SOURCE). GameFiles test, CPU only.
use d2r_game::objcol::{self, ObjectCollisionTable, ObjectSpawn};
use d2r_game::path::{self, UnitSize, mask};
use d2r_game::walkability::CollisionGrid;
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine, variation_factory};
use d2r_map::generation::world::WorldConfig;
use std::path::PathBuf;
use std::sync::Arc;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn camp_preset_objects_block_on_seed_3101() -> Result<(), Box<dyn std::error::Error>> {
    let endless = root().join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain");
    assert!(endless.is_dir(), "missing private input: pipeline17 terrain {}", endless.display());
    let files = d2r_assets::gamefiles::require();
    let table = ObjectCollisionTable::parse(&files.read("data/global/excel/objects.txt")?)?;
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(3101), 0, &[1, 2], &opts)?;
    let start = j.level_start_hd(1).ok_or("no camp start")?;
    let engine = WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default());
    let byte = CollisionGrid::from_bmcol(&engine.piece_gate(0)?.to_bmcol())?;
    let mut grid = byte.clone();

    // The table's record index is the plan's: every preset object names the same row.
    let objs: Vec<_> = j.plan.preset_units.iter().filter(|u| u.unit_type == 2 && u.objects_record.is_some()).collect();
    assert!(!objs.is_empty());
    for u in &objs {
        let row = table.row(u.objects_record.unwrap()).ok_or("record outside objects.txt")?;
        assert_eq!(Some(row.name.as_str()), u.name.as_deref(), "record {:?}", u.objects_record);
        assert_eq!(Some(row.class.as_str()), u.class.as_deref());
    }

    let spawns: Vec<_> = objs
        .iter()
        .map(|u| ObjectSpawn { record: u.objects_record.unwrap(), cell: [u.subtile[0] as i64, u.subtile[1] as i64], mode: 0 })
        .collect();
    let report = objcol::stamp_spawned(&mut grid, &table, spawns.iter().copied());
    let mut kinds: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
    for s in &spawns {
        let r = table.row(s.record).unwrap();
        let k = format!("{} {} size {:?} col0 {} door {} mask {:#06x}", s.record, r.class, r.size, r.has_collision[0] as u8, r.is_door as u8, r.mask());
        let e = kinds.entry(k).or_default();
        e.0 += 1;
        e.1 += r.blocks_in_mode(0) as usize;
    }
    eprintln!("seed 3101 joined: {} preset objects, {report:?}", spawns.len());
    for (k, (n, b)) in &kinds {
        eprintln!("  {k}: {n} placed, {b} blocking");
    }
    // Wild substitution units (layout `wild.units`, raw DS1 ids) are not stamped here: count them.
    let wild_objects = j.plan.wild.units.iter().filter(|u| u.unit_type == 2).count();
    let mut wild_ids: std::collections::BTreeMap<i32, usize> = Default::default();
    for u in j.plan.wild.units.iter().filter(|u| u.unit_type == 2) {
        *wild_ids.entry(u.id).or_default() += 1;
    }
    eprintln!("  wild substitution units: {} ({wild_objects} objects, ids {wild_ids:?}), stamped below", j.plan.wild.units.len());
    assert_eq!(report.unknown, 0);
    assert_eq!(report.blocked + report.passable, spawns.len());
    assert!(report.blocked > 0, "the camp has blocking objects");

    // Every blocking footprint cell carries its mask; nothing else changed.
    let mut expect = byte.flags.clone();
    for s in &spawns {
        let r = table.row(s.record).unwrap();
        if !r.blocks_in_mode(0) {
            continue;
        }
        let (lo, hi) = objcol::bounding_box(s.cell, r.size);
        for z in lo[1]..=hi[1] {
            for x in lo[0]..=hi[0] {
                assert!(grid.bits(x, z).unwrap() & r.mask() == r.mask());
                expect[(z * grid.width as i64 + x) as usize] |= r.mask();
            }
        }
    }
    assert_eq!(grid.flags, expect);
    let newly_closed = (0..grid.flags.len() as i64)
        .filter(|&i| byte.cell_open(i % byte.width as i64, i / byte.width as i64) && !grid.cell_open(i % grid.width as i64, i / grid.width as i64))
        .count();
    eprintln!("  cells closed for the player by objects: {newly_closed}");
    assert!(newly_closed > 0);

    // The camp start stays reachable from 12 cells east (the path routes around the objects).
    let goal = path::cell_of(start);
    assert!(path::walkable(&grid, goal, UnitSize::Small), "camp start is free of objects");
    let from = (8..40)
        .map(|d| [goal[0] + d, goal[1]])
        .find(|&c| path::walkable(&grid, c, UnitSize::Small))
        .ok_or("no open cell east of the start")?;
    let r = path::find_path(&grid, from, goal, UnitSize::Small, 60_000);
    assert!(r.reached, "player path in the stamped camp");
    assert!(path::find_path_masked(&grid, from, goal, UnitSize::Small, mask::MONSTER_PATH, 60_000).reached);

    // Wild substitution units: raw DS1 ids of the Act I lvlsub files. Every Act I sub file is a
    // version > 5 DS1 of act 0 (header read here), so the ids resolve through ObjPreset Act 1.
    let lvlsub = String::from_utf8_lossy(&files.read("data/global/excel/lvlsub.txt")?).into_owned();
    let mut subs = 0;
    for line in lvlsub.lines().skip(1) {
        let file = line.split('\t').nth(2).unwrap_or("").trim().replace('\\', "/");
        if !file.to_ascii_lowercase().starts_with("act1/") {
            continue;
        }
        let ds1 = files.read(&format!("data/global/tiles/{}", file.to_ascii_lowercase()))?;
        let (v, a) = objcol::ds1_version_act(&ds1).ok_or("short DS1")?;
        assert!(v > 5 && a == 0, "{file}: version {v} act {a}");
        subs += 1;
    }
    assert!(subs >= 16, "Act I lvlsub files: {subs}");
    let presets = objcol::ObjPresetMap::parse(&files.read("data/global/excel/objpreset.txt")?, &table)?;
    let o = d2r_map::generation::world::ORIGIN_TILE;
    let wild: Vec<_> = j
        .plan
        .wild
        .units
        .iter()
        .filter(|u| u.unit_type == 2)
        .map(|u| (u.id, [(u.room[0] as i64 - o[0]) * 5 + u.subtile[0] as i64, (u.room[1] as i64 - o[1]) * 5 + u.subtile[1] as i64]))
        .collect();
    for &(id, cell) in &wild {
        let rec = objcol::ds1_object_record(17, 0, id, &presets);
        let row = rec.and_then(|r| table.row(r));
        eprintln!("  wild DS1 id {id} -> record {rec:?} {:?} size {:?} col0 {:?} at cell {cell:?} (known {:?})", row.map(|r| &r.class), row.map(|r| r.size), row.map(|r| r.has_collision[0]), grid.known.get((cell[1] * grid.width as i64 + cell[0]) as usize));
        assert!(cell[0] >= 0 && cell[1] >= 0 && cell[0] < grid.width as i64 && cell[1] < grid.height as i64, "wild unit inside the plan grid");
    }
    let mut with_wild = grid.clone();
    let w = objcol::stamp_ds1_objects(&mut with_wild, &table, &presets, (17, 0), wild.iter().copied());
    eprintln!("  wild objects: {w:?}");
    assert_eq!(w.unknown, 0, "every wild id resolves");
    assert_eq!(w.blocked, wild.len());

    // The play-layer entry gives the same grid.
    let mut entry = byte.clone();
    let presets_in = objs.iter().map(|u| (u.objects_record.unwrap(), u.subtile));
    let (p2, w2) = objcol::stamp_plan_objects(
        &mut entry,
        &files.read("data/global/excel/objects.txt")?,
        &files.read("data/global/excel/objpreset.txt")?,
        j.plan.act as u32,
        presets_in,
        wild.iter().copied(),
    )?;
    assert_eq!((p2, w2), (report.clone(), w));
    assert_eq!(entry.flags, with_wild.flags);

    // The wide file keeps the object bits.
    let back = CollisionGrid::from_bytes(&grid.to_bmcw())?;
    assert_eq!(back.flags, grid.flags);
    assert!(grid.to_bmcol().is_none());
    Ok(())
}
