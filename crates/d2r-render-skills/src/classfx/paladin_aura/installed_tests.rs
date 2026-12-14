//! Offline CL1 comparison of the installed programs and their prepared render geometry.
use super::particle_view;
use crate::map_particles::{
    ParticleEffect, cast::new_instance, export_frame_at, ident, native_particles::NativeEffect,
};
use crate::map_viewer::FlyCamera;
use d2r_particles::pvm::{InstanceConfig, SeedPolicy, SlotRule};
use std::collections::BTreeSet;
use std::path::PathBuf;

fn float(bytes: &[u8], word: usize) -> f32 {
    f32::from_le_bytes(bytes[word * 4..word * 4 + 4].try_into().unwrap())
}

#[test]
#[ignore = "reads the installed Concentration and Meditation programs"]
fn paladin_concentration_and_meditation_use_the_optical_forward() {
    use d2r_particles::pvm::{EffectProgram, capture};
    use std::sync::Arc;

    let game = d2r_assets::gamefiles::require();
    for (skill, key) in [(113, super::CONCENTRATION), (120, super::MEDITATION)] {
        let program = Arc::new(EffectProgram::bind(&game.read(key).unwrap()).unwrap());
        let plans = capture::plan(&program).unwrap();
        let spawn = || {
            new_instance(
                program.clone(),
                InstanceConfig {
                    seed: SeedPolicy::Native { root_word: 7 },
                    slot_rule: SlotRule::Native,
                    native_axes: true,
                    ..Default::default()
                },
            )
            .unwrap()
        };
        for yaw_deg in [-135., 20.] {
            let camera = FlyCamera {
                eye: [18., 22., -19.],
                yaw_deg,
                pitch_deg: -30.,
            };
            let view = camera.view();
            let frames = |corrected| {
                let mut instance = spawn();
                let input = if corrected {
                    particle_view(Some(skill), key, view)
                } else {
                    d2r_particles::pvm::runtime::ViewInput { view }
                };
                (0..60)
                    .map(|tick| {
                        instance.set_view(input);
                        instance.tick_frame(1. / 60.).unwrap();
                        serde_json::from_str::<serde_json::Value>(&instance.frame_json(&plans, tick, 0)).unwrap()
                    })
                    .collect::<Vec<_>>()
            };
            let (stock, corrected) = (frames(false), frames(true));
            if skill == 113 {
                let renderer = crate::map_particles::native_particles::renderer_properties(&program, 5, 0).unwrap();
                assert_ne!(renderer["EnableAuraStencil"], 0);
                assert!(super::behind_caster(Some(skill), key, 5));
                assert!(!super::behind_caster(Some(skill), key, 4));
                let first_position = |samples: &[serde_json::Value]| {
                    let words = samples.iter().find_map(|frame| {
                        frame["layers"][5]["particles"][0]["inputs"].as_array()?
                            .iter().find(|input| input["semantic"].as_u64() == Some(0))
                            .and_then(|input| input["words"].as_array())
                    }).expect("Concentration layer 5 live position");
                    std::array::from_fn::<_, 3, _>(|i| f32::from_bits(words[i].as_u64().unwrap() as u32))
                };
                let before = first_position(&stock);
                let after = first_position(&corrected);
                let forward = camera.forward();
                for axis in 0..3 {
                    assert!((before[axis] - forward[axis]).abs() < 1e-5, "{before:?} {forward:?}");
                    assert!((after[axis] + forward[axis]).abs() < 1e-5, "{after:?} {forward:?}");
                }
                assert!(before[1] < 0. && after[1] > 0.);
                println!("Concentration yaw {yaw_deg}: original flat mesh center {before:?} -> {after:?}");
            } else {
                let renderer = crate::map_particles::native_particles::renderer_properties(&program, 8, 0).unwrap();
                assert_ne!(renderer["Atlas"], 0);
                assert_ne!(renderer["FastLit"], 0);
                assert_ne!(renderer["SoftParticles"], 0);
                assert!(corrected.iter().any(|f| f["layers"][6]["alive"].as_u64().unwrap() > 0));
                assert!(stock.iter().zip(&corrected).all(|(a,b)| a["layers"][6] == b["layers"][6]));
                assert!(stock.iter().zip(&corrected).any(|(a,b)| a["layers"][8] != b["layers"][8]));
            }
        }
    }
}

#[test]
#[ignore = "reads the installed Vigor program"]
fn paladin_vigor_ring_uses_the_optical_forward() {
    use d2r_particles::pvm::{EffectProgram, capture};
    use std::sync::Arc;

    // Vigor 115 layer 4 (the only PC renderer, a CorrectDeformation ribbon) centres its ring
    // 2 units along the negated particle-camera forward. On the stock map view that lands
    // 1 unit below the owner (hidden by the ground); the optical view puts it toward the eye.
    let game = d2r_assets::gamefiles::require();
    let key = super::VIGOR;
    let program = Arc::new(EffectProgram::bind(&game.read(key).unwrap()).unwrap());
    let plans = capture::plan(&program).unwrap();
    let renderer = crate::map_particles::native_particles::renderer_properties(&program, 4, 0).unwrap();
    assert_ne!(renderer["EnableAuraStencil"], 0);
    assert_eq!(renderer["General.BillboardingMode"], 1);
    assert!(super::behind_caster(Some(115), key, 4));
    assert!(super::ground_program(key) && super::uses_caster_depth(115));
    for yaw_deg in [-135., 20.] {
        let camera = FlyCamera {
            eye: [18., 22., -19.],
            yaw_deg,
            pitch_deg: -30.,
        };
        let view = camera.view();
        let centre = |corrected: bool| {
            let mut instance = new_instance(
                program.clone(),
                InstanceConfig {
                    seed: SeedPolicy::Native { root_word: 7 },
                    slot_rule: SlotRule::Native,
                    native_axes: true,
                    ..Default::default()
                },
            )
            .unwrap();
            let input = if corrected {
                particle_view(Some(115), key, view)
            } else {
                d2r_particles::pvm::runtime::ViewInput { view }
            };
            let mut last = None;
            for tick in 0..90 {
                instance.set_view(input);
                instance.tick_frame(1. / 60.).unwrap();
                let frame = serde_json::from_str::<serde_json::Value>(&instance.frame_json(&plans, tick, 4096)).unwrap();
                let points: Vec<[f32; 3]> = frame["layers"][4]["particles"].as_array().unwrap().iter().filter_map(|p| {
                    let words = p["inputs"].as_array()?.iter()
                        .find(|i| i["semantic"].as_u64() == Some(0) && i["resolved"] == true && i["name"].as_str().is_none_or(str::is_empty))?
                        ["words"].as_array()?.clone();
                    Some(std::array::from_fn(|k| f32::from_bits(words[k].as_u64().unwrap() as u32)))
                }).collect();
                if !points.is_empty() {
                    let n = points.len() as f32;
                    last = Some((points.len(), std::array::from_fn::<f32, 3, _>(|k| points.iter().map(|p| p[k]).sum::<f32>() / n)));
                }
            }
            last.expect("Vigor layer 4 live ribbon points")
        };
        let ((n_stock, before), (n_shown, after)) = (centre(false), centre(true));
        assert_eq!(n_stock, n_shown);
        let forward = camera.forward();
        for axis in 0..3 {
            assert!((before[axis] - 2. * forward[axis]).abs() < 1e-4, "{before:?} {forward:?}");
            assert!((after[axis] + 2. * forward[axis]).abs() < 1e-4, "{after:?} {forward:?}");
        }
        assert!(before[1] < 0. && after[1] > 0.);
        println!("Vigor yaw {yaw_deg}: {n_shown} ring points, centre {before:?} -> {after:?}");
    }
}

