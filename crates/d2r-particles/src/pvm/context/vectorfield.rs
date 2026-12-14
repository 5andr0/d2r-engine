//! Current SceneContext clock and original bound procedural sampler custody.
use super::provider::{SourceContext, SourceStep};
use super::time::SourceUpdate;
use super::*;
use crate::pvm::{
    asset::Object,
    bind::{LayerProgram, Program},
    vm::{Ins, Run, VmError},
};
use std::{
    collections::BTreeMap,
    sync::{Mutex, Weak},
};
mod kernel;
use kernel::Noise;
#[derive(Clone, Copy)]
struct Definition {
    seed: u32,
    variation: f32,
    time_scale: f32,
    time_base: f32,
    interpolator: u32,
    flow: f32,
    divergence: f32,
    octaves: [(f32, f32); 2],
}
struct Sampler {
    definition: Definition,
    source_uid: u32,
    noise: Mutex<Noise>,
}
pub struct SourceVectorFields {
    context: Weak<SourceContext>,
    program: Arc<EffectProgram>,
    samplers: BTreeMap<u32, Sampler>,
}
struct ClockState {
    seconds: f64,
    last: Option<ClockFrame>,
    current: Weak<SourceSceneClockFrame>,
}
pub struct SourceSceneClock {
    context: Weak<SourceContext>,
    initial: f64,
    epoch: u64,
    state: Mutex<ClockState>,
}
pub struct SourceSceneClockFrame {
    clock: Arc<SourceSceneClock>,
    update: Arc<SourceUpdate>,
    seconds: f64,
}
pub(crate) struct SourceVectorStep {
    fields: Arc<SourceVectorFields>,
    clock: Arc<SourceSceneClockFrame>,
}
impl SourceContext {
    pub fn scene_clock_from_app(
        self: &Arc<Self>,
        initial_seconds: f64,
        epoch: u64,
    ) -> ContextResult<Arc<SourceSceneClock>> {
        need(
            initial_seconds.is_finite(),
            "nonfinite APP context clock origin",
        )?;
        let clock = self.scene_clock.get_or_init(|| {
            Arc::new(SourceSceneClock {
                context: Arc::downgrade(self),
                initial: initial_seconds,
                epoch,
                state: Mutex::new(ClockState {
                    seconds: initial_seconds,
                    last: None,
                    current: Weak::new(),
                }),
            })
        });
        need(
            clock.initial.to_bits() == initial_seconds.to_bits() && clock.epoch == epoch,
            "conflicting actual APP context clock origin",
        )?;
        Ok(clock.clone())
    }
    pub fn default_vector_fields(
        self: &Arc<Self>,
        program: Arc<EffectProgram>,
        max_definitions: usize,
    ) -> ContextResult<Arc<SourceVectorFields>> {
        need(max_definitions > 0, "empty source sampler budget")?;
        let key = Arc::as_ptr(&program) as usize;
        let mut sets = self.vector_fields.lock().unwrap();
        if let Some(set) = sets.get(&key) {
            need(
                set.samplers.len() <= max_definitions,
                "source sampler budget below existing definition count",
            )?;
            return Ok(set.clone());
        }
        let mut samplers = BTreeMap::new();
        for layer in &program.layers {
            let cache = program
                .model
                .objects
                .iter()
                .find(|o| o.kind == "CLayerCompileCache" && o.uid_is(&layer.source_uid))
                .ok_or_else(|| ContextError("source sampler layer cache absent".into()))?;
            for uid in cache.links("Samplers") {
                let binding = program
                    .model
                    .object(uid)
                    .ok_or_else(|| ContextError("source sampler binding link absent".into()))?;
                need(
                    binding.kind == "CLayerCompileCacheSampler",
                    "source sampler binding kind",
                )?;
                let data_uid = binding
                    .link("Sampler")
                    .ok_or_else(|| ContextError("source sampler Data link absent".into()))?;
                let data = program
                    .model
                    .object(data_uid)
                    .ok_or_else(|| ContextError("source sampler Data absent".into()))?;
                if data.kind != "CParticleNodeSamplerData_Turbulence" {
                    continue;
                }
                need(
                    binding.int("SamplerType") == Some(9),
                    "source vector-field binding type9 required",
                )?;
                let definition = definition(data)?;
                if !samplers.contains_key(&uid) {
                    need(
                        samplers.len() < max_definitions,
                        "source vector-field definition budget",
                    )?;
                    samplers.insert(
                        uid,
                        Sampler {
                            definition,
                            source_uid: data_uid,
                            noise: Mutex::new(Noise::new(&definition)),
                        },
                    );
                }
            }
        }
        need(
            !samplers.is_empty(),
            "source vector-field set has no actual definitions",
        )?;
        let set = Arc::new(SourceVectorFields {
            context: Arc::downgrade(self),
            program,
            samplers,
        });
        sets.insert(key, set.clone());
        Ok(set)
    }
}
impl SourceSceneClock {
    pub fn publish(
        self: &Arc<Self>,
        update: Arc<SourceUpdate>,
    ) -> ContextResult<Arc<SourceSceneClockFrame>> {
        let context = self
            .context
            .upgrade()
            .ok_or_else(|| ContextError("source scene clock context expired".into()))?;
        need(
            update.same_context(&context),
            "foreign source scene clock update",
        )?;
        let mut state = self.state.lock().unwrap();
        let actual = update.clock();
        if let Some(current) = state.current.upgrade() {
            if Arc::ptr_eq(&current.update, &update) {
                return Ok(current);
            }
        }
        if let Some(last) = state.last {
            need(
                actual.sequence > last.sequence && actual.previous_seconds == last.current_seconds,
                "source scene clock update stale/discontinuous",
            )?;
        }
        let seconds = state.seconds + f64::from(update.interval());
        need(
            seconds.is_finite(),
            "source SceneContext double clock overflow",
        )?;
        let frame = Arc::new(SourceSceneClockFrame {
            clock: self.clone(),
            update,
            seconds,
        });
        state.seconds = seconds;
        state.last = Some(actual);
        state.current = Arc::downgrade(&frame);
        Ok(frame)
    }
}
impl SourceStep {
    pub fn publish_vector_fields(
        self: &Arc<Self>,
        fields: Arc<SourceVectorFields>,
        clock: Arc<SourceSceneClockFrame>,
    ) -> ContextResult<()> {
        self.validate()?;
        need(
            fields
                .context
                .upgrade()
                .is_some_and(|c| Arc::ptr_eq(&c, self.owner().context()))
                && clock
                    .clock
                    .context
                    .upgrade()
                    .is_some_and(|c| Arc::ptr_eq(&c, self.owner().context())),
            "foreign source sampler/clock context",
        )?;
        need(
            Arc::ptr_eq(&fields.program, self.owner().parent().program())
                && clock.update.clock() == self.transform().frame().clock(),
            "foreign source sampler program/frame",
        )?;
        self.owner().context().coordinates()?;
        self.vector_step
            .set(Arc::new(SourceVectorStep { fields, clock }))
            .map_err(|_| ContextError("source vector-field step already published".into()))
    }
    pub(crate) fn vector_field(
        self: &Arc<Self>,
        r: &Run,
        ins: &Ins,
        position: [f32; 3],
        explicit_time: Option<f32>,
    ) -> ContextResult<[f32; 3]> {
        self.validate()?;
        let current = self.vector_step.get().ok_or_else(|| {
            ContextError(
                "NeedInput: actual source sampler/context-clock publication absent".into(),
            )
        })?;
        need(
            position.iter().all(|v| v.is_finite()) && explicit_time.is_none_or(f32::is_finite),
            "source vector-field finite operand domain",
        )?;
        let context = r
            .context
            .ok_or_else(|| ContextError("source sampler frame absent".into()))?;
        need(
            std::ptr::eq(context, self.transform().as_ref()),
            "foreign source sampler invocation transform",
        )?;
        let phase = context
            .phase()
            .ok_or_else(|| ContextError("source sampler actual phase absent".into()))?;
        phase.require_call(r.layer, r.prog)?;
        need(
            Arc::ptr_eq(phase.update(), &current.clock.update),
            "stale/foreign source sampler actual update",
        )?;
        let clock_state = current.clock.clock.state.lock().unwrap();
        need(
            clock_state
                .current
                .upgrade()
                .is_some_and(|c| Arc::ptr_eq(&c, &current.clock)),
            "source sampler clock publication retired",
        )?;
        let binding = resolve(&current.fields.program, r.layer, r.prog, ins)?;
        let sampler = current.fields.samplers.get(&binding.uid).ok_or_else(|| {
            ContextError("source sampler not constructed in actual default-instance set".into())
        })?;
        need(
            binding.link("Sampler") == Some(sampler.source_uid),
            "source procedural definition association changed",
        )?;
        let phase = (current.clock.seconds as f32) * sampler.definition.time_scale
            + sampler.definition.time_base;
        need(phase.is_finite(), "source sampler phase overflow")?;
        let mut cache = sampler.noise.lock().unwrap();
        cache.animate(phase)?;
        cache.velocity(&sampler.definition, position)
    }
}

