//! Check wall clicks and the terrace edge east of the Harrogath stairs. Build collision for
//! levels 109 through 112 with objects stamped. Both the client route and the classic player
//! path must produce the expected click endpoints on two layouts.
use d2r_game::click_path::{ClickEnd, click_route};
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

const BOX_LO: [i32; 2] = [5088, 5012];
const BOX_HI: [i32; 2] = [5122, 5046];

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

struct NoTerrain;
impl TerrainCompute for NoTerrain {
    fn compute(&self, _packet: &[u8]) -> d2r_map::generation::window_producer::Result<RingOutputs> {
        Err(d2r_map::generation::window_producer::ProducerError::Unresolved("harrogath: no terrain compute".into()))
    }
    fn label(&self) -> String {
        "harrogath: none".into()
    }
}

/// (stamped plan collision, plan origin in act sub-tiles, summary).
fn town(files: &d2r_assets::gamefiles::GameFiles, seed: u32, difficulty: usize) -> Result<(CollisionGrid, [i32; 2], String, Vec<String>), Box<dyn std::error::Error>> {
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(NoTerrain))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(seed), difficulty, &[109, 110, 111, 112], &opts)?;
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
    // the pieces whose tiles meet the box (act tiles = plan origin tiles + piece cell)
    let (lo, hi) = (BOX_LO.map(|v| v.div_euclid(5)), BOX_HI.map(|v| v.div_euclid(5)));
    let pieces = p.pieces.iter().enumerate().filter_map(|(i, pc)| {
        let t = pc.tile_origin();
        let a = [p.origin_tiles[0] + t[0], p.origin_tiles[1] + t[1]];
        let size = pc.size_tiles.unwrap_or([64, 64]);
        let meets = a[0] <= hi[0] && a[0] + size[0] > lo[0] && a[1] <= hi[1] && a[1] + size[1] > lo[1];
        meets.then(|| format!("#{i} def {} file {} act tile origin {a:?} (sub-tile {:?}) size {:?}", pc.def, pc.file, [a[0] * 5, a[1] * 5], pc.size_tiles))
    }).collect();
    let summary = format!("act {}, gate origin {:?}, grid {}x{}, presets {} blocking, wild {} blocking", p.act, gate.origin, grid.width, grid.height, pr.blocked, wr.blocked);
    Ok((grid, origin, summary, pieces))
}

fn free(grid: &impl PathGrid, c: Cell) -> bool {
    !path::blocked(grid, c, path::PLAYER_SIZE, path::mask::PLAYER_PATH)
}

