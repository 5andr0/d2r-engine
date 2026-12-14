//! CPU check of the placement-driven engine: stages 1-4 (piece, floors,
//! stamps, BMTC1101 ring packet) for every window of a one-piece plan.
//!
//! Usage: plan_stage --piece <def>[:<file>] [--seed <level seed>] [--plan <json>]
//!        [--variant-source original (default) | omit] [--variant-interim first] [--grep <substr>]
//!        [--seed <map seed> --level <Act I level name|id>]
//!        [--part-census <out.json>] [--census-models <stem,stem,...>]
//! Env: D2R_WINDOW_FIXTURE_ROOT (repo with the from_window_sources inputs); D2R_GAME_FILES for the GameFiles route.
//!
//! `--part-census`: every visible part of every placement of piece 0 classified by the
//! renderer admission rules of `window_packets::instance_generation::resolve` (restated here, as
//! instance_generation restates packet.rs): Bank = StandardMaterial only / raw stride 20 /
//! Albedo+Normal+ORM with texture tag 61|62 / AUTHORED slot-12 gate (ORM BC3 alpha selects
//! 255 in every block of every level); Foliage = FoliageMaterial only / stride 24 /
//! +Backscatter, tag 61|62 (63 foliage). Parts are read through `model_import` (the
//! GameFiles catalog is import-only).
use d2r_map::generation::stream_source::WindowKey;
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine};
use d2r_map::generation::world::WorldConfig;
use d2r_map::placement::{MapPlan, standalone_plan};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let root = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    // GameFiles route when D2R_GAME_FILES is set (as the viewer does at start).
    if let Some(g) = d2r_assets::gamefiles::init_from_env()? {
        println!("gamefiles: mirror {}", g.mirror().display());
    }
    let t = Instant::now();
    let compute = Arc::new(RetainedRingFiles::region5(&root)?);
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), compute)?;
    let plan = match (arg("--plan"), arg("--piece")) {
        (None, None) if arg("--level").is_some() => {
            use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator, level_ref};
            let level = arg("--level").unwrap();
            let id = level_ref(&level).ok_or("--level: unknown Act I level")?;
            let seed: u32 = arg("--seed").ok_or("--level needs --seed")?.parse()?;
            let sp = SeedGenerator::open(&root)?.act1_level_plan(
                d2r_map::generation::seed_pairing::UserSeed::CommandLine(seed),
                0,
                id,
                &PlanOptions { variation: None },
            )?;
            println!("seed facts {}", sp.facts_json());
            sp.plan
        }
        (Some(p), _) => serde_json::from_slice::<MapPlan>(&std::fs::read(p)?)?,
        (None, Some(spec)) => standalone_plan(&inputs.layout, &spec, arg("--seed").map_or(Ok(1), |s| s.parse())?)?,
        _ => return Err("--piece <def>[:<file>] or --plan <json>".into()),
    };
    println!("plan {}", serde_json::to_string(&plan)?);
    {
        use d2r_map::generation::window_producer::{VariationChoice, set_variation_choice, variation_label};
        // Default: original (window_producer::VARIATION_CHOICE); `omit` = components omitted.
        match arg("--variant-source").as_deref() {
            Some("original") => set_variation_choice(VariationChoice::Original),
            Some("omit") => set_variation_choice(VariationChoice::Omit),
            Some(other) => return Err(format!("--variant-source {other}: `original` (default) or `omit`").into()),
            None => {}
        }
        if arg("--variant-interim").as_deref() == Some("first") {
            set_variation_choice(VariationChoice::InterimFirst);
        }
        println!("variation source: {:?}", variation_label());
    }
    let inputs = inputs.with_plan(plan)?;
    let engine = WindowEngine::new(inputs, EngineConfig::default());
    println!("inputs {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
    let p = engine.piece(0)?;
    let a = p.record.assembly.as_ref().ok_or("piece 0 not assembled")?;
    println!(
        "piece 0: {} placements, {} entities, {} biomes, {} missing presets, {} issues; floors {} records ({} unresolved)",
        a.placements.len(),
        a.entities.len(),
        a.biomes.len(),
        a.missing_presets.len(),
        a.issue_count(),
        p.floor_records,
        p.floor_unresolved
    );
    if let Some(g) = arg("--grep") {
        for p in a.placements.iter().filter(|p| p.row.resolved_model.contains(g.as_str())) {
            let pos = d2r_map::generation::window_producer::placement_translation(p);
            println!("placement {} at {pos:?} offset {:?} visibleLayers {:?}", p.row.resolved_model, p.offset.to_value(), p.row.visible_layers());
        }
        for i in a.issues().map(|i| i.to_string()).filter(|i| i.contains(g.as_str())) {
            println!("issue {i}");
        }
    }
    if let Some(out) = arg("--part-census") {
        let census = part_census(a, arg("--census-models").unwrap_or_default())?;
        std::fs::write(&out, serde_json::to_vec_pretty(&census)?)?;
        println!("part census written to {out}: {}", census["byReason"]);
    }
    {
        let hood = engine.neighbourhood(0)?;
        println!("piece 0 stamps: {} (scene places {})", hood.stamps.stamps.len(), a.placements.len());
        let mut kinds: std::collections::BTreeMap<String, usize> = Default::default();
        for b in &a.biomes {
            *kinds.entry(b.to_string().chars().take(120).collect()).or_default() += 1;
        }
        for (k, n) in kinds.iter().take(8) {
            println!("biome x{n}: {k}");
        }
    }
    let gate = engine.piece_gate(0)?;
    println!(
        "piece 0 collision: {}x{} subtiles, known {}, blocked {}",
        gate.width,
        gate.height,
        gate.known_count(),
        gate.blocked_known()
    );
    if let Some(out) = arg("--write-gate") {
        std::fs::write(&out, gate.to_bmcol())?;
        println!("gate written to {out} (origin {:?})", gate.origin);
    }
    for z in [-16i64, 0, 16] {
        for x in [-16i64, 0, 16] {
            let key = WindowKey::new(x, z)?;
            let t = Instant::now();
            match engine.stage(key) {
                Ok(None) => println!("window {key}: outside"),
                Ok(Some(s)) => println!(
                    "window {key}: piece {} stamps {} packet {} B floors-unresolved {} ({:.0} ms)",
                    s.piece,
                    s.neighbourhood.stamps.stamps.len(),
                    s.packet.byte_len(),
                    s.floor_unresolved,
                    t.elapsed().as_secs_f64() * 1e3
                ),
                Err(e) => println!("window {key}: {e}"),
            }
        }
    }
    Ok(())
}

