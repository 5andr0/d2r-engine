//! CPU checks for the vine death liquid renderers. No submission or pixel verdict here.
use super::*;
use crate::map_particles::{
    diablo::CLASSIC_HZ,
    liquid::{self, Renderer},
    live_skull::input_words,
};
use d2r_particles::pvm::{
    EffectInstance, EffectProgram, InstanceConfig, SeedPolicy, SlotRule, capture, set::root_word_policy,
};
use std::{collections::BTreeMap, sync::Arc};

pub(super) const DEATH: &str = "data/hd/vfx/particles/missiles/expansion_pod_death_1/vfx_vine_beast_death.particles";
const SPRAY: [&str; 2] = ["UV_DISTORTION", "ALPHA_REMAP"];
const MASKS: [(usize, &str); 3] = [
    (8, "mask/T_FX_FlatBottomGradient.texture"),
    (9, "fluid/T_FX_BloodDroplet_03_Mono.texture"),
    (13, "fluid/T_FX_BloodDroplet_02_Mono.texture"),
];

pub(super) fn program() -> Arc<EffectProgram> {
    let bytes = d2r_assets::gamefiles::require().read(DEATH).unwrap();
    Arc::new(EffectProgram::bind(&bytes).unwrap())
}

#[test]
fn only_audited_planes_add_the_combined_request() {
    for bits in 0..16 {
        let on: Vec<_> = FEATURES.iter().enumerate()
            .filter_map(|(i, &(_, symbol))| (bits & (1 << i) != 0).then_some(symbol))
            .collect();
        let common = on.is_empty() || on == ["UV_DISTORTION"];
        assert_eq!(source::billboard_supported(&on, false), common, "{on:?}");
        assert_eq!(source::billboard_supported(&on, true), common || on == SPRAY, "{on:?}");
    }
}

