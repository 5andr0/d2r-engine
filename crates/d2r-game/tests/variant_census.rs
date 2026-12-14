//! variant: census of the variant-dependent tiles that stone leaves open, CPU only.
//!
//! - Every Act I HD preset JSON in the installed storage and its `specialTiles` list (which DT1 libraries, how
//!   many entries), every file under `data/hd/env/special/`.
//! - Plans [1, 2] and [1, 2, 3], seed 3101, after the stone picks: every variant-dependent record that is
//!   left (preset and generated room), with its key, its candidates and their flags. For each record: does any
//!   candidate carry a walk bit (0x1 / 0x8) or the missile bit 0x4, and on how many of the 25 cells do all
//!   candidates agree.
//! - The picks of plan [1, 2] with their HD focus and the viewer HUD POS, so the user can compare them in the
//!   game, and the pick under the other border policy.
//!
//! GameFiles + CascLib test (fails without D2R_GAME_FILES / CascLib), prints only; the assertions guard the
//! census inputs. Labels: MEASURED on CPU.
use d2r_map::generation::collision::{CollisionReader, CollisionTables, PieceCollision, Provenance, Status, piece_collision};
use d2r_map::generation::floors::{FloorReader, piece_floors};
use d2r_map::generation::layout::layout_tile_origin;
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use d2r_map::generation::special_tiles::{BorderPolicy, PickReader, PickTables, annotate_layout};
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine, variation_factory};
use d2r_map::generation::world::{ORIGIN_TILE, WorldConfig};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

type R<T> = Result<T, Box<dyn std::error::Error>>;

/// Walk bits of the player gate inside one DT1 sub-tile byte (wall 0x1, no player 0x8).
const WALK: u8 = 0x9;
const MISSILE: u8 = 0x4;
/// HUD POS of the user's capture minus its focus: the camera offset of view mode 1 (stone probe).
const EYE: [f64; 3] = [542.3, 441.9, 542.3];

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

fn engine_for(levels: &[i32], seed: u32) -> R<WindowEngine> {
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(seed), 0, levels, &opts)?;
    Ok(WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default()))
}

fn collision(engine: &WindowEngine, layout: &Value) -> R<PieceCollision> {
    let mut src = (engine.inputs().source)()?;
    let tables = CollisionTables::load(&mut *src).map_err(|e| e.0)?;
    let floors = piece_floors(layout, 0, ORIGIN_TILE, &engine.inputs().floors, &mut FloorReader::new(&mut *src)).map_err(|e| e.to_string())?;
    Ok(piece_collision(layout, 0, &floors, &tables, &mut CollisionReader::new(&mut *src)).map_err(|e| e.0)?)
}

/// specialTiles of one HD preset JSON: DT1 library -> entry names.
fn special_tiles(v: &Value) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    if let Some(m) = v["specialTiles"].as_object() {
        for (lib, entries) in m {
            let mut names = Vec::new();
            fn walk(o: &Value, names: &mut Vec<String>) {
                match o {
                    Value::Object(m) => {
                        if let (Some(n), true) = (m.get("name").and_then(Value::as_str), m.contains_key("presetFilename")) {
                            names.push(n.to_string());
                        }
                        m.values().for_each(|v| walk(v, names));
                    }
                    Value::Array(a) => a.iter().for_each(|v| walk(v, names)),
                    _ => {}
                }
            }
            walk(entries, &mut names);
            out.insert(lib.replace('\\', "/").to_ascii_lowercase(), names);
        }
    }
    out
}

