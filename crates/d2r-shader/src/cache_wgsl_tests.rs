use crate::{ConvertedShader, cache, compiler};
use serde_json::{Value, json};
use std::{fs, path::PathBuf, time::Instant};
fn config() -> Value {
    serde_json::from_slice(
        &fs::read(std::env::var_os("D2R_CACHE_CASES").expect("D2R_CACHE_CASES")).unwrap(),
    )
    .unwrap()
}
fn output() -> PathBuf {
    let p = PathBuf::from(std::env::var_os("D2R_CACHE_OUTPUT").expect("D2R_CACHE_OUTPUT"));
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
#[test]
fn canonical_final_spirv_rejects_bounded_malformed_inputs_without_lowering() {
    for n in 0..256 {
        assert!(compiler::emit_final_spirv(&vec![0; n]).is_err());
    }
    let words = [0x07230203u32, 0x10000, 0, 2, 0, (1 << 16) | 19];
    let b: Vec<u8> = words.into_iter().flat_map(u32::to_le_bytes).collect();
    assert!(compiler::emit_final_spirv(&b).is_err());
    assert!(compiler::emit_final_spirv(&vec![0; 4 * 1024 * 1024 + 4]).is_err());
}
#[test]
#[ignore = "requires immutable original final-module corpus"]
fn every_original_final_module_reemits_exact_wgsl_and_records_timing() {
    let mut rows = vec![];
    let c = config();
    assert!(c["positive"].as_array().unwrap().len() >= 28);
    for case in c["positive"].as_array().unwrap() {
        let b = fs::read(case["lowered"].as_str().unwrap()).unwrap();
        let text = fs::read_to_string(case["wgsl"].as_str().unwrap()).unwrap();
        let t = Instant::now();
        let emitted = compiler::emit_final_spirv(&b).unwrap();
        let micros = t.elapsed().as_micros();
        assert_eq!(emitted.wgsl, text, "{}", case["name"]);
        crate::cache_wgsl::verify(&b, &text).unwrap();
        rows.push(json!({"name":case["name"],"lowered_bytes":b.len(),"wgsl_bytes":text.len(),"elapsed_microseconds":micros,"byte_exact":true}));
    }
    fs::write(
        output().join("canonical-timings.json"),
        serde_json::to_vec_pretty(
            &json!({"scope":"accepted final lowered -> WGSL only","GPU":false,"rows":rows}),
        )
        .unwrap(),
    )
    .unwrap();
}
#[test]
#[ignore = "requires original cache envelopes and valid math mutations"]
fn changed_valid_rehashed_wgsl_is_rejected_by_validate_store_and_load() {
    let c = config();
    let mut rows = vec![];
    let out = output();
    for case in c["caches"].as_array().unwrap() {
        let (i, original, b) = payload(case["source_cache"].as_str().unwrap());
        cache::validate(&i, &original, &b).unwrap();
        let mut bad = original.clone();
        bad.wgsl = fs::read_to_string(case["wgsl_mutant"].as_str().unwrap()).unwrap();
        assert_ne!(bad.wgsl, original.wgsl);
        bad.wgsl_sha256 = crate::sha256(bad.wgsl.as_bytes());
        let m = naga::front::wgsl::parse_str(&bad.wgsl).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&m)
        .unwrap();
        let e = cache::validate(&i, &bad, &b).unwrap_err();
        assert!(e.to_string().contains("canonical"), "{e}");
        let dir = out.join(format!(
            "mutated-{}-{}",
            case["name"].as_str().unwrap(),
            std::process::id()
        ));
        fs::create_dir(&dir).unwrap();
        assert!(cache::store(&dir, &i, &bad, &b).is_err());
        let p = serde_json::to_vec(&json!({"identity":i,"artifact":bad,"lowered":b})).unwrap();
        let envelope = json!({"payload_sha256":crate::sha256(&p),"payload":p});
        fs::write(
            dir.join(format!("{}.json", i.key().unwrap())),
            serde_json::to_vec(&envelope).unwrap(),
        )
        .unwrap();
        let e2 = cache::load(&dir, &i).unwrap_err();
        assert!(e2.to_string().contains("canonical"), "{e2}");
        let mut whitespace = original.clone();
        whitespace.wgsl.push('\n');
        whitespace.wgsl_sha256 = crate::sha256(whitespace.wgsl.as_bytes());
        assert!(cache::validate(&i, &whitespace, &b).is_err());
        rows.push(json!({"profile":i.source_profile,"stage":i.source_stage,"valid_math_mutant":true,"validate_rejected":true,"store_rejected":true,"load_rejected_with_recomputed_checksums":true,"canonical_whitespace_rejected":true}));
    }
    fs::write(
        out.join("rehashed-wgsl-negatives.json"),
        serde_json::to_vec_pretty(&rows).unwrap(),
    )
    .unwrap();
}
#[test]
#[ignore = "characterizes existing lineage guards; not a universal source-proof assertion"]
fn jointly_rehashed_lowered_and_wgsl_characterizes_family_lineage_gates() {
    let c = config();
    let mut rows = vec![];
    for case in c["caches"].as_array().unwrap() {
        let (i, mut a, b) = payload(case["source_cache"].as_str().unwrap());
        let (h, mut ins) = crate::lower::parse(&b).unwrap();
        let mut changed = false;
        let mut old_op = 0;
        for x in &mut ins {
            let new = match x.op {
                129 => 131,
                131 => 129,
                128 => 130,
                130 => 128,
                133 => 136,
                136 => 133,
                _ => continue,
            };
            old_op = x.op;
            x.op = new;
            changed = true;
            break;
        }
        // Some fullscreen stages contain only source Fma. A same-width Fmix
        // is a deliberately wrong but type-compatible characterization module.
        if !changed {
            for x in &mut ins {
                if x.op == 12 && x.args.len() == 7 && x.args[3] == 50 {
                    old_op = 12;
                    x.args[3] = 46;
                    changed = true;
                    break;
                }
            }
        }
        assert!(changed);
        let mut words = h;
        for x in &ins {
            x.emit(&mut words)
        }
        let altered: Vec<u8> = words.into_iter().flat_map(u32::to_le_bytes).collect();
        assert_ne!(altered, b);
        let emitted = compiler::emit_final_spirv(&altered).unwrap();
        a.lowered_sha256 = crate::sha256(&altered);
        a.wgsl = emitted.wgsl;
        a.wgsl_sha256 = crate::sha256(a.wgsl.as_bytes());
        let r = cache::validate(&i, &a, &altered);
        rows.push(json!({"profile":i.source_profile,"stage":i.source_stage,"changed_source_opcode":old_op,"accepted_by_existing_lineage_gates":r.is_ok(),"error":r.err().map(|e|e.to_string()),"scope":"descriptive unresolved original -> lowered lineage, no shader admitted/executed"}));
    }
    fs::write(
        output().join("joint-lineage-characterization.json"),
        serde_json::to_vec_pretty(&rows).unwrap(),
    )
    .unwrap();
}
