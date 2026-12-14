//! Borrowed actual-runtime output and lockstep application scheduling.
//! Phase/time values are supplied by the owned source publishers, never inferred here.
use super::*;
use crate::pvm::context::{ClockFrame, SourceTransformContext};
use crate::pvm::context::provider::{SourceCameraFrame, SourceOwner, SourceStep};
use crate::pvm::context::time::{SourceStepPublication, SourceUpdateSample};

/// Borrow while holding the caller's runtime mutex. This is not a detached
/// current-frame certificate: releasing the borrow permits further simulation.
pub struct CommittedSourceSnapshot<'a> {
    runtime: &'a EffectInstance,
    step: &'a Arc<SourceStep>,
    transform: &'a Arc<SourceTransformContext>,
}
impl CommittedSourceSnapshot<'_> {
    pub fn program(&self) -> &Arc<EffectProgram> { &self.runtime.program }
    pub fn config(&self) -> &InstanceConfig { &self.runtime.cfg }
    pub fn pools(&self) -> &[Pool] { &self.runtime.pools }
    pub fn spawned_totals(&self) -> &[u64] { &self.runtime.spawned_totals }
    pub fn source_step(&self) -> &Arc<SourceStep> { self.step }
    pub fn transform(&self) -> &Arc<SourceTransformContext> { self.transform }
}

fn require(ok: bool, message: &str) -> Result<(), RuntimeError> {
    if ok { Ok(()) } else { Err(RuntimeError(message.into())) }
}
impl EffectInstance {
    pub fn committed_source_snapshot_for(&self, expected: &Arc<SourceStep>) -> Result<CommittedSourceSnapshot<'_>, RuntimeError> {
        let snapshot = self.committed_source_snapshot()?;
        require(Arc::ptr_eq(snapshot.source_step(), expected), "foreign expected committed source step")?;
        Ok(snapshot)
    }
    pub fn committed_source_snapshot(&self) -> Result<CommittedSourceSnapshot<'_>, RuntimeError> {
        require(!self.pending && self.initialized, "source runtime has no completed host frame")?;
        let actual = self.actual.as_ref().ok_or_else(|| RuntimeError("actual source runtime absent".into()))?;
        require(!actual.poisoned, "source runtime poisoned; output unavailable")?;
        let committed = actual.committed.as_ref().ok_or_else(|| RuntimeError("actual source runtime not committed".into()))?;
        let step = self.source.as_ref().ok_or_else(|| RuntimeError("actual source provider absent".into()))?;
        require(Arc::ptr_eq(committed, &actual.context) && Arc::ptr_eq(committed, step.transform()), "source output differs from committed transform")?;
        require(Arc::ptr_eq(&self.program, actual.parent.program()) && same_config(&self.cfg, actual.parent.config())
            && Arc::ptr_eq(step.owner().parent(), &actual.parent), "source output program/config/owner changed")?;
        step.validate().map_err(|e| RuntimeError(e.0))?;
        Ok(CommittedSourceSnapshot { runtime: self, step, transform: committed })
    }
}

// On failure or unwind retain partial source effects, but make every borrowed
// cohort member permanently unusable. No frame counter or snapshot certifies a
// partially executed host frame, including members which finished step k first.
struct Pending<'a, 'b> {
    instances: &'a mut [&'b mut EffectInstance],
    success: bool,
}
impl Drop for Pending<'_, '_> {
    fn drop(&mut self) {
        for instance in self.instances.iter_mut() {
            instance.pending = false;
            if !self.success {
                if let Some(actual) = &mut instance.actual { actual.poisoned = true; }
            }
        }
    }
}

