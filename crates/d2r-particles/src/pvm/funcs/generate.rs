//! Event caches for bare and stream generation, with expansion owned by each task.
//! The complete selected span chooses direct/compressed representation. Scalar
//! invocation is admitted only for a genuinely one-lane source publication.
use super::*;
use crate::pvm::bind::{EffectProgram, LayerProgram, Program};
use crate::pvm::context::time::{SourceEventTime, SourcePhase};
use crate::pvm::vm::VmError;
use std::sync::Arc;

const COUNT_EPS: f32 = f32::from_bits(0x2edbe6ff);
const PERIOD_EPS: f32 = f32::from_bits(0x2b8cbccc);
const RECIP_EPS: f32 = f32::from_bits(0x322bcc77);
const EVENT_SYMBOL: &str = "samplerEventStream:generate_int2_float_float_float_float_pCtxS";
const BARE_SYMBOL: &str = "generate_int2_float_float_float_float_pCtxS";

#[derive(Clone, Copy, Debug)]
struct BareRow {
    carry: f32,
    amount: f32,
    period: f32,
    start: f32,
    end: f32,
    count: u32,
}
#[derive(Debug)]
struct Entry {
    lane: usize,
    fraction: f32,
    time: f32,
}
/// This allocation is the actual queue's packed task time storage. Even equal
/// times remain separate stride-four elements, and no stack descriptor escapes.
#[derive(Debug)]
pub(crate) struct Task {
    lanes: Vec<usize>,
    fractions: Vec<f32>,
    times: Arc<[f32]>,
}
pub(crate) struct Generated {
    program: Arc<EffectProgram>,
    phase: Arc<SourcePhase>,
    instruction: usize,
    pub(crate) key: u32,
    pub(crate) outputs: Vec<Rv>,
    compressed: bool,
    payload_counter:std::sync::Mutex<u32>,
    /// Exact zero-padded native cache header and arrays; no captured ready blob.
    words: Vec<u32>,
    tasks: Vec<Task>,
}
// EffectProgram/SourcePhase deliberately do not expose a public Debug/token.
impl std::fmt::Debug for Generated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Generated")
            .field("key", &self.key)
            .field("compressed", &self.compressed)
            .field("header", &&self.words[..4])
            .field("tasks", &self.tasks.len())
            .finish_non_exhaustive()
    }
}
fn require(ok: bool, why: impl Into<String>) -> VmResult<()> {
    if ok { Ok(()) } else { fatal(why) }
}
fn pad(n: usize) -> VmResult<usize> {
    n.checked_add(3)
        .map(|n| n & !3)
        .ok_or_else(|| VmError("source cache extent overflow".into()))
}
fn allocation(n: usize, arrays: usize) -> VmResult<Vec<u32>> {
    let words = pad(n)?
        .checked_mul(arrays)
        .and_then(|n| n.checked_add(4))
        .ok_or_else(|| VmError("source cache extent overflow".into()))?;
    let mut out = Vec::new();
    out.try_reserve_exact(words)
        .map_err(|e| VmError(format!("source cache allocation failed: {e}")))?;
    out.resize(words, 0);
    Ok(out)
}
fn finite(v: f32, field: &str) -> VmResult<f32> {
    require(
        v.is_finite(),
        format!("source generate {field}: unsupported nonfinite result"),
    )?;
    Ok(v)
}
/// Source initialized +Inf comparison mask: NaN/Inf inputs become +0. This
/// specific callback's sanitization is original behavior, not a host default.
fn sanitize(v: f32) -> f32 {
    if v.to_bits() & 0x7fff_ffff >= 0x7f80_0000 {
        0.
    } else {
        v
    }
}
/// Original bare Generate filters a positive-infinity offset in its private
/// argument view. The stopped emitter supplies this value directly.
pub(super) fn legacy_bare_offset(
    program: &Program,
    ins: &Ins,
    amount: f32,
    carry: f32,
    period: f32,
) -> f32 {
    if amount == f32::INFINITY
        && (0.0..1.0).contains(&carry)
        && period.is_finite()
        && period > PERIOD_EPS
        && ins.o[1] == u32::MAX
        && ins.o[3] == 6
        && ins.extra.len() == 12
        && program.functions[ins.o[2] as usize].symbol == BARE_SYMBOL
    {
        sanitize(amount)
    } else {
        amount
    }
}

