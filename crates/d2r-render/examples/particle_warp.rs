//! teleport_rules warp probe (CPU only): an attached overlay program, its owner warped in one tick, with and
//! without the particle manager teleport byte (`_pksi_vvHasTeleported_SI`, `EffectInstance::set_teleported`) and the
//! owner's `effect.isTeleporting` bit 04 (`EffectInstance::set_owner_teleporting`).
//!
//! `cargo run --example particle_warp -- <particles root> [jump HD]` (root = the extracted `data/hd/vfx/particles`).
//! Per program and case it prints, over the 40 frames after the warp: the most particles alive in the middle of
//! the jump (farther than 15 % of the jump from both ends, any layer) and the most parents whose children sit at
//! both ends at once (a per-parent strip there draws one segment across the jump).
use d2r_particles::pvm::capture::plan;
use d2r_particles::pvm::{EffectInstance, EffectProgram, InstanceConfig, SeedPolicy, SlotRule};
use std::collections::BTreeMap;
use std::sync::Arc;

const PROGRAMS: [&str; 9] = [
    "overlays/sorceress/teleport/teleportoverlay.particles",
    "overlays/sorceress/ice_icecastnew01/fx_ice_cast_1.particles",
    "overlays/sorceress/ice_icecastnew02/fx_ice_cast_2.particles",
    "overlays/sorceress/ice_icecastnew03/fx_ice_cast_3.particles",
    "overlays/sorceress/shiverarmor/fx_ice_shivern_armor.particles",
    "overlays/sorceress/enchant/vfx_enchant.particles",
    "overlays/sorceress/energyshield/energyshield_overlay.particles",
    "overlays/sorceress/thunderstormcast/thundercastoverlay.particles",
    "overlays/sorceress/thunderstormcast/thundercastoverlayoper.particles",
];

#[derive(Clone, Copy, Debug)]
struct Case {
    name: &'static str,
    /// Owner velocity on the warp tick: the displacement over one 60 Hz tick (as buff reports it) or 0.
    spike: bool,
    /// Ticks with the teleport byte set, from the warp tick.
    teleported_ticks: u32,
    /// Ticks with the owner's `effect.isTeleporting` bit set, from the warp tick.
    owner_ticks: u32,
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let root = std::path::PathBuf::from(a.get(1).expect("particles root"));
    let jump: f32 = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(85.0);
    let cases = [
        Case { name: "zip -20 (pose jump + velocity spike, byte 0, bit 0)", spike: true, teleported_ticks: 0, owner_ticks: 0 },
        Case { name: "spike, manager byte 1 tick", spike: true, teleported_ticks: 1, owner_ticks: 0 },
        Case { name: "spike, owner bit 04 1 tick", spike: true, teleported_ticks: 0, owner_ticks: 1 },
        Case { name: "spike, byte + bit 04 1 tick (teleport fix)", spike: true, teleported_ticks: 1, owner_ticks: 1 },
        Case { name: "velocity 0, byte + bit 04 1 tick", spike: false, teleported_ticks: 1, owner_ticks: 1 },
    ];
    let only = std::env::var("WARP_ONLY").unwrap_or_default();
    for f in PROGRAMS.iter().copied().filter(|f| f.contains(only.as_str())) {
        let Ok(bytes) = std::fs::read(root.join(f)) else {
            println!("{f}: not read");
            continue;
        };
        let program = Arc::new(EffectProgram::bind(&bytes).expect("bind"));
        let uses = program
            .layers
            .iter()
            .enumerate()
            .filter(|(_, l)| [&l.init, &l.physics, &l.time_fixed, &l.time_varying].iter().any(|p| p.functions.iter().any(|b| b.symbol.contains("eleport"))))
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        println!("== {f}: {} layers, layers calling vvHasTeleported / effect.isTeleporting {uses:?}", program.layers.len());
        for c in cases {
            let r = run(&program, jump, c);
            println!("  {:<48} mid-jump particles max {:>5} (layers {:?}), split parents max {:>3} (layers {:?})", c.name, r.0, r.1, r.2, r.3);
        }
    }
}

