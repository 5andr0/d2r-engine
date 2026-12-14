//! Local original-data controls are explicit ignored tests, never shipped data.
use crate::{ConvertedShader, cache, compiler, source_attestation};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn config() -> Value {
    serde_json::from_slice(
        &fs::read(std::env::var_os("D2R_ATTEST_CASES").expect("D2R_ATTEST_CASES")).unwrap(),
    )
    .unwrap()
}
fn output(name: &str) -> PathBuf {
    let p = PathBuf::from(std::env::var_os("D2R_ATTEST_OUTPUT").expect("D2R_ATTEST_OUTPUT"))
        .join(name);
    fs::create_dir_all(&p).unwrap();
    p
}
fn payload(path: &str) -> (cache::CacheIdentity, ConvertedShader, Vec<u8>) {
    let e: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let bytes: Vec<u8> = serde_json::from_value(e["payload"].clone()).unwrap();
    assert_eq!(crate::sha256(&bytes), e["payload_sha256"].as_str().unwrap());
    let p: Value = serde_json::from_slice(&bytes).unwrap();
    (
        serde_json::from_value(p["identity"].clone()).unwrap(),
        serde_json::from_value(p["artifact"].clone()).unwrap(),
        serde_json::from_value(p["lowered"].clone()).unwrap(),
    )
}
fn forged_load(
    dir: &Path,
    i: &cache::CacheIdentity,
    a: &ConvertedShader,
    b: &[u8],
) -> Result<Option<(ConvertedShader, Vec<u8>)>, crate::ShaderError> {
    fs::create_dir_all(dir).unwrap();
    let bytes = serde_json::to_vec(&json!({"identity":i,"artifact":a,"lowered":b})).unwrap();
    fs::write(
        dir.join(format!("{}.json", i.key().unwrap())),
        serde_json::to_vec(&json!({"payload_sha256":crate::sha256(&bytes),"payload":bytes}))
            .unwrap(),
    )
    .unwrap();
    cache::load(dir, i)
}
fn save(name: &str, v: &Value) {
    fs::write(
        output("receipts").join(name),
        serde_json::to_vec_pretty(v).unwrap(),
    )
    .unwrap();
}

#[test]
#[ignore = "requires immutable source/capability/final-module cache corpus"]
fn exact_thirteen_domains_keep_payloads_and_module_identity_portability() {
    let c = config();
    let rows = c["pins"].as_array().unwrap();
    assert_eq!(rows.len(), 13);
    let mut proof = vec![];
    for (n, row) in rows.iter().enumerate() {
        let (i, a, b) = payload(row["source_cache"].as_str().unwrap());
        assert!(source_attestation::verify_known_final(&i, &a, &b).unwrap());
        cache::validate(&i, &a, &b).unwrap();
        let dir = output(&format!("positive-{n}"));
        cache::store(&dir, &i, &a, &b).unwrap();
        cache::store(&dir, &i, &a, &b).unwrap();
        let (loaded, lb) = cache::load(&dir, &i).unwrap().unwrap();
        assert_eq!(lb, b);
        assert_eq!(
            serde_json::to_vec(&loaded).unwrap(),
            serde_json::to_vec(&a).unwrap()
        );
        assert_eq!(
            fs::read(dir.join(format!("{}.json", i.key().unwrap()))).unwrap(),
            fs::read(row["source_cache"].as_str().unwrap()).unwrap()
        );
        let corrupt_dir = output(&format!("corrupt-envelope-{n}"));
        let mut corrupt = fs::read(row["source_cache"].as_str().unwrap()).unwrap();
        let at = corrupt.len() / 2;
        corrupt[at] ^= 1;
        fs::write(
            corrupt_dir.join(format!("{}.json", i.key().unwrap())),
            corrupt,
        )
        .unwrap();
        assert!(cache::load(&corrupt_dir, &i).is_err());
        // Different library binary identity, SAME authenticated source/final code.
        // This simulates metadata diversity; it does not load or prove Apple ABI.
        let mut alternate = i.clone();
        alternate.compiler.module_sha256 = "a".repeat(64);
        if let Some(v) = alternate.lut_storage_view.as_mut() {
            v.compiler_module_sha256 = alternate.compiler.module_sha256.clone();
        }
        assert_ne!(alternate.key().unwrap(), i.key().unwrap());
        assert!(source_attestation::verify_known_final(&alternate, &a, &b).unwrap());
        // Mirror only the already equality-bound module identity in the report.
        // This is a metadata diversity control, not native compilation/loading.
        let mut alternate_artifact = a.clone();
        if let Some(r) = alternate_artifact.display_storage_lowering.as_mut() {
            r.view.compiler_module_sha256 = alternate.compiler.module_sha256.clone();
        }
        cache::validate(&alternate, &alternate_artifact, &b).unwrap();
        if i.lut_storage_view.is_some() {
            let mut mismatch = alternate.clone();
            mismatch
                .lut_storage_view
                .as_mut()
                .unwrap()
                .compiler_module_sha256 = "b".repeat(64);
            assert!(source_attestation::verify_known_final(&mismatch, &a, &b).is_err());
        }
        proof.push(json!({"profile":i.source_profile,"stage":i.source_stage,"payload_byte_exact":true,"alternate_module_semantic_pin":true,"cache_key_changed":true,"Apple_execution":false}));
    }
    save("positive-domains.json", &json!(proof));
}

