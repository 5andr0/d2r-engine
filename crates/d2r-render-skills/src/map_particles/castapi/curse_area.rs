//! Strict owner and clock inputs for the original stationary curse area effects.

use std::{fmt, sync::{Arc, Mutex}};

use glam::{Mat4, Quat, Vec3};
use d2r_particles::pvm::{EffectInstance, EffectProgram, InstanceConfig, SeedPolicy};
use d2r_particles::pvm::context::{
    ActualAppInstanceConfig, AppIdentity, ClockFrame, ContextError, FpPolicy,
    FrameContext, OwnerFrame, PoseSample, SceneFrame, SourceEpoch, SourceTransformContext, TickTimes,
    lifecycle::{AppOwnerDefinition, SourceLimits, SourceLifecycle},
    orientation_field::SourceCoordinates,
    provider::{Discontinuity, RenderingPolicy, SourceActions, SourceBounds,
        SourceContext, SourceCullScene, SourceOwner, SourceStep, TransformUpdate},
    time::{SourceScope, SourceStepPublication, SourceTimeContext, SourceUpdate, SourceUpdateSample},
    vectorfield::{SourceSceneClock, SourceVectorFields},
};
use d2r_particles::pvm::native_host::Pose;
use d2r_particles::pvm::runtime::{RuntimeError, ViewInput,
    cohort::{source_substep_count, tick_source_cohort},
    life::{SourceRuntimeLimits, SourceSchedule},
};
use d2r_particles::pvm::set::root_word_policy;
use crate::map_particles::{M4, mat};
use crate::map_particles::diablo::CLASSIC_HZ;
use crate::prepared::packaging::{DRAW_LIMIT, EffectSimulation};

const DT: f32 = 1.0 / 60.0;
const STATIONARY: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const SCENE_TO_WORLD: [[f32; 4]; 3] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];

fn forward(error: ContextError) -> RuntimeError { RuntimeError(error.0) }

/// Immutable installed source metadata. Share it across the drops of one program.
pub struct AreaProfile {
    key: String,
    source: SourceEpoch,
    fields_per_layer: usize,
}

impl AreaProfile {
    pub fn load(key: &str) -> Result<Self, String> {
        let files = d2r_assets::gamefiles::active().ok_or("original curse area needs installed game files")?;
        let bytes = files.read(key).map_err(|error| error.to_string())?;
        let model = d2r_particles::pvm::asset::Model::read(&bytes).map_err(|error| error.0)?;
        let fields_per_layer = model.objects.iter().filter(|object| object.kind == "CLayerCompileCache")
            .map(|object| object.links("Fields").len()).max().ok_or("no original curse area layer fields")?;
        let source = SourceEpoch { installation: u64::from(model.revision), resource: u64::from(root_word_policy(key, 0)) };
        Ok(Self { key: key.into(), source, fields_per_layer })
    }
}

/// One live stationary drop and its canonical source publications. Its draw
/// positions include the world owner translation, including the HD entity offset.
pub struct AreaOwner {
    owner: Arc<SourceOwner>,
    lifecycle: Arc<SourceLifecycle>,
    time: Arc<SourceTimeContext>,
    scene: Arc<SourceCullScene>,
    coordinates: Arc<SourceCoordinates>,
    previous: Pose,
    current: Pose,
    running_s: f64,
    initial: Option<SourceUpdateSample>,
    vector_fields: Option<SourceVectorPublication>,
    seconds: f64,
}

struct SourceVectorPublication {
    fields: Arc<SourceVectorFields>,
    clock: Arc<SourceSceneClock>,
}

impl SourceVectorPublication {
    fn publish(&self, step: &Arc<SourceStep>, update: Arc<SourceUpdate>) -> Result<(), RuntimeError> {
        let clock = self.clock.publish(update).map_err(forward)?;
        step.publish_vector_fields(self.fields.clone(), clock).map_err(forward)
    }
}