/// (max mid-jump particles, their layers, max split parents, their layers)
fn run(program: &Arc<EffectProgram>, jump: f32, c: Case) -> (usize, Vec<usize>, usize, Vec<usize>) {
    // The viewer's castapi unit config (cast `fx_of_unit`): native seed and slots, native axes, no
    // constructor owner rotation (the pose carries it). WARP_REFERENCE=1: the former probe config.
    let cfg = if std::env::var("WARP_REFERENCE").is_ok() {
        InstanceConfig { seed: SeedPolicy::Reference, slot_rule: SlotRule::ReferenceAddsSlot, allow_reference_stubs: true, owner_q: Some([0.0, 0.0, 0.0, 1.0]), ..Default::default() }
    } else {
        InstanceConfig { seed: SeedPolicy::Native { root_word: 0x5eed_1167 }, slot_rule: SlotRule::Native, effect_id: 1, native_axes: true, allow_reference_stubs: !program.reference_stubs.is_empty(), ..Default::default() }
    };
    let mut inst = if program.probe_host_functions.is_empty() {
        EffectInstance::new(program.clone(), cfg).expect("instance")
    } else {
        // cast `new_instance` host for probe programs.
        let host = d2r_particles::pvm::probe_host::ProbeHost { mask107_history: true, equal_birth: true, source_orientation: false, no_scene_hit: false, native_axis_selector0: false, source_identities: false, rows: None };
        EffectInstance::new_probe_host(program.clone(), cfg, host).expect("instance host")
    };
    let plans = plan(program).expect("plan");
    // Position storage slot of each layer (the layer's `Position` external).
    let pos_slots: Vec<Option<u64>> = program.layers.iter().map(|l| l.renderers.iter().flat_map(|r| r.inputs.iter()).find(|i| i.semantic == 0 && i.name.is_empty()).map(|i| i.storage as u64)).collect();
    let vec_slots: Vec<Vec<(u32, u64)>> = program.layers.iter().map(|l| l.renderers.iter().flat_map(|r| r.inputs.iter()).filter(|i| matches!(i.semantic, 4 | 5 | 8) && i.name.is_empty()).map(|i| (i.semantic, i.storage as u64)).collect()).collect();
    let parent_slots: Vec<Option<u64>> = program.layers.iter().map(|l| l.renderers.iter().flat_map(|r| r.inputs.iter()).find(|i| i.semantic == 10 && i.name.is_empty()).map(|i| i.storage as u64)).collect();
    // Ribbon layers (renderer class 1): live_particles `ribbon_segments` joins the nodes of one parentSelfId in
    // selfId order; the longest such segment is the drawn bridge.
    let ribbon_layers: Vec<bool> = program.layers.iter().map(|l| l.renderers.iter().any(|r| r.class == 1)).collect();
    let (mut seg_before, mut seg_after) = (0.0f32, 0.0f32);
    let mut old_end_max: BTreeMap<usize, usize> = BTreeMap::new();
    let mut vmax_before: BTreeMap<(usize, u32), f32> = BTreeMap::new();
    let mut vmax_after: BTreeMap<(usize, u32), f32> = BTreeMap::new();
    if std::env::var("WARP_DUMP").is_ok() && c.teleported_ticks == 0 && c.owner_ticks == 0 {
        for (li, l) in program.layers.iter().enumerate() {
            let ins: Vec<String> = l.renderers.iter().flat_map(|r| r.inputs.iter().map(move |i| format!("c{} s{}@{}{}", r.class, i.semantic, i.storage, i.name))).collect();
            println!("    layer {li} position storage {:?} renderer inputs {:?}", pos_slots[li], ins);
        }
    }
    let warp_at: u32 = std::env::var("WARP_TICK").ok().and_then(|v| v.parse().ok()).unwrap_or(120);
    #[allow(non_snake_case)]
    let WARP = warp_at;
    let (mut mid_max, mut split_max) = (0, 0);
    let (mut mid_layers, mut split_layers) = (vec![], vec![]);
    for k in 0..WARP + 40 {
        let x = if k >= WARP { jump } else { 0.0 };
        inst.set_owner_pose([x, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]);
        inst.set_owner_velocity(if k == WARP && c.spike { [jump * 60.0, 0.0, 0.0] } else { [0.0; 3] });
        inst.set_teleported(k >= WARP && k < WARP + c.teleported_ticks);
        inst.set_owner_teleporting(k >= WARP && k < WARP + c.owner_ticks);
        inst.set_effect_running(true);
        if let Err(e) = inst.tick_frame(1.0 / 60.0) {
            println!("      tick {k}: {e:?} (stop)");
            break;
        }
        if k + 40 < WARP {
            continue;
        }
        let j: serde_json::Value = serde_json::from_str(&inst.frame_json(&plans, k as u64, 0)).expect("json");
        for (li, l) in j["layers"].as_array().unwrap().iter().enumerate() {
            for p in l["particles"].as_array().unwrap() {
                for &(sem, slot) in &vec_slots[li] {
                    if let Some(f) = p["fields"].as_array().and_then(|a| a.iter().find(|f| f["storage"].as_u64() == Some(slot))) {
                        let w: Vec<f32> = (0..3).map(|q| f32::from_bits(f["words"][q].as_u64().unwrap_or(0) as u32)).collect();
                        let len = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
                        let m = if k < WARP { &mut vmax_before } else { &mut vmax_after };
                        let e = m.entry((li, sem)).or_insert(0.0);
                        *e = e.max(len);
                    }
                }
            }
        }
        for (li, l) in j["layers"].as_array().unwrap().iter().enumerate() {
            let Some(slot) = pos_slots[li].filter(|_| ribbon_layers[li]) else { continue };
            let mut strips: BTreeMap<i64, Vec<(i64, [f32; 3])>> = BTreeMap::new();
            for p in l["particles"].as_array().unwrap() {
                let Some(f) = p["fields"].as_array().and_then(|a| a.iter().find(|f| f["storage"].as_u64() == Some(slot) && f.get("words").is_some())) else { continue };
                let w: [f32; 3] = std::array::from_fn(|q| f32::from_bits(f["words"][q].as_u64().unwrap_or(0) as u32));
                strips.entry(p["parentSelfId"].as_i64().unwrap_or(-1)).or_default().push((p["selfId"].as_i64().unwrap_or(0), w));
            }
            for g in strips.values_mut() {
                g.sort_by_key(|n| n.0);
                for w in g.windows(2) {
                    let d = (0..3).map(|q| (w[1].1[q] - w[0].1[q]).powi(2)).sum::<f32>().sqrt();
                    let m = if k < WARP { &mut seg_before } else { &mut seg_after };
                    *m = m.max(d);
                }
            }
        }
        if k < WARP {
            continue;
        }

        let (mut mid, mut split) = (0, 0);
        let (mut ml, mut sl) = (vec![], vec![]);
        for (li, l) in j["layers"].as_array().unwrap().iter().enumerate() {
            let mut ends: BTreeMap<i64, (bool, bool)> = BTreeMap::new();
            let mut lmid = 0;
            for p in l["particles"].as_array().unwrap() {
                let Some(px) = pos_slots[li].and_then(|s| position_x(p, s)) else { continue };
                // Ribbon strips group by the renderer ParentID input (semantic 10), else the sim parent.
                let parent = parent_slots[li]
                    .and_then(|s| p["fields"].as_array().and_then(|a| a.iter().find(|f| f["storage"].as_u64() == Some(s))))
                    .map(|f| (f["words"][0].as_i64().unwrap_or(0) << 32) | f["words"][1].as_i64().unwrap_or(0))
                    .unwrap_or_else(|| p["parentSelfId"].as_i64().unwrap_or(-1));
                if px < 0.15 * jump {
                    *old_end_max.entry(li).or_default() += 1;
                }
                if k == WARP && px >= 0.15 * jump && px <= 0.85 * jump && std::env::var("WARP_TRACE").is_ok() {
                    println!("        mid node layer {li} parent {} self {} x {px:.2} life {}", p["parentSelfId"], p["selfId"], p["lifeRatio"]);
                }
                let e = ends.entry(parent).or_default();
                if px < 0.15 * jump {
                    e.0 = true;
                } else if px > 0.85 * jump {
                    e.1 = true;
                } else {
                    lmid += 1;
                }
            }
            let lsplit = ends.iter().filter(|(p, e)| **p >= 0 && e.0 && e.1).count();
            if lmid > 0 {
                ml.push(li);
            }
            if lsplit > 0 {
                sl.push(li);
            }
            mid += lmid;
            split += lsplit;
        }
        if std::env::var("WARP_TRACE").is_ok() && (mid > 0 || split > 0) {
            println!("      frame +{}: mid {mid} (layers {ml:?}) split {split} (layers {sl:?})", k - WARP);
        }
        if mid > mid_max {
            (mid_max, mid_layers) = (mid, ml);
        }
        if split > split_max {
            (split_max, split_layers) = (split, sl);
        }
    }
    let v: Vec<String> = vmax_after.iter().map(|(k, a)| format!("L{}s{} {:.1}->{:.1}", k.0, k.1, vmax_before.get(k).copied().unwrap_or(0.0), a)).collect();
    println!("      particles at the old end (summed over the 40 frames after the warp) by layer: {old_end_max:?}");
    println!("      longest ribbon segment (one parentSelfId, consecutive selfId): 40 frames before {seg_before:.2} -> 40 frames after the warp {seg_after:.2} (jump {jump})");
    println!("      vector inputs max |v| 40 frames before -> 40 frames after the warp: {}", v.join(", "));
    (mid_max, mid_layers, split_max, split_layers)
}

/// World x of a particle: the field stored at the layer's Position slot.
fn position_x(p: &serde_json::Value, slot: u64) -> Option<f32> {
    let f = p["fields"].as_array()?.iter().find(|f| f["storage"].as_u64() == Some(slot) && f.get("words").is_some())?;
    Some(f32::from_bits(f["words"][0].as_u64()? as u32))
}
