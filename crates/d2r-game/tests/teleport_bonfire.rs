//! Where the Rogue Encampment bonfire sits in the camp collision grid of seed
//! 3101 (the same plan grid as camp_object_collision), which bits its cells carry with and without the
//! objects.txt stamp, and where a Teleport aimed at it lands (teleport_rules rule). GameFiles probe, CPU only,
//! prints the evidence; the assertions only pin the source facts it relies on.
use d2r_game::objcol::{self, ObjectCollisionTable, ObjectSpawn};
use d2r_game::teleport_rules;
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

fn window(grid: &CollisionGrid, c: [i64; 2], r: i64) -> String {
    let mut s = String::new();
    for z in c[1] - r..=c[1] + r {
        for x in c[0] - r..=c[0] + r {
            let b = grid.bits(x, z).unwrap_or(0xffff);
            s.push_str(&format!("{b:04x}{}", if [x, z] == c { "*" } else { " " }));
        }
        s.push('\n');
    }
    s
}

#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn bonfire_cells_and_teleport_landing() -> Result<(), Box<dyn std::error::Error>> {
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
    let objs: Vec<_> = j.plan.preset_units.iter().filter(|u| u.unit_type == 2 && u.objects_record.is_some()).collect();
    let spawns: Vec<_> = objs.iter().map(|u| ObjectSpawn { record: u.objects_record.unwrap(), cell: [u.subtile[0] as i64, u.subtile[1] as i64], mode: 0 }).collect();
    objcol::stamp_spawned(&mut grid, &table, spawns.iter().copied());
    let fires: Vec<_> = spawns.iter().filter(|s| table.row(s.record).is_some_and(|r| r.class == "RogueBonfire")).collect();
    eprintln!("camp start hd {start:?} cell {:?}; grid {}x{}", teleport_rules::cell_of_world(start), grid.width, grid.height);
    assert!(!fires.is_empty(), "the camp has its bonfire preset");
    for f in &fires {
        let r = table.row(f.record).unwrap();
        eprintln!("RogueBonfire record {} cell {:?} size {:?} HasCollision0 {} -> blocks in mode 0: {} (SOURCE objects.txt)", f.record, f.cell, r.size, r.has_collision[0] as u8, r.blocks_in_mode(0));
        assert!(!r.blocks_in_mode(0), "installed objects.txt: the bonfire object has no collision in mode 0");
        eprintln!("bits around the bonfire cell (*), radius 5, tile collision only:\n{}", window(&byte, f.cell, 5));
        eprintln!("same with the objects.txt stamp:\n{}", window(&grid, f.cell, 5));
        let w = teleport_rules::world_of_cell(f.cell);
        for d in [[0.0f32, 0.0], [1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0], [2.0, 2.0]] {
            let target = [w[0] + d[0], w[1] + d[1]];
            match teleport_rules::teleport_rule(&grid, "Rogue Encampment", 1, start, target) {
                Ok(p) => eprintln!("Teleport aimed at bonfire + {d:?} hd -> {p:?}"),
                Err(e) => eprintln!("Teleport aimed at bonfire + {d:?} hd -> refused {e:?}"),
            }
        }
    }
    Ok(())
}
