//! Live output resize of the connected world.
//!
//! Port of the d2r-es viewer's WM1 resize (`map-viewer/scene/resize.rs`, donor) to the world host [`Scene`].
//! A resize prepares a new generation of every extent-sized scene target (HDR o0 and its pair, normal o1, depth,
//! DLSS SR, display chain, atmosphere, SMAA, ASSAO, reflection programs, particles, grass, foliage OIT) without
//! touching the running renderer. The host then quiesces the queue, reconfigures the surface, and installs the
//! candidate between two frames ([`Scene::commit_resize`]); the world keeps drawing, with no loading frame.
//!
//! The state lives in the caller ([`ResizeState`], held by `WorldScene`), so the scene struct is unchanged.
//! Differences from the donor: the display and atmosphere programs come from `kit_inputs` (the world host's copy
//! of the viewer's `live` kit); the water job is a `DeferredWater`; the Paladin caster depth is dropped and
//! rebuilt over the new depth by its own per-frame `for_scene`.

use super::scene::{Scene, scene_target};
use super::sr::{self, LiveNgx, ViewerSr};
use crate::map_assao::{AoQuality, MapAssao};
use crate::map_atmosphere as atm;
use crate::map_display as md;
use crate::map_grass_draw::{GrassTargets, PreparedGrassBinding};
use crate::map_reflections as refl;
use crate::map_smaa::{AaMode, MapSmaa, SmaaPrograms};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

type Any = Box<dyn std::error::Error>;

