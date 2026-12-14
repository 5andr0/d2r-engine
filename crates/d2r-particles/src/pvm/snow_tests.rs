//! CPU probe of the installed `snow.particles` in the Rust PVM: per layer the renderers, live particles and spawn
//! totals for held `__a_intensity` values, the drawn inputs' ranges at 10 s, then a 5000-unit owner jump in one frame.
use super::capture;
use super::runtime::EffectInstance;
use super::{EffectProgram, InstanceConfig};
use std::collections::BTreeMap;
use std::sync::Arc;

const REL: &str = "data/hd/vfx/particles/env/common/weather/snow.particles";

fn program_bytes() -> Vec<u8> {
    d2r_assets::gamefiles::require().read_io(REL).unwrap_or_else(|e| panic!("{REL}: {e}"))
}

/// Per drawn input: count, per-component min / mean / max over the live particles of one frame json.
fn input_ranges(frame: &serde_json::Value, layer: usize) -> BTreeMap<String, (usize, [f64; 4], [f64; 4], [f64; 4])> {
    let mut sums: BTreeMap<String, (usize, [f64; 4], [f64; 4], [f64; 4])> = BTreeMap::new();
    let Some(l) = frame["layers"].as_array().and_then(|a| a.get(layer)) else { return sums };
    for p in l["particles"].as_array().into_iter().flatten() {
        for inp in p["inputs"].as_array().into_iter().flatten() {
            let Some(w) = inp["words"].as_array() else { continue };
            let key = format!("r{} {} [{}]", inp["renderer"], inp["name"].as_str().unwrap_or(""), inp["field"].as_str().unwrap_or(""));
            let e = sums.entry(key).or_insert((0, [0.; 4], [f64::MAX; 4], [f64::MIN; 4]));
            e.0 += 1;
            for (k, x) in w.iter().take(4).enumerate() {
                let v = f32::from_bits(x.as_u64().unwrap_or(0) as u32) as f64;
                e.1[k] += v;
                e.2[k] = e.2[k].min(v);
                e.3[k] = e.3[k].max(v);
            }
        }
    }
    sums
}

fn print_ranges(tag: &str, frame: &serde_json::Value, drawn: &[usize]) {
    for &li in drawn {
        for (n, (c, s, lo, hi)) in input_ranges(frame, li) {
            let m: Vec<String> = s.iter().map(|x| format!("{:.3}", x / c as f64)).collect();
            let r: Vec<String> = lo.iter().zip(hi.iter()).map(|(a, b)| format!("{a:.2}..{b:.2}")).collect();
            eprintln!("snow {tag} layer {li:2} n {c:4} {n}: mean [{}] range [{}]", m.join(" "), r.join(" "));
        }
    }
}

