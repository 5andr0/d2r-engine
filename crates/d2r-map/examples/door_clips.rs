//! clientportal round 1318 (CPU, SOURCE): the per-mode HD draw facts of every installed door and stairs
//! definition: the root's `hideAllMeshWhenInOpenedMode`, each part model (LOD0) skinned or rigid, and per state
//! machine `modeId` the bound clip (`object_pose::mode_clip`, AUTHORED `combined.animations` path rule), its
//! duration and whether any bone track moves or scales over the clip (sampled at 0, 1/2, 1).
//!
//! Usage: door_clips [<definition.json> ...] (default: every `data/hd/objects/doors/*.json` definition and the
//! stairs / trapdoor / breakable door definitions). Env: D2R_GAME_FILES.
use d2r_assets::gr2::Reader;
use d2r_map::generation::object_pose::{bundle_path, mode_clip};
use serde_json::Value;

fn json(g: &d2r_assets::gamefiles::GameFiles, p: &str) -> Result<Value, String> {
    let b = g.read(p).map_err(|e| e.0)?;
    serde_json::from_str(String::from_utf8_lossy(&b).trim_start_matches('\u{feff}')).map_err(|e| format!("{p}: {e}"))
}

fn moves(a: &d2r_animation::Animation) -> Result<(usize, f32, bool), String> {
    let mut moving = 0;
    let mut max = 0f32;
    let mut zero_scale = false;
    for t in &a.tracks {
        let mut samples = vec![];
        for time in [0., a.duration * 0.5, a.duration] {
            let p = d2r_animation::sample_original(&t.position, time).map_err(|e| e.to_string())?;
            let q = d2r_animation::sample_original(&t.orientation, time).map_err(|e| e.to_string())?;
            let s = d2r_animation::sample_original(&t.scale, time).map_err(|e| e.to_string())?;
            zero_scale |= s[0].abs() < 1e-4 && s[4].abs() < 1e-4 && s[8].abs() < 1e-4;
            samples.push([p[0], p[1], p[2], q[0], q[1], q[2], q[3], s[0], s[4], s[8]]);
        }
        let d = samples[1..].iter().flat_map(|s| s.iter().zip(&samples[0]).map(|(a, b)| (a - b).abs())).fold(0f32, f32::max);
        if d > 1e-3 {
            moving += 1;
        }
        max = max.max(d);
    }
    Ok((moving, max, zero_scale))
}

fn pose0(a: &d2r_animation::Animation, time: f32) -> Result<Vec<[f32; 7]>, String> {
    a.tracks
        .iter()
        .map(|t| {
            let p = d2r_animation::sample_original(&t.position, time).map_err(|e| e.to_string())?;
            let q = d2r_animation::sample_original(&t.orientation, time).map_err(|e| e.to_string())?;
            Ok([p[0], p[1], p[2], q[0], q[1], q[2], q[3]])
        })
        .collect()
}

fn diff(a: &[[f32; 7]], b: &[[f32; 7]]) -> f32 {
    a.iter().zip(b).flat_map(|(x, y)| x.iter().zip(y).map(|(u, v)| (u - v).abs())).fold(0f32, f32::max)
}

