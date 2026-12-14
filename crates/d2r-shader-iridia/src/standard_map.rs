//! The original Standard pair for the streamed map (a separately named authority).
//!
//! The authored-scene authority (`standard_policy`) seals the Standard pair over the authored
//! scene's contract, closure, fixture banks and lights. The map renderer draws the
//! same original pair with its own inputs and never has those scene inputs. What the compiler
//! needs from the host is only the set of image slots the host binds as typed NULL descriptors:
//! the Standard630 projection zeroes exactly the samples of those slots.
//!
//! This authority is sealed from (1) the source pair and (2) the map host's typed-NULL image slot
//! set, and accepts it only when that set is exactly the Standard630 source-null set (the map binds
//! the six physical images `PHYSICAL` and a typed NULL descriptor on every other declared image,
//! the host renderer's default slots). It then runs the unchanged Standard630 projection
//! (`standard_policy::project`) and the unchanged physical caller check
//! (`standard_policy::contract`). It grants no authored-scene authority: the authored-scene
//! profile still refuses without its own sealed source.
use super::{CallerCapability, CallerEvidence, CallerProjectionReport, NullImageFixture, CALLER_REVISION};
use super::standard_policy as standard;
use crate::resource_contract::CallerContract;
use crate::{Error, PreparedShader, Result, SourceIdentity, SourceShader, Stage};
use serde_json::{json, Value};

pub const PROFILE: &str = "map-standard-typed-null1129-v1";
pub const RULE: &str = "map-standard-typed-null1129-v1";
pub const SHADOW_PROFILE: &str = "map-standard-shadow-receiver1129-v1";
pub const SHADOW_NULLS: [u32; 10] = [30, 31, 32, 33, 41, 44, 45, 46, 47, 48];
/// The shadow receiver with the decal arrays t30 / t31 / t32 physical as well (the
/// source declares them `Texture2DArray`; they are read only inside the `t4 & 63` decal loop under `cb2[20].x & 16`).
pub const DECAL_PROFILE: &str = "map-standard-decal-receiver1209-v1";
pub const DECAL_NULLS: [u32; 7] = [33, 41, 44, 45, 46, 47, 48];
/// The three sealed variants of the map Standard pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// Every non-physical image a typed NULL ([`PROFILE`]).
    Typed,
    /// t39 / t40 live ([`SHADOW_PROFILE`]).
    Shadow,
    /// t39 / t40 and t30..t32 live ([`DECAL_PROFILE`]).
    Decal,
}
impl Variant {
    pub fn shadows(self) -> bool {
        self != Self::Typed
    }
    pub fn decals(self) -> bool {
        self == Self::Decal
    }
    pub fn profile(self) -> &'static str {
        match self { Self::Typed => PROFILE, Self::Shadow => SHADOW_PROFILE, Self::Decal => DECAL_PROFILE }
    }
    pub fn nulls(self) -> &'static [u32] {
        match self { Self::Typed => &standard::NULLS, Self::Shadow => &SHADOW_NULLS, Self::Decal => &DECAL_NULLS }
    }
    fn of_profile(profile: &str) -> Option<Self> {
        [Self::Typed, Self::Shadow, Self::Decal].into_iter().find(|v| v.profile() == profile)
    }
    fn physical_images(self) -> Vec<u32> {
        match self { Self::Typed => standard::PHYSICAL.to_vec(), Self::Shadow => vec![10, 11, 12, 34, 35, 37, 39, 40], Self::Decal => vec![10, 11, 12, 30, 31, 32, 34, 35, 37, 39, 40] }
    }
}
/// Receipt key in the prepared caller contracts.
pub const RECEIPT_KEY: &str = "map_standard1129";
/// The host-provenance tag of the fixtures: the map host's typed-NULL descriptor rule.
pub const HOST: &str = "map-host-typed-null-descriptors-default-slots-v1";

