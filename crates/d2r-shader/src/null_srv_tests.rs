use crate::{
    actor::{ActorShader, profile},
    lower::{Instruction, parse},
    null_srv::*,
};
use std::{fs, path::PathBuf};
fn fixture() -> NullSrvFixture {
    NullSrvFixture {
        profile: "actor177-HairOpaque6-v1".into(),
        original_dxbc_sha256: profile(ActorShader::HairOpaque6).dxbc_sha256,
        group: 1,
        binding: 71,
        original_register: "ps:t39".into(),
        api: "D3D12-descriptor-table-null-SRV".into(),
        resource_is_null: true,
        dimension: "Texture2DArray".into(),
        format: "R32G32B32A32_FLOAT".into(),
        array_layers: 1,
        mip_levels: 1,
        first_array_slice: 0,
        most_detailed_mip: 0,
        shader_component_mapping: 5768,
        plane_slice: 0,
        resource_min_lod_clamp_bits: 0,
        accepted_host_provenance_sha256: PROVENANCE.into(),
        rule_revision: REVISION.into(),
    }
}
fn extras(p: &crate::compiler::OriginalProfile) -> Vec<NullSrvFixture> {
    additional_slots(&p.identity)
        .unwrap()
        .into_iter()
        .map(|slot| {
            let mut f = fixture();
            f.profile = p.identity.clone();
            f.original_dxbc_sha256 = p.dxbc_sha256.clone();
            f.binding = slot + 32;
            f.original_register = format!("ps:t{slot}");
            f.rule_revision = ADDITIONAL_REVISION.into();
            f.accepted_host_provenance_sha256 = ADDITIONAL_PROVENANCE.into();
            f.dimension = match slot {
                33 => "TextureCube",
                30..=32 | 40 => "Texture2DArray",
                45..=48 => "Texture3D",
                _ => "Texture2D",
            }
            .into();
            f.array_layers = if f.dimension == "Texture2DArray" {
                1
            } else {
                0
            };
            f
        })
        .collect()
}
#[test]
fn additional_image_capabilities_are_complete_explicit_and_exact() {
    for shader in [
        ActorShader::HairOpaque6,
        ActorShader::HairWeighted7,
        ActorShader::ActorSkin152,
        ActorShader::ActorBody104,
    ] {
        let p = profile(shader);
        let caps = extras(&p);
        validate_additional_set(&p.identity, &caps).unwrap();
        assert!(validate_additional_set(&p.identity, &caps[..caps.len() - 1]).is_err());
        let mut duplicate = caps.clone();
        duplicate.push(caps[0].clone());
        assert!(validate_additional_set(&p.identity, &duplicate).is_err());
        for cap in &caps {
            let value = serde_json::to_value(cap).unwrap();
            for (key, old) in value.as_object().unwrap() {
                let mut absent = value.clone();
                absent.as_object_mut().unwrap().remove(key);
                assert!(serde_json::from_value::<NullSrvFixture>(absent).is_err());
                let mut changed = value.clone();
                changed[key] = match old {
                    serde_json::Value::String(s) => serde_json::json!(format!("{s}-changed")),
                    serde_json::Value::Bool(b) => serde_json::json!(!b),
                    serde_json::Value::Number(n) => serde_json::json!(n.as_u64().unwrap() + 1),
                    _ => panic!(),
                };
                assert!(
                    serde_json::from_value::<NullSrvFixture>(changed)
                        .unwrap()
                        .validate()
                        .is_err(),
                    "{} t{} {key}",
                    p.identity,
                    cap.binding - 32
                );
            }
        }
    }
}

