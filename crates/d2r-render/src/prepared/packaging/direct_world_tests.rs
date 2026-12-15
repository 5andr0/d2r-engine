//! Direct's CPU end-to-end test, moved unchanged from
//! `prepared::packaging::direct::tests` because it also binds the world host's object/shrine
//! (`world_host::object_fx`) and camp (`world_host::camp`) programs. Its imports are the names
//! the test saw through `use super::*` there (direct's and packaging's imports).
#![allow(unused_imports)]
use crate::map_particles::{
    DirectEffect, DirectTemplate, DirectTexMode, ParticleEffect, ParticleFrameStore, ParticleRecord,
    atlas_vertices, default_mesh, enchant, skull,
};
use crate::prepared::packaging::direct::*;
use crate::prepared::packaging::*;
use crate::prepared::{mesh, shaders, texture};
use d2r_assets::prepared::{Inputs, Outputs, PublishedDonor};
use d2r_particles::pvm::{self, EffectInstance, EffectProgram, InstanceConfig};
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::path::{Path, PathBuf};

/// CPU end-to-end test on the installed game files (`D2R_GAME_FILES`): binds Fire Ball & Energy Shield
/// directly in memory (zero `.pack`), verifies 1 template record per active renderer, inline DXBC, direct
/// `.texture` paths, and dynamic multi-particle emission exceeding the template record count.
#[test]
fn direct_bind_and_dynamic_live_pvm() {
    d2r_assets::gamefiles::require();

    let legacy = std::path::PathBuf::new();
    let session = DirectSession::new(&legacy).unwrap();
    let opt = PackOptions {
        soft_all_records: true,
        painted_meshes: true,
        axial_quads: true,
        default_mesh_adapter: true,
        ..Default::default()
    };

    // 1) Fire Ball trail missile (emits many trail particles -> must exceed template count)
    let fb_prog = crate::map_particles::castapi::fireball47::PROGRAM;
    let fb_opt = PackOptions { default_billboard_mode2: true, ..opt.clone() };
    let fb_spec = EffectSpec {
        key: "testfb".into(),
        source: fb_prog.into(),
        frames: 600,
        sim: InstanceConfig { allow_reference_stubs: true, ..Default::default() },
        soft_ps: true,
        atlas_screen_aligned: false,
        lit: false,
        withhold_capsule_quads: false,
    };
    let fb_eff = bind_direct_effect(&session, &fb_spec, &fb_opt).unwrap();
    assert!(fb_eff.direct_pvm.is_some());
    assert!(!fb_eff.records.is_empty());
    assert!(fb_eff.records.len() < 32, "expected 1 template per renderer, got {}", fb_eff.records.len());
    for rec in &fb_eff.records {
        assert!(rec.container_bytes.is_some(), "inline DXBC container required");
    }
    for paths in &fb_eff.textures {
        for p in paths {
            assert!(p.extension().is_some_and(|e| e == "texture"), "direct CASC .texture expected, got {}", p.display());
        }
    }
    let native = crate::map_particles::native_particles::NativeEffect::load(&legacy, fb_eff.clone()).unwrap();
    assert!(native.direct_pvm);
    let mut inst = EffectInstance::new(native.program.clone(), InstanceConfig { native_axes: true, ..Default::default() }).unwrap();
    let mut max_drawn = 0usize;
    let mut max_per_template = 0usize;
    for f in 0..45 {
        inst.set_owner_velocity([0.0, 0.0, 20.0]);
        inst.set_owner_pose([0.0, 0.0, f as f32 * (20.0 / 60.0)], [0.0, 0.0, 0.0, 1.0]);
        inst.tick_frame(1.0 / 60.0).unwrap();
        let frames = native.frames_indexed(&inst).unwrap();
        max_drawn = max_drawn.max(frames.len());
        let mut counts: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
        for (r, _) in &frames {
            *counts.entry(*r).or_default() += 1;
        }
        if let Some(&m) = counts.values().max() {
            max_per_template = max_per_template.max(m);
        }
    }
    assert!(max_drawn > fb_eff.records.len(), "dynamic live PVM should emit > template count ({max_drawn} vs {})", fb_eff.records.len());
    assert!(max_per_template > 1, "expected multiple live particles sharing 1 renderer template (max={max_per_template})");

    // 2) Energy Shield overlay (checks sRGB mode + Default Mesh adapter)
    let es_prog = "data/hd/vfx/particles/overlays/sorceress/energyshield/energyshield_Overlay.particles";
    let es_spec = EffectSpec {
        key: "testes".into(),
        source: es_prog.into(),
        frames: 600,
        sim: InstanceConfig { allow_reference_stubs: true, ..Default::default() },
        soft_ps: true,
        atlas_screen_aligned: false,
        lit: false,
        withhold_capsule_quads: false,
    };
    let es_eff = bind_direct_effect(&session, &es_spec, &opt).unwrap();
    let es_direct = es_eff.direct_pvm.as_ref().unwrap();
    assert!(es_direct.templates.iter().any(|t| t.tex_modes.iter().all(|m| *m == DirectTexMode::EnergyShieldSrgb1024)));

    // 2b) barb/wpui (1e55ca080) + particle_gpu variant-12 parity checks on direct:
    // - fx_poison_hit.particles omits unported Default_Billboard.pkma flash layer
    // - Necro lit Diablo_Default_Mesh programs emit MESH_TANGENTS + SIDECAR + NativeSourceView[0..3]
    // - Clay Golem spawn dirtspray selects vs_popcorn_mesh_v variant 12 and passes particle_gpu::shader_caller
    let make_spec = |key: &str, src: &str| EffectSpec {
        key: key.into(),
        source: src.into(),
        frames: 1,
        sim: InstanceConfig { allow_reference_stubs: true, ..Default::default() },
        soft_ps: true,
        atlas_screen_aligned: false,
        lit: false,
        withhold_capsule_quads: false,
    };
    let ph_eff = bind_direct_effect(
        &session,
        &make_spec("testph", "data/hd/vfx/particles/overlays/common/poisonhit/fx_poison_hit.particles"),
        &opt,
    )
    .unwrap();
    assert!(!ph_eff.records.is_empty(), "fx_poison_hit must retain its non-Default_Billboard layers");
    assert!(
        ph_eff.records.iter().all(|r| r.vs.1 > 0 && r.ps.1 > 0),
        "fx_poison_hit records valid after omitting Default_Billboard.pkma"
    );
    for (k, src, expect_lit_dmesh) in [
        ("testba", "data/hd/vfx/particles/overlays/necro/bonearmor_front/vfx_bonearmor_front.particles", true),
        ("testpe", "data/hd/vfx/particles/missiles/corpse_explode_guts_poison/vfx_poison_explosion.particles", true),
        ("testcg", "data/hd/vfx/particles/character/enemy/claygolem/spawn/vfx_claygolem_spawn_dirtspray.particles", true),
        ("testvd", "data/hd/vfx/particles/missiles/expansion_pod_death_1/vfx_vine_beast_death.particles", false),
        ("testvt", "data/hd/vfx/particles/missiles/expansion_vines/vfx_expansion_vines_trail.particles", false),
        ("testfc", "data/hd/vfx/particles/missiles/expansion_eruption_crack/vfx_expansion_eruption_crack.particles", false),
    ] {
        let mut necro_opt = opt.clone();
        necro_opt.omit_liquid = crate::classfx::corpse_explosion::omit_liquid74(src);
        necro_opt.omit_standard_mesh = crate::map_particles::standard_body::routed(src);
        let eff = bind_direct_effect(&session, &make_spec(k, src), &necro_opt).unwrap();
        let direct = eff.direct_pvm.as_ref().unwrap();
        let has_lit_dmesh = eff.records.iter().zip(direct.templates.iter()).any(|(r, t)| {
            r.files.contains_key(default_mesh::SIDECAR)
                && r.files.contains_key(default_mesh::MESH_TANGENTS)
                && t.tex_modes[..3].iter().all(|m| *m == DirectTexMode::NativeSourceView)
        });
        if expect_lit_dmesh {
            assert!(has_lit_dmesh, "{src} must bind POPCORN_LIGHTING=1 lit mesh with MESH_TANGENTS + NativeSourceView[0..3]");
        }
        for rec in &eff.records {
            let bytes = rec.container_bytes.as_ref().expect("direct container bytes").to_vec();
            let res_sha = d2r_assets::prepared::sha256_hex(&bytes);
            for (stage, (off, n, sha)) in [
                (d2r_shader_iridia::Stage::Vertex, rec.vs.clone()),
                (d2r_shader_iridia::Stage::Fragment, rec.ps.clone()),
            ] {
                let id = d2r_shader_iridia::SourceIdentity {
                    path: format!("direct-test/{k}"),
                    resource_sha256: res_sha.clone(),
                    resource_bytes: bytes.len() as u64,
                    offset: off as u64,
                    byte_count: n as u64,
                    dxbc_sha256: sha,
                    stage,
                };
                let shader = d2r_shader_iridia::extract_original(&id, |_| Ok(bytes.clone())).unwrap();
                crate::map_particles::particle_gpu::shader_caller(&shader)
                    .unwrap_or_else(|e| panic!("{src} {stage:?} caller failed: {e:?}"));
            }
        }
    }

    // 3) Server objects + shrines and camp fires (`camp`):
    //    default lazy bind prebinds the 5 eager portal/shrine programs on startup and defers the rest
    //    on demand; eager direct bind loads all >=70 object/shrine programs in memory (0 `.pack` files),
    //    and CASC content-key dedup collapses duplicate `.texture` paths.
    #[cfg(feature = "map-viewer")]
    {
        let mut lazy_cat = crate::map_particles::Catalogue { effects: Default::default() };
        let lazy_lines = crate::world_host::object_fx::extend_catalogue(&mut lazy_cat, std::path::Path::new("."), true);
        if crate::world_host::object_fx::lazy_bind_on() && std::env::var_os("D2R_OBJECT_FX_ONLY").is_none() {
            assert_eq!(
                lazy_cat.effects.len(),
                5,
                "expected 5 eager portal/shrine programs in default lazy mode, got {} ({:?})",
                lazy_cat.effects.len(),
                lazy_lines.last()
            );
            assert!(
                lazy_lines.last().is_some_and(|line| line.contains("deferred on-demand")),
                "expected deferred on-demand summary in lazy mode ({:?})",
                lazy_lines.last()
            );
        }
        let mut cat = crate::map_particles::Catalogue { effects: Default::default() };
        let obj_lines = crate::world_host::object_fx::extend_catalogue_direct_eager(&mut cat, std::path::Path::new("."), true);
        assert!(cat.effects.len() >= 70, "expected >=70 direct object/shrine programs, got {} ({:?})", cat.effects.len(), obj_lines.last());
        for quest_fx in [
            "data/hd/vfx/particles/overlays/common/handofgod/handofgodmissile.particles",
            "data/hd/vfx/particles/missiles/yellow_ball_glow_intro/vfx_yellowball_glow_intro.particles",
            "data/hd/vfx/particles/missiles/yellow_ball_glow_2/vfx_yellowball_glow_2.particles",
        ] {
            assert!(cat.effects.contains_key(quest_fx), "Batch 7 quest VFX missing from direct lowercased catalogue: {quest_fx}");
        }
        let camp_loaded = crate::world_host::camp::fx::extend_catalogue(&mut cat, std::path::Path::new("."), true);
        assert!(camp_loaded.len() >= 15, "expected >=15 direct camp programs, got {}", camp_loaded.len());
        let rain_lines = crate::map_particles::rain::extend_catalogue(&mut cat, std::path::Path::new("."));
        assert!(
            cat.effects.contains_key(&crate::map_particles::rain::RAIN_PROGRAM.to_ascii_lowercase()),
            "expected direct rain program ({rain_lines:?})"
        );
        let vis_lines = crate::map_particles::vis::extend_catalogue(&mut cat, std::path::Path::new("."));
        assert!(
            cat.effects.contains_key(&crate::map_particles::vis::PROGRAMS[0].0.to_ascii_lowercase()),
            "expected direct vis program ({vis_lines:?})"
        );
        crate::world_host::item_fx::extend_catalogue_actor_ambient(&mut cat, std::path::Path::new("."));
        for row in crate::map_cows::ACTOR_AMBIENT_FX {
            let eff = cat.effects.get(row.program).unwrap_or_else(|| panic!("Batch 8 ambient fx missing from direct catalogue: {}", row.program));
            assert!(!eff.records.is_empty(), "Batch 8 ambient fx {} has 0 records", row.program);
            let _native = crate::map_particles::native_particles::NativeEffect::load(&legacy, eff.clone())
                .unwrap_or_else(|e| panic!("Batch 8 ambient fx {} NativeEffect::load failed: {e:?}", row.program));
            for rec in &eff.records {
                let bytes = rec.container_bytes.as_ref().expect("direct container bytes").to_vec();
                let res_sha = d2r_assets::prepared::sha256_hex(&bytes);
                for (stage, (off, n, sha)) in [
                    (d2r_shader_iridia::Stage::Vertex, rec.vs.clone()),
                    (d2r_shader_iridia::Stage::Fragment, rec.ps.clone()),
                ] {
                    let id = d2r_shader_iridia::SourceIdentity {
                        path: format!("direct-ambient/{}", row.key),
                        resource_sha256: res_sha.clone(),
                        resource_bytes: bytes.len() as u64,
                        offset: off as u64,
                        byte_count: n as u64,
                        dxbc_sha256: sha,
                        stage,
                    };
                    let shader = d2r_shader_iridia::extract_original(&id, |_| Ok(bytes.clone())).unwrap();
                    crate::map_particles::particle_gpu::shader_caller(&shader)
                        .unwrap_or_else(|e| panic!("Batch 8 ambient fx {} {stage:?} caller failed: {e:?}", row.program));
                }
            }
        }
        // 4) Core particle sets (`Orbs`, `Diablo`, `Particles` unlit + lit) bind directly
        //    with 0 disk `.pack` files and emit live indexed frames via `frames_indexed`.
        let mut core_keys: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for (k, _) in crate::map_particles::experience_orbs::ORB_BUNDLES {
            core_keys.insert(k.to_string());
        }
        for (k, _) in crate::map_particles::diablo::DIABLO_BUNDLES {
            core_keys.insert(k.to_string());
        }
        for (k, _) in crate::map_particles::BUNDLES {
            core_keys.insert(k.to_string());
        }
        let core_cat_lit = crate::map_particles::Catalogue::load_with(std::path::Path::new("."), &core_keys, true).unwrap();
        assert_eq!(core_cat_lit.effects.len(), core_keys.len(), "all 9 core effects must bind directly (lit)");
        for (k, e) in &core_cat_lit.effects {
            assert!(e.direct_pvm.is_some(), "expected direct_pvm on core effect {k}");
            let ne = crate::map_particles::native_particles::NativeEffect::load(&legacy, e.clone()).unwrap();
            let mut inst = EffectInstance::new(
                ne.program.clone(),
                InstanceConfig { allow_reference_stubs: true, ..Default::default() },
            )
            .unwrap();
            for _ in 0..3 {
                inst.tick_frame(1.0 / 60.0).unwrap();
            }
            let _ = ne.frames_indexed(&inst).unwrap();
        }
        // Verify `preparers()` omits the 4 direct-PVM core preparers by default.
        let prep_kinds: Vec<String> = crate::prepared::preparers().into_iter().map(|p| p.kind()).collect();
        for omitted in [
            crate::prepared::ORBS,
            crate::prepared::PARTICLES,
            crate::prepared::PARTICLES_LIT,
            crate::prepared::DIABLO,
        ] {
            assert!(!prep_kinds.iter().any(|k| k == omitted), "expected {omitted} omitted from preparers");
        }
        let s1 = DirectSession::shared(&legacy).unwrap();
        let s2 = DirectSession::shared(&legacy).unwrap();
        assert!(Arc::ptr_eq(&s1, &s2), "shared must reuse one Arc across callers");
        let mut raw_paths: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        let mut dedup_keys: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for (k, e) in &cat.effects {
            assert!(e.direct_pvm.is_some(), "expected direct_pvm on {k}");
            assert!(
                !e.bundle.to_string_lossy().contains(crate::map_particles::cast::ENTRY),
                "start-catalogue effect {k} must not use cast namespace: {:?}",
                e.bundle
            );
            for paths in &e.textures {
                for p in paths {
                    let rel = p.to_string_lossy().replace('\\', "/");
                    raw_paths.insert(rel.to_ascii_lowercase());
                    let dk = d2r_assets::gamefiles::active()
                        .and_then(|g| g.content_key(&rel))
                        .unwrap_or_else(|| rel.to_ascii_lowercase());
                    dedup_keys.insert(dk);
                }
            }
        }
        assert!(dedup_keys.len() <= raw_paths.len());
        eprintln!(
            "direct_pvm obj+shrine+camp CPU OK: {} total start programs, {} raw .texture paths -> {} unique CASC content keys",
            cat.effects.len(),
            raw_paths.len(),
            dedup_keys.len()
        );
    }

    // 5) Late-discovered map/object effect (`late_fx`) direct PVM helper: 0 disk writes, shared session.
    assert!(late_fx_direct_pvm_on());
    let late_eff = bind_late_fx_direct(
        std::path::Path::new("."),
        "data/hd/vfx/particles/objects/braziers/tiki_torch_1/vfx_tikitorch1_opened.particles",
        "1205test",
        Some(([0.0, 0.0, 0.0, 1.0], 0)),
        true,
    )
    .expect("late_fx direct bind");
    assert!(late_eff.direct_pvm.is_some());
    assert!(!late_eff.records.is_empty());

    eprintln!(
        "direct_pvm CPU OK: Fire Ball {} templates -> max {max_drawn} live draws (max {max_per_template} sharing 1 template); Energy Shield {} templates",
        fb_eff.records.len(),
        es_eff.records.len()
    );
}
