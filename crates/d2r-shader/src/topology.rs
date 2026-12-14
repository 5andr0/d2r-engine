//! Remove an unobservable write-only PointSize only for explicit triangle lists.
use crate::{
    ShaderError,
    lower::{Instruction, parse},
};
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PointSizeReport {
    pub triangle_list_required: bool,
    pub constant_one_stores_removed: usize,
}
pub fn lower_point_size(
    bytes: &[u8],
    triangle_list: bool,
) -> Result<(Vec<u8>, Option<PointSizeReport>), ShaderError> {
    let (header, ins) = parse(bytes)?;
    let vars: Vec<u32> = ins
        .iter()
        .filter(|i| i.op == 71 && i.args.len() == 3 && i.args[1] == 11 && i.args[2] == 1)
        .map(|i| i.args[0])
        .collect();
    if vars.is_empty() {
        return Ok((bytes.to_vec(), None));
    }
    if !triangle_list || vars.len() != 1 {
        return Err(ShaderError::Unsupported(
            "write-only PointSize lowering requires explicit triangle-list contract".into(),
        ));
    }
    let var = vars[0];
    let mut stores = 0;
    let mut in_function = false;
    for i in &ins {
        if i.op == 54 {
            in_function = true;
        }
        if i.op == 62 && i.args.len() == 2 && i.args[0] == var {
            if !in_function {
                return Err(ShaderError::Invalid(
                    "PointSize store outside a function".into(),
                ));
            }
            let v = ins
                .iter()
                .find(|c| {
                    c.op == 43
                        && c.args.len() == 3
                        && c.args[1] == i.args[1]
                        && c.args[2] == 0x3f800000
                })
                .ok_or_else(|| {
                    ShaderError::Unsupported("PointSize store must be source constant1".into())
                })?;
            if !ins.iter().any(|c| c.op == 22 && c.args == [v.args[0], 32]) {
                return Err(ShaderError::Unsupported(
                    "PointSize type must be f32".into(),
                ));
            }
            stores += 1;
        } else if in_function
            && !matches!(i.op, 5 | 8 | 15 | 71)
            && !(i.op == 59 && i.args.get(1) == Some(&var))
            // OpExtInst's instruction-number operand is a literal enum. In
            // Water's VS, Fma=50 equals PointSize's ID50 without using that ID.
            // Result type/ID, import set and actual operands remain ID-checked.
            && i.args.iter().enumerate().any(|(at, &value)| {
                value == var && !(i.op == 12 && at == 3)
            })
        {
            return Err(ShaderError::Unsupported(format!(
                "PointSize non-write use opcode{}",
                i.op
            )));
        }
        if i.op == 56 {
            in_function = false;
        }
    }
    if stores == 0 {
        return Err(ShaderError::Unsupported(
            "PointSize has no recognized source store".into(),
        ));
    }
    let mut output = header;
    for i in ins {
        if (i.op == 59 && i.args.get(1) == Some(&var))
            || (matches!(i.op, 5 | 71) && i.args.first() == Some(&var))
            || (i.op == 62 && i.args.first() == Some(&var))
        {
            continue;
        }
        if i.op == 15 {
            let mut end = 2;
            while end < i.args.len() {
                let w = i.args[end];
                end += 1;
                if w.to_le_bytes().contains(&0) {
                    break;
                }
            }
            let mut args = i.args[..end].to_vec();
            args.extend(i.args[end..].iter().copied().filter(|v| *v != var));
            Instruction::new(15, args).emit(&mut output);
        } else {
            i.emit(&mut output);
        }
    }
    Ok((
        output.into_iter().flat_map(u32::to_le_bytes).collect(),
        Some(PointSizeReport {
            triangle_list_required: true,
            constant_one_stores_removed: stores,
        }),
    ))
}
