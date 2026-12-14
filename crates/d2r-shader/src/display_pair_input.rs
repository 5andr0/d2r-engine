//! Exact Apply2 pair interface transport: VS supplies XYZW; source PS reads XY.
//! This changes no source numeric/control operation and invents no component.
use crate::{
    ShaderError,
    lower::{Instruction, parse},
    sha256,
};
use serde::{Deserialize, Serialize};
pub const REVISION: &str = "accepted177-fullscreen4-apply2-input2-projection-v1";
pub const VERTEX_SHA: &str = "85484cd94bae748e6457ee586a3ad73db281bb5b79456d57d781e5facb9b5dcc";
pub const OUTPUT_SHA: &str = "1b4db0656d091cdb9296eac955829054474151c9b8d615df70fa1d547374b87b";
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputProjectionReport {
    pub revision: String,
    pub vertex_lowered_sha256: String,
    pub fragment_input_sha256: String,
    pub fragment_output_sha256: String,
    pub location: u32,
    pub original_components: u32,
    pub supplied_components: u32,
    pub original_input_variable: u32,
    pub original_load_result: u32,
    pub cloned_input_pointer_type: u32,
    pub supplied_load_result: u32,
    pub all_other_instructions_unchanged: bool,
    pub original_numeric_control_unchanged: bool,
}
fn unsupported(s: &str) -> ShaderError {
    ShaderError::Unsupported(format!("exact Apply2 pair input projection: {s}"))
}
pub fn lower(
    fragment: &[u8],
    vertex: &[u8],
) -> Result<(Vec<u8>, InputProjectionReport), ShaderError> {
    if sha256(fragment) != crate::display_apply_registers::OUTPUT || sha256(vertex) != VERTEX_SHA {
        return Err(unsupported("whole reviewed stage identities"));
    }
    let (mut header, ins) = parse(fragment)?;
    let exact =
        |op: u16, args: &[u32]| ins.iter().filter(|i| i.op == op && i.args == args).count() == 1;
    if !exact(32, &[30, 1, 29])
        || !exact(23, &[29, 5, 2])
        || !exact(23, &[6, 5, 4])
        || !exact(59, &[30, 31, 1])
        || !exact(61, &[29, 130, 31])
        || !exact(71, &[31, 30, 1])
    {
        return Err(unsupported("single typed input/load/location"));
    }
    // Complete actual use graph for the exact module. Line-number31 is a literal;
    // it must not be confused with the variable31 ID.
    for i in &ins {
        for (at, id) in i.args.iter().enumerate() {
            if *id != 31 {
                continue;
            }
            let allowed = match i.op {
                8 => at == 1,
                15 => at == 4,
                5 => at == 0,
                71 => at == 0 && i.args == [31, 30, 1],
                59 => at == 1 && i.args == [30, 31, 1],
                61 => at == 2 && i.args == [29, 130, 31],
                _ => false,
            };
            if !allowed {
                return Err(unsupported("input alias/qualifier/unknown use"));
            }
        }
    }
    let pointer = header[3];
    let loaded = pointer
        .checked_add(1)
        .ok_or_else(|| unsupported("ID limit"))?;
    header[3] = loaded
        .checked_add(1)
        .ok_or_else(|| unsupported("ID limit"))?;
    let mut changed = Vec::new();
    let mut delta = Vec::new();
    for i in &ins {
        if i.op == 59 && i.args[1] == 31 {
            let p = Instruction::new(32, vec![pointer, 1, 6]);
            p.emit(&mut changed);
            let v = Instruction::new(59, vec![pointer, 31, 1]);
            v.emit(&mut changed);
            delta.push((32, vec![pointer, 1, 6]));
            delta.push((59, vec![pointer, 31, 1]));
        } else if i.op == 61 && i.args[1] == 130 {
            Instruction::new(61, vec![6, loaded, 31]).emit(&mut changed);
            Instruction::new(79, vec![29, 130, loaded, loaded, 0, 1]).emit(&mut changed);
            delta.push((61, vec![6, loaded, 31]));
            delta.push((79, vec![29, 130, loaded, loaded, 0, 1]));
        } else {
            i.emit(&mut changed)
        }
    }
    header.extend(changed);
    let output: Vec<u8> = header.into_iter().flat_map(u32::to_le_bytes).collect();
    // Projection reconstructs every input instruction, not only protected math.
    let (_, check) = parse(&output)?;
    let mut projected = Vec::new();
    for i in check {
        if i.op == 32 && i.args == [pointer, 1, 6] {
            continue;
        }
        if i.op == 79 && i.args == [29, 130, loaded, loaded, 0, 1] {
            continue;
        }
        if i.op == 59 && i.args == [pointer, 31, 1] {
            projected.push((59, vec![30, 31, 1]));
        } else if i.op == 61 && i.args == [6, loaded, 31] {
            projected.push((61, vec![29, 130, 31]));
        } else {
            projected.push((i.op, i.args));
        }
    }
    if projected
        != ins
            .iter()
            .map(|i| (i.op, i.args.clone()))
            .collect::<Vec<_>>()
        || delta.len() != 4
    {
        return Err(ShaderError::Invalid(
            "Apply2 complete interface delta projection".into(),
        ));
    }
    if sha256(&output) != OUTPUT_SHA {
        return Err(ShaderError::Invalid(
            "reviewed exact Apply2 pair input output hash".into(),
        ));
    }
    let report = InputProjectionReport {
        revision: REVISION.into(),
        vertex_lowered_sha256: sha256(vertex),
        fragment_input_sha256: sha256(fragment),
        fragment_output_sha256: sha256(&output),
        location: 1,
        original_components: 2,
        supplied_components: 4,
        original_input_variable: 31,
        original_load_result: 130,
        cloned_input_pointer_type: pointer,
        supplied_load_result: loaded,
        all_other_instructions_unchanged: true,
        original_numeric_control_unchanged: true,
    };
    Ok((output, report))
}
