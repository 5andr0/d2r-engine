//! Test a route around the stone enclosure in the Rogue Encampment. Compare floor write order,
//! object stamping and diagonal collision checks. When the route legs fit the movement range,
//! every start must reach the destination under both command limits.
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

const SEED: u32 = 1_296_143_810;
const BOX_LO: [i32; 2] = [5795, 5722];
const BOX_HI: [i32; 2] = [5865, 5750];

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

struct NoTerrain;
impl TerrainCompute for NoTerrain {
    fn compute(&self, _packet: &[u8]) -> d2r_map::generation::window_producer::Result<RingOutputs> {
        Err(d2r_map::generation::window_producer::ProducerError::Unresolved("stall probe: no terrain compute".into()))
    }
    fn label(&self) -> String {
        "stall probe: none".into()
    }
}

type Built = (CollisionGrid, CollisionGrid, [i32; 2], String);

/// (stamped plan collision, bare plan collision, plan origin in act sub-tiles, stamp summary).
fn camp(files: &d2r_assets::gamefiles::GameFiles, seed: u32) -> Result<Built, Box<dyn std::error::Error>> {
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(NoTerrain))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(seed), 0, &[1, 2], &opts)?;
    let p = j.plan.clone();
    let engine = WindowEngine::new(inputs.with_plan(j.plan)?, EngineConfig::default());
    let gate = engine.piece_gate(0)?;
    let bare = CollisionGrid::from_bmcol(&gate.to_bmcol())?;
    let mut grid = CollisionGrid::from_bmcol(&gate.to_bmcol())?;
    let read = |rel: &str| -> Result<Vec<u8>, String> {
        files.read(rel).map_err(|e| format!("{rel}: {}", e.0))
    };
    let presets = p.preset_units.iter().filter(|u| u.unit_type == 2).filter_map(|u| u.objects_record.map(|r| (r, u.subtile)));
    let o = d2r_map::generation::world::ORIGIN_TILE;
    let wild = p.wild.units.iter().filter(|u| u.unit_type == 2).map(|u| (u.id, [(u.room[0] as i64 - o[0]) * 5 + u.subtile[0] as i64, (u.room[1] as i64 - o[1]) * 5 + u.subtile[1] as i64]));
    let (pr, wr) = objcol::stamp_plan_objects(&mut grid, &read("data/global/excel/objects.txt")?, &read("data/global/excel/objpreset.txt")?, p.act as u32, presets, wild)?;
    let origin = [p.origin_tiles[0] as i32 * 5, p.origin_tiles[1] as i32 * 5];
    Ok((grid, bare, origin, format!("gate origin {:?}, presets {} blocking, wild {} blocking", gate.origin, pr.blocked, wr.blocked)))
}

fn cheb(a: Cell, b: Cell) -> i32 {
    (a[0] - b[0]).abs().max((a[1] - b[1]).abs())
}

fn free(grid: &impl PathGrid, c: Cell) -> bool {
    !path::blocked(grid, c, path::PLAYER_SIZE, path::mask::PLAYER_PATH)
}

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

/// The classic server's walk of one 0x03 leg as the client's movement model predicts it (`click_path::
/// WalkPlanner::server_object_walk`): the source player path, then the per-frame step along its
/// waypoints at the run path velocity, a closed sub-tile ends the walk where the unit stands (`walk_step`).
fn step_walk(grid: &impl PathGrid, from: Cell, to: Cell) -> (Cell, String) {
    let p = path::player_path_masked(grid, from, to, path::PLAYER_SIZE, 0x1c09);
    let w = d2r_game::walk_step::walk(grid, from, &p.points, path::PLAYER_SIZE, 0x1c09, 2304, None);
    (w.end, format!("path {:?} reached {} {} points, walk {:?}", p.route, p.reached, p.points.len(), w.how))
}