#[test]
#[ignore = "requires retained original material translations"]
fn original_material_null_passes_preserve_all_other_instructions() {
    let base = PathBuf::from(std::env::var_os("D2R_NULL_TEST_BASE").expect("D2R_NULL_TEST_BASE"));
    for shader in [
        ActorShader::HairOpaque6,
        ActorShader::HairWeighted7,
        ActorShader::ActorSkin152,
        ActorShader::ActorBody104,
    ] {
        let p = profile(shader);
        let source = fs::read(base.join(&p.identity).join("translated.spv")).unwrap();
        let mut primary = fixture();
        primary.profile = p.identity.clone();
        primary.original_dxbc_sha256 = p.dxbc_sha256.clone();
        let caps = extras(&p);
        let (final_bytes, first, reports) = lower_all(&source, &p, &primary, &caps).unwrap();
        let (mut current, _) = lower(&source, &p, &primary).unwrap();
        let mut total = first.operations.len();
        for cap in &caps {
            let (next, report) = lower_checked(&current, cap).unwrap();
            let (head, old) = parse(&current).unwrap();
            let (_, new) = parse(&next).unwrap();
            let replacement: std::collections::BTreeMap<_, _> = report
                .operations
                .iter()
                .map(|r| (r.original_instruction_index, r))
                .collect();
            let removed: std::collections::BTreeSet<_> =
                report.removed_instruction_indices.iter().copied().collect();
            let mut expected = Vec::new();
            for (n, i) in old.iter().enumerate() {
                if removed.contains(&n) {
                    continue;
                }
                if let Some(r) = replacement.get(&n) {
                    expected.push(Instruction::new(
                        83,
                        vec![r.result_type_id, r.original_result_id, r.zero_id],
                    ));
                } else {
                    expected.push(i.clone());
                }
            }
            let kept: Vec<_> = new
                .iter()
                .filter(|i| !(i.op == 46 && i.args[1] >= head[3]))
                .cloned()
                .collect();
            assert_eq!(emit(&head, &expected), emit(&head, &kept));
            for r in &report.operations {
                assert!(
                    new.iter()
                        .any(|i| i.op == 46 && i.args == [r.result_type_id, r.zero_id])
                );
            }
            let n = report.operations[0].original_instruction_index;
            for opcode in [87, 88, 89, 90, 91, 95, 96, 100] {
                if opcode == old[n].op {
                    continue;
                }
                let mut bad = old.clone();
                bad[n].op = opcode;
                assert!(
                    lower_checked(&emit(&head, &bad), cap).is_err(),
                    "t{} op{opcode}",
                    cap.binding - 32
                );
            }
            let mask_at = if old[n].op == 90 { 5 } else { 4 };
            let mut bad = old.clone();
            bad[n].args[mask_at] ^= 8;
            assert!(lower_checked(&emit(&head, &bad), cap).is_err());
            total += report.operations.len();
            current = next;
        }
        assert_eq!(current, final_bytes);
        assert_eq!(reports.len(), caps.len());
        assert_eq!(total, if caps.len() == 7 { 63 } else { 76 });
        let mut reversed = caps.clone();
        reversed.reverse();
        assert_eq!(
            lower_all(&source, &p, &primary, &reversed).unwrap().0,
            final_bytes
        );
        assert!(lower_all(&source, &p, &primary, &caps[..caps.len() - 1]).is_err());
        assert!(lower(&source, &p, &caps[0]).is_err());
    }
}

