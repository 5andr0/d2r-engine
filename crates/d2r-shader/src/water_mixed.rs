//! Exact original Water0 with a NEW controlled SourceLightGrid26 mixed160 host.
//! Authenticates static fixture inputs; no current scene/upload/world authority.
use crate::{
    ConversionOptions, ConvertedShader, ShaderError,
    compiler::{self, OriginalProfile, Stage},
    null_srv::{NullSrvFixture, NullSrvReport},
    sha256,
    typed_buffer::{StorageView, ViewFormat},
};
use serde::{Deserialize, Serialize};
use std::{ops::Range, sync::Arc};
pub const PROFILE_ID: &str = "original-water0-source45-grid26-mixed160-v1";
pub const INPUT_REVISION: &str = "source-water45-controlled-waypoint-unit-mixed160-null-view-v1";
pub const HOST_PROFILE: &str = "SourceWater45-native-layout28-grid26-waypoint-unit-onecell160";
pub const SETTINGS_ID: &str =
    "CurrentControlledWaterMixed35-v1/layout28+waypoint26+unit+test30-none";
pub const REMAP_REVISION: &str = crate::water::REMAP_REVISION;
// Metadata-only predictions from the known source-name OpString change.
// Qualification MUST compare actual normal compiler/converter output before promotion.
pub fn expected_spirv(stage: Stage) -> &'static str {
    match stage {
        Stage::Vertex => "e6f15353027807b599d342377ccb630ae6fe1e220dfbd05295b0e2fd3f884e8b",
        Stage::Fragment => "947a588f131b9749404fcc72e260557d17733790bed5b996a277448e83075b52",
    }
}
pub fn expected_lowered(stage: Stage) -> &'static str {
    match stage {
        Stage::Vertex => "532b4368345f1784e84ed5ddb5004859fe35d1fed2ca8a7b4736ce4a58db5da6",
        Stage::Fragment => "45fb8f93e093e476effde99618c37ea12a81a0f3dd2cc71401e725f01f58c9e5",
    }
}
// Filled from a separately retained exact instruction/report reconstruction;
// actual normal conversion must qualify this fingerprint too.
pub const NULL_REPORTS_SHA: &str =
    "f26f23c68b32f892ae8881bbc8ce0dd09233c9446e6dd533bec8d033dfb8fbaf";
