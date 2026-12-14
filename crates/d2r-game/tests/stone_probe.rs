//! stone PROBE (diagnostic, prints only): which collision cells block around a HD position of
//! the seed-3101 Rogue Encampment + Blood Moor plan, and which DT1 record / object footprint each
//! comes from. GameFiles test, CPU only. Env: STONE_HD="x,z" (default the user's 1282.2,1061.9),
//! STONE_R (cell radius, default 10).
use d2r_game::objcol::{self, ObjectCollisionTable, ObjectSpawn};
use d2r_game::walkability::CollisionGrid;
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine, variation_factory};
use d2r_map::generation::world::WorldConfig;
use std::path::PathBuf;
use std::sync::Arc;

/// Step K records of plan piece 0, as `WindowEngine::piece_gate` builds the gate (the same layout, picks
/// included).
pub fn full_collision(engine: &WindowEngine) -> Result<d2r_map::generation::collision::PieceCollision, Box<dyn std::error::Error>> {
    use d2r_map::generation::collision::{CollisionReader, CollisionTables, piece_collision};
    use d2r_map::generation::floors::{FloorReader, piece_floors};
    let p = engine.piece(0)?;
    let mut src = (engine.inputs().source)()?;
    let tables = CollisionTables::load(&mut *src).map_err(|e| e.0)?;
    let floors = piece_floors(&p.record.layout, 0, d2r_map::generation::world::ORIGIN_TILE, &engine.inputs().floors, &mut FloorReader::new(&mut *src)).map_err(|e| e.to_string())?;
    Ok(piece_collision(&p.record.layout, 0, &floors, &tables, &mut CollisionReader::new(&mut *src)).map_err(|e| e.0)?)
}

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn probe_blocking_cells_around_hd() -> Result<(), Box<dyn std::error::Error>> {
    let endless = root().join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain");
    assert!(endless.is_dir(), "missing private input: pipeline17 terrain {}", endless.display());
    let files = d2r_assets::gamefiles::require();
    let hd: Vec<f32> = std::env::var("STONE_HD").unwrap_or("1282.2,1061.9".into()).split(',').map(|v| v.trim().parse().unwrap()).collect();
    let r: i64 = std::env::var("STONE_R").ok().and_then(|v| v.parse().ok()).unwrap_or(10);
    let table = ObjectCollisionTable::parse(&files.read("data/global/excel/objects.txt")?)?;
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let levels: Vec<i32> = std::env::var("STONE_LEVELS").unwrap_or("1,2,3".into()).split(',').map(|v| v.trim().parse().unwrap()).collect();
    let seed: u32 = std::env::var("STONE_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(3101);
    let j = g.joined_plan(UserSeed::CommandLine(seed), 0, &levels, &opts)?;
    for &l in &levels {
        eprintln!("level {l} centre tiles {:?} start hd {:?} {:?}", j.level_centre_tiles(l), j.level_start_hd(l), j.levels.iter().find(|x| x.level == l).map(|x| (x.offset_tiles, x.size_tiles)));
    }
    let engine = WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default());
    let full = full_collision(&engine)?;
    let gate = full.gate.clone().ok_or("no gate")?;
    let byte = CollisionGrid::from_bmcol(&gate.to_bmcol())?;
    let c = [(hd[0] / 2.0).floor() as i64, (hd[1] / 2.0).floor() as i64];
    eprintln!("plan tiles {:?} grid {}x{} centre cell {c:?} tile {:?}", j.plan.size_cells, byte.width, byte.height, [c[0] / 5, c[1] / 5]);

    // Object footprints (as generated::plan_collision stamps them).
    let mut objs: Vec<(String, [i64; 2], i32)> = vec![];
    for u in j.plan.preset_units.iter().filter(|u| u.unit_type == 2) {
        if let Some(rec) = u.objects_record {
            objs.push((format!("preset {} {:?}", rec, u.name), [u.subtile[0] as i64, u.subtile[1] as i64], rec));
        }
    }
    let o = d2r_map::generation::world::ORIGIN_TILE;
    let op = objcol::ObjPresetMap::parse(&files.read("data/global/excel/objpreset.txt")?, &table)?;
    for u in j.plan.wild.units.iter() {
        let cell = [(u.room[0] as i64 - o[0]) * 5 + u.subtile[0] as i64, (u.room[1] as i64 - o[1]) * 5 + u.subtile[1] as i64];
        if (cell[0] - c[0]).abs() <= r + 6 && (cell[1] - c[1]).abs() <= r + 6 {
            eprintln!("wild unit near: type {} id {} cell {cell:?} {:?}", u.unit_type, u.id, u);
        }
        if u.unit_type == 2 {
            if let Some(rec) = objcol::ds1_object_record(7, j.plan.act as u32, u.id, &op) {
                objs.push((format!("wild id {} rec {}", u.id, rec), cell, rec));
            }
        }
    }
    let mut grid = byte.clone();
    let spawns: Vec<_> = objs.iter().map(|(_, cell, rec)| ObjectSpawn { record: *rec, cell: *cell, mode: 0 }).collect();
    objcol::stamp_spawned(&mut grid, &table, spawns.iter().copied());

    // Map
    eprintln!("map: '.' open, '#' DT1 flag block, '?' unknown, 'O' object footprint, '@' centre");
    for z in c[1] - r..=c[1] + r {
        let mut line = format!("{z:5} ");
        for x in c[0] - r..=c[0] + r {
            let ch = if x < 0 || z < 0 || x >= byte.width as i64 || z >= byte.height as i64 {
                ' '
            } else if [x, z] == c {
                '@'
            } else if !byte.cell_open(x, z) {
                if byte.known[(z * byte.width as i64 + x) as usize] == 0 { '?' } else { '#' }
            } else if !grid.cell_open(x, z) {
                'O'
            } else {
                '.'
            };
            line.push(ch);
        }
        eprintln!("{line}");
    }
    eprintln!("x from {} to {}", c[0] - r, c[0] + r);

    // Records touching the window's tiles.
    let (t0, t1) = ([(c[0] - r) / 5, (c[1] - r) / 5], [(c[0] + r) / 5, (c[1] + r) / 5]);
    for rec in &full.records {
        if rec.tile[0] < t0[0] || rec.tile[0] > t1[0] || rec.tile[1] < t0[1] || rec.tile[1] > t1[1] {
            continue;
        }
        let blocks = rec.flags.map_or(true, |f| f.iter().any(|&b| b & 9 != 0)) || rec.status != d2r_map::generation::collision::Status::Invariant;
        if rec.kind == 0 && !blocks {
            continue;
        }
        eprintln!(
            "record tile {:?} type {} packed {:#x} style {} seq {} status {:?} flags {:?} cand {:?} prov {:?}",
            rec.tile, rec.kind, rec.packed, rec.style, rec.sequence, rec.status, rec.flags, rec.candidates, rec.provenance
        );
    }
    for (name, cell, rec) in &objs {
        if (cell[0] - c[0]).abs() <= r + 4 && (cell[1] - c[1]).abs() <= r + 4 {
            let row = table.row(*rec);
            eprintln!("object {name} cell {cell:?} row {:?}", row.map(|r| (&r.name, &r.class, r.size, r.has_collision[0])));
        }
    }
    Ok(())
}