#[test]
#[ignore = "requires actual converted four material pairs"]
fn original_material_pairs_cache_and_admission_controls() {
    let base = PathBuf::from(
        std::env::var_os("D2R_MATERIAL_TEST_PROBE").expect("D2R_MATERIAL_TEST_PROBE"),
    );
    let receipt: serde_json::Value =
        serde_json::from_slice(&fs::read(base.join("receipt.json")).unwrap()).unwrap();
    for case in receipt["cases"].as_array().unwrap() {
        let v: crate::ConvertedShader =
            serde_json::from_value(case["vertex_artifact"].clone()).unwrap();
        let p: crate::ConvertedShader =
            serde_json::from_value(case["fragment_artifact"].clone()).unwrap();
        let vi: crate::cache::CacheIdentity =
            serde_json::from_value(case["vertex_identity"].clone()).unwrap();
        let pi: crate::cache::CacheIdentity =
            serde_json::from_value(case["fragment_identity"].clone()).unwrap();
        let dir = base.join(&pi.source_profile);
        let vl = fs::read(dir.join("linked-vs.spv")).unwrap();
        let pl = fs::read(dir.join("lowered.spv")).unwrap();
        let (pair, linked) =
            crate::link::link_original_pair(&v, &p, &vl, &pl, &vi, &pi, "triangle-list").unwrap();
        assert_eq!(pair.key, case["pair"]["key"].as_str().unwrap());
        assert_eq!(linked, vl);
        assert!(pair.copied.is_empty());
        assert_eq!(pair.consumed_varyings, 4);
        let mut usage = p.clone();
        usage.material_entrypoint_resource_usage.clear();
        assert!(
            crate::link::link_original_pair(&v, &usage, &vl, &pl, &vi, &pi, "triangle-list")
                .is_err()
        );
        let used: std::collections::BTreeSet<_> = p
            .material_entrypoint_resource_usage
            .iter()
            .filter(|r| r.entrypoint_used)
            .map(|r| (r.group, r.binding))
            .collect();
        let image_count = p
            .layout
            .resources
            .iter()
            .filter(|r| r.kind.starts_with("image-") && used.contains(&(r.group, r.binding)))
            .count();
        let sampler_count = p
            .layout
            .resources
            .iter()
            .filter(|r| r.kind.starts_with("sampler-") && used.contains(&(r.group, r.binding)))
            .count();
        let expected = match pi.source_profile.as_str() {
            "actor177-HairOpaque6-v1" => (5, 2),
            "actor177-HairWeighted7-v1" => (6, 3),
            "actor177-ActorSkin152-v1" => (8, 2),
            "actor177-ActorBody104-v1" => (6, 2),
            _ => panic!(),
        };
        assert_eq!((image_count, sampler_count), expected);
        let mut order = pi.clone();
        order.additional_null_srv_fixtures.reverse();
        assert_eq!(order.key().unwrap(), pi.key().unwrap());
        for key in [
            "original_resource_sha256",
            "original_dxbc_sha256",
            "source_profile",
            "source_uri",
            "translated_spirv_sha256",
            "descriptor_remap_revision",
        ] {
            let mut value = serde_json::to_value(&pi).unwrap();
            value[key] = serde_json::json!("bad");
            let bad = serde_json::from_value(value).unwrap();
            assert!(
                crate::link::link_original_pair(&v, &p, &vl, &pl, &vi, &bad, "triangle-list")
                    .is_err(),
                "{key}"
            );
        }
        let mut absent = pi.clone();
        absent.additional_null_srv_fixtures.clear();
        assert!(
            crate::link::link_original_pair(&v, &p, &vl, &pl, &vi, &absent, "triangle-list")
                .is_err()
        );
        let mut mismatch = p.clone();
        mismatch.additional_null_srv_lowerings.clear();
        assert!(
            crate::link::link_original_pair(&v, &mismatch, &vl, &pl, &vi, &pi, "triangle-list")
                .is_err()
        );
        assert!(crate::link::link_original_pair(&v, &p, &vl, &pl, &vi, &pi, "point-list").is_err());
    }
}
#[test]
fn null_contract_has_no_implicit_defaults_or_other_resource_admission() {
    let f = fixture();
    f.validate().unwrap();
    let value = serde_json::to_value(&f).unwrap();
    let mut unknown = value.clone();
    unknown["unknown_capability"] = serde_json::json!(true);
    assert!(serde_json::from_value::<NullSrvFixture>(unknown).is_err());
    for (key, old) in value.as_object().unwrap() {
        let mut absent = value.clone();
        absent.as_object_mut().unwrap().remove(key);
        assert!(
            serde_json::from_value::<NullSrvFixture>(absent).is_err(),
            "missing{key}"
        );
        let mut changed = value.clone();
        changed[key] = match old {
            serde_json::Value::String(s) => serde_json::json!(format!("{s}-changed")),
            serde_json::Value::Bool(b) => serde_json::json!(!b),
            serde_json::Value::Number(n) => serde_json::json!(n.as_u64().unwrap() + 1),
            _ => panic!(),
        };
        assert!(
            serde_json::from_value::<NullSrvFixture>(changed)
                .unwrap()
                .validate()
                .is_err(),
            "changed{key}"
        );
    }
}
fn emit(header: &[u32], ins: &[Instruction]) -> Vec<u8> {
    let mut w = header.to_vec();
    for i in ins {
        i.emit(&mut w);
    }
    w.into_iter().flat_map(u32::to_le_bytes).collect()
}
#[test]
#[ignore = "requires retained original translated stages; no bundled game data"]
fn actual_null_graph_zero_results_and_strict_negative_controls() {
    let base = PathBuf::from(std::env::var_os("D2R_NULL_TEST_BASE").expect("D2R_NULL_TEST_BASE"));
    let mut all = 0;
    for shader in [
        ActorShader::HairOpaque6,
        ActorShader::HairWeighted7,
        ActorShader::ActorSkin152,
        ActorShader::ActorBody104,
    ] {
        let p = profile(shader);
        let mut f = fixture();
        f.profile = p.identity.clone();
        f.original_dxbc_sha256 = p.dxbc_sha256.clone();
        let source = fs::read(base.join(&p.identity).join("translated.spv")).unwrap();
        let (lowered, report) = lower(&source, &p, &f).unwrap();
        let (head, old) = parse(&source).unwrap();
        let (_, new) = parse(&lowered).unwrap();
        assert_eq!(report.operations.len(), 50);
        let zeros: std::collections::BTreeMap<_, _> = new
            .iter()
            .filter(|i| i.op == 46)
            .map(|i| (i.args[1], i.args[0]))
            .collect();
        let replaced: std::collections::BTreeMap<_, _> = report
            .operations
            .iter()
            .map(|o| (o.original_instruction_index, o))
            .collect();
        let removed: std::collections::BTreeSet<_> =
            report.removed_instruction_indices.iter().copied().collect();
        let mut expected = Vec::new();
        for (n, i) in old.iter().enumerate() {
            if removed.contains(&n) {
                continue;
            }
            if let Some(o) = replaced.get(&n) {
                assert_eq!(zeros[&o.zero_id], o.result_type_id);
                expected.push(Instruction::new(
                    83,
                    vec![o.result_type_id, o.original_result_id, o.zero_id],
                ));
            } else {
                expected.push(i.clone());
            }
        }
        let actual: Vec<_> = new
            .iter()
            .filter(|i| !(i.op == 46 && i.args[1] >= head[3]))
            .cloned()
            .collect();
        assert_eq!(emit(&head, &expected), emit(&head, &actual));
        // Each result uses OpConstantNull of its exact scalar/vector type. Source
        // coordinates/ref/LOD and every other instruction above stay untouched.
        for o in &report.operations {
            let ty = old
                .iter()
                .find(|i| matches!(i.op, 22 | 23) && i.args[0] == o.result_type_id)
                .unwrap();
            if o.original_opcode == 88 {
                assert_eq!(ty.op, 23);
                assert_eq!(ty.args[2], 4)
            } else {
                assert_eq!(ty.op, 22);
                assert_eq!(ty.args[1], 32)
            }
        }
        // Public source gate rejects any changed instruction or wrong profile.
        let mut changed = source.clone();
        changed[8] ^= 1;
        assert!(lower(&changed, &p, &f).is_err());
        assert!(lower(&source, &profile(ActorShader::ActorVertex4), &f).is_err());
        // Exact use graph rejects alias/unknown operation forms before Naga.
        for op in [87, 89, 91, 95, 96, 100] {
            let mut mutated = old.clone();
            let n = report.operations[0].original_instruction_index;
            mutated[n].op = op;
            assert!(
                lower_checked(&emit(&head, &mutated), &f).is_err(),
                "opcode{op}"
            );
            all += 1;
        }
        let var = old
            .iter()
            .find(|i| i.op == 71 && i.args.len() == 3 && i.args[1..] == [33, 71])
            .unwrap()
            .args[0];
        let mut escaped = old.clone();
        escaped.push(Instruction::new(83, vec![1, head[3], var]));
        assert!(lower_checked(&emit(&head, &escaped), &f).is_err());
        all += 1;
        let mut unused = old.clone();
        unused.retain(|i| !(i.op == 71 && i.args.len() == 3 && i.args[1..] == [33, 71]));
        assert!(lower_checked(&emit(&head, &unused), &f).is_err());
        all += 1;
    }
    assert_eq!(all, 32);
}

