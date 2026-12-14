//! Phase-specific source time publishers. No generic endpoint/default factory.
use super::provider::{
    SourceActions, SourceBounds, SourceContext, SourceCullScene, SourceOwner,
    SourceStep,
};
use super::*;
use crate::pvm::runtime::EffectInstance;
use std::sync::{Mutex, Weak};

pub struct SourceTimeContext {
    context: Weak<SourceContext>,
    guard: f32,
    state: Mutex<(f64, Option<ClockFrame>)>,
}
pub struct SourceUpdate {
    engine: Arc<SourceTimeContext>,
    context: Arc<SourceContext>,
    clock: ClockFrame,
    interval: Arc<[f32]>,
    accumulated: f64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceScope {
    Init,
    Physics,
    TimeFixed,
    TimeVarying,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourcePhaseKind {
    OccupiedRegular,
    Endpoint,
    OccupiedPreliminary,
    LifeEndpointFirst,
    InitializerTrigger,
    InitializerGenerated,
    ForwardedCommon,
}
pub struct SourcePhase {
    origin: Weak<SourceOwner>,
    origin_generation: u64,
    update: Arc<SourceUpdate>,
    frame: Arc<FrameContext>,
    layer: usize,
    scope: SourceScope,
    start: usize,
    count: usize,
    kind: SourcePhaseKind,
    b8: ScalarTimeView,
    c8: ScalarTimeView,
    time_scale: Option<ScalarTimeView>,
}
pub struct SourceTimeScale {
    owner: Arc<SourceOwner>,
    update: Arc<SourceUpdate>,
    layer: usize,
    values: Arc<[f32]>,
}
impl SourceTimeScale {
    pub(crate) fn view(&self,start:usize,count:usize)->ContextResult<ScalarTimeView> {
        let view=ScalarTimeView::new(self.values.clone(),start,count as u32,4)?;
        view.checked_extent()?;Ok(view)
    }
}
/// One actual app-owned owner TimeScale component for one source update/frame.
/// Its scalar value is supplied explicitly; it is never inferred from dt or
/// extended from a previous particle array by filling missing entries with one.
pub struct SourceOwnerTimeScale {
    owner: Weak<SourceOwner>,
    update: Arc<SourceUpdate>,
    frame: Arc<FrameContext>,
    value: f32,
}
impl SourceOwnerTimeScale {
    pub(crate) fn require(&self,runtime:&EffectInstance,frame:&Arc<FrameContext>,update:&Arc<SourceUpdate>)->ContextResult<()> {
        let original=self.owner.upgrade().ok_or_else(||ContextError("expired actual TimeScale owner".into()))?;
        original.require_live()?;
        let current=runtime.source_provider().ok_or_else(||ContextError("actual TimeScale runtime owner absent".into()))?;
        need(Arc::ptr_eq(&original,current.owner()) && Arc::ptr_eq(&self.frame,frame) && Arc::ptr_eq(&self.update,update),
            "foreign owner/frame/update TimeScale component")?;
        need(runtime.program.layers.first().is_some(),"actual TimeScale program has no layers")
    }
    pub(crate) fn for_layer(&self,runtime:&EffectInstance,layer:usize)->ContextResult<Arc<SourceTimeScale>> {
        self.require(runtime,&self.frame,&self.update)?;
        let n=runtime.pools.get(layer).ok_or_else(||ContextError("TimeScale layer absent".into()))?.particles.len();
        self.update.publish_time_scale(runtime,&self.frame,layer,vec![self.value;n].into())
    }
    pub fn value(&self)->f32 {self.value}
}
/// Actual trigger result custody, retained by the real queued SpawnEvent.
pub struct SourceEventTime {
    pub(crate) orientation_field:std::sync::OnceLock<Arc<crate::pvm::funcs::payload::OrientationEvent>>,
    phase: Arc<SourcePhase>,
    time: Arc<[f32]>,
    offset: usize,
    generated: Option<Arc<crate::pvm::funcs::generate::Generated>>,
    lane: usize,
    key: u32,
    fraction: f32,
}
impl std::fmt::Debug for SourceEventTime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SourceEventTime")
            .field("lane", &self.lane)
            .field("key", &self.key)
            .field("time", &self.time)
            .finish_non_exhaustive()
    }
}

