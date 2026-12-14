//! path: unit pathing on a real generated map grid. Seed 3101 (the campwalk3101 runs of the
//! viewer), Rogue Encampment + Blood Moor joined (`SeedGenerator::joined_plan(.., &[1, 2], ..)`),
//! static walk gate of the window engine (`piece_gate(0)`, the grid `generated::plan_collision()`
//! hands to the play layer). A point in the Blood Moor outside the camp wall, away from the gate,
//! to the camp start inside: the straight line is blocked, the search goes through the gate.
//!
//! GameFiles test (fails without `D2R_GAME_FILES`). CPU only.
use d2r_game::path::{self, Cell, PathGrid, UnitSize};
use d2r_game::walkability::CollisionGrid;
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine, variation_factory};
use d2r_map::generation::world::WorldConfig;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn blood_moor_to_camp_start_through_the_gate() -> Result<(), Box<dyn std::error::Error>> {
    let endless = root().join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain");
    assert!(endless.is_dir(), "missing private input: pipeline17 terrain {}", endless.display());
    d2r_assets::gamefiles::require();
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(3101), 0, &[1, 2], &opts)?;
    let start = j.level_start_hd(1).ok_or("no camp start")?;
    let rects: Vec<[i32; 4]> = j.levels.iter().map(|l| [l.offset_tiles[0], l.offset_tiles[1], l.offset_tiles[0] + l.size_tiles[0], l.offset_tiles[1] + l.size_tiles[1]]).collect();
    let engine = WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default());
    let gate = engine.piece_gate(0)?;
    assert_eq!(gate.origin, [0, 0]);
    let grid = CollisionGrid::from_bmcol(&gate.to_bmcol())?;
    let (w, h) = (grid.width as i32, grid.height as i32);
    let size = UnitSize::Small;
    let walk = |c: Cell| path::walkable(&grid, c, size);
    let camp_start = path::cell_of(start);
    assert!(walk(camp_start), "camp start {camp_start:?} not walkable for SMALL");

    // Component of the camp start for the SMALL pattern (8-connected), and its cells in the moor.
    let mut seen = vec![false; (w * h) as usize];
    let idx = |c: Cell| (c[1] * w + c[0]) as usize;
    let mut q = VecDeque::from([camp_start]);
    seen[idx(camp_start)] = true;
    let level_of = |c: Cell| rects.iter().position(|r| (r[0] * 5..r[2] * 5).contains(&c[0]) && (r[1] * 5..r[3] * 5).contains(&c[1]));
    let mut crossing: Vec<Cell> = vec![];
    let mut moor: Vec<Cell> = vec![];
    while let Some(c) = q.pop_front() {
        if level_of(c) == Some(1) {
            moor.push(c);
        }
        for d in [[1, 0], [-1, 0], [0, 1], [0, -1], [1, 1], [1, -1], [-1, 1], [-1, -1]] {
            let n = [c[0] + d[0], c[1] + d[1]];
            if n[0] < 0 || n[1] < 0 || n[0] >= w || n[1] >= h || seen[idx(n)] || !walk(n) {
                continue;
            }
            if level_of(c) == Some(0) && level_of(n) == Some(1) {
                crossing.push(n);
            }
            seen[idx(n)] = true;
            q.push_back(n);
        }
    }
    assert!(!crossing.is_empty(), "camp and moor are not connected for SMALL");
    // Outside point: a moor cell 6..14 cells from the camp rect, farthest from every gate crossing,
    // with the straight line to the camp start blocked.
    let camp = rects[0];
    let out_dist = |c: Cell| {
        let dx = (camp[0] * 5 - 1 - c[0]).max(c[0] - camp[2] * 5).max(0);
        let dz = (camp[1] * 5 - 1 - c[1]).max(c[1] - camp[3] * 5).max(0);
        dx.max(dz)
    };
    let near_gate = |c: Cell| crossing.iter().map(|g| (g[0] - c[0]).abs().max((g[1] - c[1]).abs())).min().unwrap();
    let outside = moor
        .iter()
        .copied()
        .filter(|&c| (6..=14).contains(&out_dist(c)))
        .filter(|&c| !path::ray_trace(&grid, c, camp_start, size, path::mask::MONSTER_PATH).0)
        .max_by_key(|&c| (near_gate(c), std::cmp::Reverse(c)))
        .ok_or("no outside cell")?;
    eprintln!("seed 3101: grid {w}x{h}, camp start {camp_start:?}, outside {outside:?} ({} cells from a gate crossing), {} crossing cells", near_gate(outside), crossing.len());

    let t0 = std::time::Instant::now();
    let r = path::find_path(&grid, outside, camp_start, size, 60_000);
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    eprintln!("A*: reached {} expanded {} points {} in {ms:.1} ms", r.reached, r.expanded, r.points.len());
    assert!(r.reached, "{r:?}");
    // Every run between waypoints is an 8-direction line of walkable cells, and the path enters the
    // camp across a gate crossing.
    let mut c = outside;
    let mut through_gate = false;
    for &p in &r.points {
        let (dx, dz) = (p[0] - c[0], p[1] - c[1]);
        assert!(dx == 0 || dz == 0 || dx.abs() == dz.abs());
        for i in 1..=dx.abs().max(dz.abs()) {
            let s = [c[0] + dx.signum() * i, c[1] + dz.signum() * i];
            assert!(walk(s), "{s:?} blocked");
            through_gate |= crossing.iter().any(|g| (g[0] - s[0]).abs().max((g[1] - s[1]).abs()) <= 1);
        }
        c = p;
    }
    assert!(through_gate, "path does not pass a gate crossing");

    // The chaser walks it at Hell Bovine-like speed with the default per-frame budget.
    let mut ch = path::Chaser::new(size);
    ch.arrive_hd = 2.0;
    let mut pos = path::centre_of(outside);
    let goal = start;
    let mut arrived = false;
    let mut frames = 0;
    for _ in 0..(60 * 120) {
        frames += 1;
        let mut b = path::FrameBudget::default();
        let s = ch.next_step(&grid, pos, goal, 10.0, 1.0 / 60.0, &mut b);
        assert!(walk(path::cell_of(s.pos)), "chaser entered {:?}", path::cell_of(s.pos));
        pos = s.pos;
        if s.arrived {
            arrived = true;
            break;
        }
    }
    eprintln!("chaser: arrived {arrived} after {frames} frames at 60 Hz");
    assert!(arrived, "chaser stopped at {pos:?} (cell {:?}, mask {:#x})", path::cell_of(pos), grid.mask(path::cell_of(pos)));
    Ok(())
}
