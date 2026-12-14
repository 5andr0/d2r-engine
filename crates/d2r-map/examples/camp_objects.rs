//! Rogue Encampment contents as generator data for lane camp: the camp's
//! preset DS1 and HD preset, every DS1 object-layer record (type, id, DS1 subtile, act and
//! joined-plan positions, the objects.txt / monpreset.txt row it names), and which HD preset
//! entities the plan already emits as placements, with every light-bearing entity.
//!
//! Usage: camp_objects --seed <map seed> [--out <camp.json>]
//! Env: D2R_WINDOW_FIXTURE_ROOT, D2R_GAME_FILES.
//!
//! Positions: DS1 object x/y are subtiles from the DS1 origin (5 per tile, 2 HD units per
//! subtile). The camp instance origin is the level origin (one preset over the level rect).
use d2r_map::generation::outdoor_official::{load_preset_ds1, preset_object_id};
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine};
use d2r_map::generation::world::WorldConfig;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

fn tsv(b: &[u8]) -> Vec<HashMap<String, String>> {
    let s = String::from_utf8_lossy(b);
    let mut lines = s.lines();
    let head: Vec<String> = lines.next().unwrap_or("").split('\t').map(str::to_string).collect();
    lines.filter(|l| !l.trim().is_empty()).map(|l| head.iter().cloned().zip(l.split('\t').map(str::to_string)).collect()).collect()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let root = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    d2r_assets::gamefiles::init_from_env()?;
    let seed: u32 = arg("--seed").ok_or("--seed")?.parse()?;
    let user = UserSeed::CommandLine(seed);
    let mut g = SeedGenerator::open(&root)?;
    let camp = g.level_plan(user, 0, 1, &PlanOptions::default())?;
    let joined = g.joined_plan(user, 0, &[1, 2], &PlanOptions::default())?;
    let camp_off = joined.levels[0].offset_tiles;
    let piece = camp.plan.pieces.first().ok_or("camp plan has no piece")?.clone();
    let (prest_name, ds1_name) = {
        let p = g.tables().prest(piece.def as i32)?;
        (p.name.clone(), p.file.get(piece.file as usize).cloned().ok_or("camp DS1 file index")?)
    };
    let ds1_path = {
        let n = ds1_name.replace('\\', "/").to_ascii_lowercase();
        if n.starts_with("data/") { n } else { format!("data/global/tiles/{n}") }
    };
    let origin = camp.level.origin_tiles;
    let (ds1, objects_txt, monpreset) = {
        let mut out = None;
        g.with_act1(user, 0, |_, src| -> Result<(), String> {
            let d = load_preset_ds1(src, ds1_path.strip_prefix("data/global/tiles/").unwrap_or(&ds1_path)).map_err(|e| e.to_string())?;
            let ob = tsv(src.read("data/global/excel/objects.txt").map_err(|e| e.to_string())?.bytes());
            let mp = tsv(src.read("data/global/excel/monpreset.txt").map_err(|e| e.to_string())?.bytes());
            out = Some((d, ob, mp));
            Ok(())
        })??;
        out.unwrap()
    };
    let tables = g.tables();
    // monpreset.txt: rows of Act 1 in file order give Place 0, 1, ...
    let act1_places: Vec<&HashMap<String, String>> = monpreset.iter().filter(|r| r.get("Act").map(|a| a.trim()) == Some("1")).collect();
    let mut rows = Vec::new();
    for &(kind, id, x, y) in &ds1.objects {
        let act_sub = [origin[0] * 5 + x as i32, origin[1] * 5 + y as i32];
        let plan_sub = [camp_off[0] * 5 + x as i32, camp_off[1] * 5 + y as i32];
        let what = match kind {
            2 => match preset_object_id(tables, &ds1, id) {
                Some(rec) => {
                    let r = objects_txt.get(rec as usize);
                    json!({"objectsRecord": rec, "objectsName": r.and_then(|r| r.get("Name")).cloned(),
                        "objectsClass": r.and_then(|r| r.get("Class")).cloned(), "objectsToken": r.and_then(|r| r.get("Token")).cloned()})
                }
                None => json!({"objectsRecord": null, "note": "ObjPreset MapId -1: skipped by the game"}),
            },
            1 => json!({"monpresetAct1Place": id, "monpreset": act1_places.get(id as usize).and_then(|r| r.get("Place")).cloned()}),
            _ => json!({}),
        };
        rows.push(json!({"type": kind, "id": id, "ds1Subtile": [x, y], "actSubtile": act_sub, "joinedPlanSubtile": plan_sub,
            "joinedPlanHd": [plan_sub[0] * 2, plan_sub[1] * 2], "row": what}));
    }
    // HD preset entities the plan emits today (camp plan as engine piece 0).
    let compute = Arc::new(RetainedRingFiles::region5(&root)?);
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), compute)?.with_plan(camp.plan.clone())?;
    let engine = WindowEngine::new(inputs, EngineConfig::default());
    let p = engine.piece(0)?;
    let a = p.record.assembly.as_ref().ok_or("not assembled")?;
    let mut components: BTreeMap<String, usize> = BTreeMap::new();
    let mut lights = Vec::new();
    let mut sources: BTreeMap<String, usize> = BTreeMap::new();
    for e in &a.entities {
        *sources.entry(e.row.source.to_string()).or_default() += 1;
        let mut has_light = false;
        for c in e.row.components.iter() {
            let ty = c["type"].as_str().unwrap_or("").to_string();
            has_light |= ty.to_ascii_lowercase().contains("light");
            *components.entry(ty).or_default() += 1;
        }
        if has_light {
            let v = e.to_value();
            lights.push(json!({"entity": e.row.entity, "source": &*e.row.source, "offsetWorld": v.get("offsetWorld"), "placement": v.get("placement"),
                "components": e.row.components.iter().filter(|c| c["type"].as_str().is_some_and(|t| t.to_ascii_lowercase().contains("light") || t == "TransformDefinitionComponent")).cloned().collect::<Vec<Value>>()}));
        }
    }
    let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
    for r in &rows {
        let k = match r["type"].as_u64() {
            Some(2) => format!("object {}", r["row"]["objectsName"].as_str().unwrap_or("(skipped)")),
            Some(1) => format!("monster place {}", r["row"]["monpreset"].as_str().unwrap_or("?")),
            o => format!("type {o:?}"),
        };
        *by_kind.entry(k).or_default() += 1;
    }
    println!("camp seed {seed}: level origin {origin:?} size {:?}; joined-plan offset {camp_off:?}", camp.level.size_tiles);
    println!("  preset def {} file {} ({}) DS1 {ds1_path} v{} act {}; {} DS1 objects", piece.def, piece.file, prest_name, ds1.version, ds1.act, ds1.objects.len());
    for (k, n) in &by_kind {
        println!("    {n} x {k}");
    }
    println!("  HD: {} placements, {} entities from {:?}", a.placements.len(), a.entities.len(), sources.keys().map(|s| s.rsplit('/').next().unwrap_or(s)).collect::<Vec<_>>());
    println!("  HD components: {components:?}");
    println!("  HD light-bearing entities: {}", lights.len());
    println!("  plan presetUnits (the DS1 object layer in the plan): {}; wild stamp units: {}", camp.plan.preset_units.len(), camp.plan.wild.units.len());
    if let Some(out) = arg("--out") {
        let doc = json!({"seed": seed, "label": "CPU generator data (coldplains), not a capture",
            "level": {"id": 1, "originTiles": origin, "sizeTiles": camp.level.size_tiles, "joinedPlanOffsetTiles": camp_off},
            "preset": {"def": piece.def, "file": piece.file, "name": prest_name, "ds1": ds1_path, "ds1Version": ds1.version, "ds1Act": ds1.act},
            "ds1Objects": rows, "ds1ObjectsByKind": by_kind,
            "hd": {"placements": a.placements.len(), "entities": a.entities.len(), "sources": sources, "componentCounts": components, "lights": lights},
            "emittedToday": {"hdPresetPlacements": a.placements.len(), "planPresetUnits": camp.plan.preset_units.len(), "wildStampUnits": camp.plan.wild.units.len(),
                "ds1ObjectLayer": "MapPlan::preset_units (JSON presetUnits): one record per DS1 object; the window assembly places the HD preset JSON entities only"}});
        std::fs::write(&out, serde_json::to_vec_pretty(&doc)?)?;
        println!("  written {out}");
    }
    Ok(())
}
