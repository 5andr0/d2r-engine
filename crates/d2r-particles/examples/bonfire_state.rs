//! campfire CPU probe: the installed RogueBonfire program at `__a_ObjectState` 0, at 1, and switched
//! between them on a running instance (the client writes the object mode into ObjectState; the program
//! reacts itself). Prints live particles per layer, the routes and the live lights at sample frames.
//! Usage: bonfire_state <rogue_bonfire.particles> [switch_frame] [frames]
use d2r_particles::pvm::{EffectInstance, EffectProgram, InstanceConfig, SeedPolicy, SlotRule};
use std::sync::Arc;

fn run(program: &Arc<EffectProgram>, label: &str, states: &[(usize, i32)], frames: usize, samples: &[usize]) {
    let cfg = InstanceConfig { seed: SeedPolicy::Native { root_word: 0 }, slot_rule: SlotRule::ReferenceAddsSlot, owner_q: Some([0.0, 0.3826834, 0.0, 0.9238795]), object_state: Some(states[0].1), ..Default::default() };
    let mut inst = EffectInstance::new(program.clone(), cfg).expect("instance");
    println!("== {label}");
    for f in 0..frames {
        if let Some((_, s)) = states.iter().find(|(at, _)| *at == f) {
            inst.cfg.object_state = Some(*s);
        }
        inst.tick_frame(1.0 / 60.0).expect("tick");
        if samples.contains(&f) {
            let alive: Vec<String> = (0..inst.layer_count()).filter(|l| inst.alive(*l) > 0).map(|l| format!("{l}:{}", inst.alive(l))).collect();
            let lights = inst.lights().live().filter(|(_, _, on)| *on).count();
            let spawned: Vec<String> = inst.spawned_totals.iter().enumerate().filter(|(_, n)| **n > 0).map(|(l, n)| format!("{l}:{n}")).collect();
            println!("frame {f:4} state {:?} lights {lights} alive [{}] spawned [{}]", inst.cfg.object_state, alive.join(" "), spawned.join(" "));
        }
    }
}

/// `--dump F`: the capture-plan frame JSON of layers 4..=12 (the state-0 survivors) at frame F, per state.
fn dump(program: &Arc<EffectProgram>, frame: usize) {
    let plans = d2r_particles::pvm::capture::plan(program).expect("plan");
    for state in [0, 1] {
        let cfg = InstanceConfig { seed: SeedPolicy::Native { root_word: 0 }, slot_rule: SlotRule::ReferenceAddsSlot, owner_q: Some([0.0, 0.3826834, 0.0, 0.9238795]), object_state: Some(state), ..Default::default() };
        let mut inst = EffectInstance::new(program.clone(), cfg).expect("instance");
        for _ in 0..=frame {
            inst.tick_frame(1.0 / 60.0).expect("tick");
        }
        let j: serde_json::Value = serde_json::from_str(&inst.frame_json(&plans, frame as u64, 256)).expect("frame json");
        for l in j["layers"].as_array().into_iter().flatten() {
            let i = l["index"].as_u64().unwrap_or(99);
            if (4..=12).contains(&i) {
                println!("state {state} frame {frame} layer {i}: {}", l);
            }
        }
    }
}

/// `BONFIRE_PROPS=6,10`: every renderer property (name, numeric words, string) of the listed layers.
fn props(program: &EffectProgram, layers: &str) {
    let model = program.model();
    for li in layers.split(',').filter_map(|v| v.trim().parse::<usize>().ok()) {
        let uid = &program.layers[li].source_uid;
        let Some(cache) = model.objects.iter().find(|o| o.uid_is(uid)) else { continue };
        println!("== layer {li} ({uid}) name {:?}", cache.string("Name"));
        let lp = &program.layers[li];
        for (sn, sc) in ["init", "physics", "time_fixed", "time_varying"].iter().zip(lp.scopes()) {
            let names: Vec<&str> = sc.externals.iter().map(|b| b.name.as_str()).collect();
            println!("  {sn} externals {names:?}");
        }
        println!("  attribute defaults {:?}", lp.attribute_defaults.iter().map(|(n, w)| format!("{n}={:?}", w.map(f32::from_bits))).collect::<Vec<_>>());
        for (ri, rid) in cache.links("Renderers").into_iter().enumerate() {
            let Some(rr) = model.object(rid) else { continue };
            println!("  renderer {ri} uid {rid} class {:?} feature set {:?}", rr.bytes("RendererClass").get(..4), rr.string("FeatureSetPath"));
            for u in rr.links("Properties") {
                let Some(o) = model.object(u) else { continue };
                let w: Vec<String> = o.bytes("PropertyValueNumeric").chunks_exact(4).map(|c| {
                    let x = u32::from_le_bytes(c.try_into().unwrap());
                    format!("{x}/{:.3}", f32::from_bits(x))
                }).collect();
                println!("    {} = [{}] {:?}", o.string("PropertyName"), w.join(" "), o.string("PropertyValueStr"));
            }
        }
    }
}

