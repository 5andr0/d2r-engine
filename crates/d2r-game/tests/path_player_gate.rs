//! path order 2: the player's click path (source path type STRAIGHT, `path::player_path`)
//! at the generated Rogue Encampment gate. Seed 3101, camp + Blood Moor joined, static gate
//! `piece_gate(0)` with the camp's DS1 preset objects stamped (objcol, mode 0), the grid the play
//! layer walks on. The player stands a few sub-tiles before the camp wall beside the gate opening and
//! clicks on the other side: the straight line is blocked, the path goes through the gate.
//!
//! GameFiles test (fails without `D2R_GAME_FILES`). CPU only.
use d2r_game::objcol::{self, ObjectCollisionTable, ObjectSpawn};
use d2r_game::path::{self, Cell, PlayerRoute, mask};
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

/// Seed 3101 camp + moor grid with the camp's preset objects stamped; camp start (HD) and the
/// level rectangles (tiles). `None` without GameFiles.
#[allow(clippy::type_complexity)]
fn camp_and_moor() -> Result<Option<(CollisionGrid, [f32; 2], Vec<[i32; 4]>, objcol::StampReport)>, Box<dyn std::error::Error>> {
    let files = d2r_assets::gamefiles::require();
    let table = ObjectCollisionTable::parse(&files.read("data/global/excel/objects.txt")?)?;
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(3101), 0, &[1, 2], &opts)?;
    let start = j.level_start_hd(1).ok_or("no camp start")?;
    let rects: Vec<[i32; 4]> = j.levels.iter().map(|l| [l.offset_tiles[0], l.offset_tiles[1], l.offset_tiles[0] + l.size_tiles[0], l.offset_tiles[1] + l.size_tiles[1]]).collect();
    let engine = WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default());
    let mut grid = CollisionGrid::from_bmcol(&engine.piece_gate(0)?.to_bmcol())?;
    let spawns: Vec<_> = j
        .plan
        .preset_units
        .iter()
        .filter(|u| u.unit_type == 2 && u.objects_record.is_some())
        .map(|u| ObjectSpawn { record: u.objects_record.unwrap(), cell: [u.subtile[0] as i64, u.subtile[1] as i64], mode: 0 })
        .collect();
    let stamped = objcol::stamp_spawned(&mut grid, &table, spawns.iter().copied());
    Ok(Some((grid, start, rects, stamped)))
}

/// Walk a plan as the play layer does (0.25 HD per frame) until it is done; the player never
/// stands in a blocked cell. Returns the end cell and the walk.
fn drive(grid: &CollisionGrid, mut w: path::PlayerWalk, from: Cell, mut on_cell: impl FnMut(Cell)) -> (Cell, path::PlayerWalk) {
    let free = |c: Cell| !path::blocked(grid, c, path::PLAYER_SIZE, mask::PLAYER_PATH);
    let mut pos = path::centre_of(from);
    for _ in 0..40_000 {
        match w.step(grid, pos, 0.25) {
            Some(q) => pos = q,
            None if w.done() => return (path::cell_of(pos), w),
            None => {}
        }
        let c = path::cell_of(pos);
        assert!(free(c), "{from:?}: walked into {c:?} ({:?} {:?})", w.path.route, w.path.points);
        on_cell(c);
    }
    panic!("walk from {from:?} did not end: {w:?}");
}

