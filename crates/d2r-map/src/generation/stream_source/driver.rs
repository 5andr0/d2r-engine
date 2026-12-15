//! Sibling of `streaming_runtime::Driver` for generated windows: the same
//! complete-snapshot demand publication, ticket/stale semantics, ordering by
//! (priority, rank, key) and nonblocking `poll` of `streaming_runtime::Event`,
//! with the generated catalogue/validator in place of the disk CacheJournal.
use super::{ContentStore, GeneratedValidator, GeneratedWorld};
use crate::{
    authority::{Authority, Ticket},
    cache::ReadyWindow,
    encoded::{self, Reference, Resolver},
    renderer_prep::{self, RendererPrepared},
    snapshot::Snapshot,
    streaming::{Priority, Window},
    streaming_runtime::{self as rt, Error, Event, Limits, PreparedHandoff, RequestedWindow, Result},
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// Object-safe demand/poll surface shared by the pinned and generated drivers,
/// so a viewer `Source` can hold `Box<dyn WindowDriver>`. `Send`: the connected client opens its
/// world (and so its `Source`) on a thread and hands it to the window thread.
pub trait WindowDriver: Send {
    fn publish_ranked(&mut self, sequence: u64, requests: Vec<(RequestedWindow, u64)>) -> Result<()>;
    /// perf/bank_template: [`Self::publish_ranked`] that hands the completed events the new demand
    /// drops (stale prepared windows with their payload pins) to the caller in `stale` instead of
    /// freeing them under the driver lock. Default: plain publish (nothing handed back).
    fn publish_ranked_deferred(&mut self, sequence: u64, requests: Vec<(RequestedWindow, u64)>, stale: &mut Vec<Event>) -> Result<()> {
        let _ = stale;
        self.publish_ranked(sequence, requests)
    }
    /// bank_template pubwait: where the last demand publish spent its time (diagnostic only).
    /// Default: not measured.
    fn last_publish_timing(&self) -> Option<PublishTiming> {
        None
    }
    fn poll(&mut self) -> Result<Option<Event>>;
    fn desired(&self) -> Result<Vec<(Window, Priority)>>;
    fn request_again(&mut self, key: &str) -> Result<()>;
    fn workers_online(&self) -> Result<usize>;
    fn shutdown(self: Box<Self>) -> Result<()>;
}
/// bank_template pubwait: split of one [`GeneratedDriver::publish_ranked_deferred`] call (wall ms).
/// `hash_ms`: row size + demand hash before the lock (`hashed` rows not served by the memo);
/// `lock_wait_ms`: waiting for the driver state lock; `locked_ms`: work under it, of which
/// `authority_ms` is the authority snapshot publish (its own gate lock) plus the tickets.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PublishTiming {
    pub rows: usize,
    pub hashed: usize,
    pub hash_ms: f64,
    pub lock_wait_ms: f64,
    pub locked_ms: f64,
    pub authority_ms: f64,
    /// bank_template: CPU time the publishing thread actually ran during the whole call (thread cycle
    /// counter at the TSC rate); `None` when unavailable (first publish of the process while the
    /// rate is calibrated, or no cycle counter). Much less than the wall time = the thread was
    /// preempted or blocked (scheduler, heap lock, page faults), not working.
    pub run_ms: Option<f64>,
    /// stream-row-limit 1210: bytes the snapshot charged against `Limits::total_row_bytes`
    /// (catalogued rows at [`demand_reference_bytes`], other rows at their serialized length).
    pub charged_bytes: usize,
    /// stream-row-limit 1210: serialized length of the demanded rows the world catalogue owns
    /// (diagnostic only; held once by the catalogue, referenced by the snapshot).
    pub catalogued_bytes: usize,
}
/// stream-row-limit 1210: what a demand row that is the world catalogue's own row (the same
/// shared `Arc<Value>`, or an equal one) costs a demand snapshot. The snapshot holds a reference
/// to the catalogued row, its key and its 32-byte demand content hash; the row JSON is admitted,
/// sized and hashed once off the frame thread at catalogue admission and never copied or
/// re-serialized by a publish. Charging the full JSON (the bankDraws/foliageDraws provenance,
/// measured up to 1.7 MiB per dense window, 25-30 MiB for the 64 windows of every Pandemonium
/// Fortress plan and up to 45 MiB for the 64 largest Kurast windows: `stream_rows`) let a
/// demand exceed the 16 MiB bound and fail the frame in the Pandemonium Fortress gate plan. Rows the catalogue does
/// not own keep their serialized length (they also never prepare: see `GeneratedValidator::catalogued`).
pub const fn demand_reference_bytes(key_len: usize) -> usize {
    key_len + 32 + 3 * std::mem::size_of::<usize>()
}
/// Cycles the calling thread has run (QueryThreadCycleTime), if available.
fn thread_cycles() -> Option<u64> {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> isize;
            fn QueryThreadCycleTime(thread: isize, cycles: *mut u64) -> i32;
        }
        let mut c = 0u64;
        // SAFETY: documented Win32 calls; the pseudo handle needs no close.
        (unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut c) } != 0).then_some(c)
    }
    #[cfg(not(windows))]
    {
        None
    }
}
/// Time-stamp counter (the rate thread cycles are counted at on current x86-64 Windows).
fn tsc() -> Option<u64> {
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: RDTSC has no preconditions on x86-64.
        Some(unsafe { std::arch::x86_64::_rdtsc() })
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        None
    }
}
/// TSC ticks per millisecond, from the first call's (TSC, instant) to now (no busy wait);
/// `None` until at least 100 ms have passed since the first call.
fn tsc_per_ms() -> Option<f64> {
    static BASE: std::sync::OnceLock<Option<(u64, Instant)>> = std::sync::OnceLock::new();
    let (t0, i0) = (*BASE.get_or_init(|| tsc().map(|t| (t, Instant::now()))))?;
    let dt = i0.elapsed().as_secs_f64() * 1e3;
    (dt >= 100.0).then(|| tsc().map(|t| t.wrapping_sub(t0) as f64 / dt)).flatten()
}
fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}
impl WindowDriver for rt::Driver {
    fn publish_ranked(&mut self, sequence: u64, requests: Vec<(RequestedWindow, u64)>) -> Result<()> {
        rt::Driver::publish_ranked(self, sequence, requests)
    }
    fn poll(&mut self) -> Result<Option<Event>> {
        rt::Driver::poll(self)
    }
    fn desired(&self) -> Result<Vec<(Window, Priority)>> {
        rt::Driver::desired(self)
    }
    fn request_again(&mut self, key: &str) -> Result<()> {
        rt::Driver::request_again(self, key)
    }
    fn workers_online(&self) -> Result<usize> {
        rt::Driver::workers_online(self)
    }
    fn shutdown(self: Box<Self>) -> Result<()> {
        rt::Driver::shutdown(*self)
    }
}