pub enum SourceStepPublication {
    Existing(Arc<SourceStep>),
    /// One actual camera publication shared by every owner at this substep.
    AdvancePublished {
        camera: Arc<super::provider::SourceCameraFrame>,
        bounds: SourceBounds,
        actions: SourceActions,
    },
    Advance {
        scene: Arc<SourceCullScene>,
        clip_columns: [[f32; 4]; 4],
        bounds: SourceBounds,
        actions: SourceActions,
    },
}
pub struct SourceUpdateSample {
    pub transform: Arc<SourceTransformContext>,
    pub update: Arc<SourceUpdate>,
    pub provider: SourceStepPublication,
}
pub struct SourceSubstepBatch {
    pub(crate) owner: Arc<SourceOwner>,
    pub(crate) host: ClockFrame,
    pub(crate) samples: Vec<SourceUpdateSample>,
    pub(crate) step: f32,
}
impl SourceSubstepBatch {
    pub fn new(
        owner: Arc<SourceOwner>,
        host: ClockFrame,
        samples: Vec<SourceUpdateSample>,
    ) -> ContextResult<Arc<Self>> {
        need(
            host.delta_seconds.is_finite()
                && host.delta_seconds > 0.
                && host.previous_seconds.is_finite()
                && host.current_seconds.is_finite()
                && host.previous_seconds < host.current_seconds,
            "invalid actual host frame clock",
        )?;
        let program = owner.parent().program();
        let d = program
            .max_tick_delta
            .map_err(|_| ContextError("nonuniform source substeps".into()))?
            .unwrap_or(1.);
        let count = program
            .max_tick_count
            .map_err(|_| ContextError("nonuniform source substeps".into()))?
            .map(|n| n as i32)
            .unwrap_or(1);
        let n = if count <= 1 {
            count
        } else {
            let x = (host.delta_seconds / d.max(1e-12)).clamp(0., 1_073_741_824.);
            (-(crate::pvm::libm::lrint(-0.5 - 2. * x) >> 1)).clamp(1, count)
        };
        need(
            n > 0 && samples.len() == n as usize,
            "NeedInput: exact actual source substep samples/count required",
        )?;
        let step = host.delta_seconds * (1.0 / n as f32);
        for (index, sample) in samples.iter().enumerate() {
            sample.transform.frame().require_parent(owner.parent())?;
            need(
                Arc::ptr_eq(&sample.update.context, owner.context())
                    && sample.update.clock == sample.transform.frame().clock()
                    && sample.transform.frame().clock().delta_seconds.to_bits() == step.to_bits(),
                "foreign source sample update/step clock",
            )?;
            let phase = sample.transform.phase().ok_or_else(|| {
                ContextError(
                    "NeedInput: actual selected source phase publication required".into(),
                )
            })?;
            phase.require_owner(&owner)?;
            need(
                Arc::ptr_eq(phase.update(), &sample.update),
                "foreign phase source-update owner",
            )?;
            if index == 0 {
                need(
                    sample.transform.frame().clock().previous_seconds == host.previous_seconds,
                    "first source sample does not start actual host frame",
                )?;
            } else {
                let old = samples[index - 1].transform.frame();
                let next = sample.transform.frame();
                need(
                    next.clock().sequence > old.clock().sequence
                        && next.clock().previous_seconds == old.clock().current_seconds
                        && next.owner().map(|o| o.previous) == old.owner().map(|o| o.current),
                    "source batch pose/clock history discontinuity",
                )?;
            }
        }
        need(
            samples
                .last()
                .unwrap()
                .transform
                .frame()
                .clock()
                .current_seconds
                == host.current_seconds,
            "source batch end differs from actual host frame",
        )?;
        Ok(Arc::new(Self {
            owner,
            host,
            samples,
            step,
        }))
    }
    pub fn samples(&self) -> &[SourceUpdateSample] {
        &self.samples
    }
    pub fn step_seconds(&self) -> f32 {
        self.step
    }
    pub(crate) fn require_owner(&self)->ContextResult<()> {
        self.owner.require_live()?;
        for sample in &self.samples {
            sample.transform.phase().ok_or_else(||ContextError("actual source phase missing".into()))?.require_owner(&self.owner)?;
        }
        Ok(())
    }
}