#[test]
#[ignore = "reads the installed Holy Shock program"]
fn paladin_holy_shock_glow_uses_the_optical_forward() {
    use d2r_particles::pvm::{EffectProgram, capture};
    use std::sync::Arc;

    // Holy Shock 118: layers 2-4 are one spawn-switch node (__e_Spawn / __e_SpawnElse). On the
    // native CPU path it always takes the layer 6 branch; layer 5 (a one-renderer variant) stays
    // empty. Layer 6 carries the foot glow (renderer 0, size 5.5) and the flickering x10 exposure
    // flash (renderer 1), both ground-flat (BillboardingMode 5) and not aura-stencilled. Its centre
    // is the owner plus 0.25 up plus one unit along the negated particle-camera forward: on the
    // stock map view that is 0.25 below the ground, on the optical view it sits toward the eye.
    let game = d2r_assets::gamefiles::require();
    let key = super::HOLY_SHOCK;
    let program = Arc::new(EffectProgram::bind(&game.read(key).unwrap()).unwrap());
    let plans = capture::plan(&program).unwrap();
    for renderer in 0..2 {
        let props = crate::map_particles::native_particles::renderer_properties(&program, 6, renderer).unwrap();
        assert_eq!(props["General.BillboardingMode"], 5);
        assert!(props.get("EnableAuraStencil").is_none_or(|word| *word == 0));
    }
    assert!(!super::behind_caster(Some(118), key, 6) && !super::ground_program(key) && !super::uses_caster_depth(118));
    for yaw_deg in [-135., 20.] {
        let camera = FlyCamera {
            eye: [18., 22., -19.],
            yaw_deg,
            pitch_deg: -30.,
        };
        let view = camera.view();
        let centre = |corrected: bool| {
            let mut instance = new_instance(
                program.clone(),
                InstanceConfig {
                    seed: SeedPolicy::Native { root_word: 7 },
                    slot_rule: SlotRule::Native,
                    native_axes: true,
                    ..Default::default()
                },
            )
            .unwrap();
            let input = if corrected {
                particle_view(Some(118), key, view)
            } else {
                d2r_particles::pvm::runtime::ViewInput { view }
            };
            let mut last = None;
            for tick in 0..240 {
                instance.set_view(input);
                instance.tick_frame(1. / 60.).unwrap();
                let frame = serde_json::from_str::<serde_json::Value>(&instance.frame_json(&plans, tick, 4096)).unwrap();
                assert_eq!(frame["layers"][5]["alive"].as_u64(), Some(0), "Holy Shock layer 5 tick {tick}");
                let points: Vec<[f32; 3]> = frame["layers"][6]["particles"].as_array().unwrap().iter().filter_map(|p| {
                    let words = p["inputs"].as_array()?.iter()
                        .find(|i| i["semantic"].as_u64() == Some(0) && i["resolved"] == true && i["name"].as_str().is_none_or(str::is_empty))?
                        ["words"].as_array()?.clone();
                    Some(std::array::from_fn(|k| f32::from_bits(words[k].as_u64().unwrap() as u32)))
                }).collect();
                if !points.is_empty() {
                    assert_eq!(points.len(), 1, "Holy Shock layer 6 tick {tick}");
                    last = Some(points[0]);
                }
            }
            last.expect("Holy Shock layer 6 live particle")
        };
        let (before, after) = (centre(false), centre(true));
        let forward = camera.forward();
        for axis in 0..3 {
            let up = if axis == 1 { 0.25 } else { 0. };
            assert!((before[axis] - up - forward[axis]).abs() < 1e-4, "{before:?} {forward:?}");
            assert!((after[axis] - up + forward[axis]).abs() < 1e-4, "{after:?} {forward:?}");
        }
        assert!(before[1] < 0. && after[1] > 0.);
        println!("Holy Shock yaw {yaw_deg}: layer 6 centre {before:?} -> {after:?}");
    }
}

