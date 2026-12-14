//! Material passes used by the stock LOD0 Zombie actor.
use crate::alpha_threshold::{contract, source_shared, triangle_list};
use crate::{
    Result,
    map_hair::{ActorHairPrograms, HairShaders},
};
use d2r_shader_iridia::{PreparedGraphics, Stage, resource_contract::CallerContract};
fn bad(e: impl ToString) -> crate::Error {
    crate::Error::Invalid(e.to_string())
}
fn pair(
    shaders: &HairShaders,
    limits: &wgpu::Limits,
    depth: bool,
    key: u32,
) -> Result<PreparedGraphics> {
    actor_pair(shaders, limits, depth, if depth { "ps_models_velocity_p" } else { "ps_models_p" }, key)
}

pub(crate) fn actor_pair(shaders: &HairShaders, limits: &wgpu::Limits, depth: bool, ps: &str, key: u32) -> Result<PreparedGraphics> {
    let (vs, name) = if depth { ("vs_models_shadows_v", "ActorDepthVertex4") } else { ("vs_models_v", "ActorVertex4") };
    let read = |name: &str, k, stage| {
        let path = format!("data/hd/shaders/{name}.bin");
        let bytes = shaders.get(&path)?;
        // the shared container's digest is computed once while it lives (this
        // runs on every Ghostly/Zombie visibility switch, before the PREPARED memo keyed by the identity).
        source_shared(&path, &bytes, k, stage)
    };
    let v = read(vs, 4, Stage::Vertex).map_err(bad)?;
    let f = read(ps, key, Stage::Fragment).map_err(bad)?;
    // One translation per source pair and target in the process (Ghostly and
    // Zombie surfaces rebind on every visibility switch), and on disk between starts when the
    // actor program cache is on. A stored entry passes the same profile and identity checks.
    let target = ActorHairPrograms::target(limits);
    let memo = serde_json::to_string(&(v.identity(), f.identity(), &target)).map_err(bad)?;
    let programs = PREPARED.get_or_init(Default::default);
    if let Some(found) = programs.lock().unwrap_or_else(|p| p.into_inner()).get(&memo) {
        return Ok(found.clone());
    }
    let profile = format!("zombie-material-{ps}-{key}");
    let caller_value = crate::map_hair::hair_contracts()?["actor"][name]["caller"].clone();
    let caller: CallerContract = serde_json::from_value(caller_value.clone()).map_err(bad)?;
    let caller_fs = contract(&f, 1).map_err(bad)?;
    let draw = triangle_list();
    let dir = crate::actor_prepare_cache::current();
    let key = serde_json::json!({"caller_vertex": caller_value, "caller_fragment": caller_fs, "draw": draw, "target": target});
    let prepared = crate::actor_prepare_cache::graphics(dir.as_deref(), &profile, &v, &f, key, || {
        let out = d2r_shader_iridia::prepare_controlled_graphics(&profile, &v, &f, &caller, &caller_fs, &draw, &target, None)?;
        out.validate_for_profile(&profile, v.identity(), f.identity())?;
        Ok(out)
    })
    .map_err(bad)?;
    programs.lock().unwrap_or_else(|p| p.into_inner()).insert(memo, prepared.clone());
    Ok(prepared)
}

static PREPARED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, PreparedGraphics>>> = std::sync::OnceLock::new();

