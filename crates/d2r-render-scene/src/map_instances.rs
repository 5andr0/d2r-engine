//! parts B1.2a (memory DESIGN 3b/3c, Stage B1): a Standard window's geometry and model
//! images from the GPU asset cache (`map_assets`) instead of the packet upload.
//!
//! [`standard_rows`] maps each Standard row of [`StandardSourceFacts`] (packet mesh `m.mesh`) to
//! the window's resolved bank draw `draws[m.mesh - 1]` (`instance_generation::resolve(Family::Bank)`
//! yields the packet's draws in packet order; `instances_check` proves the order byte for
//! byte on the pinned windows). It checks the counts against both the packet facts and the
//! cached model, then takes:
//! - vertices: the part's raw vertex block of the cached model;
//! - indices: the part's index range of the cached model (u32, not rebased);
//! - images: the model's own maps (t10/t11/t12) by game path.
//!
//! The bank and the common images stay the packet's in B1.2a
//! (`StandardBindInput::with_assets`). The equality gate is `instances-check` (GPU readback
//! SHA-256 per draw and slot against the packet input). B1.2b replaces the packet geometry with
//! references (bank_template, thin packets).
use crate::map_assets::{MapAssets, GpuModel, GpuTexture};
use crate::map_bind_input::{AssetRow, BindLease};
use crate::map_standard::{StandardSourceFacts, standard_program_draw};
use crate::map_streaming_gpu as gpu;
use crate::{Error, Result};
use d2r_map::asset_cache::Lease;
use d2r_map::generation::window_packets::instance_generation::ResolvedDraw;
use d2r_map::generation::window_packets::{Family, WindowInputs, WindowScene, instance_generation as i9};
use d2r_map::instances::WindowInstances;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

fn bad(s: impl ToString) -> Error {
    Error::Invalid(format!("map instances: {}", s.to_string()))
}

/// The asset leases a window's rows hold (released when the bound window drops its input).
pub struct AssetLeases {
    pub models: Vec<Lease<GpuModel>>,
    pub textures: Vec<Lease<GpuTexture>>,
}

impl BindLease for AssetLeases {
    fn check(&self) -> Result<()> {
        Ok(())
    }
}

/// Per `facts.models` row: `Some` for rows the Standard program records.
pub struct StandardRows {
    pub rows: Vec<Option<AssetRow>>,
    pub leases: AssetLeases,
}

/// The asset rows of a Standard window (see the module doc). Loads missing assets on the calling
/// thread (the binder worker); a load error is an error naming the asset.
pub fn standard_rows(facts: &StandardSourceFacts, inst: &WindowInstances, draws: &[ResolvedDraw], assets: &MapAssets) -> Result<StandardRows> {
    let mut rows = Vec::with_capacity(facts.models.len());
    let mut leases = AssetLeases { models: vec![], textures: vec![] };
    for (i, m) in facts.models.iter().enumerate() {
        if !standard_program_draw(m.mesh, facts.alpha_threshold_first) {
            rows.push(None);
            continue;
        }
        let d = m.mesh.checked_sub(1).and_then(|k| draws.get(k)).ok_or_else(|| bad(format!("row {i}: packet mesh {} has no resolved draw ({} draws)", m.mesh, draws.len())))?;
        let place = inst.instances.get(d.instance as usize).ok_or_else(|| bad(format!("row {i}: instance {}", d.instance)))?;
        let key = inst.assets.get(place.asset as usize).ok_or_else(|| bad(format!("row {i}: instance asset {}", place.asset)))?;
        if d.index_count != m.index_count || d.stride != 20 {
            return Err(bad(format!("row {i} ({key} part {}): resolved draw ({} indices, stride {}) differs from the packet row ({} indices, raw20)", d.part_name, d.index_count, d.stride, m.index_count)));
        }
        let model = assets.model(key).map_err(|e| bad(format!("model {key}: {e}")))?;
        let part = model.value.parts.get(d.part_ordinal as usize).ok_or_else(|| bad(format!("{key}: part ordinal {}", d.part_ordinal)))?;
        let raw = model.value.raw.get(part.raw_mesh as usize).and_then(|r| r.as_ref()).ok_or_else(|| bad(format!("{key}: raw mesh {}", part.raw_mesh)))?;
        if part.name != d.part_name || part.raw_mesh != d.raw_mesh || part.index_count != d.index_count || raw.stride != d.stride || raw.count != d.vertex_count {
            return Err(bad(format!("{key} part {}: cached model facts differ from the resolved draw", d.part_name)));
        }
        let vertices = gpu::BufferRange::external(model.value.vertices.clone(), raw.offset, raw.bytes);
        let indices = gpu::BufferRange::external(model.value.indices.clone(), part.first_index as u64 * 4, part.index_count as u64 * 4);
        let mut images = Vec::with_capacity(d.textures.len());
        for t in &d.textures {
            let tex = assets.texture(&t.path).map_err(|e| bad(format!("texture {}: {e}", t.path)))?;
            if tex.value.dxgi != t.format || tex.value.width != t.width() || tex.value.height != t.height() || tex.value.mips as usize != t.mips() {
                return Err(bad(format!("texture {}: cached facts differ from the resolved binding", t.path)));
            }
            images.push((t.slot, t.path.clone(), tex.value.texture.clone()));
            leases.textures.push(tex);
        }
        leases.models.push(model);
        rows.push(Some(AssetRow { vertices, indices, images }));
    }
    Ok(StandardRows { rows, leases })
}

