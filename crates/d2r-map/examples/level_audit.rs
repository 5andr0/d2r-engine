//! Walkable-level audit of a seed plan (coldplains, user request 2026-11-19 "one full
//! Blood Moor map to walk around"): pieces with their DS1 and warp slots, warp points,
//! assembly issues, every window of the plan staged (ready / void / outside / refused),
//! and the static collision: the largest walkable component and where it touches the plan
//! edge (an edge contact away from a level exit is a leak).
//!
//! Usage: level_audit --seed <map seed> --level <name|id>[+<name|id>...] [--gate <out.bmcol>]
//!        [--plan-out <joined.json>] [--pgm <walk.pgm>] (a `+` list audits the joined plan, `SeedGenerator::joined_plan`)
//! Env: D2R_WINDOW_FIXTURE_ROOT, D2R_GAME_FILES (GameFiles route, as the viewer).
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator, level_refs, level_slug};
use d2r_map::generation::stream_source::WindowKey;
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine};
use d2r_map::generation::world::WorldConfig;
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let root = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    d2r_assets::gamefiles::init_from_env()?;
    let seed: u32 = arg("--seed").ok_or("--seed")?.parse()?;
    let levels = level_refs(&arg("--level").ok_or("--level")?).ok_or("unknown level")?;
    let user = UserSeed::CommandLine(seed);
    let mut g = SeedGenerator::open(&root)?;
    let world = g.act1_world(user, 0)?;
    let (plan, origin) = if let [level] = levels[..] {
        let sp = g.level_plan(user, 0, level, &PlanOptions::default())?;
        println!("== {} seed {seed}: origin {:?} size {:?} tiles, vis {:?}", sp.level.name, sp.level.origin_tiles, sp.level.size_tiles, sp.plan.vis);
        for (k, &n) in sp.plan.vis.iter().enumerate().filter(|(_, n)| **n != 0) {
            let r = world.levels.iter().find(|l| l.level == n);
            println!("  vis slot {k}: level {n} {} rect {:?}", level_slug(n).unwrap_or("?"), r.map(|l| (l.origin_tiles, l.size_tiles)));
        }
        let warps = g.act1_level_warps(user, 0, &sp.layout)?;
        for p in &warps.points {
            println!("  warp point room {} subtile {:?} -> act tile {:?}", p.room, p.subtile, [p.subtile[0] / 5, p.subtile[1] / 5]);
        }
        (sp.plan, sp.level.origin_tiles)
    } else {
        let t_plan = std::time::Instant::now();
        let j = g.joined_plan(user, 0, &levels, &PlanOptions::default())?;
        let plan_ms = t_plan.elapsed().as_secs_f64() * 1e3;
        // A second seed on the warm generator: the run-time re-roll cost.
        let t2 = std::time::Instant::now();
        let _ = g.joined_plan(UserSeed::CommandLine(seed.wrapping_add(1).max(1)), 0, &levels, &PlanOptions::default())?;
        println!("  joined plan time: {plan_ms:.1} ms (first, cold tables), {:.1} ms (seed {} on the warm generator)", t2.elapsed().as_secs_f64() * 1e3, seed.wrapping_add(1).max(1));
        println!("== joined {levels:?} seed {seed}: origin {:?} size {:?} cells", j.plan.origin_tiles, j.plan.size_cells);
        for l in &j.levels {
            println!("  level {} {}: act origin {:?} size {:?}, plan offset {:?}, pieces {:?}, out rooms {:?}", l.level, l.name, l.origin_tiles, l.size_tiles, l.offset_tiles, l.pieces, l.wild_rooms);
        }
        if let Some(out) = arg("--plan-out") {
            std::fs::write(out, serde_json::to_vec_pretty(&j)?)?;
        }
        (j.plan.clone(), j.plan.origin_tiles)
    };
    let compute = Arc::new(RetainedRingFiles::region5(&root)?);
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), compute)?;
    for p in &plan.pieces {
        let ds1 = inputs.floors.preset_ds1(p.def as i64, p.file as i64).unwrap_or_else(|| "?".into());
        let slots: Vec<String> = (0..8).filter(|k| p.room_flags & (0x10 << k) != 0).map(|k| format!("exit slot {k} -> level {}", plan.vis[k])).collect();
        let other = p.room_flags & !(0xff0);
        println!("  piece def {:>3} file {} cell {:?} {} {}{}", p.def, p.file, p.cell, ds1.rsplit('/').next().unwrap_or(&ds1), slots.join(", "), if other != 0 { format!(" flags {other:#x}") } else { String::new() });
    }
    println!("  wild: {} out rooms, {} substitutions, {} units", plan.wild.rooms.len(), plan.wild.substitutions.len(), plan.wild.units.len());
    let inputs = inputs.with_plan(plan.clone())?;
    let engine = WindowEngine::new(inputs, EngineConfig::default());
    let piece = engine.piece(0)?;
    let a = piece.record.assembly.as_ref().ok_or("not assembled")?;
    let mut issues: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for i in a.issues() {
        let v = serde_json::to_value(i.to_string()).unwrap_or_default();
        let s = v.as_str().unwrap_or("").to_string();
        let j: serde_json::Value = serde_json::from_str(&s).unwrap_or(serde_json::Value::Null);
        let reason = j["reason"].as_str().unwrap_or(&s).to_string();
        issues.entry(reason).or_default().push(j["path"].as_str().unwrap_or("").rsplit('/').next().unwrap_or("").to_string());
    }
    println!("  assembly: {} placements, {} missing presets, {} issues", a.placements.len(), a.missing_presets.len(), a.issue_count());
    for (r, v) in &issues {
        let mut d = v.clone();
        d.sort();
        d.dedup();
        println!("    {} x {r}: {:?}", v.len(), d);
    }
    println!("  floors: {} records, {} unresolved", piece.floor_records, piece.floor_unresolved);
    let tiles = [plan.size_cells[0] as i64 * 8, plan.size_cells[1] as i64 * 8];
    let (mut ready, mut outside, mut void, mut refused) = (0, 0, Vec::new(), Vec::new());
    for z in (0..tiles[1]).step_by(16) {
        for x in (0..tiles[0]).step_by(16) {
            let key = WindowKey::new(x, z)?;
            match engine.stage(key) {
                Ok(None) => outside += 1,
                Ok(Some(_)) => ready += 1,
                Err(e) if e.to_string().contains("no terrain stamps") => void.push(key.to_string()),
                Err(e) => refused.push(format!("{key}: {e}")),
            }
        }
    }
    println!("  windows: {ready} ready, {outside} outside, void {void:?}, refused {refused:?}");
    let gate = engine.piece_gate(0)?;
    if let Some(out) = arg("--gate") {
        std::fs::write(out, gate.to_bmcol())?;
    }
    let (w, h) = (gate.width as usize, gate.height as usize);
    let (lw, lh) = ((tiles[0] * 5) as usize, (tiles[1] * 5) as usize);
    let walk = |x: usize, z: usize| x < lw.min(w) && z < lh.min(h) && gate.known[z * w + x] != 0 && gate.flags[z * w + x] & 9 == 0;
    // `--pgm <out>`: the static walk map as a binary PGM, one byte per subtile (2 HD), 255 =
    // walkable (known, flags & 9 == 0), else 0; the layout of the viewer's collision.pgm.
    if let Some(out) = arg("--pgm") {
        let mut b = format!("P5
{w} {h}
255
").into_bytes();
        b.extend((0..w * h).map(|i| if walk(i % w, i / w) { 255u8 } else { 0 }));
        std::fs::write(out, b)?;
    }
    let mut comp = vec![u32::MAX; w * h];
    let mut sizes = Vec::new();
    for s in 0..w * h {
        let (sx, sz) = (s % w, s / w);
        if comp[s] != u32::MAX || !walk(sx, sz) {
            continue;
        }
        let id = sizes.len() as u32;
        let mut n = 0usize;
        let mut q = VecDeque::from([s]);
        comp[s] = id;
        while let Some(c) = q.pop_front() {
            n += 1;
            let (cx, cz) = (c % w, c / w);
            for (dx, dz) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
                let (nx, nz) = (cx as i64 + dx, cz as i64 + dz);
                if nx < 0 || nz < 0 {
                    continue;
                }
                let (nx, nz) = (nx as usize, nz as usize);
                let i = nz * w + nx;
                if nx < w && nz < h && comp[i] == u32::MAX && walk(nx, nz) {
                    comp[i] = id;
                    q.push_back(i);
                }
            }
        }
        sizes.push(n);
    }
    let main = (0..sizes.len()).max_by_key(|&i| sizes[i]).unwrap_or(0) as u32;
    let walkable: usize = sizes.iter().sum();
    println!(
        "  collision: {}x{} subtiles (level {}x{}), walkable {walkable}, {} components, largest {}",
        w,
        h,
        lw,
        lh,
        sizes.len(),
        sizes.get(main as usize).copied().unwrap_or(0)
    );
    // Room-less tiles (no biome, so no terrain stamp) inside and outside the walkable area.
    let lt = [tiles[0] as usize, tiles[1] as usize];
    let (mut reach, mut closed) = (BTreeMap::<[usize; 2], usize>::new(), 0usize);
    for tz in 0..lt[1] {
        for tx in 0..lt[0] {
            if piece.biomes.contains_key(&[tx as i64, tz as i64]) {
                continue;
            }
            let hit = (0..25).any(|i| {
                let (x, z) = (tx * 5 + i % 5, tz * 5 + i / 5);
                x < w && z < h && comp[z * w + x] == main
            });
            if hit {
                *reach.entry([tx / 8, tz / 8]).or_default() += 1;
            } else {
                closed += 1;
            }
        }
    }
    println!(
        "  room-less tiles: {} reachable by the main walkable component (by cell {:?}), {closed} unreachable",
        reach.values().sum::<usize>(),
        reach
    );
    // Void windows: walkable cells of the main component and room tiles inside them.
    for v in &void {
        let k = WindowKey::parse(v)?;
        let (mut walk_n, mut room_tiles) = (0usize, 0usize);
        for tz in k.z..k.z + 16 {
            for tx in k.x..k.x + 16 {
                room_tiles += piece.biomes.contains_key(&[tx, tz]) as usize;
                for i in 0..25 {
                    let (x, z) = (tx as usize * 5 + i % 5, tz as usize * 5 + i / 5);
                    walk_n += (x < w && z < h && comp[z * w + x] == main) as usize;
                }
            }
        }
        println!("  void window {v}: {room_tiles} room tiles, {walk_n} walkable subtiles of the main component");
    }
    // Edge contacts of the largest component, as runs in act tiles.
    let o = [origin[0] as i64, origin[1] as i64];
    let edges: [(&str, Vec<(usize, usize)>); 4] = [
        ("north", (0..lw).map(|x| (x, 0)).collect()),
        ("south", (0..lw).map(|x| (x, lh - 1)).collect()),
        ("west", (0..lh).map(|z| (0, z)).collect()),
        ("east", (0..lh).map(|z| (lw - 1, z)).collect()),
    ];
    for (name, cells) in edges {
        let mut runs: Vec<[i64; 4]> = Vec::new();
        for (x, z) in cells {
            if x >= w || z >= h || comp[z * w + x] != main {
                continue;
            }
            let t = [o[0] + x as i64 / 5, o[1] + z as i64 / 5];
            match runs.last_mut() {
                Some(r) if (t[0] - r[2]).abs() <= 1 && (t[1] - r[3]).abs() <= 1 => {
                    r[2] = t[0];
                    r[3] = t[1];
                }
                _ => runs.push([t[0], t[1], t[0], t[1]]),
            }
        }
        println!("  edge {name}: {} runs of the main component touch it (act tiles from..to) {:?}", runs.len(), runs);
    }
    Ok(())
}
