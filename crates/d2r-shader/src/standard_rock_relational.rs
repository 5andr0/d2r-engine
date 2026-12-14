//! Exact Standard rock predicate representation. No float value is replaced.
use crate::{
    ShaderError,
    lower::{Instruction, parse},
};
use serde::{Deserialize, Serialize};
pub const REVISION: &str = "standardrock-isnan-ieee32-bits-reuse-type-v2";
pub const SOURCE: &str = "7e76a74643ae9aada47bfa01e28238ae0e276e9b8fc97a82bfa9c2f68097e98a";
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub revision: String,
    pub post_integer: Option<crate::integer::IntegerReport>,
    pub input_sha256: String,
    pub output_sha256: String,
    pub original_instruction: usize,
    pub original_result: u32,
    pub original_operand: u32,
    pub added_ids: Vec<u32>,
    pub source_float_arithmetic_unchanged: bool,
    pub source_control_flow_unchanged: bool,
}
pub fn lower(bytes: &[u8]) -> Result<(Vec<u8>, Report), ShaderError> {
    if crate::sha256(bytes) != SOURCE {
        return Err(ShaderError::Unsupported(
            "exact Standard rock IsNan source".into(),
        ));
    }
    lower_admitted(bytes)
}
pub(crate) fn lower_unit(bytes: &[u8]) -> Result<(Vec<u8>, Report), ShaderError> {
    if crate::sha256(bytes) != crate::standard_rock_unit::NORMALIZED_PS {
        return Err(ShaderError::Unsupported(
            "strict UNIT exact IsNan source".into(),
        ));
    }
    lower_admitted(bytes)
}
fn lower_admitted(bytes: &[u8]) -> Result<(Vec<u8>, Report), ShaderError> {
    let (mut h, ins) = parse(bytes)?;
    let found: Vec<_> = ins
        .iter()
        .enumerate()
        .filter(|(_, i)| i.op == 156)
        .collect();
    if found.len() != 1
        || found[0].1.args != [493, 497, 487]
        || !ins.iter().any(|i| i.op == 21 && i.args == [37, 32, 0])
        || !ins.iter().any(|i| i.op == 23 && i.args == [610, 37, 2])
        || !ins.iter().any(|i| i.op == 23 && i.args == [179, 5, 2])
        || !ins.iter().any(|i| i.op == 23 && i.args == [493, 183, 2])
    {
        return Err(ShaderError::Unsupported(
            "exact float2 IsNan declaration/use".into(),
        ));
    }
    let n = found[0].0;
    let first = h[3];
    let id = |v: u32| first + v;
    let decl = vec![
        Instruction::new(43, vec![37, id(1), 0x7f800000]),
        Instruction::new(43, vec![37, id(2), 0x007fffff]),
        Instruction::new(43, vec![37, id(3), 0]),
        Instruction::new(44, vec![610, id(4), id(1), id(1)]),
        Instruction::new(44, vec![610, id(5), id(2), id(2)]),
        Instruction::new(44, vec![610, id(6), id(3), id(3)]),
        Instruction::new(42, vec![183, id(12)]),
        Instruction::new(44, vec![493, id(13), id(12), id(12)]),
    ];
    let replacement = vec![
        Instruction::new(124, vec![610, id(7), 487]),
        Instruction::new(199, vec![610, id(8), id(7), id(4)]),
        Instruction::new(170, vec![493, id(9), id(8), id(4)]),
        Instruction::new(199, vec![610, id(10), id(7), id(5)]),
        Instruction::new(171, vec![493, id(11), id(10), id(6)]),
        Instruction::new(169, vec![493, 497, id(9), id(11), id(13)]),
    ];
    h[3] = id(14);
    let mut words = h;
    let mut inserted = false;
    for (at, i) in ins.iter().enumerate() {
        if i.op == 54 && !inserted {
            for d in &decl {
                d.emit(&mut words)
            }
            inserted = true;
        }
        if at == n {
            for r in &replacement {
                r.emit(&mut words)
            }
        } else {
            i.emit(&mut words)
        }
    }
    if !inserted {
        return Err(ShaderError::Invalid("predicate function absent".into()));
    }
    let output: Vec<_> = words.into_iter().flat_map(u32::to_le_bytes).collect();
    let r = Report {
        post_integer: None,
        revision: REVISION.into(),
        input_sha256: crate::sha256(bytes),
        output_sha256: crate::sha256(&output),
        original_instruction: n,
        original_result: 497,
        original_operand: 487,
        added_ids: (first + 1..id(14)).collect(),
        source_float_arithmetic_unchanged: true,
        source_control_flow_unchanged: true,
    };
    Ok((output, r))
}
#[cfg(test)]
mod tests {
    #[test]
    fn ieee_nan_bits_exhaustive_mantissas_and_all_exponent_classes() {
        let classify = |x: u32| (x & 0x7f800000) == 0x7f800000 && (x & 0x007fffff) != 0;
        for sign in [0, 0x80000000] {
            for m in 0..=0x007fffff {
                let b = sign | 0x7f800000 | m;
                assert_eq!(classify(b), f32::from_bits(b).is_nan());
            }
            for e in 0..255 {
                for m in [0, 1, 0x003fffff, 0x00400000, 0x007fffff] {
                    let b = sign | (e << 23) | m;
                    assert!(!classify(b));
                    assert!(!f32::from_bits(b).is_nan());
                }
            }
        }
    }
    #[test]
    fn unknown_predicate_source_rejects() {
        for n in 0..200 {
            assert!(super::lower(&vec![0; n]).is_err());
        }
    }
}