fn bad(s: &str) -> ShaderError {
    ShaderError::Unsupported(format!("controlled mixed Water: {s}"))
}
pub fn profile(stage: Stage) -> OriginalProfile {
    let mut p = crate::water::profile(stage);
    p.identity = PROFILE_ID.into();
    p
}
pub fn is_profile(p: &OriginalProfile) -> bool {
    *p == profile(p.stage)
}
pub fn views() -> Vec<StorageView> {
    [
        (4, ViewFormat::RawUintX, 1, 4, 4),
        (5, ViewFormat::RawUintX, 1, 1024, 1024),
        (8, ViewFormat::Float4, 10, 16, 160),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum HostInput {
    WaterHeader,
    GridHeader,
    LoopHeader,
    MainSource,
    Packet,
    LightFrames,
    UnitWorld,
    ControlledConfig,
}
impl HostInput {
    pub const ALL: [Self; 8] = [
        Self::WaterHeader,
        Self::GridHeader,
        Self::LoopHeader,
        Self::MainSource,
        Self::Packet,
        Self::LightFrames,
        Self::UnitWorld,
        Self::ControlledConfig,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::WaterHeader => "water-header",
            Self::GridHeader => "grid-header",
            Self::LoopHeader => "loop-header",
            Self::MainSource => "main-source",
            Self::Packet => "water-packet",
            Self::LightFrames => "light-frames",
            Self::UnitWorld => "unit-world",
            Self::ControlledConfig => "controlled-config",
        }
    }
    pub fn expected(self) -> (&'static str, usize) {
        match self {
            Self::WaterHeader => (
                "9296f5793c75a4d0eb41c589c691a4b3f08647b1066140adfd80e5b5eea067ca",
                20933,
            ),
            Self::GridHeader => (
                "b5be043b025cd8a0cd2d09c127c0ef9feec4477cce289d301c7b940e3c0b9ac7",
                3300,
            ),
            Self::LoopHeader => (
                "dcbb4b83dd3a0e01d7cd1e1186118002aa0c60d07a84220c570798304456b9ef",
                981,
            ),
            Self::MainSource => (
                "9ca78ba0fc18bf3c37f9e8352d900db8a868dd38bdcf524bebb528af80c3e967",
                148741,
            ),
            Self::Packet => (
                "86cccf825221b7d92f02bfcbfffb202e59d4801cba9fb776a08f43d7a269c7af",
                218883192,
            ),
            Self::LightFrames => (
                "4b5ee85fc0baf1247c64901be2ecb9b646d935474444179a3469003cc1f37491",
                23824,
            ),
            Self::UnitWorld => (
                "5a2e3567bc4f288759480c34d26a2924c3660f771ce9c5054dc4b977083c47ca",
                64,
            ),
            Self::ControlledConfig => (
                "bc3c1b30de0a9ce93c712fffeafc78b69874a810b8e9843623bab4345d58f1ff",
                3122,
            ),
        }
    }
    fn index(self) -> usize {
        Self::ALL.iter().position(|x| *x == self).unwrap()
    }
}
/// Static program-domain digest deliberately excludes dynamic frame/camera JSON.
/// The strong witness still authenticates that actual controlled fixture file.
pub fn host_provenance() -> String {
    let mut s = format!("{INPUT_REVISION}\n{HOST_PROFILE}\n{SETTINGS_ID}\n");
    for role in HostInput::ALL {
        if role != HostInput::ControlledConfig {
            let (h, n) = role.expected();
            s.push_str(&format!("{}:{h}:{n}\n", role.name()));
        }
    }
    sha256(s.as_bytes())
}
fn nulls() -> Vec<NullSrvFixture> {
    crate::water::NULL_SLOTS
        .into_iter()
        .map(|slot| NullSrvFixture {
            profile: PROFILE_ID.into(),
            original_dxbc_sha256: profile(Stage::Fragment).dxbc_sha256,
            group: 1,
            binding: 32 + slot,
            original_register: format!("ps:t{slot}"),
            api: "D3D12-descriptor-table-null-SRV".into(),
            resource_is_null: true,
            dimension: match slot {
                33 => "TextureCube",
                39 | 40 => "Texture2DArray",
                44 => "Texture2D",
                _ => "Texture3D",
            }
            .into(),
            format: "R32G32B32A32_FLOAT".into(),
            array_layers: if matches!(slot, 39 | 40) { 1 } else { 0 },
            mip_levels: 1,
            first_array_slice: 0,
            most_detailed_mip: 0,
            shader_component_mapping: 5768,
            plane_slice: 0,
            resource_min_lod_clamp_bits: 0,
            accepted_host_provenance_sha256: host_provenance(),
            rule_revision: INPUT_REVISION.into(),
        })
        .collect()
}
pub fn validate_null(f: &NullSrvFixture) -> Result<(), ShaderError> {
    if !nulls().iter().any(|e| e == f) {
        return Err(bad("exact controlled-host typed NULL/provenance required"));
    }
    Ok(())
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Domain {
    pub revision: String,
    pub host_profile: String,
    pub settings_id: String,
    pub stage: Stage,
    pub host_provenance_sha256: String,
    pub views: Vec<StorageView>,
    pub null_images: Vec<NullSrvFixture>,
    pub requires_current_scene_inputs: bool,
}
fn domain(stage: Stage) -> Domain {
    Domain {
        revision: INPUT_REVISION.into(),
        host_profile: HOST_PROFILE.into(),
        settings_id: SETTINGS_ID.into(),
        stage,
        host_provenance_sha256: host_provenance(),
        views: if stage == Stage::Fragment {
            views()
        } else {
            vec![]
        },
        null_images: if stage == Stage::Fragment {
            nulls()
        } else {
            vec![]
        },
        requires_current_scene_inputs: true,
    }
}
impl Domain {
    pub fn validate(&self, stage: Stage) -> Result<(), ShaderError> {
        if *self != domain(stage) {
            return Err(bad("exact static mixed160 schema/settings/source domain"));
        }
        Ok(())
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<Range<usize>, ShaderError> {
        let end = self
            .at
            .checked_add(n)
            .ok_or_else(|| bad("input range overflow"))?;
        if end > self.bytes.len() {
            return Err(bad("input truncation"));
        }
        let r = self.at..end;
        self.at = end;
        Ok(r)
    }
    fn u32(&mut self) -> Result<u32, ShaderError> {
        let r = self.take(4)?;
        Ok(u32::from_le_bytes(
            self.bytes[r].try_into().map_err(|_| bad("word extent"))?,
        ))
    }
    fn u64(&mut self) -> Result<u64, ShaderError> {
        let r = self.take(8)?;
        Ok(u64::from_le_bytes(
            self.bytes[r].try_into().map_err(|_| bad("word64 extent"))?,
        ))
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct PacketImage {
    pub stage_mask: u32,
    pub slot: u32,
    pub kind: u32,
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    pub mips: u32,
    pub format: u32,
    pub payloads: Vec<Range<usize>>,
}
#[derive(Clone, Debug, Serialize)]
pub struct ControlledFrame {
    pub ordinal: u64,
    pub seconds_bits: u32,
    pub extent: [u32; 2],
    pub view_row_major_f32_bits: [u32; 16],
    pub projection_row_major_f32_bits: [u32; 16],
    pub historical_native_register_bits_authenticated: bool,
    pub current_render_authority: bool,
}
fn frame_from_config(bytes: &[u8]) -> Result<ControlledFrame, ShaderError> {
    let v: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| bad(&e.to_string()))?;
    if v["schema"] != "CurrentControlledWaterMixed35-v1"
        || v["settings"]
            != serde_json::json!({"layout28":true,"waypointLight26":true,"bankUnit":true,"diagnosticLightTest30":null})
        || v["environment_projection"]
            != serde_json::json!({"D2R_SOURCE_LAYOUT":"1","D2R_SOURCE_WAYPOINT_LIGHT":"1","D2R_BANK_UNIT_LIGHT":"1","D2R_SOURCE_LIGHT_TEST":null})
    {
        return Err(bad(
            "explicit NEW controlled settings; no inherited process environment",
        ));
    }
    let u32field = |v: &serde_json::Value| -> Result<u32, ShaderError> {
        v.as_u64()
            .and_then(|x| u32::try_from(x).ok())
            .ok_or_else(|| bad("controlled u32 field"))
    };
    let array = |v: &serde_json::Value| -> Result<[u32; 16], ShaderError> {
        let a = v.as_array().ok_or_else(|| bad("controlled matrix array"))?;
        if a.len() != 16 {
            return Err(bad("controlled matrix width"));
        }
        let mut out = [0; 16];
        for (i, x) in a.iter().enumerate() {
            out[i] = u32field(x)?;
            if !f32::from_bits(out[i]).is_finite() {
                return Err(bad("finite controlled matrix"));
            }
        }
        Ok(out)
    };
    let f = &v["frame"];
    let seconds_bits = u32field(&f["seconds_bits"])?;
    if !f32::from_bits(seconds_bits).is_finite() {
        return Err(bad("finite controlled clock"));
    }
    let extent = [u32field(&f["extent"][0])?, u32field(&f["extent"][1])?];
    if extent != [1920, 1080] {
        return Err(bad("controlled native1080 fixture"));
    }
    Ok(ControlledFrame {
        ordinal: f["ordinal"]
            .as_u64()
            .ok_or_else(|| bad("controlled ordinal"))?,
        seconds_bits,
        extent,
        view_row_major_f32_bits: array(&f["view_row_major_f32_bits"])?,
        projection_row_major_f32_bits: array(&f["projection_row_major_f32_bits"])?,
        historical_native_register_bits_authenticated: false,
        current_render_authority: false,
    })
}
struct PacketWalk {
    banks: Range<usize>,
    vertices: Range<usize>,
    indices: Range<usize>,
    images: Vec<PacketImage>,
}
fn walk_packet(bytes: &[u8]) -> Result<PacketWalk, ShaderError> {
    let mut r = Reader { bytes, at: 0 };
    let magic = r.take(8)?;
    if &bytes[magic] != b"WATR4501" {
        return Err(bad("packet magic"));
    }
    if r.u32()? != 12870 || r.u32()? != 73728 {
        return Err(bad("exact layout28 counts"));
    }
    let banks = r.take(28 * 1536)?;
    let vertices = r.take(12870 * 24)?;
    let indices = r.take(73728 * 4)?;
    for b in bytes[indices.clone()].chunks_exact(4) {
        if u32::from_le_bytes(b.try_into().map_err(|_| bad("index word"))?) >= 12870 {
            return Err(bad("retained water index bound"));
        }
    }
    let count = r.u32()?;
    if count != 11 {
        return Err(bad("complete source texture table"));
    }
    let mut images = vec![];
    let mut ps_slots = vec![];
    for _ in 0..count {
        let stage_mask = r.u32()?;
        let slot = r.u32()?;
        let kind = r.u32()?;
        let width = r.u32()?;
        let height = r.u32()?;
        let layers = r.u32()?;
        let mips = r.u32()?;
        let format = r.u32()?;
        if !(1..=3).contains(&stage_mask)
            || slot >= 64
            || !matches!(kind, 2 | 3 | 6)
            || width == 0
            || height == 0
            || layers == 0
            || mips == 0
            || mips > 16
            || layers > 4096
        {
            return Err(bad("bounded actual texture declaration"));
        }
        let parts = if kind == 3 {
            mips
        } else {
            layers
                .checked_mul(mips)
                .ok_or_else(|| bad("subresource overflow"))?
        };
        if parts > 65536 {
            return Err(bad("subresource count bound"));
        }
        let mut payloads = vec![];
        for _ in 0..parts {
            let n = usize::try_from(r.u64()?).map_err(|_| bad("subresource byte size"))?;
            payloads.push(r.take(n)?);
        }
        if stage_mask & 2 != 0 {
            if crate::water::NULL_SLOTS.contains(&slot) || [4, 5, 8].contains(&slot) {
                return Err(bad("packet overrides required NULL or light buffer"));
            }
            ps_slots.push(slot);
        }
        images.push(PacketImage {
            stage_mask,
            slot,
            kind,
            width,
            height,
            layers,
            mips,
            format,
            payloads,
        });
    }
    ps_slots.sort();
    if ps_slots != [10, 11, 12, 13, 34, 35, 36, 37, 38] || r.at != bytes.len() {
        return Err(bad("full postload override/EOF identity"));
    }
    // SourceGrid changes only4/5/8; controlled frame changes38/43 to REQUIRED real
    // resources. Neither alters any of the eight final admitted typedNULL images.
    Ok(PacketWalk {
        banks,
        vertices,
        indices,
        images,
    })
}

/// Source-backed STATIC compiler-specialization witness, NOT an upload/render token.
/// No Deserialize/default/assertion-only constructor. Current world inputs absent.
pub struct SourceWitness {
    blobs: [Arc<[u8]>; 8],
    code: [Arc<[u8]>; 2],
    walk: PacketWalk,
    frames: Vec<Range<usize>>,
    frame: ControlledFrame,
}
impl SourceWitness {
    /// Select scene inputs without rewriting the old retained fixture/profile.
    /// Scene membership/current World authority remains the renderer's obligation.
    pub fn select_scene_lights(
        self: Arc<Self>,
        selection: crate::light_grid_selection::GridEmitterSelection,
    ) -> Result<crate::light_grid_selection::SelectedSource, ShaderError> {
        crate::light_grid_selection::SelectedSource::seal(self, selection)
    }
    pub fn seal(
        mut read: impl FnMut(HostInput) -> Result<Vec<u8>, ShaderError>,
        mut shaders: impl FnMut(&str) -> Result<Vec<u8>, ShaderError>,
    ) -> Result<Self, ShaderError> {
        let mut blobs: [Arc<[u8]>; 8] = std::array::from_fn(|_| Arc::from([]));
        for role in HostInput::ALL {
            let b = read(role)?;
            let (h, n) = role.expected();
            if b.len() != n || sha256(&b) != h {
                return Err(bad(&format!("actual {} bytes/version/hash", role.name())));
            }
            blobs[role.index()] = Arc::from(b);
        }
        let mut code: [Arc<[u8]>; 2] = std::array::from_fn(|_| Arc::from([]));
        for (stage, at) in [(Stage::Vertex, 0), (Stage::Fragment, 1)] {
            code[at] = Arc::from(compiler::extract_original(&profile(stage), &mut shaders)?);
        }
        let walk = walk_packet(&blobs[HostInput::Packet.index()])?;
        let lights = &blobs[HostInput::LightFrames.index()];
        let mut r = Reader {
            bytes: lights,
            at: 0,
        };
        let magic = r.take(8)?;
        if &lights[magic] != b"WPLT2601" || r.u32()? != 240 || r.u32()? != 60f32.to_bits() {
            return Err(bad("source frame count/fps"));
        }
        let mut frames = vec![];
        for i in 0..240 {
            let n = r.u32()?;
            if n != (if i < 2 { 0 } else { 2 }) {
                return Err(bad("source point-count sequence, no fabricated records"));
            }
            frames.push(r.take(n as usize * 48)?);
        }
        if r.at != lights.len() {
            return Err(bad("source light EOF"));
        }
        let frame = frame_from_config(&blobs[HostInput::ControlledConfig.index()])?;
        Ok(Self {
            blobs,
            code,
            walk,
            frames,
            frame,
        })
    }
    pub fn code(&self, stage: Stage) -> &[u8] {
        &self.code[if stage == Stage::Vertex { 0 } else { 1 }]
    }
    pub fn domain(&self, stage: Stage) -> Domain {
        domain(stage)
    }
    pub fn controlled_frame(&self) -> &ControlledFrame {
        &self.frame
    }
    pub fn captured_banks(&self) -> &[u8] {
        &self.blobs[HostInput::Packet.index()][self.walk.banks.clone()]
    }
    /// Clone the existing authenticated packet owner, without copying payloads.
    /// Image ranges remain relative to these same immutable bytes. This conveys
    /// CPU ownership only, never a current GPU upload or source-world permit.
    pub fn shared_packet_bytes(&self) -> Arc<[u8]> {
        Arc::clone(&self.blobs[HostInput::Packet.index()])
    }
    pub fn retained_vertices(&self) -> &[u8] {
        &self.blobs[HostInput::Packet.index()][self.walk.vertices.clone()]
    }
    pub fn retained_indices(&self) -> &[u8] {
        &self.blobs[HostInput::Packet.index()][self.walk.indices.clone()]
    }
    pub fn packet_images(&self) -> &[PacketImage] {
        &self.walk.images
    }
    /// WORLD records as supplied by the source fixture, not the transformed 160 B upload.
    pub fn point_world_records(&self, frame: usize) -> Result<&[u8], ShaderError> {
        let r = self
            .frames
            .get(frame)
            .ok_or_else(|| bad("source frame range"))?;
        Ok(&self.blobs[HostInput::LightFrames.index()][r.clone()])
    }
    pub fn unit_world_record(&self) -> &[u8] {
        &self.blobs[HostInput::UnitWorld.index()]
    }
    /// Exact source loop algebra under an explicit Rust-HOST-f32 model.
    /// Parity with a DirectXMath view-space upload remains unproved.
    pub fn source_frame_index(&self, seconds_bits: u32) -> Result<usize, ShaderError> {
        let seconds = f32::from_bits(seconds_bits);
        if !seconds.is_finite() {
            return Err(bad("finite host clock"));
        }
        let age = if seconds <= 0. { 0. } else { seconds };
        let sample = if age < 4. { age } else { 1. + (age - 4.) % 3. };
        Ok(((sample * 60.) as usize).min(239))
    }
}

pub fn specialize_null_images(
    bytes: &[u8],
    p: &OriginalProfile,
    w: &SourceWitness,
) -> Result<(Vec<u8>, Vec<NullSrvReport>), ShaderError> {
    if !is_profile(p) || sha256(bytes) != expected_spirv(p.stage) {
        return Err(bad("complete original raw source/profile/URI"));
    }
    let d = w.domain(p.stage);
    d.validate(p.stage)?;
    let mut current = bytes.to_vec();
    let mut reports = vec![];
    for f in &d.null_images {
        let (next, r) = crate::null_srv::lower_checked(&current, f)?;
        current = next;
        reports.push(r);
    }
    Ok((current, reports))
}
pub fn convert(
    bytes: &[u8],
    p: &OriginalProfile,
    w: &SourceWitness,
    options: &ConversionOptions,
) -> Result<(ConvertedShader, Vec<u8>), ShaderError> {
    if !options.r32_uint_bindings.is_empty()
        || options.draw_base_instance.is_some()
        || !options.triangle_list_only
    {
        return Err(bad("exact original triangle/options"));
    }
    let (current, reports) = specialize_null_images(bytes, p, w)?;
    let d = w.domain(p.stage);
    let (mut a, b) = crate::convert_inner(&current, options, &d.views, None, true)?;
    if sha256(&b) != expected_lowered(p.stage) {
        return Err(bad(
            "actual new complete final program differs from qualified pin",
        ));
    }
    let module = naga::front::wgsl::parse_str(&a.wgsl)
        .map_err(|e| ShaderError::Validation(e.to_string()))?;
    a.layout = crate::reflection::reflect(&module)?;
    for v in &d.views {
        let r = a
            .layout
            .resources
            .iter_mut()
            .find(|r| r.group == v.group && r.binding == v.binding)
            .ok_or_else(|| bad("typed source view reflection"))?;
        r.source_view_format = Some(format!("{:?}", v.format));
    }
    a.input_sha256 = sha256(bytes);
    a.water_null_lowerings = reports;
    Ok((a, b))
}
pub fn validate_identity(i: &crate::cache::CacheIdentity) -> Result<(), ShaderError> {
    let stage = match i.source_stage.as_str() {
        "vs" => Stage::Vertex,
        "ps" => Stage::Fragment,
        _ => return Err(bad("source stage")),
    };
    let p = profile(stage);
    let d = i
        .water_mixed_inputs
        .as_ref()
        .ok_or_else(|| bad("owned mixed domain absent"))?;
    d.validate(stage)?;
    if i.source_profile != PROFILE_ID
        || i.original_resource_sha256 != p.resource_sha256
        || i.original_dxbc_sha256 != p.dxbc_sha256
        || i.source_uri != format!("d2rvs://{PROFILE_ID}/{}.dxbc", stage.name())
        || i.translated_spirv_sha256 != expected_spirv(stage)
        || i.descriptor_remap_revision != REMAP_REVISION
        || i.typed_buffer_views != d.views
        || i.compiler.version != "vkd3d-shader 2.1"
        || i.compiler.declared_upstream_archive_sha256 != compiler::VKD3D_SOURCE_ARCHIVE_SHA256
        || i.water_inputs.is_some()
        || i.water_waves_inputs.is_some()
        || i.standard_rock_inputs.is_some()
        || i.standard_rock_unit_input.is_some()
        || i.fluid_domain.is_some()
        || i.fluid_lowering_revision.is_some()
        || i.display_register_revision.is_some()
        || i.null_srv_fixture.is_some()
        || !i.additional_null_srv_fixtures.is_empty()
        || i.lut_storage_view.is_some()
        || !i.options.r32_uint_bindings.is_empty()
        || i.options.draw_base_instance.is_some()
        || !i.options.triangle_list_only
    {
        return Err(bad("full original source/static host/typed cache domain"));
    }
    Ok(())
}
pub fn validate_artifact(
    i: &crate::cache::CacheIdentity,
    a: &ConvertedShader,
    bytes: &[u8],
) -> Result<(), ShaderError> {
    validate_identity(i)?;
    let stage = if i.source_stage == "vs" {
        Stage::Vertex
    } else {
        Stage::Fragment
    };
    if sha256(bytes) != expected_lowered(stage)
        || a.lowered_sha256 != expected_lowered(stage)
        || a.integer_legalization.floating_instructions_changed != 0
    {
        return Err(bad("complete source-attested final module"));
    }
    if stage == Stage::Vertex {
        if !a.water_null_lowerings.is_empty() {
            return Err(bad("vertex NULL reports"));
        }
    } else {
        let v = serde_json::to_value(&a.water_null_lowerings).map_err(|e| bad(&e.to_string()))?;
        if sha256(&serde_json::to_vec(&v).map_err(|e| bad(&e.to_string()))?) != NULL_REPORTS_SHA {
            return Err(bad("exact complete mixed NULL operation reports"));
        }
    }
    Ok(())
}
pub fn validate_cached_for_witness(
    i: &crate::cache::CacheIdentity,
    a: &ConvertedShader,
    b: &[u8],
    w: &SourceWitness,
) -> Result<(), ShaderError> {
    validate_identity(i)?;
    let stage = if i.source_stage == "vs" {
        Stage::Vertex
    } else {
        Stage::Fragment
    };
    if i.water_mixed_inputs.as_ref() != Some(&w.domain(stage)) {
        return Err(bad("actual present owned source witness mismatch"));
    }
    crate::cache::validate(i, a, b)
}

#[cfg(test)]
#[path = "water_mixed_tests.rs"]
mod tests;