fn with_resize_error_scopes<R>(device: &wgpu::Device, stage: &str, prepare: impl FnOnce() -> Result<R, Any>) -> Result<R, Any> {
    let scopes = [wgpu::ErrorFilter::OutOfMemory, wgpu::ErrorFilter::Internal, wgpu::ErrorFilter::Validation]
        .map(|filter| device.push_error_scope(filter));
    let prepared = prepare();
    let mut gpu_error = None;
    for scope in scopes.into_iter().rev() {
        if let Some(error) = crate::map_terrain::pollster_block(scope.pop()) {
            gpu_error.get_or_insert(error);
        }
    }
    if let Some(error) = gpu_error {
        return Err(format!("{stage}: {error}").into());
    }
    prepared
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResizeRequest {
    pub generation: u64,
    pub output: [u32; 2],
    pub sr: Option<sr::Mode>,
    pub aa: AaMode,
    pub ao: AoQuality,
}

pub enum ResizePoll {
    Idle,
    Pending { generation: u64 },
    Ready(Box<ResizeReady>),
    Rejected { generation: u64, reason: String },
}

pub struct ResizeReady {
    pub generation: u64,
    pub output: [u32; 2],
    pub render: [u32; 2],
    request: ResizeRequest,
    sr: Option<ViewerSr>,
    hdr: wgpu::Texture,
    hdr_view: wgpu::TextureView,
    hdr_pair: Option<wgpu::Texture>,
    normal: wgpu::TextureView,
    depth: wgpu::TextureView,
    display: md::MapDisplay,
    display_inputs: md::DisplayInputs,
    atmosphere: atm::MapAtmosphere,
    smaa: MapSmaa,
    assao: MapAssao,
    reflections: Arc<refl::ReflectionPrograms>,
    particles: crate::map_particles::particle_gpu::PreparedParticleResize,
    grass: Option<Arc<GrassTargets>>,
    grass_bindings: Option<Vec<(String, PreparedGrassBinding)>>,
    #[cfg(feature = "map-scene")]
    foliage: Option<(Arc<crate::map_foliage_stream::FoliageShared>, crate::map_foliage_stream::PreparedFoliageResize)>,
}

struct ResizeInputs {
    display: md::DisplayInputs,
    reflections: Arc<refl::ReflectionPrograms>,
    smaa: Option<Arc<SmaaPrograms>>,
}

struct ResizeWork {
    request: ResizeRequest,
    render: [u32; 2],
    ngx: Option<LiveNgx>,
    job: JoinHandle<Result<ResizeInputs, String>>,
}

/// The wanted generation, the preparation in flight and the last delivered request (donor `ResizeState`).
#[derive(Default)]
pub struct ResizeState {
    desired: Option<ResizeRequest>,
    work: Option<ResizeWork>,
    delivered: Option<ResizeRequest>,
}

impl ResizeState {
    pub fn request(&mut self, desired: Option<ResizeRequest>) {
        if self.desired != desired {
            self.desired = desired;
            self.delivered = None;
        }
    }

    fn accepts(&self, request: ResizeRequest) -> bool {
        self.desired == Some(request) && self.delivered != Some(request)
    }

    /// A request is wanted or a preparation still runs.
    pub fn busy(&self) -> bool {
        self.work.is_some() || self.desired.is_some_and(|d| self.delivered != Some(d))
    }
}

impl Scene {
    pub fn resize_request(&self, generation: u64, output: [u32; 2]) -> ResizeRequest {
        ResizeRequest {
            generation,
            output,
            sr: self.sr.as_ref().map(|sr| sr.mode),
            aa: self.smaa.mode,
            ao: self.assao.quality,
        }
    }

    pub fn poll_resize(&self, state: &mut ResizeState) -> ResizePoll {
        let desired = state.desired;
        if state.work.as_ref().is_some_and(|work| work.job.is_finished()) {
            let work = state.work.take().unwrap();
            let inputs = work.job.join();
            if state.accepts(work.request) {
                let candidate = match inputs {
                    Ok(Ok(inputs)) => self.build_resize(work.request, work.render, work.ngx, inputs),
                    Ok(Err(error)) => Err(error.into()),
                    Err(_) => Err("live resize preparation worker panicked".into()),
                };
                state.delivered = desired;
                return match candidate {
                    Ok(ready) => ResizePoll::Ready(Box::new(ready)),
                    Err(error) => ResizePoll::Rejected { generation: work.request.generation, reason: error.to_string() },
                };
            }
        }
        let Some(request) = desired else {
            return ResizePoll::Idle;
        };
        if !state.accepts(request) {
            return ResizePoll::Idle;
        }
        if state.work.is_none() {
            match self.start_resize(request) {
                Ok(work) => state.work = Some(work),
                Err(error) => {
                    state.delivered = desired;
                    return ResizePoll::Rejected { generation: request.generation, reason: error.to_string() };
                }
            }
        }
        ResizePoll::Pending { generation: request.generation }
    }

    fn start_resize(&self, request: ResizeRequest) -> Result<ResizeWork, Any> {
        sr::check_output_extent(request.output)?;
        if self.resize_request(request.generation, request.output) != request {
            return Err("live resize settings no longer match the scene".into());
        }
        if self.kit_inputs.is_none() {
            return Err("live resize: the display kit is not available".into());
        }
        let (device, queue) = (&self.dev.device, &self.dev.queue);
        let limits = device.limits();
        if request.output.into_iter().any(|n| n > limits.max_texture_dimension_2d) {
            return Err("live resize output exceeds the device texture limit".into());
        }
        let (render, ngx) = match request.sr {
            Some(mode) => sr::live_render_at(device, queue, mode, self.sr.as_ref(), request.output)?,
            None => (request.output, None),
        };
        sr::check_output_extent(render)?;
        let root = self.args.root.clone();
        let bloom = self.env.bloom_fields().unwrap_or(self.display_bloom);
        let lut = self.env.grading_lut().unwrap_or_else(|_| "data/hd/env/lut/default.dds".into());
        let job = thread::Builder::new().name("906 extent inputs (live resize)".into()).spawn(move || {
            let [w, h] = request.output;
            let display = md::DisplayInputs::load_at_with_profile(&root, (w, h), bloom, &lut).map_err(|e| e.to_string())?;
            let reflections = refl::ReflectionPrograms::prepare_at(&root, render).map_err(|e| e.to_string())?;
            let smaa = if request.aa == AaMode::Off {
                None
            } else {
                Some(SmaaPrograms::prepare(&root, &limits).map_err(|e| e.to_string())?)
            };
            Ok(ResizeInputs { display, reflections, smaa })
        })?;
        Ok(ResizeWork { request, render, ngx, job })
    }

    fn build_resize(&self, request: ResizeRequest, render: [u32; 2], ngx: Option<LiveNgx>, inputs: ResizeInputs) -> Result<ResizeReady, Any> {
        if self.resize_request(request.generation, request.output) != request {
            return Err("live resize settings changed during preparation".into());
        }
        let Some((display_programs, _, atmo_programs)) = self.kit_inputs.as_ref() else {
            return Err("live resize: the display kit is not available".into());
        };
        let (device, queue) = (&self.dev.device, &self.dev.queue);
        let _hold = crate::world_host::scene::WatchdogHold::new("live resize scene target preparation");
        with_resize_error_scopes(device, "live resize scene target preparation", || {
            let hdr = scene_target(device, self.hdr.format(), "906 HDR o0", render);
            let hdr_view = hdr.create_view(&Default::default());
            let hdr_pair = crate::hdr_pair::on().then(|| scene_target(device, self.hdr.format(), "906 HDR o0 pair 1 (perf)", render));
            let normal = scene_target(device, self.normal_v.texture().format(), "906 normal o1", render).create_view(&Default::default());
            let depth = scene_target(device, self.depth_v.texture().format(), "906 depth", render).create_view(&Default::default());
            let sr = match request.sr {
                Some(mode) => Some(ViewerSr::prepare_at(device, queue, &depth, mode, render, request.output, ngx)?),
                None => None,
            };
            let (display_in, out_depth) = sr.as_ref().map_or((&hdr, &depth), |sr| (sr.output(), sr.depth_out_view()));
            let display = md::MapDisplay::new(device, queue, display_programs, &inputs.display, display_in)?;
            let [w, h] = request.output;
            let atmosphere = atm::MapAtmosphere::new(device, queue, atmo_programs, out_depth, (w, h), display.bloom_scene.format())?;
            let smaa = MapSmaa::new_with(device, queue, &self.args.root, request.aa, inputs.smaa, display.aa_target(), out_depth, &atmosphere.linear_depth)?;
            let fa40 = self.assao.clone_fa40();
            let mut assao = MapAssao::new_shared(
                device, queue, &self.args.root, request.ao, self.assao.programs(), &hdr, &normal, &depth,
                if request.ao == AoQuality::Off { None } else { fa40.clone() },
            )?;
            if request.ao == AoQuality::Off {
                assao.keep_parked_fa40(fa40);
            }
            let particles = self.p_gpu.prepare_resize(device, queue, &self.args.root, &depth, &self.fact_frames.0.projection, render)?;
            let grass = self.grass_dom.as_ref().map(|dom| dom.prepare_targets(device, render));
            #[cfg(feature = "map-scene")]
            let foliage = match self.foliage_shared.as_ref() {
                Some(shared) => Some((shared.clone(), shared.prepare_resize(device, render)?)),
                None => None,
            };
            Ok(ResizeReady {
                generation: request.generation,
                output: request.output,
                render,
                request,
                sr,
                hdr,
                hdr_view,
                hdr_pair,
                normal,
                depth,
                display,
                display_inputs: inputs.display,
                atmosphere,
                smaa,
                assao,
                reflections: inputs.reflections,
                particles,
                grass,
                grass_bindings: None,
                #[cfg(feature = "map-scene")]
                foliage,
            })
        })
    }

    /// Checked immediately before configuring the surface: a lazy foliage bind can appear while the host holds the
    /// candidate and keeps drawing its old extent.
    pub fn ready_resize(&self, state: &ResizeState, ready: &ResizeReady) -> bool {
        let request = self.resize_request(ready.generation, ready.output);
        if ready.request != request || state.desired != Some(request) {
            return false;
        }
        #[cfg(feature = "map-scene")]
        return match (&self.foliage_shared, &ready.foliage) {
            (Some(current), Some((prepared, _))) => Arc::ptr_eq(current, prepared),
            (None, None) => true,
            _ => false,
        };
        #[cfg(not(feature = "map-scene"))]
        true
    }

    /// Waits for the queue with streaming submissions paused, prepares the grass bindings of the candidate and runs
    /// `configure` (the surface). `Ok(None)`: not now (a water job or an upload holds the queue); try next frame.
    /// A successful callback must be followed by [`Scene::commit_resize`].
    pub fn with_resize_candidate<R>(
        &self,
        state: &ResizeState,
        ready: &mut ResizeReady,
        configure: impl FnOnce(&wgpu::Device) -> Result<R, Any>,
    ) -> Result<Option<R>, Any> {
        if !self.ready_resize(state, ready) {
            return Err("live resize candidate no longer matches the scene".into());
        }
        if self.water_job.as_ref().is_some_and(|(_, job)| !job.is_finished()) {
            return Ok(None);
        }
        let Some(_uploads) = self.uploads.queue().try_pause_submissions() else {
            return Ok(None);
        };
        let _hold = crate::world_host::scene::WatchdogHold::new("live resize surface reconfiguration");
        let device = &self.dev.device;
        device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(Duration::from_secs(2)) })?;
        let frame = self.grass_dom.as_ref().and_then(|domain| domain.frame_grass());
        let (bindings, host) = with_resize_error_scopes(device, "live resize grass bind preparation", || {
            let (Some(domain), Some(targets)) = (&self.grass_dom, &ready.grass) else {
                return Ok((Vec::new(), None));
            };
            let bindings = self.bound_grass.iter()
                .filter_map(|(key, window)| Some((key.clone(), window.prepare_binding(device, domain, targets)?)))
                .collect();
            let host = match frame.as_deref() {
                Some(frame) => frame.prepare_host_binding(device, domain, targets)?,
                None => None,
            };
            Ok((bindings, host))
        })?;
        let configured = configure(device)?;
        if let Some(host) = host {
            host.install();
        }
        ready.grass_bindings = Some(bindings);
        Ok(Some(configured))
    }

    /// Installs a checked candidate after the surface was configured. Publishes the new output extent
    /// (`extent::publish_extent`), which every per-frame reader of `ext()` / `scene_ext()` follows.
    pub fn commit_resize(&mut self, state: &mut ResizeState, ready: Box<ResizeReady>) -> [u32; 2] {
        debug_assert!(self.ready_resize(state, &ready));
        let ResizeReady {
            output, render, mut sr, hdr, hdr_view, hdr_pair, normal, depth, display, display_inputs, atmosphere, smaa,
            assao, reflections, particles, grass, grass_bindings,
            #[cfg(feature = "map-scene")]
            foliage,
            ..
        } = *ready;
        let grass_bindings = grass_bindings.unwrap_or_default();
        super::extent::publish_extent(output);
        drop(self.sr.take());
        if let Some(sr) = sr.as_mut() {
            sr.publish_extent();
        } else {
            sr::live_config_at(None, render, output);
        }
        d2r_map::bank_template::set_viewer_previous_vp(None);
        self.sr = sr;
        if let Some(pair) = hdr_pair {
            crate::hdr_pair::register(&hdr, &pair);
        }
        self.hdr_v = hdr_view;
        self.hdr = hdr;
        self.normal_v = normal;
        self.depth_v = depth;
        self.caster_depth = None;
        self.display = display;
        if let Some((_, inputs, _)) = self.kit_inputs.as_mut() {
            *inputs = display_inputs;
        }
        self.atmosphere = atmosphere;
        self.smaa = smaa;
        self.assao = assao;
        self.refl_programs = reflections;
        self.refl_gpu = None;
        self.p_gpu.commit_resize(particles);
        #[cfg(feature = "map-scene")]
        if let Some((shared, targets)) = foliage {
            shared.commit_resize(targets);
        }
        if let (Some(dom), Some(targets)) = (&self.grass_dom, grass) {
            dom.commit_targets(targets);
        }
        for (key, binding) in grass_bindings {
            if let Some(window) = self.bound_grass.get_mut(&key) {
                window.install_binding(binding);
            }
        }
        for frame in [&mut self.fact_frames.0, &mut self.fact_frames.1] {
            [frame.width, frame.height] = render;
        }
        state.request(None);
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_resize_only_delivers_the_latest_wanted_generation_once() {
        let mut state = ResizeState::default();
        let first = ResizeRequest { generation: 1, output: [1920, 1080], sr: None, aa: AaMode::Off, ao: AoQuality::Off };
        let second = ResizeRequest { generation: 2, output: [3840, 2160], ..first };
        state.request(Some(first));
        assert!(state.accepts(first) && state.busy());
        state.request(Some(second));
        assert!(!state.accepts(first));
        assert!(state.accepts(second));
        state.delivered = Some(second);
        assert!(!state.busy());
        state.request(Some(second));
        assert!(!state.accepts(second));
        state.request(None);
        assert!(!state.accepts(second) && !state.busy());
        let again = ResizeRequest { generation: 3, ..second };
        state.request(Some(again));
        assert!(state.accepts(again));
    }
}
