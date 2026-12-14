use crate::{cache::CacheIdentity, display, display_storage};
use std::{fs, path::PathBuf};
#[test]
fn display_profiles_are_exact_and_compute_is_not_fake_graphics() {
    for s in display::DisplayGraphics::ALL {
        let p = display::profile(s);
        display::validate_profile(&p).unwrap();
        let v = serde_json::to_value(&p).unwrap();
        for (key, old) in v.as_object().unwrap() {
            let mut bad = v.clone();
            bad[key] = if old.is_string() {
                serde_json::json!(format!("{}!", old.as_str().unwrap()))
            } else {
                serde_json::json!(old.as_u64().unwrap() + 1)
            };
            if let Ok(q) = serde_json::from_value(bad) {
                assert!(display::validate_profile(&q).is_err(), "{key}")
            }
        }
    }
    let p = display::compute_profile();
    display::validate_compute_profile(&p).unwrap();
    let v = serde_json::to_value(&p).unwrap();
    for (key, old) in v.as_object().unwrap() {
        let mut bad = v.clone();
        bad[key] = if old.is_string() {
            serde_json::json!(format!("{}!", old.as_str().unwrap()))
        } else {
            serde_json::json!(old.as_u64().unwrap() + 1)
        };
        if let Ok(q) = serde_json::from_value(bad) {
            assert!(display::validate_compute_profile(&q).is_err(), "{key}")
        }
    }
    let mut bad = v;
    bad["unknown"] = serde_json::json!(true);
    assert!(serde_json::from_value::<crate::compiler::OriginalComputeProfile>(bad).is_err());
    assert!(
        crate::compiler::extract_compute_original(&p, |_| Ok(vec![0; p.resource_bytes])).is_err()
    );
}
fn corpus() -> (PathBuf, PathBuf, serde_json::Value) {
    let b = PathBuf::from(
        std::env::var_os("D2R_DISPLAY_TEST_PRODUCTS").expect("D2R_DISPLAY_TEST_PRODUCTS"),
    );
    let o = PathBuf::from(
        std::env::var_os("D2R_DISPLAY_TEST_ORIGINAL").expect("D2R_DISPLAY_TEST_ORIGINAL"),
    );
    let r = serde_json::from_slice(&fs::read(b.join("receipt.json")).unwrap()).unwrap();
    (b, o, r)
}
#[test]
#[ignore = "requires exact original display CPU products"]
fn original_compute_format_delta_and_negatives() {
    let (b, o, r) = corpus();
    let id: CacheIdentity = serde_json::from_value(r["compute"]["identity"].clone()).unwrap();
    let a: crate::ConvertedShader =
        serde_json::from_value(r["compute"]["artifact"].clone()).unwrap();
    let view = id.lut_storage_view.clone().unwrap();
    let profile = display::compute_profile();
    let original = fs::read(o.join(&profile.identity).join("translated.spv")).unwrap();
    let (changed, report) = display_storage::lower(&original, &view, &id.compiler).unwrap();
    assert_eq!(report.original_instructions, 2190);
    assert_eq!(report.other_instructions_unchanged, 2188);
    let (h, ins) = crate::lower::parse(&original).unwrap();
    let mut expected = h;
    for mut i in ins {
        if i.op == 17 && i.args == [56] {
            continue;
        }
        if i.op == 25 && i.args[0] == 25 {
            i.args[7] = 2
        }
        i.emit(&mut expected)
    }
    let expected: Vec<u8> = expected.into_iter().flat_map(u32::to_le_bytes).collect();
    assert_eq!(expected, changed);
    let (v, l) = display::convert_compute(&original, &profile, &id.compiler, &view).unwrap();
    assert_eq!(a.wgsl, v.wgsl);
    assert_eq!(
        l,
        fs::read(b.join(&profile.identity).join("lowered.spv")).unwrap()
    );
    crate::cache::validate(&id, &v, &l).unwrap();
    assert_eq!(v.layout.entry_points[0].workgroup_size, Some([8, 8, 8]));
    assert_eq!(v.material_entrypoint_resource_usage.len(), 4);
    assert!(
        v.material_entrypoint_resource_usage
            .iter()
            .all(|u| u.entrypoint_used)
    );
    let value = serde_json::to_value(&view).unwrap();
    for (key, old) in value.as_object().unwrap() {
        let mut bad = value.clone();
        bad[key] = if old.is_string() {
            serde_json::json!(format!("{}!", old.as_str().unwrap()))
        } else {
            serde_json::json!(old.as_u64().unwrap() + 1)
        };
        if let Ok(q) = serde_json::from_value::<display_storage::LutStorageView>(bad) {
            assert!(
                display_storage::lower(&original, &q, &id.compiler).is_err(),
                "{key}"
            )
        }
    }
    let mut bad = value;
    bad["unknown"] = serde_json::json!(true);
    assert!(serde_json::from_value::<display_storage::LutStorageView>(bad).is_err());
    for offset in [0, 8, 28, 100, 500, 1000, original.len() - 4] {
        let mut bad = original.clone();
        bad[offset] ^= 1;
        assert!(display_storage::lower(&bad, &view, &id.compiler).is_err())
    }
    let mut wrong = v.clone();
    wrong.layout.entry_points[0].workgroup_size = Some([1, 1, 1]);
    assert!(crate::cache::validate(&id, &wrong, &l).is_err());
    let mut wrong = v.clone();
    wrong.display_storage_lowering = None;
    assert!(crate::cache::validate(&id, &wrong, &l).is_err());
    let mut wrong = id.clone();
    wrong.lut_storage_view = None;
    assert!(wrong.key().is_err());
    let mut other = id.clone();
    other.compiler.module_sha256 = "3".repeat(64);
    assert!(other.key().is_err());
}
#[test]
#[ignore = "requires exact original display CPU products"]
fn original_supported_display_pairs_cache_and_io() {
    let (b, _, r) = corpus();
    assert!([3, 4].contains(&r["pairs"].as_array().unwrap().len()));
    let vs = &r["graphics"][0];
    let va: crate::ConvertedShader = serde_json::from_value(vs["artifact"].clone()).unwrap();
    let vi: CacheIdentity = serde_json::from_value(vs["identity"].clone()).unwrap();
    let vl = fs::read(b.join(&vi.source_profile).join("lowered.spv")).unwrap();
    assert_eq!(va.layout.entry_points[0].outputs[1].components, 4);
    for value in r["graphics"]
        .as_array()
        .unwrap()
        .iter()
        .skip(1)
        .filter(|v| v["supported"] == true)
    {
        let p: crate::ConvertedShader = serde_json::from_value(value["artifact"].clone()).unwrap();
        let pi: CacheIdentity = serde_json::from_value(value["identity"].clone()).unwrap();
        let pl = fs::read(b.join(&pi.source_profile).join("lowered.spv")).unwrap();
        let (pair, linked) =
            crate::link::link_original_pair(&va, &p, &vl, &pl, &vi, &pi, "triangle-list").unwrap();
        assert_eq!(linked, vl);
        assert!(pair.copied.is_empty());
        assert_eq!(pair.consumed_varyings, 1);
        assert_eq!(p.layout.entry_points[0].outputs[0].components, 4);
        assert!(crate::link::link_original_pair(&va, &p, &vl, &pl, &vi, &pi, "line-list").is_err());
        let mut wrong = pi.clone();
        wrong.options.triangle_list_only = false;
        assert!(wrong.key().is_err());
        let mut unknown = p.clone();
        unknown.material_entrypoint_resource_usage.clear();
        assert!(crate::cache::validate(&pi, &unknown, &pl).is_err());
    }
}
#[test]
#[ignore = "requires exact original Apply2 translation"]
fn original_apply2_reviewed_transport_and_cache() {
    let (out, o, r) = corpus();
    let p = display::profile(display::DisplayGraphics::BloomApply2);
    let b = fs::read(o.join(&p.identity).join("translated.spv")).unwrap();
    let options = crate::ConversionOptions {
        r32_uint_bindings: vec![],
        draw_base_instance: None,
        triangle_list_only: true,
    };
    let (artifact, lowered) = display::convert_graphics(&b, &p, &options).unwrap();
    assert_eq!(
        crate::sha256(&lowered),
        crate::display_apply_registers::OUTPUT
    );
    let compiler = serde_json::from_value(r["compute"]["identity"]["compiler"].clone()).unwrap();
    let identity = CacheIdentity::original_wgsl(&p, &compiler, &b, &options);
    assert_eq!(
        identity.display_register_revision.as_deref(),
        Some(crate::display_apply_registers::REVISION)
    );
    crate::cache::validate(&identity, &artifact, &lowered).unwrap();
    let mut wrong = identity.clone();
    wrong.display_register_revision = None;
    assert!(wrong.key().is_err());
    let mut wrong = identity.clone();
    wrong.display_register_revision = Some("unknown".into());
    assert!(wrong.key().is_err());
    let mut wrong = artifact.clone();
    wrong.display_register_lowering = None;
    assert!(crate::cache::validate(&identity, &wrong, &lowered).is_err());
    let mut wrong = artifact.clone();
    wrong
        .display_register_lowering
        .as_mut()
        .unwrap()
        .skipped_self_writeback = Some((33, 0));
    assert!(crate::cache::validate(&identity, &wrong, &lowered).is_err());
    let mut wrong = artifact.clone();
    wrong
        .display_register_lowering
        .as_mut()
        .unwrap()
        .original_private_storage_class = 7;
    assert!(crate::cache::validate(&identity, &wrong, &lowered).is_err());
    for len in 0..128 {
        assert!(
            std::panic::catch_unwind(|| crate::display_apply_registers::transform(&b[..len]))
                .unwrap()
                .is_err()
        );
    }
    for n in 0..256 {
        let mut wrong = b.clone();
        let pos = (n * 7919) % wrong.len();
        wrong[pos] ^= 1 << (n % 8);
        assert!(
            std::panic::catch_unwind(|| crate::display_apply_registers::transform(&wrong))
                .unwrap()
                .is_err()
        );
    }
    let vp = display::profile(display::DisplayGraphics::Fullscreen0);
    let vb = fs::read(o.join(&vp.identity).join("translated.spv")).unwrap();
    let (va, vl) = display::convert_graphics(&vb, &vp, &options).unwrap();
    let vi = CacheIdentity::original_wgsl(&vp, &compiler, &vb, &options);
    let (pair, linked) = crate::link::link_original_pair(
        &va,
        &artifact,
        &vl,
        &lowered,
        &vi,
        &identity,
        "triangle-list",
    )
    .unwrap();
    assert_eq!(linked, vl);
    assert!(!pair.executable_instructions_unchanged);
    assert_eq!(
        pair.identity.link_revision,
        crate::link::DISPLAY_APPLY_LINK_REVISION
    );
    let report = pair.fragment_input_projection.as_ref().unwrap();
    assert!(report.original_numeric_control_unchanged && report.all_other_instructions_unchanged);
    assert_eq!(report.original_components, 2);
    assert_eq!(report.supplied_components, 4);
    assert_eq!(artifact.layout.entry_points[0].inputs[0].components, 2);
    assert_eq!(pair.fragment_layout.entry_points[0].inputs[0].components, 4);
    let (adapted, projection) = crate::display_pair_input::lower(&lowered, &vl).unwrap();
    assert_eq!(crate::sha256(&adapted), projection.fragment_output_sha256);
    for n in 0..128 {
        let mut wrong = lowered.clone();
        let at = (n * 7919) % wrong.len();
        wrong[at] ^= 1 << (n % 8);
        assert!(crate::display_pair_input::lower(&wrong, &vl).is_err());
        let mut wrong = vl.clone();
        let at = (n * 13) % wrong.len();
        wrong[at] ^= 1 << (n % 8);
        assert!(crate::display_pair_input::lower(&lowered, &wrong).is_err());
    }
    let mut altered = artifact.clone();
    altered.display_register_lowering.as_mut().unwrap().casts[0].original_id += 1;
    assert!(crate::cache::validate(&identity, &altered, &lowered).is_err());
    let report_json =
        serde_json::to_value(artifact.display_register_lowering.as_ref().unwrap()).unwrap();
    for (key, value) in report_json.as_object().unwrap() {
        let mut wrong = report_json.clone();
        wrong[key] = match value {
            serde_json::Value::String(s) => serde_json::json!(format!("{s}!")),
            serde_json::Value::Number(n) => serde_json::json!(n.as_u64().unwrap() + 1),
            serde_json::Value::Bool(v) => serde_json::json!(!v),
            serde_json::Value::Array(v) => serde_json::json!(&v[1..]),
            _ => panic!("unexpected report shape"),
        };
        if let Ok(report) = serde_json::from_value::<crate::display_apply_registers::Report>(wrong)
        {
            assert!(report.validate().is_err(), "{key}")
        }
    }
    let mut unknown = report_json;
    unknown["new_unreviewed_capability"] = serde_json::json!(true);
    assert!(serde_json::from_value::<crate::display_apply_registers::Report>(unknown).is_err());
    let mut projection_json = serde_json::to_value(report).unwrap();
    projection_json["unknown"] = serde_json::json!(true);
    assert!(
        serde_json::from_value::<crate::display_pair_input::InputProjectionReport>(projection_json)
            .is_err()
    );
    if r["all_stages_cpu_validated"] == true {
        let entry = r["graphics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["profile"]["identity"] == p.identity)
            .unwrap();
        assert_eq!(
            entry["identity"]["display_register_revision"],
            crate::display_apply_registers::REVISION
        );
        assert_eq!(
            lowered,
            fs::read(out.join(&p.identity).join("lowered.spv")).unwrap()
        );
    }
}

#[test]
fn apply2_revision_is_scoped_and_malformed_input_rejects() {
    for len in 0..128 {
        assert!(crate::display_apply_registers::transform(&vec![0; len]).is_err());
    }
    let shader = display::profile(display::DisplayGraphics::BloomApply2);
    let options = crate::ConversionOptions {
        r32_uint_bindings: vec![],
        draw_base_instance: None,
        triangle_list_only: true,
    };
    let compiler = crate::compiler::CompilerIdentity {
        module_sha256: "0".repeat(64),
        version: "unit-test-identity-only".into(),
        declared_upstream_archive_sha256: "1".repeat(64),
    };
    let mut id = CacheIdentity::original_wgsl(&shader, &compiler, &[], &options);
    id.translated_spirv_sha256 = crate::display_apply_registers::SOURCE.into();
    assert!(id.key().is_ok());
    for s in display::DisplayGraphics::ALL
        .into_iter()
        .filter(|s| *s != display::DisplayGraphics::BloomApply2)
    {
        let p = display::profile(s);
        let mut unrelated = CacheIdentity::original_wgsl(&p, &compiler, &[], &options);
        unrelated.translated_spirv_sha256 = display::expected_graphics_spirv(s).into();
        assert!(unrelated.display_register_revision.is_none());
        assert!(unrelated.key().is_ok());
        unrelated.display_register_revision = Some(crate::display_apply_registers::REVISION.into());
        assert!(unrelated.key().is_err());
    }
}
