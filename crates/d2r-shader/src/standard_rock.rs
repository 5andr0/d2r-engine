//! Exact original Standard rock VS/PS profiles. Material/frame inputs are supplied by
//! the caller; this module does not construct missing resources or constants.
use crate::{
    ShaderError,
    compiler::{OriginalProfile, Stage},
};
use serde::{Deserialize, Serialize};
pub const PROFILE_ID: &str = "standard-rock0-source-profile-v1";
pub const REMAP_REVISION: &str = "vkd3d2.1-standardrock-stage-cbv0-srv32-sampler128-uav160-v1";
pub const INPUT_REVISION: &str = "standard-rock-sourcebank45-explicit-null39-unit-view-isnan-v2";
pub const HOST_PROVENANCE: &str =
    "21007827dddb55b6876967ba355139956ce450442caafe9032451e0f3a0b789f";
pub const NULL_SLOTS: [u32; 1] = [39];
pub fn expected_spirv(stage: Stage) -> &'static str {
    match stage {
        Stage::Vertex => "2fb59f02e150284a9ec31543eabe00d62b57d88a1d498ff3e5c626171a96c924",
        Stage::Fragment => "5a6708252edd85864777b36278edabf72514e8c2468c3c44c45d2fbfaec07afd",
    }
}
pub fn profile(stage: Stage) -> OriginalProfile {
    let (file, resource, resource_bytes, byte_count, dxbc, descriptor_count) = match stage {
        Stage::Vertex => (
            "vs_models_v.bin",
            "9cedad26a9cbdafad11f960a624842cd526914b0d612c5cca27fc3c463f5c555",
            31684,
            1440,
            "86f4e86f236d3c5ae512733c3d54e319f08e6c8c299057eebbb3b6708e262340",
            2,
        ),
        Stage::Fragment => (
            "ps_models_p.bin",
            "af7daf1fd88d3e76460e2a22e497eedcd3e4a4e94299654b21bcf717196d958a",
            12012288,
            57752,
            "7a396f77cfddbd13aec8f29a33bc1a3262a557fca37dcb8ada0fa97458b5fd1d",
            34,
        ),
    };
    OriginalProfile {
        identity: PROFILE_ID.into(),
        stage,
        path: format!("data/hd/shaders/{file}"),
        resource_sha256: resource.into(),
        resource_bytes,
        offset: if stage == Stage::Vertex { 400 } else { 1360 },
        byte_count,
        dxbc_sha256: dxbc.into(),
        descriptor_count,
    }
}
pub fn is_standard_rock(p: &OriginalProfile) -> bool {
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
/// Exact retained SourceBank explicit unit-record view sizes, not an inferred live
/// descriptor. SourceLightGrid26 may override these in other host contexts.
pub fn unit_record_views() -> Vec<crate::typed_buffer::StorageView> {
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
pub struct Inputs {
    pub revision: String,
    pub host_profile: String,
    pub stage: Stage,
    pub views: Vec<crate::typed_buffer::StorageView>,
    pub null_images: Vec<crate::null_srv::NullSrvFixture>,
}
fn bad(s: &str) -> ShaderError {
    ShaderError::Unsupported(format!("exact Standard rock: {s}"))
}
pub fn validate_null(f: &crate::null_srv::NullSrvFixture) -> Result<(), ShaderError> {
    let slot = f
        .binding
        .checked_sub(32)
        .ok_or_else(|| bad("null namespace"))?;
    let dim = match slot {
        39 => "Texture2DArray",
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
        || f.array_layers != 1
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
            "explicit SourceBank45 null descriptor/provenance required",
        ));
    }
    Ok(())
}
impl Inputs {
    pub fn validate(&self, stage: Stage) -> Result<(), ShaderError> {
        if self.revision != INPUT_REVISION
            || self.host_profile != "SourceBank45-explicit-unit-record-views-null39-only"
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
        if self.views != unit_record_views() {
            return Err(bad(
                "explicit SourceBank45 unit-record views; other grid views unsupported",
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
    inputs: &Inputs,
    options: &crate::ConversionOptions,
) -> Result<(crate::ConvertedShader, Vec<u8>), ShaderError> {
    if !is_standard_rock(p)
        || crate::sha256(bytes) != expected_spirv(p.stage)
        || !options.r32_uint_bindings.is_empty()
        || options.draw_base_instance.is_some()
        || !options.triangle_list_only
    {
        return Err(bad("source/profile/options"));
    }
    let (current, reports) = specialize_null_images(bytes, p, inputs)?;
    let (typed, typed_report) = if inputs.views.is_empty() {
        (current, None)
    } else {
        let (b, r) = crate::typed_buffer::lower(&current, &inputs.views)?;
        (b, Some(r))
    };
    let (signed, integer_report) = crate::integer::legalize_integer_kinds(&typed)?;
    let (relational, relational_report) = if p.stage == Stage::Fragment {
        let (b, r) = crate::standard_rock_relational::lower(&signed)?;
        (b, Some(r))
    } else {
        (signed, None)
    };
    let (mut a, b) = crate::convert_inner(&relational, options, &[], None, true)?;
    a.typed_buffer_lowering = typed_report;
    a.standard_rock_relational = relational_report;
    if let Some(r) = &mut a.standard_rock_relational {
        r.post_integer = Some(a.integer_legalization.clone());
    }
    a.integer_legalization = integer_report;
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
    a.standard_rock_null_lowerings = reports;
    Ok((a, b))
}
/// Exact original source plus complete explicit host capability; useful for
/// independent instruction projection, not a generic missing-image fallback.
pub fn specialize_null_images(
    bytes: &[u8],
    p: &OriginalProfile,
    inputs: &Inputs,
) -> Result<(Vec<u8>, Vec<crate::null_srv::NullSrvReport>), ShaderError> {
    if !is_standard_rock(p) || crate::sha256(bytes) != expected_spirv(p.stage) {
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
        Stage::Vertex => "255b5ded4e77474c9befea94ec9fe2ea9030b3b81825b57bd25e53dc8f7f63c7",
        Stage::Fragment => "8eae5a0db4d14ab5fdb130b2852eed530b3a05dc46c594b1d791d8d86e9a2344",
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
        .standard_rock_inputs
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
        || i.water_inputs.is_some()
        || i.water_waves_inputs.is_some()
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
    let stage = i
        .standard_rock_inputs
        .as_ref()
        .ok_or_else(|| bad("inputs"))?
        .stage;
    if crate::sha256(bytes) != expected_lowered(stage)
        || a.lowered_sha256 != expected_lowered(stage)
        || a.integer_legalization.floating_instructions_changed != 0
    {
        return Err(bad("exact converted program"));
    }
    match stage {
        Stage::Vertex => {
            if a.standard_rock_relational.is_some() || !a.standard_rock_null_lowerings.is_empty() {
                return Err(bad("vertex reports"));
            }
        }
        Stage::Fragment => {
            let relational = a
                .standard_rock_relational
                .as_ref()
                .ok_or_else(|| bad("predicate report absent"))?;
            let value = serde_json::to_value(relational)
                .map_err(|e| ShaderError::Invalid(e.to_string()))?;
            if crate::sha256(
                &serde_json::to_vec(&value).map_err(|e| ShaderError::Invalid(e.to_string()))?,
            ) != "882d3bfebc240464584e3a1fbbf11efe41c2f9a3d6164b76728c928e0c930612"
            {
                return Err(bad("exact predicate report"));
            }
            let value = serde_json::to_value(&a.standard_rock_null_lowerings)
                .map_err(|e| ShaderError::Invalid(e.to_string()))?;
            let encoded =
                serde_json::to_vec(&value).map_err(|e| ShaderError::Invalid(e.to_string()))?;
            if crate::sha256(&encoded) != "612b84dcc673ae014afd78e3f79e2671da00a4fb123e7ce288ad99ea65a55091" {
                return Err(bad("complete exact null operation reports"));
            }
        }
    }
    Ok(())
}