#[test]
#[ignore = "requires installed game files and the prepared player aura bundles"]
fn paladin_aura_installed_geometry_at_two_camera_angles() {
    let assets =
        PathBuf::from(std::env::var_os("D2R_PALADIN_GAME_FILES").expect("D2R_PALADIN_GAME_FILES"));
    let bundles =
        PathBuf::from(std::env::var_os("D2R_PALADIN_BUNDLES").expect("D2R_PALADIN_BUNDLES"));
    for (id, folder, file, layers) in [
        (100, "aura_resistfire", "FX_resistfire_overlay", &[6, 8][..]),
        (105, "aura_resistcold", "FX_resistcold_overlay", &[1, 8][..]),
        (110, "aura_resistlight", "FX_resistlight", &[1, 6][..]),
        (
            114,
            "holyfreeze",
            "FX_holyfreeze_overlay",
            &[1, 2, 3, 5, 7][..],
        ),
        (118, "holyshockfront", "HolyShock_FrontOverlay", &[6][..]),
        (119, "sanctuaryback", "FX_Sanctuary_Overlay", &[7, 11][..]),
        (124, "redemptionback", "FX_Redemption_Overlay", &[2][..]),
        (
            125,
            "aura_resistall_front",
            "FX_ResistAll_Overlay",
            &[5, 8][..],
        ),
    ] {
        let key = format!("data/hd/vfx/particles/overlays/paladin/{folder}/{file}.particles");
        let effect = ParticleEffect::load(
            &key,
            &bundles.join(format!("fx-1137clip-{}", file.to_ascii_lowercase())),
            bundles.parent().unwrap(),
        )
        .unwrap();
        let native = NativeEffect::load(&assets, effect).unwrap();
        if matches!(id, 100 | 105 | 110 | 119 | 125) {
            let model = native.program.model();
            for (layer, source) in native.program.layers.iter().enumerate() {
                let object = model.objects.iter().find(|o| o.uid_is(&source.source_uid)).unwrap();
                for renderer in 0..object.links("Renderers").len() {
                    let props = crate::map_particles::native_particles::renderer_properties(&native.program, layer, renderer as u64).unwrap();
                    assert_eq!(super::behind_caster(Some(id), &key, layer),
                        props.get("EnableAuraStencil").is_some_and(|word| *word != 0),
                        "skill {id} layer {layer} renderer {renderer}");
                }
            }
        }
        for (yaw_deg, owner_yaw) in [(45., 0_f32), (-80., 1.2_f32)] {
            let camera = FlyCamera {
                eye: [18., 22., -19.],
                yaw_deg,
                pitch_deg: -30.,
            };
            let view = camera.view();
            let optical = camera.forward();
            let mut instance = new_instance(
                native.program.clone(),
                InstanceConfig {
                    seed: SeedPolicy::Native { root_word: 7 },
                    slot_rule: SlotRule::Native,
                    native_axes: true,
                    ..Default::default()
                },
            )
            .unwrap();
            // Resist Fire 100: the same program also runs on the stock map view, so the
            // corrected ring center is compared with it instead of an assumed lift.
            let mut stock = (id == 100).then(|| {
                new_instance(
                    native.program.clone(),
                    InstanceConfig {
                        seed: SeedPolicy::Native { root_word: 7 },
                        slot_rule: SlotRule::Native,
                        native_axes: true,
                        ..Default::default()
                    },
                )
                .unwrap()
            });
            let mut seen = BTreeSet::new();
            let mut centers = std::collections::BTreeMap::new();
            let (s, c) = (owner_yaw * 0.5).sin_cos();
            for tick in 0..65 {
                instance.set_view(particle_view(Some(id), &key, view));
                instance.set_owner_pose([0., 0., 0.], [0., s, 0., c]);
                instance.tick_frame(1. / 60.).unwrap();
                if let Some(stock) = stock.as_mut() {
                    stock.set_view(d2r_particles::pvm::runtime::ViewInput { view });
                    stock.set_owner_pose([0., 0., 0.], [0., s, 0., c]);
                    stock.tick_frame(1. / 60.).unwrap();
                }
                if tick % 5 != 0 {
                    continue;
                }
                let stock_frames = stock.as_ref().map(|stock| native.frames(stock).unwrap());
                for (i, frame) in native.frames(&instance).unwrap().iter().enumerate() {
                    let record = &native.configs[i];
                    if matches!(id, 119 | 125) && float(&frame.sample, 76).to_bits() == 1 {
                        let (lo, hi) = centers.entry((record.layer, record.renderer))
                            .or_insert(([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]));
                        for axis in 0..3 {
                            let position = float(&frame.sample, axis);
                            lo[axis] = lo[axis].min(position);
                            hi[axis] = hi[axis].max(position);
                        }
                    }
                    if record.renderer != 0
                        || !layers.contains(&record.layer)
                        || seen.contains(&record.layer)
                        || float(&frame.sample, 76).to_bits() != 1
                    {
                        continue;
                    }
                    let stream = match export_frame_at(
                        &native.effect.records[i],
                        frame,
                        &ident(),
                        &view,
                        &ident(),
                        [1920, 1080],
                    ) {
                        Ok((_, stream)) => stream,
                        Err(crate::Error::ZeroAreaQuad(_)) => continue,
                        Err(error) => panic!("skill {id} layer {}: {error}", record.layer),
                    };
                    let faces_camera = id == 114 && matches!(record.layer, 2 | 7);
                    let mut y_range = [f32::INFINITY, f32::NEG_INFINITY];
                    let mut x_range = [f32::INFINITY, f32::NEG_INFINITY];
                    for vertex in native.effect.geometry[i].0.chunks_exact(76) {
                        let x = (0..3)
                            .map(|k| float(vertex, k) * float(&stream[..], k * 4))
                            .sum::<f32>()
                            + float(&stream[..], 12);
                        let y = (0..3)
                            .map(|k| float(vertex, k) * float(&stream[..], k * 4 + 1))
                            .sum::<f32>()
                            + float(&stream[..], 13);
                        y_range = [y_range[0].min(y), y_range[1].max(y)];
                        x_range = [x_range[0].min(x), x_range[1].max(x)];
                    }
                    if x_range[1] - x_range[0] < 0.01 {
                        continue;
                    }
                    if let Some(stock) = stock_frames.as_ref().map(|frames| &frames[i]) {
                        let center = |f: &crate::map_particles::ParticleFrame| std::array::from_fn::<f32, 3, _>(|axis| float(&f.sample, axis));
                        let (shown, before) = (center(frame), center(stock));
                        if record.layer == 8 {
                            // The disk's view bias moves from 2.5 HD behind the ground to 2.5 HD toward the eye.
                            for axis in 0..3 {
                                assert!(
                                    (before[axis] - shown[axis] - 5. * optical[axis]).abs() < 0.0001,
                                    "Resist Fire layer 8 camera {yaw_deg} axis {axis}: {before:?} -> {shown:?}"
                                );
                            }
                            for axis in [0, 2] {
                                assert!((shown[axis] + 2.5 * optical[axis]).abs() < 0.0001, "Resist Fire layer 8 axis {axis}: {shown:?}");
                            }
                            assert!(shown[1] > 0., "Resist Fire layer 8 above the owner: {shown:?}");
                            println!("Resist Fire layer 8 camera {yaw_deg}: stock center {before:?} -> shown {shown:?}");
                        } else {
                            assert_eq!(shown, before, "Resist Fire layer {} keeps its owner-space center", record.layer);
                        }
                    }
                    if matches!(id, 105 | 110 | 125) {
                        // The installed resistance aura disks bias their centers 2.5 HD toward the eye.
                        for (axis, forward) in optical.iter().enumerate() {
                            assert!(
                                (float(&frame.sample, axis) + 2.5 * forward).abs() < 0.0001,
                                "resistance aura {id} layer {} camera {yaw_deg} axis {axis}",
                                record.layer
                            );
                        }
                    }
                    if faces_camera {
                        // The source polar disk lies in XZ. Its transformed local +Y follows the
                        // negated optical forward projected onto XZ in the installed program.
                        let normal: [f32; 3] = std::array::from_fn(|j| float(&stream[..], 4 + j));
                        let len = normal[0].hypot(normal[2]);
                        if len < 1e-5 {
                            continue;
                        }
                        let facing = -(normal[0] * optical[0] + normal[2] * optical[2])
                            / (len * optical[0].hypot(optical[2]));
                        assert!(
                            facing > 0.999
                                && normal[1].abs() < 0.0001
                                && y_range[1] - y_range[0] > 0.1,
                            "skill {id} layer {} camera {yaw_deg} facing {facing} Y {y_range:?}",
                            record.layer
                        );
                    } else {
                        assert!(
                            y_range[1] - y_range[0] < 0.0001,
                            "skill {id} layer {} Y {y_range:?}",
                            record.layer
                        );
                    }
                    seen.insert(record.layer);
                }
            }
            assert_eq!(
                seen,
                layers.iter().copied().collect(),
                "skill {id} yaw {yaw_deg}"
            );
            println!("Paladin {id} camera {yaw_deg} owner yaw {owner_yaw} layers {seen:?}");
            if !centers.is_empty() {
                println!("Paladin {id} layer and renderer centers {centers:?}");
            }
        }
    }
}