fn count(carry: f32, amount: f32, period: f32) -> VmResult<(u32, f32)> {
    let a = finite((1.0 / period) * amount, "rate")?;
    let sum = finite(a + carry, "carry+rate")?;
    // MAXSS(+0,sum) selects sum for equality (including -0).
    let v = if sum < 0. { 0. } else { sum };
    require(
        v < 2147483648.0,
        "source generation count outside common CVTTSS2SI32/64 domain",
    )?;
    let n = if v > COUNT_EPS { v.trunc() as u32 } else { 0 };
    Ok((n, v - libm::floorf(v)))
}
fn expand(row: BareRow, skip: u32, n: u32, lane: usize) -> VmResult<Vec<Entry>> {
    require(
        row.period > PERIOD_EPS,
        "source expansion period outside characterized positive domain",
    )?;
    let a = finite((1.0 / row.period) * row.amount, "expansion rate")?;
    let (actual, _) = count(row.carry, row.amount, row.period)?;
    require(
        actual == row.count && skip.checked_add(n).is_some_and(|end| end <= actual),
        "source expansion count/task cursor mismatch",
    )?;
    let step = if a > RECIP_EPS { 1.0 / a } else { 0. };
    let mut fraction = ((skip as f32) - row.carry) * step;
    let mut out = Vec::new();
    out.try_reserve_exact(n as usize)
        .map_err(|e| VmError(format!("source task allocation failed: {e}")))?;
    for _ in 0..n {
        let f = fraction + step;
        fraction = if f < 1. { f } else { 1. };
        let time = finite(
            (row.end - row.start) * fraction + row.start,
            "expanded time",
        )?;
        out.push(Entry {
            lane,
            fraction,
            time,
        });
    }
    Ok(out)
}
fn task(entries: Vec<Entry>) -> Task {
    Task {
        lanes: entries.iter().map(|e| e.lane).collect(),
        fractions: entries.iter().map(|e| e.fraction).collect(),
        times: entries.iter().map(|e| e.time).collect::<Vec<_>>().into(),
    }
}
fn direct(entries: Vec<Entry>) -> VmResult<(Vec<u32>, Vec<Task>)> {
    let n = entries.len();
    let p = pad(n)?;
    let mut words = allocation(n, 3)?;
    let total = u32::try_from(n).map_err(|_| VmError("source total count overflow".into()))?;
    words[..4].copy_from_slice(&[total, 0, total, 0]);
    for (i, e) in entries.iter().enumerate() {
        words[4 + i] = e.lane as u32;
        words[4 + p + i] = e.fraction.to_bits();
        words[4 + 2 * p + i] = e.time.to_bits();
    }
    let mut tasks = Vec::new();
    let mut iter = entries.into_iter();
    loop {
        let chunk: Vec<_> = iter.by_ref().take(256).collect();
        if chunk.is_empty() {
            break;
        }
        tasks.push(task(chunk));
    }
    Ok((words, tasks))
}
fn compressed(rows: &[BareRow], total: u32) -> VmResult<(Vec<u32>, Vec<Task>)> {
    let p = pad(rows.len())?;
    let mut words = allocation(rows.len(), 6)?;
    words[..4].copy_from_slice(&[rows.len() as u32, 0, total, 1]);
    for (i, row) in rows.iter().enumerate() {
        for (array, value) in [
            row.carry.to_bits(),
            row.amount.to_bits(),
            row.period.to_bits(),
            row.start.to_bits(),
            row.end.to_bits(),
            row.count,
        ]
        .into_iter()
        .enumerate()
        {
            words[4 + array * p + i] = value;
        }
    }
    let mut tasks = Vec::new();
    let mut remaining = total;
    let mut lane = 0usize;
    let mut skip = 0u32;
    while remaining != 0 {
        let amount = remaining.min(256);
        let mut need = amount;
        let mut entries = Vec::with_capacity(amount as usize);
        while need != 0 {
            while lane < rows.len() && skip == rows[lane].count {
                lane += 1;
                skip = 0;
            }
            require(
                lane < rows.len(),
                "compressed source counts shorter than header",
            )?;
            let n = (rows[lane].count - skip).min(need);
            entries.extend(expand(rows[lane], skip, n, lane)?);
            skip += n;
            need -= n;
        }
        require(
            entries.len() == amount as usize,
            "compressed task expansion write count mismatch",
        )?;
        tasks.push(task(entries));
        remaining -= amount;
    }
    require(
        rows.iter().try_fold(0u32, |n, r| n.checked_add(r.count)) == Some(total),
        "compressed source count/header mismatch",
    )?;
    Ok((words, tasks))
}

