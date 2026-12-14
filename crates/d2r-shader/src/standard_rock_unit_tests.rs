use crate::{compiler::Stage, standard_rock_unit as u};
#[test]
fn strict_unit_is_distinct_and_unknown_program_rejects() {
    for stage in [Stage::Vertex, Stage::Fragment] {
        let p = u::profile(stage);
        assert!(u::is_profile(&p));
        assert!(!crate::standard_rock::is_standard_rock(&p));
        let mut q = p.clone();
        q.offset += 1;
        assert!(!u::is_profile(&q));
    }
    assert_ne!(u::REVISION, crate::standard_rock::INPUT_REVISION);
    assert_ne!(u::REMAP_REVISION, crate::standard_rock::REMAP_REVISION);
}
fn inputs() -> u::OwnedUnitInput {
    let path =
        std::env::var_os("D2R_STANDARD_ROCK_UNIT_INPUTS").expect("D2R_STANDARD_ROCK_UNIT_INPUTS");
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let read =
        |s: &str| -> std::sync::Arc<[u8]> { std::fs::read(v[s].as_str().unwrap()).unwrap().into() };
    u::OwnedUnitInput {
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
fn cohort(i: &mut u::OwnedUnitInput) {
    let mut b = b"retained-rock22-sourcebank45-authored-frame-v1\0".to_vec();
    b.extend_from_slice(&i.source_banks);
    b.extend_from_slice(&i.final_banks);
    b.extend_from_slice(&i.t8);
    b.extend_from_slice(&serde_json::to_vec(&i.frame).unwrap());
    i.cohort = crate::sha256(&b)
}
fn changed(b: &std::sync::Arc<[u8]>, n: usize) -> std::sync::Arc<[u8]> {
    let mut v = b.to_vec();
    v[n] ^= 1;
    v.into()
}
#[test]
#[ignore = "requires actual owned renderer CPU UNIT export"]
fn actual_owned_unit_bytes_frame_descriptors_and_negative_domains() {
    let original = inputs();
    let w = u::UnitWitness::seal(original.clone()).unwrap();
    assert_eq!(w.upload_bytes().t4.as_ref(), [0, 0, 0, 1]);
    for n in 0..4 {
        let mut i = original.clone();
        i.t4 = changed(&i.t4, n);
        assert!(u::UnitWitness::seal(i).is_err());
    }
    let mut i = original.clone();
    i.t4 = vec![0; 4].into();
    assert!(u::UnitWitness::seal(i).is_err());
    for n in 0..1024 {
        let mut i = original.clone();
        i.t5 = changed(&i.t5, n);
        assert!(u::UnitWitness::seal(i).is_err());
    }
    for n in 0..64 {
        let mut i = original.clone();
        i.source_unit64 = changed(&i.source_unit64, n);
        assert!(u::UnitWitness::seal(i).is_err());
        let mut i = original.clone();
        i.t8 = changed(&i.t8, n);
        cohort(&mut i);
        assert!(u::UnitWitness::seal(i).is_err());
    }
    for length in [0, 4, 48, 63, 65, 160] {
        let mut i = original.clone();
        i.t8 = vec![0; length].into();
        cohort(&mut i);
        assert!(u::UnitWitness::seal(i).is_err());
    }
    for n in [0, 4, 1535, 1536, 43007] {
        let mut i = original.clone();
        i.source_banks = changed(&i.source_banks, n);
        cohort(&mut i);
        assert!(u::UnitWitness::seal(i).is_err());
    }
    for n in [
        20,
        1536,
        3 * 1536 + 80,
        17 * 1536 + 80,
        3 * 1536 + 336,
        17 * 1536 + 464,
        10 * 1536 + 44,
        24 * 1536 + 44,
        24 * 1536 + 1372,
        24 * 1536 + 1388,
        16 * 1536 + 320,
    ] {
        let mut i = original.clone();
        i.final_banks = changed(&i.final_banks, n);
        cohort(&mut i);
        assert!(u::UnitWitness::seal(i).is_err(), "final byte {n}");
    }
    for n in 0..16 {
        let mut i = original.clone();
        i.frame.view[n] += 0.25;
        cohort(&mut i);
        assert!(u::UnitWitness::seal(i).is_err());
        let mut i = original.clone();
        i.frame.projection[n] += 0.25;
        cohort(&mut i);
        assert!(u::UnitWitness::seal(i).is_err());
    }
    let mut i = original.clone();
    i.source_epoch = 0;
    assert!(u::UnitWitness::seal(i).is_err());
    let mut i = original.clone();
    i.cohort = "0".repeat(64);
    assert!(u::UnitWitness::seal(i).is_err());
    let mut i = original.clone();
    i.frame.seconds = 1.;
    cohort(&mut i);
    assert!(u::UnitWitness::seal(i).is_err());
    for n in 0..original.null_images.len() {
        let value = serde_json::to_value(&original.null_images[n]).unwrap();
        for (field, v) in value.as_object().unwrap() {
            let mut mutated = value.clone();
            mutated[field] = match v {
                serde_json::Value::Bool(x) => (!x).into(),
                serde_json::Value::Number(x) => (x.as_u64().unwrap() + 1).into(),
                _ => "unrecognized".into(),
            };
            let mut i = original.clone();
            i.null_images[n] = serde_json::from_value(mutated).unwrap();
            assert!(u::UnitWitness::seal(i).is_err(), "descriptor {n}/{field}");
        }
    }
    for n in 0..original.views.len() {
        for field in [
            "source_first_element",
            "source_num_elements",
            "source_stride_bytes",
            "source_resource_bytes",
            "binding",
            "group",
        ] {
            let mut v = serde_json::to_value(&original.views[n]).unwrap();
            v[field] = (v[field].as_u64().unwrap() + 1).into();
            let mut i = original.clone();
            i.views[n] = serde_json::from_value(v).unwrap();
            assert!(u::UnitWitness::seal(i).is_err());
        }
    }
    for n in 0..12 {
        let mut i = original.clone();
        i.null_images.remove(n);
        assert!(u::UnitWitness::seal(i).is_err());
    }
    // Safe aliases cannot change already retained immutable witness bytes.
    let mut alias = original.t4.clone();
    std::sync::Arc::make_mut(&mut alias)[0] = 3;
    assert_eq!(w.upload_bytes().t4.as_ref(), [0, 0, 0, 1]);
}
#[test]
#[ignore = "requires original strict UNIT CPU products"]
fn whole_original_unit_pair_cache_link_and_mutations() {
    let base = std::path::PathBuf::from(std::env::var_os("D2R_STANDARD_ROCK_UNIT_PROBE").unwrap());
    let receipt: serde_json::Value =
        serde_json::from_slice(&std::fs::read(base.join("receipt.json")).unwrap()).unwrap();
    let w = u::UnitWitness::seal(inputs()).unwrap();
    let mut stages = vec![];
    for (n, stage) in [Stage::Vertex, Stage::Fragment].into_iter().enumerate() {
        let id: crate::cache::CacheIdentity =
            serde_json::from_value(receipt["stages"][n]["identity"].clone()).unwrap();
        let raw = std::fs::read(base.join(format!("{}-translated.spv", stage.name()))).unwrap();
        let (a, b) = u::convert(&raw, &u::profile(stage), &w, &id.options).unwrap();
        u::validate_cached_for_witness(&id, &a, &b, &w).unwrap();
        assert_eq!(
            b,
            std::fs::read(base.join(format!("{}-lowered.spv", stage.name()))).unwrap()
        );
        assert_eq!(
            a.wgsl,
            std::fs::read_to_string(base.join(format!("{}.wgsl", stage.name()))).unwrap()
        );
        for at in 0..256 {
            let mut bad = raw.clone();
            bad[at] ^= 1;
            assert!(u::convert(&bad, &u::profile(stage), &w, &id.options).is_err());
        }
        let mut wrong_profile = u::profile(stage);
        wrong_profile.offset += 1;
        assert!(
            crate::cache::CacheIdentity::original_standard_rock_unit_wgsl(
                &wrong_profile,
                &id.compiler,
                &raw,
                &id.options,
                &w
            )
            .is_err()
        );
        let mut missing = id.clone();
        missing.standard_rock_unit_input = None;
        assert!(missing.key().is_err());
        let mut mixed = id.clone();
        mixed.source_profile = crate::standard_rock::PROFILE_ID.into();
        assert!(mixed.key().is_err());
        let mut other = inputs();
        other.source_epoch += 1;
        let other = u::UnitWitness::seal(other).unwrap();
        assert!(u::validate_cached_for_witness(&id, &a, &b, &other).is_err());
        let changed = crate::cache::CacheIdentity::original_standard_rock_unit_wgsl(
            &u::profile(stage),
            &id.compiler,
            &raw,
            &id.options,
            &other,
        )
        .unwrap();
        assert_ne!(changed.key().unwrap(), id.key().unwrap());
        let mut bad = a.clone();
        bad.standard_rock_unit_lowering = None;
        assert!(crate::cache::validate(&id, &bad, &b).is_err());
        let mut bad = a.clone();
        bad.standard_rock_unit_lowering
            .as_mut()
            .unwrap()
            .unobserved_semantics = "native zero guarantee".into();
        assert!(crate::cache::validate(&id, &bad, &b).is_err());
        if stage == Stage::Fragment {
            let r = a.standard_rock_unit_lowering.as_ref().unwrap();
            assert_eq!(
                r.compatible_null_results
                    .iter()
                    .map(|x| x.operations.len())
                    .sum::<usize>(),
                64
            );
            assert_eq!(
                r.unobserved_mismatched_array_results
                    .iter()
                    .map(|x| x.operations.len())
                    .sum::<usize>(),
                8
            );
            let mut bad = a.clone();
            bad.standard_rock_unit_lowering
                .as_mut()
                .unwrap()
                .unobserved_mismatched_array_results[0]
                .operations[0]
                .original_result_id += 1;
            assert!(crate::cache::validate(&id, &bad, &b).is_err());
        }
        stages.push((a, b, id));
    }
    let (v, vb, vi) = &stages[0];
    let (p, pb, pi) = &stages[1];
    let (pair, linked) =
        crate::link::link_original_pair(v, p, vb, pb, vi, pi, "triangle-list").unwrap();
    assert_eq!(&linked, vb);
    assert_eq!(pair.consumed_varyings, 4);
    assert_eq!(pair.identity.link_revision, crate::link::UNIT_LINK_REVISION);
    assert!(pair.copied.is_empty());
    assert!(crate::link::link_original_pair(v, p, vb, pb, vi, pi, "point-list").is_err());
}

#[test]
#[ignore = "requires validator-valid wrong-program controls"]
fn validator_valid_wrong_original_and_lowered_programs_reject() {
    let base = std::path::PathBuf::from(std::env::var_os("D2R_STANDARD_ROCK_UNIT_PROBE").unwrap());
    let receipt: serde_json::Value =
        serde_json::from_slice(&std::fs::read(base.join("receipt.json")).unwrap()).unwrap();
    let id: crate::cache::CacheIdentity =
        serde_json::from_value(receipt["stages"][1]["identity"].clone()).unwrap();
    let artifact: crate::ConvertedShader =
        serde_json::from_slice(&std::fs::read(base.join("ps-artifact.json")).unwrap()).unwrap();
    let w = u::UnitWitness::seal(inputs()).unwrap();
    let cases: serde_json::Value = serde_json::from_slice(
        &std::fs::read(std::env::var_os("D2R_STANDARD_ROCK_UNIT_MUTANTS").unwrap()).unwrap(),
    )
    .unwrap();
    assert!(cases.as_array().unwrap().len() >= 6);
    for c in cases.as_array().unwrap() {
        assert_eq!(c["validator_exit"], 0);
        let data = std::fs::read(c["path"].as_str().unwrap()).unwrap();
        if c["role"] == "raw" {
            assert!(u::convert(&data, &u::profile(Stage::Fragment), &w, &id.options).is_err());
        } else {
            let mut bad = artifact.clone();
            bad.lowered_sha256 = crate::sha256(&data);
            assert!(u::validate_cached_for_witness(&id, &bad, &data, &w).is_err());
        }
    }
}

#[test]
#[ignore = "requires independently authored valid WGSL math mutation"]
fn strict_cache_rejects_rehashed_valid_wgsl_math_mutation() {
    let base = std::path::PathBuf::from(std::env::var_os("D2R_STANDARD_ROCK_UNIT_PROBE").unwrap());
    let receipt: serde_json::Value =
        serde_json::from_slice(&std::fs::read(base.join("receipt.json")).unwrap()).unwrap();
    let id: crate::cache::CacheIdentity =
        serde_json::from_value(receipt["stages"][1]["identity"].clone()).unwrap();
    let mutation: crate::ConvertedShader = serde_json::from_slice(
        &std::fs::read(std::env::var_os("D2R_STANDARD_ROCK_UNIT_WGSL_MUTANT").unwrap()).unwrap(),
    )
    .unwrap();
    let mut bad: crate::ConvertedShader =
        serde_json::from_slice(&std::fs::read(base.join("ps-artifact.json")).unwrap()).unwrap();
    bad.wgsl = mutation.wgsl;
    bad.wgsl_sha256 = mutation.wgsl_sha256;
    assert_eq!(crate::sha256(bad.wgsl.as_bytes()), bad.wgsl_sha256);
    let module = naga::front::wgsl::parse_str(&bad.wgsl).unwrap();
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .unwrap();
    let lowered = std::fs::read(base.join("ps-lowered.spv")).unwrap();
    let w = u::UnitWitness::seal(inputs()).unwrap();
    assert!(
        u::validate_cached_for_witness(&id, &bad, &lowered, &w).is_err(),
        "rehashed changed WGSL arithmetic must not inherit source-program admission"
    );
}