impl AreaOwner {
    /// Pass one unique owner serial within the application, the actual world
    /// origin, original classic missile range, and the current scene matrices.
    pub fn new(program: Arc<EffectProgram>, profile: &AreaProfile, application: u64, serial: u64, origin: [f32; 3],
        range_frames: f32, view: &M4, projection: &M4) -> Result<(Self, EffectInstance), RuntimeError>
    {
        let pose = Pose { t: origin, q: STATIONARY };
        let config = Self::curse_config(profile, serial, Some((range_frames, CLASSIC_HZ)))?;
        Self::with_pose(program, profile, application, serial, pose,
            f64::from(range_frames) / f64::from(CLASSIC_HZ), config, view, projection)
    }

    /// Admit a mounted overlay with its installed state duration and no missile lifetime.
    pub fn new_mounted(program: Arc<EffectProgram>, profile: &AreaProfile, application: u64, serial: u64,
        pose: Pose, running_s: f64, view: &M4, projection: &M4) -> Result<(Self, EffectInstance), RuntimeError>
    {
        let config = Self::curse_config(profile, serial, None)?;
        Self::with_pose(program, profile, application, serial, pose, running_s, config, view, projection)
    }

    /// A moving projectile supplies the native cast seed, slot, ID and original range.
    pub fn new_projectile(program: Arc<EffectProgram>, profile: &AreaProfile, application: u64, serial: u64,
        pose: Pose, config: InstanceConfig, view: &M4, projection: &M4) -> Result<(Self, EffectInstance), RuntimeError>
    {
        let (frames, hz) = config.missile_frames.filter(|&(_, hz)| hz == CLASSIC_HZ)
            .ok_or_else(|| RuntimeError("source projectile needs its original classic range clock".into()))?;
        if !config.native_axes || config.allow_reference_stubs {
            return Err(RuntimeError("source projectile needs the strict native cast configuration".into()));
        }
        Self::with_pose(program, profile, application, serial, pose,
            f64::from(frames) / f64::from(hz), config, view, projection)
    }

    fn curse_config(profile: &AreaProfile, serial: u64, missile_frames: Option<(f32, f32)>) -> Result<InstanceConfig, RuntimeError> {
        let effect_id = i32::try_from(serial).map_err(|_| RuntimeError("curse area instance ID overflow".into()))?;
        Ok(InstanceConfig { seed: SeedPolicy::Native { root_word: root_word_policy(&profile.key, serial) },
            effect_id, missile_frames, native_axes: true, ..Default::default() })
    }

    fn with_pose(program: Arc<EffectProgram>, profile: &AreaProfile, application: u64, serial: u64,
        pose: Pose, running_s: f64, mut config: InstanceConfig, view: &M4, projection: &M4)
        -> Result<(Self, EffectInstance), RuntimeError>
    {
        if !running_s.is_finite() || running_s < 0.0 {
            return Err(RuntimeError("invalid original curse owner duration".into()));
        }
        if source_substep_count(&program, DT)? != 1 {
            return Err(RuntimeError("original curse area needs a different source substep policy".into()));
        }
        let source = profile.source;
        let camera = ViewInput { view: *view };
        config.owner_q = Some(pose.q);
        config.camera_position = camera.camera().0;
        let layer_count = program.layers.len();
        let identity = AppIdentity { application, instance: serial, generation: serial };
        let parent = ActualAppInstanceConfig::new(program, config, identity, source, Some(serial)).map_err(forward)?;
        let context = SourceContext::new_source_defaults(application, source, serial);
        let lifecycle = context.lifecycle(SourceLimits { owners: 1, wrappers: layer_count, banks: 1 }).map_err(forward)?;
        let time = SourceTimeContext::new_source_initialized(context.clone());
        let scene = SourceCullScene::new_source_defaults(context.clone(), serial);
        let coordinates = context.coordinates_source_initialized();
        let owner = SourceOwner::admit(context, parent, serial).map_err(forward)?;
        // These area effects use ordinary unscaled owners with no auxiliary birth or dependency jobs.
        // Fresh owner admission publishes the original +1 TimeScale in the real read bank.
        let effect = lifecycle.admit_owner(owner.clone(), AppOwnerDefinition { flags164: 0, birth_b5: false }).map_err(forward)?;
        let mut source = Self { owner, lifecycle, time, scene, coordinates, previous: pose, current: pose,
            running_s, initial: None, vector_fields: None, seconds: 0.0 };
        let clock = source.clock(0);
        let (frame, update, camera) = source.publish(clock, view, projection)?;
        let mut runtime = update.new_occupied_instance(source.owner.clone(), frame, camera, source.bounds(),
            source.actions(clock), 0, SourceScope::TimeFixed, Some(Arc::from([0])), Self::times(clock), FpPolicy::current_thread().map_err(forward)?)?;
        runtime.enable_source_lifecycle(effect, SourceRuntimeLimits {
            rows_per_layer: DRAW_LIMIT, fields_per_layer: profile.fields_per_layer, dependency_jobs: layer_count,
        })?;
        let step = runtime.source_provider().ok_or_else(|| RuntimeError("missing initial curse source step".into()))?.clone();
        source.publish_pose(&step)?;
        source.set_schedule(&mut runtime, &step, &update)?;
        source.initial = Some(SourceUpdateSample { update, transform: step.transform().clone(), provider: SourceStepPublication::Existing(step) });
        Ok((source, runtime))
    }

