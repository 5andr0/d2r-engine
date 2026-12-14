//! Source intrinsic owner registry, mutable/published cache and source IDs.
//! Application definitions and update clocks are inputs; no completed-value provider.
use super::provider::{SourceContext, SourceOwner};
use super::time::SourceUpdate;
use super::*;
use std::sync::{
    Mutex, Weak,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceLimits {
    pub owners: usize,
    pub wrappers: usize,
    pub banks: usize,
}
/// Actual application-owned effect definition. This is not a layer cache flag.
#[derive(Clone, Copy, Debug)]
pub struct AppOwnerDefinition {
    pub flags164: u32,
    pub birth_b5: bool,
}
#[derive(Clone, Default)]
struct Bank {
    scales: Vec<f32>,
    flags: Vec<u8>,
    nonunit: usize,
}
struct State {
    owners: Vec<Weak<SourceEffectOwner>>,
    wrappers: Vec<Arc<SourceWrapper>>,
    banks: Vec<Bank>,
    write: usize,
    read: usize,
    pending: bool,
    latched: bool,
    last: Option<ClockFrame>,
    epoch: u64,
}
pub struct SourceLifecycle {
    context: Weak<SourceContext>,
    limits: SourceLimits,
    state: Mutex<State>,
    active: AtomicUsize,
}
pub struct SourceEffectOwner {
    cache: Arc<SourceLifecycle>,
    owner: Arc<SourceOwner>,
    definition: AppOwnerDefinition,
    id: u32,
    scale: Mutex<f32>,
    rows: AtomicUsize,
    retirement_pending: AtomicBool,
}
pub struct SourceCacheFrame {
    cache: Arc<SourceLifecycle>,
    update: Arc<SourceUpdate>,
    epoch: u64,
    death_gate: bool,
}
pub(crate) struct SourceWork {
    frame: Arc<SourceCacheFrame>,
}
impl Drop for SourceWork {
    fn drop(&mut self) {
        self.frame.cache.active.fetch_sub(1, Ordering::AcqRel);
    }
}
pub(crate) struct SourceWrapper {
    cache: Weak<SourceLifecycle>,
    program: Arc<EffectProgram>,
    layer: usize,
    high: u32,
    low: Mutex<u32>,
}
pub(crate) struct SourceIdRange {
    _cache: Arc<SourceLifecycle>,
    wrapper: Arc<SourceWrapper>,
    first: u32,
    count: u32,
}
impl SourceIdRange {
    pub(crate) fn at(&self, index: usize) -> ContextResult<u64> {
        need(index < self.count as usize, "source ID range index")?;
        Ok((u64::from(self.wrapper.high) << 32) | u64::from(self.first + index as u32))
    }
}
impl SourceContext {
    pub fn lifecycle(
        self: &Arc<Self>,
        limits: SourceLimits,
    ) -> ContextResult<Arc<SourceLifecycle>> {
        need(
            limits.owners > 0
                && limits.owners <= i32::MAX as usize
                && limits.wrappers > 0
                && limits.wrappers <= u32::MAX as usize
                && limits.banks > 0
                && limits.banks <= 64,
            "invalid source cache limits",
        )?;
        let cache = self.lifecycle.get_or_init(|| {
            Arc::new(SourceLifecycle {
                context: Arc::downgrade(self),
                limits,
                state: Mutex::new(State {
                    owners: Vec::new(),
                    wrappers: Vec::new(),
                    banks: vec![Bank::default(); limits.banks],
                    write: 0,
                    read: 0,
                    pending: false,
                    latched: false,
                    last: None,
                    epoch: 0,
                }),
                active: AtomicUsize::new(0),
            })
        });
        need(
            cache.limits == limits,
            "conflicting intrinsic source cache limits",
        )?;
        Ok(cache.clone())
    }
}
impl SourceLifecycle {
    pub fn admit_owner(
        self: &Arc<Self>,
        owner: Arc<SourceOwner>,
        definition: AppOwnerDefinition,
    ) -> ContextResult<Arc<SourceEffectOwner>> {
        owner.require_live()?;
        let context = self
            .context
            .upgrade()
            .ok_or_else(|| ContextError("source cache context expired".into()))?;
        need(
            Arc::ptr_eq(owner.context(), &context),
            "foreign source cache owner context",
        )?;
        let mut state = self.state.lock().unwrap();
        need(
            self.active.load(Ordering::Acquire) == 0,
            "source birth during active occupied work",
        )?;
        need(
            !state
                .owners
                .iter()
                .filter_map(Weak::upgrade)
                .any(|o| Arc::ptr_eq(o.owner(), &owner)),
            "duplicate source cache owner",
        )?;
        need(
            state.owners.len() < self.limits.owners,
            "source owner registry budget",
        )?;
        let id = state.owners.len() as u32;
        // New owners start at scale +1. Birth flags are 0x80 plus the Boolean birth bit.
        let result = Arc::new(SourceEffectOwner {
            cache: self.clone(),
            owner,
            definition,
            id,
            scale: Mutex::new(1.),
            rows: AtomicUsize::new(0),
            retirement_pending: AtomicBool::new(false),
        });
        state.owners.push(Arc::downgrade(&result));
        let write = state.write;
        state.banks[write].scales.push(1.);
        state.banks[write].flags.push(0);
        state.banks[write].flags[id as usize] = 0x80 + u8::from(definition.birth_b5);
        Ok(result)
    }
    pub fn publish(
        self: &Arc<Self>,
        update: Arc<SourceUpdate>,
    ) -> ContextResult<Arc<SourceCacheFrame>> {
        let context = self
            .context
            .upgrade()
            .ok_or_else(|| ContextError("source cache context expired".into()))?;
        need(
            update.same_context(&context),
            "foreign source cache update",
        )?;
        let mut s = self.state.lock().unwrap();
        need(
            self.active.load(Ordering::Acquire) == 0,
            "source cache rollover while occupied/deferred work outstanding",
        )?;
        let clock = update.clock();
        if let Some(old) = s.last {
            need(
                clock.sequence > old.sequence && clock.previous_seconds == old.current_seconds,
                "stale/discontinuous cache publication",
            )?;
        }
        s.latched = s.pending;
        s.pending = false;
        let old = s.write;
        let next = (old + 1) % s.banks.len();
        if next != old {
            s.banks[next] = s.banks[old].clone();
        }
        s.read = old;
        s.write = next;
        s.epoch = s
            .epoch
            .checked_add(1)
            .ok_or_else(|| ContextError("source cache epoch exhausted".into()))?;
        s.last = Some(clock);
        Ok(Arc::new(SourceCacheFrame {
            cache: self.clone(),
            update,
            epoch: s.epoch,
            death_gate: s.latched,
        }))
    }
    /// Service actual zero-child retirement after the APP scheduler has settled
    /// its birth queues. Active occupied/deferred tasks prevent disposition.
    pub fn retire_completed(&self) -> ContextResult<usize> {
        let mut s = self.state.lock().unwrap();
        need(
            self.active.load(Ordering::Acquire) == 0,
            "retirement during occupied work",
        )?;
        let owners: Vec<_> = s
            .owners
            .iter()
            .filter_map(Weak::upgrade)
            .filter(|o| {
                o.rows.load(Ordering::Acquire) == 0 && o.retirement_pending.load(Ordering::Acquire)
            })
            .collect();
        for o in &owners {
            o.owner.retire();
            o.retirement_pending.store(false, Ordering::Release);
            for bank in &mut s.banks {
                if o.id as usize >= bank.scales.len() {
                    continue;
                }
                if bank.scales[o.id as usize] != 1. {
                    bank.nonunit = bank
                        .nonunit
                        .checked_sub(1)
                        .ok_or_else(|| ContextError("retirement nonunit underflow".into()))?;
                }
                bank.scales[o.id as usize] = 1.;
                bank.flags[o.id as usize] = 0;
            }
        }
        Ok(owners.len())
    }
    pub(crate) fn wrapper(
        self: &Arc<Self>,
        program: Arc<EffectProgram>,
        layer: usize,
    ) -> ContextResult<Arc<SourceWrapper>> {
        let mut s = self.state.lock().unwrap();
        if let Some(w) = s
            .wrappers
            .iter()
            .find(|w| Arc::ptr_eq(&w.program, &program) && w.layer == layer)
        {
            return Ok(w.clone());
        }
        need(
            s.wrappers.len() < self.limits.wrappers && layer < program.layers.len(),
            "source wrapper registry budget/layer",
        )?;
        let result = Arc::new(SourceWrapper {
            cache: Arc::downgrade(self),
            program,
            layer,
            high: s.wrappers.len() as u32,
            low: Mutex::new(0),
        });
        s.wrappers.push(result.clone());
        Ok(result)
    }
}
impl SourceEffectOwner {
    pub fn owner(&self) -> &Arc<SourceOwner> {
        &self.owner
    }
    pub fn effect_id(&self) -> u32 {
        self.id
    }
    pub fn row_references(&self) -> usize {
        self.rows.load(Ordering::Acquire)
    }
    pub fn set_time_scale(&self, value: f32) -> ContextResult<()> {
        self.owner.require_live()?;
        need(
            value.is_finite(),
            "source TimeScale finite supported domain",
        )?;
        let mut s = self.cache.state.lock().unwrap();
        need(
            s.banks.len() != 1 || self.cache.active.load(Ordering::Acquire) == 0,
            "single-bank scale mutation during occupied work",
        )?;
        let mut scale = self.scale.lock().unwrap();
        if self.definition.flags164 & 4 == 0 || *scale == value {
            return Ok(());
        }
        let write = s.write;
        let b = &mut s.banks[write];
        if *scale == 1. && value != 1. {
            b.nonunit += 1;
        } else if *scale != 1. && value == 1. {
            b.nonunit = b
                .nonunit
                .checked_sub(1)
                .ok_or_else(|| ContextError("source nonunit underflow".into()))?;
        }
        b.scales[self.id as usize] = value;
        *scale = value;
        Ok(())
    }
    pub fn stop_and_mark_death(&self) -> ContextResult<()> {
        self.owner.stop_running()?;
        let mut s = self.cache.state.lock().unwrap();
        let write = s.write;
        s.banks[write].flags[self.id as usize] |= 2;
        s.pending = true;
        Ok(())
    }
    pub(crate) fn cache(&self) -> &Arc<SourceLifecycle> {
        &self.cache
    }
    pub(crate) fn add_rows(&self, n: usize) -> ContextResult<()> {
        let _state = self.cache.state.lock().unwrap();
        self.owner.require_live()?;
        self.rows
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |old| {
                old.checked_add(n)
            })
            .map_err(|_| ContextError("source child reference overflow".into()))?;
        self.retirement_pending.store(false, Ordering::Release);
        Ok(())
    }
    pub(crate) fn release_rows(&self, n: usize) -> ContextResult<()> {
        let old = self
            .rows
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |old| {
                old.checked_sub(n)
            })
            .map_err(|_| ContextError("source child reference underflow".into()))?;
        if n > 0 && old == n {
            self.retirement_pending.store(true, Ordering::Release);
        }
        Ok(())
    }
}
impl SourceCacheFrame {
    pub fn update(&self) -> &Arc<SourceUpdate> {
        &self.update
    }
    pub(crate) fn require(&self, owner: &Arc<SourceEffectOwner>) -> ContextResult<()> {
        owner.owner.require_live()?;
        need(
            Arc::ptr_eq(&self.cache, &owner.cache),
            "foreign source cache frame owner",
        )?;
        let s = self.cache.state.lock().unwrap();
        need(
            s.epoch == self.epoch
                && s.owners
                    .get(owner.id as usize)
                    .and_then(Weak::upgrade)
                    .is_some_and(|o| Arc::ptr_eq(&o, owner)),
            "stale/foreign source published owner slot",
        )
    }
    pub(crate) fn work(
        self: &Arc<Self>,
        owner: &Arc<SourceEffectOwner>,
    ) -> ContextResult<SourceWork> {
        self.require(owner)?;
        let s = self.cache.state.lock().unwrap();
        need(
            s.epoch == self.epoch,
            "source cache changed before work lease",
        )?;
        self.cache.active.fetch_add(1, Ordering::AcqRel);
        Ok(SourceWork {
            frame: self.clone(),
        })
    }
    pub(crate) fn gather(
        &self,
        owners: &[Arc<SourceEffectOwner>],
        enabled: bool,
    ) -> ContextResult<(Vec<f32>, bool)> {
        for o in owners {
            self.require(o)?;
        }
        let s = self.cache.state.lock().unwrap();
        need(s.epoch == self.epoch, "stale source scale publication")?;
        let bank = &s.banks[s.read];
        for o in owners {
            need(
                (o.id as usize) < bank.scales.len(),
                "unpublished source owner scale",
            )?;
        }
        if !enabled || bank.nonunit == 0 {
            return Ok((vec![1.; owners.len()], true));
        }
        let values: Vec<_> = owners.iter().map(|o| bank.scales[o.id as usize]).collect();
        let scalar = values.first().is_none_or(|v| values.iter().all(|x| x == v));
        Ok((values, scalar))
    }
    pub(crate) fn death(&self, owner: &Arc<SourceEffectOwner>) -> ContextResult<bool> {
        self.require(owner)?;
        let s = self.cache.state.lock().unwrap();
        need(s.epoch == self.epoch, "stale source death publication")?;
        let bank = &s.banks[s.read];
        need(
            (owner.id as usize) < bank.flags.len(),
            "unpublished source owner flags",
        )?;
        Ok((self.death_gate || s.pending) && bank.flags[owner.id as usize] & 2 != 0)
    }
}
impl SourceWrapper {
    pub(crate) fn reserve(self: &Arc<Self>, count: usize) -> ContextResult<SourceIdRange> {
        let cache = self
            .cache
            .upgrade()
            .ok_or_else(|| ContextError("source wrapper cache expired".into()))?;
        need(
            cache.context.upgrade().is_some(),
            "source wrapper context expired",
        )?;
        let mut low = self.low.lock().unwrap();
        let end = u64::from(*low)
            .checked_add(count as u64)
            .ok_or_else(|| ContextError("source ID count overflow".into()))?;
        need(
            end <= u32::MAX as u64,
            "source SelfID lowword exhausted; no wrap/carry",
        )?;
        let first = *low;
        *low = end as u32;
        Ok(SourceIdRange {
            _cache: cache,
            wrapper: self.clone(),
            first,
            count: count as u32,
        })
    }
}