/// External names whose stored value derives from a `view.*` call in one layer scope
/// (register data flow over the decoded CBEM instructions, operand layout of `pvm/vm.rs`).
fn view_derived_stores(scope: &d2r_particles::pvm::bind::Program) -> BTreeSet<String> {
    let mut externals = std::collections::BTreeMap::new();
    view_derived_scope(scope, &mut externals)
}

/// Particle fields persist between a layer's scopes (init, physics, time fixed,
/// time varying) and between ticks, so a field stored view-derived in one scope taints its
/// reads in the others. Iterates the scopes to a fixed point with one shared field taint.
fn view_derived_layer(scopes: [&d2r_particles::pvm::bind::Program; 4]) -> BTreeSet<String> {
    let mut externals = std::collections::BTreeMap::new();
    let mut stored = BTreeSet::new();
    loop {
        let before = (externals.clone(), stored.len());
        for scope in scopes {
            stored.extend(view_derived_scope(scope, &mut externals));
        }
        if before == (externals.clone(), stored.len()) {
            return stored;
        }
    }
}

fn view_derived_scope(
    scope: &d2r_particles::pvm::bind::Program,
    externals: &mut std::collections::BTreeMap<String, bool>,
) -> BTreeSet<String> {
    use std::collections::BTreeMap;
    let name = |slot: u32| scope.externals.iter().find(|b| u32::from(b.slot) == slot).map(|b| b.name.clone());
    let (mut regs, mut stored) = (BTreeMap::<u32, bool>::new(), BTreeSet::new());
    for ins in &scope.instructions {
        let any = |regs: &BTreeMap<u32, bool>, srcs: &[u32]| srcs.iter().any(|r| regs.get(r).copied().unwrap_or(false));
        let (dst, value) = match ins.op {
            0x43 => (ins.o[0], name(ins.o[1]).is_some_and(|n| externals.get(&n).copied().unwrap_or(false))),
            0x44 => {
                let tainted = regs.get(&ins.o[0]).copied().unwrap_or(false);
                if let Some(n) = name(ins.o[1]) {
                    if tainted {
                        stored.insert(n.clone());
                    }
                    let was = externals.get(&n).copied().unwrap_or(false);
                    externals.insert(n, tainted || was);
                }
                continue;
            }
            0x53 => {
                let args: Vec<u32> = ins.extra.chunks_exact(2).map(|pair| pair[1]).collect();
                let view = scope.functions.get(ins.o[2] as usize).is_some_and(|f| f.symbol.starts_with("view."));
                (ins.o[4], view || any(&regs, &args))
            }
            0x4A | 0x4B | 0x6F | 0x76 => (ins.o[0], any(&regs, &ins.o[1..2])),
            0x4C => (ins.o[1], any(&regs, &ins.extra)),
            0x4D | 0x4F => (ins.o[1], any(&regs, &ins.o[2..3])),
            0x4E | 0x70 | 0x50 => (ins.o[1], any(&regs, &ins.o[2..4])),
            0x51 => (ins.o[1], any(&regs, &ins.o[2..5])),
            0x71..=0x74 => (ins.o[0], any(&regs, &ins.o[1..3])),
            0x52 | 0x75 => (ins.o[0], any(&regs, &ins.o[1..4])),
            _ => continue,
        };
        regs.insert(dst, value);
    }
    stored
}

