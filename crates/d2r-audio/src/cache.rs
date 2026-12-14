//! Blocking loader-thread cache. Never call from an audio callback or while
//! holding a world lock. Loading does not grant source authority or start audio.
//!
//! Ready entries are weak: an asset/bank owner keeps its returned Arc alive to
//! keep data warm. Active voices retain their own Arcs. Expired metadata may be
//! pruned; live/in-flight entries are never evicted to trigger duplicate work.
use crate::{decode::{self, Pcm}, prepare::{Clip, PitchPolicy}, Error};
use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{Arc, Condvar, Mutex, MutexGuard, Weak, atomic::{AtomicU64, Ordering}},
};

/// This profile names the existing full-frame FLAC/WAVE float32 decoder. It
/// does not broaden formats, alter channel handling or change numerical policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DecodeProfile { OriginalFloat32V1 }

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SourceIdentity {
    namespace: String,
    original_path: String,
    sha256: String,
    profile: DecodeProfile,
}
impl SourceIdentity {
    pub fn new(namespace: &str, original_path: &str, sha256: &str, profile: DecodeProfile) -> Result<Self, CacheError> {
        let valid = |s: &str| !s.is_empty() && s.len() <= 4096 && !s.chars().any(char::is_control);
        if !valid(namespace) || !valid(original_path) || sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(CacheError::InvalidKey);
        }
        Ok(Self { namespace: namespace.into(), original_path: original_path.into(), sha256: sha256.to_ascii_lowercase(), profile })
    }
    pub fn namespace(&self) -> &str { &self.namespace }
    pub fn original_path(&self) -> &str { &self.original_path }
    pub fn sha256(&self) -> &str { &self.sha256 }
    pub fn profile(&self) -> DecodeProfile { self.profile }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Preparation { pitch_percent: u32, policy: PitchPolicy }