fn need(b: bool, s: &str) -> Result<()> {
    if b { Ok(()) } else { Err(Error::Identity(format!("MapStandard1129: {s}"))) }
}
/// The host's NULL descriptor of one source-null slot (the same typed shapes as the
/// authored-scene fixtures: 33 cube, 39/40 2D array, 45..48 3D, others 2D).
fn fixture(ps_dxbc: &str, s: u32, profile: &str) -> NullImageFixture {
    NullImageFixture {
        profile: profile.into(),
        original_dxbc_sha256: ps_dxbc.into(),
        group: 1,
        binding: 32 + s,
        original_register: format!("ps:t{s}"),
        api: "D3D12-descriptor-table-null-SRV".into(),
        resource_is_null: true,
        dimension: match s { 33 => "TextureCube", 39 | 40 => "Texture2DArray", 45..=48 => "Texture3D", _ => "Texture2D" }.into(),
        format: "R32G32B32A32_FLOAT".into(),
        array_layers: if matches!(s, 39 | 40) { 1 } else { 0 },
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
fn fixtures(ps_dxbc: &str, profile: &str, nulls: &[u32]) -> Vec<NullImageFixture> {
    nulls.iter().map(|&s| fixture(ps_dxbc, s, profile)).collect()
}
pub(crate) fn evidence(e: &CallerEvidence) -> Result<Variant> {
    let variant = Variant::of_profile(&e.profile).ok_or_else(|| Error::Identity("MapStandard1129: unrecognized projection profile".into()))?;
    need(
        e.revision == CALLER_REVISION && e.fixtures == fixtures(&e.original_dxbc_sha256, &e.profile, variant.nulls())
            && e.unit_consumed_t4.is_none() && e.null_buffers.is_empty() && !e.grants_current_host_authority,
        "exact map typed-NULL descriptor evidence",
    )?;
    Ok(variant)
}

/// The map authority over one source pair.
pub struct MapStandardCapability {
    vertex: SourceIdentity,
    fragment: SourceIdentity,
    projection: CallerCapability,
}
impl MapStandardCapability {
    /// `null_images` = every PS image slot the map host binds as a typed NULL descriptor.
    pub fn seal(vs: &SourceShader, ps: &SourceShader, null_images: &[u32]) -> Result<Self> {
        need(vs.identity().stage == Stage::Vertex && ps.identity().stage == Stage::Fragment, "vertex/fragment source pair")?;
        let mut set = null_images.to_vec();
        set.sort_unstable();
        set.dedup();
        need(set.len() == null_images.len(), "duplicate host typed-NULL slot")?;
        let variant = [Variant::Typed, Variant::Shadow, Variant::Decal].into_iter().find(|v| set == v.nulls())
            .ok_or_else(|| Error::Identity("MapStandard1129: host typed-NULL set matches an exact Standard variant".into()))?;
        let profile = variant.profile();
        let dxbc = ps.identity().dxbc_sha256.clone();
        let projection = CallerCapability {
            evidence: CallerEvidence { revision: CALLER_REVISION.into(), profile: profile.into(), original_dxbc_sha256: dxbc.clone(), fixtures: fixtures(&dxbc, profile, &set), unit_consumed_t4: None, null_buffers: vec![], grants_current_host_authority: false },
            water_evidence: None,
        };
        Ok(Self { vertex: vs.identity().clone(), fragment: ps.identity().clone(), projection })
    }
    pub(crate) fn projection(&self) -> &CallerCapability {
        &self.projection
    }
    pub(crate) fn recheck(&self, vs: &SourceShader, ps: &SourceShader) -> Result<()> {
        need(vs.identity() == &self.vertex && ps.identity() == &self.fragment, "same source pair")?;
        evidence(self.projection.evidence()).map(|_| ())
    }
    pub(crate) fn receipt(&self) -> Value {
        let profile = self.projection.evidence().profile.as_str();
        let mut value = impl_receipt(profile);
        value["null_images"] = json!(self.projection.evidence().fixtures.iter().map(|f| f.binding - 32).collect::<Vec<_>>());
        value["physical_images"] = json!(Variant::of_profile(profile).map(Variant::physical_images).unwrap_or_default());
        value["vertex_dxbc"] = json!(self.vertex.dxbc_sha256);
        value["fragment_dxbc"] = json!(self.fragment.dxbc_sha256);
        value["grants_current_host_authority"] = json!(false);
        value
    }
}

/// The receipt `prepare_graphics_impl` writes under [`RECEIPT_KEY`] for this profile.
pub(crate) fn impl_receipt(profile: &str) -> Value {
    json!({"profile": profile, "rule": profile, "host": HOST, "projection": standard::RULE, "authored_scene_authority": false})
}
/// The unchanged Standard630 projection under this authority's evidence.
pub(crate) fn apply(p: &mut iridia::Program, cap: &CallerCapability) -> Result<CallerProjectionReport> {
    match evidence(cap.evidence())? {
        Variant::Typed => standard::project(p, cap.evidence(), standard::Shape::Warn("MapStandard1129")),
        Variant::Shadow => standard::project_with_slots(p, cap.evidence(), standard::Shape::Warn("MapStandard1129 shadow receiver"), &SHADOW_NULLS),
        Variant::Decal => standard::project_with_slots(p, cap.evidence(), standard::Shape::Warn("MapStandard1209 decal receiver"), &DECAL_NULLS),
    }
}
pub(crate) fn contract(stage: Stage, c: &CallerContract, projected: bool, variant: Variant) -> Result<()> {
    standard::contract_variant(stage, c, projected, variant.shadows(), variant.decals())
}
/// Cache revalidation of a prepared stage of this profile.
pub(crate) fn cached(p: &PreparedShader) -> Result<()> {
    let profile = p.caller_contract()["profile"].as_str().unwrap_or_default();
    let Some(variant) = Variant::of_profile(profile) else {
        return need(p.caller_contract()[RECEIPT_KEY].is_null(), "map Standard receipt on another profile");
    };
    let nulls = variant.nulls();
    let r = &p.caller_contract()[RECEIPT_KEY];
    need(*r == impl_receipt(profile) && p.identity().passes.get(profile) == Some(&1) && p.payload().kind() == "controlled-spirv104", "map Standard cached receipt/passes/payload")?;
    contract(p.stage(), &p.resource_contract()?, p.stage() == Stage::Fragment, variant)?;
    if p.stage() == Stage::Fragment {
        let report: CallerProjectionReport = serde_json::from_value(p.manifest()["caller_projection"].clone())?;
        need(evidence(&report.evidence)? == variant, "cached projection profile")?;
        let mut slots = report.unread_resources.iter().map(|u| u.register).collect::<Vec<_>>();
        slots.sort_unstable();
        need(slots == nulls, "cached source-null declaration coverage")?;
    }
    Ok(())
}