#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn census_of_open_variant_tiles() -> R<()> {
    let endless = root().join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain");
    assert!(endless.is_dir(), "missing private input: pipeline17 terrain {}", endless.display());
    d2r_assets::gamefiles::require();
    let mut casc = d2r_assets::casc::CascSource::locate().unwrap_or_else(|e| panic!("the installed game: {}", e.0));
    use d2r_assets::source::AssetSource;

    // 1. Storage: Act I HD presets with specialTiles, and every file of the special folder.
    let list = casc.list()?;
    let special: Vec<&str> = list.iter().map(|e| e.path.as_str()).filter(|p| p.starts_with("data/hd/env/special/")).collect();
    let mut by_dir: BTreeMap<String, usize> = BTreeMap::new();
    for p in &special {
        *by_dir.entry(p.rsplit_once('/').map_or("", |x| x.0).to_string()).or_default() += 1;
    }
    eprintln!("CENSUS special folder: {} files: {by_dir:?}", special.len());
    eprintln!("CENSUS special folder root files: {:?}", special.iter().filter(|p| p.matches('/').count() == 4).collect::<Vec<_>>());
    for f in special.iter().filter(|p| p.matches('/').count() == 4) {
        let raw = casc.read(f)?;
        let v: Value = serde_json::from_slice(raw.bytes())?;
        let top: Vec<String> = v.as_object().map(|m| m.iter().map(|(k, x)| format!("{k}:{}", match x {
            Value::Array(a) => format!("[{}]", a.len()),
            Value::Object(o) => format!("{{{}}}", o.len()),
            other => other.to_string().chars().take(80).collect(),
        })).collect()).unwrap_or_default();
        let st = special_tiles(&v);
        let mut names = Vec::new();
        fn walk(o: &Value, out: &mut Vec<String>) {
            match o {
                Value::Object(m) => {
                    if let Some(n) = m.get("name").and_then(Value::as_str) {
                        let keys: Vec<&String> = m.keys().collect();
                        out.push(format!("{n} {keys:?}"));
                    }
                    m.values().for_each(|v| walk(v, out));
                }
                Value::Array(a) => a.iter().for_each(|v| walk(v, out)),
                _ => {}
            }
        }
        walk(&v, &mut names);
        eprintln!("CENSUS table {f} ({} B): top {top:?}; specialTiles libs {:?}; first named objects {:?}", raw.bytes().len(), st.iter().map(|(l, n)| (l.clone(), n.len())).collect::<Vec<_>>(), names.iter().take(6).collect::<Vec<_>>());
        let stem = f.rsplit('/').next().unwrap_or("").trim_end_matches(".json");
        let mut refs = 0usize;
        let mut ref_dirs: BTreeMap<String, usize> = BTreeMap::new();
        for e in list.iter().filter(|e| e.path.ends_with(".json") && e.path.starts_with("data/hd/env/") && !e.path.starts_with("data/hd/env/special/")) {
            let Ok(b) = casc.read(&e.path) else { continue };
            let t = String::from_utf8_lossy(b.bytes());
            if t.contains(&format!("{stem}.json")) || t.contains(&format!("special/{stem}")) {
                refs += 1;
                *ref_dirs.entry(e.path.rsplitn(2, '/').nth(1).unwrap_or("").to_string()).or_default() += 1;
            }
        }
        eprintln!("CENSUS table {stem}: named by path in {refs} other data/hd/env JSON files: {ref_dirs:?}");
    }
    let mut stems: BTreeSet<String> = BTreeSet::new();
    for p in special.iter().filter(|p| p.starts_with("data/hd/env/special/act1/")) {
        let f = p.rsplit('/').next().unwrap_or("");
        stems.insert(f.rsplitn(2, '_').nth(1).unwrap_or(f).to_string());
    }
    eprintln!("CENSUS act1 special stems (name without the trailing id): {stems:?}");
    let presets: Vec<String> = list
        .iter()
        .map(|e| e.path.clone())
        .filter(|p| p.starts_with("data/hd/env/preset/act1/") && p.ends_with(".json"))
        .collect();
    let mut lists = 0;
    let mut libs_listed: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for p in &presets {
        let v: Value = match serde_json::from_slice(casc.read(p)?.bytes()) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("CENSUS preset {p}: not JSON ({e})");
                continue;
            }
        };
        let st = special_tiles(&v);
        if v.get("specialTiles").is_none() {
            eprintln!("CENSUS preset {p}: no specialTiles key");
        }
        if !st.is_empty() {
            lists += 1;
            let summary: Vec<String> = st.iter().map(|(l, n)| format!("{l}: {} ({})", n.len(), n.iter().filter_map(|x| x.rsplit('_').next()).collect::<Vec<_>>().join(","))).collect();
            eprintln!("CENSUS preset {p}: specialTiles {}", summary.join("; "));
            for l in st.keys() {
                libs_listed.entry(l.clone()).or_default().insert(p.clone());
            }
        }
    }
    eprintln!("CENSUS {} Act I HD preset JSON, {lists} with a nonempty specialTiles; libraries listed: {:?}", presets.len(), libs_listed.iter().map(|(l, p)| (l, p.len())).collect::<Vec<_>>());
    assert!(lists > 0);
    let clusters: Vec<String> = list
        .iter()
        .map(|e| e.path.clone())
        .filter(|p| p.starts_with("data/hd/env/cluster/act1/") && p.ends_with(".json"))
        .collect();
    let mut cl_lists = Vec::new();
    let mut cl_nokey = 0;
    for p in &clusters {
        let Ok(v) = serde_json::from_slice::<Value>(casc.read(p)?.bytes()) else { continue };
        if v.get("specialTiles").is_none() {
            cl_nokey += 1;
        }
        let st = special_tiles(&v);
        if !st.is_empty() {
            cl_lists.push(format!("{p}: {:?}", st.iter().map(|(l, n)| (l.clone(), n.len())).collect::<Vec<_>>()));
        }
    }
    eprintln!("CENSUS {} Act I cluster JSON, {cl_nokey} without a specialTiles key, {} with a nonempty one: {cl_lists:?}", clusters.len(), cl_lists.len());

    // 2. Plans: the variant-dependent records left after the picks.
    for levels in [vec![1, 2], vec![1, 2, 3]] {
        let engine = engine_for(&levels, 3101)?;
        let p = engine.piece(0)?;
        let c = collision(&engine, &p.record.layout)?;
        let mut src = (engine.inputs().source)()?;
        let mut reader = CollisionReader::new(&mut *src);
        let mut by_key: BTreeMap<(i64, i64, i64, String), Vec<[i64; 2]>> = BTreeMap::new();
        for r in c.records.iter().filter(|r| r.status == Status::VariantDependent) {
            let prov = match &r.provenance {
                Provenance::Preset { source, layer, index, .. } => format!("preset {source} {layer} {index}"),
                Provenance::GeneratedRoom { cell, layer } => format!("generated room {cell:?} {layer}"),
            };
            by_key.entry((r.kind, r.style, r.sequence, prov)).or_default().push(r.tile);
        }
        // Preset floor records whose candidates are listed in the preset's HD specialTiles but that got no pick.
        let mut picked: BTreeSet<[i64; 2]> = BTreeSet::new();
        for t in p.record.layout["tiles"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
            let Some(o) = layout_tile_origin(t) else { continue };
            for pk in t["specialTilePicks"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
                picked.insert([o[0] + pk["tile"][0].as_i64().unwrap_or(0), o[1] + pk["tile"][1].as_i64().unwrap_or(0)]);
            }
        }
        let mut hd_lists: BTreeMap<String, BTreeMap<String, Vec<String>>> = BTreeMap::new();
        let mut unpicked = Vec::new();
        for r in c.records.iter().filter(|r| r.kind == 0 && !picked.contains(&r.tile)) {
            let Provenance::Preset { source, layer, .. } = &r.provenance else { continue };
            if *layer != "floor" {
                continue;
            }
            let hd = format!("data/hd/env/preset/{}.json", source.trim_start_matches("data/global/tiles/").trim_end_matches(".ds1"));
            if !hd_lists.contains_key(&hd) {
                let st = casc.read(&hd).ok().and_then(|b| serde_json::from_slice::<Value>(b.bytes()).ok()).map(|v| special_tiles(&v)).unwrap_or_default();
                hd_lists.insert(hd.clone(), st);
            }
            let st = &hd_lists[&hd];
            let listed: Vec<String> = r
                .candidates
                .iter()
                .filter(|(lib, i)| st.get(&lib.to_ascii_lowercase()).is_some_and(|n| n.iter().any(|x| x.rsplit('_').next() == Some(&i.to_string()))))
                .map(|(lib, i)| format!("{}#{i}", lib.rsplit('/').next().unwrap_or("")))
                .collect();
            if !listed.is_empty() {
                unpicked.push(format!("{:?} {} ({:?}, {} candidates, listed {listed:?})", r.tile, source.rsplit('/').next().unwrap_or(""), r.status, r.candidates.len()));
            }
        }
        let mut by_lib: BTreeMap<String, usize> = BTreeMap::new();
        for t in p.record.layout["tiles"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
            for pk in t["specialTilePicks"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
                *by_lib.entry(format!("{}#{}", pk["dt1"].as_str().unwrap_or("").rsplit('/').next().unwrap_or(""), pk["index"])).or_default() += 1;
            }
        }
        eprintln!("CENSUS plan {levels:?}: picks by DT1 tile {by_lib:?}");
        eprintln!("CENSUS plan {levels:?}: {} preset floor tiles listed in their HD specialTiles without a pick: {unpicked:?}", unpicked.len());
        eprintln!("CENSUS plan {levels:?}: {} variant-dependent records left in {} (key, origin) groups", by_key.values().map(Vec::len).sum::<usize>(), by_key.len());
        for ((kind, style, seq, prov), tiles) in &by_key {
            let r = c
                .records
                .iter()
                .find(|r| r.status == Status::VariantDependent && (r.kind, r.style, r.sequence) == (*kind, *style, *seq) && r.tile == tiles[0])
                .ok_or("record")?;
            let mut flags = Vec::new();
            for (lib, i) in &r.candidates {
                let l = reader.dt1(lib).map_err(|e| e.0)?;
                let t = l.tiles.iter().find(|t| t.index == *i).ok_or("candidate tile")?;
                flags.push((lib.rsplit('/').next().unwrap_or(lib).to_string(), *i, t.rarity, t.flags));
            }
            let agree = (0..25).filter(|&k| flags.iter().all(|f| f.3[k] == flags[0].3[k])).count();
            let walk_any = flags.iter().any(|f| f.3.iter().any(|b| b & WALK != 0));
            let walk_all_cells_agree = (0..25).all(|k| flags.iter().all(|f| f.3[k] & WALK == flags[0].3[k] & WALK));
            let missile_any = flags.iter().any(|f| f.3.iter().any(|b| b & MISSILE != 0));
            let union = flags.iter().fold(0u8, |a, f| a | f.3.iter().fold(0, |x, &b| x | b));
            let per: Vec<String> = flags.iter().map(|f| format!("{}#{} r{} walk{}", f.0, f.1, f.2, f.3.iter().filter(|&&b| b & WALK != 0).count())).collect();
            for tile in tiles {
                let (x0, z0) = (10.0 * tile[0] as f64, 10.0 * tile[1] as f64);
                let a = p.record.assembly.as_deref().ok_or("no assembly")?;
                let on: Vec<String> = a
                    .placements
                    .iter()
                    .filter_map(|q| {
                        let t = d2r_map::generation::window_producer::placement_translation(q)?;
                        ((x0..x0 + 10.0).contains(&t[0]) && (z0..z0 + 10.0).contains(&t[2])).then(|| {
                            format!("{} {} at ({:.1}, {:.1})", q.placement.value["kind"].as_str().unwrap_or("?"), q.row.resolved_model.rsplit('/').next().unwrap_or(""), t[0], t[2])
                        })
                    })
                    .collect();
                eprintln!("CENSUS     tile {tile:?} HD ({x0}..{}, {z0}..{}): {} placements drawn on it: {on:?}", x0 + 10.0, z0 + 10.0, on.len());
                for sub in p.record.layout["substitutions"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
                    let (rx, ry) = (sub["room"][0].as_i64().unwrap_or(0), sub["room"][1].as_i64().unwrap_or(0));
                    let (sx, sy) = (sub["tile"][0].as_i64().unwrap_or(0), sub["tile"][1].as_i64().unwrap_or(0));
                    let (w, h) = (sub["size"][0].as_i64().or(sub["width"].as_i64()).unwrap_or(8), sub["size"][1].as_i64().or(sub["height"].as_i64()).unwrap_or(8));
                    let o = [rx + sx, ry + sy];
                    if (o[0]..o[0] + w.max(1)).contains(&tile[0]) && (o[1]..o[1] + h.max(1)).contains(&tile[1]) {
                        let src_ds1 = sub["source"].as_str().unwrap_or("");
                        let cl = d2r_map::generation::assembly::cluster_path(src_ds1, sub["group"].as_i64().unwrap_or(-1)).unwrap_or_default();
                        let st = casc.read(&cl).ok().and_then(|b| serde_json::from_slice::<Value>(b.bytes()).ok()).map(|v| v.get("specialTiles").map(|s| s.to_string()).unwrap_or_else(|| "no key".into()));
                        eprintln!("CENSUS     tile {tile:?} substitution {sub} -> cluster {cl}: specialTiles {st:?}");
                    }
                }
            }
            eprintln!(
                "CENSUS   key ({kind},{style},{seq}) {prov}: {} tiles {:?}; {} candidates, union {union:#04x}, walk bit in any {walk_any}, walk bits equal on all cells {walk_all_cells_agree}, 0x4 in any {missile_any}, cells where all agree {agree}/25; [{}]",
                tiles.len(),
                tiles,
                flags.len(),
                per.join(", ")
            );
        }
    }

    // 3. The picks of plan [1, 2]: where to look, in the game and in the viewer.
    let engine = engine_for(&[1, 2], 3101)?;
    let p = engine.piece(0)?;
    let mut src = (engine.inputs().source)()?;
    let tables = PickTables::load(&mut *src)?;
    let mut alt = p.record.layout.clone();
    for t in alt["tiles"].as_array_mut().into_iter().flatten() {
        if let Some(o) = t.as_object_mut() {
            o.remove("specialTilePicks");
        }
    }
    annotate_layout(&mut alt, &tables, &engine.inputs().assembly.presets, &mut PickReader::default(), &mut *src, BorderPolicy::NeighbourBuilt)?;
    let a = p.record.assembly.as_deref().ok_or("no assembly")?;
    let mut n = 0;
    for (ti, t) in p.record.layout["tiles"].as_array().ok_or("tiles")?.iter().enumerate() {
        let Some(o) = layout_tile_origin(t) else { continue };
        for pk in t["specialTilePicks"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
            let lt = [pk["tile"][0].as_i64().unwrap_or(0), pk["tile"][1].as_i64().unwrap_or(0)];
            let tile = [o[0] + lt[0], o[1] + lt[1]];
            let other = alt["tiles"][ti]["specialTilePicks"]
                .as_array()
                .and_then(|v| v.iter().find(|k| k["tile"] == pk["tile"] && k["layer"] == pk["layer"]))
                .and_then(|k| k["index"].as_i64());
            let models: BTreeSet<String> = a
                .placements
                .iter()
                .filter(|q| q.placement.value["kind"] == "specialTile" && q.placement.value["def"] == t["def"] && q.placement.value["cell"] == serde_json::json!([t["x"], t["y"]]) && q.placement.value["tile"] == pk["tile"])
                .map(|q| q.row.resolved_model.rsplit('/').next().unwrap_or("").trim_end_matches("_lod0.model").to_string())
                .collect();
            let f = [10.0 * tile[0] as f64 + 5.0, 10.0 * tile[1] as f64 + 5.0];
            eprintln!(
                "PICK tile {tile:?} def {} {} local {lt:?}: {} #{} (NeighbourBuilt #{}), draws before {}; focus HD ({:.0}, {:.0}) = viewer --look {:.0},{:.0}, HUD POS {:.1} {:.1} {:.1}; models {:?}",
                t["def"],
                engine.inputs().assembly.presets.hd_preset(t["def"].as_i64().unwrap_or(-1), t["fileIndex"].as_i64().unwrap_or(-1)).unwrap_or_default().rsplit('/').next().unwrap_or("").to_string(),
                pk["dt1"].as_str().unwrap_or("").rsplit('/').next().unwrap_or(""),
                pk["index"],
                other.map_or("-".into(), |x| x.to_string()),
                pk["drawsBefore"],
                f[0],
                f[1],
                f[0],
                f[1],
                f[0] + EYE[0],
                EYE[1],
                f[1] + EYE[2],
                models
            );
            n += 1;
        }
    }
    eprintln!("CENSUS plan [1, 2]: {n} picks");
    assert_eq!(n, 14);
    Ok(())
}