#[test]
#[ignore = "reads the installed Holy Fire program"]
fn paladin_holy_fire_stencil_and_view_derived_positions() {
    use d2r_particles::pvm::{EffectProgram, capture};

    // Holy Fire 102: every renderer that sets EnableAuraStencil is a behind-caster layer (4, 11, 13).
    // Each drawn layer (4, 5, 11, 13) writes a view.direction-derived value into the field its renderer
    // reads as Position (semantic 0), the same signature as Holy Shock 6, Resist Fire 8 and Vigor 4.
    // The undrawn alternates (15, 17) read no view function.
    let game = d2r_assets::gamefiles::require();
    let key = super::HOLY_FIRE;
    let program = EffectProgram::bind(&game.read(key).unwrap()).unwrap();
    let plans = capture::plan(&program).unwrap();
    assert!(super::ground_program(key) && super::uses_caster_depth(102));
    let mut stencilled = BTreeSet::new();
    for (layer, lp) in program.layers.iter().enumerate() {
        for renderer in 0..lp.renderers.len() {
            let props = crate::map_particles::native_particles::renderer_properties(&program, layer, renderer as u64).unwrap();
            if props.get("EnableAuraStencil").is_some_and(|word| *word != 0) {
                stencilled.insert(layer);
            }
        }
        assert_eq!(super::behind_caster(Some(102), key, layer), stencilled.contains(&layer), "Holy Fire layer {layer}");
        let views = lp.scopes().iter().flat_map(|scope| &scope.functions).filter(|f| f.symbol.starts_with("view.")).count();
        let per_scope: BTreeSet<String> = lp.scopes().into_iter().flat_map(view_derived_stores).collect();
        let stores = view_derived_layer(lp.scopes());
        let positions: BTreeSet<&str> = plans[layer].inputs.iter().filter(|i| i.semantic == 0).map(|i| i.field.as_str()).collect();
        if [4, 5, 11, 13].contains(&layer) {
            println!("paladin Holy Fire layer {layer}: Position {positions:?}; view-derived per scope {per_scope:?}, across scopes {stores:?}");
            for (k, scope) in lp.scopes().into_iter().enumerate() {
                let name = |slot: u32| scope.externals.iter().find(|b| u32::from(b.slot) == slot).map(|b| b.name.clone()).unwrap_or_default();
                for ins in scope.instructions.iter().filter(|i| matches!(i.op, 0x43 | 0x44)) {
                    let field = name(ins.o[1]);
                    if positions.contains(field.as_str()) || per_scope.contains(&field) {
                        println!("   scope {k} op {:#x} reg {} field {field}", ins.op, ins.o[0]);
                    }
                }
            }
        }
        if super::owner_attached_layers(102, key).contains(&layer) {
            assert!(!positions.is_empty() && positions.iter().all(|p| stores.contains(*p)), "Holy Fire layer {layer}: {positions:?} {stores:?}");
        } else if [15, 17].contains(&layer) {
            assert_eq!((views, stores.len()), (0, 0), "Holy Fire layer {layer}");
        }
    }
    assert_eq!(stencilled, BTreeSet::from([4, 11, 13]));
    println!("Holy Fire: stencil layers {stencilled:?}; view-derived Position in layers 4, 5, 11, 13");
}


/// The 20 installed Paladin aura programs (the `owner_attached_layers` sources).
const AURA_PROGRAMS: [(u32, &str); 20] = [
    (98, super::MIGHT_OVERLAY),
    (99, "data/hd/vfx/particles/overlays/paladin/aura_prayer_back/FX_Prayer.particles"),
    (100, super::RESIST_FIRE),
    (102, super::HOLY_FIRE),
    (103, "data/hd/vfx/particles/overlays/paladin/aura_thorns_front/FX_thorns_overlay.particles"),
    (104, "data/hd/vfx/particles/overlays/paladin/aura_defiance_front/FX_Defiance_Overlay.particles"),
    (105, super::RESIST_COLD),
    (108, "data/hd/vfx/particles/overlays/paladin/blessedaimback/FX_BlessedAimOverlay.particles"),
    (109, "data/hd/vfx/particles/overlays/paladin/cleansingback/FX_cleansing_overlay.particles"),
    (110, super::RESIST_LIGHTNING),
    (113, super::CONCENTRATION),
    (114, super::HOLY_FREEZE),
    (115, super::VIGOR),
    (118, super::HOLY_SHOCK),
    (119, super::SANCTUARY),
    (120, super::MEDITATION),
    (122, "data/hd/vfx/particles/overlays/paladin/fanaticismfront/FX_fanatacism_overlay.particles"),
    (123, "data/hd/vfx/particles/overlays/paladin/convictionfront/FX_Conviction_Overlay.particles"),
    (124, "data/hd/vfx/particles/overlays/paladin/redemptionback/FX_Redemption_Overlay.particles"),
    (125, super::SALVATION),
];

