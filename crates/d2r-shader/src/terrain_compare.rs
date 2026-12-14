//! Bounded CPU execution of the authenticated emitted Terrain vertex module.
//! This Rust-f32 diagnostic is not a hardware tessellator or a unique GPU FP oracle.
use crate::{
    ShaderError,
    lower::{Instruction, parse},
    sha256,
    terrain::{self, Op, TerrainProgram, TerrainSources},
    terrain_compose::Leaf,
    terrain_pixel::NativeTerrainInputs,
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub const REVISION: &str = "terrain-emitted-spirv-cpu-f32-diagnostic-v1";
pub const ORACLE_SHA: &str = "dbe3253843b075a92f9052803853bdcc954d34d6bde462e804aabb3bf0222234";
fn bad(s: &str) -> ShaderError {
    ShaderError::Unsupported(format!("Terrain CPU diagnostic: {s}"))
}
fn word(b: &[u8], at: usize) -> Result<u32, ShaderError> {
    let end = at
        .checked_add(4)
        .ok_or_else(|| bad("byte address overflow"))?;
    Ok(u32::from_le_bytes(
        b.get(at..end)
            .ok_or_else(|| bad("byte address outside owned input"))?
            .try_into()
            .map_err(|_| bad("word extent"))?,
    ))
}

#[derive(Clone, Debug)]
enum Ty {
    Void,
    Uint,
    Float,
    Vector(u32, usize),
    Array(u32, u32),
    Runtime(u32),
    Struct(Vec<u32>),
    Pointer(u32, u32),
    Function(u32),
}
#[derive(Clone, Debug)]
enum Atom {
    Value { ty: u32, bits: Vec<u32> },
    Pointer { ty: u32, root: u32, offset: usize },
}
#[derive(Clone)]
struct Module {
    types: BTreeMap<u32, Ty>,
    initial: BTreeMap<u32, Atom>,
    body: Vec<Instruction>,
    decorations: BTreeMap<(u32, u32), Vec<u32>>,
    offsets: BTreeMap<(u32, u32), usize>,
    ext: u32,
    outputs: Vec<u32>,
}
fn scalar(a: &Atom) -> Result<(u32, u32), ShaderError> {
    match a {
        Atom::Value { ty, bits } if bits.len() == 1 => Ok((*ty, bits[0])),
        _ => Err(bad("scalar value required")),
    }
}
fn get<'a>(v: &'a BTreeMap<u32, Atom>, id: u32) -> Result<&'a Atom, ShaderError> {
    v.get(&id).ok_or_else(|| bad("undefined ID"))
}
fn define(v: &mut BTreeMap<u32, Atom>, id: u32, a: Atom) -> Result<(), ShaderError> {
    if v.insert(id, a).is_some() {
        return Err(bad("duplicate value definition"));
    }
    Ok(())
}
fn decoded_string(w: &[u32]) -> Result<String, ShaderError> {
    let b: Vec<_> = w.iter().flat_map(|w| w.to_le_bytes()).collect();
    let z = b
        .iter()
        .position(|b| *b == 0)
        .ok_or_else(|| bad("unterminated string"))?;
    if b[z..].iter().any(|b| *b != 0) {
        return Err(bad("nonzero string padding"));
    }
    String::from_utf8(b[..z].to_vec()).map_err(|_| bad("nonUTF8 string"))
}
impl Module {
    fn read(bytes: &[u8]) -> Result<Self, ShaderError> {
        let (header, ins) = parse(bytes)?;
        if header[1] != 0x10000 || ins.len() > 4096 {
            return Err(bad("exact diagnostic module extent/version"));
        }
        let mut m = Self {
            types: BTreeMap::new(),
            initial: BTreeMap::new(),
            body: vec![],
            decorations: BTreeMap::new(),
            offsets: BTreeMap::new(),
            ext: 0,
            outputs: vec![],
        };
        let mut ids = BTreeSet::new();
        let mut phase = 0;
        let mut entry = None;
        let mut function = None;
        let mut labels = 0;
        for i in ins {
            let a = &i.args;
            let arity = match i.op {
                5 => None,
                11 => None,
                12 => None,
                14 => Some(2),
                15 => None,
                17 => Some(1),
                19 => Some(1),
                21 => Some(3),
                22 => Some(2),
                23 | 28 | 32 => Some(3),
                29 => Some(2),
                30 | 33 => None,
                43 => Some(3),
                54 => Some(4),
                56 => Some(0),
                59 => Some(3),
                61 => Some(3),
                62 => Some(2),
                65 => None,
                71 | 72 | 80 => None,
                83 | 124 => Some(3),
                128 | 129 | 130 | 132 | 133 | 134 => Some(4),
                248 => Some(1),
                253 => Some(0),
                _ => return Err(bad("unsupported opcode/CFG/effect")),
            };
            if arity.is_some_and(|n| a.len() != n) {
                return Err(bad("instruction arity"));
            }
            let minimum = match i.op {
                5 | 11 | 30 | 33 | 71 => 2,
                12 => 5,
                15 | 65 => 4,
                72 | 80 => 3,
                _ => 0,
            };
            if a.len() < minimum {
                return Err(bad("variable instruction arity"));
            }
            let result = match i.op {
                11 | 19 | 21 | 22 | 23 | 28 | 29 | 30 | 32 | 33 | 248 => a.first().copied(),
                12 | 43 | 54 | 59 | 61 | 65 | 80 | 83 | 124 | 128 | 129 | 130 | 132 | 133 | 134 => {
                    a.get(1).copied()
                }
                _ => None,
            };
            if let Some(id) = result {
                if id == 0 || id >= header[3] || !ids.insert(id) {
                    return Err(bad("ID bound/uniqueness"));
                }
            }
            if phase == 1 {
                if i.op == 248 {
                    labels += 1;
                    if labels != 1 || m.body.len() != 1 {
                        return Err(bad("single straight-line label"));
                    }
                }
                if !matches!(
                    i.op,
                    12 | 61
                        | 62
                        | 65
                        | 80
                        | 83
                        | 124
                        | 128
                        | 129
                        | 130
                        | 132
                        | 133
                        | 134
                        | 248
                        | 253
                ) {
                    return Err(bad("declaration/effect inside body"));
                }
                if i.op == 253 {
                    phase = 2;
                }
                m.body.push(i);
                continue;
            }
            if phase == 2 {
                if i.op != 56 {
                    return Err(bad("instruction after return"));
                }
                phase = 3;
                continue;
            }
            if phase == 3 {
                return Err(bad("extra function/instruction"));
            }
            let t = match i.op {
                19 => Some(Ty::Void),
                21 if a[1..] == [32, 0] => Some(Ty::Uint),
                22 if a[1] == 32 => Some(Ty::Float),
                23 if (2..=4).contains(&a[2]) => Some(Ty::Vector(a[1], a[2] as usize)),
                28 => Some(Ty::Array(a[1], a[2])),
                29 => Some(Ty::Runtime(a[1])),
                30 if !a.is_empty() => Some(Ty::Struct(a[1..].to_vec())),
                32 if matches!(a[1], 1 | 2 | 3) => Some(Ty::Pointer(a[1], a[2])),
                33 if a.len() == 2 => Some(Ty::Function(a[1])),
                _ => None,
            };
            if let Some(t) = t {
                m.types.insert(a[0], t);
                continue;
            }
            match i.op {
                5 if a.len() >= 2 => {
                    decoded_string(&a[1..])?;
                }
                11 if a.len() >= 2 && m.ext == 0 && decoded_string(&a[1..])? == "GLSL.std.450" => {
                    m.ext = a[0]
                }
                14 if a == &[0, 1] => (),
                17 if a == &[1] => (),
                15 if a.len() >= 4 && a[0] == 0 && entry.is_none() => {
                    entry = Some(a[1]);
                }
                71 if a.len() >= 2 => {
                    if !matches!(a[1], 2 | 3 | 6 | 11 | 24 | 30 | 33 | 34)
                        || m.decorations
                            .insert((a[0], a[1]), a[2..].to_vec())
                            .is_some()
                    {
                        return Err(bad("decoration duplicate/unknown"));
                    }
                }
                72 if a.len() == 4 && a[2] == 35 => {
                    if m.offsets.insert((a[0], a[1]), a[3] as usize).is_some() {
                        return Err(bad("duplicate member offset"));
                    }
                }
                72 if a.len() == 3 && a[2] == 24 => (),
                43 if matches!(m.types.get(&a[0]), Some(Ty::Float | Ty::Uint)) => define(
                    &mut m.initial,
                    a[1],
                    Atom::Value {
                        ty: a[0],
                        bits: vec![a[2]],
                    },
                )?,
                59 => {
                    if !matches!(m.types.get(&a[0]),Some(Ty::Pointer(s,_)) if *s==a[2]) {
                        return Err(bad("variable pointer/storage class"));
                    }
                    define(
                        &mut m.initial,
                        a[1],
                        Atom::Pointer {
                            ty: a[0],
                            root: a[1],
                            offset: 0,
                        },
                    )?;
                }
                54 if a[2] == 0
                    && matches!(m.types.get(&a[0]), Some(Ty::Void))
                    && matches!(m.types.get(&a[3]),Some(Ty::Function(t)) if *t==a[0]) =>
                {
                    function = Some(a[1]);
                    phase = 1;
                    m.body.push(i);
                }
                _ => return Err(bad("unsupported declaration/type")),
            }
        }
        if phase != 3 || labels != 1 || entry != function || entry.is_none() || m.ext == 0 {
            return Err(bad("entry/function/return closure"));
        }
        for register in 0..6 {
            let expected = if register == 0 {
                (11, 0)
            } else {
                (30, register)
            };
            let found: Vec<_> = m
                .initial
                .iter()
                .filter_map(|(id, a)| match a {
                    Atom::Pointer { ty, .. }
                        if matches!(m.types.get(ty), Some(Ty::Pointer(3, _)))
                            && m.decorations.get(&(*id, expected.0)) == Some(&vec![expected.1]) =>
                    {
                        Some(*id)
                    }
                    _ => None,
                })
                .collect();
            if found.len() != 1 {
                return Err(bad("complete original six outputs"));
            }
            m.outputs.push(found[0]);
        }
        Ok(m)
    }
    fn decoration_word(&self, id: u32, kind: u32) -> Result<u32, ShaderError> {
        match self.decorations.get(&(id, kind)).map(Vec::as_slice) {
            Some([v]) => Ok(*v),
            _ => Err(bad("single decoration operand")),
        }
    }
    fn pointer(&self, ty: u32) -> Result<(u32, u32), ShaderError> {
        match self.types.get(&ty) {
            Some(Ty::Pointer(s, t)) => Ok((*s, *t)),
            _ => Err(bad("pointer type")),
        }
    }
    fn uint(&self, a: &Atom) -> Result<u32, ShaderError> {
        let (t, b) = scalar(a)?;
        if !matches!(self.types.get(&t), Some(Ty::Uint)) {
            return Err(bad("unsigned scalar operand"));
        }
        Ok(b)
    }
    fn execute(
        &self,
        mem: &Memory<'_>,
        generated: u32,
    ) -> Result<BTreeMap<u32, Atom>, ShaderError> {
        let mut v = self.initial.clone();
        let mut written = BTreeSet::new();
        for i in &self.body {
            let a = &i.args;
            let result = match i.op {
                54 | 248 | 253 => None,
                61 => {
                    let (pty, root, off) = match get(&v, a[2])? {
                        Atom::Pointer { ty, root, offset } => (*ty, *root, *offset),
                        _ => return Err(bad("load pointer")),
                    };
                    let (s, t) = self.pointer(pty)?;
                    if t != a[0] {
                        return Err(bad("load pointee/result type"));
                    }
                    let bits = if s == 1 {
                        if off != 0
                            || self.decoration_word(root, 11)? != 42
                            || !matches!(self.types.get(&t), Some(Ty::Uint))
                        {
                            return Err(bad("only generated VertexIndex input"));
                        }
                        generated
                    } else if s == 2 {
                        if !matches!(self.types.get(&t), Some(Ty::Uint | Ty::Float)) {
                            return Err(bad("only scalar external loads"));
                        }
                        word(
                            mem.resource(
                                self.decoration_word(root, 34)?,
                                self.decoration_word(root, 33)?,
                            )?,
                            off,
                        )?
                    } else {
                        return Err(bad("uninitialized/output/function load"));
                    };
                    Some(Atom::Value {
                        ty: t,
                        bits: vec![bits],
                    })
                }
                65 => {
                    if a.len() < 4 {
                        return Err(bad("access chain arity"));
                    }
                    let (base, root, mut off) = match get(&v, a[2])? {
                        Atom::Pointer { ty, root, offset } => (*ty, *root, *offset),
                        _ => return Err(bad("access-chain base")),
                    };
                    let (s, mut t) = self.pointer(base)?;
                    if s != 2 {
                        return Err(bad("access-chain external storage only"));
                    }
                    for id in &a[3..] {
                        let n = self.uint(get(&v, *id)?)?;
                        let (next, delta) = match self.types.get(&t) {
                            Some(Ty::Struct(members)) => {
                                let next = *members
                                    .get(n as usize)
                                    .ok_or_else(|| bad("struct member outside declaration"))?;
                                (
                                    next,
                                    *self
                                        .offsets
                                        .get(&(t, n))
                                        .ok_or_else(|| bad("missing exact struct offset"))?,
                                )
                            }
                            Some(Ty::Array(element, length)) => {
                                if n >= self.uint(get(&v, *length)?)? {
                                    return Err(bad("fixed array index outside type"));
                                }
                                (
                                    *element,
                                    (n as usize)
                                        .checked_mul(self.decoration_word(t, 6)? as usize)
                                        .ok_or_else(|| bad("array address overflow"))?,
                                )
                            }
                            Some(Ty::Runtime(element)) => (
                                *element,
                                (n as usize)
                                    .checked_mul(self.decoration_word(t, 6)? as usize)
                                    .ok_or_else(|| bad("runtime array address overflow"))?,
                            ),
                            Some(Ty::Vector(element, count)) => {
                                if n as usize >= *count {
                                    return Err(bad("vector lane outside type"));
                                }
                                (*element, n as usize * 4)
                            }
                            _ => return Err(bad("unsupported access-chain aggregate")),
                        };
                        t = next;
                        off = off
                            .checked_add(delta)
                            .ok_or_else(|| bad("nested byte address overflow"))?;
                    }
                    if self.pointer(a[0])? != (s, t) {
                        return Err(bad("access-chain result pointer type"));
                    }
                    // Scalar loads subsequently check the actual exact owned view.
                    Some(Atom::Pointer {
                        ty: a[0],
                        root,
                        offset: off,
                    })
                }
                80 => {
                    let (element, count) = match self.types.get(&a[0]) {
                        Some(Ty::Vector(t, n)) => (*t, *n),
                        _ => return Err(bad("composite type")),
                    };
                    if a.len() != count + 2 {
                        return Err(bad("composite arity"));
                    }
                    let mut bits = vec![];
                    for id in &a[2..] {
                        let (t, b) = scalar(get(&v, *id)?)?;
                        if t != element {
                            return Err(bad("composite component type"));
                        }
                        bits.push(b);
                    }
                    Some(Atom::Value { ty: a[0], bits })
                }
                62 => {
                    let (ty, root, off) = match get(&v, a[0])? {
                        Atom::Pointer { ty, root, offset } => (*ty, *root, *offset),
                        _ => return Err(bad("store pointer")),
                    };
                    let (s, t) = self.pointer(ty)?;
                    if s != 3 || off != 0 || !self.outputs.contains(&root) || !written.insert(root)
                    {
                        return Err(bad("exact single output aggregate stores only"));
                    }
                    let value = match get(&v, a[1])? {
                        Atom::Value { ty, bits } if *ty == t => Atom::Value {
                            ty: *ty,
                            bits: bits.clone(),
                        },
                        _ => return Err(bad("store value type")),
                    };
                    define(&mut v, root | 0x8000_0000, value)?;
                    None
                }
                83 => match get(&v, a[2])? {
                    Atom::Value { ty, bits } if *ty == a[0] => Some(Atom::Value {
                        ty: *ty,
                        bits: bits.clone(),
                    }),
                    _ => return Err(bad("CopyObject type/transport")),
                },
                124 => {
                    let (t, b) = scalar(get(&v, a[2])?)?;
                    if !matches!(self.types.get(&t), Some(Ty::Uint | Ty::Float))
                        || !matches!(self.types.get(&a[0]), Some(Ty::Uint | Ty::Float))
                    {
                        return Err(bad("32-bit scalar bitcast"));
                    }
                    Some(Atom::Value {
                        ty: a[0],
                        bits: vec![b],
                    })
                }
                128 | 130 | 132 | 134 => {
                    if !matches!(self.types.get(&a[0]), Some(Ty::Uint)) {
                        return Err(bad("integer result type"));
                    }
                    let x = self.uint(get(&v, a[2])?)?;
                    let y = self.uint(get(&v, a[3])?)?;
                    let b = match i.op {
                        128 => x.wrapping_add(y),
                        130 => x.wrapping_sub(y),
                        132 => x.wrapping_mul(y),
                        134 if y != 0 => x / y,
                        _ => return Err(bad("integer division by zero")),
                    };
                    Some(Atom::Value {
                        ty: a[0],
                        bits: vec![b],
                    })
                }
                12 | 129 | 133 => {
                    if !matches!(self.types.get(&a[0]), Some(Ty::Float)) {
                        return Err(bad("float32 result type"));
                    }
                    let ids = if i.op == 12 {
                        if a.len() < 5
                            || a[2] != self.ext
                            || !matches!(a[3], 29 | 50)
                            || a.len() != if a[3] == 29 { 5 } else { 7 }
                        {
                            return Err(bad("exact GLSL Exp2/Fma instruction"));
                        }
                        &a[4..]
                    } else {
                        &a[2..]
                    };
                    let mut f = vec![];
                    for id in ids {
                        let (t, b) = scalar(get(&v, *id)?)?;
                        if t != a[0] {
                            return Err(bad("float32 operand type"));
                        }
                        f.push(f32::from_bits(b));
                    }
                    let x = match i.op {
                        129 => f[0] + f[1],
                        133 => f[0] * f[1],
                        12 if a[3] == 29 => f[0].exp2(),
                        12 => f[0].mul_add(f[1], f[2]),
                        _ => return Err(bad("float opcode")),
                    };
                    Some(Atom::Value {
                        ty: a[0],
                        bits: vec![x.to_bits()],
                    })
                }
                _ => return Err(bad("unsupported executable instruction")),
            };
            if let Some(value) = result {
                define(&mut v, a[1], value)?;
            }
        }
        if written.len() != 6 {
            return Err(bad("incomplete output writes"));
        }
        Ok(v)
    }
}

