//! Exact NativeTerrain08 diagnostic NULL semantics, never a live scene fallback.
//! Reuses the reviewed closed-fetch transport algorithm without changing Waves26.
use crate::water_waves::{BufferReport, ZeroFetch};
use crate::{
    ShaderError,
    lower::{Instruction, parse},
    terrain::{OriginalTerrainStage, StageProfile, TerrainSources},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
pub const REVISION: &str = "terrain-native08-owned-packet-null-buffers-shadow39-v1";
pub const RAW_PIXEL_SHA: &str = "14d245cf89588239388d2e4f4b42ff6a2b32273cb8e13f40b7723bd1927f0c96";
pub const HOST_SHA: &str = "dc16a4da9125e8bbe9fe3b8b0e739f808a5b88ee3fb79bb65006830e0ad5fce7";
pub const PACKET_SHA: &str = "d218af725c1803b13cf40770b3be513eecb9be3896e09556ad8f6abfe55f7d54";
fn bad(s: &str) -> ShaderError {
    ShaderError::Unsupported(format!("NativeTerrain08 NULL domain: {s}"))
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NativeInputSummary {
    pub revision: String,
    pub packet_sha256: String,
    pub host_sha256: String,
    pub stages: Vec<StageProfile>,
    pub width: u32,
    pub height: u32,
    pub vertices: u32,
    pub retained_part_indices: u32,
    pub bank_offset: usize,
    pub vertex_offset: usize,
    pub index_offset: usize,
    pub final_ps_image_overrides: Vec<u32>,
    pub source_or_world_authority: bool,
}
/// Actual immutable data/source witness. No Deserialize/Default/summary constructor.
pub struct NativeTerrainInputs {
    packet: Arc<[u8]>,
    host: Arc<[u8]>,
    summary: NativeInputSummary,
}
struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}
impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], ShaderError> {
        let end = self
            .at
            .checked_add(n)
            .ok_or_else(|| bad("packet range overflow"))?;
        let b = self
            .b
            .get(self.at..end)
            .ok_or_else(|| bad("packet truncation"))?;
        self.at = end;
        Ok(b)
    }
    fn u32(&mut self) -> Result<u32, ShaderError> {
        Ok(u32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, ShaderError> {
        Ok(u64::from_le_bytes(self.bytes(8)?.try_into().unwrap()))
    }
}
impl NativeTerrainInputs {
    pub fn seal(
        packet: Arc<[u8]>,
        host: Arc<[u8]>,
        sources: &TerrainSources,
    ) -> Result<Self, ShaderError> {
        if packet.len() != 213041584
            || crate::sha256(&packet) != PACKET_SHA
            || host.len() != 18344
            || crate::sha256(&host) != HOST_SHA
        {
            return Err(bad("actual exact packet/host-source bytes and version"));
        }
        let mut r = Reader { b: &packet, at: 0 };
        if r.bytes(8)? != b"TRNP0801" {
            return Err(bad("packet caller"));
        }
        let width = r.u32()?;
        let height = r.u32()?;
        let vertices = r.u32()?;
        let indices = r.u32()?;
        if (width, height, vertices, indices) != (960, 540, 121, 600) {
            return Err(bad("coherent retained part/frame domain"));
        }
        let bank_offset = r.at;
        r.bytes(28 * 1536)?;
        let vertex_offset = r.at;
        r.bytes(vertices as usize * 28)?;
        let index_offset = r.at;
        for _ in 0..indices {
            if r.u32()? >= vertices {
                return Err(bad("original part index bound"));
            }
        }
        let count = r.u32()?;
        if count != 4 {
            return Err(bad("retained post-load image override count"));
        }
        let mut overrides = vec![];
        for _ in 0..count {
            let stage = r.u32()?;
            let slot = r.u32()?;
            let kind = r.u32()?;
            let w = r.u32()?;
            let h = r.u32()?;
            let layers = r.u32()?;
            let mips = r.u32()?;
            let _format = r.u32()?;
            if !(1..=3).contains(&stage)
                || slot >= 64
                || ![2, 3, 6].contains(&kind)
                || w == 0
                || w > 8192
                || h == 0
                || h > 8192
                || layers == 0
                || layers > 256
                || mips == 0
                || mips > 14
            {
                return Err(bad("actual image override header"));
            }
            if stage & 2 != 0 {
                if [4, 5, 8, 39].contains(&slot) {
                    return Err(bad("NULL buffer/shadow replaced by packet"));
                }
                overrides.push(slot)
            }
            let n = if kind == 3 { mips } else { layers * mips };
            for _ in 0..n {
                let bytes = usize::try_from(r.u64()?).map_err(|_| bad("subresource size"))?;
                r.bytes(bytes)?;
            }
        }
        overrides.sort();
        if overrides != [34, 35, 36, 37] || r.at != packet.len() {
            return Err(bad("complete actual final view/packet walk"));
        }
        let summary = NativeInputSummary {
            revision: REVISION.into(),
            packet_sha256: PACKET_SHA.into(),
            host_sha256: HOST_SHA.into(),
            stages: sources.identities(),
            width,
            height,
            vertices,
            retained_part_indices: indices,
            bank_offset,
            vertex_offset,
            index_offset,
            final_ps_image_overrides: overrides,
            source_or_world_authority: false,
        };
        Ok(Self {
            packet,
            host,
            summary,
        })
    }
    pub fn summary(&self) -> &NativeInputSummary {
        &self.summary
    }
    fn validate(&self) -> Result<(), ShaderError> {
        if self.packet.len() != 213041584
            || self.host.len() != 18344
            || self.summary.revision != REVISION
            || self.summary.stages
                != OriginalTerrainStage::ALL
                    .into_iter()
                    .map(crate::terrain::profile)
                    .collect::<Vec<_>>()
        {
            return Err(bad("sealed exact caller/source version"));
        }
        Ok(())
    }
}

fn id_positions(i: &Instruction) -> Vec<usize> {
    match i.op {
        5 | 8 | 71 | 72 => vec![0],
        43 => vec![0],
        17 | 11 | 7 => vec![],
        12 => (0..i.args.len()).filter(|x| *x != 3).collect(),
        79 => (0..4.min(i.args.len())).collect(),
        81 => (0..3.min(i.args.len())).collect(),
        _ => (0..i.args.len()).collect(),
    }
}
fn buffer_nulls(
    bytes: &[u8],
    inputs: &NativeTerrainInputs,
) -> Result<(Vec<u8>, BufferReport), ShaderError> {
    inputs.validate()?;
    if crate::sha256(bytes) != RAW_PIXEL_SHA {
        return Err(bad("actual original Terrain pixel source"));
    }
    let (mut h, ins) = parse(bytes)?;
    let mut vars = BTreeMap::new();
    let mut loads = BTreeMap::new();
    let mut removed = BTreeSet::new();
    let mut image_types = BTreeSet::new();
    let mut ptr_types = BTreeSet::new();
    for binding in [36, 37, 40] {
        let targets: Vec<_> = ins
            .iter()
            .filter(|i| i.op == 71 && i.args.len() == 3 && i.args[1] == 33 && i.args[2] == binding)
            .map(|i| i.args[0])
            .filter(|v| ins.iter().any(|i| i.op == 71 && i.args == [*v, 34, 1]))
            .collect();
        if targets.len() != 1 {
            return Err(bad("buffer binding"));
        }
        let var = targets[0];
        let (n, v) = ins
            .iter()
            .enumerate()
            .find(|(_, i)| i.op == 59 && i.args[1] == var)
            .ok_or_else(|| bad("buffer variable"))?;
        if v.args.len() != 3 || v.args[2] != 0 {
            return Err(bad("buffer storage/initializer"));
        }
        let ptr = ins
            .iter()
            .find(|i| i.op == 32 && i.args[0] == v.args[0])
            .ok_or_else(|| bad("buffer pointer"))?;
        if ptr.args.len() != 3 || ptr.args[1] != 0 {
            return Err(bad("buffer pointer storage"));
        }
        let ty = ins
            .iter()
            .find(|i| i.op == 25 && i.args[0] == ptr.args[2])
            .ok_or_else(|| bad("buffer image type"))?;
        if ty.args.len() != 8 || ty.args[2..] != [5, 2, 0, 0, 1, 0] {
            return Err(bad("sampled Buffer exact declaration"));
        }
        let scalar = ins
            .iter()
            .find(|i| i.args.first() == Some(&ty.args[1]) && matches!(i.op, 21 | 22))
            .ok_or_else(|| bad("buffer scalar"))?;
        let slot = binding - 32;
        if (slot == 8 && scalar.args != [scalar.args[0], 32])
            || (slot != 8 && scalar.args != [scalar.args[0], 32, 0])
        {
            return Err(bad("buffer scalar format"));
        }
        removed.insert(n);
        vars.insert(var, slot);
        ptr_types.insert(ptr.args[0]);
        image_types.insert(ty.args[0]);
        for (n, i) in ins.iter().enumerate() {
            if i.op == 61 && i.args.len() == 3 && i.args[2] == var {
                if i.args[0] != ty.args[0] {
                    return Err(bad("buffer image load type"));
                }
                loads.insert(i.args[1], var);
                removed.insert(n);
            }
        }
    }
    if vars.len() != 3 {
        return Err(bad("exact three buffer variables"));
    }
    let mut zero_by_type = BTreeMap::new();
    let mut replacements = BTreeMap::new();
    let mut operations = vec![];
    let mut next = h[3];
    let mut counts = BTreeMap::<u32, usize>::new();
    for (n, i) in ins.iter().enumerate() {
        if i.op == 95 && i.args.len() >= 3 && loads.contains_key(&i.args[2]) {
            if i.args.len() != 4 {
                return Err(bad("fetch operand/query form"));
            }
            let var = loads[&i.args[2]];
            let ty = ins
                .iter()
                .find(|t| t.op == 23 && t.args[0] == i.args[0])
                .ok_or_else(|| bad("fetch result vector"))?;
            if ty.args.len() != 3 || ty.args[2] != 4 {
                return Err(bad("fetch result width"));
            }
            let zero = *zero_by_type.entry(i.args[0]).or_insert_with(|| {
                let x = next;
                next += 1;
                x
            });
            replacements.insert(n, Instruction::new(83, vec![i.args[0], i.args[1], zero]));
            operations.push(ZeroFetch {
                original_instruction: n,
                original_result: i.args[1],
                result_type: i.args[0],
                zero_id: zero,
                original_buffer: var,
            });
            *counts.entry(vars[&var]).or_default() += 1
        }
    }
    if counts != [(4, 1), (5, 4), (8, 18)].into() {
        return Err(bad("exact per-buffer fetch counts"));
    }
    for (n, i) in ins.iter().enumerate() {
        if matches!(i.op, 25 | 32) && image_types.contains(&i.args[0])
            || i.op == 32 && ptr_types.contains(&i.args[0])
        {
            removed.insert(n);
            continue;
        }
        if matches!(i.op, 5 | 71) && vars.contains_key(&i.args[0]) {
            if i.op == 71 && (i.args.len() != 3 || !matches!(i.args[1], 33 | 34)) {
                return Err(bad("buffer decoration"));
            }
            removed.insert(n);
            continue;
        }
        for at in id_positions(i) {
            let id = i.args[at];
            if vars.contains_key(&id) {
                if !((i.op == 59 && at == 1) || (i.op == 61 && at == 2)) {
                    return Err(bad("buffer alias/escape/query"));
                }
            } else if loads.contains_key(&id)
                && !((i.op == 61 && at == 1)
                    || (i.op == 95 && at == 2 && replacements.contains_key(&n)))
            {
                return Err(bad("buffer loaded-handle alias/query"));
            }
        }
    }
    // All sampled Buffer declarations must be this complete closed set. Never
    // erase a capability while another buffer image/type alias still needs it.
    if ins
        .iter()
        .any(|i| i.op == 25 && i.args.get(2) == Some(&5) && !image_types.contains(&i.args[0]))
    {
        return Err(bad("unadmitted Buffer image type"));
    }
    for (n, i) in ins.iter().enumerate() {
        if i.op == 17 && i.args == [46] {
            removed.insert(n);
        }
    }
    let mut words = h.clone();
    words[3] = next;
    let mut inserted = false;
    for (n, i) in ins.iter().enumerate() {
        if i.op == 54 && !inserted {
            for (&ty, &zero) in &zero_by_type {
                Instruction::new(46, vec![ty, zero]).emit(&mut words)
            }
            inserted = true
        }
        if removed.contains(&n) {
            continue;
        }
        if let Some(r) = replacements.get(&n) {
            r.emit(&mut words)
        } else {
            i.emit(&mut words)
        }
    }
    if !inserted {
        return Err(bad("function body"));
    }
    let output: Vec<u8> = words.into_iter().flat_map(u32::to_le_bytes).collect();
    h.clear();
    let report = BufferReport {
        input_sha256: crate::sha256(bytes),
        output_sha256: crate::sha256(&output),
        operations,
        removed_instructions: removed.into_iter().collect(),
        capability_removed: Some(46),
        query_results_invented: false,
    };
    Ok((output, report))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RequiredNullReport {
    pub revision: String,
    pub inputs: NativeInputSummary,
    pub input_sha256: String,
    pub output_sha256: String,
    pub buffers: BufferReport,
    pub shadow39: crate::null_srv::NullSrvReport,
    pub other_resource_admission: bool,
}
/// Validate only exact SourceTerrain08 descriptor facts. The public operation
/// additionally requires the actual-data witness; this summary is not authority.
pub(crate) fn validate_null(f: &crate::null_srv::NullSrvFixture) -> Result<(), ShaderError> {
    if f.profile != crate::terrain::PIXEL_PROFILE
        || f.original_dxbc_sha256 != crate::terrain::fragment_profile().dxbc_sha256
        || f.group != 1
        || f.binding != 71
        || f.original_register != "ps:t39"
        || f.api != "D3D12-descriptor-table-null-SRV"
        || !f.resource_is_null
        || f.dimension != "Texture2DArray"
        || f.format != "R32G32B32A32_FLOAT"
        || f.array_layers != 1
        || f.mip_levels != 1
        || f.first_array_slice != 0
        || f.most_detailed_mip != 0
        || f.shader_component_mapping != 5768
        || f.plane_slice != 0
        || f.resource_min_lod_clamp_bits != 0
        || f.accepted_host_provenance_sha256 != HOST_SHA
        || f.rule_revision != REVISION
    {
        return Err(bad("exact Native08 typed NULL39 descriptor/provenance"));
    }
    Ok(())
}
fn shadow_fixture() -> crate::null_srv::NullSrvFixture {
    crate::null_srv::NullSrvFixture {
        profile: crate::terrain::PIXEL_PROFILE.into(),
        original_dxbc_sha256: crate::terrain::fragment_profile().dxbc_sha256,
        group: 1,
        binding: 71,
        original_register: "ps:t39".into(),
        api: "D3D12-descriptor-table-null-SRV".into(),
        resource_is_null: true,
        dimension: "Texture2DArray".into(),
        format: "R32G32B32A32_FLOAT".into(),
        array_layers: 1,
        mip_levels: 1,
        first_array_slice: 0,
        most_detailed_mip: 0,
        shader_component_mapping: 5768,
        plane_slice: 0,
        resource_min_lod_clamp_bits: 0,
        accepted_host_provenance_sha256: HOST_SHA.into(),
        rule_revision: REVISION.into(),
    }
}
pub fn lower_required_nulls(
    bytes: &[u8],
    inputs: &NativeTerrainInputs,
) -> Result<(Vec<u8>, RequiredNullReport), ShaderError> {
    inputs.validate()?;
    let (b, buffers) = buffer_nulls(bytes, inputs)?;
    let fixture = shadow_fixture();
    validate_null(&fixture)?;
    let (b, shadow39) = crate::null_srv::lower_checked(&b, &fixture)?;
    let report = RequiredNullReport {
        revision: REVISION.into(),
        inputs: inputs.summary.clone(),
        input_sha256: crate::sha256(bytes),
        output_sha256: crate::sha256(&b),
        buffers,
        shadow39,
        other_resource_admission: false,
    };
    Ok((b, report))
}