/// Read each request directly from its renderer, even when the receiver stops before opening textures.
#[test]
#[ignore = "reads the installed vine death program and liquid textures"]
fn installed_liquid_requests() {
    let game = d2r_assets::gamefiles::require();
    let program = program();
    let model = program.model();
    let plans = capture::plan(&program).unwrap();
    assert_eq!(liquid::liquid_renderers(&program), [(8, 0), (9, 0), (13, 0)]);
    for (layer, mask) in MASKS {
        let lp = &program.layers[layer];
        let cache = model.objects.iter().find(|o| o.uid_is(&lp.source_uid)).unwrap();
        let renderer = model.object(cache.links("Renderers")[0]).unwrap();
        println!("PODLIQUID L{layer}/0 cache {} renderer {} mask {mask}", cache.uid, renderer.uid);
        assert_eq!(renderer.string("FeatureSetPath"), liquid::FEATURE_SET);
        let spray = layer != 13;
        // The plan prefers a VM external even for fields with stored defaults. Follow the
        // renderer's storage index into Fields, independently of the external's resolved slot.
        let fields = cache.links("Fields");
        let binding = |name: &str, semantic: u32, storage: u32, ty: u32, size: u32, external: &str| {
            let source = lp.renderers[0].inputs.iter().find(|i| i.name == name)
                .unwrap_or_else(|| panic!("L{layer}/0 missing renderer input {name}"));
            let input = plans[layer].inputs.iter().find(|i| i.renderer == 0 && i.name == name)
                .unwrap_or_else(|| panic!("L{layer}/0 missing capture input {name}"));
            assert_eq!((source.semantic, source.storage), (semantic, storage), "L{layer}/0 {name}");
            assert_eq!((input.semantic, input.storage), (source.semantic, source.storage), "L{layer}/0 {input:?}");
            let field = fields.get(source.storage as usize).and_then(|&id| model.object(id))
                .unwrap_or_else(|| panic!("L{layer}/0 missing field {storage} for {name}"));
            let flags = field.uint("FieldFlags");
            let slot = field.int("FieldConstantSlot");
            let defaults: Vec<_> = lp.attribute_defaults.iter()
                .filter_map(|(n, words)| (n == external).then_some(*words))
                .collect();
            println!(
                "PODLIQUID L{layer}/0 {input:?} field {} flags {flags:?} constant slot {slot:?} range {:?} VM defaults {defaults:?}",
                field.uid, field.int("FieldRangeSlot")
            );
            assert_eq!(field.kind, "CLayerCompileCacheField");
            assert_eq!((field.uint("FieldType"), field.uint("FieldStorageSize")), (Some(ty), Some(size)));
            assert_eq!((input.field.as_str(), input.native_type), (external, ty), "L{layer}/0 {name}");
            let vm = lp.binding(external).unwrap_or_else(|| panic!("L{layer}/0 unbound {name}"));
            assert_eq!((vm.native_type, input.slot, input.constant), (ty, Some(vm.resolved_slot()), None));
            assert_eq!(field.field("FieldConstantSlot").is_some(), slot.is_some(), "L{layer}/0 malformed slot {name}");
            (flags, slot, defaults)
        };
        let (semantic, storage) = if spray { (117, 13) } else { (111, 14) };
        let (flags, raw_slot, defaults) = binding("General.DrawResolution", semantic, storage, 25, 4, "9");
        // PKB 2.9.5 signed-slot omission on these constant fields is distinct from explicit -1.
        // Check the bank against bind::stored_constant's installed VM default.
        let (slot, provenance) = match (layer, flags, raw_slot) {
            (8 | 9, Some(5), None) => (0, "omitted slot, PVM default, no explicit liquid slot"),
            (13, Some(5), Some(2)) => (2, "explicit slot"),
            _ => panic!("L{layer}/0 UNRESOLVED DrawResolution flags {flags:?} slot {raw_slot:?}"),
        };
        let data = cache.bytes("ConstantData");
        let words: [u32; 8] = std::array::from_fn(|i| {
            crate::map_particles::u32_at(data, 4 + 32 * slot + 4 * i)
                .unwrap_or_else(|e| panic!("L{layer}/0 ConstantData slot {slot} word {i}: {e}"))
        });
        let draw = words[0];
        assert_eq!(words, [draw; 8], "L{layer}/0 scalar constant lanes");
        assert_eq!(defaults, [[draw; 4]], "L{layer}/0 DrawResolution VM default");
        assert!(draw <= 2, "L{layer}/0 DrawResolution {draw}");
        assert_eq!(draw, 0, "L{layer}/0 installed DrawResolution");
        let quality = liquid::transparency_quality();
        let full = source::full_resolution_level(draw, quality);
        println!("PODLIQUID L{layer}/0 DrawResolution {draw} ConstantData[{slot}] ({provenance}) quality {quality} full {full:?}");
        if spray {
            let (storage, external) = if layer == 8 { (38, "22") } else { (39, "23") };
            let (flags, slot, defaults) = binding("AlphaRemap.AlphaCursor", 115, storage, 32, 8, external);
            assert_eq!((flags, slot), (Some(1), Some(-1)), "L{layer}/0 dynamic alpha cursor");
            assert!(defaults.is_empty(), "L{layer}/0 unexpected cursor default {defaults:?}");
            let uv = binding("AlphaRemap.DissolveUVScaleAndOffset", 116, 12, 34, 16, "8");
            let one = 1f32.to_bits();
            assert_eq!(uv, (Some(5), Some(5), vec![[one, one, 0, 0]]), "L{layer}/0 dissolve UV");
        }
        let props: BTreeMap<_, _> = renderer
            .links("Properties")
            .into_iter()
            .map(|id| {
                let p = model.object(id).unwrap();
                (p.string("PropertyName"), p)
            })
            .collect();
        let numeric = |name: &str| {
            let prop = props.get(name).unwrap_or_else(|| panic!("L{layer}/0 missing property {name}"));
            prop.field("PropertyValueNumeric").map(|f| {
                assert_eq!(f.bytes.len(), 16, "L{layer}/0 {name}");
                u32::from_le_bytes(f.bytes[..4].try_into().unwrap())
            })
        };
        // The liquid reader treats omitted numeric values on declared properties as off.
        let enabled = |name: &str| numeric(name).is_some_and(|word| word != 0);
        let features: Vec<_> =
            FEATURES.into_iter().filter_map(|(name, symbol)| enabled(name).then_some(symbol)).collect();
        println!("PODLIQUID L{layer}/0 request {features:?}");
        assert!(enabled("GeometryBillboard"));
        assert_eq!(numeric("General.BillboardingMode"), Some(if spray { 5 } else { 3 }));
        assert_eq!(numeric("General.EnableSize2D"), None);
        assert_eq!(numeric("Transparent.Type"), Some(2));
        assert_eq!(numeric("BackfaceCulling"), None);
        assert_eq!(features.as_slice(), if spray { &SPRAY[..] } else { &[] }, "L{layer}/0");
        let texture = |name: &str| {
            let path = props[name].string("PropertyValueStr");
            let bytes = game.read(path).unwrap_or_else(|e| panic!("L{layer}/0 {name} {path}: {e}"));
            d2r_assets::texture::read_texture(&bytes).unwrap().source_view_format().unwrap();
            path
        };
        assert_eq!(texture("Liquid.LiquidMask"), format!("data/hd/vfx/textures/{mask}"));
        for name in ["Liquid.LiquidBase", "Liquid.NormalMap", "Liquid.SpeckleMap"] {
            texture(name);
        }
        if spray {
            assert!(enabled("AlphaRemap.Dissolve"));
            assert_eq!(texture("UVDistortion.MaskDistort"), "data/hd/vfx/textures/distortion/T_FX_cloudy_distortion.texture");
            assert_eq!(texture("AlphaRemap.AlphaMap"), "data/hd/vfx/textures/fluid/T_FX_fluid_blood_tile_03_Mono.texture");
        }
    }
}

