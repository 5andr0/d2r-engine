use crate::{
    ShaderError,
    cache::CacheIdentity,
    compiler::{Stage, extract_original},
    resolve,
};
use std::{fs, path::PathBuf};
#[test]
fn resolve_profiles_and_source_slices_fail_closed() {
    for stage in [Stage::Vertex, Stage::Fragment] {
        let p = resolve::profile(stage);
        resolve::validate_profile(&p).unwrap();
        let value = serde_json::to_value(&p).unwrap();
        for (key, v) in value.as_object().unwrap() {
            let mut changed = value.clone();
            changed[key] = match v {
                serde_json::Value::String(s) => serde_json::json!(format!("{s}-changed")),
                serde_json::Value::Number(n) => serde_json::json!(n.as_u64().unwrap() + 1),
                _ => panic!(),
            };
            if let Ok(q) = serde_json::from_value(changed) {
                assert!(resolve::validate_profile(&q).is_err(), "{key}")
            }
        }
        assert!(extract_original(&p, |_| Ok(vec![0; p.resource_bytes])).is_err());
        assert!(matches!(
            extract_original(&p, |_| Err(ShaderError::Unsupported("absent input".into()))),
            Err(ShaderError::Unsupported(_))
        ));
    }
}
#[test]
#[ignore = "requires actual original resolve conversion receipt"]
fn original_resolve_pair_contract_and_negative_controls() {
    let base =
        PathBuf::from(std::env::var_os("D2R_RESOLVE_TEST_PROBE").expect("D2R_RESOLVE_TEST_PROBE"));
    let r: serde_json::Value =
        serde_json::from_slice(&fs::read(base.join("receipt.json")).unwrap()).unwrap();
    let v: crate::ConvertedShader = serde_json::from_value(r["vertex_artifact"].clone()).unwrap();
    let p: crate::ConvertedShader = serde_json::from_value(r["fragment_artifact"].clone()).unwrap();
    let vi: CacheIdentity = serde_json::from_value(r["vertex_identity"].clone()).unwrap();
    let pi: CacheIdentity = serde_json::from_value(r["fragment_identity"].clone()).unwrap();
    let vl = fs::read(base.join("vs-lowered.spv")).unwrap();
    let pl = fs::read(base.join("ps-lowered.spv")).unwrap();
    let (pair, linked) =
        crate::link::link_original_pair(&v, &p, &vl, &pl, &vi, &pi, "triangle-list").unwrap();
    assert_eq!(linked, vl);
    assert!(pair.copied.is_empty());
    assert_eq!(pair.consumed_varyings, 1);
    assert_eq!(pair.key, r["pair"]["key"].as_str().unwrap());
    assert_eq!(pair.vertex_wgsl, v.wgsl);
    assert_eq!(pair.fragment_wgsl, p.wgsl);
    let inputs = &v.layout.entry_points[0].inputs;
    assert_eq!(inputs.len(), 2);
    assert_eq!((inputs[0].location, inputs[0].components), (Some(0), 3));
    assert_eq!((inputs[1].location, inputs[1].components), (Some(3), 2));
    assert_eq!(v.layout.resources.len(), 1);
    assert_eq!(
        (
            v.layout.resources[0].group,
            v.layout.resources[0].binding,
            v.layout.resources[0].minimum_binding_size
        ),
        (0, 3, Some(64))
    );
    assert_eq!(p.layout.resources.len(), 5);
    assert!(
        p.material_entrypoint_resource_usage
            .iter()
            .all(|u| u.entrypoint_used)
    );
    assert_eq!(p.material_entrypoint_resource_usage.len(), 5);
    assert_eq!(p.layout.entry_points[0].outputs[0].components, 4);
    for (id, artifact, source) in [(&vi, &v, "vs"), (&pi, &p, "ps")] {
        let stage = if source == "vs" {
            Stage::Vertex
        } else {
            Stage::Fragment
        };
        let bytes = fs::read(base.join(format!("{source}-translated.spv"))).unwrap();
        let converted = resolve::convert(&bytes, &resolve::profile(stage), &id.options).unwrap();
        assert_eq!(converted.0.wgsl, artifact.wgsl);
        let mut bad = bytes.clone();
        bad[8] ^= 1;
        assert!(resolve::convert(&bad, &resolve::profile(stage), &id.options).is_err());
        for key in [
            "original_resource_sha256",
            "original_dxbc_sha256",
            "source_profile",
            "source_uri",
            "source_stage",
            "translated_spirv_sha256",
            "descriptor_remap_revision",
        ] {
            let mut value = serde_json::to_value(id).unwrap();
            value[key] = serde_json::json!("bad");
            let wrong: CacheIdentity = serde_json::from_value(value).unwrap();
            if source == "vs" {
                assert!(
                    crate::link::link_original_pair(&v, &p, &vl, &pl, &wrong, &pi, "triangle-list")
                        .is_err(),
                    "{key}"
                )
            } else {
                assert!(
                    crate::link::link_original_pair(&v, &p, &vl, &pl, &vi, &wrong, "triangle-list")
                        .is_err(),
                    "{key}"
                )
            }
        }
        let mut opt = id.options.clone();
        opt.triangle_list_only = false;
        assert!(resolve::convert(&bytes, &resolve::profile(stage), &opt).is_err());
    }
    assert!(crate::link::link_original_pair(&v, &p, &vl, &pl, &vi, &pi, "point-list").is_err());
    let mut unknown = p.clone();
    unknown.material_entrypoint_resource_usage.clear();
    assert!(
        crate::link::link_original_pair(&v, &unknown, &vl, &pl, &vi, &pi, "triangle-list").is_err()
    );
    let mut wrong = pi.clone();
    wrong.compiler.module_sha256 = "2".repeat(64);
    let (other, _) =
        crate::link::link_original_pair(&v, &p, &vl, &pl, &vi, &wrong, "triangle-list").unwrap();
    assert_ne!(pair.key, other.key);
}
