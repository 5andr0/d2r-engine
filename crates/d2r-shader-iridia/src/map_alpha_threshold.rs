//! The original AlphaThreshold colour pixel program
//! (`ps_alpha_threshold_p`, renderer colour pass: depth EQUAL, no write) for
//! the streamed map, as a separately named authority.
//!
//! The colour PS declares the Standard key-10 slot group (t10/t11/t12 = Albedo/Normal/ORM, t34
//! environment cube, t37) and the light, shadow and decal images that the map host does not
//! have. The map host binds those as typed NULL descriptors, the same table it binds for the
//! Standard pair (`standard_map`). The PS declares no t41 and no t35, so its NULL set is the
//! Standard630 source-null set restricted to the slots it declares.
//!
//! The capability is sealed from (1) the source pair and (2) the map host's typed-NULL image
//! slots. It pins no program hash: the rule is structural, so another game patch prepares as
//! installed. It requires
//! - every host NULL slot is in the Standard630 source-null set (`standard_policy::NULLS`);
//! - the projection finds each of them declared as an image of its declared dimension;
//! - every image the PS declares inside that set is in the host set (nothing left half bound);
//! - the reads on those slots are the reviewed sample forms, replaced by the Microsoft NULL-SRV
//!   result (zero), exactly as the generic caller projection does for every other profile.
//!
//! The decal receiver ([`DECAL_PROFILE`]) is the same rule with t30 / t31 / t32 left out of the
//! host set: the PS declares them as `Texture2DArray` and reads them only inside its `t4 & 63`
//! decal loop under `cb2[20].x & 16`, the decal loop of the Standard model PS. The host binds its
//! decal arrays there. The variant is selected only by its own null set (none of t30..t32), so
//! every other set keeps [`PROFILE`] and its exact evidence.
//!
//! The shadow receivers ([`SHADOW_PROFILE`], and [`DECAL_SHADOW_PROFILE`] with the decal arrays
//! bound as well) leave t39 / t40 out of the host set: the PS declares them as `Texture2DArray`
//! and reads them only by its directional (t39 layer 0 with b10[14..17] at quality b10[31].w,
//! layer 1 with b10[18..21] at b10[33].w) and spot (t40 under a published b6 row) shadow
//! comparisons, the shadow code of the Standard model PS. The host binds its directional and spot
//! shadow arrays there, as the map Standard shadow receiver does. Both are bound or both NULL.
//!
//! No authored-scene, current-host or GPU authority is granted.
use super::{CallerCapability, CallerEvidence, NullImageFixture, CALLER_REVISION};
use super::standard_policy as standard;
use crate::{Error, Result, SourceIdentity, SourceShader, Stage};
use serde_json::{json, Value};

pub const PROFILE: &str = "map-alpha-threshold-typed-null1129-v1";
pub const RULE: &str = "map-alpha-threshold-typed-null1129-v1";
/// The colour pair with the decal arrays t30..t32 physical (module docs).
pub const DECAL_PROFILE: &str = "map-alpha-threshold-decal-receiver1210-v1";
/// The images the decal receiver binds instead of typed NULLs.
pub const DECAL_IMAGES: [u32; 3] = [30, 31, 32];
/// The colour pair with the shadow arrays t39 / t40 physical (module docs).
pub const SHADOW_PROFILE: &str = "map-alpha-threshold-shadow-receiver1212-v1";
/// The colour pair with t30..t32 and t39 / t40 physical (module docs).
pub const DECAL_SHADOW_PROFILE: &str = "map-alpha-threshold-decal-shadow-receiver1212-v1";
/// The directional and spot shadow images the shadow receivers bind instead of typed NULLs.
pub const SHADOW_IMAGES: [u32; 2] = [39, 40];
/// The host-provenance tag of the fixtures: the map host's typed-NULL descriptor rule (the same
/// rule as the map Standard authority).
pub const HOST: &str = super::standard_map::HOST;

