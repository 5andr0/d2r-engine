//! Original cloth definitions of the camp's skinned props.
//!
//! For every entity with a `PhysicsClothDefinitionComponent` or a
//! `PhysicsPartialRagdollDefinitionComponent` in the given preset / prefab JSON
//! files it prints the model, the separate skeleton file the entity names
//! (`SkeletonDefinitionComponent`), and the cloth parameters. It then compares that skeleton
//! file with the skeletons embedded in the model's lod0 file, bone by bone: local transform
//! (translation / rotation / scale) and inverse bind matrix.
//!
//! Usage: cloth_probe data/hd/env/preset/act1/town/towns1.json [more.json ...]
//! Env: D2R_GAME_FILES, D2R_CASCLIB.
use d2r_assets::gr2::Reader;
use d2r_assets::skeleton::{Bone, Skeleton, read_transform};
use serde_json::Value;
use std::collections::BTreeSet;

fn skeletons(bytes: &[u8]) -> d2r_assets::Result<Vec<Skeleton>> {
    let mut r = Reader::new(bytes)?;
    let field = r.find(r.root(), "Skeletons")?;
    let mut out = vec![];
    for node in r.array(field)? {
        let f = r.find(node, "Name")?;
        let name = r.string(f)?;
        let f = r.find(node, "Bones")?;
        let mut sk = Skeleton { name, bones: vec![] };
        for b in r.array(f)? {
            let f = r.find(b, "Name")?;
            let name = r.string(f)?;
            let f = r.find(b, "ParentIndex")?;
            let parent = r.number(f, 0)? as i32;
            let f = r.find(b, "Transform")?;
            let local = read_transform(&mut r, f)?;
            let f = r.find(b, "InverseWorldTransform")?;
            let mut inverse = [0.; 16];
            for (i, v) in inverse.iter_mut().enumerate() {
                *v = r.number(f.clone(), i as u32)?;
            }
            sk.bones.push(Bone { name, parent, local, inverse });
        }
        out.push(sk);
    }
    Ok(out)
}

fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

