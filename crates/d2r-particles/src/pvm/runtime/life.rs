//! Lifecycle updates for occupied particle rows in Rust VM storage.
//! No public prefix, finished phase or completed-duration provider.
use super::*;
use crate::pvm::context::{ContextError, lifecycle::*, time::SourceScope};
use std::collections::BTreeSet;
use std::sync::Mutex;
#[path = "metadata.rs"]
mod metadata;
use metadata::{Rule, SourceMetadata};
#[path = "serial_endpoint.rs"]
mod serial_endpoint;
use serial_endpoint::{SerialEndpoint, TIME_VARYING_GROUP};

#[derive(Clone, Copy, Debug)]
pub struct SourceRuntimeLimits {
    pub rows_per_layer: usize,
    pub fields_per_layer: usize,
    pub dependency_jobs: usize,
}
/// Owned APP work. Completion is recorded only after this job actually runs.
pub struct SourceDependencyWork {
    mask: u32,
    // Shared render reads cannot access the callback. Mutable lifecycle work
    // consumes it before execution and leaves the borrowed instance Sync.
    job: Mutex<Option<Box<dyn FnOnce() -> Result<(), RuntimeError> + Send>>>,
}
impl SourceDependencyWork {
    pub fn new(
        mask: u32,
        job: impl FnOnce() -> Result<(), RuntimeError> + Send + 'static,
    ) -> Result<Self, RuntimeError> {
        check(mask != 0, "empty dependency job mask")?;
        Ok(Self {
            mask,
            job: Mutex::new(Some(Box::new(job))),
        })
    }
}
pub struct SourceSchedule {
    pub storage_quality: f32,
    pub context_quality: f32,
    pub quality_table: Option<Arc<[[u32; 3]]>>,
    pub cadence: u32,
    pub block_index: u32,
    pub task_dependencies: u32,
    pub context_dependencies: u32,
    pub work: Vec<SourceDependencyWork>,
}
struct Step {
    frame: Arc<SourceCacheFrame>,
    schedule: SourceSchedule,
    serial_endpoint: Option<SerialEndpoint>,
}
#[derive(Clone)]
struct Definition {
    feature: u32,
    evaluator: u32,
    endpoint: bool,
    waiting: u32,
    backends: BTreeSet<u32>,
    inv: InvLife,
    metadata: Vec<SourceMetadata>,
}
#[derive(Clone, Copy)]
enum InvLife {
    Slot(usize, bool),
    Constant(f32),
}
pub(super) struct LifecycleRuntime {
    owner: Arc<SourceEffectOwner>,
    limits: SourceRuntimeLimits,
    definitions: Vec<Definition>,
    wrappers: Vec<Arc<SourceWrapper>>,
    rows: Vec<Vec<Arc<SourceEffectOwner>>>,
    pub(super) killed: Vec<Vec<bool>>,
    step: Option<Step>,
    failed_work: Option<SourceWork>,
}
impl Drop for LifecycleRuntime {
    fn drop(&mut self) {
        // These are actual retained row references, including poisoned tails.
        for rows in &self.rows {
            for owner in rows {
                let _ = owner.release_rows(1);
            }
        }
    }
}
fn check(ok: bool, message: impl Into<String>) -> Result<(), RuntimeError> {
    if ok {
        Ok(())
    } else {
        Err(RuntimeError(message.into()))
    }
}
fn ctx(e: ContextError) -> RuntimeError {
    RuntimeError(e.0)
}
fn uint(o: &crate::pvm::asset::Object, name: &str) -> Result<u32, RuntimeError> {
    let f = o.field(name).ok_or_else(|| {
        RuntimeError(format!(
            "NeedInput: source {} {name} omitted; native definition default not characterized",
            o.uid_string()
        ))
    })?;
    check(
        f.bytes.len() == 4,
        format!("source {} {name} width", o.uid_string()),
    )?;
    Ok(u32::from_le_bytes(f.bytes[..4].try_into().unwrap()))
}
fn definition(
    program: &Arc<EffectProgram>,
    lp: &LayerProgram,
    limit: usize,
) -> Result<Definition, RuntimeError> {
    let mut found = program
        .model
        .objects
        .iter()
        .filter(|o| o.uid_is(&lp.source_uid) && o.kind == "CLayerCompileCache");
    let cache = found.next().ok_or_else(|| {
        RuntimeError(format!(
            "source layer {} cache {} missing",
            lp.id, lp.source_uid
        ))
    })?;
    check(found.next().is_none(), "ambiguous source cache")?;
    let feature = uint(cache, "FeatureFlags")?;
    let evaluator = uint(cache, "ActiveEvaluatorMask")?;
    let e8 = SourceMetadata::read(program, cache, Rule::EvolveOnDeath)?;
    let waiting = SourceMetadata::read(program, cache, Rule::Waiting)?;
    let endpoint = e8.value() != 0;
    let waiting_value = waiting.value();
    let mut metadata = vec![e8, waiting];
    let fields = cache.links("Fields");
    check(
        !fields.is_empty() && fields.len() <= limit,
        "source complete field inventory budget/missing",
    )?;
    let mut ids = BTreeSet::new();
    let mut inv = None;
    let mut life = false;
    for (index, uid) in fields.iter().enumerate() {
        let f = program
            .model
            .object(*uid)
            .ok_or_else(|| RuntimeError("source storage field link missing".into()))?;
        check(
            f.kind == "CLayerCompileCacheField",
            "source storage field kind",
        )?;
        let id = uint(f, "FieldNameID")?;
        let width = uint(f, "FieldStorageSize")?;
        check(ids.insert(id), format!("duplicate source field {id:08x}"))?;
        check(
            [1, 2, 3, 4, 6, 8, 12, 16].contains(&width),
            format!("unsupported complete source field {id:08x} width {width}"),
        )?;
        if id == 0x80000000 {
            check(
                width == 4 && uint(f, "FieldType")? == 31,
                "source lifeRatio field type/width",
            )?;
            life = true;
        }
        if id == 0x80000001 {
            check(
                width == 4 && uint(f, "FieldType")? == 31,
                "source invLife field type/width",
            )?;
            let source_constant=crate::pvm::bind::stored_constant(&program.model,cache,index)
                .map_err(|e|RuntimeError(e.0))?;
            let source_positive_infinity=source_constant.is_some_and(|bits|bits[0]==f32::INFINITY.to_bits());
            inv = if let Some(slot) = lp.inv_life_slot {
                check(
                    (slot as usize) < lp.external_count,
                    "source invLife external backing",
                )?;
                Some(InvLife::Slot(slot as usize,source_positive_infinity))
            } else {
                let bits=crate::pvm::bind::stored_constant(&program.model,cache,index).map_err(|e|RuntimeError(e.0))?
                    .ok_or_else(||RuntimeError(format!("NeedInput: source {} field self.invLife has no bound current storage or constant producer",lp.source_uid)))?;
                let value = f32::from_bits(bits[0]);
                check(
                    value.is_finite() || value == f32::INFINITY,
                    "source invLife constant finite or characterized positive infinity domain",
                )?;
                Some(InvLife::Constant(value))
            };
        }
    }
    check(life, "source registered lifeRatio field absent")?;
    let inv = inv.ok_or_else(|| RuntimeError("source registered invLife field absent".into()))?;
    let mut backends = BTreeSet::new();
    for uid in cache.links("BlobCache_Backends") {
        let b = program
            .model
            .object(uid)
            .ok_or_else(|| RuntimeError("source backend link missing".into()))?;
        check(b.kind == "CCompilerBlobCache", "source backend kind")?;
        let identifier = SourceMetadata::read(program, b, Rule::BackendIdentifier)?;
        check(
            backends.insert(identifier.value()),
            "duplicate source backend identifier",
        )?;
        metadata.push(identifier);
    }
    Ok(Definition {
        feature,
        evaluator,
        endpoint,
        waiting: waiting_value,
        backends,
        inv,
        metadata,
    })
}
fn quality(s: &SourceSchedule) -> u32 {
    let sum = s.storage_quality + s.context_quality;
    let q = sum.max(0.).min(1.);
    let exponents = if let Some(table) = &s.quality_table {
        if table.is_empty() {
            [0, 1, 2]
        } else {
            let i = ((table.len() as f32 * q) as usize).min(table.len() - 1);
            table[i]
        }
    } else {
        [0, 1, 2]
    };
    let cadence = s.cadence.wrapping_add(s.block_index);
    for k in (0..3).rev() {
        let step = 1u32 << (exponents[k] & 31);
        if cadence & (step - 1) == 0 {
            return 3 - k as u32;
        }
    }
    4
}
fn selected<'a>(
    lp: &'a LayerProgram,
    d: &Definition,
    s: &SourceSchedule,
    strided: bool,
) -> Result<Option<(&'a Program, SourceScope)>, RuntimeError> {
    if d.evaluator & 32 == 0 {
        return Ok(None);
    }
    let id = if strided {
        d.backends.contains(&5).then_some(5)
    } else {
        (quality(s)..=4).find(|id| d.backends.contains(id))
    };
    let Some(id) = id else { return Ok(None) };
    let (p, scope) = match id {
        3 => (&lp.physics, SourceScope::Physics),
        4 => (&lp.time_fixed, SourceScope::TimeFixed),
        5 => (&lp.time_varying, SourceScope::TimeVarying),
        _ => {
            return Err(RuntimeError(format!(
                "NeedInput: selected actual CPU backend {id} is not bound by existing Rust program"
            )));
        }
    };
    check(
        p.has_code,
        format!(
            "actual backend {id} missing bound code for {}",
            lp.source_uid
        ),
    )?;
    Ok(Some((p, scope)))
}
impl EffectInstance {
    pub(super) fn begin_lifecycle_work(&mut self) -> Result<(), RuntimeError> {
        let frame = self.lifecycle_frame()?;
        let life = self.lifecycle.as_ref().unwrap();
        for definition in &life.definitions {
            for metadata in &definition.metadata { metadata.require(&self.program)?; }
        }
        check(
            life.failed_work.is_none(),
            "unsettled source lifecycle work; no retry",
        )?;
        if let Some(serial) = life.step.as_ref().and_then(|step| step.serial_endpoint.as_ref()) {
            serial.require(
                self.source.as_ref().ok_or_else(|| RuntimeError("missing current serial endpoint step".into()))?,
                &frame,
            )?;
        }
        let work = frame.work(&life.owner).map_err(ctx)?;
        self.lifecycle.as_mut().unwrap().failed_work = Some(work);
        Ok(())
    }
    pub(super) fn finish_lifecycle_work(&mut self) {
        self.lifecycle.as_mut().unwrap().failed_work = None;
    }
    pub fn enable_source_lifecycle(
        &mut self,
        owner: Arc<SourceEffectOwner>,
        limits: SourceRuntimeLimits,
    ) -> Result<(), RuntimeError> {
        check(
            !self.initialized
                && self.frame == 0
                && !self.pending
                && self.lifecycle.is_none()
                && self.scope_plan.is_none(),
            "source lifecycle must be bound before first initialization and without a competing scope plan",
        )?;
        let source = self
            .source
            .as_ref()
            .ok_or_else(|| RuntimeError("source lifecycle provider absent".into()))?;
        owner.owner().require_live().map_err(ctx)?;
        check(
            Arc::ptr_eq(source.owner(), owner.owner())
                && Arc::ptr_eq(&self.program, owner.owner().parent().program())
                && same_config(&self.cfg, owner.owner().parent().config()),
            "foreign lifecycle owner/program/config",
        )?;
        check(
            matches!(self.cfg.seed, SeedPolicy::Native { .. })
                && self.cfg.slot_rule == SlotRule::Native
                && !self.cfg.allow_reference_stubs,
            "source lifecycle requires actual seed/slot policy without reference stubs",
        )?;
        check(
            limits.rows_per_layer > 0
                && limits.rows_per_layer <= i32::MAX as usize
                && limits.fields_per_layer > 0
                && limits.dependency_jobs > 0,
            "invalid source lifecycle limits",
        )?;
        let definitions = self
            .program
            .layers
            .iter()
            .map(|lp| definition(&self.program, lp, limits.fields_per_layer))
            .collect::<Result<Vec<_>, _>>()?;
        let wrappers = (0..self.program.layers.len())
            .map(|l| owner.cache().wrapper(self.program.clone(), l).map_err(ctx))
            .collect::<Result<Vec<_>, _>>()?;
        let layers = self.program.layers.len();
        self.lifecycle = Some(LifecycleRuntime {
            owner: owner.clone(),
            limits,
            definitions,
            wrappers,
            rows: vec![Vec::new(); layers],
            killed: vec![Vec::new(); layers],
            step: None,
            failed_work: None,
        });
        let result = (|| -> Result<(), RuntimeError> {
            for (i, lp) in self.program.layers.iter().enumerate() {
                let root = lp.renderers.is_empty() && !self.program.is_kick_target(lp.id);
                let n = usize::from(root);
                let ids = self.lifecycle.as_ref().unwrap().wrappers[i]
                    .reserve(n)
                    .map_err(ctx)?;
                self.pools[i].particles.truncate(n);
                let ec = self.pools[i].ext_count;
                self.pools[i].ext.truncate(n * ec);
                self.payloads[i].resize(n, None);
                if root {
                    self.pools[i].particles[0].self_id = ids.at(0).map_err(ctx)?;
                }
                owner.add_rows(n).map_err(ctx)?;
                let life = self.lifecycle.as_mut().unwrap();
                life.rows[i] = vec![owner.clone(); n];
                life.killed[i] = vec![false; n];
            }
            Ok(())
        })();
        if result.is_err() {
            self.actual.as_mut().unwrap().poisoned = true;
        }
        result
    }
    pub fn set_source_lifecycle_step(
        &mut self,
        frame: Arc<SourceCacheFrame>,
        schedule: SourceSchedule,
    ) -> Result<(), RuntimeError> {
        check(
            !self.actual.as_ref().is_some_and(|a| a.poisoned),
            "source lifecycle pending/poisoned",
        )?;
        let life = self
            .lifecycle
            .as_ref()
            .ok_or_else(|| RuntimeError("source lifecycle not installed".into()))?;
        frame.require(&life.owner).map_err(ctx)?;
        check(
            life.step.as_ref().is_none_or(|old| old.serial_endpoint.as_ref().is_none_or(|serial| serial.can_replace(&old.frame, &frame))),
            "source serial endpoint submission already staged or unsettled",
        )?;
        let context = self
            .context()
            .ok_or_else(|| RuntimeError("source lifecycle context absent".into()))?;
        check(
            frame
                .update()
                .same_context(life.owner.owner().context())
                && frame.update().clock().sequence >= context.frame().clock().sequence,
            "foreign/stale source lifecycle staged update",
        )?;
        check(
            schedule.storage_quality.is_finite()
                && schedule.context_quality.is_finite()
                && (schedule.storage_quality + schedule.context_quality).is_finite(),
            "source quality finite supported domain",
        )?;
        check(
            schedule.work.len() <= life.limits.dependency_jobs,
            "source dependency job budget",
        )?;
        self.lifecycle.as_mut().unwrap().step = Some(Step { frame, schedule, serial_endpoint: None });
        Ok(())
    }
    pub(super) fn lifecycle_frame(&self) -> Result<Arc<SourceCacheFrame>, RuntimeError> {
        let life = self.lifecycle.as_ref().unwrap();
        let step = life
            .step
            .as_ref()
            .ok_or_else(|| RuntimeError("NeedInput: actual source lifecycle step absent".into()))?;
        step.frame.require(&life.owner).map_err(ctx)?;
        check(
            self.context()
                .and_then(|c| c.phase())
                .is_some_and(|p| Arc::ptr_eq(p.update(), step.frame.update())),
            "stale source lifecycle update",
        )?;
        Ok(step.frame.clone())
    }
    pub(super) fn lifecycle_init(
        &mut self,
        lp: &LayerProgram,
        layer: usize,
        lane: usize,
    ) -> Result<(), RuntimeError> {
        let frame = self.lifecycle_frame()?;
        let context = self.context().unwrap().clone();
        let owner = self.lifecycle.as_ref().unwrap().rows[layer][lane].clone();
        let (scale, scalar) = frame
            .gather(
                &[owner],
                self.lifecycle.as_ref().unwrap().definitions[layer].feature & 4 != 0,
            )
            .map_err(ctx)?;
        let phase = if let Some(event) = self.source_payload(layer, lane) {
            frame
                .update()
                .initializer_from_event(self, context.frame().clone(), layer, lane, event)
                .map_err(ctx)?
        } else {
            frame
                .update()
                .lifecycle_phase(
                    self,
                    context.frame().clone(),
                    layer,
                    SourceScope::Init,
                    lane,
                    1,
                    scale.into(),
                    scalar,
                    None,
                )
                .map_err(ctx)?
        };
        phase.require_call(lp, &lp.init).map_err(ctx)?;
        self.install_phase(phase)
    }
    fn inv(&self, layer: usize, lane: usize) -> f32 {
        match self.lifecycle.as_ref().unwrap().definitions[layer].inv {
            InvLife::Slot(s, _) => {
                self.pools[layer].ext[lane * self.pools[layer].ext_count + s].f(0)
            }
            InvLife::Constant(v) => v,
        }
    }
    fn source_infinite_life(&self,layer:usize)->bool {
        match self.lifecycle.as_ref().unwrap().definitions[layer].inv {
            InvLife::Slot(_,source_positive_infinity)=>source_positive_infinity,
            InvLife::Constant(v)=>v==f32::INFINITY,
        }
    }
    fn sync_life(&mut self, lp: &LayerProgram, layer: usize) {
        if let Some(s) = lp.life_ratio_slot {
            let pool = &mut self.pools[layer];
            for (i, p) in pool.particles.iter().enumerate() {
                pool.ext[i * pool.ext_count + s as usize] = Rv::scalar(p.life_ratio);
            }
        }
    }
    fn partition(&mut self, layer: usize, scale: &mut [f32]) -> usize {
        let n = self.pools[layer].particles.len();
        let mut live = n;
        for i in (0..n).rev() {
            if (self.pools[layer].particles[i].life_ratio.to_bits() as i32) >= 0x3f800000 {
                live -= 1;
                if i == live {
                    continue;
                }
                let pool = &mut self.pools[layer];
                pool.particles.swap(i, live);
                for s in 0..pool.ext_count {
                    pool.ext
                        .swap(i * pool.ext_count + s, live * pool.ext_count + s);
                }
                self.payloads[layer].swap(i, live);
                let life = self.lifecycle.as_mut().unwrap();
                life.rows[layer].swap(i, live);
                life.killed[layer].swap(i, live);
                scale.swap(i, live);
            }
        }
        live
    }
    pub(super) fn run_occupied(
        &mut self,
        lp: &LayerProgram,
        layer: usize,
        host: &TickHost,
    ) -> Result<(), RuntimeError> {
        let frame = self.lifecycle_frame()?;
        let work = frame
            .work(&self.lifecycle.as_ref().unwrap().owner)
            .map_err(ctx)?;
        let entered = self.lifecycle.as_ref().unwrap().failed_work.is_none();
        if entered {
            self.lifecycle.as_mut().unwrap().failed_work = Some(work);
        } else {
            drop(work);
        }
        let life = self.lifecycle.as_ref().unwrap();
        let d = life.definitions[layer].clone();
        let n = self.pools[layer].particles.len();
        check(
            n <= life.limits.rows_per_layer
                && life.rows[layer].len() == n
                && life.killed[layer].len() == n
                && self.payloads[layer].len() == n,
            "source complete row/aux custody mismatch",
        )?;
        let pool = &self.pools[layer];
        check(
            n.checked_mul(pool.ext_count) == Some(pool.ext.len()),
            "source complete external backing",
        )?;
        check(
            lp.life_ratio_slot
                .is_none_or(|s| (s as usize) < pool.ext_count),
            "source lifeRatio backing",
        )?;
        let (mut scale, scalar) = frame
            .gather(&life.rows[layer], d.feature & 4 != 0)
            .map_err(ctx)?;
        let delta = frame.update().interval();
        let scalar_branch = scalar || delta == 0.;
        let mut aged = Vec::with_capacity(n);
        for i in 0..n {
            let ratio = pool.particles[i].life_ratio;
            let inv = self.inv(layer, i);
            check(
                ratio.is_finite() && (inv.is_finite() || (inv==f32::INFINITY && self.source_infinite_life(layer))) && scale[i].is_finite(),
                format!("source finite life admission layer{layer} {} row{i}: ratio={:08x} inv={:08x} scale={:08x}",lp.source_uid,ratio.to_bits(),inv.to_bits(),scale[i].to_bits()),
            )?;
            let scaled = if scalar_branch {
                scale[0] * delta
            } else {
                scale[i] * delta
            };
            let value = if scalar_branch && (scaled == 0. || scaled.is_nan()) {
                ratio
            } else {
                let increment = inv * scaled;
                increment + ratio
            };
            check(
                value.is_finite() || (value==f32::INFINITY && inv==f32::INFINITY && scaled>0. && scaled.is_finite() && self.source_infinite_life(layer)),
                format!("source life arithmetic overflow before mutation layer{layer} row{i}"),
            )?;
            aged.push(if frame.death(&life.rows[layer][i]).map_err(ctx)? {
                f32::INFINITY
            } else {
                value
            });
        }
        // Unsupported selected code is refused before any age/partition write.
        let selection = selected(lp, &d, &life.step.as_ref().unwrap().schedule, !scalar)?;
        for (p, value) in self.pools[layer].particles.iter_mut().zip(aged) {
            p.life_ratio = value;
        }
        self.sync_life(lp, layer);
        let live = self.partition(layer, &mut scale);
        if live > 0 {
            if let Some((prog, scope)) = selection {
                let context = self.context().unwrap();
                let phase = frame
                    .update()
                    .lifecycle_phase(
                        self,
                        context.frame().clone(),
                        layer,
                        scope,
                        0,
                        live,
                        Arc::from(&scale[..live]),
                        scalar,
                        None,
                    )
                    .map_err(ctx)?;
                self.install_phase(phase)?;
                self.run_source_span(lp, prog, layer, 0, live, host, true)?;
            }
        }
        let killed = self.lifecycle.as_ref().unwrap().killed[layer]
            .iter()
            .any(|&v| v);
        let schedule = &self
            .lifecycle
            .as_ref()
            .unwrap()
            .step
            .as_ref()
            .unwrap()
            .schedule;
        let covered = (schedule.task_dependencies & d.waiting) == d.waiting
            || (schedule.context_dependencies & d.waiting) == d.waiting;
        let deferred = d.endpoint && (live != n || killed) && !covered;
        let serial = deferred && d.waiting == TIME_VARYING_GROUP
            && self.lifecycle.as_ref().unwrap().step.as_ref().unwrap().serial_endpoint.is_some();
        if deferred {
            if serial {
                self.submit_serial_endpoint(&frame)?;
            } else {
                self.run_dependencies(d.waiting)?;
            }
            // Gather scales from the read bank again in the new EffectID order.
            scale = frame
                .gather(
                    &self.lifecycle.as_ref().unwrap().rows[layer],
                    d.feature & 4 != 0,
                )
                .map_err(ctx)?
                .0;
        }
        self.endpoint(lp, layer, live, &scale, host, &frame)?;
        if killed {
            for (p, k) in self.pools[layer]
                .particles
                .iter_mut()
                .zip(&self.lifecycle.as_ref().unwrap().killed[layer])
            {
                if *k {
                    p.life_ratio = 1.;
                }
            }
            self.sync_life(lp, layer);
            scale.truncate(live);
            let next = self.partition(layer, &mut scale);
            self.endpoint(lp, layer, next, &scale, host, &frame)?;
        }
        if serial {
            self.observe_serial_endpoint(&frame)?;
        }
        if entered {
            self.lifecycle.as_mut().unwrap().failed_work = None;
        }
        Ok(())
    }
    fn run_dependencies(&mut self, waiting: u32) -> Result<(), RuntimeError> {
        let schedule = &mut self
            .lifecycle
            .as_mut()
            .unwrap()
            .step
            .as_mut()
            .unwrap()
            .schedule;
        for item in &mut schedule.work {
            if item.mask & waiting == 0 || item.mask & schedule.task_dependencies == item.mask {
                continue;
            }
            let job = item
                .job
                .get_mut()
                .map_err(|_| RuntimeError("poisoned source dependency job".into()))?
                .take()
                .ok_or_else(|| RuntimeError("consumed failed dependency job; no retry".into()))?;
            job()?;
            schedule.task_dependencies |= item.mask;
            if schedule.task_dependencies & waiting == waiting {
                return Ok(());
            }
        }
        check(
            schedule.task_dependencies & waiting == waiting,
            "NeedInput: actual deferred endpoint dependency work missing",
        )
    }
    fn endpoint(
        &mut self,
        lp: &LayerProgram,
        layer: usize,
        live: usize,
        scale: &[f32],
        host: &TickHost,
        frame: &Arc<SourceCacheFrame>,
    ) -> Result<(), RuntimeError> {
        let n = self.pools[layer].particles.len();
        if n == live {
            return Ok(());
        }
        let life = self.lifecycle.as_ref().unwrap();
        let d = &life.definitions[layer];
        if d.endpoint {
            let selection = selected(lp, d, &life.step.as_ref().unwrap().schedule, true)?;
            let mut residual = Vec::with_capacity(n - live);
            let delta = frame.update().interval();
            for i in live..n {
                let a = self.pools[layer].particles[i].life_ratio;
                let b = self.inv(layer, i);
                let reciprocal = 1.0 / (b * scale[i]);
                let remaining = if reciprocal == 0. || !reciprocal.is_finite() {
                    0.
                } else {
                    let v = (1. - a) * reciprocal + delta;
                    if v > 0. { v } else { 0. }
                };
                let c = delta - remaining;
                let c = if c < 0. { 0. } else { c };
                check(
                    c.is_finite(),
                    "source endpoint residual unsupported overflow",
                )?;
                residual.push(c);
            }
            for p in &mut self.pools[layer].particles[live..] {
                p.life_ratio = 1.;
            }
            self.sync_life(lp, layer);
            if let Some((prog, scope)) = selection {
                let context = self.context().unwrap();
                let phase = frame
                    .update()
                    .lifecycle_phase(
                        self,
                        context.frame().clone(),
                        layer,
                        scope,
                        live,
                        n - live,
                        Arc::from(&scale[live..n]),
                        false,
                        Some(residual.into()),
                    )
                    .map_err(ctx)?;
                self.install_phase(phase)?;
                self.run_source_span(lp, prog, layer, live, n - live, host, true)?;
            }
        }
        // Retire the tail even when endpoint processing is disabled.
        let life = self.lifecycle.as_mut().unwrap();
        for owner in &life.rows[layer][live..] {
            owner.release_rows(1).map_err(ctx)?;
        }
        life.rows[layer].truncate(live);
        life.killed[layer].truncate(live);
        self.payloads[layer].truncate(live);
        let pool = &mut self.pools[layer];
        pool.particles.truncate(live);
        pool.ext.truncate(live * pool.ext_count);
        Ok(())
    }
    pub(super) fn drain_lifecycle(
        &mut self,
        program: &EffectProgram,
        layer: usize,
        host: &TickHost,
    ) -> Result<(), RuntimeError> {
        if self.queues[layer].is_empty() {
            return Ok(());
        }
        let frame = self.lifecycle_frame()?;
        let work = frame
            .work(&self.lifecycle.as_ref().unwrap().owner)
            .map_err(ctx)?;
        let entered = self.lifecycle.as_ref().unwrap().failed_work.is_none();
        if entered {
            self.lifecycle.as_mut().unwrap().failed_work = Some(work);
        } else {
            drop(work);
        }
        let life = self.lifecycle.as_ref().unwrap();
        let count = self.queues[layer].len();
        let old = self.pools[layer].particles.len();
        let ids = life.wrappers[layer].reserve(count).map_err(ctx)?;
        check(
            old.checked_add(count)
                .is_some_and(|n| n <= life.limits.rows_per_layer),
            "source child allocation exceeds actual row budget; issued range retained, events not dropped",
        )?;
        let lp = &program.layers[layer];
        let owner = life.owner.clone();
        let rsm = program
            .child_rsm
            .ok_or_else(|| RuntimeError("source child RandomSeedModifier missing".into()))?;
        for index in 0..count {
            let ev = Arc::new(self.queues[layer].remove(0));
            let slot = self.pools[layer].particles.len();
            self.pools[layer].grow(lp, slot + 1);
            let p = &mut self.pools[layer].particles[slot];
            p.self_id = ids.at(index).map_err(ctx)?;
            p.parent_self_id = ev.parent_self_id;
            p.parent_rng = ev.parent_rng;
            (p.has_int, p.int_width, p.int_payload, p.int_payload_id) =
                (ev.has_int, ev.int_width, ev.int_payload, ev.int_payload_id);
            (p.has_bool, p.bool_width, p.bool_payload, p.bool_payload_id) = (
                ev.has_bool,
                ev.bool_width,
                ev.bool_payload,
                ev.bool_payload_id,
            );
            p.spawn_position_payload_id = if ev.has_position {
                ev.position_payload_id
            } else {
                0
            };
            p.spawn_orientation_payload_id = if ev.has_orientation {
                ev.orientation_payload_id
            } else {
                0
            };
            p.float_slots.clone_from(&ev.float_slots);
            p.time_window_end = ev.lerped_time;
            if ev.has_position {
                p.spawn_translate = ev.position;
            }
            if ev.has_orientation {
                p.spawn_quat = ev.orientation;
            }
            p.init_scene_time = self.scene_time;
            p.rng = Rng(ev.parent_rng.wrapping_add(rsm).wrapping_add(SPAWN_ADDEND));
            owner.add_rows(1).map_err(ctx)?;
            let life = self.lifecycle.as_mut().unwrap();
            life.rows[layer].push(owner.clone());
            life.killed[layer].push(false);
            self.payloads[layer].push(Some(ev));
            self.init_particle(lp, layer, slot, host, true)?;
            self.spawned_totals[layer] += 1;
        }
        if entered {
            self.lifecycle.as_mut().unwrap().failed_work = None;
        }
        Ok(())
    }
}
#[cfg(test)]
#[path = "life_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "cohort_tests.rs"]
mod cohort_tests;
