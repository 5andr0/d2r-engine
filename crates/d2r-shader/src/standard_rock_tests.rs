use crate::{compiler::Stage, standard_rock as rock};
#[test]
fn standard_rock_profile_requires_explicit_source_views() {
    for stage in [Stage::Vertex, Stage::Fragment] {
        let p = rock::profile(stage);
        assert!(rock::is_standard_rock(&p));
        assert!(!crate::actor::is_actor(&p));
        assert!(!crate::water::is_water(&p));
        let mut q = p.clone();
        q.offset += 1;
        assert!(!rock::is_standard_rock(&q));
        let input = rock::Inputs {
            revision: rock::INPUT_REVISION.into(),
            host_profile: "SourceBank45-explicit-unit-record-views-null39-only".into(),
            stage,
            views: vec![],
            null_images: vec![],
        };
        assert_eq!(input.validate(stage).is_ok(), stage == Stage::Vertex);
        let o = crate::ConversionOptions {
            r32_uint_bindings: vec![],
            draw_base_instance: None,
            triangle_list_only: true,
        };
        for n in 0..100 {
            assert!(rock::convert(&vec![0; n], &p, &input, &o).is_err());
        }
    }
}
#[test]
#[ignore = "requires original Standard rock CPU products"]
fn original_standard_rock_whole_pair_cache_and_capability_guards() {
    let base = std::path::PathBuf::from(
        std::env::var_os("D2R_STANDARD_ROCK_TEST_PROBE").expect("D2R_STANDARD_ROCK_TEST_PROBE"),
    );
    let receipt: serde_json::Value =
        serde_json::from_slice(&std::fs::read(base.join("receipt.json")).unwrap()).unwrap();
    let mut linked = vec![];
    for (index, stage) in [Stage::Vertex, Stage::Fragment].into_iter().enumerate() {
        let case = &receipt["stages"][index];
        let p = rock::profile(stage);
        let inputs: rock::Inputs = serde_json::from_value(case["inputs"].clone()).unwrap();
        let id: crate::cache::CacheIdentity =
            serde_json::from_value(case["identity"].clone()).unwrap();
        let raw = std::fs::read(base.join(format!("{}-translated.spv", stage.name()))).unwrap();
        let (a, b) = rock::convert(&raw, &p, &inputs, &id.options).unwrap();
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
            let mut bad = raw.clone();
            bad[n] ^= 1;
            assert!(rock::convert(&bad, &p, &inputs, &id.options).is_err());
        }
        let mut bad = id.clone();
        bad.standard_rock_inputs = None;
        assert!(bad.key().is_err());
        let mut bad = id.clone();
        bad.source_profile = crate::water::PROFILE_ID.into();
        assert!(bad.key().is_err());
        let mut bad = id.clone();
        bad.options.triangle_list_only = false;
        assert!(bad.key().is_err());
        let mut opts = id.options.clone();
        opts.draw_base_instance = Some(crate::draw::DrawBaseInstanceBinding {
            group: 0,
            binding: 127,
        });
        assert!(rock::convert(&raw, &p, &inputs, &opts).is_err());
        if stage == Stage::Fragment {
            let fixture = serde_json::to_value(&inputs.null_images[0]).unwrap();
            for (field, value) in fixture.as_object().unwrap() {
                let mut v = fixture.clone();
                v[field] = match value {
                    serde_json::Value::Bool(x) => (!x).into(),
                    serde_json::Value::Number(x) => (x.as_u64().unwrap() + 1).into(),
                    _ => "unknown".into(),
                };
                let f: crate::null_srv::NullSrvFixture = serde_json::from_value(v).unwrap();
                assert!(rock::validate_null(&f).is_err(), "{field}");
            }
            for n in 0..3 {
                let mut bad = inputs.clone();
                bad.views[n].source_num_elements += 1;
                assert!(bad.validate(stage).is_err());
            }
            let mut bad = inputs.clone();
            bad.null_images[0].binding = 62;
            assert!(bad.validate(stage).is_err()); // no array30 fallback
            let mut bad = a.clone();
            bad.standard_rock_relational = None;
            assert!(crate::cache::validate(&id, &bad, &b).is_err());
            let mut bad = a.clone();
            bad.standard_rock_relational
                .as_mut()
                .unwrap()
                .original_operand += 1;
            assert!(crate::cache::validate(&id, &bad, &b).is_err());
            let mut bad = a.clone();
            bad.standard_rock_null_lowerings.clear();
            assert!(crate::cache::validate(&id, &bad, &b).is_err());
            let mut bad = b.clone();
            bad[20] ^= 1;
            let mut ab = a.clone();
            ab.lowered_sha256 = crate::sha256(&bad);
            assert!(crate::cache::validate(&id, &ab, &bad).is_err());
            let signed = std::fs::read(base.join("ps-signed.spv")).unwrap();
            for n in 0..256 {
                let mut bad = signed.clone();
                bad[n] ^= 1;
                assert!(crate::standard_rock_relational::lower(&bad).is_err());
            }
        }
        linked.push((a, b, id));
    }
    let (v, vb, vi) = &linked[0];
    let (p, pb, pi) = &linked[1];
    let (pair, b) = crate::link::link_original_pair(v, p, vb, pb, vi, pi, "triangle-list").unwrap();
    assert_eq!(b, *vb);
    assert_eq!(pair.consumed_varyings, 4);
    assert!(pair.copied.is_empty());
    assert!(crate::link::link_original_pair(v, p, vb, pb, vi, pi, "point-list").is_err());
}
