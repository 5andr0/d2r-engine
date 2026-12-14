use crate::{ShaderError, compiler::Stage, water};
#[test]
fn water_profile_and_explicit_inputs_reject_unknowns() {
    for stage in [Stage::Vertex, Stage::Fragment] {
        let p = water::profile(stage);
        assert!(water::is_water(&p));
        let mut q = p.clone();
        q.offset += 1;
        assert!(!water::is_water(&q));
        let o = crate::ConversionOptions {
            r32_uint_bindings: vec![],
            draw_base_instance: None,
            triangle_list_only: true,
        };
        let input = water::WaterInputs {
            revision: water::INPUT_REVISION.into(),
            host_profile: "SourceWater45-constructor-light-views-explicit-null".into(),
            stage,
            views: vec![],
            null_images: vec![],
        };
        assert!(water::convert(&[], &q, &input, &o).is_err());
        for n in 0..64 {
            assert!(water::convert(&vec![0; n], &p, &input, &o).is_err())
        }
    }
}
#[test]
fn point_size_extinst_literal_is_not_an_id_but_operands_are() {
    use crate::lower::Instruction;
    let make = |operand: u32| {
        let mut w = vec![0x07230203, 0x10000, 0, 100, 0];
        for (op, a) in [
            (71, vec![50, 11, 1]),
            (22, vec![5, 32]),
            (32, vec![6, 3, 5]),
            (59, vec![6, 50, 3]),
            (43, vec![5, 7, 0x3f800000]),
            (54, vec![1, 10, 0, 9]),
            (12, vec![5, 12, 8, 50, operand, 7, 7]),
            (62, vec![50, 7]),
            (253, vec![]),
            (56, vec![]),
        ] {
            Instruction::new(op, a).emit(&mut w)
        }
        w.into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>()
    };
    assert!(crate::topology::lower_point_size(&make(7), true).is_ok());
    assert!(matches!(
        crate::topology::lower_point_size(&make(50), true),
        Err(ShaderError::Unsupported(_))
    ));
    assert!(crate::topology::lower_point_size(&make(7), false).is_err());
}
#[test]
#[ignore = "requires exact original Water CPU products"]
fn original_water_whole_pair_and_capability_cache() {
    let base = std::path::PathBuf::from(
        std::env::var_os("D2R_WATER_TEST_PROBE").expect("D2R_WATER_TEST_PROBE"),
    );
    let receipt: serde_json::Value =
        serde_json::from_slice(&std::fs::read(base.join("receipt.json")).unwrap()).unwrap();
    let mut cases = vec![];
    for stage in [Stage::Vertex, Stage::Fragment] {
        let p = water::profile(stage);
        let case = &receipt["stages"][if stage == Stage::Vertex { 0 } else { 1 }];
        let inputs: water::WaterInputs = serde_json::from_value(case["inputs"].clone()).unwrap();
        inputs.validate(stage).unwrap();
        let id: crate::cache::CacheIdentity =
            serde_json::from_value(case["identity"].clone()).unwrap();
        let data = std::fs::read(base.join(format!("{}-translated.spv", stage.name()))).unwrap();
        let (a, b) = water::convert(&data, &p, &inputs, &id.options).unwrap();
        crate::cache::validate(&id, &a, &b).unwrap();
        assert_eq!(
            b,
            std::fs::read(base.join(format!("{}-lowered.spv", stage.name()))).unwrap()
        );
        assert_eq!(
            a.wgsl,
            std::fs::read_to_string(base.join(format!("{}.wgsl", stage.name()))).unwrap()
        );
        for n in 0..256 {
            let mut altered = data.clone();
            altered[n % data.len()] ^= 1;
            assert!(water::convert(&altered, &p, &inputs, &id.options).is_err());
        }
        let mut bad = id.clone();
        bad.water_inputs = None;
        assert!(bad.key().is_err());
        let mut bad = id.clone();
        bad.typed_buffer_views.clear();
        if stage == Stage::Fragment {
            assert!(bad.key().is_err())
        }
        let value = serde_json::to_value(&inputs).unwrap();
        let mut bad = value.clone();
        bad["unknown"] = true.into();
        assert!(serde_json::from_value::<water::WaterInputs>(bad).is_err());
        for field in ["revision", "host_profile"] {
            let mut bad = value.clone();
            bad[field] = "unknown".into();
            assert!(
                serde_json::from_value::<water::WaterInputs>(bad)
                    .unwrap()
                    .validate(stage)
                    .is_err()
            );
        }
        if stage == Stage::Fragment {
            for index in 0..inputs.null_images.len() {
                let fixture = serde_json::to_value(&inputs.null_images[index]).unwrap();
                for (field, old) in fixture.as_object().unwrap() {
                    let mut bad = fixture.clone();
                    bad[field] = match old {
                        serde_json::Value::String(s) => serde_json::json!(format!("{s}!")),
                        serde_json::Value::Number(n) => serde_json::json!(n.as_u64().unwrap() + 1),
                        serde_json::Value::Bool(b) => serde_json::json!(!b),
                        _ => panic!("fixture shape"),
                    };
                    let bad =
                        serde_json::from_value::<crate::null_srv::NullSrvFixture>(bad).unwrap();
                    assert!(bad.validate().is_err(), "{field}");
                }
            }
            for index in 0..inputs.views.len() {
                let mut bad = inputs.clone();
                bad.views[index].source_num_elements += 1;
                assert!(bad.validate(stage).is_err())
            }
            let mut bad = a.clone();
            bad.water_null_lowerings[0].operations[0].original_result_id += 1;
            assert!(crate::cache::validate(&id, &bad, &b).is_err());
        }
        cases.push((a, b, id));
    }
    let (v, vl, vi) = &cases[0];
    let (p, pl, pi) = &cases[1];
    let (pair, linked) =
        crate::link::link_original_pair(v, p, vl, pl, vi, pi, "triangle-list").unwrap();
    assert_eq!(pair.consumed_varyings, 5);
    assert!(pair.copied.is_empty());
    assert_eq!(linked, *vl);
    assert_eq!(pair.key, receipt["pair"]["key"]);
    assert!(crate::link::link_original_pair(v, p, vl, pl, vi, pi, "point-list").is_err());
}