/// Rows of the box: `#` a raw collision bit in the player path mask, `+` free of bits but refused by the pattern,
/// `.` pattern-free; `H` hero starts, `L` route legs.
fn dump(grid: &impl PathGrid, origin: [i32; 2], marks: &[([i32; 2], char)]) -> String {
    let mut out = String::new();
    out.push_str(&format!("      x {}..{}\n", BOX_LO[0], BOX_HI[0]));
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

fn mask_diff(a: &impl PathGrid, b: &impl PathGrid, origin: [i32; 2]) -> Vec<([i32; 2], u16, u16)> {
    let mut v = Vec::new();
    for y in BOX_LO[1] - 40..=BOX_HI[1] + 40 {
        for x in BOX_LO[0] - 260..=BOX_HI[0] + 40 {
            let c = [x - origin[0], y - origin[1]];
            let (ma, mb) = (a.mask(c), b.mask(c));
            if ma != mb {
                v.push(([x, y], ma, mb));
            }
        }
    }
    v
}

fn set_env(k: &str, v: Option<&str>) {
    // SAFETY: the test runs single-threaded (one #[test] in this binary) and reads the switches per call.
    unsafe {
        match v {
            Some(v) => std::env::set_var(k, v),
            None => std::env::remove_var(k),
        }
    }
}

#[test]
fn camp_enclosure_route_stall() -> Result<(), Box<dyn std::error::Error>> {
    let files = d2r_assets::gamefiles::require();
    assert!(client_route::on());
    let starts: [[i32; 2]; 3] = [[5855, 5735], [5848, 5735], [5848, 5733]];
    let target_act = [5623, 5743];
    let mut grids = Vec::new();
    for fw in [None, Some("0")] {
        set_env("D2R_FW_ORDER", fw);
        let built = camp(&files, SEED);
        grids.push((fw, built.map_err(|e| format!("the camp plan did not build on the installed game files: {e}"))?))
    }
    set_env("D2R_FW_ORDER", None);
    // D2R_STALL_DUMP writes the stamped grid with default floor order. Its little-endian
    // fields are u32 width and height, i32 origin x and y, then row-major u16 flags.
    if let Some(path) = std::env::var_os("D2R_STALL_DUMP") {
        let (_, (grid, _, origin, _)) = &grids[0];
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
    // collision differences between the floor-writer switches
    {
        let (_, (on, on_bare, origin, _)) = &grids[0];
        let (_, (off, off_bare, _, _)) = &grids[1];
        let d = mask_diff(on, off, *origin);
        let db = mask_diff(on_bare, off_bare, *origin);
        println!("fworder on vs 0: {} stamped cells differ, {} bare cells differ in x {}..{} y {}..{}", d.len(), db.len(), BOX_LO[0] - 260, BOX_HI[0] + 40, BOX_LO[1] - 40, BOX_HI[1] + 40);
        for (c, a, b) in d.iter().take(80) {
            println!("  {c:?}: on {a:#06x} 0 {b:#06x}");
        }
    }
    let mut verdicts = Vec::new();
    for (fw, (grid, bare, origin, stamps)) in &grids {
        let fwl = fw.unwrap_or("on");
        let plan = |a: [i32; 2]| [a[0] - origin[0], a[1] - origin[1]];
        let act = |c: Cell| [c[0] + origin[0], c[1] + origin[1]];
        let target = plan(target_act);
        println!("== fworder {fwl}: plan origin {origin:?}, {stamps}; target {target_act:?} free {}", free(grid, target));
        println!("stamped (H hero cells):\n{}", dump(grid, *origin, &starts.iter().map(|s| (*s, 'H')).collect::<Vec<_>>()));
        println!("bare:\n{}", dump(bare, *origin, &[]));
        for diag in [None, Some("0")] {
            set_env("D2R_ROUTE_DIAGONAL_PATTERN", diag);
            let dl = diag.unwrap_or("on");
            for g in [("stamped", grid), ("bare", bare)] {
                for start in starts {
                    let from = plan(start);
                    let r = client_route(g.1, from, target);
                    let legs: Vec<_> = route_legs(g.1, &r).iter().map(|c| act(*c)).collect();
                    let leg = r.leg.map(|(c, k)| (act(c), k));
                    let first_walk = r.leg.map(|(c, _)| act(server_walk(g.1, from, c)));
                    let first_step = r.leg.map(|(c, _)| { let (e, how) = step_walk(g.1, from, c); (act(e), how) });
                    let mut here = from;
                    let mut walked = vec![act(here)];
                    for _ in 0..40 {
                        if cheb(here, target) <= 4 {
                            break;
                        }
                        let Some((l, _)) = client_route(g.1, here, target).leg else { break };
                        let next = server_walk(g.1, here, l);
                        if next == here {
                            break;
                        }
                        here = next;
                        walked.push(act(here));
                    }
                    let arrived_replan = cheb(here, target) <= 4;
                    let replan_end = act(here);
                    let mut here = from;
                    let mut walked = vec![act(here)];
                    for _ in 0..40 {
                        if cheb(here, target) <= 4 {
                            break;
                        }
                        let Some((l, _)) = client_route(g.1, here, target).leg else { break };
                        let next = step_walk(g.1, here, l).0;
                        if next == here {
                            break;
                        }
                        here = next;
                        walked.push(act(here));
                    }
                    let arrived = cheb(here, target) <= 4;
                    let line = format!(
                        "fw {fwl} diag {dl} {}: from {start:?}: route {} cells, reached {}, direct {}, leg {leg:?} -> replanning walk ends {first_walk:?}, step walk {first_step:?}; legs {:?}; replanning drive ends {replan_end:?} ({arrived_replan}); step drive {} legs ends {:?} ({} from target){}",
                        g.0, r.cells.len(), r.reached, r.direct, legs.iter().take(8).collect::<Vec<_>>(), walked.len() - 1, act(here), cheb(here, target),
                        if arrived { "" } else { " STALL" }
                    );
                    println!("{line}");
                    if !arrived {
                        // the route cells the server walk stalls on
                        let near: Vec<_> = r.cells.iter().take(40).map(|c| act(*c)).collect();
                        println!("    route head {near:?}");
                    }
                    verdicts.push((fwl, dl, g.0, start, arrived));
                }
            }
        }
        set_env("D2R_ROUTE_DIAGONAL_PATTERN", None);
    }
    // Compare the movement model with and without a single blocking unit. Search for
    // placements that truncate both legs at the specified cells.
    {
        let (_, (grid, _, origin, _)) = &grids[0];
        let planner = d2r_game::click_path::WalkPlanner { grid: Arc::new(grid.clone()), origin: [origin[0] as i64, origin[1] as i64] };
        let model = |from: [u16; 2], to: [u16; 2], units: &[([u16; 2], bool)]| -> (Option<[u16; 2]>, String) {
            match planner.server_object_walk(from, to, 0x1c09, 0x1c09, units, 2304, None, None) {
                None => (None, "start blocked".into()),
                Some((p, stop)) => {
                    let last = p.points.last().copied();
                    let end = stop.as_ref().map(|s| s.stand).or(last);
                    (end, format!("{:?} reached {} points {:?} stop {:?}", p.route, p.reached, p.points, stop))
                }
            }
        };
        for (from, to) in [([5855u16, 5735u16], [5816u16, 5739u16]), ([5848, 5735], [5831, 5739]), ([5855, 5735], [5623, 5743]), ([5848, 5733], [5832, 5739])] {
            let (end, how) = model(from, to, &[]);
            println!("movement model, no units: {from:?} -> {to:?}: end {end:?}: {how}");
        }
        // the movement lane's range clamp (`command_reach` 40 less the verify tolerance 3..8) of the far targets
        for (from, to) in [([5855u16, 5735u16], [5822u16, 5738u16]), ([5855, 5735], [5818, 5736]), ([5855, 5735], [5823, 5738]), ([5855, 5735], [5817, 5736]), ([5848, 5735], [5815, 5736]), ([5848, 5733], [5815, 5734])] {
            let (end, how) = model(from, to, &[]);
            println!("movement model, clamped: {from:?} -> {to:?}: end {end:?}: {how}");
        }
        for big in [false, true] {
            let mut hits = Vec::new();
            for y in 5728u16..=5748 {
                for x in 5838u16..=5862 {
                    let u = [([x, y], big)];
                    let a = model([5855, 5735], [5816, 5739], &u).0;
                    let b = model([5848, 5735], [5831, 5739], &u).0;
                    if a == Some([5848, 5735]) && b == Some([5848, 5733]) {
                        hits.push([x, y]);
                    }
                }
            }
            println!("one unit (big {big}) truncating both legs: {hits:?}");
            // the stuck phase alone: from (5848, 5735) the send is (5848, 5733); from (5848, 5733) it stays
            let mut b_hits = Vec::new();
            let mut c_hits = Vec::new();
            for y in 5728u16..=5748 {
                for x in 5838u16..=5862 {
                    let u = [([x, y], big)];
                    let far = |c: [u16; 2], h: [u16; 2]| (i32::from(c[0]) - i32::from(h[0])).abs() + (i32::from(c[1]) - i32::from(h[1])).abs() > if big { 2 } else { 1 };
                    if far([x, y], [5848, 5735]) && model([5848, 5735], [5831, 5739], &u).0 == Some([5848, 5733]) {
                        b_hits.push([x, y]);
                    }
                    if far([x, y], [5848, 5733]) && matches!(model([5848, 5733], [5831, 5739], &u).0, Some([5848, 5733]) | None) {
                        c_hits.push([x, y]);
                    }
                }
            }
            println!("one unit (big {big}): from (5848, 5735) send (5848, 5733): {b_hits:?}");
            println!("one unit (big {big}): from (5848, 5733) no move: {c_hits:?}");
        }
        for u in [[5847u16, 5738u16], [5848, 5738], [5846, 5739], [5847, 5739], [5848, 5737]] {
            for big in [false, true] {
                let (e1, h1) = model([5848, 5735], [5831, 5739], &[(u, big)]);
                let (e2, h2) = model([5855, 5735], [5816, 5739], &[(u, big)]);
                println!("unit {u:?} big {big}: (5848,5735)->[5831,5739] end {e1:?} {h1}; (5855,5735)->[5816,5739] end {e2:?} {h2}");
            }
        }
    }
    // Clamp each command to the movement range and replan from its simulated endpoint.
    // The limit is 40 minus the run verification tolerance (33 or 30 here). A 50-cell leg
    // can be cut short behind the wall. A 30-cell leg must fit either limit.
    let mut lane_drives = Vec::new();
    {
        let (_, (grid, _, origin, _)) = &grids[0];
        let planner = d2r_game::click_path::WalkPlanner { grid: Arc::new(grid.clone()), origin: [origin[0] as i64, origin[1] as i64] };
        let clamp = |c: [i32; 2], t: [i32; 2], limit: i32| -> [i32; 2] {
            let (lo, hi) = ([c[0] - limit, c[1] - limit], [c[0] + limit, c[1] + limit]);
            let mut s = 1f64;
            for a in 0..2 {
                if t[a] > hi[a] {
                    s = s.min(f64::from(hi[a] - c[a]) / f64::from(t[a] - c[a]));
                } else if t[a] < lo[a] {
                    s = s.min(f64::from(lo[a] - c[a]) / f64::from(t[a] - c[a]));
                }
            }
            if s >= 1. {
                return t;
            }
            let axis = |a: usize| ((f64::from(c[a]) + f64::from(t[a] - c[a]) * s).round() as i32).clamp(lo[a], hi[a]);
            [axis(0), axis(1)]
        };
        let plan = |a: [i32; 2]| [a[0] - origin[0], a[1] - origin[1]];
        let act = |c: Cell| [c[0] + origin[0], c[1] + origin[1]];
        let target = plan(target_act);
        for reach in [None, Some("0")] {
            set_env("D2R_ROUTE_LEG_REACH", reach);
            for limit in [33, 30] {
                for start in starts {
                    let mut here = start;
                    let mut sends = Vec::new();
                    let mut repeats = 0;
                    for _ in 0..60 {
                        if cheb(plan(here), target) <= 4 {
                            break;
                        }
                        let Some((leg, _)) = client_route(grid, plan(here), target).leg else { break };
                        let sent = clamp(here, act(leg), limit);
                        let to = [sent[0] as u16, sent[1] as u16];
                        let end = planner
                            .server_object_walk([here[0] as u16, here[1] as u16], to, 0x1c09, 0x1c09, &[], 2304, None, None)
                            .and_then(|(p, stop)| stop.map(|s| s.stand).or(p.points.last().copied()));
                        let Some(end) = end else { break };
                        let end = [i32::from(end[0]), i32::from(end[1])];
                        sends.push((act(leg), sent, end));
                        if end == here {
                            repeats += 1;
                            if repeats >= 3 {
                                break;
                            }
                        } else {
                            repeats = 0;
                        }
                        here = end;
                    }
                    let arrived = cheb(plan(here), target) <= 4;
                    println!(
                        "lane drive (leg reach {}, lane limit {limit}) from {start:?}: {} sends, ends {here:?} ({} from target){}; first {:?}",
                        reach.map_or("30".to_string(), |_| "50".to_string()), sends.len(), cheb(plan(here), target),
                        if arrived { "" } else { " STALL" }, sends.iter().take(6).collect::<Vec<_>>()
                    );
                    lane_drives.push((reach.is_none(), limit, start, arrived));
                }
            }
        }
        set_env("D2R_ROUTE_LEG_REACH", None);
    }
    let fixed = lane_drives.iter().filter(|d| d.0).count();
    let fixed_ok = lane_drives.iter().filter(|d| d.0 && d.3).count();
    let old_ok = lane_drives.iter().filter(|d| !d.0 && d.3).count();
    println!("lane drives arrived: leg reach 30 {fixed_ok}/{fixed}, leg reach 50 {old_ok}/{}", lane_drives.len() - fixed);
    assert_eq!(fixed_ok, fixed, "stall: a lane-clamped drive with the leg reach within the lane's reach stalled");
    let pass = verdicts.iter().filter(|v| v.4).count();
    println!("arrived {pass}/{}", verdicts.len());
    for v in &verdicts {
        println!("  {:?}", v);
    }
    Ok(())
}
