//! Owned source-default lifecycle and shared logical light service. No native
//! capability inference or physical light payload readiness is represented.
use super::*;
use crate::pvm::native_host::LightPool;
use std::{
    collections::BTreeMap,
    sync::{
        Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
};

struct SharedLights {
    pool: LightPool,
    owners: BTreeMap<i32, Weak<SourceOwner>>,
    handles: BTreeMap<(i32, i32), Weak<SourceOwner>>,
}
pub struct SourceContext {
    pub(super) scene_clock:std::sync::OnceLock<Arc<super::vectorfield::SourceSceneClock>>,
    pub(super) vector_fields:Mutex<BTreeMap<usize,Arc<super::vectorfield::SourceVectorFields>>>,
    pub(crate) payload_names:Mutex<BTreeMap<String,Arc<crate::pvm::funcs::payload::SourceName>>>,
    pub(super) coordinates: std::sync::OnceLock<Arc<super::orientation_field::SourceCoordinates>>,
    pub(super) lifecycle: std::sync::OnceLock<Arc<super::lifecycle::SourceLifecycle>>,
    pub(super) time:std::sync::OnceLock<Arc<super::time::SourceTimeContext>>,
    application: u64,
    source: SourceEpoch,
    generation: u64,
    threshold: f32,
    lights: Mutex<SharedLights>,
}
impl SourceContext {
    pub fn new_source_defaults(
        application: u64,
        source: SourceEpoch,
        generation: u64,
    ) -> Arc<Self> {
        Arc::new(Self {
            scene_clock:std::sync::OnceLock::new(),
            vector_fields:Mutex::new(BTreeMap::new()),
            coordinates:std::sync::OnceLock::new(),
            payload_names:Mutex::new(BTreeMap::new()),
            lifecycle: std::sync::OnceLock::new(),
            time:std::sync::OnceLock::new(),
            application,
            source,
            generation,
            threshold: f32::from_bits(0x7f800000),
            lights: Mutex::new(SharedLights {
                pool: LightPool::default(),
                owners: BTreeMap::new(),
                handles: BTreeMap::new(),
            }),
        })
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub(crate) fn accepts_time_parent(&self,parent:&ActualAppInstanceConfig)->bool {self.application==parent.app().application&&self.source==parent.source()}
    pub fn live_lights(
        &self,
        owner: &Arc<SourceOwner>,
    ) -> ContextResult<Vec<SourceLightLease>> {
        need(
            std::ptr::eq(self, owner.context.as_ref()),
            "foreign source light context",
        )?;
        let state = self.lights.lock().unwrap();
        Ok(state
            .handles
            .iter()
            .filter(|(_, w)| Weak::ptr_eq(w, &owner.weak))
            .map(|(&(uid, slot), _)| SourceLightLease {
                owner: owner.clone(),
                uid,
                slot,
            })
            .collect())
    }
    fn release(&self, owner: &SourceOwner) {
        let mut s = self.lights.lock().unwrap();
        let id = owner.parent.config().effect_id;
        let handles: Vec<_> = s
            .handles
            .iter()
            .filter(|(_, w)| Weak::ptr_eq(w, &owner.weak))
            .map(|(h, _)| *h)
            .collect();
        for (uid, slot) in handles {
            s.pool.update(uid, slot, id, 0, true);
            s.handles.remove(&(uid, slot));
        }
        if s.owners
            .get(&id)
            .is_some_and(|w| Weak::ptr_eq(w, &owner.weak))
        {
            s.owners.remove(&id);
        }
    }
}
struct OwnerState {
    flags: u8,
    retired: bool,
    last: Option<Arc<SourceTransformContext>>,
    current: Weak<SourceStep>,
}
pub struct SourceOwner {
    context: Arc<SourceContext>,
    parent: Arc<ActualAppInstanceConfig>,
    generation: u64,
    weak: Weak<Self>,
    state: Mutex<OwnerState>,
    attached: AtomicBool,
}
#[derive(Clone, Copy, Debug)]
pub enum RenderingPolicy {
    Keep,
    App(bool),
    NativeSetter(bool),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransformUpdate {
    Unchanged,
    Dirty,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Discontinuity {
    None,
    Force,
    Suppress,
    ForceAndSuppress,
}
#[derive(Clone, Copy, Debug)]
pub struct SourceActions {
    pub running: Option<bool>,
    pub rendering: RenderingPolicy,
    pub update: TransformUpdate,
    pub discontinuity: Discontinuity,
}
#[derive(Clone, Copy, Debug)]
pub enum SourceBounds {
    Present { min: [f32; 3], max: [f32; 3] },
    MissingOwner,
    PresentUnformed,
}
impl SourceOwner {
    pub fn admit(
        context: Arc<SourceContext>,
        parent: Arc<ActualAppInstanceConfig>,
        owner_generation: u64,
    ) -> ContextResult<Arc<Self>> {
        need(
            context.application == parent.app().application && context.source == parent.source(),
            "foreign source context/application/resource",
        )?;
        need(
            parent.program().unresolved_functions.is_empty()
                && parent.program().reference_stubs.is_empty(),
            "source owner cannot admit unresolved/stub program",
        )?;
        let mut s = context.lights.lock().unwrap();
        let id = parent.config().effect_id;
        need(
            s.owners.get(&id).is_none_or(|w| w.strong_count() == 0),
            "EffectID already owned by an actual admitted source instance",
        )?;
        let owner = Arc::new_cyclic(|weak| Self {
            context: context.clone(),
            parent,
            generation: owner_generation,
            weak: weak.clone(),
            state: Mutex::new(OwnerState {
                flags: 0x81,
                retired: false,
                last: None,
                current: Weak::new(),
            }),
            attached: AtomicBool::new(false),
        });
        s.owners.insert(id, Arc::downgrade(&owner));
        Ok(owner)
    }
    pub fn parent(&self) -> &Arc<ActualAppInstanceConfig> {
        &self.parent
    }
    pub fn context(&self) -> &Arc<SourceContext> {
        &self.context
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub(crate) fn require_live(&self)->ContextResult<()> {
        need(!self.state.lock().unwrap().retired,"retired source phase owner")
    }
    pub fn retire(&self) {
        self.state.lock().unwrap().retired = true;
        self.context.release(self);
    }
    pub(crate) fn stop_running(&self) -> ContextResult<()> {
        let mut state = self.state.lock().unwrap();
        need(!state.retired, "retired source lifecycle owner")?;
        state.flags &= 0x7f;
        Ok(())
    }
    pub(crate) fn attach(&self) -> ContextResult<()> {
        need(!self.state.lock().unwrap().retired, "retired source owner")?;
        need(
            self.attached
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok(),
            "source owner already attached to actual runtime",
        )
    }
    pub fn begin_step(
        self: &Arc<Self>,
        transform: Arc<SourceTransformContext>,
        camera: Arc<SourceCameraFrame>,
        bounds: SourceBounds,
        actions: SourceActions,
    ) -> ContextResult<Arc<SourceStep>> {
        if let Some(phase)=transform.phase(){phase.require_owner(self)?;}
        transform.frame().require_parent(&self.parent)?;
        transform.inputs().fp.validate()?;
        camera.require(&self.context, &transform)?;
        match bounds {
            SourceBounds::Present { min, max } => {
                need(
                    self.parent.owner().is_some(),
                    "present bounds need actual owner",
                )?;
                need(
                    min.iter().chain(&max).all(|x| x.is_finite()),
                    "NeedInput: nonfinite actual owner bounds outside finite source domain",
                )?;
            }
            SourceBounds::MissingOwner => need(
                self.parent.owner().is_none(),
                "present owner cannot use missing-owner source fallback",
            )?,
            SourceBounds::PresentUnformed => {
                return Err(ContextError(
                    "NeedInput: present owner bounds not constructed".into(),
                ));
            }
        }
        need(
            !matches!(actions.rendering, RenderingPolicy::NativeSetter(_)),
            "NeedInput: native rendering setter descriptor capability8 uncharacterized; use explicit actual app policy",
        )?;
        need(
            actions.discontinuity == Discontinuity::None
                || actions.update == TransformUpdate::Dirty,
            "source discontinuity needs actual dirty update event",
        )?;
        let mut state = self.state.lock().unwrap();
        need(!state.retired, "retired source owner")?;
        if let Some(old) = &state.last {
            need(
                transform.frame().clock().sequence > old.frame().clock().sequence
                    && transform.frame().clock().previous_seconds
                        == old.frame().clock().current_seconds
                    && transform.frame().owner().map(|o| o.previous)
                        == old.frame().owner().map(|o| o.current),
                "stale/discontinuous source owner clock/pose generation",
            )?;
        }
        if actions.update == TransformUpdate::Unchanged {
            need(
                transform
                    .frame()
                    .owner()
                    .is_none_or(|o| o.previous.pose == o.current.pose),
                "NeedInput: changed actual transform needs source dirty event",
            )?;
        }
        let mut flags = state.flags;
        if let Some(run) = actions.running {
            flags = (flags & 0x7f) | if run { 0x80 } else { 0 };
        }
        if let RenderingPolicy::App(render) = actions.rendering {
            flags = (flags & 0xfe) | u8::from(render);
        }
        if actions.update == TransformUpdate::Dirty {
            let owner = transform.frame().owner().ok_or_else(|| {
                ContextError(
                    "NeedInput: dirty source transform has no actual owner poses".into(),
                )
            })?;
            flags = (flags & !0x18)
                | match actions.discontinuity {
                    Discontinuity::None => 0,
                    Discontinuity::Force => 8,
                    Discontinuity::Suppress => 0x10,
                    Discontinuity::ForceAndSuppress => 0x18,
                };
            let [x, y, z] =
                std::array::from_fn(|i| owner.previous.pose.t[i] - owner.current.pose.t[i]);
            // Actual finite coordinates may overflow: Inf>=source Inf is TRUE.
            let norm = ((x * x + 0.0) + y * y) + z * z;
            let limit = self.context.threshold * self.context.threshold;
            let cleared = flags & 0xfb;
            flags = (if cleared & 8 != 0 || (cleared & 0x10 == 0 && norm >= limit) {
                cleared | 4
            } else {
                cleared
            }) & 0xe7;
        }
        let step = Arc::new(SourceStep {
            matrices:std::sync::OnceLock::new(),
            vector_step:std::sync::OnceLock::new(),
            pctxi:std::sync::OnceLock::new(),
            owner: self.clone(),
            transform: transform.clone(),
            camera,
            bounds,
            flags,
            claimed: AtomicBool::new(false),
        });
        state.flags = flags;
        state.last = Some(transform);
        state.current = Arc::downgrade(&step);
        Ok(step)
    }
}
impl Drop for SourceOwner {
    fn drop(&mut self) {
        self.context.release(self);
    }
}

pub struct SourceCullScene {
    context: Arc<SourceContext>,
    generation: u64,
    flag160: u8,
    scale: f32,
    current: Mutex<(Option<u64>, Weak<SourceCameraFrame>)>,
}
pub struct SourceCameraFrame {
    scene: Arc<SourceCullScene>,
    clock: ClockFrame,
    view_generation: u64,
    view: ViewInput,
    columns: [[f32; 4]; 4],
}
impl SourceCullScene {
    pub fn new_source_defaults(
        context: Arc<SourceContext>,
        scene_generation: u64,
    ) -> Arc<Self> {
        Arc::new(Self {
            context,
            generation: scene_generation,
            flag160: 0,
            scale: f32::from_bits(0x3f800000),
            current: Mutex::new((None, Weak::new())),
        })
    }
    pub fn publish_camera(
        self: &Arc<Self>,
        clock: ClockFrame,
        view_generation: u64,
        view: ViewInput,
        clip_columns: [[f32; 4]; 4],
    ) -> ContextResult<Arc<SourceCameraFrame>> {
        need(
            clock.delta_seconds.is_finite()
                && clock.delta_seconds > 0.
                && clock.previous_seconds.is_finite()
                && clock.current_seconds.is_finite()
                && clock.previous_seconds < clock.current_seconds,
            "invalid actual source camera clock",
        )?;
        need(
            view.view
                .iter()
                .chain(clip_columns.iter().flatten())
                .all(|x| x.is_finite())
                && clip_columns.iter().flatten().any(|x| *x != 0.),
            "NeedInput: actual finite nonzero camera publication required; constructor zeros are not camera-ready",
        )?;
        let mut current = self.current.lock().unwrap();
        if let Some(old) = current.0 {
            need(clock.sequence > old, "stale source camera publication")?;
        }
        let frame = Arc::new(SourceCameraFrame {
            scene: self.clone(),
            clock,
            view_generation,
            view,
            columns: clip_columns,
        });
        *current = (Some(clock.sequence), Arc::downgrade(&frame));
        Ok(frame)
    }
}
impl SourceCameraFrame {
    fn require(
        self: &Arc<Self>,
        context: &Arc<SourceContext>,
        transform: &Arc<SourceTransformContext>,
    ) -> ContextResult<()> {
        let scene = transform.frame().scene();
        need(
            Arc::ptr_eq(&self.scene.context, context)
                && self.clock == transform.frame().clock()
                && self.scene.generation == scene.scene_generation
                && self.view_generation == scene.view_generation
                && self.view.view.map(f32::to_bits) == scene.view.view.map(f32::to_bits),
            "foreign source camera/context/frame/view generation",
        )?;
        need(
            self.scene
                .current
                .lock()
                .unwrap()
                .1
                .upgrade()
                .is_some_and(|c| Arc::ptr_eq(&c, self)),
            "stale source camera snapshot",
        )
    }
}
pub struct SourceStep {
    pub(super) matrices:std::sync::OnceLock<Arc<super::transform::SourceOwnerMatrices>>,
    pub(super) vector_step:std::sync::OnceLock<Arc<super::vectorfield::SourceVectorStep>>,
    pub(super) pctxi:std::sync::OnceLock<Arc<super::orientation_field::SourcePctxI>>,
    owner: Arc<SourceOwner>,
    transform: Arc<SourceTransformContext>,
    camera: Arc<SourceCameraFrame>,
    bounds: SourceBounds,
    flags: u8,
    claimed: AtomicBool,
}
impl SourceStep {
    pub(crate) fn rephase(self:&Arc<Self>,transform:Arc<SourceTransformContext>)->ContextResult<Arc<Self>> {
        if let Some(phase)=transform.phase(){phase.require_owner(&self.owner)?;}
        self.validate()?;need(Arc::ptr_eq(self.transform.frame(),transform.frame()),"foreign source phase base frame")?;
        let mut state=self.owner.state.lock().unwrap();let next=Arc::new(Self{matrices:self.matrices.clone(),vector_step:self.vector_step.clone(),pctxi:self.pctxi.clone(),owner:self.owner.clone(),transform:transform.clone(),camera:self.camera.clone(),bounds:self.bounds,flags:self.flags,claimed:AtomicBool::new(self.claimed.load(Ordering::Acquire))});
        state.last=Some(transform);state.current=Arc::downgrade(&next);Ok(next)
    }
    pub fn owner(&self) -> &Arc<SourceOwner> {
        &self.owner
    }
    pub fn transform(&self) -> &Arc<SourceTransformContext> {
        &self.transform
    }
    pub fn camera(&self) -> &Arc<SourceCameraFrame> {
        &self.camera
    }
    pub(crate) fn validate(self: &Arc<Self>) -> ContextResult<()> {
        if let Some(phase)=self.transform.phase(){phase.require_owner(&self.owner)?;}
        self.transform.inputs().fp.validate()?;
        self.camera.require(&self.owner.context, &self.transform)?;
        let s = self.owner.state.lock().unwrap();
        need(
            !s.retired && s.current.upgrade().is_some_and(|v| Arc::ptr_eq(&v, self)),
            "stale/retired source owner step",
        )
    }
    pub(crate) fn claim(
        self: &Arc<Self>,
        transform: &Arc<SourceTransformContext>,
    ) -> ContextResult<()> {
        self.validate()?;
        need(
            Arc::ptr_eq(transform, &self.transform),
            "foreign source transform context",
        )?;
        need(
            self.claimed
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok(),
            "source step already consumed",
        )
    }
    pub(crate) fn lifecycle(&self, symbol: &str) -> ContextResult<bool> {
        let mask = match symbol {
            "effect.isRunning_pCtxI" => 0x80,
            "effect.isRenderingEnabled_pCtxI" => 1,
            "effect.isTeleporting_pCtxI" => 4,
            _ => {
                return Err(ContextError(
                    "uncharacterized source lifecycle symbol".into(),
                ));
            }
        };
        Ok(self.flags & mask != 0)
    }
    pub fn light_host_flag(self: &Arc<Self>) -> ContextResult<i32> {
        self.validate()?;
        let (min, max) = match self.bounds {
            SourceBounds::Present { min, max } => (min, max),
            SourceBounds::MissingOwner => ([f32::MAX; 3], [-f32::MAX; 3]),
            SourceBounds::PresentUnformed => {
                return Err(ContextError("NeedInput: actual bounds absent".into()));
            }
        };
        // Source scene default flag160=0 and scale=+1. Inverted bounds return0
        // BEFORE scaling/corner formation, including actual MissingOwner.
        if (0..3).any(|i| min[i] > max[i]) {
            return Ok(0);
        }
        if self.camera.scene.flag160 != 0 {return Ok(0);}
        let scale=self.camera.scene.scale;
        Ok(i32::from(!clip_source(
            self.camera.columns,
            min.map(|v| v * scale),
            max.map(|v| v * scale),
        )?))
    }
    pub(crate) fn allocate_light(&self) -> ContextResult<(i32, i32)> {
        let mut s = self.owner.context.lights.lock().unwrap();
        let h = s.pool.alloc(self.owner.parent.config().effect_id);
        if h.0 >= 0 {
            // The original pool can evict its oldest alloc_flag0 record at
            // capacity. Retire the old logical lease for this reused slot.
            s.handles.retain(|&(_, slot), _| slot != h.1);
            s.handles.insert(h, self.owner.weak.clone());
        }
        Ok(h)
    }
    pub(crate) fn kill_light(&self, uid: i32, slot: i32) -> i32 {
        let s = self.owner.context.lights.lock().unwrap();
        if !s
            .handles
            .get(&(uid, slot))
            .is_some_and(|w| Weak::ptr_eq(w, &self.owner.weak))
        {
            return 1;
        }
        s.pool.kill(uid, slot, self.owner.parent.config().effect_id)
    }
    pub(crate) fn update_light(
        self: &Arc<Self>,
        uid: i32,
        slot: i32,
        dead: bool,
    ) -> ContextResult<()> {
        let flag = self.light_host_flag()?;
        let mut s = self.owner.context.lights.lock().unwrap();
        if !s
            .handles
            .get(&(uid, slot))
            .is_some_and(|w| Weak::ptr_eq(w, &self.owner.weak))
        {
            return Ok(());
        }
        s.pool
            .update(uid, slot, self.owner.parent.config().effect_id, flag, dead);
        if dead {
            s.handles.remove(&(uid, slot));
        }
        Ok(())
    }
}
pub struct SourceLightLease {
    owner: Arc<SourceOwner>,
    uid: i32,
    slot: i32,
}
impl SourceLightLease {
    pub fn owner(&self) -> &Arc<SourceOwner> {
        &self.owner
    }
    pub fn ids(&self) -> (i32, i32) {
        (self.uid, self.slot)
    }
    pub fn enabled(&self) -> Option<bool> {
        let s = self.owner.context.lights.lock().unwrap();
        if !s
            .handles
            .get(&(self.uid, self.slot))
            .is_some_and(|w| Weak::ptr_eq(w, &self.owner.weak))
        {
            return None;
        }
        s.pool
            .live()
            .find(|&(u, v, _)| u == self.uid && v == self.slot)
            .map(|(_, _, e)| e)
    }
}
fn clip_source(m: [[f32; 4]; 4], min: [f32; 3], max: [f32; 3]) -> ContextResult<bool> {
    let base: [f32; 4] = std::array::from_fn(|j| {
        ((min[1] * m[1][j] + min[0] * m[0][j]) + min[2] * m[2][j]) + m[3][j]
    });
    let delta: [[f32; 4]; 3] =
        std::array::from_fn(|i| std::array::from_fn(|j| (max[i] - min[i]) * m[i][j]));
    let coeffs = [
        [0., 0., 1.],
        [0., 1., 0.],
        [0., 1., 1.],
        [1., 0., 0.],
        [1., 0., 1.],
        [1., 1., 0.],
        [1., 1., 1.],
    ];
    let mut corners = [[0.; 4]; 8];
    corners[0] = base;
    for (i, c) in coeffs.iter().enumerate() {
        corners[i + 1] = std::array::from_fn(|j| {
            ((c[0] * delta[0][j] + base[j]) + c[1] * delta[1][j]) + c[2] * delta[2][j]
        });
    }
    need(
        base.iter()
            .chain(delta.iter().flatten())
            .chain(corners.iter().flatten())
            .all(|v| v.is_finite()),
        "NeedInput: source clip formation overflow/nonfinite unsupported",
    )?;
    if corners.iter().all(|c| c[3] < 0.) {
        return Ok(false);
    }
    let mut mask = 0u32;
    for c in corners {
        let w = f32::from_bits(c[3].to_bits() ^ 0x80000000);
        let planes = [w - c[0], w + c[0], w - c[1], w + c[1], w - c[2], w + c[2]];
        need(
            planes.iter().all(|v| v.is_finite()),
            "NeedInput: source clip planes overflow unsupported",
        )?;
        for (i, v) in planes.iter().enumerate() {
            mask |= (v.to_bits() >> 31) << i;
        }
    }
    Ok(mask == 0x3f)
}

#[cfg(test)]
#[path = "provider_tests.rs"]
mod tests;