fn check_limits(l: Limits) -> Result<()> {
    if l.windows == 0 || l.windows > 4096 || l.completed == 0 || l.completed > l.windows
        || l.total_row_bytes == 0 || l.total_row_bytes > 16 * 1024 * 1024
    {
        return Err(Error::Invalid("bounded queue/row limits"));
    }
    Ok(())
}

#[derive(Clone)]
struct Job {
    key: String,
    row: Arc<Value>,
    content: [u8; 32],
    priority: Priority,
    rank: u64,
    ticket: Ticket,
}
struct State {
    stopping: bool,
    workers_online: usize,
    fatal: Option<String>,
    desired: BTreeMap<String, Job>,
    pending: BTreeMap<String, Job>,
    active: Vec<Job>,
    delivered: BTreeMap<String, [u8; 32]>,
    completed: VecDeque<Event>,
}
struct Shared {
    state: Mutex<State>,
    wake: Arc<Condvar>,
}
impl Shared {
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, State>> {
        self.state.lock().map_err(|_| Error::Poisoned)
    }
}

pub struct GeneratedDriver {
    authority: Arc<Authority>,
    validator: GeneratedValidator,
    limits: Limits,
    sequence: u64,
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
    retired: bool,
    /// perf/bank_template: per demanded key, the last published row with its serialized size and
    /// demand content hash. A republish of an equal row reuses both (a deep equality walk, no
    /// serialization, no SHA-256); the hash is a pure function of (world, key, row).
    /// stream-row-limit 1210: the last flag says the row is the world catalogue's own row.
    row_memo: BTreeMap<String, (Arc<Value>, usize, [u8; 32], bool)>,
    desired_cache: Vec<(Window, Priority)>,
    last_timing: Option<PublishTiming>,
}
impl GeneratedDriver {
    /// `workers` independent preparation threads (1..=16) over the world's
    /// single source epoch. This driver must be the epoch's only publisher.
    pub fn start(world: &GeneratedWorld, workers: usize, limits: Limits) -> Result<Self> {
        check_limits(limits)?;
        if workers == 0 || workers > 16 {
            return Err(Error::Invalid("bounded source worker count"));
        }
        let authority = world.authority();
        let validator = world.validator();
        authority.source().check()?;
        let wake = Arc::new(Condvar::new());
        d2r_assets::mem_hooks::register_idle_condvar(&wake);
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                stopping: false, workers_online: 0, fatal: None, desired: BTreeMap::new(),
                pending: BTreeMap::new(), active: Vec::new(), delivered: BTreeMap::new(), completed: VecDeque::new(),
            }),
            wake,
        });
        let mut driver = Self { authority, validator, limits, sequence: 0, shared, workers: Vec::new(), retired: false, row_memo: BTreeMap::new(), desired_cache: Vec::new(), last_timing: None };
        for index in 0..workers {
            let s = driver.shared.clone();
            let a = driver.authority.clone();
            let v = driver.validator.clone();
            let resolver = world.content();
            let launch = thread::Builder::new().name(format!("d2r-map-generated-{index}"))
                .spawn(move || worker(index, s, a, v, resolver, limits));
            driver.register_worker(launch)?;
        }
        let _ = tsc_per_ms(); // bank_template: start the TSC rate baseline (run_ms) at driver start
        Ok(driver)
    }

    fn register_worker(&mut self, launch: std::io::Result<JoinHandle<()>>) -> Result<()> {
        match launch {
            Ok(worker) => { self.workers.push(worker); Ok(()) }
            Err(e) => {
                // A partially started pool has never published a demand snapshot.
                let message = match self.retire(false) {
                    Ok(()) => e.to_string(),
                    Err(join) => format!("{e}; {join}"),
                };
                Err(Error::Worker(message))
            }
        }
    }
    pub fn publish(&mut self, sequence: u64, requests: Vec<RequestedWindow>) -> Result<()> {
        self.publish_ranked(sequence, requests.into_iter().map(|r| (r, 0)).collect())
    }
    /// Complete prioritized demand snapshot (same contract as the pinned driver).
    pub fn publish_ranked(&mut self, sequence: u64, requests: Vec<(RequestedWindow, u64)>) -> Result<()> {
        let mut stale = Vec::new();
        let r = self.publish_ranked_deferred(sequence, requests, &mut stale);
        drop(stale); // after the driver lock is released
        r
    }
    /// perf/bank_template: see [`WindowDriver::publish_ranked_deferred`].
    pub fn publish_ranked_deferred(&mut self, sequence: u64, requests: Vec<(RequestedWindow, u64)>, stale: &mut Vec<Event>) -> Result<()> {
        if sequence <= self.sequence {
            return Err(Error::Authority(crate::authority::Error::Stale));
        }
        if requests.len() > self.limits.windows {
            return Err(Error::Invalid("demand window bound"));
        }
        let t_hash = Instant::now();
        let c0 = thread_cycles();
        let mut timing = PublishTiming { rows: requests.len(), ..PublishTiming::default() };
        let mut desired = BTreeMap::new();
        let mut content = BTreeMap::new();
        let mut bytes = 0usize;
        for (request, rank) in requests {
            if request.key.is_empty() || request.key.len() > 512 || content.contains_key(&request.key) {
                return Err(Error::Invalid("unique bounded demand key"));
            }
            let (len, hash, catalogued) = match self.row_memo.get(&request.key) {
                // bank_template: the same Arc is a pointer compare; an equal copy still compares deeply.
                Some((row, len, hash, catalogued)) if Arc::ptr_eq(row, &request.row) || *row == request.row => (*len, *hash, *catalogued),
                _ => {
                    let (len, hash, catalogued) = if super::validate::demand_row_memo_on() {
                        if let Some((len, hash)) = self.validator.cached_demand_memo(&request.key, &request.row) {
                            (len, hash, true)
                        } else {
                            timing.hashed += 1;
                            let (len, hash) = self.validator.demand_len_and_content(&request.key, &request.row)?;
                            (len, hash, self.validator.is_catalogued(&request.key, &request.row))
                        }
                    } else {
                        timing.hashed += 1;
                        let len = super::validate::json_len(&request.row)?;
                        let hash = self.validator.demand_content(&request.key, &request.row)?;
                        (len, hash, self.validator.is_catalogued(&request.key, &request.row))
                    };
                    self.row_memo.insert(request.key.clone(), (request.row.clone(), len, hash, catalogued));
                    (len, hash, catalogued)
                }
            };
            // stream-row-limit 1210: a catalogued row is a reference in the snapshot, not a copy.
            let charged = if catalogued {
                timing.catalogued_bytes = timing.catalogued_bytes.saturating_add(len);
                demand_reference_bytes(request.key.len())
            } else {
                len
            };
            bytes = bytes.checked_add(charged).ok_or(Error::Invalid("row metadata overflow"))?;
            if bytes > self.limits.total_row_bytes {
                return Err(Error::Invalid("row metadata bound"));
            }
            content.insert(request.key.clone(), hash);
            desired.insert(request.key, (request.row, request.priority, rank, hash));
        }
        timing.charged_bytes = bytes;
        timing.hash_ms = ms(t_hash.elapsed());
        let t_wait = Instant::now();
        let mut state = self.shared.lock()?;
        let t_locked = Instant::now();
        timing.lock_wait_ms = ms(t_locked - t_wait);
        if state.stopping {
            return Err(Error::Invalid("driver stopping"));
        }
        if let Some(e) = &state.fatal {
            return Err(Error::Worker(e.clone()));
        }
        let mut jobs = BTreeMap::new();
        let fast_demand = super::world::demand_fast_on();
        if fast_demand {
            let mut tickets = self.authority.publish_with_tickets(sequence, content)?;
            for (key, (row, priority, rank, content)) in desired {
                let ticket = tickets.remove(&key).ok_or(Error::Authority(crate::authority::Error::Revoked))?;
                jobs.insert(key.clone(), Job { key, row, content, priority, rank, ticket });
            }
        } else {
            self.authority.publish(sequence, content)?;
            for (key, (row, priority, rank, content)) in desired {
                let ticket = self.authority.ticket(&key)?;
                jobs.insert(key.clone(), Job { key, row, content, priority, rank, ticket });
            }
        }
        timing.authority_ms = ms(t_locked.elapsed());
        state.pending.retain(|k, j| jobs.get(k).is_some_and(|n| n.content == j.content));
        state.delivered.retain(|k, h| jobs.get(k).is_some_and(|n| n.content == *h));
        for e in std::mem::take(&mut state.completed) {
            let keep = match &e {
                Event::Prepared(h) => jobs.get(&h.window().key).is_some_and(|n| n.content == h.window().content),
                _ => false,
            };
            if keep { state.completed.push_back(e) } else { stale.push(e) }
        }
        for (key, job) in &jobs {
            let active = state.active.iter().any(|j| {
                j.key == *key && j.content == job.content && self.authority.source().check_ticket(&j.ticket).is_ok()
            });
            if !active && !state.delivered.contains_key(key) {
                state.pending.insert(key.clone(), job.clone());
            }
        }
        self.row_memo.retain(|k, _| jobs.contains_key(k));
        if fast_demand {
            self.desired_cache = jobs
                .values()
                .map(|j| (Window { key: j.key.clone(), content: j.content }, j.priority))
                .collect();
        }
        state.desired = jobs;
        self.sequence = sequence;
        self.shared.wake.notify_all();
        timing.locked_ms = ms(t_locked.elapsed());
        timing.run_ms = match (c0, thread_cycles(), tsc_per_ms()) {
            (Some(a), Some(b), Some(r)) if r > 0.0 => Some(b.wrapping_sub(a) as f64 / r),
            _ => None,
        };
        self.last_timing = Some(timing);
        Ok(())
    }
    /// bank_template pubwait: the split of the last successful publish.
    pub fn last_publish_timing(&self) -> Option<PublishTiming> {
        self.last_timing
    }
    /// Nonblocking; None also covers a momentarily busy queue gate.
    pub fn poll(&mut self) -> Result<Option<Event>> {
        let mut state = match self.shared.state.try_lock() {
            Ok(s) => s,
            Err(std::sync::TryLockError::WouldBlock) => return Ok(None),
            Err(_) => return Err(Error::Poisoned),
        };
        let result = state.completed.pop_front();
        self.shared.wake.notify_all();
        if result.is_none() {
            if let Some(e) = &state.fatal {
                return Err(Error::Worker(e.clone()));
            }
        }
        Ok(result)
    }
    pub fn desired(&self) -> Result<Vec<(Window, Priority)>> {
        if super::world::demand_fast_on() {
            return Ok(self.desired_cache.clone());
        }
        Ok(self.shared.lock()?.desired.values()
            .map(|j| (Window { key: j.key.clone(), content: j.content }, j.priority))
            .collect())
    }
    pub fn request_again(&mut self, key: &str) -> Result<()> {
        let mut state = self.shared.lock()?;
        let job = state.desired.get(key).ok_or(Error::Invalid("not demanded"))?.clone();
        self.authority.source().check_ticket(&job.ticket)?;
        if state.active.iter().any(|j| j.key == key) {
            return Err(Error::Invalid("already preparing"));
        }
        state.delivered.remove(key);
        state.pending.insert(key.into(), job);
        self.shared.wake.notify_all();
        Ok(())
    }
    pub fn workers_online(&self) -> Result<usize> {
        let state = self.shared.lock()?;
        if let Some(e) = &state.fatal {
            return Err(Error::Worker(e.clone()));
        }
        Ok(state.workers_online)
    }
    pub fn worker_count(&self) -> usize {
        self.workers.len()
    }
    pub fn shutdown(mut self) -> Result<()> {
        self.stop()
    }
    fn stop(&mut self) -> Result<()> {
        self.retire(true)
    }

    fn retire(&mut self, revoke: bool) -> Result<()> {
        if self.retired { return Ok(()); }
        let mut errors = Vec::new();
        {
            let mut s = self.shared.state.lock().unwrap_or_else(|e| {
                errors.push("source worker state poisoned".to_owned());
                e.into_inner()
            });
            s.stopping = true;
            s.pending.clear();
            s.desired.clear();
            self.desired_cache.clear();
            self.shared.wake.notify_all();
        }
        if revoke {
            match self.sequence.checked_add(1) {
                Some(next) => match self.authority.publish(next, BTreeMap::new()) {
                    Ok(()) => self.sequence = next,
                    Err(e) => errors.push(format!("revoke source demand: {e}")),
                },
                None => errors.push("revoke source demand: sequence exhausted".to_owned()),
            }
        }
        for worker in self.workers.drain(..) {
            let name = worker.thread().name().unwrap_or("source worker").to_owned();
            if worker.join().is_err() { errors.push(format!("{name}: join panic")); }
        }
        let state = self.shared.state.lock().unwrap_or_else(|e| {
            if errors.iter().all(|s| s != "source worker state poisoned") {
                errors.push("source worker state poisoned".to_owned());
            }
            e.into_inner()
        });
        if let Some(e) = &state.fatal { errors.push(e.clone()); }
        self.retired = true;
        if errors.is_empty() { Ok(()) } else { Err(Error::Worker(errors.join("; "))) }
    }
}
impl Drop for GeneratedDriver {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}
impl WindowDriver for GeneratedDriver {
    fn publish_ranked(&mut self, sequence: u64, requests: Vec<(RequestedWindow, u64)>) -> Result<()> {
        GeneratedDriver::publish_ranked(self, sequence, requests)
    }
    fn publish_ranked_deferred(&mut self, sequence: u64, requests: Vec<(RequestedWindow, u64)>, stale: &mut Vec<Event>) -> Result<()> {
        GeneratedDriver::publish_ranked_deferred(self, sequence, requests, stale)
    }
    fn last_publish_timing(&self) -> Option<PublishTiming> {
        GeneratedDriver::last_publish_timing(self)
    }
    fn poll(&mut self) -> Result<Option<Event>> {
        GeneratedDriver::poll(self)
    }
    fn desired(&self) -> Result<Vec<(Window, Priority)>> {
        GeneratedDriver::desired(self)
    }
    fn request_again(&mut self, key: &str) -> Result<()> {
        GeneratedDriver::request_again(self, key)
    }
    fn workers_online(&self) -> Result<usize> {
        GeneratedDriver::workers_online(self)
    }
    fn shutdown(self: Box<Self>) -> Result<()> {
        GeneratedDriver::shutdown(*self)
    }
}

