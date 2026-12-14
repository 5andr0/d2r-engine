//! The original AlphaThreshold programs prepared by the in-tree compiler
//! (pure: source shaders in, `PreparedGraphics` out; no file access, no hash pins).
//!
//! Original passes of an AlphaThreshold material, each drawn by the original program pair:
//! - prepass (original key 4): `vs_models_shadows_v` key COLORS + 2*SKINNING with
//!   `ps_alpha_threshold_velocity_p` key 1 (ALPHA_THRESHOLD 1): discard below `cb4[0].x`, writes
//!   the velocity target. [`prepare_prepass`].
//! - shadow casters: the same VS keys with `ps_alpha_threshold_shadows_p` key 1. Its RDEF lists
//!   only s0 and t10, but the code reads `cb4[0].x`; the lift declares b4 (16 bytes) from the code,
//!   so the caller binds b4 like the prepass. [`prepare_casters`].
//! - colour (original key 1, depth EQUAL, no write, no discard): `vs_models_v` key 0/1 with
//!   `ps_alpha_threshold_p` key 0. It declares the light/shadow/decal images the map host does not
//!   have; they are typed NULL descriptors under the map authority
//!   `caller_projection::map_alpha_threshold` (the Standard630 NULL set restricted to the
//!   declared images). [`prepare_colour`].
//! - colour decal receiver: the same pair with t30..t32 bound (the model decal arrays). The PS
//!   declares them as float 2D arrays and reads them only inside its `t4 & 63` decal loop under
//!   `cb2[20].x & 16`, as the Standard model PS does. [`prepare_colour_decals`].
//! - colour shadow receiver: the same pair with t39 / t40 bound (the directional
//!   and spot shadow arrays). The PS reads them only by the shadow comparisons of the Standard model
//!   PS (t39 layer 0 at quality b10[31].w, layer 1 at b10[33].w; t40 under a published b6 row).
//!   [`prepare_colour_variant`] with [`ColourVariant::shadows`], alone or with the decals.
//!
//! Namespace (the map host rule of the Standard pair): VS resources in group 0 and PS resources in
//! group 1; constant buffers at binding = register (1536-byte roots); images at 32 + register;
//! samplers at 96 + register; t4/t5 structured (4 / 1024 B, one element); t8 a 19-row float4
//! buffer. Vertex inputs come from the prepared VS interface.
use d2r_shader_iridia::{self as compiler, PreparedGraphics, SourceShader, Stage, TargetContract};
use compiler::shader_payload::source_cache as memo;
use compiler::caller_projection::map_alpha_threshold::MapAlphaThresholdCapability;
use compiler::resource_contract::{BufferView, CallerContract, RegisterClass as C, ResourceContract, ResourceContractKind as K, RESOURCE_REVISION};
use compiler::stage_link::{DrawContract, DRAW_REVISION};

pub type Result<T> = std::result::Result<T, String>;

pub const PREPASS_PROFILE: &str = "map-alpha-threshold-prepass1129-v1";
pub const CASTERS_PROFILE: &str = "map-alpha-threshold-casters1129-v1";
pub use compiler::caller_projection::map_alpha_threshold::PROFILE as COLOUR_PROFILE;
pub use compiler::caller_projection::map_alpha_threshold::{DECAL_IMAGES, DECAL_PROFILE as COLOUR_DECAL_PROFILE};
pub use compiler::caller_projection::map_alpha_threshold::{SHADOW_IMAGES, SHADOW_PROFILE as COLOUR_SHADOW_PROFILE, DECAL_SHADOW_PROFILE as COLOUR_DECAL_SHADOW_PROFILE};

pub const SHADOWS_VS_BIN: &str = "data/hd/shaders/vs_models_shadows_v.bin";
pub const MODELS_VS_BIN: &str = "data/hd/shaders/vs_models_v.bin";
pub const VELOCITY_PS_BIN: &str = "data/hd/shaders/ps_alpha_threshold_velocity_p.bin";
pub const CASTERS_PS_BIN: &str = "data/hd/shaders/ps_alpha_threshold_shadows_p.bin";
pub const COLOUR_PS_BIN: &str = "data/hd/shaders/ps_alpha_threshold_p.bin";
/// The map host's typed-NULL table (the Standard630 source-null set).
pub const MAP_NULL_IMAGES: [u32; 12] = [30, 31, 32, 33, 39, 40, 41, 44, 45, 46, 47, 48];

