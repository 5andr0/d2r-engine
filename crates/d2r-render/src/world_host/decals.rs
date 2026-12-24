//! Corpse Explosion on resident world terrain.
use crate::world_host::decal_blood::Blood;
use crate::{map_decal_receiver as dr, map_lights as ml, map_shadows::ShadowTargets,
    map_terrain::TerrainPipeline, standard_rock_component::AuthoredFrame, terrain_decals::{TerrainReceiver, prepend}};
use std::{path::{Path, PathBuf}};

#[path = "decal_contact_trace.rs"]
pub(super) mod contact;

pub struct Decals {
    extracted: PathBuf,
    terrain: TerrainPipeline,
    pub blood: Blood,
    receiver: TerrainReceiver,
    active: Option<bool>,
    failed: bool,
    trace: Option<Vec<serde_json::Value>>,
    contact_dir: Option<PathBuf>,
    /// receives_decals: the model decal receiver's grid, written with the same decal-carrying grid.
    model_grid: Option<[wgpu::Buffer; 3]>,
    /// This frame's accepted preset decals
    /// (entity, id, world AABB of the unit box).
    pub preset_boxes: Vec<(String, u64, [[f32; 3]; 2])>,
    /// render-followups 1210 (trace): the entity world of each `preset_boxes` decal.
    pub preset_worlds: Vec<d2r_particles::decal::Mat4>,
}

impl Decals {
    pub fn new(root: &Path, terrain: TerrainPipeline) -> Option<Self> {
        dr::decals_enabled().then(|| Self {
            extracted: root.join(".local/extracted"), terrain, blood: Blood::new(),
            receiver: TerrainReceiver::new(root), active: None, failed: false,
            trace: std::env::var_os("D2R_DECAL_TRACE").is_some().then(Vec::new),
            contact_dir: contact::open(),
            model_grid: None,
            preset_boxes: Vec::new(),
            preset_worlds: Vec::new(),
        })
    }

    /// The model decal receiver (`crate::model_decals`) shares the arrays and takes
    /// each frame's decal-carrying grid as well.
    pub fn share_model(&mut self, model: &crate::model_decals::ModelDecals) {
        self.receiver.share_arrays(model.arrays.clone());
        self.model_grid = Some(model.grid.clone());
    }

