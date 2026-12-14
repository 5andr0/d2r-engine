//! The original LavaMaterial pair (`vs_lava_v` / `ps_lava_p`, the River of Flame flow surface) for
//! the streamed map, as a separately named authority.
//!
//! It is the structural rule of `map_variant_body`, under its own name. `ps_lava_p` declares the
//! terrain-family slot group of `ps_water_p` with t11..t14 as Texture2DArray and no t43. The map host
//! binds the Water source-null set (t33, t39, t40, t44..t48, `water_policy` NULLS) as typed NULL
//! descriptors, as the water pass does; the program's reads of them are exactly the reviewed
//! sample forms of the generic projection (t39 50 = 10 exact + 40 comparison, t33 / t40 4
//! comparison, t44..t48 1 exact each).
//!
//! The capability is sealed from (1) the source pair and (2) the host NULL image slots, which must
//! be the whole Water source-null set. It pins no program hash (structural rule; another patch
//! prepares as installed). The projection replaces those reads with the Microsoft NULL-SRV result
//! (zero), exactly as for every other profile, and `coverage` proves no slot of the set is left
//! declared and unbound.
//!
//! No authored-scene, current-host or GPU authority is granted.
use super::{CallerCapability, CallerEvidence, NullImageFixture, CALLER_REVISION};
use crate::{Error, Result, SourceIdentity, SourceShader, Stage};
use serde_json::{json, Value};

pub const PROFILE: &str = "map-lava-typed-null1261-v1";
pub const RULE: &str = "map-lava-typed-null1261-v1";
/// The Water source-null set (`water_policy` NULLS), the host NULL set of the lava pass.
pub const NULLS: [u32; 8] = [33, 39, 40, 44, 45, 46, 47, 48];
/// The host-provenance tag of the fixtures: the map host's typed-NULL descriptor rule (the same
/// rule as the map Standard and VariantMaterial body authorities).
pub const HOST: &str = super::standard_map::HOST;

fn need(b: bool, s: &str) -> Result<()> {
    if b { Ok(()) } else { Err(Error::Identity(format!("MapLava1261: {s}"))) }
}
/// The host's NULL descriptor of one slot, of the slot's declared dimension (a matched NULL).
fn fixture(ps_dxbc: &str, s: u32) -> NullImageFixture {
    NullImageFixture {
        profile: PROFILE.into(),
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
        rule_revision: RULE.into(),
    }
}
fn slots(e: &CallerEvidence) -> Vec<u32> {
    e.fixtures.iter().map(|f| f.binding.wrapping_sub(32)).collect()
}
pub(crate) fn evidence(e: &CallerEvidence) -> Result<()> {
    let s = slots(e);
    need(
        e.revision == CALLER_REVISION && e.profile == PROFILE && !s.is_empty()
            && s.windows(2).all(|w| w[0] < w[1]) && s.iter().all(|x| NULLS.contains(x))
            && e.fixtures == s.iter().map(|&x| fixture(&e.original_dxbc_sha256, x)).collect::<Vec<_>>()
            && e.unit_consumed_t4.is_none() && e.null_buffers.is_empty() && !e.grants_current_host_authority,
        "exact map typed-NULL descriptor evidence",
    )
}
/// After the generic projection: every image the PS declares inside the Water source-null
/// set is one of the host NULL slots (the projection itself already proved each host slot is
/// declared with its declared dimension).
pub(crate) fn coverage(p: &iridia::Program, e: &CallerEvidence) -> Result<()> {
    let host = slots(e);
    for r in &p.interface.resources {
        if let Some(d) = r.provenance.d3d {
            if d.class == iridia::D3dClass::ShaderResource && NULLS.contains(&d.register) {
                need(host.contains(&d.register), &format!("declared t{} is neither bound nor in the host NULL set", d.register))?;
            }
        }
    }
    Ok(())
}

/// The map authority over one LavaMaterial source pair.
pub struct MapLavaCapability {
    vertex: SourceIdentity,
    fragment: SourceIdentity,
    projection: CallerCapability,
}
impl MapLavaCapability {
    /// `null_images` = every PS image slot the map host binds as a typed NULL descriptor.
    pub fn seal(vs: &SourceShader, ps: &SourceShader, null_images: &[u32]) -> Result<Self> {
        need(vs.identity().stage == Stage::Vertex && ps.identity().stage == Stage::Fragment, "vertex/fragment source pair")?;
        let mut set = null_images.to_vec();
        set.sort_unstable();
        set.dedup();
        need(set.len() == null_images.len() && set == NULLS, "host typed-NULL image set is the Water source-null set")?;
        let dxbc = ps.identity().dxbc_sha256.clone();
        let fixtures = set.iter().map(|&s| fixture(&dxbc, s)).collect();
        let projection = CallerCapability {
            evidence: CallerEvidence { revision: CALLER_REVISION.into(), profile: PROFILE.into(), original_dxbc_sha256: dxbc, fixtures, unit_consumed_t4: None, null_buffers: vec![], grants_current_host_authority: false },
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
        json!({"profile": PROFILE, "rule": RULE, "host": HOST, "null_images": self.null_images(),
            "vertex_dxbc": self.vertex.dxbc_sha256, "fragment_dxbc": self.fragment.dxbc_sha256,
            "matched_null_rule": "Microsoft NULL-SRV reads of the declared dimension return zero",
            "authored_scene_authority": false, "grants_current_host_authority": false})
    }
}
