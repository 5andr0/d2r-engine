//! Exact three-fluid-program private bit transport. No control/atomic/barrier rewrite.
use crate::{
    ShaderError,
    fluid::FluidStage,
    lower::{Instruction, parse},
    sha256,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub const REVISION: &str = "original-fluid-private-bit-transport-v2-interned-uint-vectors";
pub fn input_sha(stage: FluidStage) -> &'static str {
    match stage {
        FluidStage::Update0 => "70994e3b7bc2ee4d2b161798cf3232472122f8c0f25b58e25c5643516fadb234",
        FluidStage::Cull0 => "3581376f418a261f27c3f61b423bc94ef0d0dd3f36ac6eacc16d16854c676b1f",
        FluidStage::Accumulate0 => {
            "40ebee996186c5413f4d35add8bce00392b15ee8a892bea1a5a89b81e7288bc6"
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cast {
    pub source_instruction: usize,
    pub operand: usize,
    pub original_id: u32,
    pub result_id: u32,
    pub from: u32,
    pub to: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FluidRegisterReport {
    pub revision: String,
    pub stage: FluidStage,
    pub input_sha256: String,
    pub output_sha256: String,
    pub private_variables: Vec<u32>,
    /// Neutral type mapping; vector targets can reuse unchanged original types.
    pub clones: Vec<(u32, u32)>,
    pub casts: Vec<Cast>,
    pub numeric_consumers: Vec<(usize, u16, u32)>,
    pub integer_intrinsics_preserved: usize,
    pub storage_class: u32,
}
struct State {
    next: u32,
    types: BTreeMap<u32, Instruction>,
    value_types: BTreeMap<u32, u32>,
    actual: BTreeMap<u32, u32>,
    neutral: BTreeMap<u32, u32>,
    clones: Vec<(u32, u32)>,
    casts: Vec<Cast>,
    out: Vec<u32>,
}
fn bad(s: &str) -> ShaderError {
    ShaderError::Unsupported(format!("exact fluid register bits: {s}"))
}
impl State {
    fn alloc(&mut self) -> u32 {
        let v = self.next;
        self.next += 1;
        v
    }
    fn emit(&mut self, op: u16, args: Vec<u32>) {
        Instruction::new(op, args).emit(&mut self.out)
    }
    fn float_type(&self, t: u32) -> bool {
        self.types
            .get(&t)
            .is_some_and(|i| i.op == 22 || i.op == 23 && self.float_type(i.args[1]))
    }
    fn neutral_type(&self, t: u32) -> Result<u32, ShaderError> {
        self.neutral
            .get(&t)
            .copied()
            .ok_or_else(|| bad("neutral type closure"))
    }
    fn cast(&mut self, id: u32, to: u32, n: usize, operand: usize) -> Result<u32, ShaderError> {
        let from = *self.actual.get(&id).ok_or_else(|| bad("operand type"))?;
        if from == to {
            return Ok(id);
        }
        let result = self.alloc();
        self.emit(124, vec![to, result, id]);
        self.actual.insert(result, to);
        self.casts.push(Cast {
            source_instruction: n,
            operand,
            original_id: id,
            result_id: result,
            from,
            to,
        });
        Ok(result)
    }
    fn bits(&mut self, id: u32, n: usize, operand: usize) -> Result<u32, ShaderError> {
        let t = *self
            .value_types
            .get(&id)
            .ok_or_else(|| bad("source operand type"))?;
        let to = if self.float_type(t) {
            self.neutral_type(t)?
        } else {
            t
        };
        self.cast(id, to, n, operand)
    }
    fn numeric(&mut self, id: u32, n: usize, operand: usize) -> Result<u32, ShaderError> {
        let to = *self
            .value_types
            .get(&id)
            .ok_or_else(|| bad("numeric operand source type"))?;
        if !self.float_type(to) {
            return Err(bad("nonfloat numeric operand"));
        }
        self.cast(id, to, n, operand)
    }
}
pub fn lower(
    bytes: &[u8],
    stage: FluidStage,
) -> Result<(Vec<u8>, FluidRegisterReport), ShaderError> {
    if sha256(bytes) != input_sha(stage) {
        return Err(bad("whole storage-specialized stage hash"));
    }
    let (mut header, ins) = parse(bytes)?;
    let types: BTreeMap<_, _> = ins
        .iter()
        .filter(|i| (19..=39).contains(&i.op))
        .map(|i| (i.args[0], i.clone()))
        .collect();
    let uint = types
        .values()
        .find(|i| i.op == 21 && i.args[1..] == [32, 0])
        .ok_or_else(|| bad("u32 type"))?
        .args[0];
    let result_ops: BTreeSet<u16> = [
        43, 44, 59, 61, 65, 66, 79, 80, 81, 83, 86, 88, 98, 112, 124, 126, 127, 128, 129, 130, 131,
        132, 133, 136, 148, 169, 170, 171, 172, 173, 174, 175, 176, 177, 178, 179, 180, 181, 182,
        183, 184, 185, 186, 187, 188, 189, 190, 191, 194, 195, 196, 197, 198, 199, 200, 201, 202,
        203, 204, 205, 12, 234,
    ]
    .into();
    let values: BTreeMap<_, _> = ins
        .iter()
        .filter(|i| result_ops.contains(&i.op))
        .map(|i| (i.args[1], i.args[0]))
        .collect();
    let mut roots = BTreeMap::new();
    let mut private = BTreeSet::new();
    for i in &ins {
        if i.op == 59 && i.args[2] == 6 {
            if i.args.len() != 3 {
                return Err(bad("private initializer"));
            }
            private.insert(i.args[1]);
            roots.insert(i.args[1], i.args[1]);
        }
    }
    if private.len()
        != match stage {
            FluidStage::Update0 => 3,
            FluidStage::Cull0 => 4,
            FluidStage::Accumulate0 => 5,
        }
    {
        return Err(bad("private variable domain"));
    }
    for i in &ins {
        if matches!(i.op, 65 | 66) {
            if let Some(&r) = roots.get(&i.args[2]) {
                roots.insert(i.args[1], r);
            }
        }
    }
    let mut s = State {
        next: header[3],
        types,
        value_types: values.clone(),
        actual: values,
        neutral: BTreeMap::new(),
        clones: Vec::new(),
        casts: Vec::new(),
        out: Vec::new(),
    };
    let mut function = false;
    let mut moved_uint = false;
    let unsigned_vectors: BTreeMap<_, _> = s
        .types
        .values()
        .filter(|i| i.op == 23 && i.args[1] == uint)
        .map(|i| (i.args[2], i.clone()))
        .collect();
    let mut emitted_unsigned_vectors = BTreeSet::new();
    let mut numeric = Vec::new();
    let mut umin = 0;
    for (n, i) in ins.iter().enumerate() {
        if i.op == 19 && !moved_uint {
            s.emit(21, vec![uint, 32, 0]);
            moved_uint = true
        }
        if i.op == 21 && i.args[0] == uint {
            continue;
        }
        if i.op == 54 {
            function = true
        }
        if !function {
            if i.op == 23 && i.args[1] == uint {
                if emitted_unsigned_vectors.insert(i.args[0]) {
                    i.emit(&mut s.out);
                }
                continue;
            }
            if i.op == 22 {
                if i.args[1] != 32 {
                    return Err(bad("float width"));
                }
                s.neutral.insert(i.args[0], uint);
            }
            if i.op == 23 && s.float_type(i.args[1]) {
                if let Some(existing) = unsigned_vectors.get(&i.args[2]) {
                    s.neutral.insert(i.args[0], existing.args[0]);
                    s.clones.push((i.args[0], existing.args[0]));
                    i.emit(&mut s.out);
                    if emitted_unsigned_vectors.insert(existing.args[0]) {
                        existing.emit(&mut s.out);
                    }
                    continue;
                }
                let id = s.alloc();
                s.neutral.insert(i.args[0], id);
                s.clones.push((i.args[0], id));
                i.emit(&mut s.out);
                s.emit(23, vec![id, uint, i.args[2]]);
                continue;
            }
            if i.op == 32 && i.args[1] == 6 {
                let inner = s.neutral_type(i.args[2])?;
                let id = s.alloc();
                s.neutral.insert(i.args[0], id);
                s.clones.push((i.args[0], id));
                i.emit(&mut s.out);
                s.emit(32, vec![id, 6, inner]);
                continue;
            }
            if matches!(i.op, 43 | 44) && s.float_type(i.args[0]) {
                let mut a = i.args.clone();
                a[0] = s.neutral_type(a[0])?;
                s.actual.insert(a[1], a[0]);
                s.emit(i.op, a);
                continue;
            }
            if i.op == 59 && private.contains(&i.args[1]) {
                let mut a = i.args.clone();
                a[0] = s.neutral_type(a[0])?;
                s.actual.insert(a[1], a[0]);
                s.emit(59, a);
                continue;
            }
            i.emit(&mut s.out);
            continue;
        }
        let mut a = i.args.clone();
        match i.op {
            65 | 66 => {
                if roots.contains_key(&a[1]) {
                    a[0] = s.neutral_type(a[0])?;
                    s.actual.insert(a[1], a[0]);
                }
                s.emit(i.op, a)
            }
            61 => {
                if roots.contains_key(&a[2]) {
                    a[0] = s.neutral_type(a[0])?;
                    s.actual.insert(a[1], a[0]);
                }
                s.emit(61, a)
            }
            62 => {
                if roots.contains_key(&a[0]) {
                    a[1] = s.bits(a[1], n, 1)?;
                }
                s.emit(62, a)
            }
            79 => {
                if s.float_type(a[0]) {
                    a[0] = s.neutral_type(a[0])?;
                    a[2] = s.bits(a[2], n, 2)?;
                    a[3] = s.bits(a[3], n, 3)?;
                    s.actual.insert(a[1], a[0]);
                }
                s.emit(79, a)
            }
            80 => {
                if s.float_type(a[0]) {
                    a[0] = s.neutral_type(a[0])?;
                    for at in 2..a.len() {
                        a[at] = s.bits(a[at], n, at)?;
                    }
                    s.actual.insert(a[1], a[0]);
                }
                s.emit(80, a)
            }
            81 => {
                if s.float_type(a[0]) {
                    a[0] = s.neutral_type(a[0])?;
                    a[2] = s.bits(a[2], n, 2)?;
                    s.actual.insert(a[1], a[0]);
                }
                s.emit(81, a)
            }
            169 => {
                if s.float_type(a[0]) {
                    a[0] = s.neutral_type(a[0])?;
                    a[3] = s.bits(a[3], n, 3)?;
                    a[4] = s.bits(a[4], n, 4)?;
                    s.actual.insert(a[1], a[0]);
                }
                s.emit(169, a)
            }
            124 => {
                if s.float_type(a[0]) {
                    a[0] = s.neutral_type(a[0])?;
                }
                let from = *s
                    .actual
                    .get(&a[2])
                    .ok_or_else(|| bad("bitcast source type"))?;
                s.actual.insert(a[1], a[0]);
                if from == a[0] {
                    s.emit(83, vec![a[0], a[1], a[2]])
                } else {
                    s.emit(124, a)
                }
            }
            12 => {
                if a[3] == 38 {
                    umin += 1;
                    s.emit(12, a)
                } else {
                    if ![4, 10, 13, 14, 31, 32, 50].contains(&a[3]) {
                        return Err(bad("unproved intrinsic"));
                    }
                    for at in 4..a.len() {
                        a[at] = s.numeric(a[at], n, at)?;
                    }
                    numeric.push((n, i.op, a[1]));
                    s.emit(12, a)
                }
            }
            127 | 129 | 131 | 133 | 136 | 148 | 180 | 182 | 184 | 186 | 188 | 190 => {
                for at in 2..a.len() {
                    a[at] = s.numeric(a[at], n, at)?;
                }
                numeric.push((n, i.op, a[1]));
                s.emit(i.op, a)
            }
            99 => {
                if s.value_types.get(&a[2]).is_some_and(|t| s.float_type(*t)) {
                    a[2] = s.numeric(a[2], n, 2)?;
                }
                s.emit(99, a)
            }
            _ => i.emit(&mut s.out),
        }
    }
    header[3] = s.next;
    header.extend(s.out);
    let output: Vec<u8> = header.into_iter().flat_map(u32::to_le_bytes).collect();
    let report = FluidRegisterReport {
        revision: REVISION.into(),
        stage,
        input_sha256: sha256(bytes),
        output_sha256: sha256(&output),
        private_variables: private.into_iter().collect(),
        clones: s.clones,
        casts: s.casts,
        numeric_consumers: numeric,
        integer_intrinsics_preserved: umin,
        storage_class: 6,
    };
    Ok((output, report))
}
