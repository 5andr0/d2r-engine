//! Check that a type-4 partner closes the corner of a type-3 wall in the Rogue Encampment
//! and that a missing first floor layer blocks the player in Harrogath.
//! `MF_SEED` / `MF_AT=x,y[,x,y..]` / `MF_REACH` print the plan collision of any seed around act sub-tiles as text.
use d2r_game::objcol;
use d2r_game::path;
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
    let (grid, origin, stamps, _) = camp_levels(files, seed)?;
    Ok((grid, origin, stamps))
}

/// [`camp`] with the level boxes of the plan: (level, [x, y, width, height]) in act sub-tiles.
#[allow(clippy::type_complexity)]
fn camp_levels(files: &d2r_assets::gamefiles::GameFiles, seed: u32) -> Result<(CollisionGrid, [i32; 2], String, Vec<(i32, [i32; 4])>), Box<dyn std::error::Error>> {
    // `MF_LEVELS=1,2,3`: the levels of the joined plan (the camp and the moor when unset).
    let levels: Vec<i32> = std::env::var("MF_LEVELS").ok().map_or(vec![1, 2], |v| v.split(',').map(|l| l.trim().parse().unwrap()).collect());
    plan_levels(files, seed, &levels)
}

/// [`camp_levels`] for the given levels.
#[allow(clippy::type_complexity)]
fn plan_levels(files: &d2r_assets::gamefiles::GameFiles, seed: u32, levels: &[i32]) -> Result<(CollisionGrid, [i32; 2], String, Vec<(i32, [i32; 4])>), Box<dyn std::error::Error>> {
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(NoTerrain))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(seed), 0, levels, &opts)?;
    let p = j.plan.clone();
    let boxes: Vec<(i32, [i32; 4])> = j.levels.iter().map(|l| {
        (l.level, [(p.origin_tiles[0] + l.offset_tiles[0] as i32) * 5, (p.origin_tiles[1] + l.offset_tiles[1] as i32) * 5, l.size_tiles[0] as i32 * 5, l.size_tiles[1] as i32 * 5])
    }).collect();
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
    // `MF_WHO=x,y` (act sub-tile): what the plan has at that sub-tile before the objects, and the objects near it.
    if let Some(who) = std::env::var("MF_WHO").ok().and_then(|v| { let mut i = v.split(',').map(|n| n.trim().parse::<i64>().ok()); Some([i.next()??, i.next()??]) }) {
        let cell = [who[0] - i64::from(p.origin_tiles[0]) * 5, who[1] - i64::from(p.origin_tiles[1]) * 5];
        println!("WHO {who:?} plan cell {cell:?}: tile bits {:?}", grid.bits(cell[0], cell[1]));
        for u in &p.preset_units {
            if (i64::from(u.subtile[0]) - cell[0]).abs() <= 6 && (i64::from(u.subtile[1]) - cell[1]).abs() <= 6 {
                println!("WHO preset type {} record {:?} at {:?}: {u:?}", u.unit_type, u.objects_record, u.subtile);
            }
        }
        for u in &p.wild.units {
            let at = [(u.room[0] as i64 - o[0]) * 5 + u.subtile[0] as i64, (u.room[1] as i64 - o[1]) * 5 + u.subtile[1] as i64];
            if (at[0] - cell[0]).abs() <= 6 && (at[1] - cell[1]).abs() <= 6 {
                println!("WHO wild type {} id {} at {at:?}: {u:?}", u.unit_type, u.id);
            }
        }
    }
    let (pr, wr) = objcol::stamp_plan_objects(&mut grid, &read("data/global/excel/objects.txt")?, &read("data/global/excel/objpreset.txt")?, p.act as u32, presets, wild)?;
    let origin = [p.origin_tiles[0] * 5, p.origin_tiles[1] * 5];
    Ok((grid, origin, format!("presets {} blocking, wild {} blocking", pr.blocked, wr.blocked), boxes))
}

fn open(grid: &CollisionGrid, origin: [i32; 2], x: i32, y: i32) -> bool {
    !path::blocked(grid, [x - origin[0], y - origin[1]], path::PLAYER_SIZE, path::mask::PLAYER_PATH)
}