use crate::map_actor::ActorSet;
use crate::map_skin::{
    SkinGpu, SkinMaterial, SurfacePass, prepare_lookup,
};
use std::{path::Path, sync::Arc};
pub(crate) fn cutout(
    r: &mut d2r_assets::gr2::Reader,
    mesh: usize,
    material: u32,
) -> Result<Option<(f32, SkinMaterial)>> {
    let root = r.root();
    let f = r.find(root, "Meshes")?;
    let m = *r
        .array(f)?
        .get(mesh)
        .ok_or_else(|| bad("Zombie mesh binding"))?;
    let f = r.find(m, "MaterialBindings")?;
    let b = *r
        .array(f)?
        .get(material as usize)
        .ok_or_else(|| bad("Zombie material binding"))?;
    let f = r.find(b, "Material")?;
    let mat = r.object(f)?;
    let f = r.find(mat, "ExtendedData")?;
    let x = r.object(f)?;
    if !r.has(x, "technique")? {
        return Ok(None);
    }
    let f = r.find(x, "technique")?;
    if r.string(f)? != "VariantMaterial" {
        return Ok(None);
    }
    let f = r.find(x, "PrimaryAlphaThresholdEnabled")?;
    if r.number(f, 0)? == 0. {
        return Ok(None);
    }
    let f = r.find(x, "SkinShading")?;
    let kind = f.member.kind;
    let skin_shading = r.number(f, 0)?;
    let ds = r.find(x, "IsDoubleSided")?;
    let sec = r.find(x, "SecondaryAlphaThresholdEnabled")?;
    if skin_shading != 0. || r.number(ds, 0)? == 0. || r.number(sec, 0)? != 0. {
        return Err(bad("unsupported Zombie cutout flags"));
    }
    let f = r.find(x, "PrimaryAlphaThreshold")?;
    let cutoff = r.number(f, 0)?;
    if !cutoff.is_finite() {
        return Err(bad("nonfinite Zombie cutout threshold"));
    }
    Ok(Some((cutoff, SkinMaterial { skin_shading, kind })))
}

#[derive(Clone)]
pub struct Programs {
    body: PreparedGraphics,
    cloth: PreparedGraphics,
    depth: PreparedGraphics,
    lookup: d2r_shader_iridia::PreparedShader,
}
impl Programs {
    pub fn load(
        actor: &ActorSet,
        limits: &wgpu::Limits,
        read: &dyn Fn(&str) -> std::result::Result<Vec<u8>, String>,
    ) -> Result<Self> {
        let mut shaders = actor
            .shaders
            .clone()
            .ok_or_else(|| bad("missing Zombie actor shaders"))?;
        let v = "data/hd/shaders/ps_models_velocity_p.bin";
        if shaders.get(v).is_err() {
            shaders
                .files
                .push((v.into(), Arc::from(read(v).map_err(bad)?), "installed game"));
        }
        Ok(Self {
            body: pair(&shaders, limits, false, 56)?,
            cloth: pair(&shaders, limits, false, 8)?,
            depth: pair(&shaders, limits, true, 1)?,
            lookup: prepare_lookup(&shaders, limits)?.0,
        })
    }

    /// Compiles this unit's Zombie surface pipelines and skin lookup into the
    /// shared caches (worker thread), so a later frame-thread [`Gpu::bind`] only binds.
    pub fn prewarm(&self, owner: &crate::precise_stage::PreciseOwner, a: &ActorSet) -> Result<()> {
        use crate::map_skin::surface_pipeline;
        if !a.skin.is_empty() {
            crate::map_skin::shared_lookup(owner, &self.lookup)?;
            surface_pipeline(owner, &self.body, SurfacePass::MonsterSkin)?;
        }
        if let Some((cutoff, _)) = a.zombie_cutouts.first() {
            surface_pipeline(owner, &self.depth, SurfacePass::CutoutDepth(*cutoff))?;
            surface_pipeline(owner, &self.cloth, SurfacePass::CutoutColour)?;
        }
        Ok(())
    }
}