/// The raw `BoneBindings` of every mesh (rigid meshes too; `read_model` keeps them for skinned meshes only) and the
/// bone names of each embedded model skeleton, from the gr2 tree.
fn raw_bindings(bytes: &[u8]) -> Result<String, String> {
    let e = |x: d2r_assets::Error| x.0;
    let mut r = Reader::new(bytes).map_err(e)?;
    let root = r.root();
    let f = r.find(root, "Meshes").map_err(e)?;
    let mut out = vec![];
    for m in r.array(f).map_err(e)? {
        let name = r.find(m, "Name").and_then(|f| r.string(f)).unwrap_or_default();
        let mut bones = vec![];
        if r.has(m, "BoneBindings").map_err(e)? {
            let f = r.find(m, "BoneBindings").map_err(e)?;
            for b in r.array(f).map_err(e)? {
                bones.push(r.find(b, "BoneName").and_then(|f| r.string(f)).unwrap_or_default());
            }
        }
        out.push(format!("mesh {name} bindings {bones:?}"));
    }
    let f = r.find(root, "Models").map_err(e)?;
    for model in r.array(f).map_err(e)? {
        let name = r.find(model, "Name").and_then(|f| r.string(f)).unwrap_or_default();
        let sk = r.find(model, "Skeleton").and_then(|f| r.object(f)).map_err(e)?;
        let mut bones = vec![];
        if sk.data.valid() {
            let f = r.find(sk, "Bones").map_err(e)?;
            for b in r.array(f).map_err(e)? {
                bones.push(r.find(b, "Name").and_then(|f| r.string(f)).unwrap_or_default());
            }
        }
        out.push(format!("model {name} skeleton {bones:?}"));
    }
    Ok(out.join("; "))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let g = d2r_assets::gamefiles::init_from_env()?.ok_or("D2R_GAME_FILES")?;
    let mut defs: Vec<String> = std::env::args().skip(1).collect();
    if defs.is_empty() {
        let extra = ["destructibles/breakable_door.json", "trapdoor", "stair", "mephisto_door"];
        defs = g
            .paths()
            .map(|p| p.to_ascii_lowercase())
            .filter(|p| p.starts_with("data/hd/objects/") && p.ends_with(".json") && !p.contains("state_machine") && !p.contains("statemachine") && p.matches('/').count() == 4)
            .filter(|p| p.starts_with("data/hd/objects/doors/") || extra.iter().any(|e| p.contains(e)))
            .collect();
        defs.sort();
        defs.dedup();
    }
    for def_path in &defs {
        let def = match json(g, def_path) {
            Ok(d) => d,
            Err(e) => {
                println!("{def_path}: {e}");
                continue;
            }
        };
        let comps: Vec<&Value> = def["entities"].as_array().into_iter().flatten().flat_map(|e| e["components"].as_array().into_iter().flatten()).collect();
        let root = comps.iter().find(|c| c["type"] == "UnitRootComponent");
        let hide = root.and_then(|r| r["hideAllMeshWhenInOpenedMode"].as_bool()).unwrap_or(false);
        let sm_path = root.and_then(|r| r["state_machine_filename"].as_str()).unwrap_or("");
        let skel = comps.iter().find(|c| c["type"] == "SkeletonDefinitionComponent").and_then(|c| c["filename"].as_str()).unwrap_or("");
        let mut parts = vec![];
        for m in comps.iter().filter(|c| c["type"] == "ModelDefinitionComponent") {
            let f = m["filename"].as_str().unwrap_or("");
            let lod0 = format!("{}_lod0.model", f.trim_end_matches(".model"));
            let bytes = g.read(f).or_else(|_| g.read(&lod0));
            let desc = match bytes {
                Ok(b) => match d2r_assets::model::read_model(&mut Reader::new(&b)?) {
                    Ok(model) => {
                        println!("  raw {f}: {}", raw_bindings(&b).unwrap_or_else(|x| x));
                        let skinned = model.meshes.iter().filter(|m| m.skinned).count();
                        format!("{} ({} meshes, {skinned} skinned, layers {:?}, bones {:?})", f.rsplit('/').next().unwrap_or(f), model.meshes.len(), model.meshes.iter().map(|m| m.render_layer).collect::<Vec<_>>(), model.meshes.iter().map(|m| m.bone_names.clone()).collect::<Vec<_>>())
                    }
                    Err(e) => format!("{f}: {e}"),
                },
                Err(_) => format!("{f}: not installed"),
            };
            parts.push(desc);
        }
        println!("{def_path}: hideAllMeshWhenInOpenedMode {hide}, skeleton {}, parts {parts:?}", !skel.is_empty());
        let Ok(sm) = json(g, sm_path) else {
            println!("  no state machine ({sm_path})");
            continue;
        };
        let tl = format!("{}/combined.timelines", sm_path.rsplit_once('/').map(|x| x.0).unwrap_or(""));
        let tl_alt = mode_clip(&sm, 0).ok().map(|(_, f)| bundle_path(&f).replace("combined.animations", "combined.timelines"));
        for t in [Some(tl), tl_alt].into_iter().flatten() {
            if let Ok(b) = g.read(&t) {
                println!("  timelines {t}: {} bytes: {}", b.len(), String::from_utf8_lossy(&b).chars().filter(|c| !c.is_control()).take(600).collect::<String>());
                break;
            }
        }
        let neutral = mode_clip(&sm, 0).ok().and_then(|(clip, file)| {
            g.read(&bundle_path(&file)).ok().and_then(|b| d2r_animation::decode::read_animation(&mut Reader::new(&b).ok()?, &clip).ok())
        });
        let n0 = neutral.as_ref().and_then(|a| pose0(a, 0.).ok());
        for st in sm["states"].as_array().into_iter().flatten() {
            let Some(mode) = st["modeId"].as_u64() else { continue };
            let extra = format!("loopCount {} audioId {:?}", st["loopCount"], st["audioId"].as_str().unwrap_or(""));
            match mode_clip(&sm, mode) {
                Ok((clip, file)) => {
                    let bundle = bundle_path(&file);
                    match g.read(&bundle).map_err(|e| e.0).and_then(|b| d2r_animation::decode::read_animation(&mut Reader::new(&b).map_err(|e| e.to_string())?, &clip).map_err(|e| e.to_string())) {
                        Ok(a) => {
                            let (moving, max, zero) = moves(&a)?;
                            let vs = |t: f32| n0.as_ref().and_then(|n| pose0(&a, t).ok().map(|p| diff(&p, n))).map(|d| format!("{d:.3}")).unwrap_or("-".into());
                            if mode == 1 {
                                println!("  tracks {:?}", a.tracks.iter().map(|t| t.name.as_str()).collect::<Vec<_>>());
                            }
                            println!("  mode {mode} {:?}: clip {clip} {:.3} s, {} tracks, {moving} moving (max delta {max:.3}), vs neutral start {} end {}, zero-scale bone {zero}; {extra}", st["name"].as_str().unwrap_or(""), a.duration, a.tracks.len(), vs(0.), vs(a.duration));
                        }
                        Err(e) => println!("  mode {mode}: clip {clip}: {e}"),
                    }
                }
                Err(e) => println!("  mode {mode}: {e}; {extra}"),
            }
        }
    }
    Ok(())
}
