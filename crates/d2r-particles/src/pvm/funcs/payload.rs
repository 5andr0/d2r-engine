//! Mode 2 orientation payloads bound to `Generated` tasks.
use super::*;
use crate::pvm::{
    asset::Object,
    bind::{EffectProgram, LayerProgram, Program},
    context::{provider::SourceContext, time::SourceEventTime},
};
use std::sync::{Arc, Weak};
const SYMBOL: &str = "buildPayloadElement_int3_orientation_orientation_int_pCtxS";
pub(crate) struct SourceName {
    context: Weak<SourceContext>,
    generation: u64,
    id: u32,
    text: String,
}
impl SourceContext {
    fn intern(self: &Arc<Self>, text: &str) -> VmResult<Arc<SourceName>> {
        require(
            !text.is_empty() && text.len() <= 65535,
            "invalid source payload intern name",
        )?;
        let mut names = self.payload_names.lock().unwrap();
        if let Some(name) = names.get(text) {
            return Ok(name.clone());
        }
        let id = u32::try_from(names.len())
            .ok()
            .and_then(|n| n.checked_add(1))
            .ok_or_else(|| VmError("source payload name registry exhausted".into()))?;
        let name = Arc::new(SourceName {
            context: Arc::downgrade(self),
            generation: self.generation(),
            id,
            text: text.into(),
        });
        names.insert(text.into(), name.clone());
        Ok(name)
    }
}
pub(crate) struct OrientationBuild {
    instruction: usize,
    pub(super) key: u32,
    generated: Arc<generate::Generated>,
    values: Option<Arc<Values>>,
}
struct Values {
    words: Vec<u32>,
    direct: Vec<Vec<[f32; 4]>>,
    a: Arc<[[f32; 4]]>,
    b: Arc<[[f32; 4]]>,
    alias: bool,
    deferred: bool,
}
pub(crate) struct OrientationField {
    build: Arc<OrientationBuild>,
    program: Arc<EffectProgram>,
    event: u32,
    field: u32,
    name: Arc<SourceName>,
    index: usize,
}
pub(crate) struct OrientationEvent {
    field: Arc<OrientationField>,
    value: [f32; 4],
}
fn require(ok: bool, why: &str) -> VmResult<()> {
    if ok { Ok(()) } else { fatal(why) }
}
fn finite<const N: usize>(v: [f32; N]) -> VmResult<[f32; N]> {
    require(
        v.iter().all(|v| v.is_finite()),
        "nonfinite source spherical payload domain",
    )?;
    Ok(v)
}
/// Align quaternion hemispheres before spherical interpolation. The math library
/// depends on the target (CRT on MSVC). Bitwise parity remains unverified.
fn spherical(mut a: [f32; 4], b: [f32; 4], fraction: f32) -> VmResult<[f32; 4]> {
    finite(a)?;
    finite(b)?;
    require(fraction.is_finite(), "nonfinite original event fraction")?;
    let before = (a[2] * b[2] + a[3] * b[3]) + (a[1] * b[1] + a[0] * b[0]);
    require(before.is_finite(), "source spherical dot overflow")?;
    if before < 0. {
        a = a.map(|v| f32::from_bits(v.to_bits() ^ 0x80000000));
    }
    let dot = ((b[0] * a[0] + b[1] * a[1]) + b[2] * a[2]) + b[3] * a[3];
    require(dot.is_finite(), "source spherical dot overflow")?;
    if dot >= 1. {
        return Ok(a);
    }
    let theta = libm::acosf(dot);
    let inverse = 1. / libm::sinf(theta);
    let wa = libm::sinf((1. - fraction) * theta) * inverse;
    let wb = libm::sinf(theta * fraction) * inverse;
    finite(std::array::from_fn(|i| b[i] * wb + a[i] * wa))
}
pub(crate) fn is_orientation(scope: &Program, ins: &Ins) -> bool {
    scope
        .functions
        .get(ins.o[2] as usize)
        .is_some_and(|f| f.symbol == SYMBOL)
}
pub(crate) fn build(
    generated: Arc<generate::Generated>,
    lp: &LayerProgram,
    scope: &Program,
    ins: &Ins,
    args: &[[Rv; 4]],
) -> VmResult<Arc<OrientationBuild>> {
    require(
        is_orientation(scope, ins) && ins.o[3] == 5 && ins.extra.len() == 10,
        "strict source orientation payload signature",
    )?;
    let (program, phase) = generated.payload_origin();
    phase.require_call(lp, scope).map_err(|e| VmError(e.0))?;
    require(
        program
            .layers
            .get(lp.id as usize)
            .is_some_and(|l| std::ptr::eq(l, lp))
            && scope.instructions.iter().any(|i| std::ptr::eq(i, ins)),
        "foreign source orientation instruction/layer",
    )?;
    require(
        args.len() == phase.selection().3 && args.iter().all(|a| a[0].l[2] == generated.key),
        "source orientation generated key/span mismatch",
    )?;
    let key = generated.payload_key()?; // Native counter precedes count/allocation.
    let (n, deferred) = generated.payload_header();
    if n == 0 {
        return Ok(Arc::new(OrientationBuild {
            instruction: ins as *const Ins as usize,
            key,
            generated,
            values: None,
        }));
    }
    let alias = ins.extra[2..4] == ins.extra[4..6];
    let mode = args.first().ok_or_else(|| VmError("source orientation input span absent".into()))?[3].l[0];
    require(
        (mode == 0x202 || (alias && matches!(mode, 0x000 | 0x200)))
            && args.iter().all(|a| a[1].n == 4 && a[2].n == 4 && a[3].l[0] == mode),
        "source orientation mode/operands unsupported",
    )?;
    let a: Arc<[[f32; 4]]> = args
        .iter()
        .map(|v| finite(v[1].l.map(f32::from_bits)))
        .collect::<VmResult<Vec<_>>>()?
        .into();
    let b: Arc<[[f32; 4]]> = args
        .iter()
        .map(|v| finite(v[2].l.map(f32::from_bits)))
        .collect::<VmResult<Vec<_>>>()?
        .into();
    let constant = alias && decode_reg(ins.extra[3]).scope == 0;
    let cells = if constant { 1 } else { n };
    let padded = cells
        .checked_add(3)
        .map(|n| n & !3)
        .ok_or_else(|| VmError("source orientation padded extent overflow".into()))?;
    let arrays = if deferred && !alias { 2 } else { 1 };
    let count = padded
        .checked_mul(4)
        .and_then(|n| n.checked_mul(arrays))
        .and_then(|n| n.checked_add(4))
        .filter(|n| *n <= u32::MAX as usize / 4)
        .ok_or_else(|| VmError("source orientation allocation overflow".into()))?;
    let mut words = Vec::new();
    words
        .try_reserve_exact(count)
        .map_err(|e| VmError(format!("source orientation allocation failed {e}")))?;
    words.resize(count, 0);
    words[..4].copy_from_slice(&[
        n as u32,
        if constant { 0 } else { 16 },
        (mode & 0xff00) | if alias { 0 } else { 2 },
        0,
    ]);
    let mut direct = vec![Vec::new(); args.len()];
    if deferred {
        require(
            n == args.len(),
            "source compressed orientation source-lane count mismatch",
        )?;
        for i in 0..cells {
            let lane = if constant { 0 } else { i };
            for c in 0..4 {
                words[4 + 4 * i + c] = a[lane][c].to_bits();
                if !alias {
                    words[4 + 4 * padded + 4 * i + c] = b[lane][c].to_bits();
                }
            }
        }
    } else {
        let records = generated.payload_records();
        require(
            records.len() == n,
            "source direct orientation event count mismatch",
        )?;
        for (event, (lane, fraction)) in records.into_iter().enumerate() {
            let av = *a
                .get(lane)
                .ok_or_else(|| VmError("source orientation event source index outside A".into()))?;
            let bv = *b
                .get(lane)
                .ok_or_else(|| VmError("source orientation event source index outside B".into()))?;
            let value = if alias {
                av
            } else {
                spherical(av, bv, fraction)?
            };
            direct[lane].push(value);
            let index = if constant { 0 } else { event };
            for c in 0..4 {
                words[4 + 4 * index + c] = value[c].to_bits();
            }
        }
    }
    Ok(Arc::new(OrientationBuild {
        instruction: ins as *const Ins as usize,
        key,
        generated,
        values: Some(Arc::new(Values {
            words,
            direct,
            a,
            b,
            alias,
            deferred,
        })),
    }))
}
pub(super) fn dispatch(r: &mut Run, ins: &Ins) -> VmResult<Option<Rv>> {
    let key = r.arg(ins, 0)?.l[2];
    let Some(generated) =
        r.s.source_generated
            .iter()
            .find(|g| g.key == key)
            .cloned()
    else {
        return Ok(None);
    };
    generated.check(r, None)?;
    let cached =
        r.s.orientations
            .iter()
            .find(|b| {
                b.instruction == ins as *const Ins as usize && Arc::ptr_eq(&b.generated, &generated)
            })
            .cloned();
    let built = if let Some(b) = cached {
        b
    } else {
        require(
            generated.payload_origin().1.selection().3 == 1,
            "source orientation payload requires complete scope span",
        )?;
        let args = [
            r.arg(ins, 0)?,
            r.arg(ins, 1)?,
            r.arg(ins, 2)?,
            r.arg(ins, 3)?,
        ];
        let b = build(generated, r.layer, r.prog, ins, &[args])?;
        r.s.orientations.push(b.clone());
        b
    };
    Ok(Some(Rv::scalar_i(built.key as i32)))
}
fn word(o: &Object, name: &str) -> VmResult<u32> {
    let f = o
        .field(name)
        .ok_or_else(|| VmError(format!("source payload {} {name} missing", o.uid_string())))?;
    require(f.bytes.len() == 4, "source payload field width")?;
    Ok(u32::from_le_bytes(f.bytes[..4].try_into().unwrap()))
}
fn declaration<'a>(
    program: &'a EffectProgram,
    lp: &LayerProgram,
    channel: &str,
    index: usize,
) -> VmResult<(&'a Object, &'a Object)> {
    let cache = program
        .model
        .objects
        .iter()
        .find(|o| o.kind == "CLayerCompileCache" && o.uid_is(&lp.source_uid))
        .ok_or_else(|| VmError("source payload layer cache absent".into()))?;
    let mut events = cache
        .links("Events")
        .into_iter()
        .filter_map(|uid| program.model.object(uid))
        .filter(|o| o.kind == "CLayerCompileCacheEvent" && o.string("EventName") == channel);
    let event = events
        .next()
        .ok_or_else(|| VmError("source payload actual event declaration missing".into()))?;
    require(
        events.next().is_none(),
        "ambiguous source payload event declaration",
    )?;
    let fields = event.links("EventPayload");
    let mut extent = 0u32;
    let mut selected = None;
    for (i, uid) in fields.iter().enumerate() {
        let f = program
            .model
            .object(*uid)
            .ok_or_else(|| VmError("source event payload field missing".into()))?;
        require(
            f.kind == "CLayerCompileCacheEventPayload",
            "source event payload kind",
        )?;
        let size = word(f, "PayloadFootprintInBytes")?;
        let range = word(f, "PayloadRangeSlot")?;
        // Bone Spear's compiled TrailOut stores two ordinary float fields
        // after its explicit orientation. Neither uses a special kind or flags.
        let trail_scalar = channel == "__e_TrailOut"
            && index == 1
            && fields.len() == 4
            && matches!((i, f.string("PayloadName")), (2, "Rand U") | (3, "Rand V"))
            && word(f, "PayloadType")? == 31
            && size == 4
            && f.field("PayloadKind").is_none()
            && f.field("PayloadFlags").is_none();
        let valid_metadata = trail_scalar
            || (word(f, "PayloadKind")? <= 3 && word(f, "PayloadFlags")? <= u16::MAX as u32);
        require(
            valid_metadata
                && size <= u16::MAX as u32
                && (range == u32::MAX || (range as usize) < cache.links("Fields").len()),
            "source event payload type/flags/range outside declaration",
        )?;
        require(
            !f.string("PayloadName").is_empty(),
            "source payload name absent",
        )?;
        extent = extent
            .checked_add(size)
            .ok_or_else(|| VmError("source event payload extent overflow".into()))?;
        if i == index {
            selected = Some(f);
        }
    }
    require(
        extent == word(event, "EventPayloadSizeInBytes")?,
        "source event payload ordered extent differs",
    )?;
    let field =
        selected.ok_or_else(|| VmError("source payload field index outside declaration".into()))?;
    require(
        word(field, "PayloadType")? == 36
            && word(field, "PayloadFootprintInBytes")? == 16
            && word(field, "PayloadKind")? == 2,
        "source orientation append requires original type36/kind2 field",
    )?;
    Ok((event, field))
}
pub(super) fn append(r: &mut Run, ins: &Ins) -> VmResult<bool> {
    if ins.o[3] < 3 {
        return Ok(false);
    }
    let key = r.arg(ins, 2)?.l[0];
    let Some(build) = r.s.orientations.iter().find(|b| b.key == key).cloned() else {
        return Ok(false);
    };
    build.generated.check(r, None)?;
    if build.values.is_none() {
        return Ok(true);
    }
    let event_id = kick_event(r, ins)
        .ok_or_else(|| VmError("source orientation append event association absent".into()))?;
    let source = r
        .source
        .ok_or_else(|| VmError("source orientation append actual owner missing".into()))?;
    source.validate().map_err(|e| VmError(e.0))?;
    let program = source.owner().parent().program().clone();
    let index = r.arg(ins, 1)?.l[0] as usize;
    let (event, field) = declaration(&program, r.layer, channel(r, ins), index)?;
    let name = source
        .owner()
        .context()
        .intern(field.string("PayloadName"))?;
    let field = Arc::new(OrientationField {
        build,
        program: program.clone(),
        event: event.uid,
        field: field.uid,
        name,
        index,
    });
    let pending =
        r.s.pending_for(event_id)
            .ok_or_else(|| VmError("source orientation pending event capacity".into()))?;
    require(
        pending.orientation_field.is_none(),
        "duplicate source orientation field append",
    )?;
    pending.orientation_field = Some(field);
    Ok(true)
}
impl OrientationField {
    pub(super) fn emit(
        self: &Arc<Self>,
        time: &Arc<SourceEventTime>,
        event: usize,
        lane: usize,
    ) -> VmResult<([f32; 4], u32)> {
        require(
            time.key() == self.build.generated.key
                && time.belongs_generated(&self.build.generated),
            "source orientation event/cache key mismatch",
        )?;
        let values = self
            .build
            .values
            .as_ref()
            .ok_or_else(|| VmError("source orientation values absent".into()))?;
        let value = if values.deferred {
            let a = *values
                .a
                .get(lane)
                .ok_or_else(|| VmError("source deferred orientation A source index".into()))?;
            let b = *values
                .b
                .get(lane)
                .ok_or_else(|| VmError("source deferred orientation B source index".into()))?;
            if values.alias {
                a
            } else {
                spherical(a, b, time.fraction())?
            }
        } else {
            *values
                .direct
                .get(lane)
                .and_then(|v| v.get(event))
                .ok_or_else(|| VmError("source direct orientation index".into()))?
        };
        time.orientation_field
            .set(Arc::new(OrientationEvent {
                field: self.clone(),
                value,
            }))
            .map_err(|_| VmError("source event orientation already attached".into()))?;
        Ok((value, self.name.id))
    }
}
pub(super) fn extract(r: &Run, index: usize) -> VmResult<Option<[f32; 4]>> {
    let Some(payload) = r.payload else {
        return Ok(None);
    };
    let Some(time) = &payload.source_time else {
        return Ok(None);
    };
    let Some(event) = time.orientation_field.get() else {
        return Ok(None);
    };
    let field = &event.field;
    let context = r
        .source
        .ok_or_else(|| VmError("source orientation extraction owner absent".into()))?
        .owner()
        .context();
    require(
        field
            .name
            .context
            .upgrade()
            .is_some_and(|c| Arc::ptr_eq(&c, context))
            && field.name.generation == context.generation(),
        "foreign source orientation name registry",
    )?;
    require(
        Arc::ptr_eq(
            &field.program,
            r.context.unwrap().frame().parent().program(),
        ),
        "foreign source orientation program",
    )?;
    let cache = field
        .program
        .model
        .objects
        .iter()
        .find(|o| o.kind == "CLayerCompileCache" && o.uid_is(&r.layer.source_uid))
        .ok_or_else(|| VmError("source root event cache missing".into()))?;
    let root = cache
        .link("RootEvent")
        .and_then(|uid| field.program.model.object(uid))
        .ok_or_else(|| VmError("source root event declaration missing".into()))?;
    let actual = root
        .links("EventPayload")
        .get(index)
        .and_then(|uid| field.program.model.object(*uid))
        .ok_or_else(|| VmError("source root orientation field absent".into()))?;
    require(
        actual.string("PayloadName") == field.name.text
            && word(actual, "PayloadType")? == 36
            && word(actual, "PayloadKind")? == 2,
        "source root orientation field/name mismatch",
    )?;
    // Intrinsic object IDs remain backed by the immutable program for this lease.
    require(
        field.program.model.object(field.event).is_some()
            && field.program.model.object(field.field).is_some()
            && field.index < root.links("EventPayload").len(),
        "source orientation declaration expired",
    )?;
    Ok(Some(event.value))
}
#[cfg(test)]
#[path = "payload_tests.rs"]
mod tests;
