//! CPU scheduling only. Existing d2r-map authority, journal, leases and renderer
//! admission MUST still validate every action. A Work is not a publication permit.
use std::{collections::{BTreeMap, BTreeSet}, sync::Arc};
pub const FRAME_NS: u64 = 16_666_666;
pub type Id = [u8; 32];
pub type GuardFailure = Arc<dyn std::error::Error + Send + Sync>;
pub trait DemandGuard: Send + Sync {
    fn check(&self) -> Result<(), GuardFailure>;
    fn current(&self) -> bool { self.check().is_ok() }
}
pub type Lease = Arc<dyn DemandGuard>;
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Priority { Current, Blocked, Forecast, Safety }
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Window { pub key: String, pub content: Id }
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Spec {
    /// Typed immutable asset identity including format/shape/payload, not pathname.
    pub id: Id,
    /// Planning reservation only; real Domain::reserve remains mandatory.
    pub resident_bytes: u64,
    pub prepare_bytes: u64,
    pub upload_bytes: u64,
    /// Observed conservative estimate per bounded chunk, not a hard deadline.
    pub chunk_estimate_ns: u64,
}
#[derive(Clone)]
pub struct Demand { pub window: Window, pub priority: Priority, pub assets: Vec<Spec>, pub lease: Lease }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stage { Prepare, Upload }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum State { Queued, Running(u64), WaitingFence(u64), Resident, Retiring(u64) }
struct Asset { spec: Spec, refs: BTreeSet<Window>, prepared: u64, uploaded: u64, state: State, last_used: u64, retained: Option<Lease> }
#[derive(Clone, Copy, Debug)]
pub struct Limits { pub max_assets: usize, pub max_windows: usize, pub memory_bytes: u64, pub chunk_bytes: u64, pub max_inflight: usize }
#[derive(Debug)]
pub enum Error { Invalid, Stale, Budget, IdentityRebound, Unknown, WrongOperation, FenceRequired, Guard(GuardFailure) }
impl PartialEq for Error { fn eq(&self,other:&Self)->bool { match(self,other) { (Self::Guard(a),Self::Guard(b))=>Arc::ptr_eq(a,b),_=>std::mem::discriminant(self)==std::mem::discriminant(other) } } }
impl Eq for Error {}
/// Retains the caller's actual source/ticket owner while work is running.
pub struct Work { pub operation: u64, pub source_epoch: Id, pub asset: Id, pub stage: Stage, pub offset: u64, pub bytes: u64, pub lease: Lease }
struct Flight { asset: Id, stage: Stage, offset: u64, bytes: u64, _lease: Lease }
pub struct Scheduler {
    epoch: Id, sequence: u64, limits: Limits, next: u64,
    windows: BTreeMap<Window, Demand>, assets: BTreeMap<Id, Asset>, flights: BTreeMap<u64, Flight>, bytes: u64,
}
impl Scheduler {
    pub fn new(epoch: Id, limits: Limits) -> Result<Self, Error> {
        if limits.max_assets == 0 || limits.max_windows == 0 || limits.memory_bytes == 0 || limits.chunk_bytes == 0 || limits.max_inflight == 0 { return Err(Error::Invalid); }
        Ok(Self { epoch, sequence: 0, limits, next: 1, windows: BTreeMap::new(), assets: BTreeMap::new(), flights: BTreeMap::new(), bytes: 0 })
    }
    /// Complete demand snapshot. Same content keeps reusable work; withdrawal
    /// removes demand but cannot free pending/submitted owners or reservations.
    pub fn demand(&mut self, epoch: Id, sequence: u64, all: Vec<Demand>) -> Result<(), Error> {
        if epoch != self.epoch || sequence <= self.sequence { return Err(Error::Stale); }
        if all.len() > self.limits.max_windows { return Err(Error::Budget); }
        let mut windows = BTreeMap::new(); let mut specs = BTreeMap::new(); let mut keys=BTreeSet::new();
        for d in all {
            d.lease.check().map_err(Error::Guard)?;
            if d.window.key.is_empty() || d.assets.is_empty() || !keys.insert(d.window.key.clone()) { return Err(Error::Invalid); }
            let mut seen = BTreeSet::new();
            for s in &d.assets {
                if s.resident_bytes == 0 || s.prepare_bytes == 0 || s.upload_bytes == 0 || s.chunk_estimate_ns == 0 || !seen.insert(s.id) { return Err(Error::Invalid); }
                if let Some(old) = self.assets.get(&s.id) { if old.spec != *s || matches!(old.state, State::Retiring(_)) { return Err(Error::IdentityRebound); } }
                if let Some(old) = specs.insert(s.id, s.clone()) { if old != *s { return Err(Error::IdentityRebound); } }
            }
            windows.insert(d.window.clone(), d);
        }
        let new: Vec<_> = specs.values().filter(|s| !self.assets.contains_key(&s.id)).cloned().collect();
        let mut bytes = self.bytes;
        for s in &new { bytes = bytes.checked_add(s.resident_bytes).ok_or(Error::Budget)?; }
        if bytes > self.limits.memory_bytes || self.assets.len().checked_add(new.len()).ok_or(Error::Budget)? > self.limits.max_assets { return Err(Error::Budget); }
        // Nothing before this point mutates the live planner.
        for a in self.assets.values_mut() { a.refs.clear(); }
        for s in new { self.assets.insert(s.id, Asset { spec: s, refs: BTreeSet::new(), prepared: 0, uploaded: 0, state: State::Queued, last_used: sequence, retained: None }); }
        for d in windows.values() { for s in &d.assets { let a = self.assets.get_mut(&s.id).unwrap(); a.refs.insert(d.window.clone()); a.last_used = sequence; } }
        self.windows = windows; self.sequence = sequence; self.bytes = bytes; Ok(())
    }
    /// Dispatch only a bounded chunk; never executes IO/decode/GPU work here.
    /// Call on separate worker queues for Prepare vs render-thread Upload.
    /// elapsed_ns must be sampled immediately before dispatch, AFTER logging.
    pub fn dispatch(&mut self, stage: Stage, elapsed_ns: u64, allowance_ns: u64, byte_allowance: u64) -> Option<Work> {
        if self.flights.len() >= self.limits.max_inflight || allowance_ns == 0 || byte_allowance == 0 { return None; }
        let slack = if stage == Stage::Upload { FRAME_NS.checked_sub(elapsed_ns)?.min(allowance_ns) } else { allowance_ns };
        let best = self.assets.iter().filter_map(|(id, a)| {
            if a.state != State::Queued || a.refs.is_empty() || a.spec.chunk_estimate_ns > slack { return None; }
            let actual_stage = if a.prepared < a.spec.prepare_bytes { Stage::Prepare } else { Stage::Upload };
            if actual_stage != stage { return None; }
            let p = a.refs.iter().filter_map(|w| self.windows.get(w)).filter(|d| d.lease.current()).map(|d| d.priority).min()?;
            Some((p, a.last_used, *id))
        }).min()?;
        let a = self.assets.get_mut(&best.2)?;
        let offset = if stage == Stage::Prepare { a.prepared } else { a.uploaded };
        let total = if stage == Stage::Prepare { a.spec.prepare_bytes } else { a.spec.upload_bytes };
        let bytes = (total - offset).min(self.limits.chunk_bytes).min(byte_allowance);
        let lease = a.refs.iter().filter_map(|w| self.windows.get(w)).filter(|d| d.lease.current()).min_by_key(|d| d.priority)?.lease.clone();
        if a.retained.is_none() { a.retained=Some(lease.clone()); }
        let op = self.next; self.next = self.next.checked_add(1)?; a.state = State::Running(op);
        self.flights.insert(op, Flight { asset: best.2, stage, offset, bytes, _lease: lease.clone() });
        Some(Work { operation: op, source_epoch: self.epoch, asset: best.2, stage, offset, bytes, lease })
    }
    /// Success means the actual bounded CPU operation completed; Upload requires
    /// its actual submission-fence value. Residency is not granted until poll.
    pub fn complete(&mut self, w: &Work, fence: Option<u64>) -> Result<(), Error> {
        if w.source_epoch != self.epoch { return Err(Error::Stale); }
        let f = self.flights.get(&w.operation).ok_or(Error::WrongOperation)?;
        if (f.asset, f.stage, f.offset, f.bytes) != (w.asset, w.stage, w.offset, w.bytes) { return Err(Error::WrongOperation); }
        if w.stage == Stage::Upload && fence.is_none_or(|n| n == 0) { return Err(Error::FenceRequired); }
        let current = f._lease.check();
        let a = self.assets.get_mut(&w.asset).ok_or(Error::Unknown)?;
        if a.state != State::Running(w.operation) { return Err(Error::WrongOperation); }
        if w.stage == Stage::Prepare { a.prepared += w.bytes; a.state = State::Queued; }
        else { a.uploaded += w.bytes; a.state = State::WaitingFence(fence.unwrap()); }
        self.flights.remove(&w.operation); current.map_err(Error::Guard)
    }
    /// Called only after real operation drainage is known. No release-on-timeout.
    pub fn fail_drained(&mut self, w: &Work) -> Result<(), Error> {
        let f = self.flights.get(&w.operation).ok_or(Error::WrongOperation)?;
        if w.source_epoch != self.epoch || (f.asset,f.stage,f.offset,f.bytes)!=(w.asset,w.stage,w.offset,w.bytes) { return Err(Error::WrongOperation); }
        self.assets.get_mut(&w.asset).ok_or(Error::Unknown)?.state = State::Queued;
        self.flights.remove(&w.operation); Ok(())
    }
    /// ONE scheduler instance owns ONE actual device/queue/fence timeline. The
    /// adapter must supply completed values from that same timeline, never a
    /// different queue or device-generation; this CPU planner cannot query GPU.
    pub fn poll_fence(&mut self, completed: u64) {
        for a in self.assets.values_mut() { if let State::WaitingFence(n) = a.state { if n <= completed { a.state = if a.uploaded == a.spec.upload_bytes { State::Resident } else { State::Queued }; } } }
    }
    pub fn check_window(&self,w:&Window)->Result<(),Error>{ self.windows.get(w).ok_or(Error::Unknown)?.lease.check().map_err(Error::Guard) }
    pub fn ready(&self, w: &Window) -> bool {
        self.windows.get(w).is_some_and(|d| d.lease.current() && d.assets.iter().all(|s| self.assets.get(&s.id).is_some_and(|a| a.state == State::Resident)))
    }
    /// Covered old view remains displayed until every new required window is
    /// actually ready; caller still checks source ticket and renderer coverage.
    pub fn transition_ready(&self) -> bool {
        let required: Vec<_> = self.windows.values().filter(|d| d.priority <= Priority::Blocked).collect();
        !required.is_empty() && required.iter().all(|d| self.ready(&d.window))
    }
    /// Two-phase LRU eviction. Actual owner retires resources and acknowledges;
    /// reservation is NOT made available just because this method chose a victim.
    pub fn begin_eviction(&mut self) -> Option<(Id, u64)> {
        let (_, id) = self.assets.iter().filter(|(_,a)| a.refs.is_empty() && matches!(a.state, State::Queued | State::Resident)).map(|(id,a)| (a.last_used,*id)).min()?;
        let op = self.next; self.next = self.next.checked_add(1)?; self.assets.get_mut(&id)?.state = State::Retiring(op); Some((id,op))
    }
    pub fn eviction_drained(&mut self, id: Id, operation: u64) -> Result<(), Error> {
        let a = self.assets.get(&id).ok_or(Error::Unknown)?;
        if a.state != State::Retiring(operation) || !a.refs.is_empty() { return Err(Error::WrongOperation); }
        self.bytes -= a.spec.resident_bytes; self.assets.remove(&id); Ok(())
    }
    pub fn reserved_bytes(&self) -> u64 { self.bytes }
    pub fn asset_count(&self) -> usize { self.assets.len() }
    pub fn inflight(&self) -> usize { self.flights.len() }
}

