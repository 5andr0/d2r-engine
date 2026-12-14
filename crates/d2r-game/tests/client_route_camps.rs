//! Check waypoint approaches on two Rogue Encampment layouts with preset and wild objects stamped.
//! A straight run can stop at a wall. Replanning from each leg's endpoint must bring every start
//! within four sub-tiles of the waypoint in Chebyshev distance.
use d2r_game::click_path::{self, ClickEnd, click_end};
use d2r_game::client_route::{self, client_route, route_legs};
use d2r_game::objcol;
use d2r_game::path::{self, Cell, PathGrid};
use d2r_game::walkability::CollisionGrid;
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use d2r_map::generation::window_producer::{EngineConfig, ProducerInputs, WindowEngine, variation_factory};
use d2r_map::generation::window_packets::RingOutputs;
use d2r_map::generation::window_producer::TerrainCompute;
use d2r_map::generation::world::WorldConfig;
use std::path::PathBuf;
use std::sync::Arc;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

/// The collision gate needs no terrain compute (the original ring outputs feed heights only): every packet is refused.
struct NoTerrain;
impl TerrainCompute for NoTerrain {
    fn compute(&self, _packet: &[u8]) -> d2r_map::generation::window_producer::Result<RingOutputs> {
        Err(d2r_map::generation::window_producer::ProducerError::Unresolved("client_route test: no terrain compute".into()))
    }
    fn label(&self) -> String {
        "client_route test: none".into()
    }
}

/// The plan collision of a connected game's camp and moor, and the plan origin (act sub-tiles).
fn camp(files: &d2r_assets::gamefiles::GameFiles, seed: u32) -> Result<(CollisionGrid, [i32; 2], String), Box<dyn std::error::Error>> {
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(NoTerrain))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(seed), 0, &[1, 2], &opts)?;
    let p = j.plan.clone();
    let engine = WindowEngine::new(inputs.with_plan(j.plan)?, EngineConfig::default());
    let gate = engine.piece_gate(0)?;
    assert_eq!(gate.origin, [0, 0], "plan collision origin");
    let mut grid = CollisionGrid::from_bmcol(&gate.to_bmcol())?;
    let read = |rel: &str| -> Result<Vec<u8>, String> {
        files.read(rel).map_err(|e| format!("{rel}: {}", e.0))
    };
    let presets = p.preset_units.iter().filter(|u| u.unit_type == 2).filter_map(|u| u.objects_record.map(|r| (r, u.subtile)));
    let o = d2r_map::generation::world::ORIGIN_TILE;
    let wild = p.wild.units.iter().filter(|u| u.unit_type == 2).map(|u| (u.id, [(u.room[0] as i64 - o[0]) * 5 + u.subtile[0] as i64, (u.room[1] as i64 - o[1]) * 5 + u.subtile[1] as i64]));
    let (pr, wr) = objcol::stamp_plan_objects(&mut grid, &read("data/global/excel/objects.txt")?, &read("data/global/excel/objpreset.txt")?, p.act as u32, presets, wild)?;
    let origin = [p.origin_tiles[0] * 5, p.origin_tiles[1] * 5];
    Ok((grid, origin, format!("presets {} blocking, wild {} blocking", pr.blocked, wr.blocked)))
}

fn cheb(a: Cell, b: Cell) -> i32 {
    (a[0] - b[0]).abs().max((a[1] - b[1]).abs())
}