#[test]
#[ignore = "requires immutable valid SPIR-V math mutations and source caches"]
fn joint_math_mutants_reject_validate_store_and_rechecksummed_load() {
    let c = config();
    let cases: Value =
        serde_json::from_slice(&fs::read(c["cache24_cases"].as_str().unwrap()).unwrap()).unwrap();
    let joint: Value =
        serde_json::from_slice(&fs::read(c["joint"].as_str().unwrap()).unwrap()).unwrap();
    let mut proof = vec![];
    let mut newly_closed = 0;
    for (n, j) in joint.as_array().unwrap().iter().enumerate() {
        let case = cases["caches"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["name"] == j["name"])
            .unwrap();
        let (i, mut a, original) = payload(case["source_cache"].as_str().unwrap());
        cache::validate(&i, &a, &original).unwrap();
        let b = fs::read(Path::new(c["main"].as_str().unwrap()).join(j["path"].as_str().unwrap()))
            .unwrap();
        assert_eq!(crate::sha256(&b), j["altered_sha256"].as_str().unwrap());
        assert_ne!(original, b);
        a.wgsl = compiler::emit_final_spirv(&b).unwrap().wgsl;
        a.wgsl_sha256 = crate::sha256(a.wgsl.as_bytes());
        a.lowered_sha256 = crate::sha256(&b);
        let err = cache::validate(&i, &a, &b).unwrap_err().to_string();
        if j["native_result"]["accepted_by_existing_lineage_gates"] == true {
            assert!(err.contains("original-final attestation"), "{err}");
            newly_closed += 1;
        }
        let dir = output(&format!("joint-{n}"));
        assert!(cache::store(&dir, &i, &a, &b).is_err());
        assert!(forged_load(&dir, &i, &a, &b).is_err());
        proof.push(json!({"profile":i.source_profile,"stage":i.source_stage,"validate_error":err,"store_rejected":true,"rechecksummed_load_rejected":true,"valid_canonical_altered_WGSL":true}));
    }
    assert_eq!(newly_closed, 13);
    assert_eq!(proof.len(), 23);
    save("joint-negatives.json", &json!(proof));
}