/// Texture facts the admission rules read: tag, and the slot-12 gate over every level.
fn texture_facts(roots: &d2r_map::generation::model_import::ModelRoots, path: &str) -> Result<(u16, bool), String> {
    let b = roots.read(&path.to_lowercase()).map_err(|e| e.to_string())?;
    let u = |at: usize| -> Result<u32, String> { b.get(at..at + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap())).ok_or("texture header".to_string()) };
    let tag = u16::from_le_bytes([b[4], b[5]]);
    let mips = u(28)? as usize;
    let mut opaque = true;
    for i in 0..mips {
        let e = 36 + 8 * i;
        let (n, start) = (u(e)? as usize, e + 4 + u(e + 4)? as usize);
        let level = b.get(start..start + n).ok_or("texture level range")?;
        for k in level.chunks(16).filter(|k| k.len() >= 8) {
            let (a, c) = (k[0] as f64, k[1] as f64);
            let pal: Vec<f64> = if a > c {
                [a, c].into_iter().chain((1..7).map(|q| ((7 - q) as f64 * a + q as f64 * c) / 7.0)).collect()
            } else {
                [a, c].into_iter().chain((1..5).map(|q| ((5 - q) as f64 * a + q as f64 * c) / 5.0)).chain([0.0, 255.0]).collect()
            };
            let bits = u64::from_le_bytes([k[2], k[3], k[4], k[5], k[6], k[7], 0, 0]);
            if (0..16).any(|q| pal[((bits >> (3 * q)) & 7) as usize] != 255.0) {
                opaque = false;
            }
        }
    }
    Ok((tag, opaque))
}