    /// The work that makes the shadowed decal pipeline before the first decal, for a worker.
    pub fn pipeline_ahead(&self, device: &wgpu::Device, shadow: &ShadowTargets) -> Option<impl FnOnce() + Send + 'static> {
        self.receiver.pipeline_ahead(device, &self.terrain, shadow)
    }

    pub fn collect(&mut self, now: f64, camera: &AuthoredFrame) {
        let view = &camera.view;
        self.active = None;
        let frame = &mut self.receiver.frame;
        frame.begin();
        if let Some(trace) = &mut self.trace { trace.clear(); }
        if self.failed { self.blood.clear(); return; }
        self.blood.sample(&self.extracted, now, view, &camera.projection, camera.height, |death, serial, tick, key, renderers, samples, world| {
            if let Some(trace) = &mut self.trace {
                let receipt = frame.add_traced(key, renderers, samples, &world, view);
                trace.push(serde_json::json!({"corpse_id":death.id, "death":death.death, "instance":serial,
                    "program":key, "vm_tick":tick, "projection":receipt}));
            } else { frame.add(key, renderers, samples, &world, view); }
        });
        // Decal layers of native map programs (fire pools), set of the last select (D2R_NATIVE_DECALS=0 off).
        #[cfg(feature = "map-particles")]
        for d in crate::map_particles::native_decals::latest_set() {
            if let Some(trace) = &mut self.trace {
                let receipt = frame.add_traced(&d.key, &d.renderers, &d.samples, &d.world, view);
                trace.push(serde_json::json!({"native_serial":d.serial, "program":d.key, "vm_tick":d.tick, "projection":receipt}));
            } else { frame.add(&d.key, &d.renderers, &d.samples, &d.world, view); }
        }
        // Decal layers of the shown cast programs (Corpse Explosion blood), set of the last select.
        #[cfg(feature = "map-particles")]
        for d in crate::map_particles::cast_decals::latest_set() {
            if let Some(trace) = &mut self.trace {
                let receipt = frame.add_traced(&d.key, &d.renderers, &d.samples, &d.world, view);
                trace.push(serde_json::json!({"cast_serial":d.serial, "program":d.key, "vm_tick":d.tick, "projection":receipt}));
            } else { frame.add(&d.key, &d.renderers, &d.samples, &d.world, view); }
        }
    }

    /// Preset decals of the resident pieces, after the particle decals of `collect`.
    pub fn collect_presets(&mut self, decals: &[&d2r_map::generation::piece_decals::PieceDecal], camera: &AuthoredFrame) {
        if self.failed || decals.is_empty() { return; }
        let boxes = crate::model_decals::trace(); // lightmask (trace)
        let frame = self.receiver.add_presets(decals, &camera.view, &camera.projection, self.trace.is_some() || boxes);
        self.receiver.frame.diag_preset_slots(); // decal-receiver 1211 DIAGNOSTIC (off by default)
        if boxes {
            self.preset_boxes = frame.accepted.iter().zip(&frame.boxes).map(|(a, b)| (a.0.clone(), a.1, *b)).collect();
            self.preset_worlds = frame.worlds.clone();
        }
        if let Some(trace) = &mut self.trace {
            trace.push(serde_json::json!({"preset_decals": frame}));
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stage(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, shadow: Option<&ShadowTargets>,
        base: &ml::LightGrid, sources: &ml::MapLightSources, frame: &AuthoredFrame, ordinal: u64) -> bool {
        if self.receiver.frame.records().is_empty() { return false; }
        let result = (|| -> Result<(), String> {
            let records = self.receiver.frame.records();
            let one = prepend(base, records).map_err(|e| e.to_string())?;
            let tiled = if ml::tiles() {
                let corners = records.iter().map(ml::decal_corners).collect::<crate::Result<Vec<_>>>().map_err(|e| e.to_string())?;
                let planes = crate::world_host::submit::tile_planes() && !crate::world_host::submit::ab_off("planes", ordinal);
                Some(ml::tile_decals(&one, &corners, &sources.points, &frame.view, &frame.projection, [frame.width, frame.height], planes)
                    .map_err(|e| e.to_string())?)
            } else { None };
            let pipeline = self.receiver.prepare(device, queue, &self.terrain, shadow)?;
            let (count, grid) = match &tiled {
                Some(t) => (&t.count[..], &t.rows[..]),
                None => (&one.count[..], &one.grid[..]),
            };
            pipeline.write_grid(queue, count, grid, &one.data).map_err(|e| e.to_string())?;
            if let Some(model) = &self.model_grid {
                crate::map_terrain::write_light_buffers(queue, model, count, grid, &one.data).map_err(|e| e.to_string())?;
            }
            Ok(())
        })();
        match result {
            Ok(()) => { self.active = Some(shadow.is_some()); true }
            Err(e) => { self.failed = true; eprintln!("906 terrain decal receiver withheld: {e}"); false }
        }
    }

    pub(super) fn contact_pending(&self) -> bool {
        self.contact_dir.is_some()
    }

    pub fn report_draws(&self, frame: u64, windows_encoded: usize) {
        if let Some(events) = &self.trace {
            let active = self.active.is_some();
            println!("906 World terrain decal receiver {}", serde_json::json!({"frame":frame,"events":events,
                "projected_records":self.receiver.frame.records().len(), "packed_records":if active {self.receiver.frame.records().len()} else {0}, "bank_bit16":active && dr::bank_bit(),
                "terrain_draws_encoded":windows_encoded, "receiver_draws_encoded":if active {windows_encoded} else {0}}));
        }
    }

    /// receives_decals: records packed this frame (particle and preset decals).
    pub fn records(&self) -> usize {
        self.receiver.frame.records().len()
    }

    pub fn pipeline(&self) -> Option<&dr::TerrainDecalPipeline> {
        self.active.and_then(|shadow| self.receiver.pipeline(shadow))
    }
}