    /// Register the installed turbulence definitions against the caller's scene clock before the first step.
    pub fn bind_source_vector_fields(&mut self, scene_seconds: f64, scene_epoch: u64, definition_limit: usize) -> Result<(), RuntimeError> {
        if self.vector_fields.is_some() {
            return Err(RuntimeError("source sampler already bound".into()));
        }
        let first = self.initial.as_ref().ok_or_else(|| RuntimeError("source sampler needs its first source step".into()))?;
        let SourceStepPublication::Existing(step) = &first.provider else {
            return Err(RuntimeError("source sampler needs its admitted owner publication".into()));
        };
        let context = self.owner.context();
        let parent = self.owner.parent();
        let clock = context.scene_clock_from_app(scene_seconds, scene_epoch).map_err(forward)?;
        let fields = context.default_vector_fields(parent.program().clone(), definition_limit).map_err(forward)?;
        let vectors = SourceVectorPublication { fields, clock };
        vectors.publish(step, first.update.clone())?;
        self.vector_fields = Some(vectors);
        Ok(())
    }

    fn clock(&self, completed: u64) -> ClockFrame {
        ClockFrame { sequence: completed + 1, previous_seconds: self.seconds,
            current_seconds: self.seconds + f64::from(DT), delta_seconds: DT }
    }

    fn times(clock: ClockFrame) -> TickTimes {
        TickTimes { scene_time: clock.previous_seconds as f32, effect_age: clock.previous_seconds as f32 }
    }

    fn bounds(&self) -> SourceBounds {
        // No static bounds are present in either installed original. These area owners
        // are stationary and the strict area callbacks never request a frustum result.
        // Publish the actual owner point before particle geometry has been formed.
        SourceBounds::Present { min: self.current.t, max: self.current.t }
    }

    fn actions(&self, clock: ClockFrame) -> SourceActions {
        SourceActions { running: Some(clock.previous_seconds < self.running_s), rendering: RenderingPolicy::App(true),
            update: if clock.sequence == 1 || self.previous.t != self.current.t || self.previous.q != self.current.q {
                TransformUpdate::Dirty
            } else { TransformUpdate::Unchanged },
            discontinuity: Discontinuity::None }
    }