fn count(instance: &EffectInstance, dt: f32) -> Result<usize, RuntimeError> {
    count_values(instance.max_tick_delta, instance.max_tick_count, dt)
}
/// Plan actual first-step input publications before constructing an instance.
pub fn source_substep_count(program: &EffectProgram, dt: f32) -> Result<usize, RuntimeError> {
    let delta = program.max_tick_delta.map_err(|_| RuntimeError("nonuniform source cohort delta".into()))?.unwrap_or(1.);
    let count = program.max_tick_count.map_err(|_| RuntimeError("nonuniform source cohort count".into()))?.map(|n| n as i32).unwrap_or(1);
    count_values(delta, count, dt)
}
fn count_values(max_tick_delta: f32, max_tick_count: i32, dt: f32) -> Result<usize, RuntimeError> {
    require(dt.is_finite() && dt > 0., "invalid source cohort delta")?;
    require(max_tick_delta >= -1. && max_tick_count >= -1, "nonuniform source cohort substeps")?;
    // SAME existing runtime/SourceSubstepBatch arithmetic and f32 ordering.
    let n = if max_tick_count <= 1 { max_tick_count } else {
        let x = (dt / max_tick_delta.max(1e-12)).clamp(0., 1_073_741_824.);
        (-(crate::pvm::libm::lrint(-0.5 - 2. * x) >> 1)).clamp(1, max_tick_count)
    };
    require(n > 0, "source cohort has no supported substeps")?;
    Ok(n as usize)
}

fn camera(sample: &SourceUpdateSample) -> Result<&Arc<SourceCameraFrame>, RuntimeError> {
    match &sample.provider {
        SourceStepPublication::Existing(step) => Ok(step.camera()),
        SourceStepPublication::AdvancePublished { camera, .. } => Ok(camera),
        SourceStepPublication::Advance { .. } => Err(RuntimeError("cohort requires one shared published camera per substep".into())),
    }
}

fn validate_sample(instance: &EffectInstance, owner: &Arc<SourceOwner>, sample: &SourceUpdateSample,
    host: ClockFrame, k: usize, n: usize, step: f32) -> Result<(), RuntimeError> {
    let actual = instance.actual.as_ref().ok_or_else(|| RuntimeError("actual cohort runtime absent".into()))?;
    require(!actual.poisoned && instance.pending, "source cohort member poisoned or no longer pending")?;
    require(Arc::ptr_eq(&instance.program, owner.parent().program()) && same_config(&instance.cfg, owner.parent().config())
        && Arc::ptr_eq(&actual.parent, owner.parent())
        && instance.source.as_ref().is_some_and(|s| Arc::ptr_eq(s.owner(), owner)), "foreign source cohort owner/program/config")?;
    let frame = sample.transform.frame();
    frame.require_parent(owner.parent()).map_err(|e| RuntimeError(e.0))?;
    require(sample.update.clock() == frame.clock() && frame.clock().delta_seconds.to_bits() == step.to_bits(), "source cohort sample update/step clock differs")?;
    let phase = sample.transform.phase().ok_or_else(|| RuntimeError("NeedInput: actual source phase publication required".into()))?;
    phase.require_owner(owner).map_err(|e| RuntimeError(e.0))?;
    require(Arc::ptr_eq(phase.update(), &sample.update), "foreign source cohort phase update")?;
    if let Some(old) = &actual.committed {
        require(frame.clock().sequence > old.frame().clock().sequence
            && frame.clock().previous_seconds == old.frame().clock().current_seconds
            && frame.owner().map(|o| o.previous) == old.frame().owner().map(|o| o.current), "source cohort sample does not continue committed pose/clock")?;
    }
    if k == 0 { require(frame.clock().previous_seconds == host.previous_seconds, "source cohort start differs from host frame")?; }
    if k + 1 == n { require(frame.clock().current_seconds == host.current_seconds, "source cohort end differs from host frame")?; }
    Ok(())
}

