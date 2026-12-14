//! The original weighted-transparency Standard pixel program (`ps_models_p` with ALPHA_BLEND = 1,
//! the fade row of a Standard part whose fade is below 1) for the streamed map, as a separately
//! named authority.
//!
//! The Standard authorities (`standard_policy`, `standard_map`) are sealed to the opaque
//! request's program. The weighted request is another permutation of the same container: it
//! declares the same slot group as the opaque request and writes two targets (the weighted colour
//! and the revealage). The map draws it beside the Standard variant it fades, with that variant's
//! bound images, so this authority has the three variants of the map Standard pair:
//! - [`PROFILE`]: t30..t32 and t39 / t40 typed NULL (the map Standard request);
//! - [`SHADOW_PROFILE`]: t39 / t40 bound (the shadow receiver);
//! - [`DECAL_PROFILE`]: t39 / t40 and t30..t32 bound (the decal receiver).
//!
//! It is the structural rule of `map_alpha_threshold` under its own name. The capability is
//! sealed from (1) the source pair and (2) the map host's typed-NULL image slots. It pins no
//! program hash (structural rule; another game patch prepares as installed). It requires
//! - every host NULL slot is in the Standard630 source-null set (`standard_policy::NULLS`);
//! - the host set selects one variant: t30..t32 all NULL or all bound, t39 / t40 both NULL or both
//!   bound, and bound decal arrays only with bound shadow images;
//! - the projection finds each NULL slot declared as an image of its declared dimension;
//! - every image the PS declares inside the source-null set is either a host NULL slot or a bound
//!   image of the variant with its source declaration (t30..t32 float 2D arrays, t39 / t40 depth
//!   2D arrays), so nothing is left half bound;
//! - the reads on the NULL slots are the reviewed sample forms, replaced by the Microsoft NULL-SRV
//!   result (zero), exactly as the generic caller projection does for every other profile.
//!
//! No authored-scene, current-host or GPU authority is granted.
use super::{CallerCapability, CallerEvidence, NullImageFixture, CALLER_REVISION};
use super::standard_policy as standard;
use crate::{Error, Result, SourceIdentity, SourceShader, Stage};
use serde_json::{json, Value};

pub const PROFILE: &str = "map-roof-weighted-typed-null1211-v1";
/// t39 / t40 bound (the shadow receiver).
pub const SHADOW_PROFILE: &str = "map-roof-weighted-shadow-receiver1211-v1";
/// t39 / t40 and t30..t32 bound (the decal receiver).
pub const DECAL_PROFILE: &str = "map-roof-weighted-decal-receiver1211-v1";
/// The decal arrays.
pub const DECAL_IMAGES: [u32; 3] = [30, 31, 32];
/// The directional and spot shadow images.
pub const SHADOW_IMAGES: [u32; 2] = [39, 40];
/// The host-provenance tag of the fixtures: the map host's typed-NULL descriptor rule (the same
/// rule as the map Standard authority).
pub const HOST: &str = super::standard_map::HOST;

fn need(b: bool, s: &str) -> Result<()> {
    if b { Ok(()) } else { Err(Error::Identity(format!("MapRoofWeighted1211: {s}"))) }
}
fn all_or_none(null_images: &[u32], set: &[u32], what: &str) -> Result<bool> {
    match set.iter().filter(|s| null_images.contains(s)).count() {
        n if n == set.len() => Ok(true),
        0 => Ok(false),
        _ => Err(Error::Identity(format!("MapRoofWeighted1211: {what} are either all NULL or all bound"))),
    }
}
/// The profile a host NULL set selects (module docs).
pub fn profile_of(null_images: &[u32]) -> Result<&'static str> {
    let decals_null = all_or_none(null_images, &DECAL_IMAGES, "t30..t32")?;
    let shadows_null = all_or_none(null_images, &SHADOW_IMAGES, "t39 / t40")?;
    match (decals_null, shadows_null) {
        (true, true) => Ok(PROFILE),
        (true, false) => Ok(SHADOW_PROFILE),
        (false, false) => Ok(DECAL_PROFILE),
        (false, true) => Err(Error::Identity("MapRoofWeighted1211: bound decal arrays need the bound shadow images".into())),
    }
}
/// The images the variant of `profile` binds inside the source-null set.
fn bound(profile: &str) -> &'static [u32] {
    match profile {
        SHADOW_PROFILE => &SHADOW_IMAGES,
        DECAL_PROFILE => &[30, 31, 32, 39, 40],
        _ => &[],
    }
}
/// The host's NULL descriptor of one slot, of the slot's declared dimension (a matched NULL).
fn fixture(ps_dxbc: &str, s: u32, profile: &str) -> NullImageFixture {
    NullImageFixture {
        profile: profile.into(),
        original_dxbc_sha256: ps_dxbc.into(),
        group: 1,
        binding: 32 + s,
        original_register: format!("ps:t{s}"),
        api: "D3D12-descriptor-table-null-SRV".into(),
        resource_is_null: true,
        dimension: match s { 33 => "TextureCube", 30..=32 | 39 | 40 => "Texture2DArray", 45..=48 => "Texture3D", _ => "Texture2D" }.into(),
        format: "R32G32B32A32_FLOAT".into(),
        array_layers: if matches!(s, 30..=32 | 39 | 40) { 1 } else { 0 },
        mip_levels: 1,
        first_array_slice: 0,
        most_detailed_mip: 0,
        shader_component_mapping: 5768,
        plane_slice: 0,
        resource_min_lod_clamp_bits: 0,
        accepted_host_provenance_sha256: crate::sha256(HOST.as_bytes()),
        rule_revision: profile.into(),
    }
}
fn slots(e: &CallerEvidence) -> Vec<u32> {
    e.fixtures.iter().map(|f| f.binding.wrapping_sub(32)).collect()
}
pub(crate) fn is_profile(profile: &str) -> bool {
    matches!(profile, PROFILE | SHADOW_PROFILE | DECAL_PROFILE)
}
pub(crate) fn evidence(e: &CallerEvidence) -> Result<()> {
    let s = slots(e);
    need(
        e.revision == CALLER_REVISION && is_profile(&e.profile) && !s.is_empty()
            && s.windows(2).all(|w| w[0] < w[1]) && s.iter().all(|x| standard::NULLS.contains(x))
            && profile_of(&s).is_ok_and(|p| p == e.profile)
            && e.fixtures == s.iter().map(|&x| fixture(&e.original_dxbc_sha256, x, &e.profile)).collect::<Vec<_>>()
            && e.unit_consumed_t4.is_none() && e.null_buffers.is_empty() && !e.grants_current_host_authority,
        "exact map typed-NULL descriptor evidence",
    )
}
/// After the generic projection: every image the PS declares inside the Standard630 source-null
/// set is a host NULL slot or a bound image of the variant with its source declaration (the
/// projection itself already proved each host slot is declared with its declared dimension).
pub(crate) fn coverage(p: &iridia::Program, e: &CallerEvidence) -> Result<()> {
    use iridia_naga as ir;
    let host = slots(e);
    let live = bound(&e.profile);
    let mut seen = vec![];
    for r in &p.interface.resources {
        let Some(d) = r.provenance.d3d else { continue };
        if d.class != iridia::D3dClass::ShaderResource || !standard::NULLS.contains(&d.register) {
            continue;
        }
        if live.contains(&d.register) {
            let g = p.global(r.id).ok_or_else(|| Error::Identity(format!("MapRoofWeighted1211: t{} has no source global", d.register)))?;
            let v = &p.module.global_variables[g];
            let class_ok = match &p.module.types[v.ty].inner {
                ir::TypeInner::Image { dim: ir::ImageDimension::D2, arrayed: true, class } => match d.register {
                    39 | 40 => matches!(class, ir::ImageClass::Depth { multi: false }),
                    _ => matches!(class, ir::ImageClass::Sampled { kind: ir::ScalarKind::Float, multi: false }),
                },
                _ => false,
            };
            need(d.space == 0 && r.count == 1 && class_ok, &format!("bound t{} is not its source 2D array declaration", d.register))?;
            seen.push(d.register);
            continue;
        }
        need(host.contains(&d.register), &format!("declared t{} is neither bound nor in the host NULL set", d.register))?;
    }
    seen.sort_unstable();
    need(seen == live, "the variant's bound images are declared")?;
    Ok(())
}