/// paladin owner-displacement witness over every renderer with a source Position (drawn and
/// GeometryLight): a control instance keeps the owner still; the moved instance (same seed, same
/// view) is displaced by D at tick 90 and kept there. A live particle (same layer, renderer and
/// self ID in both) whose Position differs by exactly D follows the owner; 0 = authored world space.
#[test]
#[ignore = "reads the installed Paladin aura programs (D2R_GAME_FILES)"]
fn paladin_aura_light_layers_follow_the_owner() {
    use d2r_particles::pvm::{EffectProgram, capture};
    use std::collections::BTreeMap;
    use std::sync::Arc;
    let game = d2r_assets::gamefiles::require();
    let camera = FlyCamera { eye: [18., 22., -19.], yaw_deg: -135., pitch_deg: -30. };
    let view = camera.view();
    let displacement = [0.4f32, 0.0, -0.3];
    type Key = (usize, u64, u64);
    let positions = |json: &str| -> BTreeMap<Key, [f32; 3]> {
        let v: serde_json::Value = serde_json::from_str(json).unwrap();
        let mut out = BTreeMap::new();
        for (layer, l) in v["layers"].as_array().unwrap().iter().enumerate() {
            for p in l["particles"].as_array().into_iter().flatten() {
                let Some(id) = p["selfId"].as_u64() else { continue };
                for i in p["inputs"].as_array().into_iter().flatten() {
                    if i["semantic"].as_u64() != Some(0) || i["resolved"] != true || !i["name"].as_str().is_none_or(str::is_empty) {
                        continue;
                    }
                    let w = i["words"].as_array().unwrap();
                    out.insert((layer, id, i["renderer"].as_u64().unwrap_or(0)), std::array::from_fn(|k| f32::from_bits(w[k].as_u64().unwrap() as u32)));
                }
            }
        }
        out
    };
    let mut summary = Vec::new();
    for (skill, key) in AURA_PROGRAMS {
        let program = Arc::new(EffectProgram::bind(&game.read(key).unwrap()).unwrap());
        let plans = capture::plan(&program).unwrap();
        let lights = crate::map_particle_lights::light_renderers(&program, &plans).unwrap();
        let light_layers: BTreeSet<usize> = lights.iter().map(|l| l.layer).collect();
        let config = || InstanceConfig { seed: SeedPolicy::Native { root_word: 7 }, slot_rule: SlotRule::Native, native_axes: true, ..Default::default() };
        let mut control = new_instance(program.clone(), config()).unwrap();
        let mut moved = new_instance(program.clone(), config()).unwrap();
        // (full, still, other) per layer.
        let mut verdict: BTreeMap<usize, [usize; 3]> = BTreeMap::new();
        for tick in 0..180u64 {
            let owner = if tick >= 90 { displacement } else { [0.0; 3] };
            for (inst, at) in [(&mut control, [0.0; 3]), (&mut moved, owner)] {
                inst.set_view(particle_view(Some(skill), key, view));
                inst.set_owner_pose(at, [0., 0., 0., 1.]);
                inst.tick_frame(1. / 60.).unwrap();
            }
            if tick < 91 {
                continue;
            }
            let (a, b) = (positions(&control.frame_json(&plans, tick, 4096)), positions(&moved.frame_json(&plans, tick, 4096)));
            for (k, pa) in &a {
                let Some(pb) = b.get(k) else { continue };
                let d: [f32; 3] = std::array::from_fn(|i| pb[i] - pa[i]);
                let slot = if (0..3).all(|i| (d[i] - displacement[i]).abs() < 2e-4) { 0 } else if (0..3).all(|i| d[i].abs() < 2e-4) { 1 } else { 2 };
                verdict.entry(k.0).or_default()[slot] += 1;
            }
        }
        let follows: BTreeSet<usize> = verdict.iter().filter(|(_, c)| c[0] > 0 && c[1] == 0 && c[2] == 0).map(|(l, _)| *l).collect();
        let attached: BTreeSet<usize> = super::owner_attached_layers(skill, key).iter().copied().collect();
        println!("paladin skill {skill}: light layers {light_layers:?}; per-layer [full, still, other] {verdict:?}; follow {follows:?}; listed {attached:?}; lights follow {}",
            super::lights_follow_owner(skill, key, &light_layers.iter().copied().collect::<Vec<_>>()));
        // Every listed draw layer still follows the owner (the census rule).
        for layer in &attached {
            if verdict.contains_key(layer) {
                assert!(follows.contains(layer), "skill {skill} listed layer {layer}: {:?}", verdict[layer]);
            }
        }
        // A light layer that follows the owner must be listed so its lights take the render rebase.
        for layer in &light_layers {
            if follows.contains(layer) {
                assert!(attached.contains(layer), "skill {skill} light layer {layer} follows the owner but is not listed");
            }
        }
        summary.push((skill, light_layers, follows));
    }
    println!("paladin summary {summary:?}");
}