    fn publish(&self, clock: ClockFrame, view: &M4, projection: &M4) -> Result<(
        Arc<FrameContext>, Arc<SourceUpdate>, Arc<d2r_particles::pvm::context::provider::SourceCameraFrame>), RuntimeError>
    {
        let parent = self.owner.parent();
        let app = parent.app();
        let view = ViewInput { view: *view };
        let velocity = std::array::from_fn(|i| (self.current.t[i] - self.previous.t[i]) / clock.delta_seconds);
        let frame = FrameContext::new(parent.clone(), clock, Some(OwnerFrame { owner: app.instance,
            previous: PoseSample { sequence: clock.sequence - 1, seconds: clock.previous_seconds, pose: self.previous },
            current: PoseSample { sequence: clock.sequence, seconds: clock.current_seconds, pose: self.current }, velocity }),
            SceneFrame { app, source: parent.source(), scene_generation: app.generation, view_generation: clock.sequence,
                scene_l2w: SCENE_TO_WORLD, view }).map_err(forward)?;
        let update = self.time.publish_update(clock, clock.delta_seconds).map_err(forward)?;
        let clip = mat(&view.view, projection);
        let columns = std::array::from_fn(|r| std::array::from_fn(|c| clip[4 * r + c]));
        let camera = self.scene.publish_camera(clock, clock.sequence, view, columns).map_err(forward)?;
        Ok((frame, update, camera))
    }

    fn publish_pose(&self, step: &Arc<SourceStep>) -> Result<(), RuntimeError> {
        let matrix = |pose: Pose| {
            if pose.q == STATIONARY {
                let [x, y, z] = pose.t;
                [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [x, y, z, 1.0]]
            } else {
                Mat4::from_rotation_translation(Quat::from_array(pose.q), Vec3::from_array(pose.t)).to_cols_array_2d()
            }
        };
        let previous = matrix(self.previous);
        let current = matrix(self.current);
        let columns = std::array::from_fn(|row| std::array::from_fn(|col| current[col][row]));
        step.publish_owner_matrix(self.coordinates.clone(), columns).map_err(forward)?;
        step.publish_owner_matrices(previous, current).map_err(forward)
    }

    fn set_schedule(&self, runtime: &mut EffectInstance, step: &Arc<SourceStep>, update: &Arc<SourceUpdate>) -> Result<(), RuntimeError> {
        let cadence = u32::try_from(update.clock().sequence - 1).map_err(|_| RuntimeError("curse source cadence overflow".into()))?;
        // Arm the serial simulation's release callback after current pose and bank publication.
        runtime.set_source_serial_endpoint_step(step, self.lifecycle.publish(update.clone()).map_err(forward)?, SourceSchedule {
            // This owner uses full particle quality and has no quality table.
            storage_quality: 1.0, context_quality: 1.0, quality_table: None, cadence, block_index: 0,
            task_dependencies: 0, context_dependencies: 0, work: Vec::new(),
        })
    }

    /// Advance one 60 Hz source step with the active world-space View and projection.
    pub fn tick(&mut self, runtime: &mut EffectInstance, view: &M4, projection: &M4) -> Result<(), RuntimeError> {
        self.tick_mounted(runtime, self.current, view, projection)
    }

    /// An application can end before its scheduled duration when the receiver dies.
    pub fn stop_at(&mut self, effect_age: f64) {
        self.running_s = self.running_s.min(effect_age.max(0.0));
    }