pub struct Gpu {
    body: Option<SkinGpu>,
    cloth: Vec<(SkinGpu, SkinGpu)>,
    pub covers: Vec<(usize, u32)>,
}
impl Gpu {
    #[allow(clippy::too_many_arguments)]
    pub fn bind(
        owner: &crate::precise_stage::PreciseOwner,
        root: &Path,
        p: &Programs,
        a: &ActorSet,
        views: &[(String, wgpu::TextureView)],
        lights: &[wgpu::Buffer; 3],
        bank: &[u8],
        donor: &[(u32, wgpu::TextureView)],
        shadows: Option<crate::map_standard::StandardShadows<'_>>,
    ) -> Result<Self> {
        let body = if a.skin.is_empty() {
            None
        } else {
            let lut = crate::map_skin::shared_lookup(owner, &p.lookup)?;
            Some(SkinGpu::bind_surface(
                owner,
                root,
                &p.body,
                Some(lut),
                SurfacePass::MonsterSkin,
                &a.skin,
                views,
                lights,
                bank,
                donor, shadows,
            )?)
        };
        let mut covers = body.as_ref().map_or_else(Vec::new, |s| s.covers.clone());
        let skin_groups = covers.len();
        let mut cloth = Vec::new();
        for (cutoff, meshes) in &a.zombie_cutouts {
            let bind = |pair, pass| {
                SkinGpu::bind_surface(
                    owner, root, pair, None, pass, meshes, views, lights, bank, donor, shadows,
                )
            };
            let depth = bind(&p.depth, SurfacePass::CutoutDepth(*cutoff))?;
            let colour = bind(&p.cloth, SurfacePass::CutoutColour)?;
            covers.extend_from_slice(&colour.covers);
            cloth.push((depth, colour));
        }
        println!(
            "906 Zombie material original skin groups={} cutout groups={}",
            skin_groups,
            covers.len() - skin_groups
        );
        Ok(Self {
            body,
            cloth,
            covers,
        })
    }
    pub fn stage(
        &mut self,
        q: &wgpu::Queue,
        bank: &[u8],
        src: &[u8],
        skin: &[[f32; 16]],
        authored_palette: bool,
    ) -> Result<()> {
        if let Some(body) = &mut self.body {
            body.stage_surface(q, bank, src, skin, authored_palette)?;
        }
        for (d, c) in &mut self.cloth {
            d.stage(q, bank, src, skin)?;
            c.stage_surface(q, bank, src, skin, authored_palette)?;
        }
        Ok(())
    }
    pub fn record(&self, p: &mut wgpu::RenderPass<'_>) {
        if let Some(body) = &self.body {
            body.record(p);
        }
        for (d, _) in &self.cloth {
            d.record(p)
        }
        for (_, c) in &self.cloth {
            c.record(p)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "reads installed Zombie LOD0 material bindings"]
    fn zombie_material_source_groups() {
        let game = d2r_assets::gamefiles::require();
        for (part, wanted) in [
            ("head_lit", vec![]),
            ("larm_lit", vec!["wrist_cloth_litShape"]),
            ("legs_lit", vec!["pants_litShape"]),
            ("special1_lit", vec!["vest_lit_rightShape"]),
            ("special2_lit", vec!["vest_lit_leftShape"]),
            ("special3_bld", vec![]),
        ] {
            let data = game.read(&format!("data/hd/character/enemy/zombie1/{part}_lod0.model")).unwrap();
            let mut reader = d2r_assets::gr2::Reader::new(&data).unwrap();
            let model = d2r_assets::model::read_model(&mut reader).unwrap();
            let visible_layers = if part.starts_with("special") { 1 } else { 9 };
            let mut actual = Vec::new();
            for (index, mesh) in model.meshes.iter().enumerate().filter(|(_, m)| m.render_layer & visible_layers != 0) {
                for group in &mesh.groups {
                    if let Some((threshold, _)) = cutout(&mut reader, index, group.material).unwrap() {
                        assert_eq!(threshold, 0.5, "{}", mesh.name);
                        actual.push(mesh.name.as_str());
                    }
                }
            }
            assert_eq!(actual, wanted, "{part}");
        }
    }
    #[test]
    #[ignore = "reads installed shader containers"]
    fn zombie_material_source_pairs() {
        let g = d2r_assets::gamefiles::require();
        let mut shaders = HairShaders::default();
        for n in [
            "vs_models_v",
            "vs_models_shadows_v",
            "ps_models_p",
            "ps_models_velocity_p",
        ] {
            let p = format!("data/hd/shaders/{n}.bin");
            shaders
                .files
                .push((p.clone(), g.read(&p).unwrap().into(), "installed"));
        }
        for (depth, key) in [(true, 1), (false, 8), (false, 56)] {
            let p = pair(&shaders, &wgpu::Limits::default(), depth, key);
            println!(
                "Zombie pair depth={depth} key={key}: {:?}",
                p.as_ref().map(|p| &p.fragment.identity().payload_sha256)
            );
            assert!(p.is_ok());
        }
    }
}