/// Check the requested permutations in both installed containers independently of source admission.
#[test]
#[ignore = "reads the installed liquid shader containers"]
fn installed_liquid_shader_requests() {
    let game = d2r_assets::gamefiles::require();
    for path in [VS_PATH, PS_PATH] {
        let bytes = game.read(path).unwrap();
        let shader = d2r_assets::shader_container::ShaderResource::parse(&bytes).unwrap();
        let mut keys = std::collections::BTreeSet::new();
        for features in [&SPRAY[..0], &SPRAY[..1], &SPRAY[..]] {
            let options: Vec<_> = shader
                .symbols
                .iter()
                .map(|s| {
                    let name = s.name.as_str();
                    (name, if features.contains(&name) { "1" } else { "0" })
                })
                .collect();
            let key = shader.key(&options).unwrap();
            let code = shader.dxbc(key).unwrap();
            println!("PODLIQUID {path} {features:?} key {key} bytes {}", code.len());
            assert!(!code.is_empty() && keys.insert(key), "{path} {features:?}");
        }
    }
}

pub(super) fn instance(program: Arc<EffectProgram>, root_word: u32) -> EffectInstance {
    let cfg = InstanceConfig {
        seed: SeedPolicy::Native { root_word },
        slot_rule: SlotRule::Native,
        native_axes: true,
        allow_reference_stubs: true,
        missile_frames: Some((51., CLASSIC_HZ)),
        ..Default::default()
    };
    EffectInstance::new(program, cfg).unwrap()
}

