//! Exact fluid R32ui UAV words to storage-u32 transport, in a proved inbounds domain.
use crate::{
    ShaderError,
    fluid::{FluidDomain, FluidStage},
    lower::{Instruction, parse},
    sha256,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub const REVISION: &str = "original-fluid-uav-word-transport-fixed-domain-v1";
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidStorageReport {
    pub revision: String,
    pub input_sha256: String,
    pub output_sha256: String,
    pub domain: FluidDomain,
    pub source_reads: usize,
    pub source_writes: usize,
    pub buffer_bindings: Vec<(u32, u32)>,
    pub source_write_only_variables: Vec<u32>,
    pub write_only_permission_widened_without_reads: Vec<u32>,
    pub barriers_retained: usize,
    pub atomics_retained: usize,
    pub field_format_specialized: bool,
    pub original_numeric_control_shared_memory_unchanged: bool,
}
fn bad(s: &str) -> ShaderError {
    ShaderError::Unsupported(format!("exact fluid storage transport: {s}"))
}
pub fn lower(
    bytes: &[u8],
    stage: FluidStage,
    domain: &FluidDomain,
) -> Result<(Vec<u8>, FluidStorageReport), ShaderError> {
    domain.validate(stage)?;
    if sha256(bytes) != crate::fluid::expected_spirv(stage) {
        return Err(bad("whole source profile hash"));
    }
    let (mut h, ins) = parse(bytes)?;
    let mut next = h[3];
    let mut alloc = || {
        let i = next;
        next += 1;
        i
    };
    let image = ins
        .iter()
        .filter(|i| i.op == 25 && i.args[2] == 5)
        .collect::<Vec<_>>();
    if image.len() != 1 {
        return Err(bad("single shared buffer-image type"));
    }
    let image = image[0];
    if image.args.len() != 8 || image.args[2..] != [5, 2, 0, 0, 2, 33] {
        return Err(bad("closed R32ui Buffer storage format"));
    }
    let ty = image.args[0];
    let uint = image.args[1];
    if !ins.iter().any(|i| i.op == 21 && i.args == [uint, 32, 0]) {
        return Err(bad("u32 sampled word type"));
    }
    let ptrs = ins
        .iter()
        .filter(|i| i.op == 32 && i.args == [i.args[0], 0, ty])
        .collect::<Vec<_>>();
    if ptrs.len() != 1 {
        return Err(bad("buffer-image pointer closure"));
    }
    let pointer = ptrs[0].args[0];
    let vars: BTreeSet<_> = ins
        .iter()
        .filter(|i| i.op == 59 && i.args == [pointer, i.args[1], 0])
        .map(|i| i.args[1])
        .collect();
    if vars.len() != if stage == FluidStage::Update0 { 1 } else { 2 } {
        return Err(bad("exact UAV variable count"));
    }
    let loads: BTreeMap<_, _> = ins
        .iter()
        .filter(|i| i.op == 61 && i.args.len() == 3 && i.args[0] == ty && vars.contains(&i.args[2]))
        .map(|i| (i.args[1], i.args[2]))
        .collect();
    let mut reads = BTreeMap::new();
    let mut extracts = BTreeMap::new();
    let mut writes = 0;
    for i in &ins {
        if i.op == 98 && i.args.len() == 4 && loads.contains_key(&i.args[2]) {
            reads.insert(i.args[1], (loads[&i.args[2]], i.args[3]));
        }
        if i.op == 99 && loads.contains_key(&i.args[0]) {
            if i.args.len() != 3 {
                return Err(bad("buffer write operands"));
            }
            writes += 1;
        }
    }
    for i in &ins {
        if i.op == 81 && i.args.len() == 4 && reads.contains_key(&i.args[2]) {
            if i.args[0] != uint || i.args[3] != 0 {
                return Err(bad("only source read-x consumer"));
            }
            extracts.insert(i.args[1], i.args[2]);
        }
    }
    for id in reads.keys() {
        let mut count = 0;
        for i in &ins {
            for (at, v) in i.args.iter().enumerate() {
                if v != id {
                    continue;
                }
                if i.op == 98 && at == 1 {
                    continue;
                }
                if i.op == 81 && at == 2 && i.args[3] == 0 {
                    count += 1;
                    continue;
                }
                if i.op == 8 && at == 1 {
                    continue;
                }
                return Err(bad("buffer read escape/literal unknown"));
            }
        }
        if count == 0 {
            return Err(bad("unused image read"));
        }
    }
    for id in loads.keys() {
        for i in &ins {
            for (at, v) in i.args.iter().enumerate() {
                if v != id {
                    continue;
                }
                if i.op == 61 && at == 1
                    || i.op == 98 && at == 2
                    || i.op == 99 && at == 0
                    || i.op == 8 && at == 1
                {
                    continue;
                }
                return Err(bad("image handle escape"));
            }
        }
    }
    let zero = ins
        .iter()
        .find(|i| i.op == 43 && i.args == [uint, i.args[1], 0])
        .ok_or_else(|| bad("source u32 zero"))?
        .args[1];
    let structure = alloc();
    let word_ptr = alloc();
    let mut binding_list = Vec::new();
    for v in &vars {
        let bind = ins
            .iter()
            .find(|i| i.op == 71 && i.args.len() == 3 && i.args[0] == *v && i.args[1] == 33)
            .ok_or_else(|| bad("UAV binding"))?
            .args[2];
        if ![96, 97].contains(&bind) {
            return Err(bad("source UAV namespace"));
        }
        binding_list.push((*v, bind));
    }
    let field = ins
        .iter()
        .filter(|i| i.op == 25 && i.args[2] != 5)
        .collect::<Vec<_>>();
    if stage == FluidStage::Accumulate0 {
        if field.len() != 1 || field[0].args[2..] != [1, 2, 0, 0, 2, 0] {
            return Err(bad("exact source write-only 2D Unknown declaration"));
        }
    } else if !field.is_empty() {
        return Err(bad("unexpected nonbuffer image"));
    }
    let field_id = field.first().map(|i| i.args[0]);
    let mut out = Vec::new();
    let mut annotated = false;
    let write_only: Vec<_> = vars
        .iter()
        .copied()
        .filter(|v| ins.iter().any(|i| i.op == 71 && i.args == [*v, 25]))
        .collect();
    for v in &write_only {
        if reads.values().any(|(owner, _)| owner == v) {
            return Err(bad("source write-only resource actually read"));
        }
    }
    for i in &ins {
        if !annotated && (19..=39).contains(&i.op) {
            Instruction::new(71, vec![ty, 6, 4]).emit(&mut out);
            Instruction::new(71, vec![structure, 3]).emit(&mut out);
            Instruction::new(72, vec![structure, 0, 35, 0]).emit(&mut out);
            annotated = true;
        }
        if i.op == 17 && matches!(i.args.as_slice(), [46] | [47]) {
            continue;
        }
        if i.op == 17 && i.args == [56] && stage == FluidStage::Accumulate0 {
            continue;
        }
        if i.op == 71 && i.args.len() == 2 && i.args[1] == 25 && write_only.contains(&i.args[0]) {
            continue;
        }
        if i.op == 25 && i.args[0] == ty {
            Instruction::new(29, vec![ty, uint]).emit(&mut out);
            Instruction::new(30, vec![structure, ty]).emit(&mut out);
            Instruction::new(32, vec![word_ptr, 2, uint]).emit(&mut out);
            continue;
        }
        if i.op == 32 && i.args[0] == pointer {
            Instruction::new(32, vec![pointer, 2, structure]).emit(&mut out);
            continue;
        }
        if i.op == 59 && vars.contains(&i.args[1]) {
            Instruction::new(59, vec![pointer, i.args[1], 2]).emit(&mut out);
            continue;
        }
        if i.op == 61 && loads.contains_key(&i.args[1]) {
            continue;
        }
        if i.op == 98 && reads.contains_key(&i.args[1]) {
            continue;
        }
        if i.op == 81 && extracts.contains_key(&i.args[1]) {
            let (var, index) = reads[&i.args[2]];
            let p = alloc();
            Instruction::new(65, vec![word_ptr, p, var, zero, index]).emit(&mut out);
            Instruction::new(61, vec![uint, i.args[1], p]).emit(&mut out);
            continue;
        }
        if i.op == 99 && loads.contains_key(&i.args[0]) {
            let word = alloc();
            let p = alloc();
            Instruction::new(81, vec![uint, word, i.args[2], 0]).emit(&mut out);
            Instruction::new(65, vec![word_ptr, p, loads[&i.args[0]], zero, i.args[1]])
                .emit(&mut out);
            Instruction::new(62, vec![p, word]).emit(&mut out);
            continue;
        }
        if i.op == 25 && Some(i.args[0]) == field_id {
            let mut a = i.args.clone();
            a[7] = 1;
            Instruction::new(25, a).emit(&mut out);
            continue;
        }
        i.emit(&mut out);
    }
    h[3] = next;
    h.extend(out);
    let result: Vec<u8> = h.into_iter().flat_map(u32::to_le_bytes).collect();
    let report = FluidStorageReport {
        revision: REVISION.into(),
        input_sha256: sha256(bytes),
        output_sha256: sha256(&result),
        domain: domain.clone(),
        source_reads: reads.len(),
        source_writes: writes,
        buffer_bindings: binding_list,
        source_write_only_variables: write_only.clone(),
        write_only_permission_widened_without_reads: write_only,
        barriers_retained: ins.iter().filter(|i| matches!(i.op, 224 | 225)).count(),
        atomics_retained: ins.iter().filter(|i| (227..=242).contains(&i.op)).count(),
        field_format_specialized: field_id.is_some(),
        original_numeric_control_shared_memory_unchanged: true,
    };
    Ok((result, report))
}