/// Census over the whole plan: every gate record that is not invariant (the gate closes its 25
/// cells as unknown), grouped by provenance file and DT1 key, with the HD `specialTiles` coverage of
/// its candidates (preset JSON or cluster JSON of the same DS1).
#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn census_variant_dependent_tiles() -> Result<(), Box<dyn std::error::Error>> {
    let endless = root().join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain");
    assert!(endless.is_dir(), "missing private input: pipeline17 terrain {}", endless.display());
    use d2r_map::generation::collision::{Provenance, Status};
    let files = d2r_assets::gamefiles::require();
    let root = root();
    let levels: Vec<i32> = std::env::var("STONE_LEVELS").unwrap_or("1,2,3".into()).split(',').map(|v| v.trim().parse().unwrap()).collect();
    let seed: u32 = std::env::var("STONE_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(3101);
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(seed), 0, &levels, &opts)?;
    let engine = WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default());
    let full = full_collision(&engine)?;
    let level_of = |t: [i64; 2]| {
        j.levels
            .iter()
            .find(|l| (l.offset_tiles[0] as i64..(l.offset_tiles[0] + l.size_tiles[0]) as i64).contains(&t[0]) && (l.offset_tiles[1] as i64..(l.offset_tiles[1] + l.size_tiles[1]) as i64).contains(&t[1]))
            .map_or(0, |l| l.level)
    };
    let mut special: std::collections::HashMap<String, std::collections::BTreeSet<String>> = Default::default();
    let mut groups: std::collections::BTreeMap<(i32, String, String, i64, i64, i64, String), (usize, usize, usize)> = Default::default();
    let (mut total, mut closed_union) = (0usize, 0usize);
    let all = std::env::var("STONE_ALL").is_ok();
    for r in full.records.iter().filter(|r| all || r.status != Status::Invariant) {
        let (src, layer) = match &r.provenance {
            Provenance::Preset { source, layer, .. } => (source.clone(), *layer),
            Provenance::GeneratedRoom { layer, .. } => ("generated room".to_string(), *layer),
        };
        // HD preset of the DS1: data/hd/env/preset/<rel>.json (assembly preset rule).
        let hd = src.strip_prefix("data/global/tiles/").map(|s| format!("data/hd/env/preset/{}.json", s.trim_end_matches(".ds1")));
        let covered = match &hd {
            Some(h) => {
                if !special.contains_key(h) {
                    let mut set = std::collections::BTreeSet::new();
                    if let Ok(b) = files.read(h) {
                        let v: serde_json::Value = serde_json::from_slice(&b)?;
                        for (k, arr) in v["specialTiles"].as_object().into_iter().flatten() {
                            for t in arr.as_array().into_iter().flatten() {
                                let name = t["name"].as_str().unwrap_or("");
                                let idx = name.rsplit('_').next().unwrap_or("");
                                set.insert(format!("{}#{}", k.to_ascii_lowercase().replace(char::from(92), "/").trim_start_matches("data/global/tiles/").to_string(), idx));
                            }
                        }
                    }
                    special.insert(h.clone(), set);
                }
                let set = &special[h];
                let n = r.candidates.iter().filter(|(lib, i)| set.contains(&format!("{}#{}", lib.trim_start_matches("data/global/tiles/"), i))).count();
                format!("{n}/{} candidates with a special preset", r.candidates.len())
            }
            None => "no HD preset (generated room)".into(),
        };
        if all && (covered.starts_with("0/") || covered.starts_with("no HD")) {
            continue;
        }
        // Cells blocked by at least one candidate (the envelope) vs the 25 the gate closes.
        let mut union = 0;
        if r.status == Status::VariantDependent {
            let mut m = [false; 25];
            for (lib, i) in &r.candidates {
                let b = files.read(lib)?;
                let tiles = d2r_map::generation::collision::parse_dt1_collision(&b)?;
                for (k, f) in tiles[*i as usize].flags.iter().enumerate() {
                    m[k] |= f & 9 != 0;
                }
            }
            union = m.iter().filter(|&&x| x).count();
        }
        total += 1;
        closed_union += union;
        let libs: std::collections::BTreeSet<_> = r.candidates.iter().map(|c| c.0.trim_start_matches("data/global/tiles/").to_string()).collect();
        let key = (level_of(r.tile), src, format!("{layer} {libs:?}"), r.kind, r.style, r.sequence, format!("{:?} {covered}", r.status));
        let e = groups.entry(key).or_default();
        e.0 += 1;
        e.1 += 25;
        e.2 += union;
    }
    eprintln!("seed {seed} levels {levels:?}: {total} non-invariant gate records (25 cells each closed as unknown); envelope cells {closed_union}");
    for ((lv, src, lib, k, s, q, st), (n, cells, union)) in &groups {
        eprintln!("  level {lv} {src} {lib} key ({k},{s},{q}) {st}: {n} tiles, {cells} cells closed, {union} cells blocked by some variant");
    }
    Ok(())
}