/// Compare live particles against the VM's enable input independently of material admission.
/// Native root 3 reproduces the pod census. Also sample the cast seed for serial 1.
#[test]
#[ignore = "reads the installed vine death program"]
fn installed_liquid_spawn_live_and_enabled() {
    let program = program();
    let plans = capture::plan(&program).unwrap();
    // Isolate the existing billboard inputs. This does not bind alpha or bypass admission for a draw.
    let readers = MASKS.map(|(layer, _)| Renderer::bind(&plans, layer, 0, layer != 13, (layer != 13).then_some(false)));
    let enables = MASKS.map(|(layer, _)| {
        let enable = plans[layer].inputs.iter().find(|i| i.renderer == 0 && i.name.is_empty() && i.semantic == 2).unwrap();
        assert_eq!(enable.native_type, 1);
        assert!(enable.slot.is_some() || enable.constant.is_some(), "unbound L{layer}/0 enable");
        enable
    });
    let mut rows = Vec::new();
    for root_word in [3, root_word_policy(DEATH, 1)] {
        let mut inst = instance(program.clone(), root_word);
        let mut counts = [[(0usize, 0usize); 60]; 3];
        for tick in 0..60 {
            inst.tick_frame(1. / 60.).unwrap();
            for (index, (layer, _)) in MASKS.into_iter().enumerate() {
                let pool = &inst.pools[layer];
                let mut enabled = 0;
                for (idx, p) in pool.particles.iter().enumerate().filter(|(_, p)| !p.is_dead()) {
                    let ext = &pool.ext[idx * pool.ext_count..(idx + 1) * pool.ext_count];
                    let words = input_words(enables[index], ext, p.source_identity).expect("live liquid enable input");
                    enabled += usize::from(words[0] != 0);
                }
                counts[index][tick] = (inst.alive(layer), enabled);
                if let Ok(cpu) = &readers[index] {
                    cpu.rows(&inst, &mut rows).unwrap();
                    assert_eq!(rows.len(), enabled, "L{layer}/0 f{tick} seed {root_word}");
                    assert!(rows.iter().all(|row| row.plane5.is_some() == (layer != 13)));
                }
            }
        }
        for ((layer, _), samples) in MASKS.into_iter().zip(counts) {
            let spawned = inst.spawned_totals[layer];
            let window = |values: [usize; 60]| {
                (values.iter().position(|&n| n > 0), values.iter().rposition(|&n| n > 0), values.into_iter().max().unwrap())
            };
            let live = window(samples.map(|s| s.0));
            let enabled = window(samples.map(|s| s.1));
            println!(
                "PODLIQUID seed {root_word} L{layer}/0 spawned {spawned} (first f0-based, last, peak) live {live:?} enabled {enabled:?}"
            );
            assert!(samples.iter().all(|&(n, e)| e <= n && n as u64 <= spawned));
            if root_word == 3 {
                assert!(spawned > 0, "L{layer}/0");
                if layer != 13 {
                    assert!(live.2 > 0, "L{layer}/0 never alive");
                }
            }
        }
    }
    // Preserve the per-layer counts above even if a subsequent binding requirement fails.
    for reader in readers {
        reader.unwrap();
    }
}