fn entities<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(m) => {
            if m.get("type").and_then(Value::as_str) == Some("Entity") {
                out.push(v);
            }
            for x in m.values() {
                entities(x, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| entities(x, out)),
        _ => {}
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let g = d2r_assets::gamefiles::init_from_env()?.ok_or("D2R_GAME_FILES")?;
    let mut seen = BTreeSet::new();
    for file in std::env::args().skip(1) {
        let doc: Value = serde_json::from_slice(&g.read(&file).map_err(|e| e.0)?)?;
        let mut ents = vec![];
        entities(&doc, &mut ents);
        for e in ents {
            let comps = e["components"].as_array().cloned().unwrap_or_default();
            let comp = |t: &str| comps.iter().find(|c| c["type"] == t).cloned();
            let Some(cloth) = comp("PhysicsClothDefinitionComponent").or_else(|| comp("PhysicsPartialRagdollDefinitionComponent")) else { continue };
            let model = comp("ModelDefinitionComponent").and_then(|c| c["filename"].as_str().map(str::to_owned)).unwrap_or_default();
            let skel = comp("SkeletonDefinitionComponent").and_then(|c| c["filename"].as_str().map(str::to_owned));
            let mut params = cloth.as_object().cloned().unwrap_or_default();
            params.remove("type");
            params.remove("name");
            println!("{file}: entity {} model {model} skeleton {skel:?}", e["name"]);
            println!("  {} {}", cloth["type"].as_str().unwrap_or("?"), Value::Object(params));
            if !seen.insert((model.clone(), skel.clone())) {
                continue;
            }
            let lod0 = model.replace(".model", "_lod0.model");
            let embedded = match g.read(&lod0) {
                Ok(b) => skeletons(&b)?,
                Err(err) => {
                    println!("  model {lod0}: {}", err.0);
                    continue;
                }
            };
            for s in &embedded {
                println!("  embedded skeleton {:?}: {} bones", s.name, s.bones.len());
            }
            // Sections of the lod0 model: material technique, vertex stride, render layer, bind bounds.
            if let Ok(bytes) = g.read(&lod0) {
                let m = d2r_map::generation::model_import::import_model(&lod0, &bytes)?;
                for part in &m.parts {
                    let tech = part.material_row.and_then(|i| m.materials[i].technique.clone());
                    let stride = m.raw[part.raw_mesh].vertices.as_ref().map(|v| v.stride);
                    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
                    for v in part.positions.chunks(3) {
                        for i in 0..3 {
                            lo[i] = lo[i].min(v[i]);
                            hi[i] = hi[i].max(v[i]);
                        }
                    }
                    println!("  section {} technique {tech:?} stride {stride:?} layer {} bind bounds {lo:.2?}..{hi:.2?}", part.name, part.render_layer);
                }
            }
            let Some(skel) = skel else { continue };
            let file_sk = match g.read(&skel) {
                Ok(b) => skeletons(&b)?,
                Err(err) => {
                    println!("  skeleton file {skel}: {}", err.0);
                    continue;
                }
            };
            for s in &file_sk {
                println!("  skeleton file {:?}: {} bones", s.name, s.bones.len());
                // Rest world (each bone's Transform composed up the hierarchy, d2r-animation) against the
                // bind world (inverse of InverseWorldTransform): translation distance per bone, roots apart.
                let parents: Vec<i32> = s.bones.iter().map(|b| b.parent).collect();
                let inverse: Vec<[f32; 16]> = s.bones.iter().map(|b| b.inverse).collect();
                let local = s.bones.iter().map(|b| d2r_animation::compose(&b.local)).collect::<Result<Vec<_>, _>>()?;
                let pose = d2r_animation::build_pose(&parents, &inverse, &local)?;
                let (mut root_d, mut child_d, mut worst) = (0f32, 0f32, (0f32, String::new()));
                for (i, b) in s.bones.iter().enumerate() {
                    // Row-vector convention: translation in elements 12..15; bind world translation
                    // t = -R_inv^-1 * t_inv; with the skin matrix S = inverse x world, S = I means rest = bind.
                    let sk = pose.skin[i];
                    let d = (0..16).map(|k| (sk[k] - if k % 5 == 0 { 1.0 } else { 0.0 }).abs()).fold(0f32, f32::max);
                    if b.parent < 0 { root_d = root_d.max(d) } else { child_d = child_d.max(d) }
                    if d > worst.0 { worst = (d, b.name.clone()); }
                }
                for (i, b) in s.bones.iter().enumerate().filter(|(_, b)| b.parent < 0) {
                    println!("    root {:?}: local t {:?} q {:?} scale diag [{}, {}, {}] flags {} | inverse bind {:?} | skin {:?}", b.name, b.local.translation, b.local.rotation, b.local.scale[0], b.local.scale[4], b.local.scale[8], b.local.flags, b.inverse, pose.skin[i]);
                }
                println!("    rest vs bind: max |skin-I| roots {root_d:.4} children {child_d:.4}, worst bone {:?} {:.4}", worst.1, worst.0);
                for m in &embedded {
                    let (mut common, mut dt, mut dr, mut ds, mut di, mut dp) = (0, 0f32, 0f32, 0f32, 0f32, 0);
                    for b in &s.bones {
                        let Some(c) = m.bones.iter().find(|x| x.name == b.name) else { continue };
                        common += 1;
                        dt = dt.max(max_diff(&b.local.translation, &c.local.translation));
                        dr = dr.max(max_diff(&b.local.rotation, &c.local.rotation).min(max_diff(&b.local.rotation, &c.local.rotation.map(|x| -x))));
                        ds = ds.max(max_diff(&b.local.scale, &c.local.scale));
                        di = di.max(max_diff(&b.inverse, &c.inverse));
                        let pn = |sk: &Skeleton, bb: &Bone| if bb.parent < 0 { String::new() } else { sk.bones[bb.parent as usize].name.clone() };
                        dp += (pn(s, b) != pn(m, c)) as usize;
                    }
                    println!(
                        "    vs embedded {:?}: common bones {common}/{} | max |d| local translation {dt:.4} rotation {dr:.4} scale {ds:.4} | inverse bind {di:.4} | parent differs {dp}",
                        m.name,
                        s.bones.len()
                    );
                }
            }
        }
    }
    Ok(())
}