/// Fixed-grid lookahead, preserving the entire supplied visible footprint.
/// Coordinates/ranges must originate from the existing camera/MapSpec producer.
pub fn lookahead(visible: &[(i32,i32)], delta: (i32,i32), steps: u32, safety: u32, maximum: usize) -> Result<BTreeMap<(i32,i32),Priority>, Error> {
    if visible.is_empty() || steps > 32 || safety > 4 || maximum == 0 { return Err(Error::Invalid); }
    let mut out = BTreeMap::new();
    for &(x,z) in visible { out.insert((x,z), Priority::Current); }
    if out.len() > maximum { return Err(Error::Budget); }
    // Each whole predicted footprint is admitted atomically, never a chopped view.
    for step in 1..=steps {
        let mut candidate = out.clone();
        for &(x,z) in visible {
            let px = x.checked_add(delta.0.checked_mul(step as i32).ok_or(Error::Invalid)?).ok_or(Error::Invalid)?;
            let pz = z.checked_add(delta.1.checked_mul(step as i32).ok_or(Error::Invalid)?).ok_or(Error::Invalid)?;
            candidate.entry((px,pz)).or_insert(Priority::Forecast);
        }
        if candidate.len() > maximum { break; } out = candidate;
    }
    let path: Vec<_> = out.keys().copied().collect();
    for (x,z) in path { for dx in -(safety as i32)..=safety as i32 { for dz in -(safety as i32)..=safety as i32 {
        let k=(x.checked_add(dx).ok_or(Error::Invalid)?,z.checked_add(dz).ok_or(Error::Invalid)?);
        if out.len() < maximum { out.entry(k).or_insert(Priority::Safety); }
    } } }
    Ok(out)
}