fn worker(index: usize, s: Arc<Shared>, a: Arc<Authority>, v: GeneratedValidator, resolver: ContentStore, limits: Limits) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
        let mut resolver = resolver;
        {
            let mut st = s.lock()?;
            st.workers_online += 1;
            s.wake.notify_all();
        }
        let mut my_epoch = d2r_assets::mem_hooks::collect_epoch();
        loop {
            let job = {
                let mut st = s.lock()?;
                loop {
                    if st.stopping {
                        break None;
                    }
                    if !st.pending.is_empty() && st.completed.len() < limits.completed {
                        let key = st.pending.values().min_by_key(|j| (j.priority, j.rank, j.key.as_str())).unwrap().key.clone();
                        let job = st.pending.remove(&key).unwrap();
                        st.active.push(job.clone());
                        break Some(job);
                    }
                    let cur = d2r_assets::mem_hooks::collect_epoch();
                    if cur != my_epoch {
                        my_epoch = cur;
                        drop(st);
                        d2r_assets::mem_hooks::collect_current_thread();
                        st = s.lock()?;
                        continue;
                    }
                    st = s.wake.wait(st).map_err(|_| Error::Poisoned)?;
                }
            };
            let Some(job) = job else { break };
            let started = Instant::now();
            let result = prepare(&a, &v, &mut resolver, &job);
            let mut st = s.lock()?;
            if let Some(i) = st.active.iter().position(|j| j.key == job.key && j.content == job.content) {
                st.active.swap_remove(i);
            }
            let current = st.desired.get(&job.key).is_some_and(|j| j.content == job.content)
                && a.source().check_ticket(&job.ticket).is_ok();
            if st.stopping {
                break;
            }
            let event = if !current {
                Event::Stale { key: job.key.clone() }
            } else {
                match result {
                    Ok((prepared, journal_wall)) => Event::Prepared(PreparedHandoff {
                        window: Window { key: job.key.clone(), content: job.content },
                        prepared,
                        preparation_wall: started.elapsed(),
                        journal_wall,
                        worker: index,
                    }),
                    Err(error) => Event::Failed { key: job.key.clone(), error },
                }
            };
            if current {
                st.delivered.insert(job.key, job.content);
            }
            st.completed.push_back(event);
            s.wake.notify_all();
        }
        Ok(())
    }));
    let failure = match result {
        Ok(Ok(())) => None,
        Ok(Err(e)) => Some(e.to_string()),
        Err(_) => Some("generated source worker panic; publication withheld".into()),
    };
    if let Ok(mut st) = s.state.lock() {
        if st.fatal.is_none() {
            st.fatal = failure;
        }
        st.workers_online = st.workers_online.saturating_sub(1);
        s.wake.notify_all();
    }
}