type Verdicts = Vec<(u32, String, serde_json::Value)>;

/// Admission verdict of every part of one original model (layer, verdict, facts).
fn model_verdicts(
    roots: &d2r_map::generation::model_import::ModelRoots,
    tex: &mut std::collections::HashMap<String, Result<(u16, bool), String>>,
    model: &str,
) -> Verdicts {
    use serde_json::json;
    let m = match roots.import(model) {
        Ok(m) => m,
        Err(e) => return vec![(u32::MAX, format!("skipped: model import error {e}"), json!({}))],
    };
    let mut list = Vec::new();
    // Admission verdict for one technique set (the runtime passes the MESH's set: every
    // inventory row whose mesh name equals the part name, MaterialRecord::techniques).
    let mut judge = |part: &d2r_map::generation::model_import::ImportedPart, techs: &[String], stride: Option<u32>| -> (String, Vec<serde_json::Value>) {
        let fam: Option<(&str, u32, &[&str])> = match techs {
            [t] if t == "StandardMaterial" => Some(("bank", 20, &["AlbedoTexture", "NormalTexture", "ORMTexture"])),
            [t] if t == "FoliageMaterial" => Some(("foliage", 24, &["AlbedoTexture", "NormalTexture", "ORMTexture", "BackscatterTexture"])),
            _ => None,
        };
        let mut tags = Vec::new();
        let v = match fam {
            None if techs.is_empty() => "skipped: no material technique".to_string(),
            None => format!("skipped: technique {}", techs.join("+")),
            Some((f, want, _)) if stride != Some(want) => format!("skipped: {f} stride {stride:?}"),
            Some((f, _, maps)) => {
                let mut v = format!("drawn: {f}");
                for (slot, name) in maps.iter().enumerate() {
                    let Some((_, path)) = part.material_maps.iter().find(|(u, _)| u == name) else {
                        v = format!("skipped: {f} missing {name}");
                        break;
                    };
                    match tex.entry(path.to_lowercase()).or_insert_with(|| texture_facts(roots, path)).clone() {
                        Err(e) => {
                            v = format!("skipped: {f} texture unreadable {e}");
                            break;
                        }
                        Ok((tag, opaque)) => {
                            tags.push(json!({"slot": 10 + slot, "map": name, "path": path, "tag": tag, "alphaAll255": opaque}));
                            if !(tag == 61 || tag == 62 || (f == "foliage" && tag == 63)) {
                                v = format!("skipped: {f} {name} texture tag {tag}");
                                break;
                            }
                            if f == "bank" && slot == 2 && !opaque {
                                v = "skipped: bank slot-12 ORM BC3 alpha not all 255 (AUTHORED gate)".into();
                                break;
                            }
                        }
                    }
                }
                v
            }
        };
        (v, tags)
    };
    let mut seen: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for part in &m.parts {
        let rows: Vec<String> = m.materials.iter().filter(|t| t.mesh == part.name).map(|t| t.technique.clone().unwrap_or_else(|| "None".into())).collect();
        // Section k of a mesh = its k-th inventory row (parts and rows share the import order).
        let k = seen.entry(part.name.as_str()).or_default();
        let section = rows.get(*k).cloned();
        *k += 1;
        let mut techs = rows.clone();
        techs.sort();
        techs.dedup();
        let stride = m.raw.iter().find(|r| r.name == part.name).and_then(|r| r.vertices.as_ref().map(|v| v.stride));
        let (verdict, tags) = judge(part, &techs, stride);
        let (section_verdict, _) = judge(part, section.as_slice(), stride);
        let facts = json!({"techniques": techs, "sectionTechnique": section, "stride": stride, "surface": part.surface.name(),
            "maps": part.material_maps.iter().map(|(u, v)| json!([u, v])).collect::<Vec<_>>(), "textures": tags,
            "perSectionWhatIf": section_verdict});
        list.push((part.render_layer, verdict, json!({"part": part.name, "layer": part.render_layer, "facts": facts})));
    }
    list
}