    /// Advance one source step to this actual sampled mount pose.
    pub fn tick_mounted(&mut self, runtime: &mut EffectInstance, pose: Pose, view: &M4, projection: &M4) -> Result<(), RuntimeError> {
        if self.initial.is_some() && (self.current.t != pose.t || self.current.q != pose.q) {
            return Err(RuntimeError("first curse source step needs its admitted mount pose".into()));
        }
        self.previous = self.current;
        self.current = pose;
        let clock = self.clock(runtime.frame);
        tick_source_cohort(&mut [&mut *runtime], clock, |_, _, runtimes| {
            if let Some(first) = self.initial.take() { return Ok(vec![first]); }
            let (frame, update, camera) = self.publish(clock, view, projection)?;
            let phase = update.occupied_preliminary(runtimes[0], frame.clone(), 0, SourceScope::TimeFixed, 0,
                runtimes[0].alive(0)).map_err(forward)?;
            let transform = SourceTransformContext::from_phase(frame, phase, Some(Arc::from([0])), Self::times(clock),
                FpPolicy::current_thread().map_err(forward)?).map_err(forward)?;
            let step = self.owner.begin_step(transform.clone(), camera, self.bounds(), self.actions(clock)).map_err(forward)?;
            self.publish_pose(&step)?;
            if let Some(vectors) = &self.vector_fields {
                vectors.publish(&step, update.clone())?;
            }
            self.set_schedule(runtimes[0], &step, &update)?;
            Ok(vec![SourceUpdateSample { update, transform, provider: SourceStepPublication::Existing(step) }])
        })?;
        runtime.committed_source_snapshot()?;
        // The renderer consumes the same active camera as the VM publication.
        runtime.set_view(ViewInput { view: *view });
        self.seconds = clock.current_seconds;
        Ok(())
    }
}

impl Drop for AreaOwner {
    fn drop(&mut self) { self.owner.retire(); }
}

/// Original area-effect packet capture for the renderer's immutable capacity.
pub struct AreaCapture {
    key: String,
    offset: [f32; 3],
    clock: CaptureClock,
    vector_clock: Option<VectorFieldClock>,
    owner: Mutex<Option<AreaOwner>>,
    view: M4,
    projection: M4,
}

enum CaptureClock { Missile(f32), Mounted(f64) }

struct VectorFieldClock {
    scene_seconds: f64,
    scene_epoch: u64,
    definition_limit: usize,
}

impl AreaCapture {
    pub fn new(key: &str, offset: [f32; 3], range_frames: f32) -> Self {
        Self::with_clock(key, offset, CaptureClock::Missile(range_frames))
    }

    pub fn new_mounted(key: &str, offset: [f32; 3], running_s: f64) -> Self {
        Self::with_clock(key, offset, CaptureClock::Mounted(running_s))
    }

    fn with_clock(key: &str, offset: [f32; 3], clock: CaptureClock) -> Self {
        // A diagnostic camera for immutable sample sizing. Live callers publish their actual view.
        let view = Mat4::look_at_rh(Vec3::new(10.0, 20.0, -35.0), Vec3::ZERO, Vec3::Y).to_cols_array();
        let projection = Mat4::perspective_rh(std::f32::consts::FRAC_PI_3, 16.0 / 9.0, 0.1, 100.0).to_cols_array();
        Self { key: key.into(), offset, clock, vector_clock: None, owner: Mutex::new(None), view, projection }
    }

    /// Attach the diagnostic scene clock and the installed sampler capacity for immutable packet sizing.
    pub fn with_vector_fields(mut self, scene_seconds: f64, scene_epoch: u64, definition_limit: usize) -> Self {
        self.vector_clock = Some(VectorFieldClock { scene_seconds, scene_epoch, definition_limit });
        self
    }
}

impl fmt::Debug for AreaCapture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.debug_struct("AreaCapture").field("key", &self.key).finish_non_exhaustive() }
}

impl EffectSimulation for AreaCapture {
    fn instance(&self, program: Arc<EffectProgram>) -> Result<EffectInstance, String> {
        let profile = AreaProfile::load(&self.key)?;
        let (mut owner, runtime) = match self.clock {
            CaptureClock::Missile(range_frames) => AreaOwner::new(program, &profile, 1, 1, self.offset, range_frames, &self.view, &self.projection),
            CaptureClock::Mounted(seconds) => AreaOwner::new_mounted(program, &profile, 1, 1,
                Pose { t: self.offset, q: STATIONARY }, seconds, &self.view, &self.projection),
        }.map_err(|error| error.0)?;
        if let Some(clock) = &self.vector_clock {
            owner.bind_source_vector_fields(clock.scene_seconds, clock.scene_epoch, clock.definition_limit).map_err(|error| error.0)?;
        }
        *self.owner.lock().map_err(|_| "curse area packing owner is poisoned")? = Some(owner);
        Ok(runtime)
    }

