use super::*;
use std::{fs, path::PathBuf};
fn root() -> PathBuf {
    std::env::var_os("D2R_TERRAIN_SCENE_ROOT")
        .expect("private original evidence root")
        .into()
}
fn sources() -> TerrainSources {
    let r = root().join("artifacts/synchronous-water/native08/source");
    TerrainSources::load(|p| Ok(fs::read(r.join(p))?)).unwrap()
}
fn host_input(role: HostRole) -> Arc<[u8]> {
    let p = match role {
        HostRole::Bank => "artifacts/developer-update43/bank45/native/src/source_bank45.h",
        HostRole::Grid => "artifacts/developer-update43/bank45/native/src/source_light_grid26.h",
        HostRole::Loop => "artifacts/developer-update43/bank45/native/src/particle_capture_loop.h",
        HostRole::Main => "artifacts/developer-update43/bank45/native/src/main.cpp",
        HostRole::LightFrames => "artifacts/developer-update43/bank45/waypoint26/lights.bin",
        HostRole::UnitWorld => "artifacts/developer-update43/bank45/unit-world.bin",
        HostRole::Config => {
            "artifacts/rust-migration192/review/material-binding-astra34/continuation35/CURRENT_CONTROLLED_FIXTURE35.json"
        }
        HostRole::SH => "artifacts/synchronous-water/ambient38/source-shader-rows.bin",
        HostRole::Day => "artifacts/synchronous-water/ibl40/day-profile.bin",
        HostRole::Exposure => "artifacts/synchronous-water/moon36/camera.bin",
    };
    fs::read(root().join(p)).unwrap().into()
}
fn host() -> Arc<Host> {
    Arc::new(Host::seal(|r| Ok(host_input(r))).unwrap())
}
fn source(s: &TerrainSources, tile: &str) -> Arc<Source> {
    let packet: Arc<[u8]> = fs::read(root().join(format!(
        "artifacts/developer-update43/bank45/layout28/draw-{tile}/packet.bin"
    )))
    .unwrap()
    .into();
    let association = fs::read(
        root().join("artifacts/rust-migration192/map/terrain40-provider/INPUTS40-private.json"),
    )
    .unwrap()
    .into();
    Arc::new(Source::seal(s, packet, host(), association).unwrap())
}
fn change(b: &Arc<[u8]>, at: usize) -> Arc<[u8]> {
    let mut r = b.to_vec();
    r[at] ^= 1;
    r.into()
}
#[test]
fn source_profile_domain_and_unobserved_null_rules_are_distinct() {
    assert_ne!(PROFILE, crate::terrain_fixture::PROFILE);
    assert_ne!(REVISION, crate::terrain_fixture::REVISION);
    assert!(is_profile(&profile()));
    let mut wrong = profile();
    wrong.byte_count -= 4;
    assert!(!is_profile(&wrong));
    let d = domain();
    d.validate().unwrap();
    assert_eq!(d.views.len(), 3);
    assert_eq!(d.views[2].source_resource_bytes, 160);
    assert!(!d.current_world_authority);
    for field in 0..6 {
        let mut b = d.clone();
        match field {
            0 => b.disabled_mask = 2,
            1 => b.views[2].source_num_elements = 4,
            2 => b.current_world_authority = true,
            3 => b.accepted_source_packets.pop().map(drop).unwrap(),
            4 => b.terrain_association_sha256 = "00".repeat(32),
            5 => b.null_images[0].resource_is_null = false,
            _ => unreachable!(),
        };
        assert!(b.validate().is_err());
    }
    for slot in [30, 31, 32, 33, 39, 40, 44, 45, 46, 47, 48] {
        let f = fixture(slot);
        f.validate().unwrap();
        let mut wrong = f.clone();
        wrong.profile = crate::terrain_fixture::PROFILE.into();
        assert!(wrong.validate().is_err());
        let mut wrong = f;
        wrong.resource_is_null = false;
        assert!(wrong.validate().is_err());
    }
}
#[test]
#[ignore = "actual original host,frame,light capture and controlled config required"]
fn actual_host_standalone_source_contract_and_light_data_checks() {
    let h = host();
    assert_eq!(h.frame.seconds.to_bits(), 0x3ff33333);
    let b = expected_lights(&h).unwrap();
    assert_eq!([b[0].len(), b[1].len(), b[2].len()], [4, 1024, 160]);
    let n = h.point_frame().len() / 48;
    assert_eq!(word(&b[0], 0), (1 << 24) | ((n as u32) << 6));
    assert_eq!(word(&b[1], n * 4), (n * 3) as u32);
    for role in HostRole::ALL {
        assert!(
            Host::seal(|r| {
                let b = host_input(r);
                Ok(if r == role { change(&b, 0) } else { b })
            })
            .is_err()
        );
    }
    // Never confuse the source-derived initialized tail with a physical missing-resource fallback.
    assert_eq!(h.world_unit().len(), 64);
    assert_eq!(h.point_frame().len() % 48, 0);
}
#[test]
#[ignore = "actual four layout28 source packets and accepted provenance required"]
fn actual_base_source_ownership_ranges_and_no_wrong_packet_association() {
    let s = sources();
    for tile in ["32-16", "48-16", "32-32", "48-32"] {
        let src = source(&s, tile);
        let p = src.shared_packet_bytes();
        assert_eq!(src.banks().len(), 43008);
        assert!(std::ptr::eq(src.banks().as_ptr(), p[28..].as_ptr()));
        assert_eq!(
            src.images().iter().map(|i| i.slot).collect::<Vec<_>>(),
            [34, 37, 35, 36]
        );
        assert_eq!(word(src.banks(), 16 * 1536 + 320), 0);
        assert!(src.indices().len() % 12 == 0);
    }
    let mut p: Arc<[u8]> =
        fs::read(root().join("artifacts/synchronous-water/native08/terrain01/packet.bin"))
            .unwrap()
            .into();
    let audit: Arc<[u8]> = fs::read(
        root().join("artifacts/rust-migration192/map/terrain40-provider/INPUTS40-private.json"),
    )
    .unwrap()
    .into();
    assert!(Source::seal(&s, p.clone(), host(), audit.clone()).is_err());
    p = Arc::from([0u8; 32]);
    assert!(Source::seal(&s, p, host(), audit).is_err());
}
fn actual_frame() -> OwnedFrame {
    let v: serde_json::Value = serde_json::from_slice(
        &fs::read(
            std::env::var_os("D2R_TERRAIN_ACTUAL_FRAME")
                .expect("real current SourceBank45 Terrain producer export"),
        )
        .unwrap(),
    )
    .unwrap();
    let read = |k: &str| -> Arc<[u8]> { fs::read(v[k].as_str().unwrap()).unwrap().into() };
    OwnedFrame {
        banks: read("banks"),
        counts: read("counts"),
        indices: read("indices"),
        records: read("records"),
        source_epoch: v["source_epoch"].as_u64().unwrap(),
    }
}
#[test]
#[ignore = "real current Terrain fullsetter/boundlight producer export required"]
fn actual_current_bank_and_final_light_owner_gate() {
    let s = sources();
    let src = source(&s, "32-16");
    let a = actual_frame();
    let w = Inputs::seal(
        src.clone(),
        OwnedFrame {
            banks: a.banks.clone(),
            counts: a.counts.clone(),
            indices: a.indices.clone(),
            records: a.records.clone(),
            source_epoch: a.source_epoch,
        },
    )
    .unwrap();
    w.validate_consumed_banks(&a.banks).unwrap();
    assert!(w.validate_consumed_banks(src.banks()).is_err());
    for at in [
        0,
        16 * 1536 + 320,
        3 * 1536,
        3 * 1536 + 80,
        17 * 1536 + 336,
        24 * 1536 + 44,
        14 * 1536 + 20,
        15 * 1536 + 48,
        24 * 1536 + 1372,
    ] {
        let b = OwnedFrame {
            banks: change(&a.banks, at),
            counts: a.counts.clone(),
            indices: a.indices.clone(),
            records: a.records.clone(),
            source_epoch: a.source_epoch,
        };
        assert!(Inputs::seal(src.clone(), b).is_err(), "bank{at}");
    }
    for role in 0..3 {
        let mut b = actual_frame();
        match role {
            0 => b.counts = change(&b.counts, 0),
            1 => b.indices = change(&b.indices, 0),
            2 => b.records = change(&b.records, 12),
            _ => unreachable!(),
        };
        assert!(Inputs::seal(src.clone(), b).is_err());
    }
    for n in [0, 4, 48, 64, 128, 8192] {
        let mut b = actual_frame();
        b.records = vec![0; n].into();
        assert!(Inputs::seal(src.clone(), b).is_err());
    }
    let mut b = actual_frame();
    b.source_epoch = 0;
    assert!(Inputs::seal(src, b).is_err());
}
#[test]
#[ignore = "normal scene40 conversion and actual source-owned current producer required"]
fn original_complete_scene_conversion_source_reconstruction_and_cache() {
    let s = sources();
    let w = Inputs::seal(source(&s, "32-16"), actual_frame()).unwrap();
    let dir: PathBuf = std::env::var_os("D2R_TERRAIN_SCENE_PROBE").unwrap().into();
    let p: FragmentProgram =
        serde_json::from_slice(&fs::read(dir.join("fragment-program.json")).unwrap()).unwrap();
    let b = fs::read(dir.join("pixel-lowered.spv")).unwrap();
    validate(&s, &w, &p, &b).unwrap();
    assert_eq!(
        p.lowering
            .unobserved
            .iter()
            .map(|r| r.operations.len())
            .collect::<Vec<_>>(),
        [1, 1, 6]
    );
    assert_eq!(
        p.lowering
            .matching_nulls
            .iter()
            .map(|r| r.operations.len())
            .sum::<usize>(),
        63
    );
    assert_eq!(
        p.shader.typed_buffer_lowering.as_ref().unwrap().views.len(),
        3
    );
    let cache: PathBuf = std::env::var_os("D2R_TERRAIN_SCENE_TEST_CACHE").unwrap().into();
    assert!(!cache.exists());
    store(&cache, &s, &w, &p, &b).unwrap();
    let (q, z) = load(&cache, &s, &w, &p.identity).unwrap().unwrap();
    assert_eq!(z, b);
    assert_eq!(q.shader.wgsl, p.shader.wgsl);
    let mut bad = p.clone();
    bad.shader
        .wgsl
        .push_str("\n// independently rehashed noncanonical text\n");
    bad.shader.wgsl_sha256 = sha256(bad.shader.wgsl.as_bytes());
    assert!(validate(&s, &w, &bad, &b).is_err());
    let mut bad = p.clone();
    bad.identity.domain.views[2].source_resource_bytes = 64;
    assert!(validate(&s, &w, &bad, &b).is_err());
    let mut bad = b.clone();
    bad[20] ^= 1;
    assert!(validate(&s, &w, &p, &bad).is_err());
    let raw = &p.lowering.raw_spirv;
    for at in [0, 20, 100, 200, 400] {
        let mut x = raw.clone();
        x[at] ^= 1;
        assert!(specialize(&x, &w).is_err());
    }
    let (v, vb) = terrain::compose(&s).unwrap();
    let receipt = link(&s, &w, &v, &vb, &p, &b).unwrap();
    assert_eq!(receipt.matching_varyings, 4);
    assert!(!receipt.current_resource_or_raster_authority);
}