fn part_census(a: &d2r_map::generation::assembled::AssembledPiece, models: String) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    use d2r_map::generation::model_import::ModelRoots;
    use serde_json::json;
    use std::collections::{BTreeMap, HashMap};
    let roots = ModelRoots::endless(&PathBuf::from("."));
    let detail: Vec<&str> = models.split(',').filter(|s| !s.is_empty()).collect();
    let stem = |m: &str| m.rsplit('/').next().unwrap_or(m).trim_end_matches(".model").trim_end_matches("_lod0").to_string();
    let mut tex = HashMap::new();
    let mut verdicts: HashMap<String, Verdicts> = HashMap::new();
    let mut by_reason: BTreeMap<String, u64> = BTreeMap::new();
    let mut what_if: BTreeMap<String, u64> = BTreeMap::new();
    let mut by_reason_models: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    let mut placements = 0u64;
    for p in &a.placements {
        let model = p.row.resolved_model.to_string();
        let visible = p.row.visible_layers().unwrap_or(0) as u32;
        placements += 1;
        if !verdicts.contains_key(&model) {
            let v = model_verdicts(&roots, &mut tex, &model);
            verdicts.insert(model.clone(), v);
        }
        for (layer, verdict, f) in &verdicts[&model] {
            if *layer != u32::MAX && visible & layer == 0 {
                continue;
            }
            *what_if.entry(f["facts"]["perSectionWhatIf"].as_str().unwrap_or(verdict).to_string()).or_default() += 1;
            *by_reason.entry(verdict.clone()).or_default() += 1;
            *by_reason_models.entry(verdict.clone()).or_default().entry(stem(&model)).or_default() += 1;
        }
    }
    // Detail models also when this plan places none of them.
    for d in &detail {
        if !verdicts.keys().any(|m| stem(m) == *d) {
            if let Some(m) = verdicts.keys().find(|m| stem(m).starts_with(&d[..d.len().min(6)])).cloned() {
                let path = m.replace(&stem(&m), d);
                let v = model_verdicts(&roots, &mut tex, &path);
                verdicts.insert(path, v);
            }
        }
    }
    let details: BTreeMap<String, serde_json::Value> = verdicts
        .iter()
        .filter(|(m, _)| detail.contains(&stem(m).as_str()))
        .map(|(m, l)| {
            let rows: Vec<_> = l
                .iter()
                .map(|(_, v, f)| {
                    let mut f = f.clone();
                    f["verdict"] = json!(v);
                    f
                })
                .collect();
            (m.clone(), json!(rows))
        })
        .collect();
    let top: BTreeMap<String, serde_json::Value> = by_reason_models
        .into_iter()
        .map(|(r, m)| {
            let mut v: Vec<(String, u64)> = m.into_iter().collect();
            v.sort_by(|a, b| b.1.cmp(&a.1));
            (r, json!(v.into_iter().take(40).collect::<Vec<_>>()))
        })
        .collect();
    Ok(json!({"rule": "instance_generation::resolve admission restated (plan_stage doc); counts = visible part draws over every placement of piece 0",
        "variationSource": d2r_map::generation::window_producer::variation_label(), "placements": placements,
        "byReason": by_reason, "perSectionWhatIfByReason": what_if, "modelsByReason": top, "details": details}))
}
