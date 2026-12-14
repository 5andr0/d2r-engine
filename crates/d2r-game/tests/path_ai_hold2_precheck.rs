//! path: CPU pre-check of the walk and the timing of the second monster AI hold script
//! with seed 3101, Rogue Encampment and Blood Moor joined as in `path_camp_gate.rs`,
//! the viewer's `--start 695,0,479`, every `walk_to` leg walked by the source player path ([`PlayerWalk`]) at the
//! host run speed on the 60 Hz script clock, the viewer's hold rule (a walk_to segment holds until the target is
//! reached, at most 600 extra frames).
//!
//! Checks: every leg arrives without the hold limit, every leg target lies in the Blood Moor outside the camp rect
//! (monsters spawn there), the action time (after the settle segment) is under the 60 s of S/GPU_HOLD_CAP.md.
//! Spawn points are NOT pre-checked: they come from monster's spawn ray outside the GPU camera framing.
//!
//! GameFiles test (fails without `D2R_GAME_FILES`). CPU only.
use d2r_game::path::{self, PlayerWalk, UnitSize};
use d2r_game::walkability::CollisionGrid;
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine, variation_factory};
use d2r_map::generation::world::WorldConfig;
use std::path::PathBuf;
use std::sync::Arc;

/// The viewer's host run speed (play.rs `RUN_HD_UNITS_PER_SECOND`, HD/s).
const RUN_HD_S: f32 = 28.125;
/// The viewer's walk_to hold limit (main.rs `WALK_TO_HOLD_MAX`).
const HOLD_MAX: u64 = 600;
/// The `--start` of the hold command.
const START_HD: [f32; 2] = [695.0, 479.0];

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

#[test]
#[ignore = "reads the recorded AI hold2 walk script and the region-5 pipeline17 terrain outside git (PATH_HOLD2_SCRIPT, D2R_WINDOW_FIXTURE_ROOT)"]
fn ai_hold2_walk_legs_arrive_in_the_moor_within_the_action_cap() -> Result<(), Box<dyn std::error::Error>> {
    d2r_assets::gamefiles::require();
    let root = root();
    let script_path = std::env::var("PATH_HOLD2_SCRIPT").map(PathBuf::from).unwrap_or_else(|_| root.join("S/path1161/ai1161-hold2.json"));
    let text = std::fs::read_to_string(&script_path).map_err(|e| format!("{}: {e}", script_path.display()))?;
    let script: serde_json::Value = serde_json::from_str(&text)?;
    let fps = script["fps"].as_f64().unwrap_or(60.0) as f32;
    let segs = script["segments"].as_array().ok_or("no segments")?;

    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    // Hold 5 uses the seed found by `path_zombie_seed.rs`; default the hold-2/4 seed 3101.
    let seed: u32 = std::env::var("PATH_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(3101);
    println!("seed {seed}");
    let j = g.joined_plan(UserSeed::CommandLine(seed), 0, &[1, 2], &opts)?;
    let rects: Vec<[i32; 4]> = j.levels.iter().map(|l| [l.offset_tiles[0] * 5, l.offset_tiles[1] * 5, (l.offset_tiles[0] + l.size_tiles[0]) * 5, (l.offset_tiles[1] + l.size_tiles[1]) * 5]).collect();
    let engine = WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default());
    let gate = engine.piece_gate(0)?;
    let grid = CollisionGrid::from_bmcol(&gate.to_bmcol())?;
    println!("plan {}x{} sub-tiles; level rects (sub-tiles) camp {:?} moor {:?}", grid.width, grid.height, rects[0], rects[1]);
    let level_of = |c: path::Cell| rects.iter().position(|r| (r[0]..r[2]).contains(&c[0]) && (r[1]..r[3]).contains(&c[1]));

    // The viewer places the player on the nearest walkable cell to --start (SMALL pattern).
    let c0 = path::cell_of(START_HD);
    let mut best = None;
    for r in 0..40i32 {
        for dz in -r..=r {
            for dx in -r..=r {
                if dx.abs().max(dz.abs()) != r {
                    continue;
                }
                let c = [c0[0] + dx, c0[1] + dz];
                if best.is_none() && path::walkable(&grid, c, UnitSize::Small) {
                    best = Some(c);
                }
            }
        }
        if best.is_some() {
            break;
        }
    }
    let mut pos = path::centre_of(best.ok_or("no walkable start")?);
    println!("start {:?} (cell {:?}, level {:?})", pos, path::cell_of(pos), level_of(path::cell_of(pos)));
    let step = RUN_HD_S / fps;
    let mut frame: u64 = 0;
    let settle = segs.first().and_then(|s| s["frames"].as_u64()).unwrap_or(0);
    for (i, s) in segs.iter().enumerate() {
        let frames = s["frames"].as_u64().unwrap_or(0);
        let Some(t) = s["walk_to"].as_array() else {
            frame += frames;
            continue;
        };
        let target = [t[0].as_f64().unwrap() as f32, t[1].as_f64().unwrap() as f32];
        let tc = path::cell_of(target);
        assert_eq!(level_of(tc), Some(1), "segment {i}: walk_to {target:?} is not in the Blood Moor");
        let mut w = PlayerWalk::plan(&grid, pos, target);
        let mut walked = 0u64;
        while let Some(p) = w.step(&grid, pos, step) {
            pos = p;
            walked += 1;
            if walked > frames + HOLD_MAX + 600 {
                break;
            }
        }
        let held = walked.saturating_sub(frames);
        let off = ((pos[0] - target[0]).powi(2) + (pos[1] - target[1]).powi(2)).sqrt();
        println!("segment {i} walk_to {target:?}: {walked} frames walking ({held} held beyond its {frames}), ends {pos:?} {off:.1} HD from the target, re-plans {}, detours {}, stopped {}", w.replans, w.detours, w.stopped);
        assert!(held < HOLD_MAX, "segment {i}: the hold limit would end the walk");
        assert!(off <= 2.0 * 2.0, "segment {i}: the walk ends {off} HD from the target");
        frame += frames.max(walked);
    }
    let action_s = (frame - settle) as f32 / fps;
    println!("script frames {frame} ({:.1} s), action {action_s:.1} s after the settle", frame as f32 / fps);
    assert!(action_s <= 60.0, "action {action_s} s over the 60 s hold cap");
    Ok(())
}
