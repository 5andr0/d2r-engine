//! druid CPU probe: per drawn layer of an installed program, the live particle count and the mean of every
//! renderer input whose name contains "Color" (or the names in `LAYERS_PROBE_INPUTS`, comma list) at sample frames.
//! Usage: layers_probe <program.particles> [frames] [hz]; LAYERS_PROBE_EVERY=1 samples every frame.
use d2r_particles::pvm::{EffectInstance, EffectProgram, InstanceConfig, SeedPolicy, SlotRule};
use std::sync::Arc;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&a[1]).expect("program");
    let frames: usize = a.get(2).map_or(60, |v| v.parse().unwrap());
    let hz: f32 = a.get(3).map_or(60.0, |v| v.parse().unwrap());
    let names: Vec<String> = std::env::var("LAYERS_PROBE_INPUTS").map(|v| v.split(',').map(str::to_string).collect()).unwrap_or_else(|_| vec!["Color".into()]);
    let program = Arc::new(EffectProgram::bind(&bytes).expect("bind"));
    let plans = d2r_particles::pvm::capture::plan(&program).expect("plan");
    let drawn: Vec<usize> = (0..program.layers.len()).filter(|l| !program.layers[*l].renderers.is_empty()).collect();
    println!("drawn layers {drawn:?} classes {:?}", drawn.iter().map(|l| program.layers[*l].renderers.iter().map(|r| r.class).collect::<Vec<_>>()).collect::<Vec<_>>());
    let cfg = InstanceConfig { seed: SeedPolicy::Native { root_word: 0 }, slot_rule: SlotRule::ReferenceAddsSlot, allow_reference_stubs: true, ..Default::default() };
    let mut inst = EffectInstance::new(program.clone(), cfg).expect("instance");
    let samples = [1usize, 3, 6, 10, 15, 20, 30, 45, 60, 90];
    for f in 0..frames {
        inst.tick_frame(1.0 / hz).expect("tick");
        if !samples.contains(&f) && std::env::var("LAYERS_PROBE_EVERY").is_err() {
            continue;
        }
        let j: serde_json::Value = serde_json::from_str(&inst.frame_json(&plans, f as u64, 4096)).expect("json");
        if let Ok(d) = std::env::var("LAYERS_PROBE_DUMP") {
            // LAYERS_PROBE_DUMP=<layer>: the layer's particle fields (first particle) at every sampled frame.
            for l in j["layers"].as_array().into_iter().flatten().filter(|l| l["index"].as_u64().map(|i| i.to_string()) == Some(d.clone())) {
                if let Some(p) = l["particles"].as_array().and_then(|p| p.first()) {
                    println!("frame {f:3} layer {d} fields {}", p["fields"]);
                }
            }
        }
        for l in j["layers"].as_array().into_iter().flatten() {
            let li = l["index"].as_u64().unwrap_or(0) as usize;
            if !drawn.contains(&li) {
                continue;
            }
            let ps = l["particles"].as_array().cloned().unwrap_or_default();
            if ps.is_empty() {
                continue;
            }
            let mut sums: std::collections::BTreeMap<String, (usize, [f64; 4], [f64; 4], [f64; 4])> = Default::default();
            for p in &ps {
                for inp in p["inputs"].as_array().into_iter().flatten() {
                    let name = inp["name"].as_str().unwrap_or("");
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
                let m: Vec<String> = s.iter().map(|x| format!("{:.3}", x / c as f64)).collect();
                let r: Vec<String> = lo.iter().zip(hi.iter()).map(|(a, b)| format!("{a:.2}..{b:.2}")).collect();
                println!("frame {f:3} layer {li:2} alive {:4} {n}: mean [{}] range [{}]", ps.len(), m.join(" "), r.join(" "));
            }
        }
    }
}
