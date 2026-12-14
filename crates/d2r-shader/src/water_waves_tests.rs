use crate::{compiler::Stage, water_waves as waves};
#[test]
fn waves_strict_profile_never_defaults_missing_null_inputs() {
    for stage in [Stage::Vertex, Stage::Fragment] {
        let p = waves::profile(stage);
        assert!(waves::is_profile(&p));
        assert!(!crate::water::is_water(&p));
        let input = waves::Inputs {
            revision: waves::REVISION.into(),
            host_profile: "Waves26-isolated-typed-null-resource-fixture".into(),
            stage,
            images: vec![],
            buffers: vec![],
        };
        if stage == Stage::Fragment {
            assert!(input.validate(stage).is_err())
        }
        let options = crate::ConversionOptions {
            r32_uint_bindings: vec![],
            draw_base_instance: None,
            triangle_list_only: true,
        };
        for n in 0..64 {
            assert!(waves::convert(&vec![0; n], &p, &input, &options).is_err())
        }
    }
}
#[test]
#[ignore = "requires exact strict Waves26 original CPU products"]
fn original_waves_pair_null_domain_cache_and_old_source_distinction() {
    let base = std::path::PathBuf::from(
        std::env::var_os("D2R_WAVES_TEST_PROBE").expect("D2R_WAVES_TEST_PROBE"),
    );
    let r: serde_json::Value =
        serde_json::from_slice(&std::fs::read(base.join("receipt.json")).unwrap()).unwrap();
    let mut cases = vec![];
    for (index, stage) in [Stage::Vertex, Stage::Fragment].into_iter().enumerate() {
        let p = waves::profile(stage);
        let case = &r["cases"][index];
        let inputs: waves::Inputs = serde_json::from_value(case["input"].clone()).unwrap();
        let identity: crate::cache::CacheIdentity =
            serde_json::from_value(case["identity"].clone()).unwrap();
        let raw = std::fs::read(base.join(format!("{}-translated.spv", stage.name()))).unwrap();
        let (a, b) = waves::convert(&raw, &p, &inputs, &identity.options).unwrap();
        crate::cache::validate(&identity, &a, &b).unwrap();
        assert_eq!(
            b,
            std::fs::read(base.join(format!("{}-lowered.spv", stage.name()))).unwrap()
        );
        assert_eq!(
            a.wgsl,
            std::fs::read_to_string(base.join(format!("{}.wgsl", stage.name()))).unwrap()
        );
        for n in 0..256 {
            let mut bad = raw.clone();
            bad[n % raw.len()] ^= 1;
            assert!(waves::convert(&bad, &p, &inputs, &identity.options).is_err())
        }
        let mut bad = identity.clone();
        bad.water_waves_inputs = None;
        assert!(bad.key().is_err());
        let mut bad = identity.clone();
        bad.source_profile = crate::water::PROFILE_ID.into();
        assert!(bad.key().is_err());
        let mut bad = a.clone();
        bad.water_waves_lowering = None;
        assert!(crate::cache::validate(&identity, &bad, &b).is_err());
        let v = serde_json::to_value(&inputs).unwrap();
        let mut bad = v.clone();
        bad["unknown"] = true.into();
        assert!(serde_json::from_value::<waves::Inputs>(bad).is_err());
        for field in ["revision", "host_profile"] {
            let mut bad = v.clone();
            bad[field] = "unknown".into();
            assert!(
                serde_json::from_value::<waves::Inputs>(bad)
                    .unwrap()
                    .validate(stage)
                    .is_err()
            )
        }
        if stage == Stage::Fragment {
            for (array, n) in [("images", 9), ("buffers", 3)] {
                for at in 0..n {
                    let value = v[array][at].clone();
                    for (field, old) in value.as_object().unwrap() {
                        let mut bad = v.clone();
                        bad[array][at][field] = match old {
                            serde_json::Value::String(s) => serde_json::json!(format!("{s}!")),
                            serde_json::Value::Number(n) => {
                                serde_json::json!(n.as_u64().unwrap() + 1)
                            }
                            serde_json::Value::Bool(b) => serde_json::json!(!b),
                            _ => panic!("descriptor shape"),
                        };
                        assert!(
                            serde_json::from_value::<waves::Inputs>(bad)
                                .unwrap()
                                .validate(stage)
                                .is_err(),
                            "{array}/{field}"
                        )
                    }
                }
            }
            let report = a.water_waves_lowering.as_ref().unwrap();
            assert_eq!(report.images.len(), 9);
            assert_eq!(report.buffers.as_ref().unwrap().operations.len(), 15);
            assert!(!report.buffers.as_ref().unwrap().query_results_invented);
            assert!(
                !a.layout
                    .resources
                    .iter()
                    .any(|x| [36, 37, 40, 75].contains(&x.binding))
            );
            let mut bad = a.clone();
            bad.water_waves_lowering
                .as_mut()
                .unwrap()
                .buffers
                .as_mut()
                .unwrap()
                .operations[0]
                .zero_id += 1;
            assert!(crate::cache::validate(&identity, &bad, &b).is_err());
            let mut bad = inputs.clone();
            bad.buffers.remove(0);
            assert!(bad.validate(stage).is_err());
            let mut bad = inputs.clone();
            bad.images.swap(0, 1);
            assert!(bad.validate(stage).is_err());
        }
        cases.push((a, b, identity));
    }
    let (v, vl, vi) = &cases[0];
    let (p, pl, pi) = &cases[1];
    let (pair, spv) =
        crate::link::link_original_pair(v, p, vl, pl, vi, pi, "triangle-list").unwrap();
    assert_eq!(pair.key, r["pair"]["key"]);
    assert_eq!(spv, *vl);
    assert_eq!(pair.consumed_varyings, 5);
    assert!(pair.executable_instructions_unchanged && pair.copied.is_empty());
    assert!(crate::link::link_original_pair(v, p, vl, pl, vi, pi, "point-list").is_err());
}