/// The server's walk of one run (source player path, step collision re-plans, no host detour): the end cell.
fn server_walk(grid: &(impl PathGrid + ?Sized), from: Cell, to: Cell) -> Cell {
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

/// Map seed, two starts and the waypoint, all positions in act sub-tiles.
const CAMPS: [(u32, [Cell; 2], Cell); 2] = [
    (0x4485_a4f2, [[4863, 5653], [4872, 5644]], [4884, 5629]),
    (0x6534_c6fb, [[5153, 4228], [5163, 4220]], [5179, 4209]),
];

#[test]
fn camp_routes_reach_the_waypoint() -> Result<(), Box<dyn std::error::Error>> {
    let files = d2r_assets::gamefiles::require();
    assert!(client_route::on());
    let mut verdicts = Vec::new();
    for (seed, starts, waypoint) in CAMPS {
        let (grid, origin, stamps) = camp(&files, seed)?;
        let plan = |a: [i32; 2]| [a[0] - origin[0], a[1] - origin[1]];
        let act = |c: Cell| [c[0] + origin[0], c[1] + origin[1]];
        let wp = plan(waypoint);
        println!("seed {seed:#010x}, plan origin {origin:?} sub-tiles, {stamps}; waypoint {waypoint:?} = plan {wp:?}, blocked {}", path::blocked(&grid, wp, path::PLAYER_SIZE, path::mask::PLAYER_PATH));
        for start in starts {
            let from = plan(start);
            let straight = server_walk(&grid, from, wp);
            let r = client_route(&grid, from, wp);
            let legs = route_legs(&grid, &r);
            // the script: plan from each confirmed cell, the server walks each leg
            let mut here = from;
            let mut walked = vec![act(here)];
            for _ in 0..30 {
                if cheb(here, wp) <= 4 {
                    break;
                }
                let Some((leg, _)) = client_route(&grid, here, wp).leg else { break };
                let next = server_walk(&grid, here, leg);
                if next == here {
                    break;
                }
                here = next;
                walked.push(act(here));
            }
            let line = format!(
                "seed {seed:#010x} from {start:?}: straight run ends at {:?} ({} from the waypoint); route {} cells, {} A* nodes, direct {}, reached {}, end {:?}; legs {:?}; script walk {:?} ({} from the waypoint)",
                act(straight), cheb(straight, wp), r.cells.len(), r.nodes, r.direct, r.reached, act(r.end), legs.iter().map(|c| act(*c)).collect::<Vec<_>>(), walked, cheb(here, wp)
            );
            println!("{line}");
            verdicts.push((cheb(straight, wp) > 4, cheb(here, wp) <= 4, line));
        }
    }
    let stalled = verdicts.iter().filter(|v| v.0).count();
    println!("straight runs short of the operate range: {stalled}/{}", verdicts.len());
    for (_, arrived, line) in &verdicts {
        assert!(arrived, "the route did not reach the operate range: {line}");
    }
    assert!(stalled >= 1, "no start reproduces a straight run stopping short of the waypoint");
    Ok(())
}

/// A click sends the local path endpoint, which the server walk must reach within one sub-tile.
/// At a wall the endpoint can differ from the cursor (`CLIENT_MovePlayerToPosition`).
/// A failed `PATH_CalculatePath` with no free step sends nothing.
#[test]
fn a_click_on_the_camp_waypoint_sends_the_wall_face() -> Result<(), Box<dyn std::error::Error>> {
    let files = d2r_assets::gamefiles::require();
    assert!(click_path::on());
    let mut moved = 0;
    for (seed, starts, waypoint) in CAMPS {
        let (grid, origin, _) = camp(&files, seed)?;
        let plan = |a: [i32; 2]| [a[0] - origin[0], a[1] - origin[1]];
        let act = |c: Cell| [c[0] + origin[0], c[1] + origin[1]];
        let wp = plan(waypoint);
        for start in starts {
            let from = plan(start);
            let cursor_end = server_walk(&grid, from, wp);
            let r = click_end(&grid, from, wp);
            let ClickEnd::Send { end, route, reached } = r else {
                println!(
                    "seed {seed:#010x} click from {start:?} on the waypoint {waypoint:?}: {r:?}, nothing sent (direct walk ends at {:?})",
                    act(cursor_end)
                );
                assert!(matches!(r, ClickEnd::Refused(_)), "seed {seed:#010x} from {start:?}: the start is blocked on the plan collision: {r:?}");
                assert_eq!(cursor_end, from, "seed {seed:#010x} from {start:?}: a refused click moved the direct walk");
                continue;
            };
            let landed = server_walk(&grid, from, end);
            println!(
                "seed {seed:#010x} click from {start:?} on the waypoint {waypoint:?}: sends {:?} ({route:?}, reached {reached}); the server lands at {:?} for the click end, at {:?} for the cursor point",
                act(end), act(landed), act(cursor_end)
            );
            assert!(cheb(landed, end) <= 1, "seed {seed:#010x} from {start:?}: the server's walk does not reach the sent point {:?} (lands {:?})", act(end), act(landed));
            moved += usize::from(end != wp);
        }
    }
    assert!(moved >= 1, "no stall start sends a point other than the cursor");
    Ok(())
}