/// One permutation of an installed container as a compiler source (identity = the container and
/// the permutation's span in it).
///
/// The same identity as before (`path` = `<rel>#<key>`, the container's
/// SHA-256 and length, the span and its SHA-256), with each digest computed once (formerly the
/// container was hashed here, copied, and hashed again by `extract_original`). The container digest
/// is reused when `container` is a shared allocation hashed before ([`source_shared`]).
pub fn source(rel: &str, container: &[u8], key: u32, stage: Stage) -> Result<SourceShader> {
    source_with(rel, container, key, stage, || memo::sha256_memo(container))
}
/// [`source`] over a shared container: its SHA-256 is computed once while the allocation lives
/// (every pass of every actor that reads the same shared container reuses it).
pub fn source_shared(rel: &str, container: &std::sync::Arc<[u8]>, key: u32, stage: Stage) -> Result<SourceShader> {
    source_with(rel, container, key, stage, || memo::sha256_shared(container))
}
fn source_with(rel: &str, container: &[u8], key: u32, stage: Stage, resource_sha256: impl FnOnce() -> String) -> Result<SourceShader> {
    let r = d2r_assets::shader_container::ShaderResource::parse(container).map_err(|e| format!("{rel}: {}", e.0))?;
    let d = r.dxbc(key).map_err(|e| format!("{rel}#{key}: {}", e.0))?;
    let offset = d.as_ptr() as usize - container.as_ptr() as usize;
    memo::extract_span(format!("{rel}#{key}"), container, resource_sha256(), offset, d.len(), stage).map_err(|e| e.to_string())
}

fn view(n: u64, stride: u64) -> BufferView {
    BufferView { source_first_element: 0, source_num_elements: n, source_stride_bytes: stride, source_resource_bytes: n * stride }
}
/// The physical caller of one stage under the map namespace (module docs), from the program's
/// own declarations. `group` is 0 for a VS and 1 for a PS.
pub fn contract(p: &SourceShader, group: u32) -> Result<CallerContract> {
    let iface = compiler::inspect_source(p).map_err(|e| e.to_string())?.interface;
    let mut resources = vec![];
    for r in iface["resources"].as_array().ok_or("resource list")? {
        let s = r["provenance"]["d3d"]["register"].as_u64().ok_or("register")? as u32;
        let k = &r["kind"];
        let (class, binding, resource) = if k.get("constant_buffer").is_some() {
            (C::ConstantBuffer, s, K::ConstantBuffer { bound_bytes: 1536 })
        } else if let Some(x) = k.get("sampler") {
            (C::Sampler, 96 + s, K::Sampler { comparison: x["comparison"].as_bool().ok_or("sampler comparison flag")? })
        } else if let Some(t) = k.get("texture") {
            let text = |f: &str| t[f].as_str().map(str::to_owned).ok_or(format!("texture {f}"));
            (C::ShaderResource, 32 + s, K::Texture { dimension: text("dim")?, arrayed: t["arrayed"].as_bool().ok_or("texture arrayed")?, multisampled: false, sample: text("sample")? })
        } else if let Some(b) = k.get("buffer") {
            match (s, b.get("structured").and_then(|x| x["stride"].as_u64()), b.get("typed").is_some()) {
                (4, Some(4), _) | (5, Some(1024), _) => {
                    let n = if s == 4 { 4 } else { 1024 };
                    (C::ShaderResource, 32 + s, K::StructuredBuffer { stride_bytes: n, view: view(1, u64::from(n)) })
                }
                (8, None, true) => (C::ShaderResource, 40, K::TypedBuffer { format: "R32G32B32A32_FLOAT".into(), view: view(19, 16) }),
                _ => return Err(format!("t{s} {k}: buffer not covered by the map namespace rule")),
            }
        } else {
            return Err(format!("{k}: resource class not covered by the map namespace rule"));
        };
        resources.push(ResourceContract { class, register: s, space: 0, count: 1, group, binding, resource });
    }
    Ok(CallerContract { revision: RESOURCE_REVISION.into(), resources })
}
/// The DX12/Vulkan naga-IR target the map programs use (as the Standard pair).
pub fn default_target() -> TargetContract {
    TargetContract {
        revision: "d2r-iridia50-target-v1".into(),
        backend: "vulkan".into(),
        max_bind_groups: 4,
        max_bindings_per_bind_group: 128,
        max_uniform_buffer_binding_size: 65536,
        max_storage_buffer_binding_size: 268_435_456,
        compute: None,
    }
}
pub fn triangle_list() -> DrawContract {
    DrawContract { revision: DRAW_REVISION.into(), topology: "triangle-list".into(), base_group: 0, base_binding: 127 }
}