#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn player_clicks_through_the_camp_gate() -> Result<(), Box<dyn std::error::Error>> {
    let endless = root().join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain");
    assert!(endless.is_dir(), "missing private input: pipeline17 terrain {}", endless.display());
    let Some((grid, start, rects, stamped)) = camp_and_moor()? else { return Ok(()) };
    let (w, h) = (grid.width as i32, grid.height as i32);
    let free = |c: Cell| !path::blocked(&grid, c, path::PLAYER_SIZE, mask::PLAYER_PATH);
    let camp_start = path::cell_of(start);
    assert!(free(camp_start), "camp start {camp_start:?} blocked for the player");

    // Player component of the camp start (8-connected) and its camp -> moor crossings (the gate).
    let level_of = |c: Cell| rects.iter().position(|r| (r[0] * 5..r[2] * 5).contains(&c[0]) && (r[1] * 5..r[3] * 5).contains(&c[1]));
    let idx = |c: Cell| (c[1] * w + c[0]) as usize;
    let mut seen = vec![false; (w * h) as usize];
    let mut q = VecDeque::from([camp_start]);
    seen[idx(camp_start)] = true;
    let mut crossing: Vec<Cell> = vec![];
    while let Some(c) = q.pop_front() {
        for d in [[1, 0], [-1, 0], [0, 1], [0, -1], [1, 1], [1, -1], [-1, 1], [-1, -1]] {
            let n = [c[0] + d[0], c[1] + d[1]];
            if n[0] < 0 || n[1] < 0 || n[0] >= w || n[1] >= h || seen[idx(n)] || !free(n) {
                continue;
            }
            if level_of(c) == Some(0) && level_of(n) == Some(1) {
                crossing.push(n);
            }
            seen[idx(n)] = true;
            q.push_back(n);
        }
    }
    assert!(!crossing.is_empty(), "camp and moor are not connected for the player");
    crossing.sort();
    let gate = crossing[crossing.len() / 2];
    let near_crossing = |c: Cell| crossing.iter().any(|g| (g[0] - c[0]).abs().max((g[1] - c[1]).abs()) <= 1);
    eprintln!("seed 3101: grid {w}x{h}, {} crossing cells, gate cell {gate:?}, objects {stamped:?}", crossing.len());
    if std::env::var("PATH_DUMP").is_ok() {
        for z in gate[1] - 30..=gate[1] + 30 {
            let row: String = (gate[0] - 40..=gate[0] + 40)
                .map(|x| {
                    let c = [x, z];
                    if crossing.contains(&c) { 'g' } else if !free(c) { '#' } else if level_of(c) == Some(0) { 'c' } else { '.' }
                })
                .collect();
            eprintln!("{z:4} {row}");
        }
    }

    // Pairs: camp cell and moor cell, both 3..16 sub-tiles from the gate cell (Chebyshev), in the start
    // component, at most 18 apart, the straight line blocked: "stand before the gate, click across".
    let ring = |lvl: usize| -> Vec<Cell> {
        let mut v = vec![];
        for dz in -16..=16 {
            for dx in -16..=16 {
                let c = [gate[0] + dx, gate[1] + dz];
                let r = dx.abs().max(dz.abs());
                if (3..=16).contains(&r) && c[0] >= 0 && c[1] >= 0 && c[0] < w && c[1] < h && seen[idx(c)] && level_of(c) == Some(lvl) {
                    v.push(c);
                }
            }
        }
        v
    };
    let (camp, moor) = (ring(0), ring(1));
    let (mut pairs, mut reached, mut by_astar, mut through, mut stops, mut replans) = (0, 0, 0, 0, 0, 0);
    let mut first_stop = None;
    let mut worst_nodes = 0;
    for &a in &camp {
        for &b in &moor {
            let (dx, dz) = (a[0] - b[0], a[1] - b[1]);
            if dx * dx + dz * dz > 18 * 18 || path::ray_trace(&grid, a, b, path::PLAYER_SIZE, mask::PLAYER_PATH).0 {
                continue;
            }
            for (from, to) in [(a, b), (b, a)] {
                pairs += 1;
                let p = path::player_path(&grid, from, to);
                worst_nodes = worst_nodes.max(p.expanded);
                // Walk it as the play layer does (0.25 HD steps): the player never stands in a
                // blocked cell; a step collision (source Step.cpp) stops the walk.
                let mut crossed = false;
                let plan = path::PlayerWalk::plan_with(&grid, path::centre_of(from), path::centre_of(to), false);
                let (end, w) = drive(&grid, plan, from, |c| crossed |= near_crossing(c));
                stops += w.stopped as usize;
                replans += w.replans as usize;
                if w.stopped && first_stop.is_none() {
                    first_stop = Some((from, to, end, p.route, p.points.clone()));
                }
                let arrived = end == to;
                reached += arrived as usize;
                by_astar += (arrived && p.route == PlayerRoute::AStar) as usize;
                through += (arrived && crossed) as usize;
            }
        }
    }
    eprintln!("player clicks across the gate: {pairs} clicks (blocked straight line), {reached} walked to the target ({by_astar} by A*, {through} through the gate cells), {replans} source re-plans after a step collision, {stops} stopped (first {first_stop:?}); most cost {worst_nodes}");
    assert!(pairs > 0, "no blocked click across the gate");
    // The user's case: on the moor 3 sub-tiles before the wall, 10 beside the gate cell, a click 10
    // sub-tiles straight across into the camp.
    let (from, to) = ([gate[0] - 10, gate[1] + 3], [gate[0] - 10, gate[1] - 7]);
    let p = path::player_path(&grid, from, to);
    eprintln!("user case {from:?} -> {to:?} (free {} {}): {:?} reached {} points {:?} cost {}", free(from), free(to), p.route, p.reached, p.points, p.expanded);
    assert!(by_astar > 0 && through > 0, "no click goes through the gate");
    Ok(())
}

