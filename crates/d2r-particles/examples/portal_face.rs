//! 1209 CPU probe (needs D2R_GAME_FILES): which camera/owner inputs orient the town portal ring, and the
//! ring's world plane under each owner rotation (identity, stored +45 deg) and each view (probe identity, game camera).
//! Usage: portal_face [program-path ...] (default: the three town portal programs).
//! Prints per layer: renderer classes, renderer input names, the functions every stage calls, and at frame 60 the
//! mean of the renderer inputs whose names match PORTAL_FACE_PROBE_INPUTS (default Position,Orient,Axis,Scale,Size).
use d2r_particles::pvm::runtime::ViewInput;
use d2r_particles::pvm::{EffectInstance, EffectProgram, InstanceConfig, SeedPolicy, SlotRule};
use std::sync::Arc;

/// Column-major world->view of a camera at `pos` looking along `f` (the probe's `ViewInput` layout).
fn view_of(pos: [f32; 3], f: [f32; 3]) -> ViewInput {
    let n = |v: [f32; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let f = n(f);
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let r = n(cross(f, [0., 1., 0.]));
    let u = cross(r, f);
    let rows = [r, u, [-f[0], -f[1], -f[2]]];
    let mut m = [0f32; 16];
    for (i, row) in rows.iter().enumerate() {
        m[i] = row[0];
        m[4 + i] = row[1];
        m[8 + i] = row[2];
        m[12 + i] = -(row[0] * pos[0] + row[1] * pos[1] + row[2] * pos[2]);
    }
    m[15] = 1.;
    ViewInput { view: m }
}

fn main() {
    let gf = d2r_assets::gamefiles::require();
    let a: Vec<String> = std::env::args().skip(1).collect();
    let progs = if a.is_empty() {
        vec![
            "data/hd/vfx/particles/objects/vfx_only/town_portal/vfx_town_portal_newstuff.particles".to_string(),
        ]
    } else {
        a
    };
    let names: Vec<String> = std::env::var("PORTAL_FACE_PROBE_INPUTS").map(|v| v.split(',').map(str::to_string).collect()).unwrap_or_else(|_| ["Position", "Orient", "Axis", "Scale", "Size"].map(String::from).to_vec());
    let frames: usize = std::env::var("PORTAL_FACE_PROBE_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
    // A `.json` argument is an HD object definition: probe each of its VFX programs.
    let mut expanded = Vec::new();
    for p in progs {
        if p.ends_with(".json") {
            match gf.read(&p).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) {
                Some(d) => {
                    for e in d["entities"].as_array().into_iter().flatten() {
                        for c in e["components"].as_array().into_iter().flatten() {
                            if c["type"] == "UnitRootComponent" {
                                println!("def {p}: root rotationOverride {} doNotInheritRotation {}", c["rotationOverride"], c["doNotInheritRotation"]);
                            }
                            if c["type"] == "VfxDefinitionComponent" {
                                let f = c["filename"].as_str().unwrap_or("").to_ascii_lowercase();
                                println!("def {p}: vfx {f:?} on {}", e["name"]);
                                if !f.is_empty() {
                                    expanded.push(f);
                                }
                            }
                        }
                    }
                }
                None => println!("def {p}: unreadable"),
            }
        } else {
            expanded.push(p);
        }
    }
    for path in expanded {
        println!("== {path}");
        let Ok(bytes) = gf.read(&path) else {
            println!("   unreadable");
            continue;
        };
        let program = Arc::new(EffectProgram::bind(&bytes).expect("bind"));
        let model = program.model();
        for (li, l) in program.layers.iter().enumerate() {
            let name = model.objects.iter().find(|o| o.uid_is(&l.source_uid)).map(|o| o.string("LayerName").to_owned()).unwrap_or_default();
            let mut fns: Vec<String> = Vec::new();
            for (stage, p) in [("init", &l.init), ("physics", &l.physics), ("fixed", &l.time_fixed), ("varying", &l.time_varying)] {
                let mut s: Vec<String> = p.functions.iter().map(|f| f.symbol.clone()).chain(p.externals.iter().map(|e| format!("ext:{}", e.name))).collect();
                s.sort();
                s.dedup();
                if !s.is_empty() {
                    fns.push(format!("{stage}[{}]", s.join(" ")));
                }
            }
            println!("layer {li:2} {name:?} renderers {:?}", l.renderers.iter().map(|r| (r.class, r.inputs.iter().map(|i| format!("{}:{}", i.semantic, i.name)).collect::<Vec<_>>())).collect::<Vec<_>>());
            for f in fns {
                println!("    {f}");
            }
        }
        // Every renderer object in the model with its named fields (alignment / axis / billboard modes).
        if std::env::var_os("PORTAL_FACE_PROBE_MODEL").is_some() {
            for o in &model.objects {
                if !o.kind.contains("Renderer") {
                    continue;
                }
                let fields: Vec<String> = o.fields.iter().map(|f| {
                    let v = if !f.string.is_empty() {
                        f.string.as_str().to_owned()
                    } else if f.kind.starts_with("float") {
                        format!("{:?}", f.bytes.chunks(4).map(|c| f32::from_le_bytes(c.try_into().unwrap_or([0; 4]))).collect::<Vec<_>>())
                    } else if f.kind.starts_with("int") || f.kind.starts_with("uint") || f.kind == "link" {
                        format!("{:?}", f.bytes.chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap_or([0; 4]))).collect::<Vec<_>>())
                    } else {
                        format!("{:?}", f.bytes)
                    };
                    format!("{}({})={}", f.name, f.kind, v)
                }).collect();
                println!("model {} {}: {}", o.uid_string(), o.kind, fields.join(" | "));
            }
        }
        let plans = d2r_particles::pvm::capture::plan(&program).expect("plan");
        let q45 = [0.0, 0.3826834, 0.0, 0.9238795];
        let game_f = [-0.6123724, -0.5, -0.6123724];
        let cam = [16.26, 19.28, 16.26];
        for (label, owner_q, view) in [
            ("owner=identity view=probe", [0., 0., 0., 1.], None),
            ("owner=identity view=game", [0., 0., 0., 1.], Some(view_of(cam, game_f))),
            ("owner=+45 view=probe", q45, None),
            ("owner=+45 view=game", q45, Some(view_of(cam, game_f))),
        ] {
            let cfg = InstanceConfig { seed: SeedPolicy::Native { root_word: 0 }, slot_rule: SlotRule::ReferenceAddsSlot, owner_q: Some(owner_q), object_state: Some(2), native_axes: true, allow_reference_stubs: true, ..Default::default() };
            let mut inst = EffectInstance::new(program.clone(), cfg).expect("instance");
            if let Some(v) = view {
                inst.set_view(v);
            }
            for _ in 0..frames {
                inst.tick_frame(1.0 / 60.0).expect("tick");
            }
            let j: serde_json::Value = serde_json::from_str(&inst.frame_json(&plans, frames as u64, 4096)).expect("json");
            for l in j["layers"].as_array().into_iter().flatten() {
                let li = l["index"].as_u64().unwrap_or(0) as usize;
                if program.layers[li].renderers.is_empty() {
                    continue;
                }
                let ps = l["particles"].as_array().cloned().unwrap_or_default();
                if ps.is_empty() {
                    continue;
                }
                let mut sums: std::collections::BTreeMap<String, (usize, [f64; 4], [f64; 4], [f64; 4])> = Default::default();
                for p in &ps {
                    for inp in p["inputs"].as_array().into_iter().flatten() {
                        let raw = inp["name"].as_str().unwrap_or("");
                        let name = if raw.is_empty() { format!("sem{}", inp["semantic"]) } else { raw.to_string() };
                        let name = name.as_str();
                        if !names.iter().any(|n| name.contains(n.as_str())) {
                            continue;
                        }
                        let Some(w) = inp["words"].as_array() else { continue };
                        let e = sums.entry(format!("r{} {name}", inp["renderer"])).or_insert((0, [0.; 4], [f64::MAX; 4], [f64::MIN; 4]));
                        e.0 += 1;
                        for (k, x) in w.iter().take(4).enumerate() {
                            let v = f32::from_bits(x.as_u64().unwrap_or(0) as u32) as f64;
                            e.1[k] += v;
                            e.2[k] = e.2[k].min(v);
                            e.3[k] = e.3[k].max(v);
                        }
                    }
                }
                for (n, (c, s, lo, hi)) in sums {
                    let m: Vec<String> = s.iter().map(|x| format!("{:.4}", x / c as f64)).collect();
                    let r: Vec<String> = lo.iter().zip(hi.iter()).map(|(a, b)| format!("{a:.3}..{b:.3}")).collect();
                    println!("{label}: layer {li:2} alive {:4} {n}: mean [{}] range [{}]", ps.len(), m.join(" "), r.join(" "));
                }
            }
        }
    }
}