/// The catalogue the GPU asset cache reads from: every model imported from its original file and
/// every texture read from the active GameFiles mirror (`SourceCatalog::import_only`, as
/// `assets-check`). The region-5 scene and `resolve` keep the from_window_sources folder catalogue the
/// packet route draws; the B1.2a gate compares the two byte for byte.
pub fn asset_catalog(root: &Path) -> Result<Arc<d2r_map::generation::window_packets::SourceCatalog>> {
    let g = d2r_assets::gamefiles::active().ok_or_else(|| bad("asset catalogue: GameFiles is not active (D2R_GAME_FILES)"))?;
    Ok(Arc::new(d2r_map::generation::window_packets::SourceCatalog::import_only(root, [0.0; 3], d2r_map::generation::model_import::ModelRoots(vec![g.mirror().to_path_buf()]))))
}

/// The instance source a viewer's `--model-source instances` binds from: the generator scene of
/// the windows it serves, the shared catalogue and the GPU asset cache. Shared with the binder
/// worker ([`crate::map_binder::BindJob::StandardAssets`]), which resolves each window there.
pub struct InstanceModels {
    scene: WindowScene,
    catalog: Arc<d2r_map::generation::window_packets::SourceCatalog>,
    opaque: Mutex<HashMap<String, bool>>,
    pub assets: Arc<MapAssets>,
}

impl InstanceModels {
    /// The pinned from_window_sources region-5 scene (the windows `instances-check` gates). Windows
    /// outside it resolve to no draws, and [`standard_rows`] refuses them: there is no fallback.
    pub fn region5(root: &Path, device: wgpu::Device, queue: wgpu::Queue, grace_budget: usize) -> Result<Self> {
        let inputs = WindowInputs::retained_region5(root).map_err(|e| bad(format!("region-5 inputs: {e}")))?;
        let path = root.join("artifacts/blood-moor-endless151/pipeline17/region-5/assembly.json");
        let assembly: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).map_err(|e| bad(format!("{}: {e}", path.display())))?).map_err(|e| bad(format!("{}: {e}", path.display())))?;
        let catalog = inputs.catalog.clone();
        drop(inputs);
        let scene = WindowScene::new(catalog.clone(), &[&assembly]).map_err(|e| bad(format!("region-5 scene: {e}")))?;
        // The region-5 draws resolve from from_window_sources folder entries (first part per mesh name).
        let assets = Arc::new(MapAssets::new(device, queue, asset_catalog(root)?, grace_budget).with_folder_part_rule());
        Ok(Self { scene, catalog, opaque: Mutex::new(HashMap::new()), assets })
    }
    /// Window `key` ("x-z") instances and its resolved bank draws (packet order).
    pub fn resolve(&self, key: &str) -> Result<(WindowInstances, Vec<ResolvedDraw>)> {
        let kv: Vec<i32> = key.split('-').map(|s| s.parse::<i32>()).collect::<std::result::Result<_, _>>().map_err(|e| bad(format!("window key {key}: {e}")))?;
        let [x, z] = kv[..] else { return Err(bad(format!("window key {key}: not x-z"))) };
        let inst = i9::window_instances(&self.scene, [x, z]);
        let draws = i9::resolve(Family::Bank, &inst, &self.catalog, &self.opaque).map_err(|e| bad(format!("window {key}: resolve: {e}")))?;
        Ok((inst, draws))
    }
    /// [`standard_rows`] of window `key` from this source.
    pub fn rows(&self, key: &str, facts: &StandardSourceFacts) -> Result<StandardRows> {
        let (inst, draws) = self.resolve(key)?;
        standard_rows(facts, &inst, &draws, &self.assets)
    }
}