/// path order 3: far clicks straight across the moor's real small obstacles (rocks, stones,
/// trees: isolated player-blocking blobs of at most 6x6 sub-tiles with a free ring of 3 around them),
/// 20 sub-tiles before to 20 behind along x, z and both diagonals, straight line blocked. Source
/// path (host policy off) and the far detour host policy (on).
#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn far_clicks_across_moor_rocks_and_trees() -> Result<(), Box<dyn std::error::Error>> {
    let endless = root().join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain");
    assert!(endless.is_dir(), "missing private input: pipeline17 terrain {}", endless.display());
    let Some((grid, _start, rects, _)) = camp_and_moor()? else { return Ok(()) };
    let (w, h) = (grid.width as i32, grid.height as i32);
    let raw = |c: Cell| c[0] < 0 || c[1] < 0 || c[0] >= w || c[1] >= h || path::PathGrid::mask(&grid, c) & mask::PLAYER_PATH != 0;
    let free = |c: Cell| !path::blocked(&grid, c, path::PLAYER_SIZE, mask::PLAYER_PATH);
    let moor = rects[1];
    let (x0, z0, x1, z1) = (moor[0] * 5 + 25, moor[1] * 5 + 25, moor[2] * 5 - 25, moor[3] * 5 - 25);
    let idx = |c: Cell| (c[1] * w + c[0]) as usize;
    let mut seen = vec![false; (w * h) as usize];
    let mut blobs = vec![];
    for z in z0..z1 {
        for x in x0..x1 {
            if seen[idx([x, z])] || !raw([x, z]) {
                continue;
            }
            let mut comp = vec![[x, z]];
            seen[idx([x, z])] = true;
            let mut i = 0;
            while i < comp.len() && comp.len() <= 64 {
                let c = comp[i];
                i += 1;
                for d in [[1, 0], [-1, 0], [0, 1], [0, -1], [1, 1], [1, -1], [-1, 1], [-1, -1]] {
                    let n = [c[0] + d[0], c[1] + d[1]];
                    if raw(n) && !seen[idx(n)] {
                        seen[idx(n)] = true;
                        comp.push(n);
                    }
                }
            }
            let (bx0, bx1) = (comp.iter().map(|c| c[0]).min().unwrap(), comp.iter().map(|c| c[0]).max().unwrap());
            let (bz0, bz1) = (comp.iter().map(|c| c[1]).min().unwrap(), comp.iter().map(|c| c[1]).max().unwrap());
            if comp.len() > 64 || bx1 - bx0 >= 6 || bz1 - bz0 >= 6 {
                continue;
            }
            let ring_free = (bz0 - 3..=bz1 + 3).all(|zz| (bx0 - 3..=bx1 + 3).all(|xx| (xx >= bx0 && xx <= bx1 && zz >= bz0 && zz <= bz1) || !raw([xx, zz])));
            if ring_free {
                blobs.push(([(bx0 + bx1) / 2, (bz0 + bz1) / 2], [bx1 - bx0 + 1, bz1 - bz0 + 1]));
            }
        }
    }
    let (mut clicks, mut src_arrived, mut pol_arrived, mut detours) = (0, 0, 0, 0);
    let mut src_stuck_example = None;
    let mut pol_miss = vec![];
    for &(c, size) in &blobs {
        for d in [[1, 0], [0, 1], [1, 1], [1, -1]] {
            for sgn in [1, -1] {
                let (from, to) = ([c[0] - sgn * 20 * d[0], c[1] - sgn * 20 * d[1]], [c[0] + sgn * 20 * d[0], c[1] + sgn * 20 * d[1]]);
                if !free(from) || !free(to) || path::ray_trace(&grid, from, to, path::PLAYER_SIZE, mask::PLAYER_PATH).0 {
                    continue;
                }
                clicks += 1;
                let near = |e: Cell| path::source_distance(e, to) <= 1;
                let (e0, _) = drive(&grid, path::PlayerWalk::plan_with(&grid, path::centre_of(from), path::centre_of(to), false), from, |_| {});
                src_arrived += near(e0) as usize;
                if !near(e0) && src_stuck_example.is_none() {
                    src_stuck_example = Some((c, size, from, to, e0));
                }
                let (e1, w1) = drive(&grid, path::PlayerWalk::plan_with(&grid, path::centre_of(from), path::centre_of(to), true), from, |_| {});
                pol_arrived += near(e1) as usize;
                detours += w1.detours as usize;
                if !near(e1) {
                    pol_miss.push((c, size, from, to, e1));
                }
            }
        }
    }
    eprintln!(
        "moor obstacles: {} isolated blobs, {clicks} far clicks across them; source path arrives {src_arrived} (first stuck {src_stuck_example:?}); far detour host policy arrives {pol_arrived} ({detours} detour legs), misses {:?}",
        blobs.len(),
        &pol_miss[..pol_miss.len().min(5)]
    );
    // Each miss against an unlimited search (20000 nodes): reachable at all, and how long the way is.
    for &(c, size, from, to, e) in &pol_miss {
        let full = path::find_path_masked(&grid, from, to, path::PLAYER_SIZE, mask::PLAYER_PATH, 20_000);
        let len: f64 = std::iter::once(from).chain(full.points.iter().copied()).collect::<Vec<_>>().windows(2).map(|w| (((w[1][0] - w[0][0]).pow(2) + (w[1][1] - w[0][1]).pow(2)) as f64).sqrt()).sum();
        let straight = (((to[0] - from[0]).pow(2) + (to[1] - from[1]).pow(2)) as f64).sqrt();
        eprintln!("miss blob {c:?} {size:?} {from:?} -> {to:?} end {e:?}: full search reached {} length {len:.0} (straight {straight:.0}) points {}", full.reached, full.points.len());
        // A miss is only allowed where the way round is a long detour (more than 10 % over the
        // straight line: several obstacles or a pocket), beyond the 200 source A* nodes per leg.
        assert!(!full.reached || len > 1.1 * straight, "far detour host policy misses a short way round: {c:?} {from:?} -> {to:?} end {e:?}");
        if std::env::var("PATH_DUMP").is_ok() {
            for z in from[1].min(to[1]) - 4..=from[1].max(to[1]) + 4 {
                let row: String = (from[0].min(to[0]) - 4..=from[0].max(to[0]) + 4)
                    .map(|x| {
                        let q = [x, z];
                        if q == from { 'S' } else if q == to { 'T' } else if q == e { 'E' } else if raw(q) { '#' } else if !free(q) { '+' } else { '.' }
                    })
                    .collect();
                eprintln!("{z:4} {row}");
            }
        }
    }
    assert!(clicks > 0, "no isolated obstacle on the moor");
    assert!(pol_arrived > src_arrived && pol_arrived * 100 >= clicks * 99, "far detour host policy arrives {pol_arrived} of {clicks}");
    Ok(())
}
