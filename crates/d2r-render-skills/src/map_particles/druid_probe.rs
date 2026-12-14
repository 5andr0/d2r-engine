//! druid-skills2 census (CL1.skill-222/226/231/236/241/246/250, 223/228): renderer list and live draw counts of the
//! installed Druid programs bound with the connected cast options, plus the clip events of the Druid summon units.
//! CPU only, installed game files (`D2R_GAME_FILES`); prints, asserts only that the programs exist.
use crate::prepared::packaging::direct::{DirectSession, bind_direct_effect};
use crate::prepared::packaging::{PackOptions, EffectSpec};
use d2r_particles::pvm::{EffectInstance, InstanceConfig};
use std::collections::BTreeMap;
use std::path::PathBuf;

const KEYS: [&str; 18] = [
    "hurricane", "expansion_pod", "expansion_vine", "vine_beast", "spiritofbarbs", "oaksage", "oak_sage", "wolverine",
    "druidmorph", "skill1_objectfx", "lightflash", "solar", "creeper", "carrion", "cycleoflife", "plaguepoppy",
    "vinecreature", "spirit_",
];

fn words(b: &[u8]) -> String {
    b.chunks_exact(4)
        .take(8)
        .map(|c| {
            let v = u32::from_le_bytes(c.try_into().unwrap());
            let f = f32::from_bits(v);
            if f.is_finite() && f.abs() > 1e-6 && f.abs() < 1e7 { format!("{f}") } else { format!("{v:#x}") }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn census(session: &DirectSession, src: &str) {
    let game = d2r_assets::gamefiles::require();
    println!("=== PROGRAM {src}");
    let bytes = match game.read(src) {
        Ok(b) => b,
        Err(e) => return println!("  READ FAILED {e}"),
    };
    let program = match d2r_particles::pvm::EffectProgram::bind(&bytes) {
        Ok(p) => p,
        Err(e) => return println!("  PVM BIND FAILED {e:?}"),
    };
    let model = program.model();
    for (li, lp) in program.layers.iter().enumerate() {
        let Some(cache) = model.objects.iter().find(|o| o.uid_is(&lp.source_uid)) else {
            println!("  layer {li}: no source object");
            continue;
        };
        for (ri, rid) in cache.links("Renderers").into_iter().enumerate() {
            let Some(r) = model.object(rid) else { continue };
            println!("  layer {li} renderer {ri} [{}] {}", r.kind, r.string("FeatureSetPath"));
            for pid in r.links("Properties") {
                let Some(o) = model.object(pid) else { continue };
                let s = o.string("PropertyValueStr");
                let n = o.bytes("PropertyValueNumeric");
                println!("    {} = [{}] {:?}", o.string("PropertyName"), words(n), s);
            }
        }
    }
    let liquid = super::liquid::on();
    let opt = PackOptions {
        soft_all_records: true,
        painted_meshes: true,
        axial_quads: true,
        default_mesh_adapter: true,
        soft_billboards: super::castapi::druid::soft_billboard_on(),
        omit_liquid: liquid || crate::classfx::corpse_explosion::omit_liquid74(src),
        liquid_receiver: liquid,
        omit_standard_mesh: super::standard_body::routed(src),
        ..Default::default()
    };
    println!("  options: omit_standard_mesh {} omit_liquid {} liquid_receiver {}", opt.omit_standard_mesh, opt.omit_liquid, liquid);
    let spec = EffectSpec {
        key: "druidprobe".into(),
        source: src.into(),
        frames: 1,
        sim: InstanceConfig { allow_reference_stubs: true, ..Default::default() },
        soft_ps: true,
        atlas_screen_aligned: false,
        lit: false,
        withhold_capsule_quads: false,
    };
    let eff = match bind_direct_effect(session, &spec, &opt) {
        Ok(e) => e,
        Err(e) => return println!("  DIRECT BIND FAILED {e}"),
    };
    let templates = eff.direct_pvm.as_ref().map(|d| d.templates.len()).unwrap_or(0);
    println!("  bound: {} records, {templates} templates, duration {}", eff.records.len(), eff.duration);
    if let Some(d) = eff.direct_pvm.as_ref() {
        for (i, (r, t)) in eff.records.iter().zip(d.templates.iter()).enumerate() {
            println!(
                "    record {i}: part {} additive {} vs {} ps {} part_name {:?} verts {} beta_default_mesh {} tex {:?}",
                r.part, r.additive, r.vs.2, r.ps.2, t.part_name, t.vertex_count, t.beta_default_mesh,
                eff.textures.get(i).map(|v| v.iter().map(|p| p.display().to_string()).collect::<Vec<_>>()).unwrap_or_default()
            );
        }
    }
    let native = match super::native_particles::NativeEffect::load(&PathBuf::new(), eff.clone()) {
        Ok(n) => n,
        Err(e) => return println!("  NATIVE LOAD FAILED {e}"),
    };
    println!("  standard bodies: {}", native.standard_bodies.is_some());
    let mut inst = match EffectInstance::new(native.program.clone(), InstanceConfig { native_axes: true, allow_reference_stubs: true, ..Default::default() }) {
        Ok(i) => i,
        Err(e) => return println!("  INSTANCE FAILED {e:?}"),
    };
    let mut max = (0usize, 0usize);
    for f in 0..150 {
        let t = f as f32 / 60.0;
        inst.set_owner_velocity([3.0, 0.0, 0.0]);
        inst.set_owner_pose([3.0 * t, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]);
        if let Err(e) = inst.tick_frame(1.0 / 60.0) {
            println!("  TICK FAILED frame {f}: {e:?}");
            break;
        }
        let frames = match native.frames_indexed(&inst) {
            Ok(fr) => fr,
            Err(e) => {
                println!("  FRAMES FAILED frame {f}: {e}");
                break;
            }
        };
        let visible = frames.iter().filter(|(_, fr)| fr.sample[304..308] != [0; 4]).count();
        let mut per: BTreeMap<usize, usize> = BTreeMap::new();
        for (r, fr) in &frames {
            if fr.sample[304..308] != [0; 4] {
                *per.entry(*r).or_default() += 1;
            }
        }
        max = (max.0.max(frames.len()), max.1.max(visible));
        if f % 15 == 0 || f == 149 {
            let live: Vec<usize> = inst.pools.iter().map(|p| p.particles.iter().filter(|x| !x.is_dead()).count()).collect();
            println!("  f{f:03}: live per layer {live:?}, draws {} visible {visible} per record {per:?}", frames.len());
        }
    }
    println!("  max draws {} visible {}", max.0, max.1);
}

fn tsv(text: &[u8]) -> Vec<BTreeMap<String, String>> {
    let text = String::from_utf8_lossy(text);
    let mut lines = text.lines();
    let head: Vec<String> = lines.next().unwrap_or("").split('\t').map(str::to_owned).collect();
    lines.map(|l| head.iter().cloned().zip(l.split('\t').map(str::to_owned)).collect()).collect()
}

/// Every clip event of a Druid summon's HD unit (type, time, parameters), and the models its entity names.
fn unit_events(skill: u32) {
    let game = d2r_assets::gamefiles::require();
    let skills = tsv(&game.read("data/global/excel/skills.txt").unwrap());
    let monstats = tsv(&game.read("data/global/excel/monstats.txt").unwrap());
    let Some(s) = skills.iter().find(|r| r.get("*Id").is_some_and(|v| v.trim() == skill.to_string())) else {
        return println!("=== UNIT skill {skill}: no skills.txt row");
    };
    let summon = s.get("summon").map(|v| v.trim().to_owned()).unwrap_or_default();
    let Some(m) = monstats.iter().find(|r| r.get("Id").is_some_and(|v| v.trim() == summon)) else {
        return println!("=== UNIT skill {skill}: summon {summon:?} not in monstats.txt");
    };
    let base = m.get("BaseId").map(|v| v.trim().to_owned()).unwrap_or_default();
    println!("=== UNIT skill {skill} summon {summon} base {base} summode {:?} pSrvDoFunc {:?} srvdofunc {:?}",
        s.get("summode"), s.get("pSrvDoFunc"), s.get("srvdofunc"));
    let entity = format!("data/hd/character/enemy/{base}.json");
    match game.read(&entity) {
        Ok(b) => {
            let text = String::from_utf8_lossy(&b);
            let mut names: Vec<&str> = text.split('"').filter(|p| p.ends_with(".model") || p.ends_with(".particles")).collect();
            names.dedup();
            println!("  entity {entity}: {names:?}");
            for part in text.split("\"name\"").skip(1).take(40) {
                println!("    entity name{}", part.chars().take(160).collect::<String>().replace('\n', " "));
            }
        }
        Err(e) => println!("  entity {entity}: {e}"),
    }
    let tl = format!("data/hd/character/enemy/{base}/animation/combined.timelines");
    let Ok(b) = game.read(&tl) else { return println!("  no {tl}") };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b) else { return println!("  {tl}: not json") };
    let Some(clips) = v["timelines"].as_object() else { return println!("  {tl}: no timelines") };
    for (clip, c) in clips {
        let events = c["animationEvents"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        println!("  clip {clip} duration {} events {}", c["duration"], events.len());
        for e in events {
            let mut text = e.to_string();
            text.truncate(600);
            println!("    {text}");
        }
    }
}

/// Hurricane debris gate: the layer programs' events, routes and externals, then live counts under host variants
/// (stationary, moving, stopped at 0.5 s, reference stubs on).
fn gate(src: &str) {
    let game = d2r_assets::gamefiles::require();
    println!("=== GATE {src}");
    let program = std::sync::Arc::new(d2r_particles::pvm::EffectProgram::bind(&game.read(src).unwrap()).unwrap());
    println!("  routes {:?}", program.routes.iter().map(|r| (r.channel.clone(), r.target, r.global_event)).collect::<Vec<_>>());
    println!("  reference_stubs {:?} unresolved {:?} host {:?}", program.reference_stubs, program.unresolved_functions, program.probe_host_functions);
    for (li, l) in program.layers.iter().enumerate() {
        let mut ext: Vec<String> = l.scopes().iter().flat_map(|s| s.externals.iter().map(|b| format!("{}:{}", b.name, b.native_type))).collect();
        ext.sort();
        ext.dedup();
        println!("  layer {li} id {} renderers {} kicked {:?} event_externals {:?} root_event {} defaults {:?}",
            l.id, l.renderers.len(), l.kicked_events.iter().map(|k| k.channel.clone()).collect::<Vec<_>>(), l.event_externals, l.root_event.len(),
            l.attribute_defaults.iter().map(|(n, w)| format!("{n}={:?}", w.map(f32::from_bits))).collect::<Vec<_>>());
        println!("    externals {ext:?}");
        for sm in &l.samplers {
            let kind = match &sm.kind {
                d2r_particles::pvm::bind::SamplerKind::EventStream(t) => format!("EventStream times {t:?}"),
                d2r_particles::pvm::bind::SamplerKind::Curve(_) => "Curve".into(),
                d2r_particles::pvm::bind::SamplerKind::Shape(_) => "Shape".into(),
                d2r_particles::pvm::bind::SamplerKind::Turbulence(_) => "Turbulence".into(),
                d2r_particles::pvm::bind::SamplerKind::None => "None".into(),
                d2r_particles::pvm::bind::SamplerKind::Unsupported(u) => format!("Unsupported {u}"),
            };
            println!("    sampler {} {kind}", sm.name);
        }
        for (si, sc) in l.scopes().iter().enumerate() {
            let f: Vec<String> = sc.functions.iter().map(|f| f.symbol.clone()).collect();
            if !f.is_empty() {
                println!("    scope {si} functions {f:?}");
            }
        }
    }
    let plans = d2r_particles::pvm::capture::plan(&program).ok();
    // druid-skills3: the missile clock (missiles.txt Range at 25 Hz; it also publishes `__a_MissileRange` = Range/25)
    // and the scene.intersect stub (default: a hit at distance 0; no_scene_hit: +inf), each against the bare run.
    let range = range_frames(src);
    type Variant = (&'static str, bool, Option<u32>, bool, Option<(f32, f32)>, bool);
    let variants: [Variant; 6] = [
        ("stationary", false, None, false, None, false),
        ("moving", true, None, false, None, false),
        ("stubs+stop@30", true, Some(30), true, None, false),
        ("missile", true, None, true, Some((range, 25.0)), false),
        ("missile+no_scene_hit", true, None, true, Some((range, 25.0)), true),
        ("missile+stationary", false, None, true, Some((range, 25.0)), false),
    ];
    for (name, moving, stop_at, stubs, missile, no_hit) in variants {
        let cfg = InstanceConfig { native_axes: true, allow_reference_stubs: stubs, missile_frames: missile, no_scene_hit: no_hit, ..Default::default() };
        let mut inst = match EffectInstance::new(program.clone(), cfg) {
            Ok(i) => i,
            Err(e) => {
                println!("  {name}: INSTANCE FAILED {e:?}");
                continue;
            }
        };
        let mut line = Vec::new();
        let mut peak = vec![0usize; inst.pools.len()];
        for f in 0..180 {
            let t = f as f32 / 60.0;
            if moving {
                inst.set_owner_velocity([6.0, 0.0, 0.0]);
                inst.set_owner_pose([6.0 * t, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]);
            }
            if stop_at == Some(f) {
                inst.stop_effect();
            }
            if let Err(e) = inst.tick_frame(1.0 / 60.0) {
                line.push(format!("tick error {e:?}"));
                break;
            }
            let live: Vec<usize> = inst.pools.iter().map(|p| p.particles.iter().filter(|x| !x.is_dead()).count()).collect();
            for (k, n) in live.iter().enumerate() {
                peak[k] = peak[k].max(*n);
            }
            if f < 6 || f % 20 == 0 || f == 179 {
                line.push(format!("f{f}:{live:?}"));
            }
            if f < 3 && name == "missile" {
                if let Some(pl) = plans.as_ref() {
                    let mut j = inst.frame_json(pl, f as u64, 2);
                    j.truncate(40000);
                    println!("  frame_json missile f{f}: {j}");
                }
            }
        }
        println!("  {name} (missile {missile:?} no_scene_hit {no_hit}): peak per layer {peak:?}");
        println!("    spawned totals per layer {:?}", inst.spawned_totals);
        println!("    {}", line.join(" "));
    }
}

/// druid-skills3 (user verdict: the shift's fire effect is missing): vfx_druidmorph per-layer live particles when
/// isRunning ends at the cast clip (12 frames at 60 Hz = 0.2 s), at the wolf_into clock (25 = 0.417 s), at the
/// wolf_undo clock (50 = 0.833 s), or never; stationary owner, 4 s.
#[test]
#[ignore = "druid-skills3 census: druidmorph layers against the isRunning window"]
fn druid_morph_gate() {
    let game = d2r_assets::gamefiles::require();
    let src = "data/hd/vfx/particles/overlays/common/wolf_into/vfx_druidmorph.particles";
    gate(src);
    let program = std::sync::Arc::new(d2r_particles::pvm::EffectProgram::bind(&game.read(src).unwrap()).unwrap());
    for stop in [Some(12u32), Some(25), Some(50), None] {
        let mut inst = EffectInstance::new(program.clone(), InstanceConfig { native_axes: true, ..Default::default() }).unwrap();
        let mut peak = vec![0usize; inst.pools.len()];
        let mut first: Vec<Option<u32>> = vec![None; inst.pools.len()];
        let mut last: Vec<Option<u32>> = vec![None; inst.pools.len()];
        for f in 0..240u32 {
            if stop == Some(f) {
                inst.stop_effect();
            }
            if let Err(e) = inst.tick_frame(1.0 / 60.0) {
                println!("  MORPH stop {stop:?}: tick error {e:?}");
                break;
            }
            for (k, p) in inst.pools.iter().enumerate() {
                let n = p.particles.iter().filter(|x| !x.is_dead()).count();
                peak[k] = peak[k].max(n);
                if n > 0 {
                    first[k].get_or_insert(f);
                    last[k] = Some(f);
                }
            }
        }
        println!("  MORPH stop {stop:?}: peak {peak:?}");
        println!("    first live frame {first:?}");
        println!("    last live frame {last:?}");
    }
}

/// missiles.txt Range of the missile whose program is `src` (Hurricane debris / Tornado), else 20.
fn range_frames(src: &str) -> f32 {
    let game = d2r_assets::gamefiles::require();
    let rows = tsv(&game.read("data/global/excel/missiles.txt").unwrap());
    let key = if src.contains("tornado") { "tornado" } else if src.contains("swoosh") { "hurricaneswoosh" } else if src.contains("rock") { "hurricanerock" } else { "hurricanetree" };
    let r = rows.iter().find(|r| r.get("Missile").is_some_and(|m| m == key)).and_then(|r| r.get("Range")?.trim().parse::<f32>().ok()).unwrap_or(20.0);
    println!("  missiles.txt {key} Range {r} -> __a_MissileRange {}", r / 25.0);
    r
}

/// druid-skills3: the installed programs that bind `__a_MissileRange` (the blast radius of its publication).
#[test]
#[ignore = "druid-skills3 census: installed programs binding __a_MissileRange"]
fn druid_missile_range_census() {
    let game = d2r_assets::gamefiles::require();
    let mut hits = Vec::new();
    let mut total = 0;
    for p in game.paths().filter(|p| p.ends_with(".particles")).map(str::to_owned).collect::<Vec<_>>() {
        let Ok(b) = game.read(&p) else { continue };
        let Ok(prog) = d2r_particles::pvm::EffectProgram::bind(&b) else { continue };
        total += 1;
        let layers: Vec<usize> = prog.layers.iter().enumerate().filter(|(_, l)| l.binding("__a_MissileRange").is_some()).map(|(i, _)| i).collect();
        if !layers.is_empty() {
            hits.push(format!("{p} layers {layers:?}"));
        }
    }
    println!("MISSILE RANGE CENSUS: {} of {total} bound programs bind __a_MissileRange", hits.len());
    for h in &hits {
        println!("  {h}");
    }
    assert!(hits.iter().any(|h| h.contains("hurricane")));
}

/// druid-skills3 (CL1.skill-226/236/246): the spirit unit models (mesh name, render layer, skinned / rigid bone,
/// vertex count, bounds) and the object effect bound with and without its VFXshell context.
#[test]
#[ignore = "druid-skills3 census: spirit VFXshell context and objecfx bind"]
fn druid_spirit_objfx_census() {
    let game = d2r_assets::gamefiles::require();
    for m in [
        "data/hd/character/enemy/spiritofbarbs/VFXshell.model",
        "data/hd/character/enemy/spiritofbarbs/vfxshell_lod0.model",
        "data/hd/character/enemy/spiritofbarbs/spiritofbarbs.model",
        "data/hd/character/enemy/spiritofbarbs/spiritofbarbs_lod0.model",
    ] {
        let Ok(b) = game.read(m) else {
            println!("=== MODEL {m}: not installed");
            continue;
        };
        let model = d2r_assets::model::read_model(&mut d2r_assets::gr2::Reader::new(&b).unwrap()).unwrap();
        println!("=== MODEL {m}: {} meshes", model.meshes.len());
        for mesh in &model.meshes {
            let mut lo = [f32::MAX; 3];
            let mut hi = [f32::MIN; 3];
            for v in &mesh.vertices {
                for c in 0..3 {
                    lo[c] = lo[c].min(v.position[c]);
                    hi[c] = hi[c].max(v.position[c]);
                }
            }
            println!("  mesh {} layer {:#x} skinned {} rigid_bone {:?} vertices {} indices {} vertex_scale {} bounds {lo:?}..{hi:?} bones {:?}",
                mesh.name, mesh.render_layer, mesh.skinned, mesh.rigid_bone, mesh.vertices.len(), mesh.indices.len(), mesh.vertex_scale,
                mesh.bone_names.iter().take(12).collect::<Vec<_>>());
        }
    }
    let src = "data/hd/vfx/particles/character/enemy/spiritofbarbs/vfx_spiritofbarbs_objecfx.particles";
    let session = DirectSession::new(&PathBuf::new()).unwrap();
    for (context, over) in [(None, false), (Some("data/hd/character/enemy/spiritofbarbs/VFXshell.model"), false), (Some("data/hd/character/enemy/spiritofbarbs/VFXshell.model"), true)] {
        let spec = EffectSpec {
            key: "druidprobe-objfx".into(),
            source: src.into(),
            frames: 1,
            sim: InstanceConfig { native_axes: true, allow_reference_stubs: true, ..Default::default() },
            soft_ps: true,
            atlas_screen_aligned: false,
            lit: true,
            withhold_capsule_quads: false,
        };
        let opt = PackOptions { axial_quads: true, painted_meshes: true, soft_all_records: true, default_mesh_adapter: true, ribbon_slots_power_of_two: true, variant_seeds: 1, context_mesh_override: over, ..Default::default() };
        match crate::prepared::packaging::direct::bind_direct_effect_in(&session, &spec, &opt, context, "druidprobe") {
            Ok(e) => {
                let verts: Vec<usize> = e.geometry.iter().map(|(vb, _)| vb.len() / 76).collect();
                println!("=== OBJFX context {context:?} override {over}: {} records, geometry vertices {verts:?}, duration {}", e.records.len(), e.duration);
            }
            Err(e) => println!("=== OBJFX context {context:?} override {over}: BIND FAILED {}", e.0),
        }
    }
}

#[test]
#[ignore = "druid-skills2 census: Hurricane debris emission gate"]
fn druid_hurricane_gate() {
    for p in [
        "data/hd/vfx/particles/missiles/expansion_hurricane_tree/vfx_hurricane_tree.particles",
        "data/hd/vfx/particles/missiles/expansion_hurricane_rocks/vfx_hurricane_rock.particles",
        "data/hd/vfx/particles/missiles/expansion_hurricane_swoosh/vfx_hurricane_swoosh.particles",
        "data/hd/vfx/particles/missiles/expansion_tornado/vfx_druid_tornado.particles",
    ] {
        gate(p);
    }
}

#[test]
#[ignore = "druid-skills2 census: reads installed Druid programs and unit timelines"]
fn druid_programs_census() {
    let game = d2r_assets::gamefiles::require();
    let mut found: Vec<String> = game
        .paths()
        .filter(|p| p.ends_with(".particles") && KEYS.iter().any(|k| p.contains(k)))
        .map(str::to_owned)
        .collect();
    found.sort();
    println!("DRUID PROGRAMS {}:", found.len());
    for p in &found {
        println!("  {p}");
    }
    assert!(found.iter().any(|p| p.contains("hurricane")), "no hurricane program installed");
    for skill in [222, 226, 231, 236, 241, 246] {
        unit_events(skill);
    }
    let session = DirectSession::new(&PathBuf::new()).unwrap();
    for p in found.iter().take(80) {
        census(&session, p);
    }
}

/// druid-skills3: the spirit object-effect row of `ACTOR_AMBIENT_FX` is the installed spiritofbarbs.json entity
/// (the one object-effect entity: name, program, context model), and the three spirit summons use that definition.
#[test]
fn spirit_objfx_row_from_the_installed_entity() {
    let game = d2r_assets::gamefiles::require();
    let row = crate::map_cows::ACTOR_AMBIENT_FX.iter().find(|r| r.key == "1300spiritobjfx").expect("spirit row");
    let bytes = game.read(row.entity_path).unwrap();
    let def: serde_json::Value = serde_json::from_slice(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes)).unwrap();
    let found = crate::map_cows::objfx_entities(&def);
    println!("spirit object-effect entities {found:?}");
    assert_eq!(found, vec![(row.part_entity.to_owned(), row.program.to_owned(), row.context_model.map(str::to_owned))]);
    assert!(game.read(row.program).is_ok(), "{}", row.program);
    let lod0 = format!("{}_lod0.model", row.context_model.unwrap().trim_end_matches(".model"));
    assert!(game.read(row.context_model.unwrap()).is_ok() || game.read(&lod0).is_ok(), "context model not installed");
    let monstats = tsv(&game.read("data/global/excel/monstats.txt").unwrap());
    for id in ["oaksage", "heartofwolverine", "spiritofbarbs"] {
        let m = monstats.iter().find(|r| r.get("Id").is_some_and(|v| v.trim() == id)).unwrap();
        let base = m.get("BaseId").map(|v| v.trim().to_owned()).unwrap_or_default();
        println!("summon {id} base {base}");
        assert_eq!(crate::map_cows::actor_ambient_specs(&format!("data/hd/character/enemy/{base}.json")).len(), 1, "{id} -> {base}");
    }
}

/// druid-skills3 (user verdict on 241: "mud shows instantly and not smooth"): vine_beast_lod0.model mesh bindings
/// (skinned / rigid bone / unbound), the skeleton, the bounds of each mesh in bind pose and posed by each pod clip, and
/// the live particle poses (position, scale) of the neutral pod over its first 2 s.
#[test]
#[ignore = "druid-skills3 census: vine pod model bindings and posed bounds"]
fn druid_vine_pod_pose_census() {
    use d2r_map::generation::object_pose::bundle_path;
    let game = d2r_assets::gamefiles::require();
    let dir = "data/hd/vfx/meshes/missiles/vine_beast";
    let mp = format!("{dir}/vine_beast_lod0.model");
    let mb = game.read(&mp).unwrap();
    let model = d2r_assets::model::read_model(&mut d2r_assets::gr2::Reader::new(&mb).unwrap()).unwrap();
    let sb = game.read(&format!("{dir}/skeleton/vine_beast.skeleton")).unwrap();
    let sk = d2r_assets::skeleton::read_skeleton(&mut d2r_assets::gr2::Reader::new(&sb).unwrap()).unwrap();
    for (i, b) in sk.bones.iter().enumerate() {
        println!("VINE bone {i} {} parent {} local t {:?} s {:?}", b.name, b.parent, b.local.translation, b.local.scale);
    }
    let bounds = |pts: &mut dyn Iterator<Item = [f32; 3]>| {
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in pts {
            for c in 0..3 { lo[c] = lo[c].min(p[c]); hi[c] = hi[c].max(p[c]); }
        }
        (lo, hi)
    };
    for m in &model.meshes {
        let groups: Vec<String> = m.groups.iter().map(|g| format!("{:?} {:?}", g.technique, g.texture_maps)).collect();
        println!("VINE mesh {} skinned {} rigid {:?} bones {:?} verts {} scale {} layer {:#x} groups {groups:?}",
            m.name, m.skinned, m.rigid_bone, m.bone_names, m.vertices.len(), m.vertex_scale, m.render_layer);
        println!("  bind bounds {:?}", bounds(&mut m.vertices.iter().map(|v| v.position)));
        let mut wsum = std::collections::BTreeMap::<String, usize>::new();
        for v in &m.vertices {
            for c in 0..4 {
                if v.weights[c] > 0.0 {
                    *wsum.entry(m.bone_names.get(v.joints[c] as usize).cloned().unwrap_or(format!("#{}", v.joints[c]))).or_default() += 1;
                }
            }
        }
        println!("  weighted joints {wsum:?}");
    }
    let point = |m: &[f32; 16], p: [f32; 3]| [
        p[0] * m[0] + p[1] * m[4] + p[2] * m[8] + m[12],
        p[0] * m[1] + p[1] * m[5] + p[2] * m[9] + m[13],
        p[0] * m[2] + p[1] * m[6] + p[2] * m[10] + m[14],
    ];
    for clip_name in ["vine_beast_neutral", "vine_beast_neutralfade", "vine_beast_walk1", "vine_beast_walk1_fade", "vine_beast_death"] {
        let file = format!("{dir}/animation/{clip_name}.animation");
        let Ok(bundle) = game.read(&bundle_path(&file)) else { println!("VINE clip {clip_name}: bundle missing"); continue };
        let clip = match d2r_animation::decode::read_animation(&mut d2r_assets::gr2::Reader::new(&bundle).unwrap(), clip_name) {
            Ok(c) => c,
            Err(e) => { println!("VINE clip {clip_name}: {e}"); continue }
        };
        println!("VINE clip {clip_name} duration {}", clip.duration);
        let steps = 8;
        for k in 0..=steps {
            let t = clip.duration * k as f32 / steps as f32;
            let pose = d2r_animation::pose_original(&sk, &clip, t).unwrap();
            let mut line = vec![];
            for m in &model.meshes {
                let posed: Vec<[f32; 3]> = if m.skinned {
                    let pal = d2r_assets::actor::bone_palette(m, &sk).unwrap();
                    m.vertices.iter().map(|v| {
                        let mut acc = [0f32; 3];
                        for c in 0..4 {
                            if v.weights[c] == 0.0 { continue }
                            let q = point(&pose.skin[pal[v.joints[c] as usize] as usize], v.position);
                            for d in 0..3 { acc[d] += q[d] * v.weights[c]; }
                        }
                        acc
                    }).collect()
                } else if let Some(bi) = m.rigid_bone.as_deref().and_then(|b| sk.bones.iter().position(|s| s.name == b)) {
                    m.vertices.iter().map(|v| point(&pose.skin[bi], v.position)).collect()
                } else {
                    m.vertices.iter().map(|v| v.position).collect()
                };
                let (lo, hi) = bounds(&mut posed.into_iter());
                line.push(format!("{} [{:.2} {:.2} {:.2}]..[{:.2} {:.2} {:.2}]", m.name, lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]));
            }
            println!("  t {t:.3}: {}", line.join(" | "));
        }
    }
    // the live particle poses of the neutral pod (stationary emitter)
    let src = "data/hd/vfx/particles/missiles/expansion_pod_neutral_1/vfx_vine_beast_neutral1.particles";
    let program = std::sync::Arc::new(d2r_particles::pvm::EffectProgram::bind(&game.read(src).unwrap()).unwrap());
    let bodies = super::standard_body::Bodies::find(&program, |_, _| false, |p| game.read(p).is_ok()).unwrap().unwrap();
    let mut inst = EffectInstance::new(program.clone(), InstanceConfig { native_axes: true, allow_reference_stubs: true, ..Default::default() }).unwrap();
    for f in 0..150u32 {
        inst.tick_frame(1.0 / 60.0).unwrap();
        if f % 6 == 0 {
            let poses: Vec<String> = bodies.poses(&inst).iter()
                .map(|(k, p)| format!("{} pos {:?} scale {:?} rot {:?}", k.rsplit('@').next().unwrap_or(""), p.pos, p.scale, p.rot)).collect();
            println!("  POD f{f:03}: {poses:?}");
        }
    }
}

/// druid-skills4 (241/222/231): the pod programs. Per program: every renderer's feature set and properties; then the
/// live particles per layer over 10 s (missile clock Range at 25 Hz, reference stubs allowed) and the Standard body
/// poses (position, scale, orientation, pose variant). Per vine_beast_lod0 DirtShape part (vertices grouped by the
/// dominant joint: neutral, walk_01, walk_02 dirt), the posed bounds of each pod clip.
#[test]
#[ignore = "druid-skills4 census: vine pod parts per clip, pod renderer properties and pod lifetimes"]
fn druid_vine_pod_census() {
    use d2r_map::generation::object_pose::bundle_path;
    use d2r_particles::pvm::{SeedPolicy, SlotRule};
    let game = d2r_assets::gamefiles::require();
    let dir = "data/hd/vfx/meshes/missiles/vine_beast";
    let mb = game.read(&format!("{dir}/vine_beast_lod0.model")).unwrap();
    let model = d2r_assets::model::read_model(&mut d2r_assets::gr2::Reader::new(&mb).unwrap()).unwrap();
    let sb = game.read(&format!("{dir}/skeleton/vine_beast.skeleton")).unwrap();
    let sk = d2r_assets::skeleton::read_skeleton(&mut d2r_assets::gr2::Reader::new(&sb).unwrap()).unwrap();
    let point = |m: &[f32; 16], p: [f32; 3]| [
        p[0] * m[0] + p[1] * m[4] + p[2] * m[8] + m[12],
        p[0] * m[1] + p[1] * m[5] + p[2] * m[9] + m[13],
        p[0] * m[2] + p[1] * m[6] + p[2] * m[10] + m[14],
    ];
    let part = |name: &str| -> &'static str {
        let n = name.to_ascii_lowercase();
        if n.contains("dirt_neutral") { "neutral" } else if n.contains("walk_01") { "walk01" } else if n.contains("walk_02") { "walk02" } else if n.starts_with("dirt") { "dirt?" } else { "vine" }
    };
    for m in &model.meshes {
        let fields: Vec<String> = m.raw_vertices.fields().iter().map(|f| format!("{}:{}x{}", f.name, f.original_kind, f.array_len)).collect();
        println!("PODB mesh {} fields {fields:?} groups {}", m.name, m.groups.len());
        for g in &m.groups {
            println!("  group first {} count {} material {} technique {:?}", g.first_index, g.index_count, g.material, g.technique);
        }
    }
    let clips = ["vine_beast_neutral", "vine_beast_neutralfade", "vine_beast_walk1", "vine_beast_walk1_fade", "vine_beast_walk2",
        "vine_beast_walk2_fade", "vine_beast_attack1", "vine_beast_death"];
    for clip_name in clips {
        let file = format!("{dir}/animation/{clip_name}.animation");
        let Ok(bundle) = game.read(&bundle_path(&file)) else { println!("PODB clip {clip_name}: bundle missing"); continue };
        let Ok(clip) = d2r_animation::decode::read_animation(&mut d2r_assets::gr2::Reader::new(&bundle).unwrap(), clip_name) else {
            println!("PODB clip {clip_name}: not in the bundle"); continue
        };
        println!("PODB clip {clip_name} duration {}", clip.duration);
        for k in 0..=10 {
            let t = clip.duration * k as f32 / 10.0;
            let pose = d2r_animation::pose_original(&sk, &clip, t).unwrap();
            let mut groups: BTreeMap<String, ([f32; 3], [f32; 3], usize)> = BTreeMap::new();
            for m in model.meshes.iter().filter(|m| m.skinned) {
                let pal = d2r_assets::actor::bone_palette(m, &sk).unwrap();
                for v in &m.vertices {
                    let mut acc = [0f32; 3];
                    let mut best = (0.0f32, 0usize);
                    for c in 0..4 {
                        if v.weights[c] == 0.0 { continue }
                        if v.weights[c] > best.0 { best = (v.weights[c], v.joints[c] as usize) }
                        let q = point(&pose.skin[pal[v.joints[c] as usize] as usize], v.position);
                        for d in 0..3 { acc[d] += q[d] * v.weights[c]; }
                    }
                    let key = format!("{}/{}", m.name, part(m.bone_names.get(best.1).map(String::as_str).unwrap_or("")));
                    let e = groups.entry(key).or_insert(([f32::MAX; 3], [f32::MIN; 3], 0));
                    for d in 0..3 { e.0[d] = e.0[d].min(acc[d]); e.1[d] = e.1[d].max(acc[d]); }
                    e.2 += 1;
                }
            }
            let line: Vec<String> = groups.iter().map(|(k, (lo, hi, n))|
                format!("{k}({n}) [{:.2} {:.2} {:.2}]..[{:.2} {:.2} {:.2}]", lo[0], lo[1], lo[2], hi[0], hi[1], hi[2])).collect();
            println!("  t {t:.3}: {}", line.join(" | "));
        }
    }
    let missiles = tsv(&game.read("data/global/excel/missiles.txt").unwrap());
    let programs = [
        ("vine beast neutral", "expansion_pod_neutral_1/vfx_vine_beast_neutral1"),
        ("vine beast neutral fade", "expansion_pod_neutral_fade_out/vfx_vine_beast_neutral_fadeout"),
        ("vine beast walk 1", "expansion_pod_walk_1/vfx_vine_beast_walk1"),
        ("vine beast walk 1 fade", "expansion_pod_walk_1/vfx_vine_beast_walk1_fade"),
        ("vine beast walk 2", "expansion_pod_walk_2/vfx_vine_beast_walk2"),
        ("vine beast walk 2 fade", "expansion_pod_walk_2/vfx_vine_beast_walk2_fade"),
        ("vine beast attack", "expansion_pod_attack_1/vfx_vine_beast_attack1"),
        ("vine beast death", "expansion_pod_death_1/vfx_vine_beast_death"),
    ];
    for (row, stem) in programs {
        let src = format!("data/hd/vfx/particles/missiles/{stem}.particles");
        let r = missiles.iter().find(|r| r.get("Missile").is_some_and(|m| m == row));
        let cols = ["Range", "pCltDoFunc", "pCltHitFunc", "ExplosionMissile", "CltSubMissile1", "CltParam1", "CltParam2", "AnimRate", "AnimLen", "LoopAnim", "Light"];
        println!("=== PODB {row}: {src} missiles.txt {:?}", cols.iter().map(|c| format!("{c}={}", r.and_then(|r| r.get(*c)).map(String::as_str).unwrap_or("?"))).collect::<Vec<_>>());
        let Ok(bytes) = game.read(&src) else { println!("  not installed"); continue };
        let program = std::sync::Arc::new(d2r_particles::pvm::EffectProgram::bind(&bytes).unwrap());
        let pm = program.model();
        for (li, lp) in program.layers.iter().enumerate() {
            let Some(cache) = pm.objects.iter().find(|o| o.uid_is(&lp.source_uid)) else { continue };
            for (ri, rid) in cache.links("Renderers").into_iter().enumerate() {
                let Some(rr) = pm.object(rid) else { continue };
                let props: Vec<String> = rr.links("Properties").into_iter().filter_map(|u| pm.object(u)).map(|o| {
                    let s = o.string("PropertyValueStr");
                    if s.is_empty() { format!("{}={}", o.string("PropertyName"), words(&o.bytes("PropertyValueNumeric"))) } else { format!("{}={s}", o.string("PropertyName")) }
                }).collect();
                println!("  layer {li} renderer {ri} {} props {props:?}", rr.string("FeatureSetPath"));
            }
        }
        let bodies = super::standard_body::Bodies::find(&program, |_, _| false, |p| game.read(p).is_ok()).ok().flatten();
        let mut bodies = bodies;
        if let Some(b) = bodies.as_mut() {
            println!("  anim {:?}", b.animate(|p| game.read(p).ok()));
        }
        let range = r.and_then(|r| r.get("Range")?.trim().parse::<f32>().ok()).unwrap_or(200.0);
        let cfg = InstanceConfig { seed: SeedPolicy::Native { root_word: 3 }, slot_rule: SlotRule::Native, native_axes: true, allow_reference_stubs: true,
            missile_frames: Some((range, 25.0)), ..Default::default() };
        let mut inst = match EffectInstance::new(program.clone(), cfg) {
            Ok(i) => i,
            Err(e) => { println!("  INSTANCE FAILED {e:?}"); continue }
        };
        let mut last_live = vec![None; inst.pools.len()];
        for f in 0..600u32 {
            if let Err(e) = inst.tick_frame(1.0 / 60.0) { println!("  tick error {e:?}"); break }
            let live: Vec<usize> = inst.pools.iter().map(|p| p.particles.iter().filter(|x| !x.is_dead()).count()).collect();
            for (k, n) in live.iter().enumerate() { if *n > 0 { last_live[k] = Some(f) } }
            if f < 3 || f % 15 == 0 {
                let poses: Vec<String> = bodies.as_ref().map(|b| b.poses(&inst)).unwrap_or_default().iter()
                    .map(|(k, p)| format!("{} pos [{:.2} {:.2} {:.2}] scale [{:.2} {:.2} {:.2}] rot [{:.3} {:.3} {:.3} {:.3}]",
                        k.rsplit('|').next().unwrap_or(""), p.pos[0], p.pos[1], p.pos[2], p.scale[0], p.scale[1], p.scale[2], p.rot[0], p.rot[1], p.rot[2], p.rot[3])).collect();
                println!("  f{f:03} live {live:?} bodies {poses:?}");
            }
        }
        println!("  spawned totals {:?} last live frame per layer {last_live:?}", inst.spawned_totals);
    }
}

/// creeper-pods (CL1.skill-241/222/231, "retail vine rises upright, ours lies flat"): the height of the posed vine
/// (`vine_beastShape`, model y up, the DirtShape parts lie in x/z) per pod clip. The standing and walk clips keep the
/// vine low (it curls along the ground); the attack and death clips raise it upright. Asserts that split, so the
/// upright retail stalk is a death or attack pod, not a pose bug of the standing pod.
#[test]
#[ignore = "creeper-pods census: reads the installed vine_beast model and clips"]
fn vine_pod_clip_heights_creeper_pods() {
    use d2r_map::generation::object_pose::bundle_path;
    let game = d2r_assets::gamefiles::require();
    let dir = "data/hd/vfx/meshes/missiles/vine_beast";
    let mb = game.read(&format!("{dir}/vine_beast_lod0.model")).unwrap();
    let model = d2r_assets::model::read_model(&mut d2r_assets::gr2::Reader::new(&mb).unwrap()).unwrap();
    let sb = game.read(&format!("{dir}/skeleton/vine_beast.skeleton")).unwrap();
    let sk = d2r_assets::skeleton::read_skeleton(&mut d2r_assets::gr2::Reader::new(&sb).unwrap()).unwrap();
    let vine = model.meshes.iter().find(|m| m.name == "vine_beastShape").expect("vine mesh");
    let pal = d2r_assets::actor::bone_palette(vine, &sk).unwrap();
    let point = |m: &[f32; 16], p: [f32; 3]| [
        p[0] * m[0] + p[1] * m[4] + p[2] * m[8] + m[12],
        p[0] * m[1] + p[1] * m[5] + p[2] * m[9] + m[13],
        p[0] * m[2] + p[1] * m[6] + p[2] * m[10] + m[14],
    ];
    let mut failures = Vec::new();
    // (clip, the expected height class): low = the vine top stays under 3 model units at every sample.
    for (clip_name, upright) in [("vine_beast_neutral", false), ("vine_beast_walk1", false), ("vine_beast_walk2", false),
        ("vine_beast_attack1", true), ("vine_beast_death", true)] {
        let bundle = game.read(&bundle_path(&format!("{dir}/animation/{clip_name}.animation"))).unwrap();
        let clip = d2r_animation::decode::read_animation(&mut d2r_assets::gr2::Reader::new(&bundle).unwrap(), clip_name).unwrap();
        let mut heights = Vec::new();
        for k in 0..=20 {
            let t = clip.duration * k as f32 / 20.0;
            let pose = d2r_animation::pose_original(&sk, &clip, t).unwrap();
            let (mut top, mut reach) = (f32::MIN, 0f32);
            for v in &vine.vertices {
                let mut acc = [0f32; 3];
                for c in 0..4 {
                    if v.weights[c] == 0.0 { continue }
                    let q = point(&pose.skin[pal[v.joints[c] as usize] as usize], v.position);
                    for d in 0..3 { acc[d] += q[d] * v.weights[c]; }
                }
                top = top.max(acc[1]);
                reach = reach.max(acc[0].hypot(acc[2]));
            }
            heights.push((t, top, reach));
        }
        let max_top = heights.iter().map(|h| h.1).fold(f32::MIN, f32::max);
        println!("CREEPER clip {clip_name} duration {:.2} max height {max_top:.2}: {}", clip.duration,
            heights.iter().map(|(t, y, r)| format!("{t:.2}s y{y:.1} r{r:.1}")).collect::<Vec<_>>().join(", "));
        if upright != (max_top > 5.0) {
            failures.push(format!("{clip_name}: max height {max_top:.2}, expected upright {upright}"));
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

/// druid-skills4 (250): the Hurricane tree / rock programs over many instance seeds (the runtime seeds every
/// instance with its own root word). Layers behind a random `trigger` spawn only for some seeds.
#[test]
#[ignore = "druid-skills4 census: Hurricane debris layers across instance seeds"]
fn druid_hurricane_seed_census() {
    use d2r_particles::pvm::{SeedPolicy, SlotRule};
    let game = d2r_assets::gamefiles::require();
    for src in [
        "data/hd/vfx/particles/missiles/expansion_hurricane_tree/vfx_hurricane_tree.particles",
        "data/hd/vfx/particles/missiles/expansion_hurricane_rocks/vfx_hurricane_rock.particles",
        "data/hd/vfx/particles/missiles/expansion_hurricane_swoosh/vfx_hurricane_swoosh.particles",
    ] {
        let program = std::sync::Arc::new(d2r_particles::pvm::EffectProgram::bind(&game.read(src).unwrap()).unwrap());
        let range = range_frames(src);
        let n = program.layers.len();
        let (mut sum_spawn, mut sum_peak, mut seeds_with) = (vec![0u64; n], vec![0usize; n], vec![0usize; n]);
        for root_word in 0..64u32 {
            let cfg = InstanceConfig { seed: SeedPolicy::Native { root_word }, slot_rule: SlotRule::Native, native_axes: true, allow_reference_stubs: true,
                missile_frames: Some((range, 25.0)), ..Default::default() };
            let mut inst = EffectInstance::new(program.clone(), cfg).unwrap();
            let mut peak = vec![0usize; n];
            for f in 0..120 {
                let t = f as f32 / 60.0;
                inst.set_owner_velocity([6.0, 0.0, 0.0]);
                inst.set_owner_pose([6.0 * t, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]);
                inst.tick_frame(1.0 / 60.0).unwrap();
                for (k, p) in inst.pools.iter().enumerate() {
                    peak[k] = peak[k].max(p.particles.iter().filter(|x| !x.is_dead()).count());
                }
            }
            if root_word < 8 {
                println!("  {src} seed {root_word}: spawned {:?} peak {peak:?}", inst.spawned_totals);
            }
            for k in 0..n {
                sum_spawn[k] += inst.spawned_totals[k];
                sum_peak[k] = sum_peak[k].max(peak[k]);
                if inst.spawned_totals[k] > 0 { seeds_with[k] += 1 }
            }
        }
        println!("SEEDS {src}: 64 seeds, spawned sum {sum_spawn:?}, max peak {sum_peak:?}, seeds with a spawn {seeds_with:?}");
    }
}

/// druid-skills4 census (CL1.skill-241/222/231): the vine pod model's own materials as the original loader imports them
/// (`model_import::import_model`): per part the mesh, render layer, surface, material row, technique, maps, alpha
/// threshold and grunge fields. Diagnostic only (prints; asserts the DirtShape part exists).
#[test]
#[ignore = "reads the installed vine pod model"]
fn druid_vine_pod_material() {
    let game = d2r_assets::gamefiles::require();
    let mut found = false;
    for path in ["data/hd/vfx/meshes/missiles/vine_beast/vine_beast.model", "data/hd/vfx/meshes/missiles/vine_beast/vine_beast_lod0.model"] {
        let Ok(bytes) = game.read(path) else { println!("PODM {path}: absent"); continue };
        let m = match d2r_map::generation::model_import::import_model(path, &bytes) {
            Ok(m) => m,
            Err(e) => { println!("PODM {path}: import failed {e:?}"); continue }
        };
        println!("PODM {path}: model_type {:?} textures {:?}", m.model_type, m.texture_refs);
        for p in &m.parts {
            found |= p.name.to_ascii_lowercase().contains("dirt") || m.raw.get(p.raw_mesh).is_some_and(|r| r.name.to_ascii_lowercase().contains("dirt"));
            println!("PODM part {} raw {:?} layer {} surface {:?} detail {:?} group {:?} material_row {:?} maps {:?} tex {:?}",
                p.name, m.raw.get(p.raw_mesh).map(|r| &r.name), p.render_layer, p.surface, p.surface_detail, p.group, p.material_row, p.material_maps, p.texture_source);
        }
        for (i, mat) in m.materials.iter().enumerate() {
            println!("PODM material {i}: mesh {} material {:?} technique {:?} block {:08x?} alpha_threshold {:#x} ({}) at_enabled {:?} grunge {:?} maps {:?}",
                mat.mesh, mat.material, mat.technique, mat.scalar_block, mat.alpha_threshold, f32::from_bits(mat.alpha_threshold), mat.alpha_threshold_enabled, mat.grunge, mat.maps);
        }
    }
    assert!(found, "no DirtShape part in the vine pod model");
}
