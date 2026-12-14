//! Explicit host draw-parameter lowering; never an implicit BaseInstance zero.
use crate::{
    ShaderError,
    lower::{Instruction, parse},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DrawBaseInstanceBinding {
    pub group: u32,
    pub binding: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DrawLoweringReport {
    pub uniform: DrawBaseInstanceBinding,
    pub byte_size: u32,
    pub first_instance_byte_offset: u32,
    pub original_subtraction_preserved: bool,
    pub loads_replaced: usize,
    pub host_requirement: String,
}
pub fn uniform_bytes(first_instance: u32) -> [u8; 16] {
    let mut out = [0; 16];
    out[..4].copy_from_slice(&first_instance.to_le_bytes());
    out
}
pub fn lower_base_instance(
    bytes: &[u8],
    contract: Option<&DrawBaseInstanceBinding>,
) -> Result<(Vec<u8>, Option<DrawLoweringReport>), ShaderError> {
    let (mut header, ins) = parse(bytes)?;
    let vars: Vec<u32> = ins
        .iter()
        .filter(|i| i.op == 71 && i.args.len() == 3 && i.args[1] == 11 && i.args[2] == 4425)
        .map(|i| i.args[0])
        .collect();
    if vars.is_empty() {
        return Ok((bytes.to_vec(), None));
    }
    let c = contract.ok_or_else(|| {
        ShaderError::Unsupported(
            "DrawParameters requires explicit host draw-base uniform contract".into(),
        )
    })?;
    if vars.len() != 1
        || ins.iter().any(|i| {
            i.op == 71 && i.args.len() == 3 && i.args[1] == 11 && matches!(i.args[2], 4424 | 4426)
        })
    {
        return Err(ShaderError::Unsupported(
            "unsupported extra draw-parameter builtin".into(),
        ));
    }
    let var = vars[0];
    if ins.iter().any(|i| {
        i.op == 71
            && i.args.len() == 3
            && i.args[1] == 33
            && i.args[2] == c.binding
            && ins
                .iter()
                .any(|j| j.op == 71 && j.args == [i.args[0], 34, c.group])
    }) {
        return Err(ShaderError::Unsupported(
            "host draw-base binding collides with source resource".into(),
        ));
    }
    let variable = ins
        .iter()
        .find(|i| i.op == 59 && i.args.len() == 3 && i.args[1] == var && i.args[2] == 1)
        .ok_or_else(|| ShaderError::Unsupported("BaseInstance variable is not Input".into()))?;
    let pointer = ins
        .iter()
        .find(|i| i.op == 32 && i.args[0] == variable.args[0])
        .ok_or_else(|| ShaderError::Invalid("BaseInstance pointer type absent".into()))?;
    let int = pointer.args[2];
    if !ins.iter().any(|i| i.op == 21 && i.args == [int, 32, 1]) {
        return Err(ShaderError::Unsupported(
            "BaseInstance must be original i32".into(),
        ));
    }
    let mut next = header[3];
    let mut id = || {
        let v = next;
        next += 1;
        v
    };
    let struct_ty = id();
    let ptr_struct = id();
    let ptr_int = id();
    let uniform = id();
    let zero = ins
        .iter()
        .find(|i| i.op == 43 && i.args.len() == 3 && i.args[0] == int && i.args[2] == 0)
        .map(|i| i.args[1])
        .unwrap_or_else(&mut id);
    let mut extra = Vec::new();
    let mut loads = 0;
    for i in &ins {
        if i.op == 61 && i.args.len() == 3 && i.args[2] == var {
            loads += 1;
        } else if i.op != 15
            && i.op != 5
            && i.op != 71
            && i.op != 8
            && !(i.op == 59 && i.args.get(1) == Some(&var))
            && i.args.contains(&var)
        {
            return Err(ShaderError::Unsupported(format!(
                "BaseInstance additional use opcode{}",
                i.op
            )));
        }
    }
    if loads == 0 {
        return Err(ShaderError::Unsupported(
            "BaseInstance has no exact scalar load".into(),
        ));
    }
    let decorations = vec![
        Instruction::new(71, vec![struct_ty, 2]),
        Instruction::new(72, vec![struct_ty, 0, 35, 0]),
        Instruction::new(72, vec![struct_ty, 1, 35, 4]),
        Instruction::new(72, vec![struct_ty, 2, 35, 8]),
        Instruction::new(72, vec![struct_ty, 3, 35, 12]),
        Instruction::new(71, vec![uniform, 34, c.group]),
        Instruction::new(71, vec![uniform, 33, c.binding]),
    ];
    let mut declarations = vec![
        Instruction::new(30, vec![struct_ty, int, int, int, int]),
        Instruction::new(32, vec![ptr_struct, 2, struct_ty]),
        Instruction::new(32, vec![ptr_int, 2, int]),
    ];
    if !ins
        .iter()
        .any(|i| i.op == 43 && i.args.len() == 3 && i.args[0] == int && i.args[2] == 0)
    {
        declarations.push(Instruction::new(43, vec![int, zero, 0]));
    }
    declarations.push(Instruction::new(59, vec![ptr_struct, uniform, 2]));
    let (mut decorated, mut functions) = (false, false);
    for i in ins {
        if !decorated && matches!(i.op, 19..=39) {
            for d in &decorations {
                d.emit(&mut extra);
            }
            decorated = true;
        }
        if !functions && i.op == 54 {
            for d in &declarations {
                d.emit(&mut extra);
            }
            functions = true;
        }
        if i.op == 17 && i.args == [4427] {
            continue;
        }
        if i.op == 10 {
            let text: Vec<u8> = i
                .args
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .take_while(|b| *b != 0)
                .collect();
            if text == b"SPV_KHR_shader_draw_parameters" {
                continue;
            }
        }
        if (i.op == 59 && i.args.get(1) == Some(&var))
            || (matches!(i.op, 5 | 71) && i.args.first() == Some(&var))
        {
            continue;
        }
        if i.op == 15 {
            let mut v = i.clone();
            let mut end = 2;
            while end < v.args.len() {
                let w = v.args[end];
                end += 1;
                if w.to_le_bytes().contains(&0) {
                    break;
                }
            }
            let mut args = v.args[..end].to_vec();
            args.extend(v.args[end..].iter().copied().filter(|x| *x != var));
            v.args = args;
            v.emit(&mut extra);
            continue;
        }
        if i.op == 61 && i.args.len() == 3 && i.args[2] == var {
            let access = id();
            Instruction::new(65, vec![ptr_int, access, uniform, zero]).emit(&mut extra);
            Instruction::new(61, vec![int, i.args[1], access]).emit(&mut extra);
            continue;
        }
        i.emit(&mut extra);
    }
    header[3] = next;
    header.extend(extra);
    Ok((header.into_iter().flat_map(u32::to_le_bytes).collect(),Some(DrawLoweringReport{uniform:c.clone(),byte_size:16,first_instance_byte_offset:0,original_subtraction_preserved:true,loads_replaced:loads,host_requirement:"same actual first_instance value as the draw instance range; no hidden zero and no double addition".into()})))
}