#[test]
#[ignore = "requires immutable source-domain cache corpus"]
fn valid_shaped_source_and_capability_mutations_fail_closed() {
    let c = config();
    let mut proof = vec![];
    for row in c["pins"].as_array().unwrap() {
        let (i, a, b) = payload(row["source_cache"].as_str().unwrap());
        let original = serde_json::to_value(&i).unwrap();
        let mut mutations: Vec<(String, Value)> = vec![];
        for field in [
            "original_resource_sha256",
            "original_dxbc_sha256",
            "translated_spirv_sha256",
        ] {
            let mut v = original.clone();
            v[field] = json!("a".repeat(64));
            mutations.push((field.into(), v));
        }
        for (field, value) in [
            ("source_profile", "unreviewed-renamed-profile"),
            ("source_uri", "d2rvs://unreviewed/ps.dxbc"),
            ("source_stage", "gs"),
            ("descriptor_remap_revision", "unreviewed-remap"),
            ("converter_revision", "unreviewed-converter"),
            ("target", "unreviewed-target"),
            ("naga_version", "unreviewed-naga"),
        ] {
            let mut v = original.clone();
            v[field] = json!(value);
            mutations.push((field.into(), v));
        }
        for (field, value) in [
            ("version", "unreviewed compiler"),
            ("declared_upstream_archive_sha256", &*"b".repeat(64)),
        ] {
            let mut v = original.clone();
            v["compiler"][field] = json!(value);
            mutations.push((format!("compiler.{field}"), v));
        }
        let mut v = original.clone();
        v["options"]["triangle_list_only"] = json!(!i.options.triangle_list_only);
        mutations.push(("triangle-domain".into(), v));
        let mut v = original.clone();
        v["options"]["draw_base_instance"] = json!({"group":0,"binding":126});
        mutations.push(("draw-base".into(), v));
        for n in 0..i.typed_buffer_views.len() {
            for field in [
                "source_first_element",
                "source_stride_bytes",
                "source_num_elements",
                "source_resource_bytes",
            ] {
                let mut v = original.clone();
                let old = v["typed_buffer_views"][n][field].as_u64().unwrap();
                v["typed_buffer_views"][n][field] = json!(old + 1);
                mutations.push((format!("view{n}.{field}"), v));
            }
        }
        if i.null_srv_fixture.is_some() {
            for (field, value) in [
                ("resource_is_null", json!(false)),
                ("dimension", json!("Texture3D")),
                ("accepted_host_provenance_sha256", json!("b".repeat(64))),
            ] {
                let mut v = original.clone();
                v["null_srv_fixture"][field] = value;
                mutations.push((format!("null.{field}"), v));
            }
            let mut v = original.clone();
            v["additional_null_srv_fixtures"]
                .as_array_mut()
                .unwrap()
                .pop();
            mutations.push(("incomplete-null-set".into(), v));
        }
        if i.lut_storage_view.is_some() {
            for (field, value) in [
                ("compiler_module_sha256", json!("b".repeat(64))),
                ("format", json!("Rgba32Float")),
                ("dimension", json!("D2")),
                ("depth", json!(64)),
                ("provenance_sha256", json!("a".repeat(64))),
            ] {
                let mut v = original.clone();
                v["lut_storage_view"][field] = value;
                mutations.push((format!("lut.{field}"), v));
            }
        }
        for (name, v) in mutations {
            let bad: cache::CacheIdentity = serde_json::from_value(v).unwrap();
            assert!(
                source_attestation::verify_known_final(&bad, &a, &b).is_err(),
                "{} {name}",
                row["name"]
            );
            assert!(cache::validate(&bad, &a, &b).is_err());
            proof.push(json!({"profile":i.source_profile,"stage":i.source_stage,"mutation":name,"shape_valid":true,"rejected":true}));
        }
    }
    save("domain-negatives.json", &json!(proof));
}

#[test]
#[ignore = "requires original cache metadata; proves delegation is not attestation"]
fn unrelated_integrity_is_not_claimed_as_original_attestation() {
    let c = config();
    let row = &c["pins"][0];
    let (mut i, a, b) = payload(row["source_cache"].as_str().unwrap());
    i.source_profile = "unprofiled-generic-integrity-only".into();
    assert!(source_attestation::verify_known_final(&i, &a, &b).is_err());
    i.original_dxbc_sha256 = "a".repeat(64);
    i.translated_spirv_sha256 = "b".repeat(64);
    assert!(!source_attestation::verify_known_final(&i, &a, &b).unwrap());
}