#[test]
#[ignore = "requires retained exact original depth stages"]
fn exact_depth_pair_admission_and_keys() {
    let base = PathBuf::from(std::env::var_os("D2R_NULL_TEST_BASE").expect("D2R_NULL_TEST_BASE"));
    let vp = profile(ActorShader::ActorDepthVertex4);
    let pp = profile(ActorShader::HairDepthVelocity0);
    let vb = fs::read(base.join(&vp.identity).join("translated.spv")).unwrap();
    let pb = fs::read(base.join(&pp.identity).join("translated.spv")).unwrap();
    let options = crate::ConversionOptions {
        r32_uint_bindings: vec![],
        draw_base_instance: None,
        triangle_list_only: true,
    };
    let (v, vl) = crate::convert_spirv(&vb, &options).unwrap();
    let (p, pl) = crate::convert_spirv(&pb, &options).unwrap();
    let compiler = crate::compiler::CompilerIdentity {
        module_sha256: "1".repeat(64),
        version: "test-no-compiler-execution".into(),
        declared_upstream_archive_sha256: crate::compiler::VKD3D_SOURCE_ARCHIVE_SHA256.into(),
    };
    let vi = crate::cache::CacheIdentity::original_wgsl(&vp, &compiler, &vb, &options);
    let pi = crate::cache::CacheIdentity::original_wgsl(&pp, &compiler, &pb, &options);
    let (pair, linked) =
        crate::link::link_original_pair(&v, &p, &vl, &pl, &vi, &pi, "triangle-list").unwrap();
    assert_eq!(linked, vl);
    assert_eq!(pair.consumed_varyings, 2);
    assert!(pair.copied.is_empty());
    assert_eq!(pair.vertex_wgsl, v.wgsl);
    assert_eq!(pair.fragment_wgsl, p.wgsl);
    assert_eq!(
        pair.identity.link_revision,
        crate::link::ACTOR_DEPTH_LINK_REVISION
    );
    for key in [
        "original_resource_sha256",
        "original_dxbc_sha256",
        "source_profile",
        "source_uri",
        "translated_spirv_sha256",
        "descriptor_remap_revision",
    ] {
        let mut value = serde_json::to_value(&pi).unwrap();
        value[key] = serde_json::json!("bad");
        let changed = serde_json::from_value(value).unwrap();
        assert!(
            crate::link::link_original_pair(&v, &p, &vl, &pl, &vi, &changed, "triangle-list")
                .is_err(),
            "{key}"
        );
    }
    assert!(crate::link::link_original_pair(&v, &p, &vl, &pl, &vi, &pi, "point-list").is_err());
    let mut swapped = vi.clone();
    swapped.source_profile = profile(ActorShader::ActorVertex4).identity;
    assert!(
        crate::link::link_original_pair(&v, &p, &vl, &pl, &swapped, &pi, "triangle-list").is_err()
    );
    let mut changed = pi.clone();
    changed.compiler.module_sha256 = "2".repeat(64);
    let (other, _) =
        crate::link::link_original_pair(&v, &p, &vl, &pl, &vi, &changed, "triangle-list").unwrap();
    assert_ne!(pair.key, other.key);
}
