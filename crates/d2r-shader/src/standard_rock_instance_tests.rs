use super::*;
use std::{fs, path::PathBuf};
fn root() -> PathBuf {
    std::env::var_os("D2R_ROCK_INSTANCE_ROOT")
        .expect("actual original evidence root")
        .into()
}
fn source_input() -> OwnedSourceInstance {
    let r = root();
    let read = |s: &str| -> Arc<[u8]> { fs::read(r.join(s)).unwrap().into() };
    let packet = read("artifacts/developer-update43/bank45/shore27/draw-32-16/packet.bin");
    let raw_vertices = packet[228758220..228761640].into();
    let whole_indices: Arc<[u32]> = packet[228761640..228765168]
        .chunks_exact(4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        .collect::<Vec<_>>()
        .into();
    OwnedSourceInstance {
        packet,
        original_model: read(
            "artifacts/synchronous-water/native09/source/data/hd/env/model/global/prop/act1/outdoors/act1_outdoors_rocks_wet/rock_river01_wet_lod0.model",
        ),
        original_preset: read(
            "artifacts/blood-moor-map-worker/source/data/hd/env/preset/act1/outdoors/uriver.json",
        ),
        original_selection: read("artifacts/blood-moor-map-worker/bank-extension29/selection.json"),
        declaration_audit: read(
            "artifacts/synchronous-water/native09/raw-vertices/rock_river01_wet_lod0.json",
        ),
        material_audit: read(
            "artifacts/synchronous-water/native09/material-audit/rock_river01_wet_lod0.json",
        ),
        actual_source_join_audit: read(
            "artifacts/rust-migration192/map/riverbank37/framing01/ACTUAL_SOURCE_JOINS03.json",
        ),
        raw_vertices,
        whole_indices,
        mesh_index: 0,
        group_index: 0,
        group_first_index: 0,
        group_index_count: 882,
        material_index: 0,
    }
}
fn changed(a: &Arc<[u8]>, n: usize) -> Arc<[u8]> {
    let mut b = a.to_vec();
    b[n] ^= 1;
    b.into()
}
#[test]
fn exact_instance_summary_is_not_a_world_or_generic_row_permit() {
    let a = expected_summary();
    a.validate().unwrap();
    let v = serde_json::to_value(&a).unwrap();
    for key in [
        "revision",
        "selection",
        "retained_draw",
        "packet_sha256",
        "model_sha256",
        "source_bank_sha256",
        "bank_offset",
        "vertex_offset",
        "index_offset",
        "vertex_sha256",
        "index_sha256",
        "mesh_index",
        "group_index",
        "group_first_index",
        "group_index_count",
        "material_index",
        "source_world_words",
        "actual_source_and_audit_hashes",
        "current_world_authority",
    ] {
        let mut b = v.clone();
        match b.get_mut(key).unwrap() {
            serde_json::Value::String(s) => s.push('x'),
            serde_json::Value::Number(n) => *n = serde_json::Number::from(n.as_u64().unwrap() + 1),
            serde_json::Value::Bool(b) => *b = !*b,
            serde_json::Value::Array(a) => {
                a.pop();
            }
            _ => panic!("unexpected field"),
        }
        let rejected = serde_json::from_value::<InstanceSummary>(b)
            .map(|s| s.validate().is_err())
            .unwrap_or(true);
        assert!(rejected, "{key}");
    }
}
#[test]
#[ignore = "requires actual private packet/model/preset/decoder audit/source joins"]
fn actual_source_association_and_all_source_roles_reject_tamper() {
    let input = source_input();
    let packet = Arc::clone(&input.packet);
    let source = SourceInstance::seal_shore_draw(input.clone()).unwrap();
    assert!(Arc::ptr_eq(&packet, &source.shared_packet_bytes()));
    assert_eq!(sha256(source.source_banks()), SOURCE_BANK_SHA);
    assert_eq!(source.vertices(), input.raw_vertices.as_ref());
    assert_eq!(source.whole_indices(), input.whole_indices.as_ref());
    assert!(
        source
            .validate_source_banks(&packet[228615084..228658092])
            .is_err()
    );
    for role in 0..9 {
        let mut b = input.clone();
        match role {
            0 => b.original_model = changed(&b.original_model, 0),
            1 => b.original_preset = changed(&b.original_preset, 0),
            2 => b.original_selection = changed(&b.original_selection, 0),
            3 => b.declaration_audit = changed(&b.declaration_audit, 0),
            4 => b.material_audit = changed(&b.material_audit, 0),
            5 => b.actual_source_join_audit = changed(&b.actual_source_join_audit, 0),
            6 => b.raw_vertices = changed(&b.raw_vertices, 0),
            7 => {
                let mut v = b.whole_indices.to_vec();
                v[0] ^= 1;
                b.whole_indices = v.into()
            }
            8 => b.packet = Arc::from(&input.packet[..100]),
            _ => unreachable!(),
        };
        assert!(
            SourceInstance::seal_shore_draw(b).is_err(),
            "role{role}"
        );
    }
    for field in 0..5 {
        let mut b = input.clone();
        match field {
            0 => b.mesh_index = 1,
            1 => b.group_index = 1,
            2 => b.group_first_index = 3,
            3 => b.group_index_count = 879,
            4 => b.material_index = 1,
            _ => unreachable!(),
        };
        assert!(SourceInstance::seal_shore_draw(b).is_err());
    }
    // A physical packet modification cannot be authenticated by a forged label/summary.
    let mut b = input.clone();
    b.packet = changed(&b.packet, 228715212);
    assert!(SourceInstance::seal_shore_draw(b).is_err());
}
fn upload_input() -> OwnedUnitInput {
    let v: serde_json::Value = serde_json::from_slice(
        &fs::read(
            std::env::var_os("D2R_ROCK_INSTANCE_UPLOAD")
                .expect("real Rust selected-instance exporter manifest"),
        )
        .unwrap(),
    )
    .unwrap();
    let read = |s: &str| -> Arc<[u8]> { fs::read(v[s].as_str().unwrap()).unwrap().into() };
    OwnedUnitInput {
        t4: read("t4"),
        t5: read("t5"),
        source_unit64: read("source_unit64"),
        t8: read("t8"),
        source_banks: read("source_banks"),
        final_banks: read("final_banks"),
        source_epoch: v["source_epoch"].as_u64().unwrap(),
        cohort: v["cohort"].as_str().unwrap().into(),
        frame: serde_json::from_value(v["frame"].clone()).unwrap(),
        views: serde_json::from_value(v["views"].clone()).unwrap(),
        null_images: serde_json::from_value(v["null_images"].clone()).unwrap(),
    }
}
#[test]
#[ignore = "requires actual normal selected source46 Rust loader/frame exporter"]
fn actual_instance_upload_reuses_every_original_unit_frame_guard() {
    let source = Arc::new(SourceInstance::seal_shore_draw(source_input()).unwrap());
    let input = upload_input();
    assert!(UnitWitness::seal(input.clone()).is_err());
    let w = InstanceWitness::seal(Arc::clone(&source), input.clone()).unwrap();
    assert_eq!(
        w.unit().summary().source_instance.as_ref(),
        Some(source.summary())
    );
    assert_eq!(source.frame_cohort(&input).unwrap(), input.cohort);
    assert!(std::ptr::eq(
        w.unit().source_instance().unwrap(),
        source.as_ref()
    ));
    for role in 0..8 {
        let mut b = input.clone();
        match role {
            0 => b.t4 = vec![0; 4].into(),
            1 => b.t5 = changed(&b.t5, 16),
            2 => b.t8 = vec![0; 160].into(),
            3 => b.source_unit64 = changed(&b.source_unit64, 0),
            4 => b.source_banks = changed(&b.source_banks, 0),
            5 => b.final_banks = changed(&b.final_banks, 24 * 1536 + 1372),
            6 => b.source_epoch = 0,
            7 => b.views[0].source_num_elements += 1,
            _ => unreachable!(),
        };
        if let Ok(c) = source.frame_cohort(&b) {
            b.cohort = c;
        }
        assert!(
            InstanceWitness::seal(Arc::clone(&source), b).is_err(),
            "role{role}"
        );
    }
    for n in 0..16 {
        let mut b = input.clone();
        b.frame.view[n] += 0.25;
        b.cohort = source.frame_cohort(&b).unwrap();
        assert!(InstanceWitness::seal(Arc::clone(&source), b).is_err());
    }
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0] {
        let mut b = input.clone();
        b.frame.seconds = value;
        if let Ok(c) = source.frame_cohort(&b) {
            b.cohort = c;
        }
        assert!(InstanceWitness::seal(Arc::clone(&source), b).is_err());
    }
    for at in [0, 32, 63] {
        let mut b = input.clone();
        b.t8 = changed(&b.t8, at);
        b.cohort = source.frame_cohort(&b).unwrap();
        assert!(InstanceWitness::seal(Arc::clone(&source), b).is_err());
    }
    for bank in [0, 16, 3, 17, 10, 24] {
        let mut b = input.clone();
        b.final_banks = changed(&b.final_banks, bank * 1536 + 44);
        b.cohort = source.frame_cohort(&b).unwrap();
        assert!(InstanceWitness::seal(Arc::clone(&source), b).is_err());
    }
}
#[test]
#[ignore = "requires actual source46 frame export and canonical original source23 programs"]
fn normal_instance_convert_cache_pair_and_program_bytes_are_unchanged() {
    use crate::compiler::Stage;
    let source = Arc::new(SourceInstance::seal_shore_draw(source_input()).unwrap());
    let input = upload_input();
    let w = InstanceWitness::seal(Arc::clone(&source), input.clone()).unwrap();
    let old: PathBuf = std::env::var_os("D2R_STANDARD_ROCK_UNIT_PROBE")
        .unwrap()
        .into();
    let cache: PathBuf = std::env::var_os("D2R_ROCK_INSTANCE_CACHE").unwrap().into();
    assert!(!cache.exists());
    let receipt: serde_json::Value =
        serde_json::from_slice(&fs::read(old.join("receipt.json")).unwrap()).unwrap();
    let mut stages = vec![];
    for (n, stage) in [Stage::Vertex, Stage::Fragment].into_iter().enumerate() {
        let oldid: crate::cache::CacheIdentity =
            serde_json::from_value(receipt["stages"][n]["identity"].clone()).unwrap();
        let p = unit::profile(stage);
        let raw = fs::read(old.join(format!("{}-translated.spv", stage.name()))).unwrap();
        let (a, b) = unit::convert(&raw, &p, w.unit(), &oldid.options).unwrap();
        let id = crate::cache::CacheIdentity::original_standard_rock_instance_wgsl(
            &p,
            &oldid.compiler,
            &raw,
            &oldid.options,
            &w,
        )
        .unwrap();
        assert_ne!(id.key().unwrap(), oldid.key().unwrap());
        assert_eq!(
            b,
            fs::read(old.join(format!("{}-lowered.spv", stage.name()))).unwrap()
        );
        assert_eq!(
            a.wgsl,
            fs::read_to_string(old.join(format!("{}.wgsl", stage.name()))).unwrap()
        );
        crate::cache::store(&cache, &id, &a, &b).unwrap();
        let (aa, bb) = crate::cache::load(&cache, &id).unwrap().unwrap();
        validate_cached_for_witness(&id, &aa, &bb, &w).unwrap();
        let mut bad = id.clone();
        bad.standard_rock_unit_input
            .as_mut()
            .unwrap()
            .source_instance
            .as_mut()
            .unwrap()
            .selection = 44;
        assert!(bad.key().is_err());
        let mut bad = id.clone();
        bad.standard_rock_unit_input
            .as_mut()
            .unwrap()
            .source_instance = None;
        assert!(crate::cache::validate(&bad, &a, &b).is_err());
        let mut changed = input.clone();
        changed.source_epoch += 1;
        let other = InstanceWitness::seal(Arc::clone(&source), changed).unwrap();
        assert!(validate_cached_for_witness(&id, &a, &b, &other).is_err());
        let mut bad = a.clone();
        bad.wgsl.push_str("\n// changed source text\n");
        bad.wgsl_sha256 = sha256(bad.wgsl.as_bytes());
        assert!(validate_cached_for_witness(&id, &bad, &b, &w).is_err());
        for at in [0, 20, 100, 256] {
            let mut wrong = raw.clone();
            wrong[at] ^= 1;
            assert!(unit::convert(&wrong, &p, w.unit(), &oldid.options).is_err());
        }
        stages.push((a, b, id));
    }
    let (v, vb, vi) = &stages[0];
    let (p, pb, pi) = &stages[1];
    let (pair, _) = crate::link::link_original_pair(v, p, vb, pb, vi, pi, "triangle-list").unwrap();
    assert_eq!(pair.vertex_wgsl, v.wgsl);
    let mut changed = input.clone();
    changed.source_epoch += 1;
    let other = InstanceWitness::seal(source, changed).unwrap();
    let mut otherid = pi.clone();
    otherid.standard_rock_unit_input = Some(other.unit().summary().clone());
    assert!(crate::link::link_original_pair(v, p, vb, pb, vi, &otherid, "triangle-list").is_err());
}