/// The west wall must be continuous at the corner while the approach and southern exit stay open.
#[test]
fn the_camp_west_wall_has_no_gap_at_its_corner_tile() -> Result<(), Box<dyn std::error::Error>> {
    let files = d2r_assets::gamefiles::require();
    if !d2r_map::generation::collision::wall3_partner_on() {
        eprintln!("skipped: D2R_WALL3_PARTNER=0");
        return Ok(());
    }
    let (grid, origin, _) = camp(files, 431_143_601)?;
    for y in 5696..=5720 {
        assert_eq!(grid.bits((5800 - origin[0]) as i64, (y - origin[1]) as i64).map(|b| b & 1), Some(1), "wall bit at (5800, {y})");
        assert!(!open(&grid, origin, 5800, y) && !open(&grid, origin, 5801, y), "closed for the player at y {y}");
    }
    assert!(open(&grid, origin, 5802, 5698), "the approach to the wall is open");
    assert!((5748..=5756).all(|y| open(&grid, origin, 5800, y)), "the exit to the Blood Moor is open");
    Ok(())
}

/// A second-layer floor alone leaves three sub-tiles open. Blank fill on the missing first
/// layer must close the entire tile and preserve the walkable cells around it.
#[test]
fn a_harrogath_tile_without_a_first_layer_floor_is_closed() -> Result<(), Box<dyn std::error::Error>> {
    let files = d2r_assets::gamefiles::require();
    if !d2r_map::generation::collision::blank_fill_on() {
        eprintln!("skipped: D2R_BLANK_FILL=0");
        return Ok(());
    }
    let (grid, origin, _, _) = plan_levels(files, 1_829_133_117, &[109, 110])?;
    for y in 5065..=5069 {
        for x in 5095..=5099 {
            assert_eq!(grid.bits((x - origin[0]) as i64, (y - origin[1]) as i64).map(|b| b & 1), Some(1), "wall bit at ({x}, {y})");
        }
    }
    for [x, y] in [[5094, 5068], [5094, 5069], [5095, 5069], [5095, 5070]] {
        assert!(!open(&grid, origin, x, y), "expected a blocked footprint at ({x}, {y})");
    }
    for [x, y] in [[5094, 5070], [5093, 5068], [5095, 5071]] {
        assert!(open(&grid, origin, x, y), "expected an open footprint at ({x}, {y})");
    }
    Ok(())
}