fn need(b: bool, s: &str) -> Result<()> {
    if b { Ok(()) } else { Err(Error::Identity(format!("MapAlphaThreshold1129: {s}"))) }
}
fn all_or_none(null_images: &[u32], set: &[u32], what: &str) -> Result<bool> {
    match set.iter().filter(|s| null_images.contains(s)).count() {
        n if n == set.len() => Ok(true),
        0 => Ok(false),
        _ => Err(Error::Identity(format!("MapAlphaThreshold1129: {what} are either all NULL or all bound"))),
    }
}
/// The profile a host NULL set selects: t30..t32 all NULL or all bound, t39 / t40 both NULL or
/// both bound ([`PROFILE`], [`DECAL_PROFILE`], [`SHADOW_PROFILE`], [`DECAL_SHADOW_PROFILE`]); a
/// set that splits either group is refused.
pub fn profile_of(null_images: &[u32]) -> Result<&'static str> {
    let decals_null = all_or_none(null_images, &DECAL_IMAGES, "t30..t32")?;
    let shadows_null = all_or_none(null_images, &SHADOW_IMAGES, "t39 / t40")?;
    Ok(match (decals_null, shadows_null) {
        (true, true) => PROFILE,
        (false, true) => DECAL_PROFILE,
        (true, false) => SHADOW_PROFILE,
        (false, false) => DECAL_SHADOW_PROFILE,
    })
}
pub(crate) fn is_profile(profile: &str) -> bool {
    matches!(profile, PROFILE | DECAL_PROFILE | SHADOW_PROFILE | DECAL_SHADOW_PROFILE)
}
fn rule(profile: &str) -> &'static str {
    match profile {
        DECAL_PROFILE => DECAL_PROFILE,
        SHADOW_PROFILE => SHADOW_PROFILE,
        DECAL_SHADOW_PROFILE => DECAL_SHADOW_PROFILE,
        _ => RULE,
    }
}
/// The images the variant of `profile` binds inside the source-null set.
fn bound(profile: &str) -> &'static [u32] {
    match profile {
        DECAL_PROFILE => &DECAL_IMAGES,
        SHADOW_PROFILE => &SHADOW_IMAGES,
        DECAL_SHADOW_PROFILE => &[30, 31, 32, 39, 40],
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
        rule_revision: rule(profile).into(),
    }
}
fn slots(e: &CallerEvidence) -> Vec<u32> {
    e.fixtures.iter().map(|f| f.binding.wrapping_sub(32)).collect()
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
/// set is one of the host NULL slots (the projection itself already proved each host slot is
/// declared with its declared dimension) or a bound image of the variant with its source
/// declaration: t30..t32 float 2D arrays, t39 / t40 depth 2D arrays (their comparison reads).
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
            let g = p.global(r.id).ok_or_else(|| Error::Identity(format!("MapAlphaThreshold1129: t{} has no source global", d.register)))?;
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

/// The map authority over one AlphaThreshold colour source pair.
pub struct MapAlphaThresholdCapability {
    vertex: SourceIdentity,
    fragment: SourceIdentity,
    projection: CallerCapability,
}
impl MapAlphaThresholdCapability {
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
    /// `prepare_controlled_graphics(PROFILE, ..)`.
    pub fn projection(&self) -> &CallerCapability {
        &self.projection
    }
    /// The host NULL slots this capability was sealed with.
    pub fn null_images(&self) -> Vec<u32> {
        slots(self.projection.evidence())
    }
    pub fn receipt(&self) -> Value {
        let profile = &self.projection.evidence().profile;
        json!({"profile": profile, "rule": rule(profile), "host": HOST, "null_images": self.null_images(), "bound_images": bound(profile),
            "vertex_dxbc": self.vertex.dxbc_sha256, "fragment_dxbc": self.fragment.dxbc_sha256,
            "matched_null_rule": "Microsoft NULL-SRV reads of the declared dimension return zero",
            "authored_scene_authority": false, "grants_current_host_authority": false})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_sets_select_the_four_variants() {
        assert_eq!(profile_of(&[30, 31, 32, 33, 39, 40, 44, 45, 46, 47, 48]).unwrap(), PROFILE);
        assert_eq!(profile_of(&[33, 39, 40, 44, 45, 46, 47, 48]).unwrap(), DECAL_PROFILE);
        assert_eq!(profile_of(&[30, 31, 32, 33, 44, 45, 46, 47, 48]).unwrap(), SHADOW_PROFILE);
        assert_eq!(profile_of(&[33, 44, 45, 46, 47, 48]).unwrap(), DECAL_SHADOW_PROFILE);
        // a split group is refused
        assert!(profile_of(&[30, 31, 32, 33, 39, 44]).is_err());
        assert!(profile_of(&[30, 31, 33, 39, 40]).is_err());
        assert_eq!(bound(DECAL_SHADOW_PROFILE), [30, 31, 32, 39, 40]);
        assert!([PROFILE, DECAL_PROFILE, SHADOW_PROFILE, DECAL_SHADOW_PROFILE].iter().all(|p| is_profile(p)));
        assert_eq!(rule(PROFILE), RULE);
        assert_eq!(rule(SHADOW_PROFILE), SHADOW_PROFILE);
    }
}
