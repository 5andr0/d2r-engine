//! Explore a return route through the Rogue Encampment entrance. Compare the first leg of each
//! route with the replanning walk and the movement model on the stamped camp and moor grid.
//! Vary a guard's position and size to find placements that alternate between two destinations.
use d2r_game::client_route::{self, client_route, route_legs};
use d2r_game::objcol;
use d2r_game::path::{self, Cell, PathGrid};
use d2r_game::walkability::CollisionGrid;
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use d2r_map::generation::window_packets::RingOutputs;
use d2r_map::generation::window_producer::{EngineConfig, ProducerInputs, TerrainCompute, WindowEngine, variation_factory};
use d2r_map::generation::world::WorldConfig;
use std::path::PathBuf;
use std::sync::Arc;

const SEED: u32 = 1_781_797_735;
const BOX_LO: [i32; 2] = [6095, 4972];
const BOX_HI: [i32; 2] = [6175, 5015];
const HOME: [i32; 2] = [6124, 4925];

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

struct NoTerrain;
impl TerrainCompute for NoTerrain {
    fn compute(&self, _packet: &[u8]) -> d2r_map::generation::window_producer::Result<RingOutputs> {
        Err(d2r_map::generation::window_producer::ProducerError::Unresolved("home probe: no terrain compute".into()))
    }
    fn label(&self) -> String {
        "home probe: none".into()
    }
}

/// (stamped plan collision, plan origin in act sub-tiles, stamp summary).
fn camp(files: &d2r_assets::gamefiles::GameFiles, seed: u32) -> Result<(CollisionGrid, [i32; 2], String), Box<dyn std::error::Error>> {
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(NoTerrain))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(seed), 0, &[1, 2], &opts)?;
    let p = j.plan.clone();
    let engine = WindowEngine::new(inputs.with_plan(j.plan)?, EngineConfig::default());
    let gate = engine.piece_gate(0)?;
    let mut grid = CollisionGrid::from_bmcol(&gate.to_bmcol())?;
    let read = |rel: &str| -> Result<Vec<u8>, String> {
        files.read(rel).map_err(|e| format!("{rel}: {}", e.0))
    };
    let presets = p.preset_units.iter().filter(|u| u.unit_type == 2).filter_map(|u| u.objects_record.map(|r| (r, u.subtile)));
    let o = d2r_map::generation::world::ORIGIN_TILE;
    let wild = p.wild.units.iter().filter(|u| u.unit_type == 2).map(|u| (u.id, [(u.room[0] as i64 - o[0]) * 5 + u.subtile[0] as i64, (u.room[1] as i64 - o[1]) * 5 + u.subtile[1] as i64]));
    let (pr, wr) = objcol::stamp_plan_objects(&mut grid, &read("data/global/excel/objects.txt")?, &read("data/global/excel/objpreset.txt")?, p.act as u32, presets, wild)?;
    let origin = [p.origin_tiles[0] as i32 * 5, p.origin_tiles[1] as i32 * 5];
    Ok((grid, origin, format!("gate origin {:?}, presets {} blocking, wild {} blocking", gate.origin, pr.blocked, wr.blocked)))
}

fn cheb(a: Cell, b: Cell) -> i32 {
    (a[0] - b[0]).abs().max((a[1] - b[1]).abs())
}

fn free(grid: &impl PathGrid, c: Cell) -> bool {
    !path::blocked(grid, c, path::PLAYER_SIZE, path::mask::PLAYER_PATH)
}

/// The server's source player walk of one 0x03 (`path::PlayerWalk`, the replanning walk).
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

/// Rows of the box: `#` a raw collision bit in the player path mask, `+` free of bits but refused by the pattern,
/// `.` pattern-free; marks over them.
fn dump(grid: &impl PathGrid, origin: [i32; 2], marks: &[([i32; 2], char)]) -> String {
    let mut out = format!("      x {}..{}\n", BOX_LO[0], BOX_HI[0]);
    for y in BOX_LO[1]..=BOX_HI[1] {
        out.push_str(&format!("{y} "));
        for x in BOX_LO[0]..=BOX_HI[0] {
            let c = [x - origin[0], y - origin[1]];
            let ch = if let Some((_, m)) = marks.iter().find(|(a, _)| *a == [x, y]) {
                *m
            } else if grid.mask(c) & path::mask::PLAYER_PATH != 0 {
                '#'
            } else if !free(grid, c) {
                '+'
            } else {
                '.'
            };
            out.push(ch);
        }
        out.push('\n');
    }
    out
}