#[test]
#[ignore = "installed snow diagnostic (D2R_GAME_FILES); CPU only"]
fn snow_layers_by_intensity_and_owner_jump() {
    let bytes = program_bytes();
    let program = Arc::new(EffectProgram::bind(&bytes).expect("bind snow.particles"));
    let plans = capture::plan(&program).expect("plan");
    let drawn: Vec<usize> = (0..program.layers.len()).filter(|l| !program.layers[*l].renderers.is_empty()).collect();
    for (li, lp) in program.layers.iter().enumerate() {
        let r: Vec<String> = lp
            .renderers
            .iter()
            .map(|r| format!("class {} inputs [{}]", r.class, r.inputs.iter().map(|i| i.name.clone()).collect::<Vec<_>>().join(", ")))
            .collect();
        eprintln!("snow layer {li:2} uid {} renderers {r:?}", lp.source_uid);
    }
    let cfg = || InstanceConfig { allow_reference_stubs: true, ..Default::default() };
    for x in [0.125f32, 0.25, 1.0] {
        let mut inst = EffectInstance::new(program.clone(), cfg()).expect("instance");
        inst.set_owner_pose([0.0; 3], [0.0, 0.0, 0.0, 1.0]);
        for f in 1..=600 {
            inst.set_host_float("__a_intensity", x).expect("intensity attribute");
            inst.tick_frame(1.0 / 60.0).expect("tick");
            if [120, 300, 600].contains(&f) {
                let alive: Vec<usize> = (0..inst.layer_count()).map(|l| inst.alive(l)).collect();
                eprintln!("snow intensity {x} t {:.0} s alive {alive:?} spawned {:?} pool {:?}", f as f32 / 60.0, inst.spawned_totals, inst.pools.iter().map(|p| p.particles.len()).collect::<Vec<_>>());
            }
            if f == 600 && (x == 0.125 || x == 1.0) {
                let j: serde_json::Value = serde_json::from_str(&inst.frame_json(&plans, f as u64, 0)).expect("json");
                print_ranges(&format!("intensity {x} 10 s"), &j, &drawn);
            }
        }
    }
    // The waypoint jump: the client moves the owner pose to the new camera focus and sets the owner velocity to
    // (focus - previous focus) / dt for that frame (rain.rs `Rain::frame`).
    let mut inst = EffectInstance::new(program.clone(), cfg()).expect("instance");
    let mut at = [0.0f32; 3];
    for f in 1..=900 {
        let next = if f == 300 { [5000.0, 0.0, 3000.0] } else { at };
        let v: [f32; 3] = std::array::from_fn(|j| (next[j] - at[j]) * 60.0);
        at = next;
        inst.set_owner_pose(at, [0.0, 0.0, 0.0, 1.0]);
        inst.set_owner_velocity(v);
        inst.set_host_float("__a_intensity", 0.125).expect("intensity attribute");
        inst.tick_frame(1.0 / 60.0).expect("tick");
        if [299, 301, 330, 420, 600, 900].contains(&f) {
            let j: serde_json::Value = serde_json::from_str(&inst.frame_json(&plans, f as u64, 0)).expect("json");
            let alive: Vec<usize> = (0..inst.layer_count()).map(|l| inst.alive(l)).collect();
            eprintln!("snow jump frame {f} owner {at:?} alive {alive:?}");
            for &li in &drawn {
                if let Some((_, (c, s, lo, hi))) = input_ranges(&j, li).into_iter().find(|(n, _)| n.contains("Position")) {
                    eprintln!(
                        "snow jump frame {f} layer {li} Position n {c} mean [{:.0} {:.0} {:.0}] min [{:.0} {:.0} {:.0}] max [{:.0} {:.0} {:.0}]",
                        s[0] / c as f64, s[1] / c as f64, s[2] / c as f64, lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]
                    );
                }
            }
        }
    }
}

/// Per drawn layer: every unnamed renderer input (the built-in position / size / rotation / axis slots) of each live
/// particle by `selfId`, keyed by "semantic field".
fn unnamed_by_id(frame: &serde_json::Value, layer: usize) -> BTreeMap<String, BTreeMap<u64, [f64; 3]>> {
    let mut out: BTreeMap<String, BTreeMap<u64, [f64; 3]>> = BTreeMap::new();
    let Some(l) = frame["layers"].as_array().and_then(|a| a.get(layer)) else { return out };
    for p in l["particles"].as_array().into_iter().flatten() {
        let Some(id) = p["selfId"].as_u64() else { continue };
        for inp in p["inputs"].as_array().into_iter().flatten() {
            if inp["name"].as_str().is_some_and(|n| !n.is_empty()) || inp["origin"].is_string() {
                continue;
            }
            let Some(w) = inp["words"].as_array() else { continue };
            let f = |k: usize| f32::from_bits(w.get(k).and_then(|x| x.as_u64()).unwrap_or(0) as u32) as f64;
            let key = format!("semantic {} field {}", inp["semantic"], inp["field"].as_str().unwrap_or(""));
            out.entry(key).or_default().insert(id, [f(0), f(1), f(2)]);
        }
    }
    out
}