impl Eq for Preparation {}
impl Hash for Preparation {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.pitch_percent.hash(state);
        (match self.policy { PitchPolicy::ExactRateOnly => 0u8, PitchPolicy::RetainedHostLinear => 1u8 }).hash(state);
    }
}
impl Preparation {
    pub fn new(pitch_percent: u32, policy: PitchPolicy) -> Result<Self, CacheError> {
        if !(25..=400).contains(&pitch_percent) || (policy == PitchPolicy::ExactRateOnly && pitch_percent != 100) {
            return Err(CacheError::InvalidPreparation);
        }
        Ok(Self { pitch_percent, policy })
    }
    pub fn pitch_percent(self) -> u32 { self.pitch_percent }
    pub fn policy(self) -> PitchPolicy { self.policy }
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct PreparedKey { source: SourceIdentity, preparation: Preparation }

/// Caller chooses explicit bounds; there is no unbounded/default cache.
/// Limits bound keys/in-flight jobs, not the resident bytes of external users.
/// Existing decoder MAX_SAMPLES and this encoded-byte cap remain in force.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub source_entries: usize,
    pub decoded_entries: usize,
    pub prepared_entries: usize,
    pub waiters_per_key: usize,
    pub encoded_bytes_per_source: usize,
}
impl Limits {
    fn validate(self) -> Result<Self, CacheError> {
        if [self.source_entries, self.decoded_entries, self.prepared_entries, self.waiters_per_key].iter().any(|n| !(1..=65536).contains(n))
            || !(1..=512*1024*1024).contains(&self.encoded_bytes_per_source) {
            return Err(CacheError::InvalidLimits);
        }
        Ok(self)
    }
}
#[derive(Clone, Debug, thiserror::Error)]
pub enum CacheError {
    #[error("invalid exact source identity")]
    InvalidKey,
    #[error("invalid explicit preparation policy/pitch")]
    InvalidPreparation,
    #[error("invalid explicit cache bounds")]
    InvalidLimits,
    #[error("cache stage capacity reached: {0}; live entries are not evicted")]
    Capacity(&'static str),
    #[error("too many waiters for one immutable key")]
    WaiterCapacity,
    #[error("recursive acquisition of this loader thread's pending key")]
    RecursiveLoad,
    #[error("encoded source byte bound")]
    EncodedSize,
    #[error("source/decode/preparation: {0}")]
    Source(Arc<Error>),
    #[error("loader panicked; this flight failed and was removed")]
    LoaderPanicked,
}
impl From<Error> for CacheError { fn from(value: Error) -> Self { Self::Source(Arc::new(value)) } }

/// Verified bytes; construction is private. No source/world permission is
/// implied by this data identity. The reader must enforce its own I/O authority.
pub struct VerifiedSource { identity: SourceIdentity, bytes: Arc<[u8]> }
impl VerifiedSource {
    pub fn identity(&self) -> &SourceIdentity { &self.identity }
    pub fn bytes(&self) -> &[u8] { &self.bytes }
}

#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct StageMetrics { pub hits: u64, pub joined_flights: u64, pub failed_flights: u64, pub entries: usize }
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct Metrics {
    pub source_reads: u64,
    pub decode_calls: u64,
    pub prepare_calls: u64,
    pub source: StageMetrics,
    pub decoded: StageMetrics,
    pub prepared: StageMetrics,
}

enum FlightState<T> {
    Pending { waiters: usize, owner: std::thread::ThreadId },
    // Delivery retains one strong result until every registered waiter has
    // acquired its own Arc, even if the leader immediately drops its result.
    Ready { weak: Weak<T>, delivery: Option<Arc<T>>, remaining: usize },
    Failed(CacheError),
}
struct Flight<T> { state: Mutex<FlightState<T>>, changed: Condvar }
struct Table<K, T> {
    entries: Mutex<HashMap<K, Arc<Flight<T>>>>,
    capacity: usize,
    waiter_capacity: usize,
    name: &'static str,
    hits: AtomicU64,
    joined: AtomicU64,
    failed: AtomicU64,
}
enum Acquisition<T> { Hit(Arc<T>), Wait(Arc<Flight<T>>), Lead(Arc<Flight<T>>) }
// No user/decoder work or callback runs under these internal locks. Recovery
// keeps a poisoned lock from stranding waiters; all work panics are caught below.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }
impl<K: Clone + Eq + Hash, T> Table<K, T> {
    fn new(capacity: usize, waiter_capacity: usize, name: &'static str) -> Self {
        Self { entries: Mutex::new(HashMap::new()), capacity, waiter_capacity, name,
            hits: AtomicU64::new(0), joined: AtomicU64::new(0), failed: AtomicU64::new(0) }
    }
    fn expired(flight: &Flight<T>) -> bool {
        match &*lock(&flight.state) {
            FlightState::Ready { weak, .. } => weak.strong_count() == 0,
            FlightState::Failed(_) => true,
            FlightState::Pending { .. } => false,
        }
    }
    fn acquire(&self, key: K, work: impl FnOnce() -> Result<Arc<T>, CacheError>) -> Result<Arc<T>, CacheError> {
        let action = {
            let mut entries = lock(&self.entries);
            let existing = entries.get(&key).cloned();
            let mut selected = None;
            if let Some(flight) = existing {
                let mut state = lock(&flight.state);
                match &mut *state {
                    FlightState::Ready { weak, .. } => {
                        if let Some(value) = weak.upgrade() { self.hits.fetch_add(1, Ordering::Relaxed); selected = Some(Acquisition::Hit(value)); }
                    }
                    FlightState::Pending { waiters, owner } => {
                        if *owner == std::thread::current().id() { return Err(CacheError::RecursiveLoad); }
                        if *waiters >= self.waiter_capacity { return Err(CacheError::WaiterCapacity); }
                        *waiters += 1; self.joined.fetch_add(1, Ordering::Release);
                        selected = Some(Acquisition::Wait(flight.clone()));
                    }
                    FlightState::Failed(_) => {}
                }
            }
            if let Some(action) = selected { action } else {
                entries.retain(|_, flight| !Self::expired(flight));
                if entries.len() >= self.capacity { return Err(CacheError::Capacity(self.name)); }
                let flight = Arc::new(Flight { state: Mutex::new(FlightState::Pending { waiters: 0, owner: std::thread::current().id() }), changed: Condvar::new() });
                entries.insert(key.clone(), flight.clone()); Acquisition::Lead(flight)
            }
        };
        match action {
            Acquisition::Hit(value) => Ok(value),
            Acquisition::Wait(flight) => {
                let mut state = lock(&flight.state);
                loop {
                    match &mut *state {
                        FlightState::Pending { .. } => { state = flight.changed.wait(state).unwrap_or_else(|e| e.into_inner()); }
                        FlightState::Ready { weak, delivery, remaining } => {
                            // Registration guarantees delivery until this waiter
                            // owns a clone. No decoded/prepared sample is copied.
                            let value = weak.upgrade().expect("registered delivery owns result");
                            *remaining -= 1;
                            let release = if *remaining == 0 { delivery.take() } else { None };
                            drop(state); drop(release); return Ok(value);
                        }
                        FlightState::Failed(error) => return Err(error.clone()),
                    }
                }
            }
            Acquisition::Lead(flight) => {
                let result = catch_unwind(AssertUnwindSafe(work)).unwrap_or(Err(CacheError::LoaderPanicked));
                {
                    // Same lock order as lookup: table then flight. A failing
                    // flight is detached before new requests may start a retry;
                    // old waiters still own this exact completed flight.
                    let mut entries = lock(&self.entries);
                    let mut state = lock(&flight.state);
                    let waiters = match *state { FlightState::Pending { waiters, .. } => waiters, _ => unreachable!() };
                    *state = match &result {
                        Ok(value) => FlightState::Ready { weak: Arc::downgrade(value), delivery: (waiters > 0).then(|| value.clone()), remaining: waiters },
                        Err(error) => {
                            self.failed.fetch_add(1, Ordering::Relaxed);
                            if entries.get(&key).is_some_and(|entry| Arc::ptr_eq(entry, &flight)) { entries.remove(&key); }
                            FlightState::Failed(error.clone())
                        }
                    };
                }
                flight.changed.notify_all(); result
            }
        }
    }
    fn prune(&self) { lock(&self.entries).retain(|_, flight| !Self::expired(flight)); }
    fn metrics(&self) -> StageMetrics {
        StageMetrics { hits: self.hits.load(Ordering::Relaxed), joined_flights: self.joined.load(Ordering::Acquire), failed_flights: self.failed.load(Ordering::Relaxed), entries: lock(&self.entries).len() }
    }
}

/// One application/asset service owns this cache. Creating one cache per voice
/// would defeat sharing and is not the supported production arrangement.
pub struct AudioCache {
    limits: Limits,
    sources: Table<SourceIdentity, VerifiedSource>,
    decoded: Table<SourceIdentity, Pcm>,
    prepared: Table<PreparedKey, Clip>,
    reads: AtomicU64,
    decodes: AtomicU64,
    prepares: AtomicU64,
}
impl AudioCache {
    pub fn new(limits: Limits) -> Result<Self, CacheError> {
        let limits = limits.validate()?;
        Ok(Self { sources: Table::new(limits.source_entries, limits.waiters_per_key, "source"),
            decoded: Table::new(limits.decoded_entries, limits.waiters_per_key, "decoded"),
            prepared: Table::new(limits.prepared_entries, limits.waiters_per_key, "prepared"),
            limits, reads: AtomicU64::new(0), decodes: AtomicU64::new(0), prepares: AtomicU64::new(0) })
    }
    pub fn acquire_source(&self, identity: &SourceIdentity, read: impl FnOnce(&SourceIdentity) -> Result<Vec<u8>, Error>) -> Result<Arc<VerifiedSource>, CacheError> {
        self.sources.acquire(identity.clone(), || {
            self.reads.fetch_add(1, Ordering::Relaxed);
            let bytes = read(identity)?;
            if bytes.is_empty() || bytes.len() > self.limits.encoded_bytes_per_source { return Err(CacheError::EncodedSize); }
            if decode::hash(&bytes) != identity.sha256 { return Err(Error::Hash.into()); }
            Ok(Arc::new(VerifiedSource { identity: identity.clone(), bytes: bytes.into() }))
        })
    }
    pub fn acquire_pcm(&self, identity: &SourceIdentity, read: impl FnOnce(&SourceIdentity) -> Result<Vec<u8>, Error>) -> Result<Arc<Pcm>, CacheError> {
        self.decoded.acquire(identity.clone(), || {
            let source = self.acquire_source(identity, read)?;
            self.decodes.fetch_add(1, Ordering::Relaxed);
            // Existing decoder owns Vec. One temporary encoded-byte copy per
            // actual decode, never one decoded/prepared copy per voice.
            decode::decode(source.bytes().to_vec(), identity.sha256()).map_err(Into::into)
        })
    }
    pub fn acquire_clip(&self, identity: &SourceIdentity, preparation: Preparation, read: impl FnOnce(&SourceIdentity) -> Result<Vec<u8>, Error>) -> Result<Arc<Clip>, CacheError> {
        self.prepared.acquire(PreparedKey { source: identity.clone(), preparation }, || {
            let pcm = self.acquire_pcm(identity, read)?;
            self.prepares.fetch_add(1, Ordering::Relaxed);
            Clip::prepare(pcm, preparation.pitch_percent, preparation.policy).map_err(Into::into)
        })
    }
    /// Remove expired metadata only. Active/in-flight data is never evicted.
    pub fn prune(&self) { self.prepared.prune(); self.decoded.prune(); self.sources.prune(); }
    pub fn metrics(&self) -> Metrics {
        Metrics { source_reads: self.reads.load(Ordering::Relaxed), decode_calls: self.decodes.load(Ordering::Relaxed), prepare_calls: self.prepares.load(Ordering::Relaxed), source: self.sources.metrics(), decoded: self.decoded.metrics(), prepared: self.prepared.metrics() }
    }
}

#[cfg(test)]
#[path = "cache_tests.rs"]
mod tests;
