//! Exact IEEE-754 f32 NaN classification for WGSL's missing IsNan operation.
//! Only the predicate representation changes; float values/math are untouched.
use crate::{
    ShaderError,
    lower::{Instruction, parse},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const REVISION: &str = "isnan-f32-ieee-bit-classification-v1";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rewrite {
    pub instruction_index: usize,
    pub lanes: u32,
    pub original: Vec<u32>,
    pub replacement: Vec<u32>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub revision: String,
    pub input_sha256: String,
    pub output_sha256: String,
    pub original_bound: u32,
    pub output_bound: u32,
    pub declarations: Vec<u32>,
    pub rewrites: Vec<Rewrite>,
    pub original_float_math_and_control_flow_unchanged: bool,
}
fn bad(s: &str) -> ShaderError {
    ShaderError::Unsupported(s.into())
}
fn typed_result(op: u16) -> bool {
    matches!(op, 1 | 12 | 41..=46 | 48..=52 | 55 | 57 | 59 | 61 | 65..=70 |
        77..=84 | 86..=98 | 100..=107 | 109..=124 | 126..=152 |
        154..=191 | 194..=205 | 207..=215 | 227 | 229..=242 | 245)
}
struct Builder {
    next: u32,
    declarations: Vec<u32>,
}
impl Builder {
    fn id(&mut self) -> Result<u32, ShaderError> {
        if self.next >= 1_048_575 {
            return Err(bad("IsNan ID bound"));
        }
        let id = self.next;
        self.next += 1;
        Ok(id)
    }
    fn constant(&mut self, ty: u32, bits: u32) -> Result<u32, ShaderError> {
        let id = self.id()?;
        Instruction::new(43, vec![ty, id, bits]).emit(&mut self.declarations);
        Ok(id)
    }
    fn splat(&mut self, ty: u32, scalar: u32, lanes: u32) -> Result<u32, ShaderError> {
        if lanes == 1 {
            return Ok(scalar);
        }
        let id = self.id()?;
        let mut args = vec![ty, id];
        args.extend(vec![scalar; lanes as usize]);
        Instruction::new(44, args).emit(&mut self.declarations);
        Ok(id)
    }
}

pub fn lower_f32_isnan(bytes: &[u8]) -> Result<(Vec<u8>, Report), ShaderError> {
    let (header, ins) = parse(bytes)?;
    let mut report = Report {
        revision: REVISION.into(),
        input_sha256: crate::sha256(bytes),
        output_sha256: crate::sha256(bytes),
        original_bound: header[3],
        output_bound: header[3],
        declarations: vec![],
        rewrites: vec![],
        original_float_math_and_control_flow_unchanged: true,
    };
    if !ins.iter().any(|i| i.op == 156) {
        return Ok((bytes.to_vec(), report));
    }
    let first_function = ins
        .iter()
        .position(|i| i.op == 54)
        .ok_or_else(|| bad("IsNan function absent"))?;
    let mut scalar = BTreeMap::new();
    let mut vectors = BTreeMap::new();
    let mut values = BTreeMap::new();
    for i in &ins {
        match i.op {
            20 if i.args.len() == 1 => {
                scalar.insert(i.args[0], "bool");
            }
            21 if i.args.len() == 3 && i.args[1..] == [32, 0] => {
                scalar.insert(i.args[0], "u32");
            }
            22 if i.args.len() == 2 && i.args[1] == 32 => {
                scalar.insert(i.args[0], "f32");
            }
            23 if i.args.len() == 3 && (2..=4).contains(&i.args[2]) => {
                vectors.insert(i.args[0], (i.args[1], i.args[2]));
            }
            _ => {}
        }
        if typed_result(i.op) && i.args.len() >= 2 {
            values.insert(i.args[1], i.args[0]);
        }
    }
    let shape = |id: u32| -> Result<(u32, u32), ShaderError> {
        if scalar.contains_key(&id) {
            Ok((id, 1))
        } else {
            vectors
                .get(&id)
                .copied()
                .ok_or_else(|| bad("IsNan scalar/vector32 type"))
        }
    };
    let mut builder = Builder {
        next: header[3],
        declarations: vec![],
    };
    let mut uint = scalar
        .iter()
        .find_map(|(&id, &kind)| (kind == "u32").then_some(id));
    let mut helpers = BTreeMap::new();
    let mut replacements = BTreeMap::new();
    for (at, i) in ins.iter().enumerate().filter(|(_, i)| i.op == 156) {
        if i.args.len() != 3 || at < first_function {
            return Err(bad("IsNan instruction extent or scope"));
        }
        let [bool_ty, result, operand] = <[u32; 3]>::try_from(i.args.as_slice()).unwrap();
        let operand_ty = *values
            .get(&operand)
            .ok_or_else(|| bad("IsNan unknown operand producer"))?;
        let (float_scalar, lanes) = shape(operand_ty)?;
        let (bool_scalar, bool_lanes) = shape(bool_ty)?;
        if scalar.get(&float_scalar) != Some(&"f32")
            || scalar.get(&bool_scalar) != Some(&"bool")
            || lanes != bool_lanes
        {
            return Err(bad(
                "IsNan requires matching f32/bool scalar or vector shape",
            ));
        }
        let u32_ty = if let Some(id) = uint {
            id
        } else {
            let id = builder.id()?;
            Instruction::new(21, vec![id, 32, 0]).emit(&mut builder.declarations);
            uint = Some(id);
            id
        };
        let (uint_ty, exponent, mantissa, zero, false_value) =
            if let Some(&v) = helpers.get(&(bool_ty, lanes)) {
                v
            } else {
                let uint_ty = if lanes == 1 {
                    u32_ty
                } else if let Some(id) = vectors
                    .iter()
                    .find_map(|(&id, &v)| (v == (u32_ty, lanes)).then_some(id))
                {
                    id
                } else {
                    let id = builder.id()?;
                    Instruction::new(23, vec![id, u32_ty, lanes]).emit(&mut builder.declarations);
                    id
                };
                let exp = builder.constant(u32_ty, 0x7f800000)?;
                let man = builder.constant(u32_ty, 0x007fffff)?;
                let zero = builder.constant(u32_ty, 0)?;
                let exp = builder.splat(uint_ty, exp, lanes)?;
                let man = builder.splat(uint_ty, man, lanes)?;
                let zero = builder.splat(uint_ty, zero, lanes)?;
                let f = builder.id()?;
                Instruction::new(42, vec![bool_scalar, f]).emit(&mut builder.declarations);
                let f = builder.splat(bool_ty, f, lanes)?;
                let value = (uint_ty, exp, man, zero, f);
                helpers.insert((bool_ty, lanes), value);
                value
            };
        let bits = builder.id()?;
        let exponent_bits = builder.id()?;
        let exponent_all_ones = builder.id()?;
        let mantissa_bits = builder.id()?;
        let mantissa_nonzero = builder.id()?;
        let replacement = vec![
            Instruction::new(124, vec![uint_ty, bits, operand]),
            Instruction::new(199, vec![uint_ty, exponent_bits, bits, exponent]),
            Instruction::new(
                170,
                vec![bool_ty, exponent_all_ones, exponent_bits, exponent],
            ),
            Instruction::new(199, vec![uint_ty, mantissa_bits, bits, mantissa]),
            Instruction::new(171, vec![bool_ty, mantissa_nonzero, mantissa_bits, zero]),
            Instruction::new(
                169,
                vec![
                    bool_ty,
                    result,
                    exponent_all_ones,
                    mantissa_nonzero,
                    false_value,
                ],
            ),
        ];
        let mut original_words = vec![];
        i.emit(&mut original_words);
        let mut replacement_words = vec![];
        for instruction in &replacement {
            instruction.emit(&mut replacement_words);
        }
        report.rewrites.push(Rewrite {
            instruction_index: at,
            lanes,
            original: original_words,
            replacement: replacement_words,
        });
        replacements.insert(at, replacement);
    }
    let mut words = header;
    words[3] = builder.next;
    for (at, i) in ins.iter().enumerate() {
        if at == first_function {
            words.extend_from_slice(&builder.declarations);
        }
        if let Some(replacement) = replacements.get(&at) {
            for r in replacement {
                r.emit(&mut words);
            }
        } else {
            i.emit(&mut words);
        }
    }
    let output: Vec<_> = words.into_iter().flat_map(u32::to_le_bytes).collect();
    report.output_bound = builder.next;
    report.output_sha256 = crate::sha256(&output);
    report.declarations = builder.declarations;
    Ok((output, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(lanes: u32) -> Vec<u8> {
        let mut words = vec![0x07230203, 0x10000, 0, 30, 0];
        let mut instructions = vec![(22, vec![1, 32]), (20, vec![2])];
        let (float_ty, bool_ty) = if lanes == 1 {
            (1, 2)
        } else {
            instructions.extend([(23, vec![3, 1, lanes]), (23, vec![4, 2, lanes])]);
            (3, 4)
        };
        instructions.extend([
            (54, vec![1, 5, 0, 6]),
            (55, vec![float_ty, 7]),
            (156, vec![bool_ty, 8, 7]),
            (56, vec![]),
        ]);
        for (op, args) in instructions {
            Instruction::new(op, args).emit(&mut words);
        }
        words.into_iter().flat_map(u32::to_le_bytes).collect()
    }
    #[test]
    fn scalar_and_vectors_preserve_source_projection_and_are_idempotent() {
        for lanes in 1..=4 {
            let source = fixture(lanes);
            let (output, report) = lower_f32_isnan(&source).unwrap();
            assert_eq!(report.rewrites.len(), 1);
            assert_eq!(report.rewrites[0].lanes, lanes);
            let mut words: Vec<u32> = output
                .chunks_exact(4)
                .map(|x| u32::from_le_bytes(x.try_into().unwrap()))
                .collect();
            let declarations = words
                .windows(report.declarations.len())
                .position(|w| w == report.declarations)
                .unwrap();
            words.drain(declarations..declarations + report.declarations.len());
            for r in &report.rewrites {
                let start = words
                    .windows(r.replacement.len())
                    .position(|w| w == r.replacement)
                    .unwrap();
                words.splice(start..start + r.replacement.len(), r.original.clone());
            }
            words[3] = report.original_bound;
            assert_eq!(
                source,
                words
                    .into_iter()
                    .flat_map(u32::to_le_bytes)
                    .collect::<Vec<_>>()
            );
            let (twice, r) = lower_f32_isnan(&output).unwrap();
            assert_eq!(twice, output);
            assert!(r.rewrites.is_empty());
        }
    }
    #[test]
    fn all_nan_mantissas_both_signs_and_non_nan_exponents_match_ieee() {
        let classify = |bits: u32| (bits & 0x7f800000) == 0x7f800000 && (bits & 0x007fffff) != 0;
        for sign in [0, 0x80000000] {
            for mantissa in 0..=0x007fffff {
                let bits = sign | 0x7f800000 | mantissa;
                assert_eq!(classify(bits), f32::from_bits(bits).is_nan());
            }
            for exponent in 0..255 {
                for mantissa in [0, 1, 0x003fffff, 0x00400000, 0x007fffff] {
                    let bits = sign | (exponent << 23) | mantissa;
                    assert!(!classify(bits));
                    assert!(!f32::from_bits(bits).is_nan());
                }
            }
        }
    }
    #[test]
    fn bad_isnan_arity_and_float_width_reject_without_panic() {
        for n in 0..3 {
            let (mut h, ins) = parse(&fixture(1)).unwrap();
            for mut i in ins {
                if i.op == 156 {
                    i.args.truncate(n);
                }
                i.emit(&mut h);
            }
            assert!(
                lower_f32_isnan(&h.into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>())
                    .is_err()
            );
        }
        let (mut h, ins) = parse(&fixture(1)).unwrap();
        for mut i in ins {
            if i.op == 22 {
                i.args[1] = 64;
            }
            i.emit(&mut h);
        }
        assert!(
            lower_f32_isnan(&h.into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>()).is_err()
        );
    }

    #[test]
    fn generated_integer_program_classifies_mixed_lanes_exactly() {
        fn decode(w: &[u32]) -> Vec<(u16, Vec<u32>)> {
            let mut result = vec![];
            let mut at = 0;
            while at < w.len() {
                let n = (w[at] >> 16) as usize;
                result.push((w[at] as u16, w[at + 1..at + n].to_vec()));
                at += n;
            }
            result
        }
        let patterns = [
            0, 0x80000000, 1, 0x80000001, 0x007fffff, 0x00800000, 0x3f800000, 0x7f7fffff,
            0x7f800000, 0xff800000, 0x7f800001, 0xff800001, 0x7fc00000, 0xffc00000, 0x7fffffff,
            0xffffffff,
        ];
        for lanes in 1..=4 {
            let (_, report) = lower_f32_isnan(&fixture(lanes)).unwrap();
            let mut constants = BTreeMap::<u32, Vec<u32>>::new();
            for (op, a) in decode(&report.declarations) {
                match op {
                    21 | 23 => {}
                    42 => {
                        constants.insert(a[1], vec![0]);
                    }
                    43 => {
                        constants.insert(a[1], vec![a[2]]);
                    }
                    44 => {
                        let v = a[2..].iter().map(|id| constants[id][0]).collect();
                        constants.insert(a[1], v);
                    }
                    _ => panic!("unexpected declaration {op}"),
                }
            }
            let rewrite = &report.rewrites[0];
            for offset in 0..patterns.len() {
                let input: Vec<_> = (0..lanes as usize)
                    .map(|lane| patterns[(offset + lane * 5) % patterns.len()])
                    .collect();
                let mut values = constants.clone();
                values.insert(rewrite.original[3], input.clone());
                for (op, a) in decode(&rewrite.replacement) {
                    let v = match op {
                        124 => values[&a[2]].clone(),
                        199 => values[&a[2]]
                            .iter()
                            .zip(&values[&a[3]])
                            .map(|(x, y)| x & y)
                            .collect(),
                        170 => values[&a[2]]
                            .iter()
                            .zip(&values[&a[3]])
                            .map(|(x, y)| u32::from(x == y))
                            .collect(),
                        171 => values[&a[2]]
                            .iter()
                            .zip(&values[&a[3]])
                            .map(|(x, y)| u32::from(x != y))
                            .collect(),
                        169 => values[&a[2]]
                            .iter()
                            .zip(&values[&a[3]])
                            .zip(&values[&a[4]])
                            .map(|((condition, yes), no)| if *condition != 0 { *yes } else { *no })
                            .collect(),
                        _ => panic!("unexpected operation {op}"),
                    };
                    values.insert(a[1], v);
                }
                assert_eq!(
                    values[&rewrite.original[2]],
                    input
                        .iter()
                        .map(|bits| u32::from(f32::from_bits(*bits).is_nan()))
                        .collect::<Vec<_>>()
                );
            }
        }
    }

    #[test]
    #[ignore = "requires retained original IsNan corpus and standalone proof"]
    fn actual_programs_use_central_emitter_and_canonical_cache_verification() {
        use serde_json::{Value, json};
        let dir = std::path::PathBuf::from(std::env::var_os("D2R_ISNAN_EVIDENCE").unwrap());
        let proof: Value =
            serde_json::from_slice(&std::fs::read(dir.join("ACTUAL_PROOF02.json")).unwrap())
                .unwrap();
        let mut rows = vec![];
        for row in proof["rows"].as_array().unwrap() {
            let expected = &row["checks"][1]["naga"];
            if expected["status"] != "WGSL_CPU_VALID" {
                continue;
            }
            let source = std::fs::read(row["source_spv"].as_str().unwrap()).unwrap();
            assert_eq!(
                crate::sha256(&source),
                row["source_sha256"].as_str().unwrap()
            );
            let emitted = crate::compiler::emit_final_spirv(&source).unwrap();
            assert_eq!(
                crate::sha256(emitted.wgsl.as_bytes()),
                expected["wgsl_sha256"].as_str().unwrap()
            );
            crate::cache_wgsl::verify(&source, &emitted.wgsl).unwrap();
            assert!(crate::cache_wgsl::verify(&source, &(emitted.wgsl.clone() + "\n")).is_err());
            assert_eq!(
                crate::sha256(&source),
                row["source_sha256"].as_str().unwrap()
            );
            rows.push(json!({"source":row["dxbc_sha256"],"source_sha256":row["source_sha256"],"wgsl_sha256":crate::sha256(emitted.wgsl.as_bytes()),"canonical_replay":true,"changed_text_rejected":true}));
        }
        assert!(rows.len() >= 18);
        std::fs::write(
            dir.join("CENTRAL_EMITTER03.json"),
            serde_json::to_vec_pretty(&rows).unwrap(),
        )
        .unwrap();
    }
}
