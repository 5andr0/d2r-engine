//! The 16-bit collision grid on a real generated map. Seed 3101, Rogue
//! Encampment + Blood Moor joined, static gate `piece_gate(0)` (the grid `generated::plan_collision()`
//! hands to the play layer, as in `path_camp_gate.rs`).
//!
//! The byte gate loads unchanged (same walkability as the byte mask 0x9); an object bit (0x0400) and
//! a door bit (0x0800) ORed into cells of the found camp path block the player path (0x1c09) and the
//! monster path (0x3c01), a door does not block a monster that opens doors (0x3401), the paths
//! route around them, and the grid round-trips through BMCW. The object footprints here are
//! synthetic (no objects.txt port yet: that is the follow-up). GameFiles test, CPU only.
use d2r_game::path::{self, Cell, UnitSize, mask};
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

/// Every cell a path crosses (start excluded), 8-direction runs between waypoints.
fn cells_of(from: Cell, points: &[Cell]) -> Vec<Cell> {
    let mut out = vec![];
    let mut c = from;
    for &p in points {
        let (dx, dz) = (p[0] - c[0], p[1] - c[1]);
        for i in 1..=dx.abs().max(dz.abs()) {
            out.push([c[0] + dx.signum() * i, c[1] + dz.signum() * i]);
        }
        c = p;
    }
    out
}

#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn object_and_door_bits_block_paths_on_seed_3101() -> Result<(), Box<dyn std::error::Error>> {
    let endless = root().join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain");
    assert!(endless.is_dir(), "missing private input: pipeline17 terrain {}", endless.display());
    d2r_assets::gamefiles::require();
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(3101), 0, &[1, 2], &opts)?;
    let start = j.level_start_hd(1).ok_or("no camp start")?;
    let engine = WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default());
    let gate = engine.piece_gate(0)?;
    let byte = gate.to_bmcol();
    let mut grid = CollisionGrid::from_bmcol(&byte)?;

    // 1. The byte gate is unchanged: same bytes back, same walkability as the byte mask 0x9.
    assert_eq!(grid.to_bmcol().as_deref(), Some(&byte[..]));
    let n = grid.flags.len();
    let open_old = (0..n).filter(|&i| gate.known[i] != 0 && gate.flags[i] & 0x9 == 0).count();
    let open_new = (0..n as i64).filter(|&i| grid.cell_open(i % grid.width as i64, i / grid.width as i64)).count();
    assert_eq!(open_old, open_new);
    assert!(grid.flags.iter().all(|&f| f <= 0xff), "a byte gate has no high bits");

    // 2. A path from 12 cells east of the camp start back to it (a straight-ish open run).
    let size = UnitSize::Small;
    let goal = path::cell_of(start);
    let from = (4..40)
        .map(|d| [goal[0] + d, goal[1]])
        .filter(|&c| path::walkable(&grid, c, size))
        .find(|&c| {
            let r = path::find_path(&grid, c, goal, size, 60_000);
            r.reached && cells_of(c, &r.points).len() >= 8
        })
        .ok_or("no start cell east of the camp start")?;
    let before = path::find_path(&grid, from, goal, size, 60_000);
    let path = cells_of(from, &before.points);
    eprintln!("seed 3101: grid {}x{}, from {from:?} to {goal:?}, {} cells", grid.width, grid.height, path.len());

    // 3. An object cell and a door cell on that path (synthetic footprints: one cell each).
    let obj = path[path.len() / 3];
    let door = path[2 * path.len() / 3];
    assert!(grid.or_bits(obj[0] as i64, obj[1] as i64, mask::OBJECT));
    assert!(grid.or_bits(door[0] as i64, door[1] as i64, mask::DOOR));
    assert!(grid.to_bmcol().is_none(), "high bits refuse the byte format");
    for c in [obj, door] {
        assert!(!grid.player_walkable_cell(c[0] as i64, c[1] as i64), "{c:?} player-walkable");
        assert!(path::blocked(&grid, c, size, mask::PLAYER_PATH), "{c:?} player path");
        assert!(path::blocked(&grid, c, size, mask::MONSTER_PATH), "{c:?} monster path");
    }
    // A monster that opens doors (0x3401) passes the door cell, not the object cell.
    assert!(path::blocked(&grid, obj, size, mask::MONSTER_OPEN_DOORS));
    assert!(!path::blocked(&grid, door, size, mask::MONSTER_OPEN_DOORS));

    // 4. The searches route around both cells (SMALL footprint keeps them out of every cell it covers).
    for (m, what) in [(mask::PLAYER_PATH, "player"), (mask::MONSTER_PATH, "monster")] {
        let r = path::find_path_masked(&grid, from, goal, size, m, 60_000);
        assert!(r.reached, "{what}: {r:?}");
        for c in cells_of(from, &r.points) {
            assert!(!path::blocked(&grid, c, size, m), "{what} path enters {c:?}");
        }
        eprintln!("{what}: {} cells around the object and door", cells_of(from, &r.points).len());
    }

    // 5. Wide format round-trip of the real grid; opening the door clears only its bit.
    let wide = grid.to_bmcw();
    let back = CollisionGrid::from_bytes(&wide)?;
    assert_eq!((&back.flags, &back.known), (&grid.flags, &grid.known));
    let low = grid.bits(door[0] as i64, door[1] as i64).unwrap() & 0xff;
    assert!(grid.clear_bits(door[0] as i64, door[1] as i64, mask::DOOR));
    assert_eq!(grid.bits(door[0] as i64, door[1] as i64), Some(low));
    Ok(())
}