#[test]
fn camp_entrance_home_stall() -> Result<(), Box<dyn std::error::Error>> {
    let files = d2r_assets::gamefiles::require();
    assert!(client_route::on());
    let (grid, origin, stamps) = camp(&files, SEED).map_err(|e| format!("the camp plan did not build on the installed game files: {e}"))?;
    // D2R_HOME_DUMP writes u32 width and height, i32 origin x and y, then row-major u16 flags.
    if let Some(path) = std::env::var_os("D2R_HOME_DUMP") {
        let mut b = Vec::new();
        b.extend_from_slice(&grid.width.to_le_bytes());
        b.extend_from_slice(&grid.height.to_le_bytes());
        b.extend_from_slice(&origin[0].to_le_bytes());
        b.extend_from_slice(&origin[1].to_le_bytes());
        for f in &grid.flags {
            b.extend_from_slice(&f.to_le_bytes());
        }
        std::fs::write(&path, b)?;
        println!("dumped the stamped camp grid {}x{} to {:?}", grid.width, grid.height, path);
    }
    let plan = |a: [i32; 2]| [a[0] - origin[0], a[1] - origin[1]];
    let act = |c: Cell| [c[0] + origin[0], c[1] + origin[1]];
    let target = plan(HOME);
    // Sample starts and route destinations in act sub-tiles.
    let heroes: [[i32; 2]; 5] = [[6111, 5022], [6118, 5008], [6123, 5002], [6137, 5002], [6140, 5002]];
    let legs: [[i32; 2]; 4] = [[6146, 4995], [6146, 4996], [6138, 4985], [6138, 5002]];
    let mut marks: Vec<([i32; 2], char)> = heroes.iter().map(|h| (*h, 'H')).collect();
    marks.extend(legs.iter().map(|l| (*l, 'L')));
    println!("plan origin {origin:?}, {stamps}; home {HOME:?} free {}", free(&grid, target));
    println!("stamped (H hero cells, L legs and sends):\n{}", dump(&grid, origin, &marks));
    for h in heroes.iter().chain(legs.iter()) {
        let c = plan(*h);
        println!("  cell {h:?}: mask {:#06x}, pattern-free {}", grid.mask(c), free(&grid, c));
    }
    // the client route from each start, its legs, and the first leg walked by the server and the movement model
    let planner = d2r_game::click_path::WalkPlanner { grid: Arc::new(grid.clone()), origin: [origin[0] as i64, origin[1] as i64] };
    let model = |from: [i32; 2], to: [i32; 2]| -> (Option<[u16; 2]>, String) {
        match planner.server_object_walk([from[0] as u16, from[1] as u16], [to[0] as u16, to[1] as u16], 0x1c09, 0x1c09, &[], 2304, None, None) {
            None => (None, "start blocked".into()),
            Some((p, stop)) => {
                let end = stop.as_ref().map(|s| s.stand).or(p.points.last().copied());
                (end, format!("{:?} reached {} points {:?} stop {:?}", p.route, p.reached, p.points, stop))
            }
        }
    };
    for h in heroes {
        let from = plan(h);
        let r = client_route(&grid, from, target);
        let ls: Vec<_> = route_legs(&grid, &r).iter().map(|c| act(*c)).collect();
        let leg = r.leg.map(|(c, k)| (act(c), k));
        let walk = r.leg.map(|(c, _)| act(server_walk(&grid, from, c)));
        let m = r.leg.map(|(c, _)| model(h, act(c)));
        println!("route from {h:?}: {} cells, reached {}, direct {}, leg {leg:?}, legs {ls:?}; server walk of the leg ends {walk:?}; model {m:?}", r.cells.len(), r.reached, r.direct);
    }
    for (from, to) in [([6123, 5002], [6146, 4996]), ([6137, 5002], [6138, 4985]), ([6140, 5002], [6138, 4985]), ([6139, 5002], [6138, 4985]), ([6140, 5002], [6138, 5002])] {
        let walk = act(server_walk(&grid, plan(from), plan(to)));
        let (end, how) = model(from, to);
        println!("send {from:?} -> {to:?}: server walk ends {walk:?}; model end {end:?}: {how}");
    }
    // Compare predicted and simulated endpoints, replanning from each simulated stop.
    let mut drives = Vec::new();
    for start in heroes {
        let mut here = start;
        let mut sends = Vec::new();
        let mut repeats = 0;
        for _ in 0..60 {
            if cheb(plan(here), target) <= 4 {
                break;
            }
            let Some((leg, _)) = client_route(&grid, plan(here), target).leg else { break };
            let to = act(leg);
            let Some(end) = model(here, to).0 else { break };
            let end = [i32::from(end[0]), i32::from(end[1])];
            let walked = act(server_walk(&grid, plan(here), leg));
            sends.push((to, end, walked));
            let next = walked;
            if next == here {
                repeats += 1;
                if repeats >= 3 {
                    break;
                }
            } else {
                repeats = 0;
            }
            here = next;
        }
        let arrived = cheb(plan(here), target) <= 4;
        println!("drive from {start:?}: {} sends, ends {here:?} ({} from home){}; sends (leg, model end, server walk end) {:?}", sends.len(), cheb(plan(here), target), if arrived { "" } else { " STALL" }, sends.iter().take(10).collect::<Vec<_>>());
        drives.push((start, arrived));
    }
    println!("drives arrived {}/{}", drives.iter().filter(|d| d.1).count(), drives.len());
    // Vary one guard near the entrance. Check for both a full leg and a short send near
    // the starting row, and separately for early stops on both approaches.
    let goal = [6138u16, 4985u16];
    let mut hits = Vec::new();
    let mut server_hits = Vec::new();
    for big in [false, true] {
        for uy in 4980u16..=5004 {
            for ux in 6132u16..=6162 {
                let u = [ux, uy];
                let mut sends = Vec::new();
                for sx in [6137u16, 6138, 6139, 6140] {
                    let cell = [sx, 5002u16];
                    let md = (i32::from(ux) - i32::from(sx)).abs() + (i32::from(uy) - 5002).abs();
                    let units: Vec<([u16; 2], bool)> = if md > if big { 2 } else { 1 } { vec![(u, big)] } else { vec![] };
                    let run = |g: [u16; 2]| planner.server_object_walk(cell, g, 0x1c09, 0x1c09, &units, 2304, None, None);
                    let send = match run(goal) {
                        None => None,
                        Some((p, _)) if p.points.is_empty() => Some(cell),
                        Some((p, _)) => {
                            let last = p.points.last().copied();
                            match last.filter(|&l| l != goal) {
                                Some(l) if run(l).is_some_and(|a| a.0.points != p.points) => Some(l),
                                _ => last,
                            }
                        }
                    };
                    sends.push(send);
                }
                let leg_sent = sends.iter().any(|s| *s == Some(goal));
                let row_sent = sends.iter().any(|s| s.is_some_and(|s| s[1] >= 5001 && s != goal));
                let mut occ = path::Occupancy::default();
                occ.add_unit(plan([i32::from(ux), i32::from(uy)]), if big { path::UnitSize::Small } else { path::UnitSize::None }, path::mask::NO_PATH);
                let with = path::WithUnits { base: &grid, units: &occ, ignore: None };
                let s1 = act(server_walk(&with, plan([6140, 5002]), plan([6138, 4985])));
                let s0 = act(server_walk(&with, plan([6123, 5002]), plan([6146, 4996])));
                if leg_sent && row_sent {
                    hits.push((u, big, sends.clone(), s1, s0));
                }
                if (6135..=6141).contains(&s0[0]) && s0[1] == 5002 && cheb(s1, [6140, 5002]) <= 2 {
                    server_hits.push((u, big, sends.clone(), s1, s0));
                }
            }
        }
    }
    println!("units with early stops on both approaches (the run east stops at x 6135..6141 on y 5002, the leg from (6140, 5002) moves at most 2): {}", server_hits.len());
    for h in &server_hits {
        println!("  server unit {:?} big {}: lane sends from x 6137..6140 {:?}; server (6140, 5002) -> leg ends {:?}; (6123, 5002) -> [6146, 4996] ends {:?}", h.0, h.1, h.2, h.3, h.4);
    }
    println!("units that make the lane alternate between the leg and a send on y 5002: {}", hits.len());
    for h in &hits {
        println!("  unit {:?} big {}: sends from x 6137..6140 {:?}; server walk (6140, 5002) -> leg ends {:?}; (6123, 5002) -> [6146, 4996] ends {:?}", h.0, h.1, h.2, h.3, h.4);
    }
    Ok(())
}