/// Validation share (`journal_wall` in the handoff) then renderer parsing.
fn prepare(a: &Authority, v: &GeneratedValidator, resolver: &mut ContentStore, job: &Job) -> Result<(RendererPrepared, Duration)> {
    let started = Instant::now();
    let source = a.source();
    source.check_ticket(&job.ticket)?;
    let sequence = if super::validate::demand_row_memo_on() {
        v.catalogued_arc(&job.key, &job.row)?
    } else {
        v.catalogued(&job.key, &job.row)?
    };
    struct Current<'a> {
        source: &'a crate::authority::SourceCapability,
        ticket: &'a Ticket,
        inner: &'a mut ContentStore,
    }
    impl Resolver for Current<'_> {
        fn resolve(&mut self, r: &Reference) -> encoded::Result<Snapshot> {
            self.source.check_ticket(self.ticket)?;
            let value = self.inner.resolve(r)?;
            self.source.check_ticket(self.ticket)?;
            Ok(value)
        }
    }
    let graph = if super::validate::prep_par_validate_on() {
        v.validate_arc(resolver, &job.key, &job.row, &job.ticket)?
    } else {
        let mut current = Current { source: &source, ticket: &job.ticket, inner: resolver };
        v.validate(&mut current, &job.key, &job.row, Some(&job.ticket))?
    };
    let ready = ReadyWindow { graph, content: job.content, catalog_sequence: sequence };
    ready.for_demand(&job.ticket)?;
    let wall = started.elapsed();
    Ok((renderer_prep::prepare_renderer(ready, job.ticket.clone())?, wall))
}
