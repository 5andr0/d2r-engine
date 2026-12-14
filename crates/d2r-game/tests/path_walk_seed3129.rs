//! path (root RESUME 2026-11-21 17:20, collide report part B): the three walk legs of the seed 3129
//! hold near the drawn stone wall at HD [747, 436] (Rogue Encampment + Blood Moor joined, the plan grid of the
//! piece gate, as `path_ai_hold2_precheck.rs`). Leg 3 ([741.5, 434.19] -> [786.7, 386.7]) gave up after one
//! step although the target cell [393, 193] is reachable (collide: 49 cells by 4-neighbour BFS). The test
//! prints each source branch of the player path and every [`PlayerWalk`] leg, and asserts that every leg arrives.
//! In leg 4 the scripted walk to the Quill Rat stopped
//! at the wall on the straight-line fallback (no PlayerWalk planned for a scripted walk_to).
//!
//! GameFiles test (fails without `D2R_GAME_FILES`). CPU only.
use d2r_game::path::{self, PlayerWalk, mask};
use d2r_game::walkability::CollisionGrid;
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine, variation_factory};
use d2r_map::generation::world::WorldConfig;
use std::path::PathBuf;
use std::sync::Arc;

/// The viewer's host run speed (play.rs `RUN_HD_UNITS_PER_SECOND`, HD/s) on the 60 Hz script clock.
const STEP: f32 = 28.125 / 60.0;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

fn dump(g: &CollisionGrid, lo: [i32; 2], hi: [i32; 2], marks: &[([i32; 2], char)]) {
    println!("grid x {}..={} (columns), z rows; '.' walkable SMALL, ',' open cell not SMALL-walkable, '#' blocked", lo[0], hi[0]);
    for z in lo[1]..=hi[1] {
        let mut s = String::new();
        for x in lo[0]..=hi[0] {
            let m = marks.iter().find(|(c, _)| *c == [x, z]).map(|(_, ch)| *ch);
            s.push(m.unwrap_or(if g.player_walkable_cell(x as i64, z as i64) {
                '.'
            } else if g.cell_open(x as i64, z as i64) {
                ','
            } else {
                '#'
            }));
        }
        println!("  z {z:4} {s}");
    }
}

#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn walk3129_legs_near_the_stone_wall_arrive() -> Result<(), Box<dyn std::error::Error>> {
    let endless = root().join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain");
    assert!(endless.is_dir(), "missing private input: pipeline17 terrain {}", endless.display());
    d2r_assets::gamefiles::require();
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(3129), 0, &[1, 2], &opts)?;
    let engine = WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default());
    let gate = engine.piece_gate(0)?;
    let grid = CollisionGrid::from_bmcol(&gate.to_bmcol())?;
    let legs = [([695.0f32, 479.0f32], [800.0f32, 420.0f32]), ([747.7133, 436.06033], [741.52356, 412.5493]), ([741.52496, 434.1857], [786.7114, 386.70724]), ([740.0, 440.0], [757.64594, 410.8743])];
    let mut fails = Vec::new();
    for (i, (from, to)) in legs.into_iter().enumerate() {
        let (a, b) = (path::cell_of(from), path::cell_of(to));
        let p = path::player_path(&grid, a, b);
        println!("leg {} {from:?} -> {to:?}: cells {a:?} -> {b:?}; source path target {:?} route {:?} reached {} points {:?}", i + 1, p.target, p.route, p.reached, p.points);
        let toward = path::toward_path(&grid, a, p.target, path::PLAYER_SIZE, mask::PLAYER_PATH, path::PLAYER_DIST_MAX, path::SOURCE_TOWARD_NEAR_GROUND);
        println!("  toward (73): reached {} points {:?}", toward.reached, toward.points);
        if i == 2 {
            dump(&grid, [a[0] - 12, b[1] - 4], [b[0] + 4, a[1] + 6], &[(a, 'S'), (b, 'T')]);
        }
        let mut w = PlayerWalk::plan_with(&grid, from, to, true);
        let mut pos = from;
        let mut n = 0u64;
        let mut legs_seen = vec![w.path.points.clone()];
        while let Some(q) = w.step(&grid, pos, STEP) {
            pos = q;
            n += 1;
            if legs_seen.last() != Some(&w.path.points) {
                legs_seen.push(w.path.points.clone());
            }
            if n > 3000 {
                break;
            }
        }
        let end = path::cell_of(pos);
        println!("  PlayerWalk: {n} steps, ends {pos:?} cell {end:?}, stopped {}, replans {}, detours {}", w.stopped, w.replans, w.detours);
        for (k, l) in legs_seen.iter().enumerate() {
            println!("    leg path {k}: {l:?}");
        }
        let d = ((end[0] - b[0]).abs()).max((end[1] - b[1]).abs());
        if d > 1 {
            fails.push(format!("leg {} ends at cell {end:?}, {d} sub-tiles from {b:?}", i + 1));
        }
    }
    assert!(fails.is_empty(), "{fails:?}");
    Ok(())
}