impl SourceTimeContext {
    pub fn new_source_initialized(context: Arc<SourceContext>) -> Arc<Self> {
        context
            .time
            .get_or_init(|| {
                Arc::new(Self {
                    context: Arc::downgrade(&context),
                    guard: f32::from_bits(0x7f800000),
                    state: Mutex::new((0., None)),
                })
            })
            .clone()
    }
    pub fn publish_update(
        self: &Arc<Self>,
        clock: ClockFrame,
        source_interval: f32,
    ) -> ContextResult<Arc<SourceUpdate>> {
        FpPolicy::current_thread()?;
        let context = self
            .context
            .upgrade()
            .ok_or_else(|| ContextError("source time context retired".into()))?;
        need(
            source_interval.is_finite()
                && source_interval > 0.
                && clock.delta_seconds.is_finite()
                && clock.delta_seconds > 0.
                && clock.previous_seconds.is_finite()
                && clock.current_seconds.is_finite()
                && clock.previous_seconds < clock.current_seconds,
            "unsupported actual source update/clock domain",
        )?;
        let mut state = self.state.lock().unwrap();
        if let Some(old) = state.1 {
            need(
                clock.sequence > old.sequence && clock.previous_seconds == old.current_seconds,
                "stale/discontinuous actual source update clock",
            )?;
        }
        let accumulated = state.0 + f64::from(source_interval);
        need(accumulated.is_finite(), "source accumulated time overflow")?;
        *state = (accumulated, Some(clock));
        Ok(Arc::new(SourceUpdate {
            engine: self.clone(),
            context,
            clock,
            interval: Arc::from([source_interval]),
            accumulated,
        }))
    }
}
impl SourceUpdate {
    pub(crate) fn same_context(&self,context:&Arc<SourceContext>)->bool {Arc::ptr_eq(&self.context,context)}
    pub(crate) fn lifecycle_phase(self:&Arc<Self>,runtime:&EffectInstance,frame:Arc<FrameContext>,
        layer:usize,scope:SourceScope,start:usize,count:usize,scale:Arc<[f32]>,scalar:bool,
        endpoint:Option<Arc<[f32]>>)->ContextResult<Arc<SourcePhase>> {
        let owner=self.require(runtime,&frame,layer,start,count)?;
        need(count>0 && scale.len()==count,"source lifecycle scale/span mismatch")?;
        let scale=ScalarTimeView::new(scale,0,count as u32,if scalar{0}else{4})?;
        let (kind,c8)=if let Some(values)=endpoint {
            need(values.len()==count,"source lifecycle endpoint/span mismatch")?;
            (SourcePhaseKind::Endpoint,ScalarTimeView::new(values,0,count as u32,4)?)
        }else{(SourcePhaseKind::OccupiedRegular,ScalarTimeView::new(Arc::from([0.]),0,count as u32,0)?)};
        let mut phase=SourcePhase::build(&owner,self.clone(),frame,layer,scope,start,count,kind,
            ScalarTimeView::new(self.interval.clone(),0,count as u32,0)?,c8)?;
        Arc::get_mut(&mut phase).unwrap().time_scale=Some(scale);Ok(phase)
    }
    pub fn publish_owner_time_scale(self:&Arc<Self>,runtime:&EffectInstance,frame:Arc<FrameContext>,value:f32)
        ->ContextResult<Arc<SourceOwnerTimeScale>> {
        let owner=self.require(runtime,&frame,0,0,runtime.pools.first().map_or(0,|p|p.particles.len()))?;
        need(value.is_finite(),"actual owner TimeScale outside finite supported domain")?;
        need(frame.owner().is_some() && runtime.context().is_some_and(|c|c.inputs().owner_handles.as_deref()==Some(&[0])),
            "NeedInput: active owner TimeScale requires actual admitted single-owner association")?;
        Ok(Arc::new(SourceOwnerTimeScale{owner:Arc::downgrade(&owner),update:self.clone(),frame,value}))
    }
    pub(crate) fn occupied_with_scale(self:&Arc<Self>,runtime:&EffectInstance,frame:Arc<FrameContext>,layer:usize,
        scope:SourceScope,start:usize,count:usize,scale:&Arc<SourceOwnerTimeScale>)->ContextResult<Arc<SourcePhase>> {
        scale.require(runtime,&frame,self)?;
        let phase=self.occupied_preliminary(runtime,frame,layer,scope,start,count)?;
        self.attach_scale(runtime,phase,scale)
    }
    pub(crate) fn attach_scale(self:&Arc<Self>,runtime:&EffectInstance,mut phase:Arc<SourcePhase>,
        scale:&Arc<SourceOwnerTimeScale>)->ContextResult<Arc<SourcePhase>> {
        scale.require(runtime,phase.frame(),self)?;
        let (layer,_,start,count)=phase.selection();
        let rows=scale.for_layer(runtime,layer)?;
        // Active actual per-owner TimeScale is gathered into the native packed
        // row descriptor. Equal component values do not compress its stride.
        Arc::get_mut(&mut phase).ok_or_else(||ContextError("source phase already published before TimeScale attachment".into()))?
            .time_scale=Some(rows.view(start,count)?);
        Ok(phase)
    }
    pub(crate) fn validate_born_row(self:&Arc<Self>,runtime:&EffectInstance,frame:Arc<FrameContext>,layer:usize,lane:usize)->ContextResult<()> {
        let event=runtime.source_payload(layer,lane).ok_or_else(||ContextError(format!("grown source layer {layer} lane {lane} has no actual birth owner")))?;
        // The same ownership checks used by the successful actual initializer,
        // including same update, actual installed row and original owner.
        self.initializer_from_event(runtime,frame,layer,lane,event).map(|_|())
    }
    /// Allocate the actual deferred runtime and install this selected occupied
    /// publication before any initializer can execute. Endpoints are derived
    /// from this source update; callers supply actual execution parents only.
    pub fn new_occupied_instance(
        self: &Arc<Self>,
        owner: Arc<SourceOwner>,
        frame: Arc<FrameContext>,
        camera: Arc<super::provider::SourceCameraFrame>,
        bounds: SourceBounds,
        actions: SourceActions,
        layer: usize,
        scope: SourceScope,
        owner_handles: Option<Arc<[i32]>>,
        times: TickTimes,
        fp: FpPolicy,
    ) -> Result<EffectInstance, crate::pvm::runtime::RuntimeError> {
        let build = (|| -> ContextResult<EffectInstance> {
            frame.require_parent(owner.parent())?;
            need(
                Arc::ptr_eq(owner.context(), &self.context) && frame.clock() == self.clock,
                "foreign occupied-constructor update/owner/frame",
            )?;
            need(
                layer < owner.parent().program().layers.len(),
                "occupied constructor selected layer missing",
            )?;
            let transform = SourceTransformContext::new(
                frame.clone(),
                SourceInputs {
                    interval_seconds: self.interval(),
                    time_b8: ScalarTimeView::new(self.interval.clone(), 0, 1, 0)?,
                    time_c8: ScalarTimeView::new(Arc::from([0.]), 0, 1, 0)?,
                    owner_handles,
                    times,
                    fp,
                },
            )?;
            let step = owner.begin_step(transform, camera, bounds, actions)?;
            let mut runtime = EffectInstance::new_with_source_provider(step)
                .map_err(|e| ContextError(e.0))?;
            let count = runtime.pools[layer].particles.len();
            let phase = self.occupied_preliminary(&runtime, frame, layer, scope, 0, count)?;
            runtime
                .install_phase(phase)
                .map_err(|e| ContextError(e.0))?;
            Ok(runtime)
        })();
        build.map_err(|e| crate::pvm::runtime::RuntimeError(e.0))
    }
    pub fn interval(&self) -> f32 {
        self.interval[0]
    }
    pub fn accumulated(&self) -> f64 {
        self.accumulated
    }
    pub fn clock(&self) -> ClockFrame {
        self.clock
    }
    fn require(
        &self,
        runtime: &EffectInstance,
        frame: &Arc<FrameContext>,
        layer: usize,
        start: usize,
        count: usize,
    ) -> ContextResult<Arc<SourceOwner>> {
        need(
            self.context.accepts_time_parent(frame.parent()) && self.clock == frame.clock(),
            "foreign source update/context/frame",
        )?;
        let owner=runtime.source_provider().ok_or_else(||ContextError("actual source runtime owner missing".into()))?.owner().clone();
        owner.require_live()?;
        need(
            Arc::ptr_eq(owner.context(), &self.context),
            "foreign/missing actual source runtime context owner",
        )?;
        let installed = runtime
            .context()
            .ok_or_else(|| ContextError("actual runtime parent absent".into()))?;
        frame.require_parent(installed.frame().parent())?;
        need(
            Arc::ptr_eq(&runtime.program, frame.parent().program()),
            "foreign phase program owner",
        )?;
        let pool = runtime
            .pools
            .get(layer)
            .ok_or_else(|| ContextError("source phase layer missing".into()))?;
        need(
            count > 0
                && start
                    .checked_add(count)
                    .is_some_and(|end| end <= pool.particles.len()),
            "source selected span empty/outside actual storage",
        )?;
        Ok(owner)
    }
    pub fn occupied_preliminary(
        self: &Arc<Self>,
        runtime: &EffectInstance,
        frame: Arc<FrameContext>,
        layer: usize,
        scope: SourceScope,
        start: usize,
        count: usize,
    ) -> ContextResult<Arc<SourcePhase>> {
        let owner=self.require(runtime, &frame, layer, start, count)?;
        SourcePhase::build(
            &owner,
            self.clone(),
            frame,
            layer,
            scope,
            start,
            count,
            SourcePhaseKind::OccupiedPreliminary,
            ScalarTimeView::new(self.interval.clone(), 0, count as u32, 0)?,
            ScalarTimeView::new(Arc::from([0.]), 0, count as u32, 0)?,
        )
    }
    pub fn publish_time_scale(
        self: &Arc<Self>,
        runtime: &EffectInstance,
        frame: &Arc<FrameContext>,
        layer: usize,
        values: Arc<[f32]>,
    ) -> ContextResult<Arc<SourceTimeScale>> {
        let owner=self.require(runtime, frame, layer, 0, values.len())?;
        need(
            values.len() == runtime.pools[layer].particles.len()
                && values.iter().all(|v| v.is_finite()),
            "actual full TimeScale storage missing/nonfinite",
        )?;
        need(
            Arc::ptr_eq(owner.context(), &self.context),
            "foreign TimeScale source owner",
        )?;
        Ok(Arc::new(SourceTimeScale {
            owner,
            update: self.clone(),
            layer,
            values,
        }))
    }
    pub fn life_endpoint_first(
        self: &Arc<Self>,
        runtime: &mut EffectInstance,
        frame: Arc<FrameContext>,
        layer: usize,
        scope: SourceScope,
        start: usize,
        count: usize,
        time_scale: &Arc<SourceTimeScale>,
    ) -> ContextResult<Arc<SourcePhase>> {
        let owner=self.require(runtime, &frame, layer, start, count)?;
        need(
            Arc::ptr_eq(&owner, &time_scale.owner)
                && Arc::ptr_eq(self, &time_scale.update)
                && time_scale.layer == layer,
            "foreign actual TimeScale publication",
        )?;
        let lp = &runtime.program.layers[layer];
        let inv = lp.inv_life_slot.ok_or_else(|| {
            ContextError("NeedInput: actual registered self.invLife missing".into())
        })? as usize;
        let ratio = lp.life_ratio_slot.ok_or_else(|| {
            ContextError("NeedInput: actual registered self.lifeRatio missing".into())
        })? as usize;
        let pool = &mut runtime.pools[layer];
        need(
            inv < pool.ext_count
                && ratio < pool.ext_count
                && pool
                    .particles
                    .len()
                    .checked_mul(pool.ext_count)
                    .is_some_and(|n| n == pool.ext.len())
                && time_scale.values.len() == pool.particles.len(),
            "registered source life fields/TimeScale backing outside current storage",
        )?;
        let mut residual = Vec::with_capacity(count);
        for lane in start..start + count {
            let a = pool.ext[lane * pool.ext_count + ratio].f(0);
            let b = pool.ext[lane * pool.ext_count + inv].f(0);
            let scale = time_scale.values[lane];
            need(
                a.is_finite() && b.is_finite(),
                "nonfinite source life field unsupported",
            )?;
            let r = 1.0 / (b * scale);
            let remaining = if r == 0. || !r.is_finite() {
                0.
            } else {
                let v = (1.0 - a) * r + self.interval();
                if v > 0. { v } else { 0. }
            };
            let c = self.interval() - remaining;
            let c = if c < 0. { 0. } else { c };
            need(c.is_finite(), "source life residual overflow unsupported")?;
            residual.push(c);
        }
        // All inputs checked before the actual source side effect.
        for lane in start..start + count {
            pool.particles[lane].life_ratio = 1.;
            pool.ext[lane * pool.ext_count + ratio] = crate::pvm::vm::Rv::scalar(1.);
        }
        SourcePhase::build(
            &owner,
            self.clone(),
            frame,
            layer,
            scope,
            start,
            count,
            SourcePhaseKind::LifeEndpointFirst,
            ScalarTimeView::new(self.interval.clone(), 0, count as u32, 0)?,
            ScalarTimeView::new(Arc::from(residual), 0, count as u32, 4)?,
        )
    }
    pub fn conditional_second_span(&self) -> ContextResult<()> {
        Err(ContextError("NeedInput: processing a second span requires the compaction caller and the original incoming time view".into()))
    }
    pub(crate) fn initializer_from_event(
        self: &Arc<Self>,
        runtime: &EffectInstance,
        frame: Arc<FrameContext>,
        layer: usize,
        slot: usize,
        event: &Arc<crate::pvm::vm::SpawnEvent>,
    ) -> ContextResult<Arc<SourcePhase>> {
        let owner=self.require(runtime, &frame, layer, slot, 1)?;
        need(
            runtime
                .source_payload(layer, slot)
                .is_some_and(|e| Arc::ptr_eq(e, event)),
            "foreign initializer event owner",
        )?;
        let time = event.source_time.as_ref().ok_or_else(|| {
            ContextError(
                "NeedInput: initializer is missing the event time from trigger or generate"
                    .into(),
            )
        })?;
        time.phase.require_owner(&owner)?;
        need(
            Arc::ptr_eq(&time.phase.update, self),
            "NeedInput: cross-update event task timing transport uncharacterized",
        )?;
        let view = ScalarTimeView::new(time.time.clone(), time.offset, 1, 4)?;
        SourcePhase::build(
            &owner,
            self.clone(),
            frame,
            layer,
            SourceScope::Init,
            slot,
            1,
            if time.generated.is_some() {SourcePhaseKind::InitializerGenerated} else {SourcePhaseKind::InitializerTrigger},
            view.clone(),
            view,
        )
    }
}
impl SourcePhase {
    pub(crate) fn same_time_storage(&self)->bool {
        Arc::ptr_eq(&self.b8.backing,&self.c8.backing) && self.b8.base==self.c8.base
            && (self.b8.stride_bytes==0)==(self.c8.stride_bytes==0)
    }
    pub(crate) fn generated(self:&Arc<Self>,lane:usize,key:u32,fraction:f32,time:Arc<[f32]>,offset:usize,
        cache:Arc<crate::pvm::funcs::generate::Generated>)->ContextResult<Arc<SourceEventTime>> {
        self.lane(self.layer,lane)?;
        need(fraction.is_finite() && time.get(offset).is_some_and(|t|t.is_finite()),"invalid owned generated time/fraction")?;
        Ok(Arc::new(SourceEventTime {orientation_field:std::sync::OnceLock::new(),phase:self.clone(),time,offset:offset,generated:Some(cache),lane,key,fraction}))
    }
    fn origin(&self)->ContextResult<Arc<SourceOwner>> {
        let owner=self.origin.upgrade().ok_or_else(||ContextError("expired source phase owner".into()))?;
        owner.require_live()?;
        need(owner.generation()==self.origin_generation&&Arc::ptr_eq(owner.context(),&self.update.context),"foreign source phase owner generation/context")?;
        self.frame.require_parent(owner.parent())?;
        Ok(owner)
    }
    pub(crate) fn validate_origin(&self)->ContextResult<()> {self.origin().map(|_|())}
    pub(crate) fn require_owner(&self,receiving:&Arc<SourceOwner>)->ContextResult<()> {
        let original=self.origin()?;
        need(Arc::ptr_eq(&original,receiving)&&Arc::ptr_eq(&self.update.context,receiving.context()),"foreign source phase actual owner/context")
    }
    pub fn forward_common(
        self: &Arc<Self>,
        runtime: &EffectInstance,
        scope: SourceScope,
        start: usize,
        count: usize,
    ) -> ContextResult<Arc<Self>> {
        let owner=self.update
            .require(runtime, &self.frame, self.layer, start, count)?;
        self.require_owner(&owner)?;
        need(
            start >= self.start
                && start
                    .checked_add(count)
                    .is_some_and(|end| end <= self.start + self.count),
            "common caller span outside actual source phase",
        )?;
        let mut forwarded = Self::build(
            &owner,
            self.update.clone(),
            self.frame.clone(),
            self.layer,
            scope,
            start,
            count,
            SourcePhaseKind::ForwardedCommon,
            self.b8.subview(start - self.start, count)?,
            self.c8.subview(start - self.start, count)?,
        )?;
        Arc::get_mut(&mut forwarded).unwrap().time_scale = self.time_scale.as_ref()
            .map(|view| view.subview(start - self.start, count)).transpose()?;
        Ok(forwarded)
    }
    pub(crate) fn first_lane(&self) -> (usize, usize) {
        (self.layer, self.start)
    }
    pub(crate) fn selection(&self) -> (usize, SourceScope, usize, usize) {
        (self.layer, self.scope, self.start, self.count)
    }
    fn build(
        owner:&Arc<SourceOwner>,
        update: Arc<SourceUpdate>,
        frame: Arc<FrameContext>,
        layer: usize,
        scope: SourceScope,
        start: usize,
        count: usize,
        kind: SourcePhaseKind,
        b8: ScalarTimeView,
        c8: ScalarTimeView,
    ) -> ContextResult<Arc<Self>> {
        owner.require_live()?;
        need(Arc::ptr_eq(owner.context(),&update.context),"foreign source phase construction owner/context")?;
        frame.require_parent(owner.parent())?;
        need(
            count > 0
                && count <= u32::MAX as usize
                && b8.count() == count as u32
                && c8.count() == count as u32,
            "source count empty/overflow/descriptor mismatch",
        )?;
        b8.checked_extent()?;
        c8.checked_extent()?;
        Ok(Arc::new(Self {
            origin:Arc::downgrade(owner),
            origin_generation:owner.generation(),
            update,
            frame,
            layer,
            scope,
            start,
            count,
            kind,
            b8,
            c8,
            time_scale:None,
        }))
    }
    pub fn kind(&self) -> SourcePhaseKind {
        self.kind
    }
    pub fn views(&self) -> (&ScalarTimeView, &ScalarTimeView) {
        (&self.b8, &self.c8)
    }
    pub fn time_scale_view(&self)->Option<&ScalarTimeView> {self.time_scale.as_ref()}
    pub fn update(&self) -> &Arc<SourceUpdate> {
        &self.update
    }
    pub(crate) fn frame(&self) -> &Arc<FrameContext> {
        &self.frame
    }
    pub(crate) fn lane(&self, layer: usize, index: usize) -> ContextResult<(f32, f32)> {
        self.validate_origin()?;
        need(
            layer == self.layer && index >= self.start && index - self.start < self.count,
            "NeedInput: source phase/lane outside actual selected storage",
        )?;
        Ok((
            self.b8.lane(index - self.start)?,
            self.c8.lane(index - self.start)?,
        ))
    }
    pub(crate) fn guard(&self) -> f32 {
        self.update.engine.guard
    }
    pub(crate) fn matches_scope(&self, scope: SourceScope) -> bool {
        self.scope == scope
    }
    pub(crate) fn require_call(
        &self,
        layer: &crate::pvm::bind::LayerProgram,
        scope: &crate::pvm::bind::Program,
    ) -> ContextResult<()> {
        let at = layer
            .scopes()
            .iter()
            .position(|s| std::ptr::eq(*s, scope))
            .ok_or_else(|| ContextError("foreign source scope owner".into()))?;
        let kind = [
            SourceScope::Init,
            SourceScope::Physics,
            SourceScope::TimeFixed,
            SourceScope::TimeVarying,
        ][at];
        need(
            layer.id as usize == self.layer && self.matches_scope(kind),
            "NeedInput: actual selected scope/phase caller publication missing",
        )
    }
    pub(crate) fn trigger(
        self: &Arc<Self>,
        layer: usize,
        index: usize,
        fraction: f32,
        key: u32,
    ) -> ContextResult<Arc<SourceEventTime>> {
        let (b, c) = self.lane(layer, index)?;
        need(
            fraction.is_finite(),
            "nonfinite source trigger fraction unsupported",
        )?;
        // Finite MAXSS(+0,f), then MINSS(1,result), including signed zero.
        let f = if fraction < 0. { 0. } else { fraction };
        let f = if f >= 1. { 1. } else { f };
        let time = (c - b) * f + b;
        need(time.is_finite(), "source trigger time overflow unsupported")?;
        Ok(Arc::new(SourceEventTime {
            orientation_field:std::sync::OnceLock::new(),
            phase: self.clone(),
            time: Arc::from([time]),
            offset:0,
            generated:None,
            lane: index,
            key,
            fraction: f,
        }))
    }
}
impl SourceEventTime {
    pub(crate) fn belongs_generated(&self,g:&Arc<crate::pvm::funcs::generate::Generated>)->bool {self.generated.as_ref().is_some_and(|actual|Arc::ptr_eq(actual,g))}
    pub(crate) fn task_start(&self)->bool {self.generated.is_some() && self.offset==0}
    pub fn value(&self) -> f32 {
        self.time[self.offset]
    }
    pub fn source_lane(&self) -> usize {
        self.lane
    }
    pub(crate) fn key(&self) -> u32 {
        self.key
    }
    pub(crate) fn fraction(&self) -> f32 {
        self.fraction
    }
}

#[cfg(test)]
#[path = "time_tests.rs"]
mod tests;