/// Publish actual samples once per step, then advance every member before the
/// next publication. The callback may use the real pools for source publishers;
/// it must supply SAME update/camera owners, actual poses and phase publications.
/// Mixed substep counts are refused, not resampled or clamped. All four original
/// skull programs have the same tick policy; their Generate/phase providers are
/// separate requirements, not supplied by this application scheduling helper.
pub fn tick_source_cohort<F>(
    instances: &mut [&mut EffectInstance], host: ClockFrame, mut publish: F,
) -> Result<(), RuntimeError>
where F: FnMut(usize, f32, &mut [&mut EffectInstance]) -> Result<Vec<SourceUpdateSample>, RuntimeError> {
    require(!instances.is_empty(), "empty source cohort")?;
    require(host.delta_seconds.is_finite() && host.delta_seconds > 0. && host.previous_seconds.is_finite()
        && host.current_seconds.is_finite() && host.previous_seconds < host.current_seconds, "invalid source cohort host clock")?;
    let n = count(instances[0], host.delta_seconds)?;
    let step = host.delta_seconds * (1.0 / n as f32);
    let mut owners = Vec::with_capacity(instances.len());
    for instance in instances.iter() {
        let actual = instance.actual.as_ref().ok_or_else(|| RuntimeError("actual source cohort context absent".into()))?;
        require(!instance.pending && !actual.poisoned, "source cohort member pending/poisoned")?;
        let owner = instance.source.as_ref().ok_or_else(|| RuntimeError("actual source cohort owner absent".into()))?.owner().clone();
        owner.require_live().map_err(|e| RuntimeError(e.0))?;
        require(Arc::ptr_eq(&actual.parent, owner.parent()) && Arc::ptr_eq(&instance.program, owner.parent().program())
            && same_config(&instance.cfg, owner.parent().config()), "foreign source cohort owner/program/config")?;
        require(count(instance, host.delta_seconds)? == n, "NeedInput: mixed source cohort substep counts require separate scheduling")?;
        require(!owners.iter().any(|old| Arc::ptr_eq(old, &owner)), "duplicate source cohort owner")?;
        if let Some(first) = owners.first() {
            require(Arc::ptr_eq(first.context(), owner.context()), "foreign source cohort shared context")?;
        }
        if let Some(old) = instance.last_host {
            require(host.sequence > old.sequence && host.previous_seconds == old.current_seconds, "stale source cohort host clock")?;
        }
        require(instance.frame < u64::MAX, "source cohort host frame counter exhausted")?;
        owners.push(owner);
    }
    for instance in instances.iter_mut() { instance.pending = true; }
    let mut pending = Pending { instances, success: false };
    for k in 0..n {
        let samples = publish(k, step, pending.instances)?;
        require(samples.len() == owners.len(), "NeedInput: one actual source sample per cohort owner required")?;
        let shared_camera = camera(&samples[0])?;
        for (i, sample) in samples.iter().enumerate() {
            require(Arc::ptr_eq(&sample.update, &samples[0].update) && Arc::ptr_eq(camera(sample)?, shared_camera), "split source cohort update/camera publication")?;
            validate_sample(pending.instances[i], &owners[i], sample, host, k, n, step)?;
        }
        for (i, sample) in samples.iter().enumerate() {
            let source = match &sample.provider {
                SourceStepPublication::Existing(old) => {
                    require(Arc::ptr_eq(old.owner(), &owners[i]), "foreign existing cohort source step")?;
                    old.rephase(sample.transform.clone()).map_err(|e| RuntimeError(e.0))?
                }
                SourceStepPublication::AdvancePublished { camera, bounds, actions } =>
                    owners[i].begin_step(sample.transform.clone(), camera.clone(), *bounds, *actions).map_err(|e| RuntimeError(e.0))?,
                SourceStepPublication::Advance { .. } => unreachable!(),
            };
            let instance = &mut pending.instances[i];
            instance.set_source_provider(source.clone())?;
            source.claim(&sample.transform).map_err(|e| RuntimeError(e.0))?;
            if crate::pvm::funcs::requires_point_context(&instance.program) {
                sample.transform.validate_point_inputs().map_err(|e| RuntimeError(e.0))?;
            }
            instance.host_attribute("effect.dt", step.to_bits(), 31)?;
            if let Some(v) = instance.cfg.object_state { instance.host_attribute("__a_ObjectState", v as u32, 25)?; }
            if let Some(v) = instance.cfg.color_variant { instance.host_attribute("__a_ColorVariantIndex", v as u32, 25)?; }
            instance.tick(step, sample.transform.inputs().times.effect_age)?;
            instance.effect_age = sample.transform.inputs().times.effect_age + step;
            instance.actual.as_mut().unwrap().committed = Some(instance.context().unwrap().clone());
        }
    }
    for instance in pending.instances.iter_mut() {
        instance.frame += 1;
        instance.last_host = Some(host);
    }
    pending.success = true;
    Ok(())
}