/// paladin census of the drawn-layer centre form for the 20 installed aura programs.
/// Per (layer, renderer): same seed and owner, stock map view vs the optical view (depth column
/// reflected, as `particle_view` does). With P = c + a·f (f = camera forward) the two runs give
/// c = (P + P')/2 and a = (P − P')·f / 2; `resid` is what the linear form leaves over. a > 0 puts
/// the centre away from the eye (below the ground on the map); a < 0 toward the eye. The listed
/// flag says whether `particle_view` already uses the optical view for this program.
#[test]
#[ignore = "reads the installed Paladin aura programs (D2R_GAME_FILES)"]
fn paladin_aura_centre_form_census() {
    use d2r_particles::pvm::{EffectProgram, capture};
    use std::collections::BTreeMap;
    use std::sync::Arc;
    let game = d2r_assets::gamefiles::require();
    let centroids = |json: &str| -> BTreeMap<(usize, u64), (usize, [f64; 3])> {
        let v: serde_json::Value = serde_json::from_str(json).unwrap();
        let mut out: BTreeMap<(usize, u64), (usize, [f64; 3])> = BTreeMap::new();
        for (layer, l) in v["layers"].as_array().unwrap().iter().enumerate() {
            for p in l["particles"].as_array().into_iter().flatten() {
                for i in p["inputs"].as_array().into_iter().flatten() {
                    if i["semantic"].as_u64() != Some(0) || i["resolved"] != true || !i["name"].as_str().is_none_or(str::is_empty) {
                        continue;
                    }
                    let w = i["words"].as_array().unwrap();
                    let e = out.entry((layer, i["renderer"].as_u64().unwrap_or(0))).or_default();
                    e.0 += 1;
                    for k in 0..3 {
                        e.1[k] += f32::from_bits(w[k].as_u64().unwrap() as u32) as f64;
                    }
                }
            }
        }
        out
    };
    for (skill, key) in AURA_PROGRAMS {
        let program = Arc::new(EffectProgram::bind(&game.read(key).unwrap()).unwrap());
        let plans = capture::plan(&program).unwrap();
        let mut stencil = BTreeSet::new();
        for (layer, lp) in program.layers.iter().enumerate() {
            for renderer in 0..lp.renderers.len() {
                let props = crate::map_particles::native_particles::renderer_properties(&program, layer, renderer as u64).unwrap();
                if props.get("EnableAuraStencil").is_some_and(|w| *w != 0) {
                    stencil.insert(layer);
                }
            }
        }
        let listed = {
            let camera = FlyCamera { eye: [18., 22., -19.], yaw_deg: -135., pitch_deg: -30. };
            particle_view(Some(skill), key, camera.view()).view != camera.view()
        };
        let mut rows: BTreeMap<(usize, u64), Vec<String>> = BTreeMap::new();
        let mut optical_form = BTreeSet::new();
        for yaw_deg in [-135., 20.] {
            let camera = FlyCamera { eye: [18., 22., -19.], yaw_deg, pitch_deg: -30. };
            let view = camera.view();
            let mut optical = view;
            for row in optical.chunks_exact_mut(4) {
                row[2] = -row[2];
            }
            let f = camera.forward();
            let config = || InstanceConfig { seed: SeedPolicy::Native { root_word: 7 }, slot_rule: SlotRule::Native, native_axes: true, ..Default::default() };
            let mut a = new_instance(program.clone(), config()).unwrap();
            let mut b = new_instance(program.clone(), config()).unwrap();
            let mut last: BTreeMap<(usize, u64), ((usize, [f64; 3]), (usize, [f64; 3]))> = BTreeMap::new();
            for tick in 0..120u64 {
                a.set_view(d2r_particles::pvm::runtime::ViewInput { view });
                b.set_view(d2r_particles::pvm::runtime::ViewInput { view: optical });
                a.tick_frame(1. / 60.).unwrap();
                b.tick_frame(1. / 60.).unwrap();
                let (ca, cb) = (centroids(&a.frame_json(&plans, tick, 4096)), centroids(&b.frame_json(&plans, tick, 4096)));
                for (k, pa) in ca {
                    if let Some(pb) = cb.get(&k) {
                        if pa.0 == pb.0 {
                            last.insert(k, (pa, *pb));
                        }
                    }
                }
            }
            for (k, ((n, sa), (_, sb))) in last {
                let pa = sa.map(|v| v / n as f64);
                let pb = sb.map(|v| v / n as f64);
                let c: [f64; 3] = std::array::from_fn(|i| (pa[i] + pb[i]) / 2.);
                let s: f64 = (0..3).map(|i| (pa[i] - pb[i]) * f[i] as f64).sum::<f64>() / 2.;
                let resid: f64 = (0..3).map(|i| (pa[i] - c[i] - s * f[i] as f64).powi(2)).sum::<f64>().sqrt();
                // The optical-forward form: no lateral constant and a view-forward term (−k·d).
                if s > 0.5 && c[0].abs() < 0.1 && c[2].abs() < 0.1 {
                    optical_form.insert(k.0);
                }
                rows.entry(k).or_default().push(format!("yaw {yaw_deg}: n {n} c [{:.3},{:.3},{:.3}] a {s:.3} resid {resid:.4}", c[0], c[1], c[2]));
            }
        }
        for ((layer, renderer), r) in rows {
            println!("paladin census skill {skill} listed {listed} layer {layer} renderer {renderer} stencil {} attached {}: {}",
                stencil.contains(&layer), super::owner_attached_layers(skill, key).contains(&layer), r.join("; "));
        }
        // Sanctuary 119 and Redemption 124 ((1, 1.03, 1) − d, human-approved on the stock view) and
        // Prayer 99 / Defiance 104 (no view term) stay on the stock view.
        assert_eq!(listed, !optical_form.is_empty(), "skill {skill}: optical-form layers {optical_form:?}");
        // Every installed aura program (the routing follows each renderer's EnableAuraStencil flag).
        {
            for layer in 0..program.layers.len() {
                assert_eq!(super::behind_caster(Some(skill), key, layer), stencil.contains(&layer), "skill {skill} layer {layer}");
            }
            assert_eq!(super::uses_caster_depth(skill) && super::ground_program(key), !stencil.is_empty(), "skill {skill}");
        }
    }
}

/// paladin Thorns diagnosis (isolated spikes versus the full circular motion):
/// prints the installed program's layers, events, routes and renderer stencil flags, per-layer alive / spawned
/// counts over 4 s, and the drawn particles' inputs. No assertion; evidence for the wiki.
#[test]
#[ignore = "reads the installed Thorns program"]
fn paladin_thorns_layers() {
    use d2r_particles::pvm::{EffectProgram, capture};
    use std::sync::Arc;
    let game = d2r_assets::gamefiles::require();
    let key = "data/hd/vfx/particles/overlays/paladin/aura_thorns_front/FX_thorns_overlay.particles";
    let program = Arc::new(EffectProgram::bind(&game.read(key).unwrap()).unwrap());
    let plans = capture::plan(&program).unwrap();
    println!("thorns routes {:?}", program.routes);
    println!("thorns unresolved {:?} stubs {:?} host {:?}", program.unresolved_functions, program.reference_stubs, program.probe_host_functions);
    for (li, lp) in program.layers.iter().enumerate() {
        let kicked: Vec<_> = lp.kicked_events.iter().map(|k| (k.channel.clone(), k.elements.len())).collect();
        let mut props = Vec::new();
        for r in 0..lp.renderers.len() {
            let p = crate::map_particles::native_particles::renderer_properties(&program, li, r as u64).unwrap();
            props.push(format!("r{r} class {} {:?}", lp.renderers[r].class, p.iter().filter(|(k, _)| ["EnableAuraStencil", "Visible", "Enabled", "SortMode", "MaxParticles", "Orientation", "AlignMode", "FacingMode"].iter().any(|n| k.contains(n))).collect::<Vec<_>>()));
        }
        println!("thorns layer {li} id {} uid {} renderers {} kicked {:?} root_event {} event_externals {:?} defaults {:?} | {}", lp.id, lp.source_uid, lp.renderers.len(), kicked, lp.root_event.len(), lp.event_externals, lp.attribute_defaults.iter().map(|(n, w)| (n.clone(), f32::from_bits(w[0]))).collect::<Vec<_>>(), props.join(" ; "));
    }
    let mut inst = new_instance(program.clone(), InstanceConfig { seed: SeedPolicy::Native { root_word: 7 }, slot_rule: SlotRule::Native, native_axes: true, ..Default::default() }).unwrap();
    let camera = FlyCamera { eye: [18., 22., -19.], yaw_deg: -135., pitch_deg: -30. };
    let mut optical = camera.view();
    for row in optical.chunks_exact_mut(4) {
        row[2] = -row[2];
    }
    for tick in 0..240u64 {
        inst.set_view(d2r_particles::pvm::runtime::ViewInput { view: optical });
        inst.tick_frame(1. / 60.).unwrap();
        let v: serde_json::Value = serde_json::from_str(&inst.frame_json(&plans, tick, 4096)).unwrap();
        if tick % 10 == 0 || tick < 6 {
            let counts: Vec<String> = v["layers"].as_array().unwrap().iter().map(|l| format!("{}:{}/{}", l["index"], l["alive"], l["spawned"])).collect();
            println!("thorns tick {tick} alive/spawned {}", counts.join(" "));
        }
        if tick == 60 || tick == 61 || tick == 120 {
            for l in v["layers"].as_array().unwrap() {
                for p in l["particles"].as_array().into_iter().flatten() {
                    let ins: Vec<String> = p["inputs"].as_array().unwrap().iter().filter(|i| i["words"].is_array()).map(|i| {
                        let w = i["words"].as_array().unwrap();
                        let f: Vec<String> = w.iter().map(|x| format!("{:.3}", f32::from_bits(x.as_u64().unwrap() as u32))).collect();
                        format!("r{}s{}{}={}", i["renderer"], i["semantic"], i["name"].as_str().unwrap_or(""), f.join(","))
                    }).collect();
                    let fields: Vec<String> = p["fields"].as_array().unwrap().iter().map(|f| {
                        let w = f.get("words").and_then(|w| w.as_array()).map(|w| w.iter().map(|x| format!("{:.3}", f32::from_bits(x.as_u64().unwrap() as u32))).collect::<Vec<_>>().join(",")).unwrap_or_else(|| f["value"].to_string());
                        format!("{}={}", f["field"].as_str().unwrap_or(""), w)
                    }).collect();
                    println!("thorns tick {tick} layer {} slot {} parent {} life {} | {} | {}", l["index"], p["slot"], p["parentSelfId"], p["lifeRatio"], ins.join(" "), fields.join(" "));
                }
            }
        }
    }
}

