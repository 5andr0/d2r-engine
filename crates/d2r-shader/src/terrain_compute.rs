//! Mechanical diagnostic compute transport for the original Terrain402 core.
//! This is OUR execution wrapper, not an original compute stage or draw readiness.
use crate::{
    ShaderError, compiler,
    lower::{Instruction, parse},
    reflection, sha256,
    terrain::{self, TerrainSources},
    terrain_pixel::NativeTerrainInputs,
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub const PROFILE: &str = "terrain402-diagnostic-compute-native08-four-domain-cases-v1";
pub const REVISION: &str = "terrain402-invocation-output-only-compute-wrapper-v1";
fn bad(s: &str) -> ShaderError {
    ShaderError::Unsupported(format!("Terrain diagnostic compute: {s}"))
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Abi {
    pub workgroup: [u32; 3],
    pub dispatch_groups_per_case: [u32; 3],
    pub cases: u32,
    pub output_group: u32,
    pub output_binding: u32,
    pub output_view_bytes: u64,
    pub output_record_bytes: u32,
    pub output_words_per_dispatch: u32,
    pub vertex_bytes: u64,
    pub index_bytes: u64,
    pub full_bank_block_bytes: u64,
    pub domains_bytes: u64,
    pub draw_bytes: u64,
    pub native_cb_views: Vec<(u32, u32, u64)>,
    pub output_arena_policy: String,
    pub no_shader_bounds_guard: bool,
    pub output_must_not_alias_inputs: bool,
    pub native_domain_or_cycle_authority: bool,
}
impl Abi {
    pub fn exact() -> Self {
        Self{workgroup:[1,1,1],dispatch_groups_per_case:[3,1,1],cases:4,output_group:2,output_binding:4,output_view_bytes:252,output_record_bytes:84,output_words_per_dispatch:63,vertex_bytes:3388,index_bytes:2400,full_bank_block_bytes:43008,domains_bytes:144,draw_bytes:32,native_cb_views:vec![(0,0,1536),(0,3,1536)],output_arena_policy:"four static252B binding views in one arena; renderer derives actual offset alignment and sentinel/last-use ownership; no dynamic draw offset field".into(),no_shader_bounds_guard:true,output_must_not_alias_inputs:true,native_domain_or_cycle_authority:false}
    }
}

/// Owns the same immutable packet bytes authenticated by the existing full walk.
/// Summary/serialization does not construct an input owner or future GPU permit.
pub struct Inputs {
    _witness: NativeTerrainInputs,
    packet: Arc<[u8]>,
    bank_range: std::ops::Range<usize>,
    vertex_range: std::ops::Range<usize>,
    index_range: std::ops::Range<usize>,
    domains: Vec<u8>,
    draws: [[u8; 32]; 4],
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Candidate {
    pub case: u32,
    pub generated_ordinal: u32,
    #[serde(rename = "coordinate_index_into_cpu29")]
    pub cpu_coordinate_index: u32,
    pub raw_xyz_bits: [u32; 3],
}
impl Inputs {
    pub fn seal(
        sources: &TerrainSources,
        packet: Arc<[u8]>,
        host: Arc<[u8]>,
    ) -> Result<Self, ShaderError> {
        let witness = NativeTerrainInputs::seal(packet.clone(), host, sources)?;
        let s = witness.summary();
        if (
            s.vertices,
            s.retained_part_indices,
            s.bank_offset,
            s.vertex_offset,
            s.index_offset,
        ) != (121, 600, 24, 43032, 46420)
        {
            return Err(bad("named native08 whole input extent"));
        }
        let bank_range = s.bank_offset..s.bank_offset + 43008;
        let vertex_range = s.vertex_offset..s.vertex_offset + 3388;
        let index_range = s.index_offset..s.index_offset + 2400;
        let coordinates = crate::terrain_compare::coordinates();
        let mut domains = vec![];
        // case=zero-sign mask0..3; each case contains the three corner hypotheses.
        for case in 0..4 {
            for corner in 0..3 {
                for word in coordinates[corner * 4 + case] {
                    domains.extend(word.to_le_bytes());
                }
            }
        }
        let mut draws = [[0; 32]; 4];
        for (case, bytes) in draws.iter_mut().enumerate() {
            let draw = terrain::DrawParameters {
                vertex_word_base: 0,
                index_word_base: 0,
                first_index: 0,
                generated_first_vertex: 0,
                domain_word_base: 9 * case as u32,
                source_base_vertex: 0,
                vertex_count: 121,
                generated_vertex_count: 3,
            };
            draw.validate_ranges(
                &packet[vertex_range.clone()],
                &packet[index_range.clone()],
                &domains,
            )?;
            *bytes = draw.uniform_bytes();
        }
        Ok(Self {
            _witness: witness,
            packet,
            bank_range,
            vertex_range,
            index_range,
            domains,
            draws,
        })
    }
    pub fn vertex_bytes(&self) -> &[u8] {
        &self.packet[self.vertex_range.clone()]
    }
    pub fn index_bytes(&self) -> &[u8] {
        &self.packet[self.index_range.clone()]
    }
    pub fn bank_bytes(&self) -> &[u8] {
        &self.packet[self.bank_range.clone()]
    }
    pub fn domain_bytes(&self) -> &[u8] {
        &self.domains
    }
    pub fn draw_bytes(&self, case: usize) -> Result<&[u8; 32], ShaderError> {
        self.draws
            .get(case)
            .ok_or_else(|| bad("four finite diagnostic cases only"))
    }
    pub fn candidate(&self, case: u32, ordinal: u32) -> Result<Candidate, ShaderError> {
        if case >= 4 || ordinal >= 3 {
            return Err(bad("finite candidate case/ordinal"));
        }
        let at = (case * 36 + ordinal * 12) as usize;
        let raw_xyz_bits = std::array::from_fn(|n| {
            u32::from_le_bytes(self.domains[at + n * 4..at + n * 4 + 4].try_into().unwrap())
        });
        Ok(Candidate {
            case,
            generated_ordinal: ordinal,
            cpu_coordinate_index: ordinal * 4 + case,
            raw_xyz_bits,
        })
    }
    /// Host must encode these exact dimensions/views and retain the same owner
    /// through last use. This check is not an encoder/world/lifetime authority.
    pub fn validate_dispatch(
        &self,
        case: usize,
        groups: [u32; 3],
        workgroup: [u32; 3],
        output_view_bytes: u64,
    ) -> Result<(), ShaderError> {
        self.draw_bytes(case)?;
        if groups != [3, 1, 1] || workgroup != [1, 1, 1] || output_view_bytes != 252 {
            return Err(bad("exact finite groups/local-size/output-view domain"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct EncodedInstruction {
    pub opcode: u16,
    pub operands: Vec<u32>,
}
impl From<&Instruction> for EncodedInstruction {
    fn from(i: &Instruction) -> Self {
        Self {
            opcode: i.op,
            operands: i.args.clone(),
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct Replacement {
    pub source_instruction: usize,
    pub old: EncodedInstruction,
    pub new: Vec<EncodedInstruction>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Insertion {
    pub before_source_instruction: usize,
    pub instructions: Vec<EncodedInstruction>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Delta {
    pub original_instruction_count: usize,
    pub compute_instruction_count: usize,
    pub unchanged_original_instructions: usize,
    pub unchanged_source_numeric_nodes: usize,
    pub unchanged_original_external_loads: usize,
    pub original_output_composites_retained: usize,
    pub original_vertex_index_variable: u32,
    pub original_generated_scalar_id: u32,
    pub new_global_vector_load_id: u32,
    pub new_output_variable: u32,
    pub output_original_scalar_ids: Vec<u32>,
    pub original_projection: Vec<crate::terrain_compose::Projection>,
    pub replacements: Vec<Replacement>,
    pub insertions: Vec<Insertion>,
    pub added_definition_ids: Vec<u32>,
    pub whole_instruction_projection_verified: bool,
    pub original_math_or_control_modified: bool,
}
#[derive(Clone, Debug, Serialize)]
pub struct Artifact {
    pub profile: String,
    pub revision: String,
    pub naga_version: String,
    pub static_key: String,
    pub original_stage_identities: Vec<terrain::StageProfile>,
    pub source_vertex_spirv_sha256: String,
    pub source_vertex_wgsl_sha256: String,
    pub compute_spirv_sha256: String,
    pub wgsl_sha256: String,
    pub wgsl: String,
    pub abi: Abi,
    pub layout: reflection::ShaderLayout,
    pub entrypoint_used_resources: Vec<reflection::ResourceUsage>,
    pub delta: Delta,
    pub diagnostic_execution_stage: String,
    pub original_stages_relabelled: bool,
    pub source_refactoring_allowed: bool,
    pub source_precision_qualification: String,
    pub shader_or_world_ready: bool,
    pub gpu_numerical_parity_proved: bool,
}
fn string(s: &str) -> Vec<u32> {
    let mut b = s.as_bytes().to_vec();
    b.push(0);
    while b.len() % 4 != 0 {
        b.push(0);
    }
    b.chunks_exact(4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        .collect()
}
fn entry_name_end(a: &[u32]) -> Result<usize, ShaderError> {
    if a.len() < 4 {
        return Err(bad("entry arity"));
    }
    let mut bytes = vec![];
    for (n, w) in a[2..].iter().enumerate() {
        let b = w.to_le_bytes();
        bytes.extend(b);
        if b.contains(&0) {
            let z = bytes
                .iter()
                .position(|x| *x == 0)
                .ok_or_else(|| bad("entry name"))?;
            if &bytes[..z] != b"main" || bytes[z..].iter().any(|x| *x != 0) {
                return Err(bad("exact main name/padding"));
            }
            return Ok(n + 3);
        }
    }
    Err(bad("unterminated entry name"))
}
/// Operand-role table for this exact emitted module, never raw literal==ID scan.
fn uses(i: &Instruction) -> Result<Vec<u32>, ShaderError> {
    let a = &i.args;
    Ok(match i.op {
        5 | 71 | 72 => vec![a[0]],
        11 | 14 | 17 | 19 | 21 | 22 | 56 | 248 | 253 => vec![],
        12 => {
            let mut x = vec![a[0], a[2]];
            x.extend(&a[4..]);
            x
        }
        15 => {
            let mut x = vec![a[1]];
            x.extend(&a[entry_name_end(a)?..]);
            x
        }
        23 | 29 => vec![a[1]],
        28 => vec![a[1], a[2]],
        30 | 33 => a[1..].to_vec(),
        32 => vec![a[2]],
        43 => vec![a[0]],
        54 => vec![a[0], a[3]],
        59 => vec![a[0]],
        61 => vec![a[0], a[2]],
        62 => a.clone(),
        65 | 80 | 83 | 124 | 128 | 129 | 130 | 132 | 133 | 134 => {
            let mut x = vec![a[0]];
            x.extend(&a[2..]);
            x
        }
        _ => return Err(bad("unclassified source operand roles")),
    })
}
fn eq(a: &Instruction, b: &Instruction) -> bool {
    a.op == b.op && a.args == b.args
}
fn encoded_list(v: &[Instruction]) -> Vec<EncodedInstruction> {
    v.iter().map(EncodedInstruction::from).collect()
}
struct Added {
    next: u32,
    types: Vec<Instruction>,
    constants: Vec<Instruction>,
    ids: Vec<u32>,
}
impl Added {
    fn id(&mut self) -> Result<u32, ShaderError> {
        let n = self.next;
        self.next = self
            .next
            .checked_add(1)
            .ok_or_else(|| bad("new ID overflow"))?;
        if self.next > 1_048_576 {
            return Err(bad("new ID bound"));
        }
        self.ids.push(n);
        Ok(n)
    }
    fn ty(
        &mut self,
        source: &[Instruction],
        opcode: u16,
        tail: &[u32],
    ) -> Result<u32, ShaderError> {
        let matches: Vec<_> = source
            .iter()
            .chain(self.types.iter())
            .filter(|i| i.op == opcode && i.args.get(1..) == Some(tail))
            .map(|i| i.args[0])
            .collect();
        if matches.len() > 1 {
            return Err(bad("duplicate equivalent nonaggregate type"));
        }
        if let Some(id) = matches.first() {
            return Ok(*id);
        }
        let id = self.id()?;
        let mut a = vec![id];
        a.extend(tail);
        self.types.push(Instruction::new(opcode, a));
        Ok(id)
    }
    fn constant(
        &mut self,
        source: &[Instruction],
        ty: u32,
        value: u32,
    ) -> Result<u32, ShaderError> {
        let matches: Vec<_> = source
            .iter()
            .chain(self.constants.iter())
            .filter(|i| i.op == 43 && i.args[0] == ty && i.args[2] == value)
            .map(|i| i.args[1])
            .collect();
        if matches.len() > 1 {
            return Err(bad("duplicate exact scalar constant"));
        }
        if let Some(id) = matches.first() {
            return Ok(*id);
        }
        let id = self.id()?;
        self.constants
            .push(Instruction::new(43, vec![ty, id, value]));
        Ok(id)
    }
}
fn unique(v: Vec<u32>, why: &str) -> Result<u32, ShaderError> {
    if v.len() != 1 {
        return Err(bad(why));
    }
    Ok(v[0])
}

fn wrap(source: &terrain::TerrainProgram, bytes: &[u8]) -> Result<(Vec<u8>, Delta), ShaderError> {
    if sha256(bytes) != source.spirv_sha256
        || source.profile != terrain::PROFILE
        || source.revision != terrain::REVISION
    {
        return Err(bad("exact normal composed source profile/module"));
    }
    let (mut header, ins) = parse(bytes)?;
    for i in &ins {
        let n = i.args.len();
        let (minimum, exact) = match i.op {
            5 | 11 => (2, None),
            12 => (5, None),
            14 => (2, Some(2)),
            15 => (4, None),
            17 | 19 | 248 => (1, Some(1)),
            21 | 23 | 28 | 32 | 43 | 59 | 61 | 83 | 124 => (3, Some(3)),
            22 | 29 | 33 | 62 => (2, Some(2)),
            30 | 71 => (2, None),
            72 | 80 => (3, None),
            54 => (4, Some(4)),
            56 | 253 => (0, Some(0)),
            65 => (4, None),
            128 | 129 | 130 | 132 | 133 | 134 => (4, Some(4)),
            _ => return Err(bad("source opcode not classified")),
        };
        if n < minimum || exact.is_some_and(|v| n != v) {
            return Err(bad("source instruction arity"));
        }
        if i.op == 12 && !(i.args[3] == 29 && n == 5 || i.args[3] == 50 && n == 7) {
            return Err(bad("exact source Exp2/Fma forms"));
        }
    }
    if source.graph.nodes.len() != 402 || source.projection.len() != 402 || header[1] != 0x10000 {
        return Err(bad("complete402/version"));
    }
    let uint = unique(
        ins.iter()
            .filter(|i| i.op == 21 && i.args[1..] == [32, 0])
            .map(|i| i.args[0])
            .collect(),
        "exact UInt32 type",
    )?;
    let runtime = unique(
        ins.iter()
            .filter(|i| i.op == 29 && i.args[1] == uint)
            .map(|i| i.args[0])
            .collect(),
        "exact raw-word runtime type",
    )?;
    let ptr_uint = unique(
        ins.iter()
            .filter(|i| i.op == 32 && i.args[1..] == [2, uint])
            .map(|i| i.args[0])
            .collect(),
        "existing Uniform UInt32 scalar pointer",
    )?;
    let input = unique(
        ins.iter()
            .filter(|i| i.op == 71 && i.args == [i.args[0], 11, 42])
            .map(|i| i.args[0])
            .collect(),
        "exact VertexIndex interface",
    )?;
    let input_loads: Vec<_> = ins
        .iter()
        .enumerate()
        .filter(|(_, i)| i.op == 61 && i.args[2] == input)
        .collect();
    if input_loads.len() != 1 || input_loads[0].1.args[0] != uint {
        return Err(bad("single original scalar generated-index load"));
    }
    let load_index = input_loads[0].0;
    let generated = input_loads[0].1.args[1];
    let output_set: BTreeSet<_> = ins
        .iter()
        .filter(|i| i.op == 59 && i.args[2] == 3)
        .map(|i| i.args[1])
        .collect();
    if output_set.len() != 6 {
        return Err(bad("six original output variables"));
    }
    let entries: Vec<_> = ins.iter().enumerate().filter(|(_, i)| i.op == 15).collect();
    if entries.len() != 1 || entries[0].1.args[0] != 0 || ins.iter().any(|i| i.op == 16) {
        return Err(bad("original single Vertex entry with no execution modes"));
    }
    let entry_index = entries[0].0;
    let entry = entries[0].1;
    let name_end = entry_name_end(&entry.args)?;
    let mut interfaces = output_set.clone();
    interfaces.insert(input);
    if entry.args[name_end..]
        .iter()
        .copied()
        .collect::<BTreeSet<_>>()
        != interfaces
        || entry.args.len() - name_end != 7
    {
        return Err(bad("closed original interface list"));
    }
    let mut bindings = BTreeMap::<u32, (Option<u32>, Option<u32>)>::new();
    for i in &ins {
        if i.op == 71 && i.args.len() == 3 && matches!(i.args[1], 33 | 34) {
            let b = bindings.entry(i.args[0]).or_default();
            let slot = if i.args[1] == 34 { &mut b.0 } else { &mut b.1 };
            if slot.replace(i.args[2]).is_some() {
                return Err(bad("duplicate descriptor annotation"));
            }
        }
    }
    if bindings.values().any(|b| *b == (Some(2), Some(4))) {
        return Err(bad("profile-local output binding collision"));
    }
    for i in &ins {
        for id in uses(i)? {
            if id == input && !matches!(i.op, 5 | 15 | 71 | 61) {
                return Err(bad("input interface alias/escape"));
            }
            if output_set.contains(&id) && !matches!(i.op, 5 | 15 | 71 | 62) {
                return Err(bad("output interface load/alias/escape"));
            }
        }
        if i.op == 62 && output_set.contains(&i.args[1]) {
            return Err(bad("output pointer as stored value"));
        }
        if i.op == 71
            && output_set.contains(&i.args[0])
            && !(i.args.len() == 3 && matches!(i.args[1], 11 | 30))
        {
            return Err(bad("unexpected source output annotation"));
        }
    }
    let mut stores = vec![];
    let mut original_scalar_ids = vec![];
    let mut seen = BTreeSet::new();
    for (index, i) in ins.iter().enumerate() {
        if i.op == 62 && output_set.contains(&i.args[0]) {
            if i.args.len() != 2 || !seen.insert(i.args[0]) {
                return Err(bad("one aggregate output store per variable"));
            }
            let composite = ins
                .iter()
                .find(|x| x.op == 80 && x.args[1] == i.args[1])
                .ok_or_else(|| bad("source output composite definition"))?;
            let location = if ins
                .iter()
                .any(|x| x.op == 71 && x.args == [i.args[0], 11, 0])
            {
                0
            } else {
                unique(
                    ins.iter()
                        .filter(|x| {
                            x.op == 71
                                && x.args.len() == 3
                                && x.args[0] == i.args[0]
                                && x.args[1] == 30
                        })
                        .map(|x| x.args[2])
                        .collect(),
                    "original output register",
                )?
            };
            if location as usize != stores.len()
                || composite.args.len()
                    != 2 + terrain::WIDTHS
                        .get(location as usize)
                        .copied()
                        .ok_or_else(|| bad("output register range"))?
                        as usize
            {
                return Err(bad("six original output order/widths"));
            }
            stores.push((index, composite.args[2..].to_vec()));
            original_scalar_ids.extend(&composite.args[2..]);
        }
    }
    if stores.len() != 6 || original_scalar_ids.len() != 21 {
        return Err(bad("all21 exact output scalar transports"));
    }
    // All numeric source definitions must occur exactly once, unchanged later.
    for p in &source.projection {
        let v: Vec<_> = ins
            .iter()
            .filter(|i| i.op == p.opcode && i.args.get(1) == Some(&p.result_id))
            .collect();
        if v.len() != 1 {
            return Err(bad("source numeric projection closure"));
        }
    }
    let mut add = Added {
        next: header[3],
        types: vec![],
        constants: vec![],
        ids: vec![],
    };
    let vec3uint = add.ty(&ins, 23, &[uint, 3])?;
    let input_ptr = add.ty(&ins, 32, &[1, vec3uint])?;
    // Fresh aggregate is essential: original input BufferBlock member is NonWritable.
    let output_struct = add.id()?;
    add.types
        .push(Instruction::new(30, vec![output_struct, runtime]));
    let output_ptr = add.ty(&ins, 32, &[2, output_struct])?;
    let output = add.id()?;
    let zero = add.constant(&ins, uint, 0)?;
    let stride = add.constant(&ins, uint, 21)?;
    let constants = (0..21)
        .map(|n| add.constant(&ins, uint, n))
        .collect::<Result<Vec<_>, _>>()?;
    let vector_load = add.id()?;
    let mut replace = BTreeMap::<usize, Vec<Instruction>>::new();
    let mut before = BTreeMap::<usize, Vec<Instruction>>::new();
    for (index, i) in ins.iter().enumerate() {
        if i.op == 15 {
            let mut a = vec![5, i.args[1]];
            a.extend(string("main"));
            a.push(input);
            replace.insert(index, vec![Instruction::new(15, a)]);
        } else if i.op == 59 && i.args[1] == input {
            replace.insert(index, vec![Instruction::new(59, vec![input_ptr, input, 1])]);
        } else if i.op == 71 && i.args[0] == input && i.args[1] == 11 {
            replace.insert(index, vec![Instruction::new(71, vec![input, 11, 28])]);
        } else if i.op == 5 && i.args[0] == input {
            let mut a = vec![input];
            a.extend(string("terrain_diagnostic_global_invocation_id"));
            replace.insert(index, vec![Instruction::new(5, a)]);
        } else if (i.op == 59 && output_set.contains(&i.args[1]))
            || ((i.op == 5 || i.op == 71) && output_set.contains(&i.args[0]))
        {
            replace.insert(index, vec![]);
        }
    }
    replace.insert(
        load_index,
        vec![
            Instruction::new(61, vec![vec3uint, vector_load, input]),
            Instruction::new(81, vec![uint, generated, vector_load, 0]),
        ],
    );
    before
        .entry(entry_index + 1)
        .or_default()
        .push(Instruction::new(16, vec![entry.args[1], 17, 1, 1, 1]));
    let annotations = ins
        .iter()
        .position(|i| matches!(i.op, 71 | 72))
        .ok_or_else(|| bad("annotation section"))?;
    let first_type = ins
        .iter()
        .position(|i| i.op == 19)
        .ok_or_else(|| bad("type section"))?;
    let function = ins
        .iter()
        .position(|i| i.op == 54)
        .ok_or_else(|| bad("function section"))?;
    let mut name = vec![output];
    name.extend(string("terrain_diagnostic_output_words"));
    before
        .entry(annotations)
        .or_default()
        .push(Instruction::new(5, name));
    before.entry(first_type).or_default().extend([
        Instruction::new(71, vec![output_struct, 3]),
        Instruction::new(72, vec![output_struct, 0, 35, 0]),
        Instruction::new(71, vec![output, 34, 2]),
        Instruction::new(71, vec![output, 33, 4]),
    ]);
    let base = add.id()?;
    let mut lane = 0;
    for (index, scalars) in &stores {
        let mut rewritten = vec![];
        if lane == 0 {
            rewritten.push(Instruction::new(132, vec![uint, base, generated, stride]));
        }
        for scalar in scalars {
            let bits = add.id()?;
            let at = add.id()?;
            let pointer = add.id()?;
            rewritten.extend([
                Instruction::new(124, vec![uint, bits, *scalar]),
                Instruction::new(128, vec![uint, at, base, constants[lane]]),
                Instruction::new(65, vec![ptr_uint, pointer, output, zero, at]),
                Instruction::new(62, vec![pointer, bits]),
            ]);
            lane += 1;
        }
        replace.insert(*index, rewritten);
    }
    let input_declaration = ins
        .iter()
        .position(|i| i.op == 59 && i.args[1] == input)
        .ok_or_else(|| bad("input global declaration"))?;
    for dependency in [uint, runtime] {
        if !ins
            .iter()
            .take(input_declaration)
            .any(|i| matches!(i.op, 21 | 29) && i.args[0] == dependency)
        {
            return Err(bad("added type dependencies must precede input global"));
        }
    }
    // The changed input global already refers to its NEW pointer type here;
    // declare that type before the variable, never as a forward type use.
    before
        .entry(input_declaration)
        .or_default()
        .extend(add.types);
    let decl = before.entry(function).or_default();
    decl.extend(add.constants);
    decl.push(Instruction::new(59, vec![output_ptr, output, 2]));
    let mut computed = vec![];
    let mut kept = 0;
    for (index, i) in ins.iter().enumerate() {
        if let Some(v) = before.get(&index) {
            computed.extend(v.iter().cloned());
        }
        if let Some(v) = replace.get(&index) {
            computed.extend(v.iter().cloned());
        } else {
            computed.push(i.clone());
            kept += 1;
        }
    }
    for p in &source.projection {
        let old = ins
            .iter()
            .find(|i| i.op == p.opcode && i.args.get(1) == Some(&p.result_id))
            .ok_or_else(|| bad("source numeric result"))?;
        if computed.iter().filter(|i| eq(i, old)).count() != 1 {
            return Err(bad("402 exact numeric instruction preservation"));
        }
    }
    let external_loads = ins
        .iter()
        .filter(|i| i.op == 61 && i.args[2] != input)
        .count();
    if external_loads != 426
        || ins
            .iter()
            .filter(|i| i.op == 61 && i.args[2] != input)
            .any(|old| computed.iter().filter(|new| eq(old, new)).count() != 1)
    {
        return Err(bad("all original external data loads preserved"));
    }
    let replacements = replace
        .iter()
        .map(|(n, v)| Replacement {
            source_instruction: *n,
            old: EncodedInstruction::from(&ins[*n]),
            new: encoded_list(v),
        })
        .collect();
    let insertions = before
        .iter()
        .map(|(n, v)| Insertion {
            before_source_instruction: *n,
            instructions: encoded_list(v),
        })
        .collect();
    header[3] = add.next;
    let mut words = header;
    for i in &computed {
        i.emit(&mut words);
    }
    let bytes = words.into_iter().flat_map(u32::to_le_bytes).collect();
    Ok((
        bytes,
        Delta {
            original_instruction_count: ins.len(),
            compute_instruction_count: computed.len(),
            unchanged_original_instructions: kept,
            unchanged_source_numeric_nodes: 402,
            unchanged_original_external_loads: 426,
            original_output_composites_retained: 6,
            original_vertex_index_variable: input,
            original_generated_scalar_id: generated,
            new_global_vector_load_id: vector_load,
            new_output_variable: output,
            output_original_scalar_ids: original_scalar_ids,
            original_projection: source.projection.clone(),
            replacements,
            insertions,
            added_definition_ids: add.ids,
            whole_instruction_projection_verified: true,
            original_math_or_control_modified: false,
        },
    ))
}

pub fn compose(sources: &TerrainSources) -> Result<(Artifact, Vec<u8>), ShaderError> {
    let (source, vertex) = terrain::compose(sources)?;
    let (bytes, delta) = wrap(&source, &vertex)?;
    let emitted = compiler::emit_final_spirv(&bytes)?;
    let layout = reflection::reflect(&emitted.module)?;
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&emitted.module)
    .map_err(|e| ShaderError::Validation(format!("diagnostic compute: {e:?}")))?;
    let usage = reflection::entrypoint_resource_usage(&emitted.module, &info)?;
    let abi = Abi::exact();
    if layout.entry_points.len() != 1
        || layout.entry_points[0].stage != "Compute"
        || layout.entry_points[0].workgroup_size != Some([1, 1, 1])
        || !layout.entry_points[0].outputs.is_empty()
    {
        return Err(bad("exact compute execution interface"));
    }
    let output: Vec<_> = layout
        .resources
        .iter()
        .filter(|r| (r.group, r.binding) == (2, 4))
        .collect();
    if output.len() != 1
        || output[0].kind != "storage-buffer-read-write"
        || output[0].runtime_array_stride != Some(4)
        || layout.resources.len() != 7
    {
        return Err(bad("actual output u32 storage and namespace reflection"));
    }
    let compute_sha = sha256(&bytes);
    let key = sha256(
        &serde_json::to_vec(&(
            PROFILE,
            REVISION,
            crate::NAGA_VERSION,
            sources.identities(),
            &source.spirv_sha256,
            &compute_sha,
            &abi,
        ))
        .map_err(|e| bad(&e.to_string()))?,
    );
    let stage =
        "OUR compute wrapper around unchanged original VS+DS projection, not original CS bytecode";
    let precision = "original flags1/precise0; preserve source operations, no unique native FP/backend equivalence theorem";
    let a = Artifact {
        profile: PROFILE.into(),
        revision: REVISION.into(),
        naga_version: crate::NAGA_VERSION.into(),
        static_key: key,
        original_stage_identities: sources.identities(),
        source_vertex_spirv_sha256: source.spirv_sha256,
        source_vertex_wgsl_sha256: source.wgsl_sha256,
        compute_spirv_sha256: compute_sha,
        wgsl_sha256: sha256(emitted.wgsl.as_bytes()),
        wgsl: emitted.wgsl,
        abi,
        layout,
        entrypoint_used_resources: usage,
        delta,
        diagnostic_execution_stage: stage.into(),
        original_stages_relabelled: false,
        source_refactoring_allowed: source.refactoring_allowed,
        source_precision_qualification: precision.into(),
        shader_or_world_ready: false,
        gpu_numerical_parity_proved: false,
    };
    Ok((a, bytes))
}
/// Canonical source rederivation validates actual SPIR-V, text, report and ABI;
/// self-rehashed WGSL/metadata never substitutes for original-source linkage.
pub fn validate(
    sources: &TerrainSources,
    artifact: &Artifact,
    bytes: &[u8],
) -> Result<(), ShaderError> {
    let (expected, canonical) = compose(sources)?;
    if bytes != canonical
        || serde_json::to_vec(artifact).map_err(|e| bad(&e.to_string()))?
            != serde_json::to_vec(&expected).map_err(|e| bad(&e.to_string()))?
    {
        return Err(bad(
            "canonical source-to-wrapper artifact/module/WGSL/ABI identity",
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "terrain_compute_tests.rs"]
mod tests;
