//! The Arcane Sanctuary (level 74) plan collision of the b29 game (map seed
//! 0x28ee54ff, difficulty 0). The connected client's route from the Sanctuary centre toward the Summoner's tome
//! reached only the cells around the centre, and the cell the server's pad left the hero on had 15 route nodes.
//! Cause: the HOST POLICY global route allowed a diagonal step only past two pattern-free sides; the walkway joints
//! are one pattern-free cell wide on a diagonal staircase (the corner cells carry no collision bit). The source A*
//! tests the pattern only (`path::find_path_masked`), and so does the route now (`D2R_ROUTE_DIAGONAL_PATTERN`).
//! The test drives the route as the cast script does (a leg, the server's source player walk of it, plan again) from
//! each logged cell to the tome, and checks the two-free-sides component still excludes it (the b29 stall).
//! GameFiles test (`D2R_GAME_FILES`). CPU only.
use d2r_game::client_route::{self, client_route};
use d2r_game::objcol;
use d2r_game::path::{self, Cell, PathGrid};
use d2r_game::walkability::CollisionGrid;
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use d2r_map::generation::window_packets::RingOutputs;
use d2r_map::generation::window_producer::{EngineConfig, ProducerInputs, TerrainCompute, WindowEngine, variation_factory};
use d2r_map::generation::world::WorldConfig;
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

struct NoTerrain;
impl TerrainCompute for NoTerrain {
    fn compute(&self, _packet: &[u8]) -> d2r_map::generation::window_producer::Result<RingOutputs> {
        Err(d2r_map::generation::window_producer::ProducerError::Unresolved("arcane probe: no terrain compute".into()))
    }
    fn label(&self) -> String {
        "arcane probe: none".into()
    }
}

fn free(grid: &impl PathGrid, c: Cell) -> bool {
    !path::blocked(grid, c, path::PLAYER_SIZE, path::mask::PLAYER_PATH)
}

/// The route search's neighbourhood (8 neighbours, a diagonal only past two free sides) inside a box.
fn component(grid: &impl PathGrid, from: Cell, lo: Cell, hi: Cell) -> HashSet<Cell> {
    let inside = |c: Cell| c[0] >= lo[0] && c[1] >= lo[1] && c[0] <= hi[0] && c[1] <= hi[1];
    let open = |c: Cell| inside(c) && free(grid, c);
    let mut seen = HashSet::new();
    if !open(from) {
        return seen;
    }
    let mut q = VecDeque::from([from]);
    seen.insert(from);
    while let Some(c) = q.pop_front() {
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let n = [c[0] + dx, c[1] + dz];
            if !open(n) || seen.contains(&n) {
                continue;
            }
            if dx != 0 && dz != 0 && !(open([c[0] + dx, c[1]]) && open([c[0], c[1] + dz])) {
                continue;
            }
            seen.insert(n);
            q.push_back(n);
        }
    }
    seen
}

/// The server's walk of one run (source player path, step collision re-plans): the end cell.
fn server_walk(grid: &impl PathGrid, from: Cell, to: Cell) -> Cell {
    let mut w = path::PlayerWalk::plan_with(grid, path::centre_of(from), path::centre_of(to), false);
    let mut pos = path::centre_of(from);
    for _ in 0..100_000 {
        match w.step(grid, pos, 0.5) {
            Some(q) => pos = q,
            None if w.done() => break,
            None => {}
        }
    }
    path::cell_of(pos)
}

fn cheb(a: Cell, b: Cell) -> i32 {
    (a[0] - b[0]).abs().max((a[1] - b[1]).abs())
}

