//! The original GlassMaterial pair (`vs_glass_v` / `ps_glass_p`: the Crystal Sword blade, lantern glass, bottles and
//! the map's glass props) as its own named authority (glass-material-followup-1211).
//!
//! Structural rule, like `map_lava`: `ps_glass_p` declares the terrain-family slot group with the Water
//! source-null set (t33, t39, t40, t44..t48, `water_policy` NULLS), which the host binds as typed NULL descriptors.
//! The glass-specific images stay host-bound and outside this set: t10..t14 (the constructor's maps), t30..t32 (the
//! decal arrays, read only under the decal receiver bit) and t43 (the scene colour the program refracts).
//!
//! The capability is sealed from (1) the source pair, which must be the glass programs (`vs_glass_v` / `ps_glass_p`
//! by path), and (2) the host NULL image slots, which must be the whole Water source-null set. It pins no program
//! hash (another patch prepares as installed). The projection replaces those reads with the Microsoft NULL-SRV result
//! (zero), exactly as for every other profile, and `coverage` proves no slot of the set is left declared and unbound.
//!
//! No authored-scene, current-host or GPU authority is granted.
use super::{CallerCapability, CallerEvidence, NullImageFixture, CALLER_REVISION};
use crate::{Error, Result, SourceIdentity, SourceShader, Stage};
use serde_json::{json, Value};

pub const PROFILE: &str = "map-glass-typed-null1211-v1";
pub const RULE: &str = "map-glass-typed-null1211-v1";
/// The Water source-null set (`water_policy` NULLS), the host NULL set of the glass pass.
pub const NULLS: [u32; 8] = [33, 39, 40, 44, 45, 46, 47, 48];
/// The host-provenance tag of the fixtures: the map host's typed-NULL descriptor rule (the same
/// rule as the map Standard and VariantMaterial body authorities).
pub const HOST: &str = super::standard_map::HOST;

/// The original program files of the pair (installed `data/hd/shaders`).
pub const VS: &str = "vs_glass_v.bin";
pub const PS: &str = "ps_glass_p.bin";
/// `path` is the source identity path: the installed program path, `#key` appended by the map source reader.
fn is_glass(path: &str, file: &str) -> bool {
    let p = path.split('#').next().unwrap_or(path);
    p.replace('\\', "/").rsplit('/').next().is_some_and(|f| f.eq_ignore_ascii_case(file))
}

fn need(b: bool, s: &str) -> Result<()> {
    if b { Ok(()) } else { Err(Error::Identity(format!("MapGlass1211: {s}"))) }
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

/// The map authority over one GlassMaterial source pair.
pub struct MapGlassCapability {
    vertex: SourceIdentity,
    fragment: SourceIdentity,
    projection: CallerCapability,
}
impl MapGlassCapability {
    /// `null_images` = every PS image slot the map host binds as a typed NULL descriptor.
    pub fn seal(vs: &SourceShader, ps: &SourceShader, null_images: &[u32]) -> Result<Self> {
        need(vs.identity().stage == Stage::Vertex && ps.identity().stage == Stage::Fragment, "vertex/fragment source pair")?;
        need(is_glass(&vs.identity().path, VS) && is_glass(&ps.identity().path, PS), "the source pair is vs_glass_v / ps_glass_p")?;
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

#[cfg(test)]
mod tests {
    #[test]
    fn glass_source_identity_paths() {
        // The map source reader names a program `<installed path>#<key>`.
        assert!(super::is_glass("data/hd/shaders/vs_glass_v.bin#0", super::VS));
        assert!(super::is_glass("data/hd/shaders/ps_glass_p.bin#5", super::PS));
        assert!(super::is_glass("data/hd/shaders/PS_GLASS_P.bin", super::PS));
        assert!(!super::is_glass("data/hd/shaders/ps_lava_p.bin#0", super::PS));
        assert!(!super::is_glass("data/hd/shaders/vs_glass_v.bin#0", super::PS));
    }
}
