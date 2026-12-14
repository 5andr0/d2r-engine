//! Exact original Water VS/PS profiles. Material/frame inputs are supplied by
//! the caller; this module does not construct missing resources or constants.
use crate::{
    ShaderError,
    compiler::{OriginalProfile, Stage},
};
use serde::{Deserialize, Serialize};
pub const PROFILE_ID: &str = "original-water0-v1";
pub const REMAP_REVISION: &str = "vkd3d2.1-water-stage-cbv0-srv32-sampler128-uav160-v1";
pub const INPUT_REVISION: &str = "source-water45-explicit-null-lightviews-v1";
pub const HOST_PROVENANCE: &str =
    "b3838a1c7e6e2e87af56c7b0fc27feba7c058df29b2961903e29afdeed7d6f55";
pub const NULL_SLOTS: [u32; 8] = [33, 39, 40, 44, 45, 46, 47, 48];
pub fn expected_spirv(stage: Stage) -> &'static str {
    match stage {
        Stage::Vertex => "13908fc63193a4bb2de6f6d87e02738afbbe7d9211836232d63b0b20224d32fa",
        Stage::Fragment => "15208c1d588144ce2fde5ece3d8d06c49be294cb853557370938a76de1852dec",
    }
}
pub fn profile(stage: Stage) -> OriginalProfile {
    let (file, resource, resource_bytes, byte_count, dxbc, descriptor_count) = match stage {
        Stage::Vertex => (
            "vs_water_v.bin",
            "636022a6091d00606a68eeedb833401e597ae1d34de2eaff0743939cb647f1fe",
            15476,
            15240,
            "d189aecafe708b4d120a71a7bec1527b662e159db49e761f7dc30e68fd07058a",
            8,
        ),
        Stage::Fragment => (
            "ps_water_p.bin",
            "b543ca848f5eb7aa1d323b8b9f047b5530ae99a81583b561266414c1e4dba47d",
            52440,
            52204,
            "c3ac426052a491b82f909e73f22ef04f327c7dec1c7230dd614eff2ff3246f27",
            32,
        ),
    };
    OriginalProfile {
        identity: PROFILE_ID.into(),
        stage,
        path: format!("data/hd/shaders/{file}"),
        resource_sha256: resource.into(),
        resource_bytes,
        offset: 236,
        byte_count,
        dxbc_sha256: dxbc.into(),
        descriptor_count,
    }
}
pub fn is_water(p: &OriginalProfile) -> bool {
    let q = profile(p.stage);
    p.identity == q.identity
        && p.path == q.path
        && p.resource_sha256 == q.resource_sha256
        && p.resource_bytes == q.resource_bytes
        && p.offset == q.offset
        && p.byte_count == q.byte_count
        && p.dxbc_sha256 == q.dxbc_sha256
        && p.descriptor_count == q.descriptor_count
}
/// Exact retained SourceWater45 constructor view sizes, not an inferred live
/// descriptor. SourceLightGrid26 may override these in other host contexts.
pub fn source_views() -> Vec<crate::typed_buffer::StorageView> {
    use crate::typed_buffer::{StorageView, ViewFormat};
    [
        (4, ViewFormat::RawUintX, 1, 4, 4),
        (5, ViewFormat::RawUintX, 1, 1024, 1024),
        (8, ViewFormat::Float4, 4, 16, 64),
    ]
    .into_iter()
    .map(|(slot, format, count, stride, bytes)| StorageView {
        group: 1,
        binding: 32 + slot,
        original_register: format!("ps:t{slot}"),
        format,
        source_first_element: 0,
        source_num_elements: count,
        source_stride_bytes: stride,
        source_resource_bytes: bytes,
    })
    .collect()
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WaterInputs {
    pub revision: String,
    pub host_profile: String,
    pub stage: Stage,
    pub views: Vec<crate::typed_buffer::StorageView>,
    pub null_images: Vec<crate::null_srv::NullSrvFixture>,
}
fn bad(s: &str) -> ShaderError {
    ShaderError::Unsupported(format!("exact Water: {s}"))
}
pub fn validate_null(f: &crate::null_srv::NullSrvFixture) -> Result<(), ShaderError> {
    let slot = f
        .binding
        .checked_sub(32)
        .ok_or_else(|| bad("null namespace"))?;
    let dim = match slot {
        33 => "TextureCube",
        39 | 40 => "Texture2DArray",
        44 => "Texture2D",
        45..=48 => "Texture3D",
        _ => return Err(bad("null slot")),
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
        || f.accepted_host_provenance_sha256 != HOST_PROVENANCE
        || f.rule_revision != INPUT_REVISION
    {
        return Err(bad(
            "explicit SourceWater45 null descriptor/provenance required",
        ));
    }
    Ok(())
}
impl WaterInputs {
    pub fn validate(&self, stage: Stage) -> Result<(), ShaderError> {
        if self.revision != INPUT_REVISION
            || self.host_profile != "SourceWater45-constructor-light-views-explicit-null"
            || self.stage != stage
        {
            return Err(bad("host profile/revision/stage"));
        }
        if stage == Stage::Vertex {
            if !self.views.is_empty() || !self.null_images.is_empty() {
                return Err(bad("vertex capabilities"));
            }
            return Ok(());
        }
        if self.views != source_views() {
            return Err(bad(
                "explicit SourceWater45 light views; grid overrides unsupported",
            ));
        }
        let mut slots = vec![];
        for n in &self.null_images {
            validate_null(n)?;
            slots.push(n.binding - 32)
        }
        if slots != NULL_SLOTS {
            return Err(bad("complete canonical explicit null set required"));
        }
        Ok(())
    }
}
pub fn convert(
    bytes: &[u8],
    p: &OriginalProfile,
    inputs: &WaterInputs,
    options: &crate::ConversionOptions,
) -> Result<(crate::ConvertedShader, Vec<u8>), ShaderError> {
    if !is_water(p)
        || crate::sha256(bytes) != expected_spirv(p.stage)
        || !options.r32_uint_bindings.is_empty()
        || options.draw_base_instance.is_some()
        || !options.triangle_list_only
    {
        return Err(bad("source/profile/options"));
    }
    let (current, reports) = specialize_null_images(bytes, p, inputs)?;
    let (mut a, b) = crate::convert_inner(&current, options, &inputs.views, None, true)?;
    // Canonical public layout describes the emitted/validated WGSL. Naga adds
    // Perspective/Center to vertex input declarations on WGSL reparse, although
    // interpolation has no effect on a vertex-buffer input. Original SPIR-V
    // declarations remain preserved independently; no program/type rewrite here.
    let module = naga::front::wgsl::parse_str(&a.wgsl)
        .map_err(|e| ShaderError::Validation(e.to_string()))?;
    a.layout = crate::reflection::reflect(&module)?;
    for view in &inputs.views {
        let r = a
            .layout
            .resources
            .iter_mut()
            .find(|r| r.group == view.group && r.binding == view.binding)
            .ok_or_else(|| bad("typed view reflection absent"))?;
        r.source_view_format = Some(format!("{:?}", view.format));
    }
    a.input_sha256 = crate::sha256(bytes);
    a.water_null_lowerings = reports;
    Ok((a, b))
}
/// Exact original source plus complete explicit host capability; useful for
/// independent instruction projection, not a generic missing-image fallback.
pub fn specialize_null_images(
    bytes: &[u8],
    p: &OriginalProfile,
    inputs: &WaterInputs,
) -> Result<(Vec<u8>, Vec<crate::null_srv::NullSrvReport>), ShaderError> {
    if !is_water(p) || crate::sha256(bytes) != expected_spirv(p.stage) {
        return Err(bad("specialization source/profile"));
    }
    inputs.validate(p.stage)?;
    let mut current = bytes.to_vec();
    let mut reports = vec![];
    for fixture in &inputs.null_images {
        let (next, r) = crate::null_srv::lower_checked(&current, fixture)?;
        current = next;
        reports.push(r)
    }
    Ok((current, reports))
}
pub fn expected_lowered(stage: Stage) -> &'static str {
    match stage {
        Stage::Vertex => "0c6373ed5c59fbd2cbe49b5705c60650f3c61985d57ba45ffbc3e10e92f2eff4",
        Stage::Fragment => "959e03d70de5a90f5240c5cd94bd3b81d4669f4a5bffa3716f58454826f1b345",
    }
}
pub fn validate_identity(i: &crate::cache::CacheIdentity) -> Result<(), ShaderError> {
    let stage = match i.source_stage.as_str() {
        "vs" => Stage::Vertex,
        "ps" => Stage::Fragment,
        _ => return Err(bad("stage")),
    };
    let p = profile(stage);
    let inputs = i
        .water_inputs
        .as_ref()
        .ok_or_else(|| bad("explicit inputs absent"))?;
    inputs.validate(stage)?;
    if i.source_profile != p.identity
        || i.original_resource_sha256 != p.resource_sha256
        || i.original_dxbc_sha256 != p.dxbc_sha256
        || i.source_uri != format!("d2rvs://{PROFILE_ID}/{}.dxbc", stage.name())
        || i.translated_spirv_sha256 != expected_spirv(stage)
        || i.descriptor_remap_revision != REMAP_REVISION
        || i.typed_buffer_views != inputs.views
        || i.null_srv_fixture.is_some()
        || !i.additional_null_srv_fixtures.is_empty()
        || i.lut_storage_view.is_some()
        || i.display_register_revision.is_some()
        || i.fluid_domain.is_some()
        || i.fluid_lowering_revision.is_some()
        || !i.options.r32_uint_bindings.is_empty()
        || i.options.draw_base_instance.is_some()
        || !i.options.triangle_list_only
    {
        return Err(bad("source/cache/input admission"));
    }
    Ok(())
}
pub fn validate_artifact(
    i: &crate::cache::CacheIdentity,
    a: &crate::ConvertedShader,
    bytes: &[u8],
) -> Result<(), ShaderError> {
    validate_identity(i)?;
    let stage = i.water_inputs.as_ref().ok_or_else(|| bad("inputs"))?.stage;
    if crate::sha256(bytes) != expected_lowered(stage)
        || a.lowered_sha256 != expected_lowered(stage)
        || a.integer_legalization.floating_instructions_changed != 0
    {
        return Err(bad("exact converted program"));
    }
    match stage {
        Stage::Vertex => {
            if !a.water_null_lowerings.is_empty() {
                return Err(bad("vertex reports"));
            }
        }
        Stage::Fragment => {
            let value = serde_json::to_value(&a.water_null_lowerings)
                .map_err(|e| ShaderError::Invalid(e.to_string()))?;
            let encoded =
                serde_json::to_vec(&value).map_err(|e| ShaderError::Invalid(e.to_string()))?;
            if crate::sha256(&encoded)
                != "4ba3f49cde61fd67c8181df7536264ce7a95fcaefe377d4d45c364fe485699a8"
            {
                return Err(bad("complete exact null operation reports"));
            }
        }
    }
    Ok(())
}