pub(crate) fn sampler_has_time(ins: &Ins, symbol: &str) -> Option<bool> {
    match (symbol, ins.o[3], ins.extra.len()) {
        ("samplerVectorField:sample_float3_float_SceneCtx", 3, 6) => Some(true),
        ("samplerVectorField:sample_float3_SceneCtx", 2, 4) => Some(false),
        _ => None,
    }
}

fn resolve<'a>(
    program: &'a EffectProgram,
    layer: &LayerProgram,
    scope: &Program,
    ins: &Ins,
) -> ContextResult<&'a Object> {
    need(
        program
            .layers
            .get(layer.id as usize)
            .is_some_and(|l| std::ptr::eq(l, layer))
            && layer.scopes().iter().any(|p| std::ptr::eq(*p, scope))
            && scope.instructions.iter().any(|i| std::ptr::eq(i, ins)),
        "foreign vector-field instruction owner",
    )?;
    need(
        scope
            .functions
            .get(ins.o[2] as usize)
            .is_some_and(|f| sampler_has_time(ins, &f.symbol).is_some()),
        "uncharacterized source vector-field overload/signature",
    )?;
    let mut externals = scope
        .externals
        .iter()
        .filter(|b| u32::from(b.slot) == ins.o[1]);
    let external = externals
        .next()
        .ok_or_else(|| ContextError("source sampler actual receiver binding absent".into()))?;
    need(
        externals.next().is_none() && !external.name.is_empty(),
        "ambiguous source sampler receiver",
    )?;
    let cache = program
        .model
        .objects
        .iter()
        .find(|o| o.kind == "CLayerCompileCache" && o.uid_is(&layer.source_uid))
        .ok_or_else(|| ContextError("source sampler selected cache absent".into()))?;
    let mut found = cache
        .links("Samplers")
        .into_iter()
        .filter_map(|uid| program.model.object(uid))
        .filter(|o| {
            o.kind == "CLayerCompileCacheSampler" && o.string("SamplerName") == external.name
        });
    let binding = found
        .next()
        .ok_or_else(|| ContextError("source sampler selected original object absent".into()))?;
    need(
        found.next().is_none(),
        "ambiguous source sampler name association",
    )?;
    Ok(binding)
}
fn number(data: &Object, name: &str, default: f32) -> ContextResult<f32> {
    let Some(field) = data.field(name) else {
        return Ok(default);
    };
    need(
        field.kind == "float" && field.bytes.len() == 4,
        format!("source vector-field {name} type/width"),
    )?;
    let v = f32::from_le_bytes(field.bytes[..4].try_into().unwrap());
    need(
        v.is_finite(),
        format!("source vector-field {name} nonfinite"),
    )?;
    Ok(v)
}
fn integer(data: &Object, name: &str, default: u32) -> ContextResult<u32> {
    let Some(field) = data.field(name) else {
        return Ok(default);
    };
    need(
        matches!(field.kind, "int" | "uint") && field.bytes.len() == 4,
        format!("source vector-field {name} type/width"),
    )?;
    Ok(u32::from_le_bytes(field.bytes[..4].try_into().unwrap()))
}
fn definition(data: &Object) -> ContextResult<Definition> {
    need(
        integer(data, "DataSource", 0)? == 0,
        "source external vector-field resource not characterized",
    )?;
    need(
        integer(data, "Octaves", 2)? == 2,
        "source vector-field supported two-octave domain",
    )?;
    if let Some(f) = data.field("FastFakeFlow") {
        need(
            f.kind == "bool" && f.bytes.as_slice() == [0],
            "source FastFakeFlow branch unsupported",
        )?;
    }
    let global = number(data, "GlobalScale", 1.)?;
    let strength = number(data, "Strength", 0.1)?;
    let mut wavelength = global * number(data, "Wavelength", 0.5)?;
    need(
        wavelength.is_finite() && wavelength > 0.,
        "source vector-field wavelength domain",
    )?;
    let lambda = number(data, "Lacunarity", 0.5)?.max(crate::pvm::libm::powf(
        f32::from_bits(0x33d6bf95) / wavelength,
        0.5,
    ));
    let gain = number(data, "GainMultiplier", 1.)? * number(data, "Gain", 0.5)?;
    let mut amplitude = global * strength;
    let mut octaves = [(0., 0.); 2];
    need(
        lambda.is_finite() && lambda > 0. && lambda != 1. && gain.is_finite() && gain != 0.,
        "source vector-field selected ordinary two-pair domain",
    )?;
    for pair in &mut octaves {
        *pair = (1. / wavelength, amplitude);
        wavelength *= lambda;
        amplitude *= gain;
    }
    need(
        octaves.iter().all(|(f, a)| f.is_finite() && a.is_finite()),
        "source vector-field octave overflow",
    )?;
    let interpolator = integer(data, "Interpolator", 1)?;
    let flow = number(data, "FlowFactor", 1.)?;
    let divergence = number(data, "DivergenceFactor", 0.)?;
    need(
        (interpolator == 1 && flow == 1. || interpolator == 2 && flow == 1.5) && divergence == 0.,
        "source vector-field selected kernel/flow branch unsupported",
    )?;
    let variation = number(data, "TimeRandomVariation", 0.5)?;
    need(
        variation == 0.5 || variation == 1.,
        "source vector-field selected variation profile unsupported",
    )?;
    Ok(Definition {
        seed: integer(data, "InitialSeed", 0x4269cafe)?,
        variation,
        time_scale: number(data, "TimeScale", 0.)?,
        time_base: number(data, "TimeBase", 0.)?,
        interpolator,
        flow,
        divergence,
        octaves,
    })
}
#[cfg(test)]
#[path = "vectorfield_tests.rs"]
mod tests;
