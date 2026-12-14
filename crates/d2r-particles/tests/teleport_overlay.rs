//! The Teleport caster overlay program
//! (overlays/sorceress/teleport/teleportoverlay.particles) started at the press, its owner moved by `JUMP` HD at
//! the release tick (hth_cast AnimationReleasePoint 0.333 s = tick 20 at 60 Hz), in three cases:
//! A the overlay stays at the origin (the zip -20 .. -46 behaviour), B the owner moves without the teleport inputs,
//! C the owner moves with the manager byte and the owner `effect.isTeleporting` bit for the warp tick (the
//! teleport_rules rule for attached effects), D the owner stays (the viewer moves the whole instance with the
//! caster root, runcast) with the byte and the bit on the warp tick. Per tick and layer: alive, particles near the origin, near the arrival.
//! The viewer's castapi unit config (native seed, native slots, native axes), as examples/particle_warp.rs.
use d2r_particles::pvm::capture::plan;
use d2r_particles::pvm::{EffectInstance, EffectProgram, InstanceConfig, SeedPolicy, SlotRule};
use std::sync::Arc;

fn source() -> Vec<u8> {
    let rel = "data/hd/vfx/particles/overlays/sorceress/teleport/teleportoverlay.particles";
    d2r_assets::gamefiles::require().read_io(rel).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

const JUMP: f32 = 30.0;
const WARP: u32 = 20;

#[test]
#[ignore = "lane probe: prints the Teleport overlay per tick and layer"]
fn teleport_overlay_at_the_warp() {
    let bytes = source();
    let program = Arc::new(EffectProgram::bind(&bytes).expect("bind"));
    let plans = plan(&program).expect("plan");
    let pos_slots: Vec<Option<u64>> = program.layers.iter().map(|l| l.renderers.iter().flat_map(|r| r.inputs.iter()).find(|i| i.semantic == 0 && i.name.is_empty()).map(|i| i.storage as u64)).collect();
    let uses: Vec<(usize, Vec<String>)> = program
        .layers
        .iter()
        .enumerate()
        .map(|(i, l)| (i, [&l.init, &l.physics, &l.time_fixed, &l.time_varying].iter().flat_map(|p| p.functions.iter().map(|b| b.symbol.clone())).filter(|s| s.contains("eleport")).collect::<Vec<_>>()))
        .filter(|(_, v)| !v.is_empty())
        .collect();
    eprintln!("teleportoverlay: {} layers, renderers per layer {:?}, position slots {pos_slots:?}, teleport inputs {uses:?}", program.layers.len(), program.layers.iter().map(|l| l.renderers.iter().map(|r| r.class).collect::<Vec<_>>()).collect::<Vec<_>>());
    for (name, moves, bits) in [("A stays at the origin", false, false), ("B owner moves, no teleport inputs", true, false), ("C owner moves, byte + bit 04 on the warp tick", true, true), ("D owner stays (the viewer translates the anchor), byte + bit 04 on the warp tick", false, true)] {
        let cfg = InstanceConfig { seed: SeedPolicy::Native { root_word: 0x5eed_1152 }, slot_rule: SlotRule::Native, effect_id: 1, native_axes: true, allow_reference_stubs: !program.reference_stubs.is_empty(), ..Default::default() };
        let mut inst = EffectInstance::new(program.clone(), cfg).expect("instance");
        eprintln!("== case {name}");
        for k in 0..90u32 {
            let x = if moves && k >= WARP { JUMP } else { 0.0 };
            inst.set_owner_pose([x, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]);
            inst.set_owner_velocity([0.0; 3]);
            inst.set_teleported(bits && k == WARP);
            inst.set_owner_teleporting(bits && k == WARP);
            inst.set_effect_running(true);
            if let Err(e) = inst.tick_frame(1.0 / 60.0) {
                eprintln!("  tick {k}: {e:?} (stop)");
                break;
            }
            let j: serde_json::Value = serde_json::from_str(&inst.frame_json(&plans, k as u64, 0)).expect("json");
            let mut line = Vec::new();
            for (li, l) in j["layers"].as_array().unwrap().iter().enumerate() {
                let alive = l["alive"].as_u64().unwrap_or(0);
                if alive == 0 {
                    continue;
                }
                let (mut old, mut new, mut other) = (0, 0, 0);
                if let Some(slot) = pos_slots[li] {
                    for p in l["particles"].as_array().unwrap() {
                        let Some(f) = p["fields"].as_array().and_then(|a| a.iter().find(|f| f["storage"].as_u64() == Some(slot) && f.get("words").is_some())) else { continue };
                        let px = f32::from_bits(f["words"][0].as_u64().unwrap_or(0) as u32);
                        if px.abs() < 0.15 * JUMP {
                            old += 1;
                        } else if (px - JUMP).abs() < 0.15 * JUMP {
                            new += 1;
                        } else {
                            other += 1;
                        }
                    }
                }
                line.push(format!("L{li} {alive} (origin {old} arrival {new} between {other})"));
            }
            if k % 2 == 0 || (WARP - 1..=WARP + 3).contains(&k) {
                eprintln!("  tick {k:2}: {}", line.join(", "));
            }
        }
    }
}

/// Every scope of the layer that calls
/// `vvUpdateTeleportLight` with its externals, functions, attribute defaults and instructions, to trace the
/// `TeleportPosition` argument back to its producer.
#[test]
#[ignore = "lane probe: static listing of the Teleport light scopes"]
fn teleport_light_argument_listing() {
    let bytes = source();
    let program = EffectProgram::bind(&bytes).expect("bind");
    for (li, l) in program.layers.iter().enumerate() {
        let calls = l.scopes().iter().any(|s| s.functions.iter().any(|f| f.symbol.contains("TeleportLight")));
        if !calls {
            continue;
        }
        println!("layer {li} id {} uid {}", l.id, l.source_uid);
        println!("  attribute defaults: {:?}", l.attribute_defaults);
        println!("  event externals: {:?}", l.event_externals);
        println!("  root event: {:?}", l.root_event);
        for (si, s) in l.scopes().iter().enumerate() {
            let name = ["init", "physics", "time_fixed", "time_varying"][si];
            println!("  scope {name} code {} registers {:?}", s.has_code, s.register_counts);
            for e in &s.externals {
                println!("    ext slot {} canonical {} type {} {}", e.slot, e.canonical, e.native_type, e.name);
            }
            for (fi, f) in s.functions.iter().enumerate() {
                println!("    fn {fi} {} {:?}", f.symbol, f.kind);
            }
            for (ii, ins) in s.instructions.iter().enumerate() {
                println!("    {ii:4} op {:#04x} argc {} o {:x?} extra {:x?}", ins.op, ins.argc, ins.o, ins.extra);
            }
        }
    }
}