struct Memory<'a> {
    vb: &'a [u8],
    ib: &'a [u8],
    domains: &'a [u8],
    banks: &'a [u8],
    draw: [u8; 32],
}
impl Memory<'_> {
    fn resource(&self, group: u32, binding: u32) -> Result<&[u8], ShaderError> {
        match (group, binding) {
            (0, 0) => self
                .banks
                .get(..1536)
                .ok_or_else(|| bad("full native bank0 view")),
            (0, 3) => self
                .banks
                .get(4608..6144)
                .ok_or_else(|| bad("full native bank3 view")),
            (2, 0) => Ok(self.vb),
            (2, 1) => Ok(self.ib),
            (2, 2) => Ok(self.domains),
            (2, 3) => Ok(&self.draw),
            _ => Err(bad("unknown resource binding")),
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct NodeTrace {
    pub node: usize,
    pub source_stage: terrain::OriginalTerrainStage,
    pub source_instruction: usize,
    pub source_word_offset: usize,
    pub op: Op,
    pub operand_bits: Vec<u32>,
    pub result_bits: u32,
    pub spirv_result_id: u32,
}
#[derive(Clone, Debug, Serialize)]
pub struct Evaluation {
    pub coordinate_bits: [u32; 3],
    pub all_nodes: Vec<NodeTrace>,
    pub output_bits: Vec<u32>,
    pub instruction_and_graph_all_bits_equal: bool,
}
fn graph_leaf(
    leaf: &Leaf,
    results: &[u32],
    mem: &Memory<'_>,
    domain: [u32; 3],
) -> Result<u32, ShaderError> {
    match leaf {
        Leaf::Node(n) => results
            .get(*n)
            .copied()
            .ok_or_else(|| bad("graph forward/unknown node")),
        Leaf::Literal(b) => Ok(*b),
        Leaf::Domain(n) => domain
            .get(*n as usize)
            .copied()
            .ok_or_else(|| bad("graph domain width")),
        Leaf::ControlInput {
            point,
            register,
            lane,
        } => {
            if *point >= 3 || !((*register == 0 && *lane < 4) || (*register == 1 && *lane < 3)) {
                return Err(bad("graph CP attribute"));
            }
            let index = word(mem.ib, *point as usize * 4)? as usize;
            word(
                mem.vb,
                index
                    .checked_mul(28)
                    .and_then(|p| {
                        p.checked_add(if *register == 0 {
                            *lane as usize * 4
                        } else {
                            16 + *lane as usize * 4
                        })
                    })
                    .ok_or_else(|| bad("graph CP address overflow"))?,
            )
        }
        Leaf::Constant { bank, row, lane } => {
            if !((*bank == 0 && *row < 4) || (*bank == 3 && *row < 33)) || *lane >= 4 {
                return Err(bad("graph original CB declaration"));
            }
            word(
                mem.banks,
                *bank as usize * 1536 + *row as usize * 16 + *lane as usize * 4,
            )
        }
    }
}
fn crosscheck(
    p: &TerrainProgram,
    m: &Module,
    v: &BTreeMap<u32, Atom>,
    mem: &Memory<'_>,
    domain: [u32; 3],
) -> Result<Evaluation, ShaderError> {
    if p.graph.nodes.len() != 402 || p.projection.len() != 402 {
        return Err(bad("complete402 projection"));
    }
    let mut bits = vec![];
    let mut trace = vec![];
    for (node, projection) in p.graph.nodes.iter().zip(&p.projection) {
        if node.id != bits.len() || projection.node != node.id {
            return Err(bad("node/projection order"));
        }
        let args = node
            .operands
            .iter()
            .map(|x| graph_leaf(x, &bits, mem, domain))
            .collect::<Result<Vec<_>, _>>()?;
        let operands: Vec<f32> = args.iter().map(|b| f32::from_bits(*b)).collect();
        let result = match (node.op, operands.as_slice()) {
            (Op::Move, [_]) => args[0],
            (Op::Add, [a, b]) => (*a + *b).to_bits(),
            (Op::Multiply, [a, b]) => (*a * *b).to_bits(),
            (Op::Mad, [a, b, c]) => a.mul_add(*b, *c).to_bits(),
            (Op::Exp2, [a]) => a.exp2().to_bits(),
            _ => return Err(bad("graph arithmetic arity")),
        };
        let (ty, actual) = scalar(get(v, projection.result_id)?)?;
        if !matches!(m.types.get(&ty), Some(Ty::Float)) || actual != result {
            return Err(bad(&format!(
                "graph/SPIR-V node{} rawbits disagree",
                node.id
            )));
        }
        let actual_operands = projection
            .operand_ids
            .iter()
            .map(|id| scalar(get(v, *id)?).map(|(_, b)| b))
            .collect::<Result<Vec<_>, _>>()?;
        if actual_operands != args {
            return Err(bad("complete graph/SPIR-V operand transport mismatch"));
        }
        bits.push(result);
        trace.push(NodeTrace {
            node: node.id,
            source_stage: node.stage,
            source_instruction: node.source_instruction,
            source_word_offset: node.source_word_offset,
            op: node.op,
            operand_bits: args,
            result_bits: result,
            spirv_result_id: projection.result_id,
        });
    }
    let mut output = vec![];
    for (row, id) in p.graph.outputs.iter().zip(&m.outputs) {
        let expected = row
            .iter()
            .map(|v| graph_leaf(v, &bits, mem, domain))
            .collect::<Result<Vec<_>, _>>()?;
        match get(v, *id | 0x8000_0000)? {
            Atom::Value { bits, .. } if *bits == expected => output.extend(expected),
            _ => return Err(bad("all21 output transport mismatch")),
        }
    }
    if output.len() != 21 {
        return Err(bad("complete21 output lanes"));
    }
    Ok(Evaluation {
        coordinate_bits: domain,
        all_nodes: trace,
        output_bits: output,
        instruction_and_graph_all_bits_equal: true,
    })
}

/// Actual byte-owned source/packet/oracle. No summary/Deserialize constructor.
/// Supplies diagnostics only, never shader readiness or current-source authority.
pub struct Diagnostic {
    _witness: NativeTerrainInputs,
    packet: Arc<[u8]>,
    oracle: Vec<u32>,
    program: TerrainProgram,
    module: Module,
}
impl Diagnostic {
    pub fn seal(
        sources: &TerrainSources,
        packet: Arc<[u8]>,
        host: Arc<[u8]>,
        oracle: &[u8],
        actual_emitted_spirv: &[u8],
    ) -> Result<Self, ShaderError> {
        let witness = NativeTerrainInputs::seal(packet.clone(), host, sources)?;
        if oracle.len() != 252 || sha256(oracle) != ORACLE_SHA {
            return Err(bad("authentic corrected native28 252B oracle"));
        }
        let (program, expected) = terrain::compose(sources)?;
        if actual_emitted_spirv != expected {
            return Err(bad(
                "actual emitted program must exactly rederive from original source",
            ));
        }
        let module = Module::read(actual_emitted_spirv)?;
        if (0..3)
            .map(|n| word(&packet, 46420 + n * 4))
            .collect::<Result<Vec<_>, _>>()?
            != [63, 71, 74]
        {
            return Err(bad("native28 first original patch"));
        }
        Ok(Self {
            _witness: witness,
            packet,
            oracle: oracle
                .chunks_exact(4)
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
                .collect(),
            program,
            module,
        })
    }
    pub fn evaluate_candidates(&self) -> Result<Comparison, ShaderError> {
        let mut evaluations = vec![];
        // Fixed BEFORE reading/comparing oracle outputs; no search/fitting policy.
        for coordinate in coordinates() {
            let domains: Vec<_> = [coordinate; 3]
                .into_iter()
                .flatten()
                .flat_map(u32::to_le_bytes)
                .collect();
            let draw = terrain::DrawParameters {
                vertex_word_base: 0,
                index_word_base: 0,
                first_index: 0,
                generated_first_vertex: 0,
                domain_word_base: 0,
                source_base_vertex: 0,
                vertex_count: 121,
                generated_vertex_count: 3,
            };
            let mem = Memory {
                vb: &self.packet[43032..46420],
                ib: &self.packet[46420..48820],
                banks: &self.packet[24..43032],
                domains: &domains,
                draw: draw.uniform_bytes(),
            };
            draw.validate_ranges(mem.vb, mem.ib, mem.domains)?;
            // The same patch and coordinate must agree for all three ordinals.
            let mut results = vec![];
            for ordinal in 0..3 {
                let v = self.module.execute(&mem, ordinal)?;
                results.push(crosscheck(
                    &self.program,
                    &self.module,
                    &v,
                    &mem,
                    coordinate,
                )?);
            }
            if results
                .windows(2)
                .any(|w| w[0].output_bits != w[1].output_bits)
            {
                return Err(bad(
                    "generated ordinal unexpectedly changes same-patch same-domain result",
                ));
            }
            evaluations.push(results.remove(0));
        }
        let mut hypotheses = vec![];
        for sign_assignment in 0..64 {
            for permutation in PERMUTATIONS {
                let mut components = vec![];
                for (record, corner) in permutation.into_iter().enumerate() {
                    let coordinate_index =
                        corner as usize * 4 + ((sign_assignment >> (2 * corner)) & 3) as usize;
                    for lane in 0..21 {
                        components.push(component(
                            record,
                            lane,
                            self.oracle[record * 21 + lane],
                            evaluations[coordinate_index].output_bits[lane],
                        ));
                    }
                }
                hypotheses.push(Hypothesis {
                    sign_assignment,
                    permutation,
                    baseline_positive_zero: sign_assignment == 0,
                    exact_word_differences: components
                        .iter()
                        .filter(|c| c.oracle_bits != c.translated_bits)
                        .count(),
                    components,
                });
            }
        }
        let model = "Rust-f32 ADD/MUL; f32::mul_add GLSL-Fma50; f32::exp2 GLSL-Exp2-29; native source allows refactoring; not unique native FP oracle";
        let output_labels = [
            "SV_POSITION",
            "POSITION",
            "POS_VS",
            "POS_WS",
            "NORMAL_VS",
            "TANGENT_VS",
        ]
        .into_iter()
        .zip(terrain::WIDTHS)
        .flat_map(|(s, n)| (0..n).map(move |i| format!("{s}.{}", ["x", "y", "z", "w"][i as usize])))
        .collect();
        Ok(Comparison {
            revision: REVISION.into(),
            model: model.into(),
            module_sha256: self.program.spirv_sha256.clone(),
            packet_sha256: crate::terrain_pixel::PACKET_SHA.into(),
            oracle_sha256: ORACLE_SHA.into(),
            native_oracle_words: self.oracle.clone(),
            output_labels,
            evaluations,
            hypotheses,
            baseline_hypotheses: 6,
            signed_zero_hypotheses_including_baseline: 384,
            native_domain_or_cycle_resolved: false,
            native_numerical_parity_proved: false,
            gpu_executed: false,
        })
    }
}
pub(crate) const PERMUTATIONS: [[u32; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];
pub(crate) fn coordinates() -> Vec<[u32; 3]> {
    let mut out = vec![];
    for corner in 0..3 {
        for signs in 0..4 {
            let mut d = [0; 3];
            let mut z = 0;
            for (lane, v) in d.iter_mut().enumerate() {
                if lane == corner {
                    *v = 1f32.to_bits();
                } else {
                    *v = if signs & (1 << z) != 0 { 0x80000000 } else { 0 };
                    z += 1;
                }
            }
            out.push(d);
        }
    }
    out
}
#[derive(Debug, Serialize)]
pub struct Component {
    pub record: usize,
    pub lane: usize,
    pub oracle_bits: u32,
    pub translated_bits: u32,
    pub oracle_class: String,
    pub translated_class: String,
    pub signed_delta: Option<f64>,
    pub absolute_delta: Option<f64>,
    pub ulp_distance: Option<u64>,
}
fn class(b: u32) -> String {
    let f = f32::from_bits(b);
    let s = if f.is_nan() {
        "NaN"
    } else if f.is_infinite() {
        if f.is_sign_negative() { "-Inf" } else { "+Inf" }
    } else if b == 0 {
        "+zero"
    } else if b == 0x80000000 {
        "-zero"
    } else if f.is_subnormal() {
        "subnormal"
    } else {
        "finite"
    };
    s.into()
}
fn ordered(b: u32) -> u32 {
    if b & 0x80000000 != 0 {
        !b
    } else {
        b | 0x80000000
    }
}
fn component(record: usize, lane: usize, oracle: u32, translated: u32) -> Component {
    let a = f32::from_bits(oracle);
    let b = f32::from_bits(translated);
    let finite = a.is_finite() && b.is_finite();
    let delta = finite.then(|| b as f64 - a as f64);
    Component {
        record,
        lane,
        oracle_bits: oracle,
        translated_bits: translated,
        oracle_class: class(oracle),
        translated_class: class(translated),
        signed_delta: delta,
        absolute_delta: delta.map(f64::abs),
        ulp_distance: finite.then(|| ordered(oracle).abs_diff(ordered(translated)) as u64),
    }
}
#[derive(Debug, Serialize)]
pub struct Hypothesis {
    pub sign_assignment: u32,
    pub permutation: [u32; 3],
    pub baseline_positive_zero: bool,
    pub exact_word_differences: usize,
    pub components: Vec<Component>,
}
#[derive(Debug, Serialize)]
pub struct Comparison {
    pub revision: String,
    pub model: String,
    pub module_sha256: String,
    pub packet_sha256: String,
    pub oracle_sha256: String,
    pub native_oracle_words: Vec<u32>,
    pub output_labels: Vec<String>,
    pub evaluations: Vec<Evaluation>,
    pub hypotheses: Vec<Hypothesis>,
    pub baseline_hypotheses: usize,
    pub signed_zero_hypotheses_including_baseline: usize,
    pub native_domain_or_cycle_resolved: bool,
    pub native_numerical_parity_proved: bool,
    pub gpu_executed: bool,
}

#[cfg(test)]
#[path = "terrain_compare_tests.rs"]
mod tests;
