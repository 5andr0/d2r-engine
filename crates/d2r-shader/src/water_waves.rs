//! Strict retained Waves26 diagnostic. Every admitted NULL view is explicit;
//! this is not a current opaque scene, a zero resource, or a gameplay default.
use crate::{
    ShaderError,
    compiler::{OriginalProfile, Stage},
    lower::{Instruction, parse},
    null_srv::{NullSrvFixture, NullSrvReport},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub const PROFILE_ID: &str = "original-water0-waves26-isolated-v1";
pub const REVISION: &str = "waves26-strict-null-images-and-buffers-v1";
pub const REMAP_REVISION: &str = "vkd3d2.1-waves26-water-stage-cbv0-srv32-sampler128-uav160-v1";
pub const HOST_SHA: &str = "b58166b9751741745c12695d8f5b4e32099239799d63532e406b52ccf4efac1a";
pub const IMAGE_SLOTS: [u32; 9] = [33, 39, 40, 43, 44, 45, 46, 47, 48];
pub fn profile(stage: Stage) -> OriginalProfile {
    let mut p = crate::water::profile(stage);
    p.identity = PROFILE_ID.into();
    p
}
pub fn is_profile(p: &OriginalProfile) -> bool {
    let mut q = p.clone();
    q.identity = crate::water::PROFILE_ID.into();
    p.identity == PROFILE_ID && crate::water::is_water(&q)
}
pub fn expected_spirv(stage: Stage) -> &'static str {
    match stage {
        Stage::Vertex => "170edce9aa296f9e26776570f7e961511169d71ab1817f5bc281083a1a29a99e",
        Stage::Fragment => "9c12f9b343aa1b8d9ee4a93834b8d23678360544bbf23f6cb07593a9f3d15480",
    }
}
pub fn expected_lowered(stage: Stage) -> &'static str {
    match stage {
        Stage::Vertex => "4760aeaee2ad6c91111ca03b682f95c6de8c293530ded6f3ea59c72c1492e5b1",
        Stage::Fragment => "86f62bc7d4707e16aed9807913dccb87f4f71e9575a890706b1dcc3464614f8f",
    }
}
fn bad(s: &str) -> ShaderError {
    ShaderError::Unsupported(format!("strict Waves26: {s}"))
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NullBuffer {
    pub profile: String,
    pub original_dxbc_sha256: String,
    pub group: u32,
    pub binding: u32,
    pub original_register: String,
    pub api: String,
    pub resource_is_null: bool,
    pub format: String,
    pub first_element: u64,
    pub num_elements: u32,
    pub structure_byte_stride: u32,
    pub flags: u32,
    pub shader_component_mapping: u32,
    pub host_provenance_sha256: String,
    pub revision: String,
}
impl NullBuffer {
    pub fn validate(&self) -> Result<(), ShaderError> {
        let slot = self
            .binding
            .checked_sub(32)
            .ok_or_else(|| bad("buffer namespace"))?;
        let (format, stride) = match slot {
            4 => ("UNKNOWN", 4),
            5 => ("UNKNOWN", 1024),
            8 => ("R32G32B32A32_FLOAT", 0),
            _ => return Err(bad("buffer slot")),
        };
        if self.profile != PROFILE_ID
            || self.original_dxbc_sha256 != profile(Stage::Fragment).dxbc_sha256
            || self.group != 1
            || self.original_register != format!("ps:t{slot}")
            || self.api != "D3D12-descriptor-table-null-SRV"
            || !self.resource_is_null
            || self.format != format
            || self.first_element != 0
            || self.num_elements != 1
            || self.structure_byte_stride != stride
            || self.flags != 0
            || self.shader_component_mapping != 5768
            || self.host_provenance_sha256 != HOST_SHA
            || self.revision != REVISION
        {
            return Err(bad("exact typed NULL buffer descriptor"));
        }
        Ok(())
    }
}
pub fn validate_image(f: &NullSrvFixture) -> Result<(), ShaderError> {
    let slot = f
        .binding
        .checked_sub(32)
        .ok_or_else(|| bad("image namespace"))?;
    let dim = match slot {
        33 => "TextureCube",
        39 | 40 => "Texture2DArray",
        43 | 44 => "Texture2D",
        45..=48 => "Texture3D",
        _ => return Err(bad("image slot")),
    };
    if f.profile != PROFILE_ID
        || f.original_dxbc_sha256 != profile(Stage::Fragment).dxbc_sha256
        || f.group != 1
        || f.original_register != format!("ps:t{slot}")
        || f.api != "D3D12-descriptor-table-null-SRV"
        || !f.resource_is_null
        || f.dimension != dim
        || f.format != "R32G32B32A32_FLOAT"
        || f.array_layers != if matches!(slot, 39 | 40) { 1 } else { 0 }
        || f.mip_levels != 1
        || f.first_array_slice != 0
        || f.most_detailed_mip != 0
        || f.shader_component_mapping != 5768
        || f.plane_slice != 0
        || f.resource_min_lod_clamp_bits != 0
        || f.accepted_host_provenance_sha256 != HOST_SHA
        || f.rule_revision != REVISION
    {
        return Err(bad("exact typed NULL image descriptor"));
    }
    Ok(())
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Inputs {
    pub revision: String,
    pub host_profile: String,
    pub stage: Stage,
    pub images: Vec<NullSrvFixture>,
    pub buffers: Vec<NullBuffer>,
}
impl Inputs {
    pub fn validate(&self, stage: Stage) -> Result<(), ShaderError> {
        if self.revision != REVISION
            || self.host_profile != "Waves26-isolated-typed-null-resource-fixture"
            || self.stage != stage
        {
            return Err(bad("host/stage/revision"));
        }
        if stage == Stage::Vertex {
            if !self.images.is_empty() || !self.buffers.is_empty() {
                return Err(bad("vertex NULL capabilities"));
            }
            return Ok(());
        }
        let mut images = vec![];
        for f in &self.images {
            validate_image(f)?;
            images.push(f.binding - 32)
        }
        let mut buffers = vec![];
        for f in &self.buffers {
            f.validate()?;
            buffers.push(f.binding - 32)
        }
        if images != IMAGE_SLOTS || buffers != [4, 5, 8] {
            return Err(bad("complete canonical strict NULL set"));
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZeroFetch {
    pub original_instruction: usize,
    pub original_result: u32,
    pub result_type: u32,
    pub zero_id: u32,
    pub original_buffer: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BufferReport {
    pub input_sha256: String,
    pub output_sha256: String,
    pub operations: Vec<ZeroFetch>,
    pub removed_instructions: Vec<usize>,
    pub capability_removed: Option<u32>,
    pub query_results_invented: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub revision: String,
    pub inputs: Inputs,
    pub input_sha256: String,
    pub output_sha256: String,
    pub images: Vec<NullSrvReport>,
    pub buffers: Option<BufferReport>,
}
// Descriptor/binding values are literals, never image-handle ID uses. Unknown
// actual operations remain conservative; this is not a generic SPIR-V parser.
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
fn buffer_nulls(bytes: &[u8], inputs: &Inputs) -> Result<(Vec<u8>, BufferReport), ShaderError> {
    inputs.validate(Stage::Fragment)?;
    let (mut h, ins) = parse(bytes)?;
    let mut vars = BTreeMap::new();
    let mut loads = BTreeMap::new();
    let mut removed = BTreeSet::new();
    let mut image_types = BTreeSet::new();
    let mut ptr_types = BTreeSet::new();
    for f in &inputs.buffers {
        let targets: Vec<_> = ins
            .iter()
            .filter(|i| {
                i.op == 71 && i.args.len() == 3 && i.args[1] == 33 && i.args[2] == f.binding
            })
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
        let slot = f.binding - 32;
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
    if counts != [(4, 1), (5, 3), (8, 11)].into() {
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
pub fn specialize_images(
    bytes: &[u8],
    p: &OriginalProfile,
    inputs: &Inputs,
) -> Result<(Vec<u8>, Vec<NullSrvReport>), ShaderError> {
    if !is_profile(p) || crate::sha256(bytes) != expected_spirv(p.stage) {
        return Err(bad("exact source/profile"));
    }
    inputs.validate(p.stage)?;
    let mut current = bytes.to_vec();
    let mut images = vec![];
    for f in &inputs.images {
        let (next, r) = crate::null_srv::lower_checked(&current, f)?;
        current = next;
        images.push(r)
    }
    Ok((current, images))
}
pub fn specialize(
    bytes: &[u8],
    p: &OriginalProfile,
    inputs: &Inputs,
) -> Result<(Vec<u8>, Report), ShaderError> {
    let (mut current, images) = specialize_images(bytes, p, inputs)?;
    let buffers = if p.stage == Stage::Fragment {
        let (next, r) = buffer_nulls(&current, inputs)?;
        current = next;
        Some(r)
    } else {
        None
    };
    let report = Report {
        revision: REVISION.into(),
        inputs: inputs.clone(),
        input_sha256: crate::sha256(bytes),
        output_sha256: crate::sha256(&current),
        images,
        buffers,
    };
    Ok((current, report))
}
pub fn convert(
    bytes: &[u8],
    p: &OriginalProfile,
    inputs: &Inputs,
    options: &crate::ConversionOptions,
) -> Result<(crate::ConvertedShader, Vec<u8>), ShaderError> {
    if !options.r32_uint_bindings.is_empty()
        || options.draw_base_instance.is_some()
        || !options.triangle_list_only
    {
        return Err(bad("conversion options"));
    }
    let (current, report) = specialize(bytes, p, inputs)?;
    let (mut a, b) = crate::convert_inner(&current, options, &[], None, true)?;
    let m = naga::front::wgsl::parse_str(&a.wgsl)
        .map_err(|e| ShaderError::Validation(e.to_string()))?;
    a.layout = crate::reflection::reflect(&m)?;
    a.input_sha256 = crate::sha256(bytes);
    a.water_waves_lowering = Some(report);
    Ok((a, b))
}
pub fn validate_identity(i: &crate::cache::CacheIdentity) -> Result<(), ShaderError> {
    let stage = match i.source_stage.as_str() {
        "vs" => Stage::Vertex,
        "ps" => Stage::Fragment,
        _ => return Err(bad("identity stage")),
    };
    let p = profile(stage);
    i.water_waves_inputs
        .as_ref()
        .ok_or_else(|| bad("strict capability absent"))?
        .validate(stage)?;
    if i.source_profile != PROFILE_ID
        || i.original_resource_sha256 != p.resource_sha256
        || i.original_dxbc_sha256 != p.dxbc_sha256
        || i.source_uri != format!("d2rvs://{PROFILE_ID}/{}.dxbc", stage.name())
        || i.translated_spirv_sha256 != expected_spirv(stage)
        || i.descriptor_remap_revision != REMAP_REVISION
        || !i.typed_buffer_views.is_empty()
        || i.null_srv_fixture.is_some()
        || !i.additional_null_srv_fixtures.is_empty()
        || i.water_inputs.is_some()
        || i.lut_storage_view.is_some()
        || i.display_register_revision.is_some()
        || i.fluid_domain.is_some()
        || i.fluid_lowering_revision.is_some()
        || !i.options.r32_uint_bindings.is_empty()
        || i.options.draw_base_instance.is_some()
        || !i.options.triangle_list_only
    {
        return Err(bad("complete source/cache/domain identity"));
    }
    Ok(())
}
pub fn validate_artifact(
    i: &crate::cache::CacheIdentity,
    a: &crate::ConvertedShader,
    b: &[u8],
) -> Result<(), ShaderError> {
    validate_identity(i)?;
    let inputs = i
        .water_waves_inputs
        .as_ref()
        .ok_or_else(|| bad("inputs"))?;
    let r = a
        .water_waves_lowering
        .as_ref()
        .ok_or_else(|| bad("report"))?;
    let value = serde_json::to_value(r).map_err(|e| ShaderError::Invalid(e.to_string()))?;
    let hash = crate::sha256(
        &serde_json::to_vec(&value).map_err(|e| ShaderError::Invalid(e.to_string()))?,
    );
    let expected = match inputs.stage {
        Stage::Vertex => "f60da49577311d1a1f4b6e0c05f4d0b747e2a52e456655059aea0f3fb7ca6dab",
        Stage::Fragment => "4e61991c6144e11b6b40b407b7dd82511a604a7050377917599bc0f1ab793daf",
    };
    if r.inputs != *inputs
        || hash != expected
        || crate::sha256(b) != expected_lowered(inputs.stage)
        || a.lowered_sha256 != expected_lowered(inputs.stage)
        || a.integer_legalization.floating_instructions_changed != 0
    {
        return Err(bad("exact full specialization report/program"));
    }
    Ok(())
}