#[test]
fn grid_dump() -> Result<(), Box<dyn std::error::Error>> {
    let files = d2r_assets::gamefiles::require();
    let Ok(seed) = std::env::var("MF_SEED") else {
        return Ok(());
    };
    let seed: u32 = seed.parse()?;
    let at: Vec<i32> = std::env::var("MF_AT")?.split(',').map(|v| v.trim().parse().unwrap()).collect();
    let reach: i32 = std::env::var("MF_REACH").ok().and_then(|v| v.parse().ok()).unwrap_or(20);
    let (grid, origin, stamps) = camp(files, seed)?;
    println!("seed {seed} origin {origin:?} {stamps}");
    for pair in at.chunks(2) {
        println!("around {pair:?}: '.' player-walkable, '#' closed footprint, letters = centre bits (w 0x1, p 0x8, o 0x400, d 0x800, n 0x1000, s 0x2 only/extra shown upper case when walk-blocked too)");
        for y in pair[1] - reach..=pair[1] + reach {
            let row: String = (pair[0] - reach..=pair[0] + reach).map(|x| {
                let c = [x - origin[0], y - origin[1]];
                let bits = grid.bits(c[0] as i64, c[1] as i64);
                let open = !path::blocked(&grid, c, path::PLAYER_SIZE, path::mask::PLAYER_PATH);
                match bits {
                    None => '?',
                    _ if x == pair[0] && y == pair[1] => '@',
                    Some(b) if b & 0x400 != 0 => 'o',
                    Some(b) if b & 0x800 != 0 => 'd',
                    Some(b) if b & 0x1000 != 0 => 'n',
                    Some(b) if b & 0x1 != 0 && b & 0x2 != 0 => 'W',
                    Some(b) if b & 0x1 != 0 => 'w',
                    Some(b) if b & 0x8 != 0 => 'p',
                    Some(_) if open => '.',
                    Some(_) => '#',
                }
            }).collect();
            println!("y={y} x={}.. {row}", pair[0] - reach);
        }
    }
    // `MF_PATH=fx,fy,tx,ty[,..]`: the player's STRAIGHT path between act sub-tiles on this grid.
    if let Ok(paths) = std::env::var("MF_PATH") {
        let v: Vec<i32> = paths.split(',').map(|v| v.trim().parse().unwrap()).collect();
        for q in v.chunks(4) {
            let p = path::player_path(&grid, [q[0] - origin[0], q[1] - origin[1]], [q[2] - origin[0], q[3] - origin[1]]);
            let pts: Vec<[i32; 2]> = p.points.iter().map(|c| [c[0] + origin[0], c[1] + origin[1]]).collect();
            println!("path {:?} -> {:?}: {:?}, target {:?}, reached {}, points {pts:?}", &q[..2], &q[2..], p.route, [p.target[0] + origin[0], p.target[1] + origin[1]], p.reached);
        }
    }
    // `MF_ENDS=tx,ty,cx,cy,r`: the end of the STRAIGHT path to (tx, ty) from every start within r of (cx, cy).
    if let Ok(ends) = std::env::var("MF_ENDS") {
        let v: Vec<i32> = ends.split(',').map(|v| v.trim().parse().unwrap()).collect();
        for y in v[3] - v[4]..=v[3] + v[4] {
            let row: Vec<String> = (v[2] - v[4]..=v[2] + v[4]).map(|x| {
                let p = path::player_path(&grid, [x - origin[0], y - origin[1]], [v[0] - origin[0], v[1] - origin[1]]);
                p.points.last().map_or("    -    ".to_string(), |c| format!("{},{}", c[0] + origin[0], c[1] + origin[1]))
            }).collect();
            println!("ends y={y} x={}.. {}", v[2] - v[4], row.join(" "));
        }
    }
    Ok(())
}

/// `MF_SEED` and `MF_EXPORT` write the plan origin, dimensions and level boxes in act sub-tiles,
/// followed by one row per sub-tile row (`.` open for the player, `#` closed, `?` unknown).
#[test]
fn grid_export() -> Result<(), Box<dyn std::error::Error>> {
    let files = d2r_assets::gamefiles::require();
    let (Ok(seed), Ok(file)) = (std::env::var("MF_SEED"), std::env::var("MF_EXPORT")) else {
        return Ok(());
    };
    let (grid, origin, stamps, boxes) = camp_levels(files, seed.parse()?)?;
    let mut out = format!("origin {} {}\nsize {} {}\n", origin[0], origin[1], grid.width, grid.height);
    for (level, b) in &boxes {
        out += &format!("level {level} {} {} {} {}\n", b[0], b[1], b[2], b[3]);
    }
    // `MF_LINE=1`: a sub-tile with a bit of the free-line mask 0x804 (missile barrier, door) is written `m`
    let line = std::env::var("MF_LINE").is_ok_and(|v| v.trim() == "1");
    let mut line_cells = 0u32;
    for y in 0..grid.height as i32 {
        let row: String = (0..grid.width as i32).map(|x| match grid.bits(x as i64, y as i64) {
            None => '?',
            Some(bits) if line && bits & d2r_game::free_line::LINE_MASK != 0 => {
                line_cells += 1;
                'm'
            }
            Some(_) if path::blocked(&grid, [x, y], path::PLAYER_SIZE, path::mask::PLAYER_PATH) => '#',
            Some(_) => '.',
        }).collect();
        out += &row;
        out.push('\n');
    }
    std::fs::write(&file, out)?;
    println!("seed {seed} origin {origin:?} size {}x{} {stamps} levels {boxes:?} -> {file}; {line_cells} sub-tiles with a free-line bit written", grid.width, grid.height);
    Ok(())
}

fn probe_files(variable: &str) -> Result<String, String> {
    let list = std::env::var(variable).map_err(|_| format!("set {variable} to a comma-separated list of JSONL paths"))?;
    if list.split(',').any(|path| path.trim().is_empty()) {
        return Err(format!("{variable} requires nonempty JSONL paths"));
    }
    Ok(list)
}