/// Rows of the box: `?` no room data (`known` 0; [`PathGrid::mask`] answers BLANK | WALL there), `W` wall bit 0x1 with
/// the sight bit 0x2, `L` wall bit 0x1 without 0x2 (a walk-only block: ledge, water, low fence), `O` object 0x400,
/// `N` 0x8 / 0x1000, `+` free of bits but refused by the SMALL pattern, `.` pattern-free; marks over them.
fn dump(grid: &CollisionGrid, origin: [i32; 2], marks: &[([i32; 2], char)]) -> String {
    let mut out = format!("      x {}..{} (tens: {})\n", BOX_LO[0], BOX_HI[0], (BOX_LO[0]..=BOX_HI[0]).map(|x| char::from(b'0' + (x % 10) as u8)).collect::<String>());
    for y in BOX_LO[1]..=BOX_HI[1] {
        out.push_str(&format!("{y}   "));
        for x in BOX_LO[0]..=BOX_HI[0] {
            let c = [x - origin[0], y - origin[1]];
            let m = grid.mask(c);
            let known = c[0] >= 0 && c[1] >= 0 && c[0] < grid.width as i32 && c[1] < grid.height as i32
                && grid.known[c[1] as usize * grid.width as usize + c[0] as usize] != 0;
            let ch = if let Some((_, k)) = marks.iter().find(|(a, _)| *a == [x, y]) {
                *k
            } else if !known {
                '?'
            } else if m & path::mask::WALL != 0 && m & path::mask::VISIBLE != 0 {
                'W'
            } else if m & path::mask::WALL != 0 {
                'L'
            } else if m & path::mask::OBJECT != 0 {
                'O'
            } else if m & path::mask::PLAYER_PATH != 0 {
                'N'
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

type Expect = Option<([i32; 2], bool)>;

/// Start, click and expected endpoint with the adjusted target's reach flag. None means no path.
const CLICKS: [([i32; 2], [i32; 2], Expect); 6] = [
    ([5098, 5023], [5105, 5030], Some(([5103, 5028], false))),
    ([5103, 5028], [5108, 5027], Some(([5103, 5023], true))),
    ([5103, 5023], [5109, 5026], Some(([5109, 5024], true))),
    ([5103, 5027], [5108, 5026], Some(([5103, 5022], true))),
    ([5103, 5026], [5107, 5028], Some(([5108, 5024], true))),
    ([5108, 5024], [5108, 5029], None),
];

#[test]
fn harrogath_wall_clicks() -> Result<(), Box<dyn std::error::Error>> {
    let files = d2r_assets::gamefiles::require();
    for (seed, difficulty) in [(0x3db7_5792u32, 0usize), (0x3c7f_8bde, 2)] {
        let (grid, origin, summary, pieces) = town(&files, seed, difficulty).map_err(|e| format!("the Harrogath plan did not build on the installed game files: {e}"))?;
        let plan = |a: [i32; 2]| [a[0] - origin[0], a[1] - origin[1]];
        let act = |c: Cell| [c[0] + origin[0], c[1] + origin[1]];
        let mut marks: Vec<([i32; 2], char)> = Vec::new();
        for (h, c, _) in CLICKS {
            marks.push((h, 'H'));
            marks.push((c, 'C'));
        }
        println!("== seed {seed:#010x} difficulty {difficulty}: plan origin {origin:?}, {summary}");
        for piece in &pieces {
            println!("piece {piece}");
        }
        println!("plain grid (no marks):\n{}", dump(&grid, origin, &[]));
        println!("marked (H hero cells, C clicks):\n{}", dump(&grid, origin, &marks));
        for (h, c, want) in CLICKS {
            let (from, click) = (plan(h), plan(c));
            let (end, detour) = click_route(&grid, from, click);
            let got = match end {
                ClickEnd::Send { end, reached, .. } => Some((act(end), reached)),
                ClickEnd::Refused(_) => None,
                ClickEnd::Unknown => panic!("seed {seed:#x}: blocked start {h:?}"),
            };
            let end = match end {
                ClickEnd::Send { end, route, reached } => format!("send {:?} ({route:?}, reached {reached}, detour {detour})", act(end)),
                other => format!("{other:?}"),
            };
            let classic = path::player_path(&grid, from, click);
            println!(
                "click {h:?} -> {c:?} (click mask {:#06x}, free {}): client {end}; source player path target {:?} points {:?} {:?}; expected {want:?}",
                grid.mask(click),
                free(&grid, click),
                act(classic.target),
                classic.points.iter().map(|p| act(*p)).collect::<Vec<_>>(),
                classic.route,
            );
            // The client sends the source endpoint (the 1.14d server's target for the raw click): not off by the
            // old sideways policy, and the same on both seeds.
            assert_eq!(got, want, "seed {seed:#x}: client endpoint {h:?} -> {c:?}");
            assert_eq!(classic.points.last().map(|&e| (act(e), classic.reached)), want, "seed {seed:#x}: source path {h:?} -> {c:?}");
        }
    }
    Ok(())
}

/// Start, requested target and expected 1.14d endpoint in act sub-tiles. Requests along
/// the terrace edge include both standable targets and targets adjusted for collision.
const SERVER_ENDS: [([i32; 2], [i32; 2], [i32; 2]); 39] = [
    ([5103, 5023], [5104, 5024], [5104, 5024]),
    ([5103, 5023], [5105, 5024], [5105, 5024]),
    ([5103, 5023], [5106, 5024], [5106, 5024]),
    ([5103, 5023], [5107, 5024], [5107, 5024]),
    ([5103, 5023], [5108, 5024], [5108, 5024]),
    ([5103, 5023], [5109, 5024], [5109, 5024]),
    ([5103, 5023], [5110, 5024], [5110, 5024]),
    ([5103, 5023], [5111, 5024], [5110, 5024]),
    ([5103, 5023], [5104, 5025], [5104, 5025]),
    ([5103, 5023], [5105, 5025], [5104, 5025]),
    ([5103, 5023], [5106, 5025], [5108, 5024]),
    ([5103, 5023], [5107, 5025], [5108, 5024]),
    ([5103, 5023], [5108, 5025], [5108, 5024]),
    ([5103, 5023], [5109, 5025], [5109, 5024]),
    ([5103, 5023], [5110, 5025], [5110, 5024]),
    ([5103, 5023], [5111, 5025], [5104, 5025]),
    ([5103, 5023], [5104, 5026], [5104, 5025]),
    ([5103, 5023], [5105, 5026], [5104, 5025]),
    ([5103, 5023], [5106, 5026], [5108, 5024]),
    ([5103, 5023], [5107, 5026], [5108, 5024]),
    ([5103, 5023], [5108, 5026], [5108, 5024]),
    ([5103, 5023], [5109, 5026], [5109, 5024]),
    ([5103, 5023], [5110, 5026], [5110, 5024]),
    ([5103, 5023], [5111, 5026], [5104, 5025]),
    ([5103, 5023], [5104, 5027], [5103, 5028]),
    ([5103, 5023], [5105, 5027], [5103, 5028]),
    ([5103, 5023], [5106, 5027], [5108, 5024]),
    ([5103, 5023], [5107, 5027], [5108, 5024]),
    ([5103, 5023], [5108, 5027], [5108, 5024]),
    ([5103, 5023], [5109, 5027], [5109, 5024]),
    ([5103, 5023], [5110, 5027], [5110, 5024]),
    ([5103, 5023], [5111, 5027], [5104, 5025]),
    ([5103, 5028], [5108, 5027], [5103, 5023]),
    ([5103, 5028], [5107, 5027], [5103, 5023]),
    ([5103, 5028], [5108, 5026], [5108, 5024]),
    ([5103, 5028], [5106, 5026], [5103, 5023]),
    ([5103, 5030], [5108, 5029], [5103, 5025]),
    ([5103, 5030], [5108, 5030], [5104, 5030]),
    ([5103, 5030], [5110, 5030], [5104, 5030]),
];

#[test]
fn harrogath_terrace_edge_server_ends() -> Result<(), Box<dyn std::error::Error>> {
    let files = d2r_assets::gamefiles::require();
    let (grid, origin, _, _) = town(&files, 0x3db7_5792, 0).map_err(|e| format!("the Harrogath plan did not build on the installed game files: {e}"))?;
    let plan = |a: [i32; 2]| [a[0] - origin[0], a[1] - origin[1]];
    let act = |c: Cell| [c[0] + origin[0], c[1] + origin[1]];
    let mut differ = Vec::new();
    for (start, target, server) in SERVER_ENDS {
        let (end, _) = click_route(&grid, plan(start), plan(target));
        let client = match end {
            ClickEnd::Send { end, .. } => Some(act(end)),
            _ => None,
        };
        // A target the server stood on is pattern-free here; a moved target is closed here.
        let standable = free(&grid, plan(target));
        println!("{start:?} -> {target:?}: server {server:?}, client {client:?}, target free here {standable}");
        if client != Some(server) || standable != (server == target) {
            differ.push((start, target, server, client, standable));
        }
    }
    assert!(differ.is_empty(), "client grid or route differs from the server: {differ:?}");
    Ok(())
}