#[test]
fn arcane_b29_route_reaches_the_tome() -> Result<(), Box<dyn std::error::Error>> {
    let files = d2r_assets::gamefiles::require();
    if !client_route::on() || !client_route::diagonal_pattern_on() {
        eprintln!("skipped: D2R_CLIENT_ROUTE=0 or D2R_ROUTE_DIAGONAL_PATTERN=0");
        return Ok(());
    }
    let root = root();
    // The level's preset tiles come from the install storage (an offline mirror without the Arcane DS1 files fails),
    // the producer tables from the repository (`D2R_WINDOW_FIXTURE_ROOT`).
    let built = (|| -> Result<_, Box<dyn std::error::Error>> {
        let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(NoTerrain))?;
        let mut g = SeedGenerator::open(&root)?;
        let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
        let j = g.joined_plan(UserSeed::CommandLine(0x28ee_54ff), 0, &[74], &opts)?;
        let p = j.plan.clone();
        let engine = WindowEngine::new(inputs.with_plan(j.plan)?, EngineConfig::default());
        let gate = engine.piece_gate(0)?;
        Ok((p, CollisionGrid::from_bmcol(&gate.to_bmcol())?))
    })();
    let (p, mut grid) = built.map_err(|e| format!("the level 74 plan did not build on the installed game files: {e}"))?;
    let read = |rel: &str| -> Result<Vec<u8>, String> { files.read(rel).map(|b| b.to_vec()).map_err(|e| format!("{rel}: {}", e.0)) };
    let presets: Vec<_> = p.preset_units.iter().filter(|u| u.unit_type == 2).filter_map(|u| u.objects_record.map(|r| (r, u.subtile))).collect();
    let o = d2r_map::generation::world::ORIGIN_TILE;
    let wild = p.wild.units.iter().filter(|u| u.unit_type == 2).map(|u| (u.id, [(u.room[0] as i64 - o[0]) * 5 + u.subtile[0] as i64, (u.room[1] as i64 - o[1]) * 5 + u.subtile[1] as i64]));
    let (pr, _) = objcol::stamp_plan_objects(&mut grid, &read("data/global/excel/objects.txt")?, &read("data/global/excel/objpreset.txt")?, p.act as u32, presets.iter().copied(), wild)?;
    let origin = [p.origin_tiles[0] as i32 * 5, p.origin_tiles[1] as i32 * 5];
    let plan = |a: [i32; 2]| [a[0] - origin[0], a[1] - origin[1]];
    let act = |c: Cell| [c[0] + origin[0], c[1] + origin[1]];
    println!("level 74 plan origin {origin:?}, grid {}x{}, {} preset objects blocking", grid.width, grid.height, pr.blocked);
    // The Summoner's tome (objects.txt 357) as the b29 script aimed it.
    let tome = plan([25866, 5431]);
    let lo = [0, 0];
    let hi = [grid.width as i32 - 1, grid.height as i32 - 1];
    // (start, walks to the tome): the centre (the waypoint arrival) and the landing of the hovered pad's press (the
    // pad of record 192 at (25475, 5512)) walk to it; the hovered pad's own walkway (record 192 at (25421, 5517); the
    // b29 stall cells after the teleport hops back) ends at that pad over void, a walkway only the pad reaches.
    let starts = [([25448, 5448], true), ([25473, 5512], true), ([25427, 5517], false), ([25453, 5523], false), ([25441, 5526], false)];
    let mut lines = Vec::new();
    for (start, walks) in starts {
        let from = plan(start);
        let old = component(&grid, from, lo, hi);
        let mut here = from;
        let mut walked = vec![act(here)];
        for _ in 0..80 {
            if cheb(here, tome) <= 4 {
                break;
            }
            let Some((leg, _)) = client_route(&grid, here, tome).leg else { break };
            let next = server_walk(&grid, here, leg);
            if next == here {
                break;
            }
            here = next;
            walked.push(act(here));
        }
        let line = format!(
            "from {start:?}: two-free-sides component {} cells (tome inside {}); route walk {} legs, ends {:?} ({} from the tome)",
            old.len(), old.contains(&tome), walked.len() - 1, act(here), cheb(here, tome)
        );
        println!("{line}");
        lines.push((start, walks, old.contains(&tome), cheb(here, tome) <= 4, line));
    }
    for (start, walks, old_in, arrived, line) in &lines {
        assert!(!old_in, "{start:?}: the two-free-sides rule reaches the tome (the b29 stall is not reproduced): {line}");
        assert_eq!(arrived, walks, "{start:?}: the route walk to the tome: {line}");
    }
    Ok(())
}