/// Bounded actual frame samples. No synthetic run may be labelled runtime FPS.
pub struct FrameTimes { samples: Vec<u64>, maximum_samples: usize, dropped: u64 }
#[derive(Debug, Eq, PartialEq)]
pub struct Summary { pub count: usize, pub p50_ns: u64, pub p95_ns: u64, pub p99_ns: u64, pub worst_ns: u64, pub over_60fps_budget: usize, pub dropped: u64 }
impl FrameTimes {
    pub fn new(maximum_samples: usize) -> Result<Self, Error> { if maximum_samples == 0 { Err(Error::Invalid) } else { Ok(Self { samples: Vec::new(), maximum_samples, dropped: 0 }) } }
    pub fn record(&mut self, actual_wall_ns: u64) { if self.samples.len() < self.maximum_samples { self.samples.push(actual_wall_ns); } else { self.dropped += 1; } }
    pub fn summary(&self) -> Option<Summary> {
        let mut s=self.samples.clone();s.sort_unstable();if s.is_empty(){return None;}
        let q=|percent:usize|s[(s.len()*percent).div_ceil(100).saturating_sub(1)];
        Some(Summary{count:s.len(),p50_ns:q(50),p95_ns:q(95),p99_ns:q(99),worst_ns:*s.last().unwrap(),over_60fps_budget:s.iter().filter(|&&n|n>FRAME_NS).count(),dropped:self.dropped})
    }
}