/// Check the translated interfaces and compare each packed alpha field with its live VM input.
#[test]
#[ignore = "reads the installed vine death program and translates admitted liquid shaders"]
fn installed_liquid_receiver_and_packets() {
    use d2r_shader_iridia::resource_contract::{RegisterClass as R, ResourceContractKind as K};
    let program = program();
    let plans = capture::plan(&program).unwrap();
    let game = d2r_assets::gamefiles::require();
    let mut assets = d2r_assets::source::ExtractedFolder::new(game.mirror()).unwrap();
    let quality = liquid::transparency_quality();
    let mut failures = Vec::new();
    for (layer, mask) in MASKS {
        let spray = layer != 13;
        let s = match LiquidSources::load_renderer(&mut assets, DEATH, layer, 0, LightAbi::Scene) {
            Ok(s) => s,
            Err(e) => {
                failures.push(format!("L{layer}/0 source: {e}"));
                continue;
            }
        };
        assert_eq!(s.at, (layer, 0));
        assert_eq!(s.mode, if spray { 5 } else { 3 });
        assert!(!s.size2d && s.ribbon.is_none());
        assert_eq!(s.uv, spray);
        assert!(s.textures[1].0.ends_with(mask));
        let registers: &[u32] = if spray { &[10, 11, 12, 13, 16, 18] } else { &[10, 11, 12, 13] };
        assert_eq!(s.registers, registers);
        assert_eq!(s.shaders.each_ref().map(|x| x.path.as_str()), [VS_PATH, PS_PATH]);
        println!(
            "PODLIQUID L{layer}/0 source loaded stages {:?} quality {quality} words {:?}",
            s.shaders.each_ref().map(|x| (x.offset, x.byte_count)),
            s.material
        );
        assert_eq!(s.material[24], u32::from(spray));
        assert_eq!(s.material[26], 0);
        if spray {
            let formats: Vec<_> = s
                .textures
                .iter()
                .map(|(_, t)| t.source_view_format().unwrap().dxgi_format())
                .collect();
            assert_eq!(formats, [80, 80, 77, 77, 28, 80]);
            assert_eq!(s.material[22], 0.5f32.to_bits());
            assert_eq!(&s.material[34..36], &[1f32.to_bits(), 0.002f32.to_bits()]);
        }
        let vs = s.prepared.vertex.binding_layout().unwrap();
        let bytes = if spray { STREAM_BYTES_DISSOLVE } else { STREAM_BYTES };
        assert!(vs.resources.iter().any(|r| r.register == 4
            && r.physical_binding_required
            && matches!(&r.resource, K::RawBuffer { view } if view.source_resource_bytes == bytes as u64
                && view.source_num_elements * 4 == bytes as u64)));
        let ps = s.prepared.fragment.binding_layout().unwrap();
        let physical = |class: R| {
            let mut regs: Vec<_> = ps
                .resources
                .iter()
                .filter(|r| r.class == class && r.physical_binding_required)
                .map(|r| r.register)
                .collect();
            regs.sort_unstable();
            regs
        };
        let srvs: Vec<_> = physical(R::ShaderResource)
            .into_iter()
            .filter(|r| (10..20).contains(r))
            .collect();
        assert_eq!(srvs, registers);
        let samplers: &[u32] = if spray { &[0, 1, 4, 9] } else { &[0, 1, 4] };
        assert_eq!(physical(R::Sampler), samplers);
        let cpu = Renderer::bind_source(&plans, &s).unwrap();
        if spray {
            for semantic in [115, 116] {
                let mut missing = plans.clone();
                missing[layer]
                    .inputs
                    .retain(|p| p.renderer != 0 || p.semantic != semantic);
                assert!(Renderer::bind_source(&missing, &s).is_err());
            }
        }
        let material = s.full_resolution_material_at(quality, 3).unwrap();
        let mut rows = Vec::new();
        for seed in [3, root_word_policy(DEATH, 1)] {
            let mut inst = instance(program.clone(), seed);
            let mut quads = 0;
            for _ in 0..60 {
                inst.tick_frame(1. / 60.).unwrap();
                cpu.rows(&inst, &mut rows).unwrap();
                let mut expected = Vec::new();
                if spray {
                    let pool = &inst.pools[layer];
                    for (i, p) in pool.particles.iter().enumerate().filter(|(_, p)| !p.is_dead()) {
                        let ext = &pool.ext[i * pool.ext_count..(i + 1) * pool.ext_count];
                        let read = |name: &str, semantic: u32| {
                            let input = plans[layer]
                                .inputs
                                .iter()
                                .find(|p| p.renderer == 0 && p.name == name && p.semantic == semantic)
                                .unwrap();
                            input_words(input, ext, p.source_identity).unwrap()
                        };
                        if read("", 2)[0] != 0 {
                            expected.push((
                                read("AlphaRemap.AlphaCursor", 115),
                                read("AlphaRemap.DissolveUVScaleAndOffset", 116),
                            ));
                        }
                    }
                    assert_eq!(rows.len(), expected.len());
                }
                let view = translate([0., -1., -12.]);
                if rows.is_empty() {
                    assert!(LiquidPacket::build(&rows, &ident(), &view, &ident(), &material).unwrap().is_none());
                }
                for (batch, chunk) in rows.chunks(MAX_QUADS).enumerate() {
                    let packet = LiquidPacket::build(chunk, &ident(), &view, &ident(), &material).unwrap().unwrap();
                    assert_eq!(packet.vertices.len(), chunk.len() * 4);
                    assert_eq!(packet.material[31] as usize, chunk.len());
                    assert_eq!(packet.material[30], 0);
                    if spray {
                        let stream = &packet.stream[..STREAM_BYTES_DISSOLVE];
                        for i in 0..chunk.len() {
                            let (cursor, uv) = expected[batch * MAX_QUADS + i];
                            let actual_cursor = floats::<2>(stream, packet.material[58] as usize + i * 8).unwrap();
                            let actual_uv = floats::<4>(stream, (packet.material[59] as usize + i) * 16).unwrap();
                            assert_eq!(actual_cursor.map(f32::to_bits), cursor[..2]);
                            assert_eq!(actual_uv.map(f32::to_bits), uv);
                        }
                    }
                    quads += packet.vertices.len() / 4;
                }
            }
            println!(
                "PODLIQUID seed {seed} L{layer}/0 CPU binding and quality admitted, first 60 ticks {quads} packet quads, no GPU draw tested"
            );
            assert!(!spray || quads > 0, "L{layer}/0 no spray packets for seed {seed}");
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

/// Isolate the scene.intersect stub. The no-hit arm is a diagnostic, never a cast policy.
/// Count at frame boundaries. Disappearances alone cannot distinguish self.kill from expiry.
#[test]
#[ignore = "reads the installed vine death program and translates admitted liquid shaders"]
fn installed_liquid_scene_contact() {
    use d2r_particles::pvm::funcs::{self, FnKind};

    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Sample {
        spawned: u64,
        live: usize,
        enabled: usize,
        packets: usize,
        quads: usize,
    }

    let program = program();
    let evolve = program.layers[13].evolve();
    for kind in [FnKind::SceneIntersect, FnKind::SelfKill] {
        assert!(evolve.functions.iter().any(|f| f.kind == kind), "L13 missing {kind:?}");
    }
    let plans = capture::plan(&program).unwrap();
    let game = d2r_assets::gamefiles::require();
    let mut assets = d2r_assets::source::ExtractedFolder::new(game.mirror()).unwrap();
    let quality = liquid::transparency_quality();
    let readers = MASKS.map(|(layer, mask)| {
        let s = LiquidSources::load_renderer(&mut assets, DEATH, layer, 0, LightAbi::Scene).unwrap();
        assert_eq!(s.at, (layer, 0));
        assert!(s.textures[1].0.ends_with(mask));
        assert_eq!(s.mode, if layer == 13 { 3 } else { 5 });
        let cpu = Renderer::bind_source(&plans, &s).unwrap();
        let material = s.full_resolution_material_at(quality, 3).unwrap();
        let enable = plans[layer]
            .inputs
            .iter()
            .find(|i| i.renderer == 0 && i.name.is_empty() && i.semantic == 2)
            .unwrap();
        assert_eq!(enable.native_type, 1);
        assert!(enable.slot.is_some() || enable.constant.is_some());
        (cpu, material, enable)
    });
    let view = translate([0., -1., -12.]);
    let mut rows = Vec::new();
    let mut failures = Vec::new();
    let trace = std::env::var_os("PVM_TRACE").is_some();
    let seeds = [3, root_word_policy(DEATH, 1)];
    assert_ne!(seeds[0], seeds[1]);
    for seed in seeds {
        let current = instance(program.clone(), seed);
        assert!(!current.cfg.no_scene_hit);
        let cfg = InstanceConfig {
            no_scene_hit: true,
            ..current.cfg.clone()
        };
        let diagnostic = EffectInstance::new(program.clone(), cfg).unwrap();
        let [baseline, no_hit] = [current, diagnostic].map(|mut inst| {
            let miss = inst.cfg.no_scene_hit;
            let mut samples = [[Sample::default(); 60]; 3];
            for tick in 0..60 {
                inst.tick_frame(1. / 60.).unwrap();
                for (index, (cpu, material, enable)) in readers.iter().enumerate() {
                    let layer = cpu.layer;
                    let pool = &inst.pools[layer];
                    let mut sample = Sample {
                        spawned: inst.spawned_totals[layer],
                        live: inst.alive(layer),
                        ..Default::default()
                    };
                    for (i, p) in pool.particles.iter().enumerate().filter(|(_, p)| !p.is_dead()) {
                        let ext = &pool.ext[i * pool.ext_count..(i + 1) * pool.ext_count];
                        let words = input_words(enable, ext, p.source_identity).unwrap();
                        sample.enabled += usize::from(words[0] != 0);
                    }
                    cpu.rows(&inst, &mut rows).unwrap();
                    assert_eq!(
                        rows.len(),
                        sample.enabled,
                        "seed {seed} no_hit {miss} L{layer}/0 f{tick}"
                    );
                    assert!(sample.enabled <= sample.live && sample.live as u64 <= sample.spawned);
                    let build = |chunk: &[LiquidBillboardParticle]| {
                        LiquidPacket::build(chunk, &ident(), &view, &ident(), material)
                    };
                    if rows.is_empty() {
                        assert!(build(&rows).unwrap().is_none());
                    }
                    for chunk in rows.chunks(MAX_QUADS) {
                        let packet = build(chunk)
                            .unwrap_or_else(|e| panic!("seed {seed} no_hit {miss} L{layer}/0 f{tick} packet: {e}"))
                            .expect("nonempty liquid rows");
                        assert_eq!(packet.vertices.len(), chunk.len() * 4);
                        assert_eq!(packet.material[31] as usize, chunk.len());
                        assert_eq!(packet.material[30], 0);
                        sample.packets += 1;
                        sample.quads += packet.vertices.len() / 4;
                    }
                    assert_eq!(sample.quads, sample.enabled);
                    let previous = if tick == 0 {
                        Sample::default()
                    } else {
                        samples[index][tick - 1]
                    };
                    let born = sample.spawned - previous.spawned;
                    let lost = (previous.live as u64 + born).checked_sub(sample.live as u64).unwrap();
                    samples[index][tick] = sample;
                    if layer == 13 {
                        println!(
                            "PODCONTACT seed {seed} no_hit {miss} L13/0 f{tick} born {born} lost {lost} {sample:?}"
                        );
                        if trace {
                            // Include dead slots so same-frame losses can be joined to the VM call trace.
                            let ids: Vec<_> = pool.particles.iter().map(|p| p.self_id).filter(|&id| id != 0).collect();
                            println!("PODTRACE seed {seed} no_hit {miss} f{tick} ids {ids:?}");
                        }
                    }
                }
            }
            if trace {
                funcs::flush_trace();
            }
            for ((layer, _), frames) in MASKS.into_iter().zip(&samples) {
                let spawned = frames.last().unwrap().spawned;
                let peak = frames.iter().map(|s| s.live).max().unwrap();
                let enabled = frames.iter().map(|s| s.enabled).max().unwrap();
                let packets: usize = frames.iter().map(|s| s.packets).sum();
                let quads: usize = frames.iter().map(|s| s.quads).sum();
                println!(
                    "PODCONTACT seed {seed} no_hit {miss} L{layer}/0 spawned {spawned} peak_live {peak} \
                     peak_enabled {enabled} packets {packets} quads {quads}"
                );
                let expect_quads = layer != 13 || miss;
                if spawned == 0 || (peak > 0) != expect_quads || (quads > 0) != expect_quads {
                    failures.push(format!(
                        "seed {seed} no_hit {miss} L{layer}/0 spawned {spawned} peak {peak} quads {quads}"
                    ));
                }
            }
            samples
        });
        for (index, (layer, _)) in MASKS.into_iter().enumerate() {
            for (tick, (a, b)) in baseline[index].iter().zip(&no_hit[index]).enumerate() {
                if a.spawned != b.spawned || (layer != 13 && a != b) {
                    failures.push(format!(
                        "seed {seed} L{layer}/0 first mismatch f{tick} current {a:?} no_hit {b:?}"
                    ));
                    break;
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Existing billboard requests and the UV + dissolve layout at full capacity.
#[test]
fn billboard_and_ribbon_stream_controls() {
    let rows: Vec<_> = (0..MAX_QUADS)
        .map(|i| {
            let mut p = particle(i);
            p.mask_distort = std::array::from_fn(|j| (32 * i + 19 + j) as f32);
            p.plane5 = Some(Plane5Liquid {
                axis1: [0., 0., 1.],
                rotation: 0.,
                half_extents: [p.size; 2],
                dissolve: None,
            });
            p
        })
        .collect();
    let view = translate([0., -1., -12.]);
    for mode in [2, 3, 5] {
        let pack = |uv| LiquidPacket::pack_mode(&rows, &ident(), &view, &ident(), [0; 74], mode, uv).unwrap().unwrap();
        let base = pack(false);
        let uv = pack(true);
        assert_eq!(&base.stream[..STREAM_BYTES], &uv.stream[..STREAM_BYTES]);
        assert_eq!([base.material[41], base.material[57]], [0; 2]);
        assert_eq!([uv.material[41], uv.material[57]], [288, 5632]);
        assert_eq!([uv.material[58], uv.material[59]], [0; 2]);
        assert_eq!(uv.vertices.len(), 4 * MAX_QUADS);
        for (i, p) in rows.iter().enumerate() {
            let xyzw = floats::<4>(&uv.stream[..STREAM_BYTES_UV], (uv.material[41] as usize + i) * 16).unwrap();
            let intensity = floats::<1>(&uv.stream[..STREAM_BYTES_UV], uv.material[57] as usize + i * 4).unwrap();
            assert_eq!(xyzw, p.mask_distort[..4]);
            assert_eq!(intensity, [p.mask_distort[4]]);
        }
    }
    let mut words = [0; MATERIAL_BYTES / 4];
    let mut stream = [0; 116 * MAX_QUADS];
    for (i, p) in rows.iter().enumerate() {
        let extra = ribbon::NodeFields {
            uv: true,
            alpha_remap: true,
            alpha_cursor: [i as f32, 0.5],
            dissolve_uv: [1., 2., 3., i as f32 + 4.],
            ..Default::default()
        };
        put_entry(&mut words, &mut stream, i, p, Some(&extra));
    }
    assert_eq!([words[41], words[57], words[58], words[59], words[51]], [288, 5632, 5888, 400, 0]);
    let mut rows = rows;
    let mut material = [0; MATERIAL_BYTES / 4];
    material[24] = 1;
    let pack = |rows: &[LiquidBillboardParticle], mode, uv| {
        LiquidPacket::pack_mode(rows, &ident(), &view, &ident(), material, mode, uv)
    };
    assert!(pack(&rows, 5, true).is_err());
    for (i, row) in rows.iter_mut().enumerate() {
        row.plane5.as_mut().unwrap().dissolve = Some(Dissolve {
            cursor: [i as f32, 0.5],
            uv: [1., 2., 3., i as f32 + 4.],
        });
    }
    assert!(pack(&rows, 5, false).is_err());
    assert!(pack(&rows, 3, true).is_err());
    let plane = pack(&rows, 5, true).unwrap().unwrap();
    assert_eq!(plane.material[30], 0);
    assert_eq!(&plane.material[41..60], &words[41..60]);
    assert_eq!(&plane.stream[..STREAM_BYTES_DISSOLVE], stream.as_slice());
    for i in [0, 1, MAX_QUADS - 1] {
        assert_eq!(floats::<2>(&stream, words[58] as usize + i * 8).unwrap(), [i as f32, 0.5]);
        assert_eq!(floats::<4>(&stream, (words[59] as usize + i) * 16).unwrap(), [1., 2., 3., i as f32 + 4.]);
    }
}