fn probe_data(file: &str) -> Result<String, String> {
    let data = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    if data.trim().is_empty() {
        return Err(format!("{file}: no probe records"));
    }
    Ok(data)
}

fn probe_pair(v: &serde_json::Value, i: usize) -> Option<[i32; 2]> {
    Some([i32::try_from(v.get(i)?.as_i64()?).ok()?, i32::try_from(v.get(i + 1)?.as_i64()?).ok()?])
}

/// Compare walk and run endpoints on each seed's collision grid with and without standing units.
/// Each JSONL row supplies `seed`, `from`, `to` and the server endpoint `end`.
#[test]
#[ignore = "requires external walk/run JSONL files listed in MF_PROBES"]
fn probe_compare() -> Result<(), Box<dyn std::error::Error>> {
    let list = probe_files("MF_PROBES")?;
    let files = d2r_assets::gamefiles::require();
    struct Probe {
        n: i64,
        from: [i32; 2],
        to: [i32; 2],
        end: [i32; 2],
        run: bool,
        units: Vec<([i32; 2], i64, i64)>,
    }
    let mut by_seed: std::collections::BTreeMap<u32, Vec<Probe>> = Default::default();
    for file in list.split(',').map(str::trim) {
        for (i, line) in probe_data(file)?.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
            let v: serde_json::Value = serde_json::from_str(line).map_err(|e| format!("{file}:{}: {e}", i + 1))?;
            let seed = v["seed"].as_u64().and_then(|n| u32::try_from(n).ok());
            let (Some(seed), Some(from), Some(to), Some(end)) = (seed, probe_pair(&v["from"], 0), probe_pair(&v["to"], 0), probe_pair(&v["end"], 0)) else {
                return Err(format!("{file}:{}: expected seed, from, to and end", i + 1).into());
            };
            let units = v["units"].as_array().into_iter().flatten().filter_map(|u| {
                Some((probe_pair(u, 1)?, u.get(0)?.as_i64()?, u.get(3)?.as_i64()?))
            }).collect();
            // `op` is the request's message id: 1 walk, 3 run
            let run = v["op"].as_i64().map_or(true, |o| o != 1) && v["op"].as_str().map_or(true, |o| o != "walk" && o != "01");
            by_seed.entry(seed).or_default().push(Probe { n: v["n"].as_i64().unwrap_or(0), from, to, end, run, units });
        }
    }
    // `MF_FRW=<stat 96 total>`: the probing character's faster run/walk (0 when unset); `MF_STEP=0`: the path's last
    // point instead of the server's walk along the path (`walk_step`).
    let frw: i32 = std::env::var("MF_FRW").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let step = std::env::var("MF_STEP").map_or(true, |v| v.trim() != "0");
    let frw_effective = if frw == 0 || frw + 150 == 0 { frw } else { frw * 150 / (frw + 150) };
    let velocity = |run: bool| (100 + if run { 50 } else { 0 } + frw_effective).max(25) * (6 << 8) / 100;
    let (mut all, mut same, mut by_units, mut differ, mut stops, mut path_only) = (0, 0, 0, 0, 0, 0);
    for (seed, probes) in by_seed {
        let (grid, origin, stamps) = camp(files, seed)?;
        println!("seed {seed} origin {origin:?} {stamps}: {} probes", probes.len());
        let cell = |q: [i32; 2]| [q[0] - origin[0], q[1] - origin[1]];
        let closed = |q: [i32; 2]| path::blocked(&grid, cell(q), path::PLAYER_SIZE, path::mask::PLAYER_PATH);
        for p in probes {
            all += 1;
            let act = |c: [i32; 2]| [c[0] + origin[0], c[1] + origin[1]];
            // the end of `path` for a unit that walks it on `on`: the server's walk step, or the last point
            let walked = |on: &dyn path::PathGrid, path: &path::PlayerPath| -> ([i32; 2], bool) {
                let last = path.points.last().map_or(p.from, |c| act(*c));
                if !step || path.points.is_empty() {
                    return (last, false);
                }
                let w = d2r_game::walk_step::walk(on, cell(p.from), &path.points, path::PLAYER_SIZE, path::mask::PLAYER_PATH, velocity(p.run), None);
                (act(w.end), act(w.end) != last)
            };
            let plain = path::player_path(&grid, cell(p.from), cell(p.to));
            let route = plain.route;
            let last = plain.points.last().map_or(p.from, |c| act(*c));
            let (ours, stopped) = walked(&grid, &plain);
            if last == p.end && ours != p.end {
                // the path's last point is the server's end and the walk step model stops before it
                path_only += 1;
                println!("STEPBREAK seed {seed} n {} from {:?} to {:?} server end {:?} walk end {:?} path {:?}", p.n, p.from, p.to, p.end, ours, plain.points.iter().map(|c| act(*c)).collect::<Vec<_>>());
            }
            if ours == p.end && !closed(p.from) && !closed(p.end) {
                same += 1;
                stops += usize::from(stopped);
                continue;
            }
            let detail = {
                let mut trace = Vec::new();
                let w = d2r_game::walk_step::walk(&grid, cell(p.from), &plain.points, path::PLAYER_SIZE, path::mask::PLAYER_PATH, velocity(p.run), Some(&mut trace));
                let mut cells: Vec<[i32; 2]> = trace.iter().map(|f| act(d2r_game::walk_step::cell(*f))).collect();
                cells.dedup();
                format!("path {:?} walk {:?} cells {:?}", plain.points.iter().map(|c| act(*c)).collect::<Vec<_>>(), w.how, cells)
            };
            // Exclude hirelings and units on or adjacent to the start from the blocking mask.
            let mut presence = path::Occupancy::default();
            for (at, class, _) in p.units.iter().filter(|u| ![271, 338, 359, 560, 561].contains(&u.1)) {
                if (at[0] - p.from[0]).abs() + (at[1] - p.from[1]).abs() > 1 {
                    presence.add_unit(cell(*at), path::UnitSize::None, path::mask::NO_PATH);
                }
                let _ = class;
            }
            let with = path::WithUnits { base: &grid, units: &presence, ignore: None };
            let (units_end, units_stopped) = walked(&with, &path::player_path_masked(&with, cell(p.from), cell(p.to), path::PLAYER_SIZE, path::mask::PLAYER_PATH));
            if units_end == p.end && !closed(p.from) && !closed(p.end) {
                by_units += 1;
                stops += usize::from(units_stopped);
                continue;
            }
            differ += 1;
            let near = p.units.iter().map(|u| (u.0[0] - p.end[0]).abs().max((u.0[1] - p.end[1]).abs())).min();
            println!(
                "DIFF seed {seed} n {} from {:?}{} to {:?} server end {:?}{} ours {:?} ({route:?}) with units {:?}; off {} / {}; nearest unit to the server end {:?}",
                p.n, p.from, if closed(p.from) { " CLOSED" } else { "" }, p.to, p.end, if closed(p.end) { " CLOSED" } else { "" }, ours, units_end,
                (ours[0] - p.end[0]).abs().max((ours[1] - p.end[1]).abs()), (units_end[0] - p.end[0]).abs().max((units_end[1] - p.end[1]).abs()), near,
            );
            println!("  DETAIL n {} {detail}", p.n);
        }
    }
    assert!(all > 0, "MF_PROBES requires at least one walk or run");
    println!("PROBES {all}: same end {same}, same end with units {by_units}, differ {differ}");
    println!("STEP model {}: FRW {frw}, {stops} matching ends are walk step stops before the path's last point, {path_only} probes match the path's last point only", if step { "on" } else { "off" });
    Ok(())
}