    fn before_frame(&self, _inst: &mut EffectInstance, _frame: usize) {}

    fn tick_frame(&self, runtime: &mut EffectInstance, _frame: usize) -> Result<(), RuntimeError> {
        let mut owner = self.owner.lock().map_err(|_| RuntimeError("curse area packing owner is poisoned".into()))?;
        owner.as_mut().ok_or_else(|| RuntimeError("missing strict curse area packing owner".into()))?
            .tick(runtime, &self.view, &self.projection)
    }

    fn label(&self) -> String { format!("{self:?}") }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;

    #[test]
    #[ignore = "requires an installed source-owned curse program"]
    fn installed_curse_moving_source_owner_publishes_actual_pose_history() {
        let files = d2r_assets::gamefiles::require();
        let key = "data/hd/vfx/particles/missiles/curse_area/vfx_curse_area.particles";
        let program = Arc::new(EffectProgram::bind(&files.read(key).unwrap()).unwrap());
        let profile = AreaProfile::load(key).unwrap();
        let eye = Vec3::new(10.0, 20.0, -35.0);
        let view = Mat4::look_at_rh(eye, Vec3::ZERO, Vec3::Y).to_cols_array();
        let projection = Mat4::perspective_rh(std::f32::consts::FRAC_PI_3, 16.0 / 9.0, 0.1, 100.0).to_cols_array();
        let start = Pose { t: [2.0, 3.0, 4.0], q: STATIONARY };
        let mut cfg = crate::map_particles::cast::missile_instance_config(0x4aec_0821, 2, 40.0);
        cfg.effect_id = 73;
        let (mut owner, mut runtime) = AreaOwner::new_projectile(program, &profile, 8, 9, start, cfg, &view, &projection).unwrap();
        assert_eq!(runtime.cfg.missile_frames, Some((40.0, CLASSIC_HZ)));
        assert_eq!(runtime.cfg.effect_id, 73);
        assert!(!runtime.cfg.allow_reference_stubs);
        owner.tick_mounted(&mut runtime, start, &view, &projection).unwrap();
        let mut previous = start;
        for frame in 1..=12 {
            let dx = frame as f32 * 0.125;
            let pose = Pose { t: [start.t[0] + dx, start.t[1] - dx * 0.5, start.t[2]], q: Quat::from_rotation_y(dx * 0.2).to_array() };
            owner.tick_mounted(&mut runtime, pose, &view, &projection).unwrap();
            let provider = runtime.source_provider().unwrap();
            let published = provider.transform().frame().owner().unwrap();
            assert_eq!(published.previous.pose.t, previous.t);
            assert_eq!(published.previous.pose.q, previous.q);
            assert_eq!(published.current.pose.t, pose.t);
            assert_eq!(published.current.pose.q, pose.q);
            assert_eq!(published.velocity, [0.125 / DT, -0.0625 / DT, 0.0]);
            previous = pose;
        }
        assert_eq!(runtime.frame, 13);
        assert!((0..runtime.pools.len()).any(|layer| runtime.alive(layer) > 0));
        owner.stop_at(13.0 * f64::from(DT));
        assert_eq!(owner.running_s, 13.0 * f64::from(DT));
        owner.tick_mounted(&mut runtime, previous, &view, &projection).unwrap();
        assert_eq!(runtime.frame, 14);
    }

    fn render_positions(instance: &EffectInstance, plans: &[d2r_particles::pvm::capture::LayerPlan]) -> BTreeMap<(usize, usize, u64), [f32; 3]> {
        let mut out = BTreeMap::new();
        for (layer, (pool, plan)) in instance.pools.iter().zip(plans).enumerate() {
            for input in plan.inputs.iter().filter(|input| input.semantic == 0 && input.name.is_empty()) {
                for (index, particle) in pool.particles.iter().enumerate().filter(|(_, particle)| !particle.is_dead()) {
                    let value = input.slot.filter(|slot| (*slot as usize) < pool.ext_count)
                        .map(|slot| pool.ext[index * pool.ext_count + slot as usize].l).or(input.constant).unwrap();
                    out.insert((layer, input.renderer, particle.self_id), [0, 1, 2].map(|axis| f32::from_bits(value[axis])));
                }
            }
        }
        out
    }