/// `BONFIRE_SAMPLERS=1`: every layer's samplers, the bound kind and every raw field of the sampler data object.
fn samplers(program: &EffectProgram) {
    let model = program.model();
    for (li, lp) in program.layers.iter().enumerate() {
        let Some(cache) = model.objects.iter().find(|o| o.uid_is(&lp.source_uid)) else { continue };
        println!("== layer {li} name {:?} renderers {}", cache.string("Name"), lp.renderers.len());
        for uid in cache.links("Samplers") {
            let Some(s) = model.object(uid) else { continue };
            println!("  sampler {:?}", s.string("SamplerName"));
            let Some(d) = s.link("Sampler").and_then(|u| model.object(u)) else { continue };
            println!("    data {}", d.kind);
            for f in &d.fields {
                let w: Vec<String> = f.bytes.chunks(4).take(12).map(|c| {
                    let mut b = [0u8; 4];
                    b[..c.len()].copy_from_slice(c);
                    let x = u32::from_le_bytes(b);
                    format!("{x}/{:.3}", f32::from_bits(x))
                }).collect();
                println!("      {} ({}) [{}] {:?} {:?}", f.name, f.kind, w.join(" "), f.string, f.strings);
                if f.kind == "link" {
                    for &u in &d.links(f.name) {
                        if let Some(o) = model.object(u) {
                            println!("        -> {} {:?}", o.kind, o.fields.iter().map(|g| (g.name, g.string.clone())).filter(|(_, s)| !s.is_empty()).collect::<Vec<_>>());
                        }
                    }
                }
            }
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&a[1]).expect("program");
    let switch: usize = a.get(2).map_or(300, |v| v.parse().unwrap());
    let frames: usize = a.get(3).map_or(900, |v| v.parse().unwrap());
    let program = Arc::new(EffectProgram::bind(&bytes).expect("bind"));
    if let Ok(l) = std::env::var("BONFIRE_PROPS") {
        props(&program, &l);
        return;
    }
    if std::env::var_os("BONFIRE_SAMPLERS").is_some() {
        samplers(&program);
        return;
    }
    if let Some(f) = std::env::var("BONFIRE_DUMP").ok().and_then(|v| v.parse().ok()) {
        dump(&program, f);
        return;
    }
    for r in &program.routes {
        println!("route channel {} -> layer {} (global event {})", r.channel, r.target, r.global_event);
    }
    for (li, lp) in program.layers.iter().enumerate() {
        let classes: Vec<i32> = lp.renderers.iter().map(|r| r.class).collect();
        let st = lp.binding("__a_ObjectState").is_some();
        println!("layer {li} uid {} renderers {classes:?} reads ObjectState {st} kicks {:?}", lp.source_uid, lp.kicked_events.iter().map(|k| k.channel.as_str()).collect::<Vec<_>>());
    }
    let samples: Vec<usize> = [1, 30, 120, switch - 1, switch + 1, switch + 30, switch + 60, switch + 120, switch + 300, frames - 1].into_iter().filter(|f| *f < frames).collect();
    run(&program, "state 0 from the start", &[(0, 0)], frames, &samples);
    run(&program, "state 1 from the start", &[(0, 1)], frames, &samples);
    run(&program, &format!("state 1, switched to 0 at frame {switch}"), &[(0, 1), (switch, 0)], frames, &samples);
    run(&program, &format!("state 0, switched to 1 at frame {switch}"), &[(0, 0), (switch, 1)], frames, &samples);
}
