//! Explicit integer bitcasts for SPIR-V sign-agnostic arithmetic and shifts.
//! Naga IR requires consistent kinds where source SPIR-V permits signedness reuse.
use crate::{
    ShaderError,
    lower::{Instruction, parse},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IntegerRewrite {
    pub opcode: u16,
    pub result_id: u32,
    pub operand_bitcasts: usize,
    pub result_bitcast: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IntegerReport {
    pub rewrites: Vec<IntegerRewrite>,
    pub floating_instructions_changed: usize,
}
pub fn legalize_integer_kinds(bytes: &[u8]) -> Result<(Vec<u8>, IntegerReport), ShaderError> {
    let (mut header, ins) = parse(bytes)?;
    let mut types = BTreeMap::new();
    for i in &ins {
        if i.op == 21 && i.args.len() == 3 && i.args[1] == 32 {
            types.insert(i.args[0], (i.args[2], 1));
        }
    }
    for i in &ins {
        if i.op == 23 && i.args.len() == 3 {
            if let Some(&(kind, 1)) = types.get(&i.args[1]) {
                types.insert(i.args[0], (kind, i.args[2]));
            }
        }
    }
    let all_type_ids: std::collections::BTreeSet<_> = ins
        .iter()
        .filter(|i| matches!(i.op, 19..=39))
        .map(|i| i.args[0])
        .collect();
    let mut value_types = BTreeMap::new();
    for i in &ins {
        if i.args.len() > 1 && all_type_ids.contains(&i.args[0]) && !matches!(i.op, 19..=39) {
            value_types.insert(i.args[1], i.args[0]);
        }
    }
    let matching = |kind, lanes| {
        types
            .iter()
            .find_map(|(&id, &value)| (value == (kind, lanes)).then_some(id))
    };
    let mut next = header[3];
    let mut output = Vec::new();
    let mut report = IntegerReport {
        rewrites: Vec::new(),
        floating_instructions_changed: 0,
    };
    for original in ins {
        let mut i = original.clone();
        if matches!(
            i.op,
            128 | 130 | 132 | 194 | 195 | 196 | 197 | 198 | 199 | 200
        ) {
            if i.args.len() < 3 {
                return Err(ShaderError::Invalid("integer opcode extent".into()));
            }
            let result_ty = i.args[0];
            let old_result = i.args[1];
            let Some(&(signed, lanes)) = types.get(&result_ty) else {
                return Err(ShaderError::Unsupported(
                    "integer result must be32-bit scalar/vector".into(),
                ));
            };
            let operation_kind = match i.op {
                194 | 196 => 0,
                195 => 1,
                _ => signed,
            };
            let operation_ty = matching(operation_kind, lanes).ok_or_else(|| {
                ShaderError::Unsupported("missing integer counterpart type".into())
            })?;
            let mut casts = 0;
            for at in 2..i.args.len() {
                let arg = i.args[at];
                let arg_ty = *value_types.get(&arg).ok_or_else(|| {
                    ShaderError::Unsupported("integer operand type absent".into())
                })?;
                let Some(&(arg_signed, arg_lanes)) = types.get(&arg_ty) else {
                    return Err(ShaderError::Unsupported(
                        "integer operand must be32-bit".into(),
                    ));
                };
                let desired = if matches!(i.op, 194..=196) && at == 3 {
                    0
                } else {
                    operation_kind
                };
                if arg_signed != desired {
                    let cast_ty = matching(desired, arg_lanes).ok_or_else(|| {
                        ShaderError::Unsupported("missing operand integer counterpart".into())
                    })?;
                    let cast = next;
                    next += 1;
                    Instruction::new(124, vec![cast_ty, cast, arg]).emit(&mut output);
                    i.args[at] = cast;
                    casts += 1;
                }
            }
            let result_cast = operation_ty != result_ty;
            if result_cast {
                i.args[0] = operation_ty;
                i.args[1] = next;
                next += 1;
            }
            i.emit(&mut output);
            if result_cast {
                Instruction::new(124, vec![result_ty, old_result, i.args[1]]).emit(&mut output);
            }
            if casts > 0 || result_cast {
                report.rewrites.push(IntegerRewrite {
                    opcode: i.op,
                    result_id: old_result,
                    operand_bitcasts: casts,
                    result_bitcast: result_cast,
                });
            }
        } else {
            original.emit(&mut output);
        }
    }
    header[3] = next;
    header.extend(output);
    Ok((
        header.into_iter().flat_map(u32::to_le_bytes).collect(),
        report,
    ))
}