fn stages(vs: &SourceShader, ps: &SourceShader) -> Result<()> {
    if vs.identity().stage == Stage::Vertex && ps.identity().stage == Stage::Fragment { Ok(()) } else { Err("vertex/fragment source pair required".into()) }
}
/// Prepass pair (no projection: every declared resource is physical).
pub fn prepare_prepass(vs: &SourceShader, ps: &SourceShader, target: &TargetContract) -> Result<PreparedGraphics> {
    stages(vs, ps)?;
    compiler::prepare_controlled_graphics(PREPASS_PROFILE, vs, ps, &contract(vs, 0)?, &contract(ps, 1)?, &triangle_list(), target, None).map_err(|e| format!("AlphaThreshold prepass: {e}"))
}
/// Shadow-caster pair (no projection; b4 bound from the lifted code read).
pub fn prepare_casters(vs: &SourceShader, ps: &SourceShader, target: &TargetContract) -> Result<PreparedGraphics> {
    stages(vs, ps)?;
    compiler::prepare_controlled_graphics(CASTERS_PROFILE, vs, ps, &contract(vs, 0)?, &contract(ps, 1)?, &triangle_list(), target, None).map_err(|e| format!("AlphaThreshold casters: {e}"))
}
/// The map host NULL slots of a colour PS: the map typed-NULL table restricted to its declared images.
pub fn colour_null_images(physical_fragment: &CallerContract) -> Vec<u32> {
    colour_null_images_variant(physical_fragment, ColourVariant::TYPED_NULL)
}
/// Which receiver images a colour pair binds instead of typed NULLs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ColourVariant {
    /// t30..t32: the model decal arrays (the decal receiver).
    pub decals: bool,
    /// t39 / t40: the directional and spot shadow arrays (the shadow receiver, grunge-dark).
    pub shadows: bool,
}
impl ColourVariant {
    pub const TYPED_NULL: Self = Self { decals: false, shadows: false };
    /// The profile the variant's null set selects.
    pub fn profile(self) -> &'static str {
        match (self.decals, self.shadows) {
            (false, false) => COLOUR_PROFILE,
            (true, false) => COLOUR_DECAL_PROFILE,
            (false, true) => COLOUR_SHADOW_PROFILE,
            (true, true) => COLOUR_DECAL_SHADOW_PROFILE,
        }
    }
}
/// [`colour_null_images`] without the images `variant` binds (t30..t32 for the decal receiver, t39 / t40 for the
/// shadow receiver).
pub fn colour_null_images_variant(physical_fragment: &CallerContract, variant: ColourVariant) -> Vec<u32> {
    MAP_NULL_IMAGES
        .into_iter()
        .filter(|s| !(variant.decals && DECAL_IMAGES.contains(s)))
        .filter(|s| !(variant.shadows && SHADOW_IMAGES.contains(s)))
        .filter(|s| physical_fragment.resources.iter().any(|r| r.class == C::ShaderResource && r.register == *s))
        .collect()
}
/// A prepared colour pair and the fragment caller the draw must bind (the projected contract:
/// the NULL images and their dead samplers are unread declarations).
pub struct ColourPair {
    pub pair: PreparedGraphics,
    pub physical_fragment: CallerContract,
    pub null_images: Vec<u32>,
    pub receipt: serde_json::Value,
}
/// Colour pair under the map AlphaThreshold authority.
pub fn prepare_colour(vs: &SourceShader, ps: &SourceShader, target: &TargetContract) -> Result<ColourPair> {
    prepare_colour_variant(vs, ps, target, ColourVariant::TYPED_NULL)
}
/// The colour decal receiver: [`prepare_colour`] with t30..t32 bound (profile [`COLOUR_DECAL_PROFILE`]).
pub fn prepare_colour_decals(vs: &SourceShader, ps: &SourceShader, target: &TargetContract) -> Result<ColourPair> {
    prepare_colour_variant(vs, ps, target, ColourVariant { decals: true, shadows: false })
}
/// The colour pair of `variant` (grunge-dark: with t39 / t40 bound the pair is a shadow receiver, profile
/// [`COLOUR_SHADOW_PROFILE`] or [`COLOUR_DECAL_SHADOW_PROFILE`]).
pub fn prepare_colour_variant(vs: &SourceShader, ps: &SourceShader, target: &TargetContract, variant: ColourVariant) -> Result<ColourPair> {
    stages(vs, ps)?;
    let physical_fragment = contract(ps, 1)?;
    let null_images = colour_null_images_variant(&physical_fragment, variant);
    let cap = MapAlphaThresholdCapability::seal(vs, ps, &null_images).map_err(|e| e.to_string())?;
    let profile = variant.profile();
    if cap.projection().evidence().profile != profile {
        return Err(format!("AlphaThreshold colour: null set {null_images:?} sealed {}, not {profile}", cap.projection().evidence().profile));
    }
    let projected = compiler::projected_caller_contract(ps, &physical_fragment, cap.projection()).map_err(|e| format!("AlphaThreshold colour projection: {e}"))?;
    let pair = compiler::prepare_controlled_graphics(profile, vs, ps, &contract(vs, 0)?, &projected, &triangle_list(), target, Some(cap.projection()))
        .map_err(|e| format!("AlphaThreshold colour: {e}"))?;
    Ok(ColourPair { pair, physical_fragment, null_images, receipt: cap.receipt() })
}

#[cfg(test)]
#[path = "alpha_profiles_tests.rs"]
mod tests;
