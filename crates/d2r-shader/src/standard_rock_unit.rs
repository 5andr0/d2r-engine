//! Exact retained SourceBank UNIT diagnostic domain. No live world/GPU authority.
use crate::{
    ShaderError,
    compiler::{OriginalProfile, Stage},
    null_srv::NullSrvFixture,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
pub const PROFILE_ID: &str = "standard-rock0-sourcebank45-strict-owned-unit-v1";
pub const REVISION: &str = "sourcebank45-owned-unit-null-unobserved-canonical-wgsl-v2";
pub const REMAP_REVISION: &str = "vkd3d2.1-strictunit-stage-cbv0-srv32-sampler128-uav160-v1";
pub const TRANSPORT: &str = "SourceBank45HostF32TransportV1";
pub const SLOTS: [u32; 12] = [30, 31, 32, 33, 39, 40, 41, 44, 45, 46, 47, 48];
pub fn profile(stage: Stage) -> OriginalProfile {
    let mut p = crate::standard_rock::profile(stage);
    p.identity = PROFILE_ID.into();
    p
}
pub fn is_profile(p: &OriginalProfile) -> bool {
    let mut q = p.clone();
    q.identity = crate::standard_rock::PROFILE_ID.into();
    p.identity == PROFILE_ID && crate::standard_rock::is_standard_rock(&q)
}
pub fn expected_spirv(stage: Stage) -> &'static str {
    match stage {
        Stage::Vertex => "fc4f7bf90751f61924eddbbc392d6bd7740240bc45a53c207073dc6f731ea397",
        Stage::Fragment => "ef4d1e9234df92bfe3250940c440c3deb28eb917b6969f4564f550b6653bae63",
    }
}
fn bad(s: &str) -> ShaderError {
    ShaderError::Unsupported(format!("strict SourceBank45 UNIT: {s}"))
}
/// Explicit authored diagnostic frame, not an original gameplay camera policy.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameInput {
    pub width: u32,
    pub height: u32,
    pub seconds: f32,
    pub view: [f32; 16],
    pub projection: [f32; 16],
}
#[derive(Clone)]
pub struct OwnedUnitInput {
    pub t4: Arc<[u8]>,
    pub t5: Arc<[u8]>,
    pub source_unit64: Arc<[u8]>,
    pub t8: Arc<[u8]>,
    pub source_banks: Arc<[u8]>,
    pub final_banks: Arc<[u8]>,
    pub source_epoch: u64,
    pub cohort: String,
    pub frame: FrameInput,
    pub views: Vec<crate::typed_buffer::StorageView>,
    pub null_images: Vec<NullSrvFixture>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Summary {
    pub revision: String,
    pub transport: String,
    pub source_epoch: u64,
    pub cohort: String,
    pub frame_sha256: String,
    pub data_sha256: Vec<String>,
    pub views: Vec<crate::typed_buffer::StorageView>,
    pub null_images: Vec<NullSrvFixture>,
    /// Named actual retained instance association. Absent in the unchanged draw44 domain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_instance: Option<crate::standard_rock_instance::InstanceSummary>,
}
/// Cannot be deserialized or manufactured from a summary. Owns all inspected bytes.
/// A renderer still must bind THESE bytes and retain/revalidate its source epoch
/// and physical allocation through latest queue use; an Arc is not a slot lease.
pub struct UnitWitness {
    input: OwnedUnitInput,
    summary: Summary,
    source_instance: Option<Arc<crate::standard_rock_instance::SourceInstance>>,
}
fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn number(b: &[u8], at: usize) -> f32 {
    f32::from_bits(word(b, at))
}
fn transform(v: [f32; 4], m: &[f32; 16]) -> [f32; 4] {
    std::array::from_fn(|c| ((v[0] * m[c] + v[1] * m[4 + c]) + v[2] * m[8 + c]) + v[3] * m[12 + c])
}
fn matrix(a: &[f32; 16], b: &[f32; 16]) -> [f32; 16] {
    let mut r = [0.; 16];
    for row in 0..4 {
        for col in 0..4 {
            for k in 0..4 {
                r[row * 4 + col] += a[row * 4 + k] * b[k * 4 + col]
            }
        }
    }
    r
}
pub fn validate_null(f: &NullSrvFixture) -> Result<(), ShaderError> {
    let slot = f
        .binding
        .checked_sub(32)
        .ok_or_else(|| bad("null namespace"))?;
    let (dim, layers) = match slot {
        30..=32 | 41 | 44 => ("Texture2D", 0),
        33 => ("TextureCube", 0),
        39 | 40 => ("Texture2DArray", 1),
        45..=48 => ("Texture3D", 0),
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
        || f.array_layers != layers
        || f.mip_levels != 1
        || f.first_array_slice != 0
        || f.most_detailed_mip != 0
        || f.shader_component_mapping != 5768
        || f.plane_slice != 0
        || f.resource_min_lod_clamp_bits != 0
        || f.accepted_host_provenance_sha256 != crate::standard_rock::HOST_PROVENANCE
        || f.rule_revision != REVISION
    {
        return Err(bad("exact constructor NULL descriptor/provenance required"));
    }
    Ok(())
}
impl UnitWitness {
    pub fn seal(input: OwnedUnitInput) -> Result<Self, ShaderError> {
        Self::seal_common(input, None)
    }
    pub(crate) fn seal_instance(
        input: OwnedUnitInput,
        source: Arc<crate::standard_rock_instance::SourceInstance>,
    ) -> Result<Self, ShaderError> {
        source.validate_source_banks(&input.source_banks)?;
        Self::seal_common(input, Some(source))
    }
    fn seal_common(
        input: OwnedUnitInput,
        source_instance: Option<Arc<crate::standard_rock_instance::SourceInstance>>,
    ) -> Result<Self, ShaderError> {
        if input.source_epoch == 0
            || input.cohort.len() != 64
            || !input
                .cohort
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        {
            return Err(bad("capture epoch/cohort"));
        }
        if input.views != crate::standard_rock::unit_record_views()
            || input.t4.as_ref() != [0, 0, 0, 1]
            || input.t5.len() != 1024
            || input.t5.iter().any(|&b| b != 0)
            || input.t8.len() != 64
            || input.source_unit64.len() != 64
            || crate::sha256(&input.source_unit64)
                != "5a2e3567bc4f288759480c34d26a2924c3660f771ce9c5054dc4b977083c47ca"
        {
            return Err(bad("actual immutable 4/1024/64 byte UNIT data/views"));
        }
        let slots: Vec<_> = input
            .null_images
            .iter()
            .map(|f| {
                validate_null(f)?;
                Ok(f.binding - 32)
            })
            .collect::<Result<_, ShaderError>>()?;
        if slots != SLOTS {
            return Err(bad("complete canonical actual NULL set"));
        }
        let f = &input.frame;
        if f.width != 1920
            || f.height != 1080
            || !f.seconds.is_finite()
            || f.seconds < 0.
            || f.view.iter().chain(&f.projection).any(|v| !v.is_finite())
            || input.source_banks.len() != 28 * 1536
            || input.final_banks.len() != 28 * 1536
        {
            return Err(bad("full banks/finite native1080 frame"));
        }
        if source_instance.is_none()
            && crate::sha256(&input.source_banks)
                != "4f0ff72272cd5743804de1206de8c9cfe8cfd4c80f6bb22b291511d0b24e4065"
        {
            return Err(bad("exact retained draw44 source bank"));
        }
        if cohort(&input, source_instance.as_deref())? != input.cohort {
            return Err(bad("cohort does not bind actual banks/unit/frame"));
        }
        let vp = matrix(&f.view, &f.projection);
        for bank in [3usize, 17] {
            for offset in [336usize, 464] {
                for (n, v) in vp.iter().enumerate() {
                    if word(&input.final_banks, bank * 1536 + offset + n * 4) != v.to_bits() {
                        return Err(bad("actual frame view-projection/previous matrix"));
                    }
                }
            }
            let size = [
                f.width as f32,
                f.height as f32,
                1. / f.width as f32,
                1. / f.height as f32,
            ];
            for offset in [0usize, 16] {
                for (n, v) in size.iter().enumerate() {
                    if word(&input.final_banks, bank * 1536 + offset + n * 4) != v.to_bits() {
                        return Err(bad("actual frame viewport"));
                    }
                }
            }
        }
        let mut diag = [0.; 16];
        diag[0] = 1.;
        diag[5] = 1.;
        diag[10] = -1.;
        diag[15] = 1.;
        let vr = matrix(&f.view, &diag);
        for bank in [3usize, 17] {
            for (n, v) in vr.iter().enumerate() {
                if word(&input.final_banks, bank * 1536 + 80 + n * 4) != v.to_bits() {
                    return Err(bad("actual VS/PS camera rows disagree with HOST frame"));
                }
            }
        }
        for bank in [10usize, 24] {
            for at in [1372, 1388] {
                if word(&input.final_banks, bank * 1536 + at) != 0 {
                    return Err(bad("actual volume flag not raw +0"));
                }
            }
            if word(&input.final_banks, bank * 1536 + 44) != f.seconds.to_bits() {
                return Err(bad("actual frame time"));
            }
        }
        let flag = 16 * 1536 + 320;
        if word(&input.final_banks, flag) != (word(&input.source_banks, flag) | 2) {
            return Err(bad("UNIT material flag"));
        }
        for at in [0usize, 32] {
            let v = [
                number(&input.source_unit64, at),
                number(&input.source_unit64, at + 4),
                number(&input.source_unit64, at + 8),
                1.,
            ];
            let t = transform(v, &vr);
            if t.iter().any(|x| !x.is_finite()) || t[3] == 0. {
                return Err(bad("homogeneous unit position"));
            }
            for n in 0..3 {
                let expected = t[n] / t[3];
                if !expected.is_finite() || word(&input.t8, at + n * 4) != expected.to_bits() {
                    return Err(bad("named HOST-f32 unit XYZ transport"));
                }
            }
        }
        for n in 0..64 {
            if !(0..12).contains(&n)
                && !(32..44).contains(&n)
                && input.t8[n] != input.source_unit64[n]
            {
                return Err(bad("packed nonXYZ unit bytes changed"));
            }
        }
        for n in 0..28 * 1536 {
            let bank = n / 1536;
            let o = n % 1536;
            let allowed = (bank == 0 && (128..176).contains(&o))
                || (bank == 16 && (320..324).contains(&o))
                || ([3, 17].contains(&bank)
                    && [(0, 32), (80, 208), (336, 400), (464, 528)]
                        .iter()
                        .any(|&(s, e)| (s..e).contains(&o)))
                || ([10, 24].contains(&bank) && ((0..4).contains(&o) || (44..48).contains(&o)))
                || (bank == 14 && o < 160)
                || (bank == 15 && o < 64);
            if !allowed && input.source_banks[n] != input.final_banks[n] {
                return Err(bad("unknown source-to-final bank mutation"));
            }
        }
        let data_sha256 = [
            &input.t4,
            &input.t5,
            &input.source_unit64,
            &input.t8,
            &input.source_banks,
            &input.final_banks,
        ]
        .into_iter()
        .map(|b| crate::sha256(b))
        .collect();
        let frame_sha256 = crate::sha256(
            &serde_json::to_vec(&input.frame).map_err(|e| ShaderError::Invalid(e.to_string()))?,
        );
        let summary = Summary {
            revision: REVISION.into(),
            transport: TRANSPORT.into(),
            source_epoch: input.source_epoch,
            cohort: input.cohort.clone(),
            frame_sha256,
            data_sha256,
            views: input.views.clone(),
            null_images: input.null_images.clone(),
            source_instance: source_instance.as_ref().map(|s| s.summary().clone()),
        };
        Ok(Self {
            input,
            summary,
            source_instance,
        })
    }
    pub fn summary(&self) -> &Summary {
        &self.summary
    }
    pub fn upload_bytes(&self) -> &OwnedUnitInput {
        &self.input
    }
    pub fn source_instance(&self) -> Option<&crate::standard_rock_instance::SourceInstance> {
        self.source_instance.as_deref()
    }
}

fn cohort(
    input: &OwnedUnitInput,
    source: Option<&crate::standard_rock_instance::SourceInstance>,
) -> Result<String, ShaderError> {
    let mut bytes = match source {
        None => b"retained-rock22-sourcebank45-authored-frame-v1\0".to_vec(),
        Some(source) => {
            source.validate_source_banks(&input.source_banks)?;
            let mut b = b"shore27-original-wet-rock46-selection90-frame-v1\0".to_vec();
            b.extend_from_slice(
                &serde_json::to_vec(source.summary())
                    .map_err(|e| ShaderError::Invalid(e.to_string()))?,
            );
            b
        }
    };
    bytes.extend_from_slice(&input.source_banks);
    bytes.extend_from_slice(&input.final_banks);
    bytes.extend_from_slice(&input.t8);
    bytes.extend_from_slice(
        &serde_json::to_vec(&input.frame).map_err(|e| ShaderError::Invalid(e.to_string()))?,
    );
    Ok(crate::sha256(&bytes))
}
pub(crate) fn instance_cohort(
    input: &OwnedUnitInput,
    source: &crate::standard_rock_instance::SourceInstance,
) -> Result<String, ShaderError> {
    cohort(input, Some(source))
}

pub const NORMALIZED_PS: &str = "a8b2982cf8f9b1463b3a5eef0675eb7fc13e86b5de5720876074f4c4d59a3339";
pub fn expected_lowered(stage: Stage) -> &'static str {
    match stage {
        Stage::Vertex => "a48da8bd221ec6ee7ea1e1ba774240e35fac8b9f146b7ce3df7d15bf501ac06d",
        Stage::Fragment => "f615d7a441d473853194e6d63eb250babea294eb0a7a33fe5af024e612de41b8",
    }
}
pub fn convert(
    bytes: &[u8],
    p: &OriginalProfile,
    w: &UnitWitness,
    o: &crate::ConversionOptions,
) -> Result<(crate::ConvertedShader, Vec<u8>), ShaderError> {
    if !o.r32_uint_bindings.is_empty() || o.draw_base_instance.is_some() || !o.triangle_list_only {
        return Err(bad("options"));
    }
    let (current, report) = crate::standard_rock_unit_ir::specialize(bytes, p, w)?;
    let views = if p.stage == Stage::Fragment {
        w.summary.views.clone()
    } else {
        vec![]
    };
    let (typed, tr) = if views.is_empty() {
        (current, None)
    } else {
        let (b, r) = crate::typed_buffer::lower(&current, &views)?;
        (b, Some(r))
    };
    let (signed, ir) = crate::integer::legalize_integer_kinds(&typed)?;
    let (rel, rr) = if p.stage == Stage::Fragment {
        let (b, r) = crate::standard_rock_relational::lower_unit(&signed)?;
        (b, Some(r))
    } else {
        (signed, None)
    };
    let (mut a, b) = crate::convert_inner(&rel, o, &[], None, true)?;
    a.typed_buffer_lowering = tr;
    a.standard_rock_relational = rr;
    if let Some(r) = &mut a.standard_rock_relational {
        r.post_integer = Some(a.integer_legalization.clone())
    }
    a.integer_legalization = ir;
    let m = naga::front::wgsl::parse_str(&a.wgsl)
        .map_err(|e| ShaderError::Validation(e.to_string()))?;
    a.layout = crate::reflection::reflect(&m)?;
    for v in &views {
        let r = a
            .layout
            .resources
            .iter_mut()
            .find(|r| r.group == v.group && r.binding == v.binding)
            .ok_or_else(|| bad("view reflection"))?;
        r.source_view_format = Some(format!("{:?}", v.format));
    }
    a.input_sha256 = crate::sha256(bytes);
    a.standard_rock_unit_lowering = Some(report);
    Ok((a, b))
}
pub fn validate_identity(i: &crate::cache::CacheIdentity) -> Result<(), ShaderError> {
    let stage = match i.source_stage.as_str() {
        "vs" => Stage::Vertex,
        "ps" => Stage::Fragment,
        _ => return Err(bad("cache stage")),
    };
    let p = profile(stage);
    let summary = i
        .standard_rock_unit_input
        .as_ref()
        .ok_or_else(|| bad("owned input summary absent"))?;
    if summary.revision != REVISION
        || summary.transport != TRANSPORT
        || summary.source_epoch == 0
        || summary.cohort.len() != 64
        || summary.data_sha256.len() != 6
        || summary.views != crate::standard_rock::unit_record_views()
    {
        return Err(bad("summary domain"));
    }
    if let Some(instance) = &summary.source_instance {
        instance.validate()?;
        if summary.data_sha256[4] != instance.source_bank_sha256 {
            return Err(bad("named instance actual source bank summary"));
        }
    }
    if [&summary.frame_sha256, &summary.cohort]
        .into_iter()
        .chain(summary.data_sha256.iter())
        .any(|s| {
            s.len() != 64
                || !s
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        })
    {
        return Err(bad("summary hashes"));
    }
    let slots: Vec<_> = summary
        .null_images
        .iter()
        .map(|f| {
            validate_null(f)?;
            Ok(f.binding - 32)
        })
        .collect::<Result<_, ShaderError>>()?;
    if slots != SLOTS {
        return Err(bad("summary NULL domain"));
    }
    if i.source_profile != PROFILE_ID
        || i.original_resource_sha256 != p.resource_sha256
        || i.original_dxbc_sha256 != p.dxbc_sha256
        || i.source_uri != format!("d2rvs://{PROFILE_ID}/{}.dxbc", stage.name())
        || i.translated_spirv_sha256 != expected_spirv(stage)
        || i.descriptor_remap_revision != REMAP_REVISION
        || i.typed_buffer_views
            != if stage == Stage::Fragment {
                summary.views.clone()
            } else {
                vec![]
            }
        || i.standard_rock_inputs.is_some()
        || i.null_srv_fixture.is_some()
        || !i.additional_null_srv_fixtures.is_empty()
        || i.water_inputs.is_some()
        || i.water_waves_inputs.is_some()
        || i.lut_storage_view.is_some()
        || i.display_register_revision.is_some()
        || i.fluid_domain.is_some()
        || i.fluid_lowering_revision.is_some()
        || !i.options.r32_uint_bindings.is_empty()
        || i.options.draw_base_instance.is_some()
        || !i.options.triangle_list_only
    {
        return Err(bad("cache source/capabilities"));
    }
    Ok(())
}
pub fn expected_wgsl(stage: Stage) -> &'static str {
    match stage {
        Stage::Vertex => "ba203fd3253e2c30b647b00173f4ae13c1b62ddf5f1d6b9fe28c3c46cb887cdd",
        Stage::Fragment => "d374ea3c55ca64b6e11ad07c1c0776c1a09fe2747311f3520b8ce231119d38b4",
    }
}
pub fn validate_artifact(
    i: &crate::cache::CacheIdentity,
    a: &crate::ConvertedShader,
    b: &[u8],
) -> Result<(), ShaderError> {
    validate_identity(i)?;
    let stage = if i.source_stage == "vs" {
        Stage::Vertex
    } else {
        Stage::Fragment
    };
    let r = a
        .standard_rock_unit_lowering
        .as_ref()
        .ok_or_else(|| bad("strict report absent"))?;
    if a.wgsl_sha256 != expected_wgsl(stage)
        || crate::sha256(a.wgsl.as_bytes()) != expected_wgsl(stage)
    {
        return Err(bad(
            "canonical deterministic WGSL must match exact source program",
        ));
    }
    if &r.witness != i.standard_rock_unit_input.as_ref().unwrap()
        || r.input_sha256 != expected_spirv(stage)
        || crate::sha256(b) != expected_lowered(stage)
        || a.lowered_sha256 != expected_lowered(stage)
        || a.integer_legalization.floating_instructions_changed != 0
    {
        return Err(bad("exact strict artifact/witness/program"));
    }
    let mut value = serde_json::to_value(r).map_err(|e| ShaderError::Invalid(e.to_string()))?;
    value.as_object_mut().unwrap().remove("witness");
    let fingerprint = crate::sha256(
        &serde_json::to_vec(&value).map_err(|e| ShaderError::Invalid(e.to_string()))?,
    );
    if fingerprint
        != match stage {
            Stage::Vertex => "0646dc62a93a2a3ce6edcda1ba7b1b33372d4b4413f72a3f1ea74560261e92c9",
            Stage::Fragment => "224fd7c944a67c22f80937d1f638af4a72d4d9039c89edf07bc24824d47e93d8",
        }
    {
        return Err(bad("exact strict semantic reports"));
    }
    if stage == Stage::Fragment {
        let value = serde_json::to_value(&a.standard_rock_relational)
            .map_err(|e| ShaderError::Invalid(e.to_string()))?;
        if crate::sha256(
            &serde_json::to_vec(&value).map_err(|e| ShaderError::Invalid(e.to_string()))?,
        ) != "3c374ff7f5a1180134e73fc0c0a9218a7c915dccb6a71ad0dd83da4208a4f3a7"
        {
            return Err(bad("exact strict predicate report"));
        }
    } else if a.standard_rock_relational.is_some() {
        return Err(bad("vertex relational report"));
    }
    Ok(())
}
/// Loading metadata does not establish actual data custody. Normal consumer
/// adoption must additionally supply its current private witness through here.
pub fn validate_cached_for_witness(
    i: &crate::cache::CacheIdentity,
    a: &crate::ConvertedShader,
    b: &[u8],
    w: &UnitWitness,
) -> Result<(), ShaderError> {
    if i.standard_rock_unit_input.as_ref() != Some(w.summary()) {
        return Err(bad("cache/current owned witness differ"));
    }
    crate::cache::validate(i, a, b)
}