/// The map authority over one weighted Standard source pair.
pub struct MapRoofWeightedCapability {
    vertex: SourceIdentity,
    fragment: SourceIdentity,
    projection: CallerCapability,
}
impl MapRoofWeightedCapability {
    /// `null_images` = every PS image slot the map host binds as a typed NULL descriptor.
    pub fn seal(vs: &SourceShader, ps: &SourceShader, null_images: &[u32]) -> Result<Self> {
        need(vs.identity().stage == Stage::Vertex && ps.identity().stage == Stage::Fragment, "vertex/fragment source pair")?;
        let mut set = null_images.to_vec();
        set.sort_unstable();
        set.dedup();
        need(set.len() == null_images.len() && !set.is_empty() && set.iter().all(|s| standard::NULLS.contains(s)),
            "host typed-NULL image set is a subset of the Standard630 source-null set")?;
        let profile = profile_of(&set)?;
        let dxbc = ps.identity().dxbc_sha256.clone();
        let fixtures = set.iter().map(|&s| fixture(&dxbc, s, profile)).collect();
        let projection = CallerCapability {
            evidence: CallerEvidence { revision: CALLER_REVISION.into(), profile: profile.into(), original_dxbc_sha256: dxbc, fixtures, unit_consumed_t4: None, null_buffers: vec![], grants_current_host_authority: false },
            water_evidence: None,
        };
        evidence(projection.evidence())?;
        Ok(Self { vertex: vs.identity().clone(), fragment: ps.identity().clone(), projection })
    }
    /// The fragment projection capability for `projected_caller_contract` and
    /// `prepare_controlled_graphics(profile, ..)`.
    pub fn projection(&self) -> &CallerCapability {
        &self.projection
    }
    /// The host NULL slots this capability was sealed with.
    pub fn null_images(&self) -> Vec<u32> {
        slots(self.projection.evidence())
    }
    pub fn receipt(&self) -> Value {
        let profile = &self.projection.evidence().profile;
        json!({"profile": profile, "rule": profile, "host": HOST, "null_images": self.null_images(), "bound_images": bound(profile),
            "vertex_dxbc": self.vertex.dxbc_sha256, "fragment_dxbc": self.fragment.dxbc_sha256,
            "matched_null_rule": "Microsoft NULL-SRV reads of the declared dimension return zero",
            "authored_scene_authority": false, "grants_current_host_authority": false})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_sets_select_the_three_variants() {
        assert_eq!(profile_of(&standard::NULLS).unwrap(), PROFILE);
        assert_eq!(profile_of(&[30, 31, 32, 33, 41, 44, 45, 46, 47, 48]).unwrap(), SHADOW_PROFILE);
        assert_eq!(profile_of(&[33, 41, 44, 45, 46, 47, 48]).unwrap(), DECAL_PROFILE);
        assert!(profile_of(&[30, 31, 33, 39, 40]).is_err());
        assert!(profile_of(&[33, 39]).is_err());
        assert!(profile_of(&[33, 39, 40]).is_err());
    }
}
