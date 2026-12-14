//! Declaration-only workaround for Naga 30.0.1 SPIR-V image-coordinate lookup.
//! Missing integer coordinate vectors are declared without rewriting any source
//! instruction. This does not admit resources or extend runtime profile support.
use crate::{
    ShaderError,
    lower::{Instruction, parse},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const REVISION: &str = "image-coordinate-integer-declarations-v1";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Declaration {
    pub result_id: u32,
    pub scalar_type_id: u32,
    pub lanes: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub revision: String,
    pub input_sha256: String,
    pub output_sha256: String,
    pub original_bound: u32,
    pub output_bound: u32,
    pub declarations: Vec<Declaration>,
    pub original_instruction_words_unchanged: bool,
}

fn unsupported(s: &str) -> ShaderError {
    ShaderError::Unsupported(s.into())
}

// These core instructions have Result Type, Result ID as their first operands.
// Unrecognized producers remain unsupported, rather than inferring operand roles.
fn typed_result(op: u16) -> bool {
    matches!(op, 41..=46 | 48..=52 | 55 | 57 | 59 | 61 | 65..=70 |
        77..=84 | 86..=98 | 100..=107 | 109..=124 | 126..=152 |
        154..=191 | 194..=205 | 207..=215 | 227 | 229..=242 | 245)
}

pub fn ensure_integer_coordinate_types(bytes: &[u8]) -> Result<(Vec<u8>, Report), ShaderError> {
    let (mut header, ins) = parse(bytes)?;
    let old_bound = header[3];
    let mut integers = BTreeSet::new();
    let mut vectors = BTreeMap::new();
    let mut images = BTreeMap::new();
    let mut values = BTreeMap::new();
    let named: BTreeSet<_> = ins
        .iter()
        .filter(|i| i.op == 5)
        .map(|i| i.args[0])
        .collect();
    for i in &ins {
        match i.op {
            21 if i.args.len() == 3 && i.args[1] == 32 && i.args[2] <= 1 => {
                integers.insert(i.args[0]);
            }
            23 if i.args.len() == 3 => {
                vectors.insert(i.args[0], (i.args[1], i.args[2]));
            }
            25 if i.args.len() >= 8 => {
                images.insert(i.args[0], i.args[2]);
            }
            _ => {}
        }
        if typed_result(i.op) && i.args.len() >= 2 {
            values.insert(i.args[1], i.args[0]);
        }
    }
    let mut needed = BTreeSet::new();
    for i in &ins {
        let (image, coordinate) = match i.op {
            95 | 98 if i.args.len() >= 4 => (i.args[2], i.args[3]),
            99 if i.args.len() >= 3 => (i.args[0], i.args[1]),
            95 | 98 | 99 => {
                return Err(ShaderError::Invalid(
                    "image coordinate instruction extent".into(),
                ));
            }
            _ => continue,
        };
        let image_ty = values
            .get(&image)
            .ok_or_else(|| unsupported("image coordinate image producer"))?;
        let dim = images
            .get(image_ty)
            .ok_or_else(|| unsupported("image coordinate image type"))?;
        let lanes = match dim {
            0 | 5 => continue,
            1 => 2,
            2 | 3 => 3,
            _ => continue,
        };
        let coordinate_ty = values
            .get(&coordinate)
            .ok_or_else(|| unsupported("image coordinate value producer"))?;
        let Some(&(scalar, _)) = vectors.get(coordinate_ty) else {
            continue;
        };
        if integers.contains(&scalar)
            && !vectors
                .iter()
                .any(|(id, v)| !named.contains(id) && *v == (scalar, lanes))
        {
            if vectors.values().any(|v| *v == (scalar, lanes)) {
                return Err(unsupported(
                    "named integer coordinate type requires frontend fix",
                ));
            }
            needed.insert((scalar, lanes));
        }
    }
    let mut declarations = Vec::new();
    for (scalar, lanes) in needed {
        let result_id = header[3];
        if result_id >= 1_048_575 {
            return Err(unsupported("image coordinate ID bound"));
        }
        header[3] += 1;
        declarations.push(Declaration {
            result_id,
            scalar_type_id: scalar,
            lanes,
        });
    }
    let output = if declarations.is_empty() {
        bytes.to_vec()
    } else {
        let first_function = ins
            .iter()
            .position(|i| i.op == 54)
            .ok_or_else(|| unsupported("image coordinate function absent"))?;
        let mut words = header.clone();
        for (at, i) in ins.iter().enumerate() {
            if at == first_function {
                for d in &declarations {
                    Instruction::new(23, vec![d.result_id, d.scalar_type_id, d.lanes])
                        .emit(&mut words);
                }
            }
            i.emit(&mut words);
        }
        words.into_iter().flat_map(u32::to_le_bytes).collect()
    };
    let report = Report {
        revision: REVISION.into(),
        input_sha256: crate::sha256(bytes),
        output_sha256: crate::sha256(&output),
        original_bound: old_bound,
        output_bound: header[3],
        declarations,
        original_instruction_words_unchanged: true,
    };
    Ok((output, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(signed: u32, existing: bool) -> Vec<u8> {
        let mut w = vec![0x07230203, 0x10000, 0, 30, 0];
        let mut ins = vec![
            (21, vec![1, 32, signed]),
            (22, vec![2, 32]),
            (23, vec![3, 1, 3]),
            (25, vec![4, 2, 1, 0, 1, 0, 1, 0]),
        ];
        if existing {
            ins.push((23, vec![5, 1, 2]));
        }
        ins.extend([
            (54, vec![2, 6, 0, 7]),
            (61, vec![4, 8, 9]),
            (124, vec![3, 10, 11]),
            (95, vec![2, 12, 8, 10]),
            (56, vec![]),
        ]);
        for (op, args) in ins {
            Instruction::new(op, args).emit(&mut w);
        }
        w.into_iter().flat_map(u32::to_le_bytes).collect()
    }
    #[test]
    fn declaration_only_signed_and_unsigned_idempotent() {
        for signed in [0, 1] {
            let source = fixture(signed, false);
            let (out, r) = ensure_integer_coordinate_types(&source).unwrap();
            assert_eq!(r.declarations.len(), 1);
            assert_eq!(r.output_bound, 31);
            let (mut h, mut ins) = parse(&out).unwrap();
            h[3] = r.original_bound;
            ins.retain(|i| !(i.op == 23 && i.args == [30, 1, 2]));
            for i in ins {
                i.emit(&mut h);
            }
            assert_eq!(
                source,
                h.into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>()
            );
            let (again, r) = ensure_integer_coordinate_types(&out).unwrap();
            assert_eq!(out, again);
            assert!(r.declarations.is_empty());
        }
    }
    #[test]
    fn existing_type_and_no_image_are_byte_exact() {
        let source = fixture(1, true);
        assert_eq!(source, ensure_integer_coordinate_types(&source).unwrap().0);
        let source: Vec<u8> = [0x07230203u32, 0x10000, 0, 1, 0]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        assert_eq!(source, ensure_integer_coordinate_types(&source).unwrap().0);
    }
    #[test]
    fn malformed_extent_is_error() {
        for n in 0..40 {
            assert!(ensure_integer_coordinate_types(&vec![0; n]).is_err());
        }
    }
    #[test]
    fn named_equivalent_type_is_not_duplicated() {
        let source = fixture(1, true);
        let (mut h, ins) = parse(&source).unwrap();
        Instruction::new(5, vec![5, 0x007879]).emit(&mut h);
        for i in ins {
            i.emit(&mut h);
        }
        let source: Vec<_> = h.into_iter().flat_map(u32::to_le_bytes).collect();
        assert!(
            ensure_integer_coordinate_types(&source)
                .unwrap_err()
                .to_string()
                .contains("named integer")
        );
    }
    #[test]
    fn unrecognized_coordinate_producer_is_unresolved() {
        let source = fixture(1, false);
        let (mut h, ins) = parse(&source).unwrap();
        for mut i in ins {
            if i.op == 124 {
                i.op = 60000;
            }
            i.emit(&mut h);
        }
        let source: Vec<_> = h.into_iter().flat_map(u32::to_le_bytes).collect();
        assert!(
            ensure_integer_coordinate_types(&source)
                .unwrap_err()
                .to_string()
                .contains("value producer")
        );
    }

    #[test]
    fn central_emitter_rejects_short_operands_without_panicking() {
        for (op, minimum) in [(5, 2), (21, 3), (23, 3), (25, 8), (95, 4), (98, 4), (99, 3)] {
            for count in 0..minimum {
                let mut words = vec![0x07230203, 0x10000, 0, 30, 0];
                Instruction::new(op, vec![1; count]).emit(&mut words);
                let bytes: Vec<_> = words.into_iter().flat_map(u32::to_le_bytes).collect();
                let outcome =
                    std::panic::catch_unwind(|| crate::compiler::emit_final_spirv(&bytes));
                assert!(outcome.is_ok(), "opcode {op}, operands {count}");
                assert!(outcome.unwrap().is_err());
            }
        }
    }

    #[test]
    #[ignore = "requires retained parser44 original SPIR-V and proof"]
    fn actual_three_originals_use_emitter_and_canonical_replay() {
        use serde_json::json;
        let dir = std::path::PathBuf::from(std::env::var_os("D2R_PARSER_EVIDENCE").unwrap());
        let output = std::path::PathBuf::from(std::env::var_os("D2R_PARSER_OUTPUT").unwrap());
        std::fs::create_dir_all(&output).unwrap();
        let proof: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("PROOF01.json")).unwrap()).unwrap();
        let mut rows = Vec::new();
        for case in proof["records"].as_array().unwrap() {
            let control = &case["cases"][0];
            let source = std::fs::read(control["path"].as_str().unwrap()).unwrap();
            let original_sha = crate::sha256(&source);
            assert_eq!(original_sha, control["sha256"].as_str().unwrap());
            let expected = &case["cases"][1]["naga"];
            let result = crate::compiler::emit_final_spirv(&source);
            let options = crate::ConversionOptions {
                r32_uint_bindings: vec![],
                draw_base_instance: None,
                triangle_list_only: false,
            };
            if expected["status"] == "WGSL_CPU_VALID" {
                let emitted = result.unwrap();
                assert_eq!(
                    crate::sha256(emitted.wgsl.as_bytes()),
                    expected["wgsl_sha256"].as_str().unwrap()
                );
                let (artifact, lowered) = crate::convert_spirv(&source, &options).unwrap();
                assert_eq!(lowered, source);
                assert_eq!(artifact.input_sha256, original_sha);
                assert_eq!(artifact.lowered_sha256, original_sha);
                assert_eq!(artifact.wgsl, emitted.wgsl);
                crate::cache_wgsl::verify(&source, &artifact.wgsl).unwrap();
                assert!(
                    crate::cache_wgsl::verify(&source, &(artifact.wgsl.clone() + "\n")).is_err()
                );
                std::fs::write(
                    output.join(format!("{}.wgsl", case["dxbc_sha256"].as_str().unwrap())),
                    &artifact.wgsl,
                )
                .unwrap();
                rows.push(json!({"dxbc":case["dxbc_sha256"],"source_sha256":original_sha,"status":"WGSL_CPU_VALID","wgsl_sha256":artifact.wgsl_sha256,"lowered_bytes_unchanged":true,"canonical_replay":true,"changed_text_rejected":true}));
            } else {
                let error = result.err().expect("NaN remains unsupported").to_string();
                assert!(
                    error.contains("Naga IR") && error.contains("NaN"),
                    "{error}"
                );
                assert!(crate::convert_spirv(&source, &options).is_err());
                rows.push(json!({"dxbc":case["dxbc_sha256"],"source_sha256":original_sha,"status":"NAN_IR_UNSUPPORTED","error":error}));
            }
            assert_eq!(crate::sha256(&source), original_sha);
        }
        std::fs::write(
            output.join("actual-emitter.json"),
            serde_json::to_vec_pretty(&rows).unwrap(),
        )
        .unwrap();
    }

    #[test]
    #[ignore = "requires accepted cache24 final modules and original cache envelopes"]
    fn accepted_final_modules_and_cache_keys_are_unchanged() {
        use serde_json::{Value, json};
        let config: Value = serde_json::from_slice(
            &std::fs::read(std::env::var_os("D2R_CACHE_CASES").unwrap()).unwrap(),
        )
        .unwrap();
        let output = std::path::PathBuf::from(std::env::var_os("D2R_PARSER_OUTPUT").unwrap());
        std::fs::create_dir_all(&output).unwrap();
        let mut modules = Vec::new();
        for case in config["positive"].as_array().unwrap() {
            let source = std::fs::read(case["lowered"].as_str().unwrap()).unwrap();
            let (normalized, report) = ensure_integer_coordinate_types(&source).unwrap();
            assert_eq!(source, normalized);
            assert!(report.declarations.is_empty());
            let expected = std::fs::read_to_string(case["wgsl"].as_str().unwrap()).unwrap();
            let emitted = crate::compiler::emit_final_spirv(&source).unwrap();
            assert_eq!(emitted.wgsl, expected);
            crate::cache_wgsl::verify(&source, &expected).unwrap();
            modules.push(json!({"name":case["name"],"source_sha256":crate::sha256(&source),"wgsl_sha256":crate::sha256(expected.as_bytes()),"byte_exact":true}));
        }
        let mut caches = Vec::new();
        for (n, case) in config["caches"].as_array().unwrap().iter().enumerate() {
            let envelope: Value = serde_json::from_slice(
                &std::fs::read(case["source_cache"].as_str().unwrap()).unwrap(),
            )
            .unwrap();
            let payload: Vec<u8> = serde_json::from_value(envelope["payload"].clone()).unwrap();
            assert_eq!(
                crate::sha256(&payload),
                envelope["payload_sha256"].as_str().unwrap()
            );
            let data: Value = serde_json::from_slice(&payload).unwrap();
            let identity: crate::cache::CacheIdentity =
                serde_json::from_value(data["identity"].clone()).unwrap();
            let artifact: crate::ConvertedShader =
                serde_json::from_value(data["artifact"].clone()).unwrap();
            let lowered: Vec<u8> = serde_json::from_value(data["lowered"].clone()).unwrap();
            let key = identity.key().unwrap();
            assert_eq!(
                std::path::Path::new(case["source_cache"].as_str().unwrap())
                    .file_stem()
                    .unwrap()
                    .to_str()
                    .unwrap(),
                key
            );
            let dest = output.join(format!("cache-{n}"));
            crate::cache::store(&dest, &identity, &artifact, &lowered).unwrap();
            let (loaded, loaded_bytes) = crate::cache::load(&dest, &identity).unwrap().unwrap();
            assert_eq!(loaded_bytes, lowered);
            assert_eq!(
                serde_json::to_value(loaded).unwrap(),
                serde_json::to_value(&artifact).unwrap()
            );
            assert_eq!(key, identity.key().unwrap());
            caches.push(json!({"name":case["name"],"key":key,"payload_replayed_exact":true}));
        }
        std::fs::write(
            output.join("accepted-regression.json"),
            serde_json::to_vec_pretty(&json!({"modules":modules,"caches":caches})).unwrap(),
        )
        .unwrap();
    }
}