/// Compare walks to stationary units. Each JSONL row supplies `seed`, `from`, `unit`, `unit_end`
/// and `end`. The walk stops at unit distance zero. `MF_SIZE` defaults to 2 for camp NPCs.
#[test]
#[ignore = "requires external walk-to-unit JSONL files listed in MF_UNIT_PROBES"]
fn unit_walk_compare() -> Result<(), Box<dyn std::error::Error>> {
    let list = probe_files("MF_UNIT_PROBES")?;
    let files = d2r_assets::gamefiles::require();
    let frw: i32 = std::env::var("MF_FRW").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let size: i32 = std::env::var("MF_SIZE").ok().and_then(|v| v.parse().ok()).unwrap_or(2);
    let frw_effective = if frw == 0 || frw + 150 == 0 { frw } else { frw * 150 / (frw + 150) };
    let velocity = |run: bool| (100 + if run { 50 } else { 0 } + frw_effective).max(25) * (6 << 8) / 100;
    let mut grids: std::collections::BTreeMap<u32, _> = Default::default();
    let (mut all, mut same, mut moved, mut differ, mut time_err, mut timed) = (0, 0, 0, 0, 0f64, 0);
    for file in list.split(',').map(str::trim) {
        for (i, line) in probe_data(file)?.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
            let v: serde_json::Value = serde_json::from_str(line).map_err(|e| format!("{file}:{}: {e}", i + 1))?;
            let seed = v["seed"].as_u64().and_then(|n| u32::try_from(n).ok());
            let (Some(seed), Some(from), Some(unit), Some(unit_end), Some(end)) = (
                seed, probe_pair(&v["from"], 0), probe_pair(&v["unit"], 1), probe_pair(&v["unit_end"], 1), probe_pair(&v["end"], 0),
            ) else {
                return Err(format!("{file}:{}: expected seed, from, unit, unit_end and end", i + 1).into());
            };
            if !grids.contains_key(&seed) {
                grids.insert(seed, camp(files, seed)?);
            }
            let (grid, origin, _) = &grids[&seed];
            let cell = |q: [i32; 2]| [q[0] - origin[0], q[1] - origin[1]];
            let act = |c: [i32; 2]| [c[0] + origin[0], c[1] + origin[1]];
            let run = v["op"].as_i64() == Some(4);
            all += 1;
            if unit != unit_end {
                moved += 1;
                continue;
            }
            let mut presence = path::Occupancy::default();
            for u in v["units"].as_array().into_iter().flatten() {
                let (Some(class), Some(at)) = (u.get(0).and_then(|c| c.as_i64()), probe_pair(u, 1)) else { continue };
                if ![271, 338, 359, 560, 561].contains(&class) && (at[0] - from[0]).abs() + (at[1] - from[1]).abs() > 1 {
                    presence.add_unit(cell(at), path::UnitSize::None, path::mask::NO_PATH);
                }
            }
            let with = path::WithUnits { base: grid, units: &presence, ignore: None };
            let path = path::player_path_masked(&with, cell(from), cell(unit), path::PLAYER_SIZE, path::mask::PLAYER_PATH);
            // `Collision::GetDistanceBetweenUnits` <= 0 for a size 2 player: the table value is not positive (a
            // unit of size 1 adds one to every value that is not negative)
            let target = cell(unit);
            let near = move |c: path::Cell| path::source_distance(c, target) <= i32::from(size >= 2);
            let w = d2r_game::walk_step::walk_to(&with, cell(from), &path.points, path::PLAYER_SIZE, path::mask::PLAYER_PATH, velocity(run), None, Some(&near));
            // the track's last change: the server's arrival, at the 0x4B round's resolution
            let arrive = v["track"].as_array().and_then(|t| t.last()).and_then(|t| t.get(0)).and_then(|t| t.as_f64());
            let ours_s = f64::from(w.frames) / 25.;
            if act(w.end) == end {
                same += 1;
                if let Some(a) = arrive.filter(|_| w.frames > 0) {
                    time_err += a - ours_s;
                    timed += 1;
                }
            } else {
                differ += 1;
                println!("DIFF seed {seed} n {} op {} from {from:?} unit {unit:?} server end {end:?} ours {:?} ({:?}, {:?}, {} frames) path {:?} track {}", v["n"], v["op"], act(w.end), w.how, path.route, w.frames, path.points.iter().map(|c| act(*c)).collect::<Vec<_>>(), v["track"]);
            }
        }
    }
    assert!(all > moved, "MF_UNIT_PROBES requires at least one stationary target");
    println!("UNIT PROBES {all}: same end {same}, differ {differ}, unit moved {moved} (left out); FRW {frw}, size {size}; the server's last track change comes {:.3} s after the model's arrival on average ({timed} walks)", if timed > 0 { time_err / f64::from(timed) } else { 0. });
    Ok(())
}