/// CL1.skill-103: the aura bundles of Thorns and Holy Fire are packed from the golem aura plans (0x1160_b400 / b401),
/// which come first in the cast pack list. Packs each golem plan and the Paladin plan of the same program on its pack
/// host and on the former range-0 flight host, and counts the records per layer.
struct AuraHosts(std::sync::Arc<std::sync::Mutex<Vec<String>>>);
impl d2r_assets::prepared::Preparer for AuraHosts {
    fn kind(&self) -> String {
        "paladin-aura-hosts-test".into()
    }
    fn version(&self) -> u32 {
        1
    }
    fn label(&self) -> String {
        "Paladin / golem aura pack hosts (test)".into()
    }
    fn prepare(&self, input: &d2r_assets::prepared::Inputs, out: &mut d2r_assets::prepared::Outputs) -> d2r_assets::Result<()> {
        use crate::map_particles::cast;
        use crate::prepared::packaging::{self, EffectFlight, SimulationHost, PackOptions};
        let read = |rel: &str| input.game(rel).map(|b| b.to_vec()).map_err(|e| e.0);
        let s = packaging::Session::new(input, "paladin_hosts")?;
        let base = PackOptions { soft_all_records: true, painted_meshes: true, axial_quads: true, default_mesh_adapter: true, variant_seeds: cast::variant_seeds(), ..Default::default() };
        let mut plans: Vec<(String, cast::MissilePlan)> = Vec::new();
        for (key, p) in crate::map_cows::companions::death_fx::plans(&read) {
            if (0x1160_b400..0x1160_b402).contains(&key) {
                plans.push((format!("golem {key:#x}"), p.map_err(d2r_assets::Error)?));
            }
        }
        for (key, p) in crate::classfx::class_plans(&read, false) {
            if key == 102 || key == 103 {
                plans.push((format!("paladin {key}"), p.map_err(d2r_assets::Error)?));
            }
        }
        let layers = |files: std::collections::BTreeMap<String, Vec<u8>>| -> String {
            let mut by = std::collections::BTreeMap::<u64, usize>::new();
            for (name, b) in files.iter().filter(|(n, _)| n.ends_with("effect.json")) {
                let v: serde_json::Value = serde_json::from_slice(b).unwrap_or_else(|e| panic!("{name}: {e}"));
                for r in v["records"].as_array().into_iter().flatten() {
                    *by.entry(r["layer"].as_u64().unwrap()).or_default() += 1;
                }
            }
            format!("{by:?}")
        };
        let mut lines = Vec::new();
        for (label, p) in &plans {
            let spec = cast::missile_pack_spec(p);
            let opt = cast::missile_pack_options(&spec, p, base.clone());
            let flight = EffectFlight { sim: spec.sim.clone(), velocity: [0.0, 0.0, p.speed_world_per_s], q: [0.0, 0.0, 0.0, 1.0], range_s: Some(p.range_s()) };
            let legacy = PackOptions { host: Some(SimulationHost(std::sync::Arc::new(flight))), ..opt.clone() };
            let host = opt.host.as_ref().map(|h| h.0.label()).unwrap_or_default();
            let (mut a, mut b) = (d2r_assets::prepared::Outputs::default(), d2r_assets::prepared::Outputs::default());
            let n = packaging::pack_with(&s, &spec, &opt, &mut a).map_err(|e| e.0);
            let m = packaging::pack_with(&s, &spec, &legacy, &mut b).map_err(|e| e.0);
            lines.push(format!("{label} {} {}: pack host [{}] records {n:?} per layer {} | range-0 flight records {m:?} per layer {}",
                spec.key, p.program, host.chars().take(60).collect::<String>(), layers(a.into_files()), layers(b.into_files())));
        }
        out.put("hosts.txt", lines.join("\n").into_bytes())?;
        *self.0.lock().unwrap() = lines;
        s.write_textures(out)
    }
}

#[test]
#[ignore = "reads the installed game (D2R_GAME_FILES); CPU only"]
fn paladin_aura_pack_hosts() {
    d2r_assets::gamefiles::require();
    let dir = std::env::temp_dir().join(format!("paladin-hosts-{}", std::process::id()));
    let cache = d2r_assets::prepared::Cache::open(&dir, d2r_assets::prepared::Mode::On).unwrap();
    let report = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    cache.ensure(&AuraHosts(report.clone()), &d2r_assets::prepared::InstalledGame).unwrap();
    let lines = report.lock().unwrap().clone();
    for l in &lines {
        println!("hosts {l}");
    }
    assert_eq!(lines.len(), 4, "two golem and two Paladin plans");
    let _ = std::fs::remove_dir_all(&dir);
}