/// Called with the real instruction and every actual lane of its selected span.
/// Input values are read by the existing VM; there is no public finished-cache API.
pub(crate) fn build(
    program: Arc<EffectProgram>,
    lp: &LayerProgram,
    scope: &Program,
    ins: &Ins,
    phase: Arc<SourcePhase>,
    key: u32,
    args: &[[Rv; 5]],
) -> VmResult<Arc<Generated>> {
    phase.require_call(lp, scope).map_err(|e| VmError(e.0))?;
    let (layer, _, start, len) = phase.selection();
    require(
        len == args.len() && len > 0,
        "source generate requires complete selected output span",
    )?;
    require(
        program
            .layers
            .get(layer)
            .is_some_and(|l| std::ptr::eq(l, lp))
            && Arc::ptr_eq(&program, phase.frame().parent().program())
            && scope.instructions.iter().any(|i| std::ptr::eq(i, ins)),
        "foreign source generate instruction/program",
    )?;
    require(
        ins.op == 0x53 && ins.o[3] == 6 && ins.extra.len() == 12,
        "unsupported source generate signature",
    )?;
    let symbol = scope
        .functions
        .get(ins.o[2] as usize)
        .map(|f| f.symbol.as_str())
        .unwrap_or("");
    let event = symbol == EVENT_SYMBOL;
    require(
        event || symbol == BARE_SYMBOL,
        "uncharacterized source generate family/signature",
    )?;
    require(
        event || ins.o[1] == u32::MAX,
        "bare source generate signature has unexpected receiver",
    )?;
    let mut outputs = Vec::with_capacity(len);
    let mut entries = Vec::new();
    let mut rows = Vec::new();
    let mut total = 0u32;
    if event {
        let resource = program
            .event_stream_generate(lp, scope, ins)
            .map_err(|e| VmError(e.0))?;
        let times = resource.times();
        for (i, a) in args.iter().enumerate() {
            let lower = finite(a[1].f(0), "lower")?;
            let upper = finite(a[2].f(0), "upper")?;
            let f3 = finite(a[3].f(0), "offset3")?;
            let f4 = finite(a[4].f(0), "offset4")?;
            let prior = a[0].l[1];
            let n = u32::try_from(times.iter().filter(|&&t| lower <= t && t < upper).count())
                .map_err(|_| VmError("EventStream count overflow".into()))?;
            total = total
                .checked_add(n)
                .ok_or_else(|| VmError("EventStream total overflow".into()))?;
            let mut out = Rv::typed(bank::INT3, 3);
            out.l = [0, prior.wrapping_add(n), key, 0];
            outputs.push(out);
            let (_, c8) = phase.lane(layer, start + i).map_err(|e| VmError(e.0))?;
            let end = finite(c8 + f3, "C8+offset3")?;
            let begin = finite(c8 + f4, "C8+offset4")?;
            let before = entries.len();
            if n != 0 {
                require(
                    prior as usize <= times.len(),
                    "EventStream stored counter outside Times",
                )?;
                for &t in times
                    .iter()
                    .skip(prior as usize)
                    .filter(|&&t| lower <= t && t < upper)
                {
                    let raw = finite((t - lower) / (upper - lower), "event fraction")?;
                    let fraction = if raw < 1. { raw } else { 1. };
                    let time = finite((end - begin) * fraction + begin, "event time")?;
                    entries.push(Entry {
                        lane: i,
                        fraction,
                        time,
                    });
                }
            }
            require(
                entries.len() - before == n as usize,
                format!("EventStream lane {i}: stored count/window expansion mismatch"),
            )?;
        }
    } else {
        let (b8, c8) = phase.views();
        require(
            matches!(b8.stride_bytes(), 0 | 4) && matches!(c8.stride_bytes(), 0 | 4),
            "bare generate source descriptor stride outside 0/4 domain",
        )?;
        let same = phase.same_time_storage();
        for (i, v) in args.iter().enumerate() {
            let carry = sanitize(v[0].f(0));
            let amount = sanitize(v[1].f(0));
            let period = sanitize(v[2].f(0));
            require(
                period > PERIOD_EPS,
                "source bare period outside characterized positive domain",
            )?;
            let f3 = sanitize(v[3].f(0));
            let f4 = sanitize(v[4].f(0));
            let (b, c) = phase.lane(layer, start + i).map_err(|e| VmError(e.0))?;
            let (first, last) = if same {
                (b, b)
            } else {
                (b + (c - b) * f3, b + (c - b) * f4)
            };
            finite(first, "start")?;
            finite(last, "end")?;
            let (n, residual) = count(carry, amount, period)?;
            total = total
                .checked_add(n)
                .ok_or_else(|| VmError("source count sum overflow".into()))?;
            let mut out = Rv::typed(bank::INT3, 3);
            out.l = [residual.to_bits(), v[0].l[1].wrapping_add(n), key, 0];
            outputs.push(out);
            rows.push(BareRow {
                carry,
                amount,
                period,
                start: first,
                end: last,
                count: n,
            });
        }
    }
    let packed = !event && total > (len.max(128).min(1024) as u32);
    let (words, tasks) = if packed {
        compressed(&rows, total)?
    } else {
        if !event {
            for (i, row) in rows.iter().enumerate() {
                entries.extend(expand(*row, 0, row.count, i)?);
            }
        }
        direct(entries)?
    };
    Ok(Arc::new(Generated {
        program,
        phase,
        instruction: ins as *const Ins as usize,
        key,
        outputs,
        compressed: packed,
        payload_counter:std::sync::Mutex::new(0),
        words,
        tasks,
    }))
}
impl Generated {
    pub(crate) fn check(&self, r: &Run, ins: Option<&Ins>) -> VmResult<usize> {
        let context = r
            .context
            .ok_or_else(|| VmError("generated cache context absent".into()))?;
        let phase = context
            .phase()
            .ok_or_else(|| VmError("generated cache phase absent".into()))?;
        require(
            Arc::ptr_eq(&self.program, context.frame().parent().program())
                && Arc::ptr_eq(&self.phase, phase),
            "foreign generated program/phase owner",
        )?;
        self.phase
            .require_call(r.layer, r.prog)
            .map_err(|e| VmError(e.0))?;
        if let Some(ins) = ins {
            require(
                self.instruction == ins as *const Ins as usize,
                "foreign generated instruction",
            )?;
        }
        let (layer, _, first, n) = self.phase.selection();
        require(
            layer == r.layer.id as usize && r.lane >= first && r.lane - first < n,
            "generated cache source lane outside span",
        )?;
        Ok(r.lane - first)
    }
    pub(crate) fn lane_events(
        self: &Arc<Self>,
        lane: usize,
    ) -> VmResult<Vec<Arc<SourceEventTime>>> {
        let (_, _, first, n) = self.phase.selection();
        require(lane < n, "generated lane outside span")?;
        let mut out = Vec::new();
        for task in &self.tasks {
            for (i, &source) in task
                .lanes
                .iter()
                .enumerate()
                .filter(|(_, source)| **source == lane)
            {
                let _ = source;
                out.push(
                    self.phase
                        .generated(
                            first + lane,
                            self.key,
                            task.fractions[i],
                            task.times.clone(),
                            i,
                            self.clone(),
                        )
                        .map_err(|e| VmError(e.0))?,
                );
            }
        }
        Ok(out)
    }
    pub(crate) fn payload_key(&self)->VmResult<u32> {
        let mut count=self.payload_counter.lock().unwrap();let old=*count;*count=old.wrapping_add(1);
        require(self.key<=u16::MAX as u32 && old<=u16::MAX as u32,"source payload key collision domain exhausted after counter advance")?;
        Ok((self.key<<16)|old)
    }
    pub(crate) fn payload_header(&self)->(usize,bool) {(self.words[0] as usize,self.compressed)}
    pub(crate) fn payload_records(&self)->Vec<(usize,f32)> {
        self.tasks.iter().flat_map(|t|t.lanes.iter().copied().zip(t.fractions.iter().copied())).collect()
    }
    pub(crate) fn payload_origin(&self)->(&Arc<EffectProgram>,&Arc<SourcePhase>) {(&self.program,&self.phase)}
    pub(crate) fn compressed(&self) -> bool {
        self.compressed
    }
}
pub(crate) fn dispatch(r: &mut Run, ins: &Ins, out: &mut Rv) -> VmResult<()> {
    let phase = r
        .context
        .and_then(|c| c.phase())
        .ok_or_else(|| VmError("source generation phase absent".into()))?
        .clone();
    let key = r.s.scratch_counter;
    // Native key increments before counting, including subsequent failure.
    r.s.scratch_counter = key.wrapping_add(1);
    let cached =
        r.s.source_generated
            .iter()
            .find(|c| c.key == key)
            .cloned();
    let cache = if let Some(c) = cached {
        c
    } else {
        require(
            phase.selection().3 == 1,
            "NeedInput: complete source span must execute through source batch dispatcher",
        )?;
        let args = [
            r.arg(ins, 0)?,
            r.arg(ins, 1)?,
            r.arg(ins, 2)?,
            r.arg(ins, 3)?,
            r.arg(ins, 4)?,
        ];
        let program = r.context.unwrap().frame().parent().program().clone();
        let c = build(program, r.layer, r.prog, ins, phase, key, &[args])?;
        r.s.source_generated.push(c.clone());
        c
    };
    let lane = cache.check(r, Some(ins))?;
    *out = cache.outputs[lane];
    let events = cache.lane_events(lane)?;
    let count = events.len() as u32;
    r.s.last_generate_count = count;
    r.s.last_generate_valid = true;
    for (i, e) in events.iter().take(64).enumerate() {
        r.s.last_generate_ts[i] = e.fraction();
        r.s.last_generate_lerped[i] = e.value();
    }
    require(
        r.s.alloc_event_cache(key).is_some(),
        "source event registry capacity exhausted",
    )?;
    record_generate(r, key, count);
    Ok(())
}

#[cfg(test)]
#[path = "generate_tests.rs"]
mod tests;