/// Summit wind probe: the installed snow program at a held intensity with a still owner. Per drawn layer and unnamed
/// renderer input, the mean value and the mean / min / max change per second between two consecutive frames of the
/// particles alive in both, matched by `selfId` (the position input gives the velocity; a sideways drift shows as a
/// non-zero mean x / z). Then every layer name and every program object whose kind names a physics, turbulence,
/// spawner, evolver, velocity, acceleration, gravity or wind node, or that names `wind`, with its strings and floats.
#[test]
#[ignore = "installed snow diagnostic (D2R_GAME_FILES); CPU only"]
fn snow_drift_by_intensity_and_wind_nodes() {
    let bytes = program_bytes();
    let program = Arc::new(EffectProgram::bind(&bytes).expect("bind snow.particles"));
    let plans = capture::plan(&program).expect("plan");
    let drawn: Vec<usize> = (0..program.layers.len()).filter(|l| !program.layers[*l].renderers.is_empty()).collect();
    let cfg = || InstanceConfig { allow_reference_stubs: true, ..Default::default() };
    for x in [0.125f32, 0.5, 1.0] {
        let mut inst = EffectInstance::new(program.clone(), cfg()).expect("instance");
        inst.set_owner_pose([0.0; 3], [0.0, 0.0, 0.0, 1.0]);
        let mut prev: Option<serde_json::Value> = None;
        for f in 1..=661 {
            inst.set_host_float("__a_intensity", x).expect("intensity attribute");
            inst.tick_frame(1.0 / 60.0).expect("tick");
            if f == 300 || f == 301 || f == 660 || f == 661 {
                let j: serde_json::Value = serde_json::from_str(&inst.frame_json(&plans, f as u64, 0)).expect("json");
                if let Some(p) = prev.take().filter(|_| f == 301 || f == 661) {
                    for &li in &drawn {
                        let (pa, pb) = (unnamed_by_id(&p, li), unnamed_by_id(&j, li));
                        for (key, a) in &pa {
                            let Some(b) = pb.get(key) else { continue };
                            let v: Vec<[f64; 3]> = a.iter().filter_map(|(id, va)| b.get(id).map(|vb| std::array::from_fn(|k| (vb[k] - va[k]) * 60.0))).collect();
                            let cur: Vec<&[f64; 3]> = b.values().collect();
                            if v.is_empty() || cur.is_empty() {
                                continue;
                            }
                            let n = v.len() as f64;
                            let mean: [f64; 3] = std::array::from_fn(|k| v.iter().map(|q| q[k]).sum::<f64>() / n);
                            let lo: [f64; 3] = std::array::from_fn(|k| v.iter().map(|q| q[k]).fold(f64::MAX, f64::min));
                            let hi: [f64; 3] = std::array::from_fn(|k| v.iter().map(|q| q[k]).fold(f64::MIN, f64::max));
                            let val: [f64; 3] = std::array::from_fn(|k| cur.iter().map(|q| q[k]).sum::<f64>() / cur.len() as f64);
                            eprintln!(
                                "snow intensity {x} t {:.1} s layer {li:2} {key} n {:4}: value mean [{:.3} {:.3} {:.3}] change per s mean [{:.3} {:.3} {:.3}] min [{:.2} {:.2} {:.2}] max [{:.2} {:.2} {:.2}]",
                                f as f32 / 60.0, v.len(), val[0], val[1], val[2], mean[0], mean[1], mean[2], lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]
                            );
                        }
                    }
                }
                prev = Some(j);
            }
        }
    }
    let model = super::asset::Model::read(&bytes).expect("model");
    for o in &model.objects {
        let wind = o.fields.iter().any(|f| f.string.to_ascii_lowercase().contains("wind") || f.strings.iter().any(|s| s.to_ascii_lowercase().contains("wind")));
        let node = ["Physics", "Turbulence", "Spawner", "Evolver", "Velocity", "Acceleration", "Gravity", "Wind"].iter().any(|k| o.kind.contains(k));
        if !(wind || node || o.kind == "CLayerCompileCache") || o.kind == "CLayerCompileCacheField" {
            continue;
        }
        let vals: Vec<String> = o
            .fields
            .iter()
            .filter_map(|f| {
                if !f.string.is_empty() {
                    Some(format!("{}={:?}", f.name, f.string))
                } else if !f.strings.is_empty() {
                    Some(format!("{}={:?}", f.name, f.strings))
                } else if f.kind.starts_with("float") && f.bytes.len() >= 4 && f.bytes.len() % 4 == 0 {
                    let xs: Vec<String> = f.bytes.chunks(4).map(|c| format!("{}", f32::from_le_bytes([c[0], c[1], c[2], c[3]]))).collect();
                    Some(format!("{}=[{}]", f.name, xs.join(" ")))
                } else {
                    None
                }
            })
            .collect();
        eprintln!("snow object uid {} {} | {}", o.uid, o.kind, vals.join(" | "));
    }
}