    #[test]
    #[ignore = "requires the original two installed curse area programs"]
    fn installed_curse_area_world_space_and_source_lifetime() {
        let files = d2r_assets::gamefiles::require();
        let projection = Mat4::perspective_rh(std::f32::consts::FRAC_PI_3, 16.0 / 9.0, 0.1, 100.0).to_cols_array();
        let delta = Vec3::new(18.0, 0.0, 26.0);
        let view = |shift: Vec3, frame: usize| {
            let eye = if frame % 2 == 0 { Vec3::new(10.0, 20.0, -35.0) } else { Vec3::new(-19.0, 17.0, 29.0) };
            Mat4::look_at_rh(eye + shift, shift, Vec3::Y).to_cols_array()
        };
        for key in ["data/hd/vfx/particles/missiles/curse_area/vfx_curse_area.particles",
            "data/hd/vfx/particles/missiles/curse_area/vfx_curse_area_bloodMana.particles"]
        {
            let bytes = files.read(key).unwrap();
            let source = Arc::new(EffectProgram::bind(&bytes).unwrap());
            let plans = d2r_particles::pvm::capture::plan(&source).unwrap();
            let functions: BTreeSet<_> = source.layers.iter().flat_map(|layer| layer.scopes())
                .flat_map(|scope| scope.functions.iter()).map(|call| call.symbol.as_str()).collect();
            println!("BE5 curse area actual functions {key}: {functions:?}");
            assert!(!functions.iter().any(|name| name.to_ascii_lowercase().contains("cull")));
            let profile = AreaProfile::load(key).unwrap();
            let origin = Vec3::new(0.0, 3.0, 0.0);
            let (mut a, mut a_vm) = AreaOwner::new(source.clone(), &profile, 1, 1, origin.to_array(), 20.0,
                &view(Vec3::ZERO, 0), &projection).unwrap();
            let (mut b, mut b_vm) = AreaOwner::new(source, &profile, 2, 1, (origin + delta).to_array(), 20.0,
                &view(delta, 0), &projection).unwrap();
            let mut renderers = BTreeMap::<(usize, usize), (bool, bool, f32)>::new();
            let mut peak = 0;
            let mut last = 0;
            for frame in 0..120 {
                a.tick(&mut a_vm, &view(Vec3::ZERO, frame), &projection).unwrap_or_else(|e| panic!("{key} frame {frame}: {}", e.0));
                b.tick(&mut b_vm, &view(delta, frame), &projection).unwrap_or_else(|e| panic!("{key} translated frame {frame}: {}", e.0));
                let left = render_positions(&a_vm, &plans);
                let right = render_positions(&b_vm, &plans);
                assert_eq!(left.keys().collect::<Vec<_>>(), right.keys().collect::<Vec<_>>(), "{key} frame {frame}");
                peak = peak.max(left.len());
                last = left.len();
                for ((layer, renderer, serial), position) in left {
                    let measured = Vec3::from_array(right[&(layer, renderer, serial)]) - Vec3::from_array(position);
                    let value = renderers.entry((layer, renderer)).or_insert((true, true, 0.0));
                    value.0 &= (measured - delta).length() < 0.001;
                    value.1 &= measured.length() < 0.001;
                    value.2 = value.2.max((measured - delta).length());
                }
            }
            println!("BE5 curse area strict translations {key}: renderers world/local/max_error={renderers:?} peak={peak} final={last}");
            assert!(peak > 0 && !renderers.is_empty());
            assert_eq!(last, 0, "{key}: original area render rows did not retire");
            assert!(renderers.values().all(|(world, local, _)| *world && !*local));
        }
    }
}
