//! Sealed source epochs and one bounded physical-asset reservation domain.
//! Hashes identify immutable facts; only an Authority can mint current tickets.
use crate::lease::{StoreLease, VerifiedFile};
use crate::snapshot::Snapshot;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use thiserror::Error;
pub const MAX_BYTES: u64 = 2_147_483_648;
pub const MAX_ASSETS: usize = 4096;
#[derive(Debug, Error, PartialEq, Eq)]
pub enum Error {
    #[error("closed or revoked source/demand/domain")]
    Revoked,
    #[error("different canonical source owner")]
    ForeignEpoch,
    #[error("stale complete demand snapshot")]
    Stale,
    #[error("invalid immutable input: {0}")]
    Invalid(&'static str),
    /// Snapshot admission refusal with the failing input named (friction 3).
    #[error("snapshot refused for {path}: {got} bytes (expected {expected}, bound {bound}), SHA {sha}")]
    Snapshot { path: String, got: u64, expected: u64, bound: u64, sha: &'static str },
    #[error("pinned old plus target exceeds reservation budget")]
    Budget,
    #[error("physical resource identity rebound")]
    Rebound,
    #[error("owner synchronization poisoned")]
    Poisoned,
}
type Result<T> = std::result::Result<T, Error>;
fn lock<T>(m: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>> {
    m.lock().map_err(|_| Error::Poisoned)
}
pub fn parse_sha(s: &str) -> Result<[u8; 32]> {
    if s.len() != 64
        || !s
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(Error::Invalid("lowercase SHA256"));
    }
    let mut out = [0; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| Error::Invalid("SHA256"))?;
    }
    Ok(out)
}
fn integer(v: &Value, k: &str) -> Result<u64> {
    v[k].as_u64().ok_or(Error::Invalid("unsigned integer"))
}
fn exact_fields(v: &Value, expected: &[&str]) -> Result<()> {
    let m = v.as_object().ok_or(Error::Invalid("object"))?;
    if m.len() != expected.len() || expected.iter().any(|k| !m.contains_key(*k)) {
        return Err(Error::Invalid("exact fields"));
    }
    Ok(())
}
/// Validated immutable declaration. It reserves storage but is not proof that
/// payload bytes have been verified. A PreparedInputs also retains file leases.
#[derive(Clone, Debug)]
pub struct AssetSpec {
    id: [u8; 32],
    bytes: u64,
    canonical: Arc<str>,
    payload: [u8; 32],
}
impl AssetSpec {
    pub fn from_declaration(v: &Value) -> Result<Self> {
        Self::checked(v, false)
    }
    /// bank_template A5: a GPU-resident texture slot declared without bytes (grass t35/t36 bound from
    /// the window's resident terrain ring): the same shape and identity rules, every subresource
    /// length 0 and `bytes` 0. [`Self::from_declaration`] never accepts such a declaration.
    pub fn from_resident_declaration(v: &Value) -> Result<Self> {
        Self::checked(v, true)
    }
    /// b3ring S1b: a packet texture declaration: resident (A5 rules) when it declares 0 bytes,
    /// else [`Self::from_declaration`]. Only for packet texture uses, whose resident slots the GPU
    /// side resolves (terrain ring t35/t36 kept on the render device).
    pub fn from_packet_declaration(v: &Value) -> Result<Self> {
        Self::checked(v, v["bytes"].as_u64() == Some(0))
    }
    /// A resident declaration (0 bytes, no payload to fetch).
    pub fn is_resident(&self) -> bool {
        self.bytes == 0
    }
    fn checked(v: &Value, resident: bool) -> Result<Self> {
        exact_fields(
            v,
            &["id", "path", "shape", "lengths", "payloadSHA256", "bytes"],
        )?;
        let id = parse_sha(v["id"].as_str().ok_or(Error::Invalid("asset ID"))?)?;
        let payload = parse_sha(
            v["payloadSHA256"]
                .as_str()
                .ok_or(Error::Invalid("payload SHA"))?,
        )?;
        let s = &v["shape"];
        exact_fields(
            s,
            &[
                "kind",
                "width",
                "height",
                "layers",
                "mips",
                "format",
                "resourceDimension",
                "sampleCount",
                "sampleQuality",
                "resourceFlags",
                "viewDimension",
                "componentMapping",
                "mostDetailedMip",
                "firstArraySlice",
                "arraySize",
                "planeSlice",
                "minLODClamp",
            ],
        )?;
        let (kind, w, h, layers, mips, fmt) = (
            integer(s, "kind")?,
            integer(s, "width")?,
            integer(s, "height")?,
            integer(s, "layers")?,
            integer(s, "mips")?,
            integer(s, "format")?,
        );
        if ![2, 3, 6].contains(&kind)
            || w == 0
            || w > 8192
            || h == 0
            || h > 8192
            || layers == 0
            || layers > 256
            || mips == 0
            || mips > 14
            || ![2, 10, 28, 29, 41, 77, 78, 80, 95].contains(&fmt)
            || (kind == 6 && layers != 6)
        {
            return Err(Error::Invalid("texture shape"));
        }
        let view = if kind == 6 {
            "cube"
        } else if kind == 3 {
            "texture3d"
        } else if layers > 1 {
            "texture2darray"
        } else {
            "texture2d"
        };
        if s["resourceDimension"] != if kind == 3 { "texture3d" } else { "texture2d" }
            || (s["viewDimension"] != view
                && !(kind == 2 && layers == 1 && s["viewDimension"] == "texture2darray"))
            || s["componentMapping"] != "D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING"
        {
            return Err(Error::Invalid("texture view"));
        }
        if integer(s, "sampleCount")? != 1
            || [
                "sampleQuality",
                "resourceFlags",
                "mostDetailedMip",
                "firstArraySlice",
                "planeSlice",
                "minLODClamp",
            ]
            .iter()
            .any(|k| s[*k].as_u64() != Some(0))
            || (kind == 2 && s["arraySize"].as_u64() != Some(layers))
            || (kind != 2 && !s["arraySize"].is_null())
        {
            return Err(Error::Invalid("texture flags"));
        }
        let lengths = v["lengths"]
            .as_array()
            .ok_or(Error::Invalid("subresources"))?;
        if lengths.len() as u64 != if kind == 3 { mips } else { layers * mips } {
            return Err(Error::Invalid("subresource count"));
        }
        let mut bytes = 0u64;
        for (i, n) in lengths.iter().enumerate() {
            let mip = i as u64 % mips;
            let mw = (w >> mip).max(1);
            let mh = (h >> mip).max(1);
            let depth = if kind == 3 { (layers >> mip).max(1) } else { 1 };
            let footprint = if [2, 10, 28, 29, 41].contains(&fmt) {
                mw * mh
                    * if fmt == 2 {
                        16
                    } else if fmt == 10 {
                        8
                    } else {
                        4
                    }
            } else {
                mw.div_ceil(4) * mh.div_ceil(4) * if fmt == 80 { 8 } else { 16 }
            } * depth;
            let footprint = if resident { 0 } else { footprint };
            if n.as_u64() != Some(footprint) {
                return Err(Error::Invalid("texture footprint"));
            }
            bytes += footprint;
        }
        if (bytes == 0) != resident || bytes > 256 * 1024 * 1024 || integer(v, "bytes")? != bytes {
            return Err(Error::Invalid("asset byte bound"));
        }
        let hex = v["id"].as_str().unwrap();
        let path = format!("assets/{}/{}.bin", &hex[..2], hex);
        if v["path"] != path {
            return Err(Error::Invalid("asset path alias"));
        }
        let identity = json!({"shape":s,"lengths":v["lengths"],"payloadSHA256":v["payloadSHA256"]});
        let canonical =
            serde_json::to_string(&identity).map_err(|_| Error::Invalid("canonical identity"))?;
        // Exactly 25 bytes including the explicit NUL, as in native21.
        let prefix = b"d2rvs/texture-asset49/v1\0";
        let mut hash = Sha256::new();
        hash.update(prefix);
        hash.update(canonical.as_bytes());
        let actual: [u8; 32] = hash.finalize().into();
        if actual != id {
            return Err(Error::Invalid("typed asset identity"));
        }
        Ok(Self {
            id,
            bytes,
            canonical: serde_json::to_string(v)
                .map_err(|_| Error::Invalid("declaration"))?
                .into(),
            payload,
        })
    }
    pub fn id(&self) -> [u8; 32] {
        self.id
    }
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
    pub fn payload_sha256(&self) -> [u8; 32] {
        self.payload
    }
}
#[derive(Clone)]
pub struct Domain {
    inner: Arc<DomainInner>,
}
struct DomainInner {
    live: AtomicBool,
    state: Mutex<Budget>,
    /// Pinned-byte budget ([`MAX_BYTES`] unless built with [`Domain::with_budget`]).
    max_bytes: u64,
}
#[derive(Default)]
struct Budget {
    items: BTreeMap<ResourceKey, Item>,
    bytes: u64,
    peak: u64,
}
#[derive(Clone)]
struct Item {
    spec: AssetSpec,
    pins: usize,
    snapshot: Option<Snapshot>,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum ResourceKey {
    Physical(PathBuf),
    Snapshot { store: u64, asset: [u8; 32] },
}
/// A sealed store incarnation. It describes owned immutable allocations, not
/// the continued contents of any disk path. Clones share the SAME domain.
#[derive(Clone)]
pub struct SnapshotStore {
    domain: Domain,
    identity: u64,
}
static NEXT_SNAPSHOT_STORE: AtomicU64 = AtomicU64::new(1);
impl SnapshotStore {
    pub(crate) fn same_store(&self, other: &Self) -> bool {
        self.identity == other.identity && Arc::ptr_eq(&self.domain.inner, &other.domain.inner)
    }
    pub fn new(domain: Domain) -> Result<Self> {
        domain.check()?;
        let identity = NEXT_SNAPSHOT_STORE
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1))
            .map_err(|_| Error::Invalid("snapshot store IDs exhausted"))?;
        Ok(Self { domain, identity })
    }
    /// Admission is atomic across the whole batch. A same-store typed key reuses
    /// the existing retained allocation; distinct store incarnations count
    /// separately. Caller-owned acquisition buffers are not residency pins.
    pub fn admit(&self, assets: &[(AssetSpec, Snapshot)]) -> Result<Pin> {
        self.reserve(&assets.iter().map(|(s, _)| s.clone()).collect::<Vec<_>>())?
            .complete(assets)
    }
    pub fn same_domain(&self, domain: &Domain) -> bool {
        Arc::ptr_eq(&self.domain.inner, &domain.inner)
    }
    /// Read-only: whether this store already retains the typed asset payload.
    /// Grants no pin; admission still goes through reserve/complete.
    pub fn is_interned(&self, id: [u8; 32]) -> Result<bool> {
        let key = ResourceKey::Snapshot { store: self.identity, asset: id };
        let state = lock(&self.domain.inner.state)?;
        Ok(state.items.get(&key).is_some_and(|i| i.snapshot.is_some()))
    }
    /// Reserve before reading payloads. This sealed intermediate is NOT a Pin
    /// or a usable asset owner until every expected payload is admitted.
    pub fn reserve(&self, specs: &[AssetSpec]) -> Result<SnapshotReservation> {
        self.domain.check()?;
        if specs.len() > MAX_ASSETS {
            return Err(Error::Budget);
        }
        let mut unique = BTreeMap::new();
        for spec in specs {
            let key = ResourceKey::Snapshot {
                store: self.identity,
                asset: spec.id,
            };
            if unique.insert(key, spec.clone()).is_some() {
                return Err(Error::Invalid("duplicate snapshot asset"));
            }
        }
        let mut state = lock(&self.domain.inner.state)?;
        self.domain.check()?;
        let mut additional = 0u64;
        let mut count = state.items.len();
        for (key, spec) in &unique {
            if let Some(old) = state.items.get(key) {
                if old.spec.canonical != spec.canonical {
                    return Err(Error::Rebound);
                }
            } else {
                additional = additional.checked_add(spec.bytes).ok_or(Error::Budget)?;
                count += 1;
            }
        }
        if count > MAX_ASSETS || additional > self.domain.inner.max_bytes.saturating_sub(state.bytes) {
            return Err(Error::Budget);
        }
        let mut next = state.items.clone();
        let mut retained = BTreeMap::new();
        for (key, spec) in unique {
            let item = next.entry(key.clone()).or_insert(Item {
                spec,
                pins: 0,
                snapshot: None,
            });
            item.pins += 1;
            retained.insert(key, item.spec.clone());
        }
        let keys = retained.keys().cloned().collect();
        state.items = next;
        state.bytes += additional;
        state.peak = state.peak.max(state.bytes);
        Ok(SnapshotReservation {
            store: self.identity,
            pin: Pin {
                inner: Arc::new(PinInner {
                    domain: self.domain.clone(),
                    keys,
                    specs: retained,
                    _store: None,
                    _directories: Vec::new(),
                    snapshots: BTreeMap::new(),
                }),
            },
        })
    }
}
pub struct SnapshotReservation {
    store: u64,
    pin: Pin,
}
impl SnapshotReservation {
    pub fn cached(&self, id: [u8; 32]) -> Result<Option<Snapshot>> {
        self.pin.check()?;
        let key = ResourceKey::Snapshot {
            store: self.store,
            asset: id,
        };
        if !self.pin.inner.specs.contains_key(&key) {
            return Err(Error::Invalid("unreserved snapshot lookup"));
        }
        let state = lock(&self.pin.inner.domain.inner.state)?;
        Ok(state.items.get(&key).and_then(|i| i.snapshot.clone()))
    }
    pub fn complete(mut self, assets: &[(AssetSpec, Snapshot)]) -> Result<Pin> {
        self.pin.check()?;
        if assets.len() != self.pin.inner.specs.len() {
            return Err(Error::Invalid("complete snapshot set required"));
        }
        let mut snapshots = BTreeMap::new();
        for (spec, snapshot) in assets {
            let key = ResourceKey::Snapshot {
                store: self.store,
                asset: spec.id,
            };
            if self
                .pin
                .inner
                .specs
                .get(&key)
                .is_none_or(|s| s.canonical != spec.canonical)
                || spec.bytes != snapshot.len()
                || spec.payload != snapshot.sha256()
            {
                return Err(Error::Invalid("reserved snapshot payload/identity"));
            }
            if snapshots.insert(key, snapshot.clone()).is_some() {
                return Err(Error::Invalid("duplicate snapshot completion"));
            }
        }
        {
            let mut state = lock(&self.pin.inner.domain.inner.state)?;
            self.pin.check()?;
            for (key, value) in &mut snapshots {
                if let Some(old) = &state.items.get(key).ok_or(Error::Revoked)?.snapshot {
                    *value = old.clone();
                }
            }
            for (key, value) in &snapshots {
                state.items.get_mut(key).ok_or(Error::Revoked)?.snapshot = Some(value.clone());
            }
        }
        Arc::get_mut(&mut self.pin.inner)
            .ok_or(Error::Invalid("reserved owner leaked"))?
            .snapshots = snapshots;
        Ok(self.pin)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stats {
    pub bytes: u64,
    pub assets: usize,
    pub peak_bytes: u64,
}
impl Default for Domain {
    fn default() -> Self {
        Self::new()
    }
}
impl Domain {
    pub fn new() -> Self {
        Self::with_budget(MAX_BYTES)
    }
    /// A domain with another pinned-byte budget (AUTHORED host policy for
    /// generated worlds, whose streamer keeps more prepared windows resident
    /// than the pinned 8-window catalogue). Admission rules are unchanged.
    pub fn with_budget(max_bytes: u64) -> Self {
        Self {
            inner: Arc::new(DomainInner {
                live: AtomicBool::new(true),
                state: Mutex::new(Budget::default()),
                max_bytes,
            }),
        }
    }
    pub fn check(&self) -> Result<()> {
        if self.inner.live.load(Ordering::Acquire) {
            Ok(())
        } else {
            Err(Error::Revoked)
        }
    }
    pub fn close(&self) {
        self.inner.live.store(false, Ordering::Release);
    }
    pub fn stats(&self) -> Result<Stats> {
        let b = lock(&self.inner.state)?;
        Ok(Stats {
            bytes: b.bytes,
            assets: b.items.len(),
            peak_bytes: b.peak,
        })
    }
    pub fn reserve(&self, store: &StoreLease, specs: &[AssetSpec]) -> Result<Pin> {
        self.check()?;
        if specs.len() > MAX_ASSETS {
            return Err(Error::Budget);
        }
        // This initial Rust reservation port accepts existing physical shard
        // directories only. Creating a new shard is a separate producer step.
        // Retaining each directory prevents path rebinding under a live pin.
        let mut directories = BTreeMap::new();
        let mut unique = BTreeMap::new();
        for s in specs {
            let key = store.asset_path(s.id);
            let parent = key.parent().ok_or(Error::Invalid("asset parent"))?;
            if !directories.contains_key(parent) {
                let lease = StoreLease::open(parent)
                    .map_err(|_| Error::Invalid("existing physical asset shard lease"))?;
                if lease.path() != parent || !lease.path().starts_with(store.path()) {
                    return Err(Error::Rebound);
                }
                directories.insert(parent.to_path_buf(), lease);
            }
            if key.exists() && key.canonicalize().map_err(|_| Error::Rebound)? != key {
                return Err(Error::Rebound);
            }
            if unique
                .insert(ResourceKey::Physical(key), s.clone())
                .is_some()
            {
                return Err(Error::Invalid("duplicate reservation"));
            }
        }
        let mut state = lock(&self.inner.state)?;
        self.check()?;
        let mut additional = 0u64;
        let mut count = state.items.len();
        for (key, spec) in &unique {
            if let Some(old) = state.items.get(key) {
                if old.spec.canonical != spec.canonical {
                    return Err(Error::Rebound);
                }
            } else {
                additional = additional.checked_add(spec.bytes).ok_or(Error::Budget)?;
                count += 1;
            }
        }
        if count > MAX_ASSETS || additional > self.inner.max_bytes.saturating_sub(state.bytes) {
            return Err(Error::Budget);
        }
        let retained = unique.clone();
        let mut next = state.items.clone();
        let keys: Vec<_> = unique.keys().cloned().collect();
        for (key, spec) in unique {
            next.entry(key)
                .or_insert(Item {
                    spec,
                    pins: 0,
                    snapshot: None,
                })
                .pins += 1;
        }
        state.items = next;
        state.bytes += additional;
        state.peak = state.peak.max(state.bytes);
        Ok(Pin {
            inner: Arc::new(PinInner {
                domain: self.clone(),
                keys,
                specs: retained,
                _store: Some(store.clone()),
                _directories: directories.into_values().collect(),
                snapshots: BTreeMap::new(),
            }),
        })
    }
}
#[derive(Clone)]
pub struct Pin {
    inner: Arc<PinInner>,
}
struct PinInner {
    domain: Domain,
    keys: Vec<ResourceKey>,
    specs: BTreeMap<ResourceKey, AssetSpec>,
    _store: Option<StoreLease>,
    _directories: Vec<StoreLease>,
    snapshots: BTreeMap<ResourceKey, Snapshot>,
}
impl Pin {
    pub fn check(&self) -> Result<()> {
        self.inner.domain.check()
    }
    pub fn same_domain(&self, d: &Domain) -> bool {
        Arc::ptr_eq(&self.inner.domain.inner, &d.inner)
    }
    /// bank_template P3: the pin's domain alone (no keys, no snapshots), so a payload-free
    /// [`crate::renderer_prep::PreparedToken`] can repeat [`Self::check`] after the pin is gone.
    pub(crate) fn domain(&self) -> Domain {
        self.inner.domain.clone()
    }
    pub fn snapshot(&self, id: [u8; 32]) -> Result<&Snapshot> {
        self.check()?;
        self.inner
            .snapshots
            .iter()
            .find_map(|(key, value)| match key {
                ResourceKey::Snapshot { asset, .. } if *asset == id => Some(value),
                _ => None,
            })
            .ok_or(Error::Invalid("snapshot absent from pin"))
    }
}
impl Drop for PinInner {
    fn drop(&mut self) {
        let mut b = self
            .domain
            .inner
            .state
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        for key in &self.keys {
            if let Some(item) = b.items.get_mut(key) {
                item.pins -= 1;
                if item.pins == 0 {
                    let n = item.spec.bytes;
                    b.items.remove(key);
                    b.bytes -= n;
                }
            }
        }
    }
}
struct Epoch {
    domain: Domain,
    identity: [u8; 32],
    live: AtomicBool,
    _files: Vec<SourceFact>,
}
#[derive(Clone)]
enum SourceFact {
    File(VerifiedFile),
    Snapshot(Snapshot),
}
impl SourceFact {
    fn sha256(&self) -> [u8; 32] {
        match self {
            Self::File(f) => f.sha256(),
            Self::Snapshot(s) => s.sha256(),
        }
    }
}
struct TicketData {
    epoch: Arc<Epoch>,
    key: String,
    content: [u8; 32],
    live: AtomicBool,
    sequence: AtomicU64,
}
#[derive(Clone)]
pub struct Ticket {
    inner: Arc<TicketData>,
}
#[derive(Clone)]
pub struct SourceCapability {
    epoch: Arc<Epoch>,
}
struct Demands {
    sequence: u64,
    tickets: BTreeMap<String, Ticket>,
}
pub struct Authority {
    epoch: Arc<Epoch>,
    gate: Mutex<Demands>,
}
impl Authority {
    /// The first retained lease is the exact logical source identity. Supporting
    /// leases are caller-selected source facts; they do not grant demand authority.
    pub fn new(domain: Domain, identity: [u8; 32], files: Vec<VerifiedFile>) -> Result<Self> {
        Self::from_facts(
            domain,
            identity,
            files.into_iter().map(SourceFact::File).collect(),
        )
    }
    pub fn from_snapshots(
        domain: Domain,
        identity: [u8; 32],
        snapshots: Vec<Snapshot>,
    ) -> Result<Self> {
        Self::from_facts(
            domain,
            identity,
            snapshots.into_iter().map(SourceFact::Snapshot).collect(),
        )
    }
    fn from_facts(domain: Domain, identity: [u8; 32], files: Vec<SourceFact>) -> Result<Self> {
        domain.check()?;
        if files.first().is_none_or(|f| f.sha256() != identity) {
            return Err(Error::Invalid("logical source lease"));
        }
        Ok(Self {
            epoch: Arc::new(Epoch {
                domain,
                identity,
                live: AtomicBool::new(true),
                _files: files,
            }),
            gate: Mutex::new(Demands {
                sequence: 0,
                tickets: BTreeMap::new(),
            }),
        })
    }
    pub fn source(&self) -> SourceCapability {
        SourceCapability {
            epoch: self.epoch.clone(),
        }
    }
    /// ONE atomic complete snapshot. Same key+immutable content continues its
    /// ticket; removed, empty, or replaced keys revoke their old ticket.
    pub fn publish(&self, sequence: u64, all: BTreeMap<String, [u8; 32]>) -> Result<()> {
        if all.keys().any(|k| k.is_empty()) {
            return Err(Error::Invalid("empty demand key"));
        }
        let mut next: BTreeMap<_, _> = all
            .into_iter()
            .map(|(key, content)| {
                let t = Ticket {
                    inner: Arc::new(TicketData {
                        epoch: self.epoch.clone(),
                        key: key.clone(),
                        content,
                        live: AtomicBool::new(true),
                        sequence: AtomicU64::new(sequence),
                    }),
                };
                (key, t)
            })
            .collect();
        let mut d = lock(&self.gate)?;
        self.source().check()?;
        if sequence <= d.sequence {
            return Err(Error::Stale);
        }
        for (key, new) in &mut next {
            if let Some(old) = d.tickets.get(key) {
                if old.inner.content == new.inner.content && old.inner.live.load(Ordering::Acquire)
                {
                    *new = old.clone();
                }
            }
        }
        for (key, old) in &d.tickets {
            if next
                .get(key)
                .is_none_or(|n| !Arc::ptr_eq(&n.inner, &old.inner))
            {
                old.inner.live.store(false, Ordering::Release);
            }
        }
        for t in next.values() {
            t.inner.sequence.store(sequence, Ordering::Release);
        }
        d.tickets = next;
        d.sequence = sequence;
        Ok(())
    }
    /// loadperf Report 80: atomic [`Self::publish`] that reuses existing live tickets without
    /// allocating throwaway `Arc<TicketData>`s and returns the published tickets under the same
    /// single gate lock (avoids N per-key `ticket()` lock acquires on the frame thread).
    pub fn publish_with_tickets(
        &self,
        sequence: u64,
        all: BTreeMap<String, [u8; 32]>,
    ) -> Result<BTreeMap<String, Ticket>> {
        if all.keys().any(|k| k.is_empty()) {
            return Err(Error::Invalid("empty demand key"));
        }
        let mut d = lock(&self.gate)?;
        self.source().check()?;
        if sequence <= d.sequence {
            return Err(Error::Stale);
        }
        let mut next: BTreeMap<String, Ticket> = BTreeMap::new();
        for (key, content) in all {
            let t = match d.tickets.get(&key) {
                Some(old) if old.inner.content == content && old.inner.live.load(Ordering::Acquire) => {
                    old.inner.sequence.store(sequence, Ordering::Release);
                    old.clone()
                }
                _ => Ticket {
                    inner: Arc::new(TicketData {
                        epoch: self.epoch.clone(),
                        key: key.clone(),
                        content,
                        live: AtomicBool::new(true),
                        sequence: AtomicU64::new(sequence),
                    }),
                },
            };
            next.insert(key, t);
        }
        for (key, old) in &d.tickets {
            if next
                .get(key)
                .is_none_or(|n| !Arc::ptr_eq(&n.inner, &old.inner))
            {
                old.inner.live.store(false, Ordering::Release);
            }
        }
        let out = next.clone();
        d.tickets = next;
        d.sequence = sequence;
        Ok(out)
    }
    pub fn ticket(&self, key: &str) -> Result<Ticket> {
        let d = lock(&self.gate)?;
        let t = d.tickets.get(key).ok_or(Error::Revoked)?.clone();
        self.source().check_ticket(&t)?;
        Ok(t)
    }
    pub fn close(&self) {
        if let Ok(_guard) = self.gate.lock() {
            self.epoch.live.store(false, Ordering::Release);
        } else {
            self.epoch.live.store(false, Ordering::Release);
        }
    }
    /// Linearizes an intent permit against complete-snapshot publication. This
    /// does not write a journal. Once claimed, a later cancel needs reconciliation.
    pub fn claim(&self, ticket: &Ticket) -> Result<ClaimedIntent> {
        let d = lock(&self.gate)?;
        self.source().check_ticket(ticket)?;
        if d.tickets
            .get(ticket.key())
            .is_none_or(|t| !Arc::ptr_eq(&t.inner, &ticket.inner))
        {
            return Err(Error::Revoked);
        }
        Ok(ClaimedIntent {
            _source: self.source(),
            ticket: ticket.clone(),
            key: ticket.key().into(),
            sequence: ticket.sequence(),
        })
    }
    pub(crate) fn claim_recovery(&self) -> Result<RecoveryPermit> {
        let _guard = lock(&self.gate)?;
        let source = self.source();
        source.check()?;
        Ok(RecoveryPermit { source })
    }
}
impl Drop for Authority {
    fn drop(&mut self) {
        self.close();
    }
}
impl SourceCapability {
    pub fn check(&self) -> Result<()> {
        if !self.epoch.live.load(Ordering::Acquire) {
            return Err(Error::Revoked);
        }
        self.epoch.domain.check()
    }
    pub fn check_ticket(&self, t: &Ticket) -> Result<()> {
        self.check()?;
        if !Arc::ptr_eq(&self.epoch, &t.inner.epoch) {
            return Err(Error::ForeignEpoch);
        }
        if !t.inner.live.load(Ordering::Acquire) {
            return Err(Error::Revoked);
        }
        Ok(())
    }
    pub fn same_owner(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.epoch, &other.epoch)
    }
    pub fn identity(&self) -> [u8; 32] {
        self.epoch.identity
    }
    pub fn domain(&self) -> Domain {
        self.epoch.domain.clone()
    }
}
impl Ticket {
    pub fn key(&self) -> &str {
        &self.inner.key
    }
    pub fn content(&self) -> [u8; 32] {
        self.inner.content
    }
    pub fn sequence(&self) -> u64 {
        self.inner.sequence.load(Ordering::Acquire)
    }
}
pub struct ClaimedIntent {
    _source: SourceCapability,
    ticket: Ticket,
    key: String,
    sequence: u64,
}
impl ClaimedIntent {
    pub(crate) fn current(&self) -> bool {
        self._source.check_ticket(&self.ticket).is_ok()
    }
    pub fn key(&self) -> &str {
        &self.key
    }
    pub fn sequence(&self) -> u64 {
        self.sequence
    }
}
pub(crate) struct RecoveryPermit {
    source: SourceCapability,
}
impl RecoveryPermit {
    pub(crate) fn current(&self) -> bool {
        self.source.check().is_ok()
    }
}
/// Retained input owner. Cancellation revokes use but does not free pins or
/// source leases while the renderer holds a clone. No GPU completion is implied.
#[derive(Clone)]
pub struct PreparedInputs {
    inner: Arc<PreparedData>,
}
struct PreparedData {
    source: SourceCapability,
    ticket: Ticket,
    pin: Pin,
    _files: Vec<SourceFact>,
    closed: AtomicBool,
}
impl PreparedInputs {
    pub fn new(
        source: SourceCapability,
        ticket: Ticket,
        pin: Pin,
        files: Vec<VerifiedFile>,
    ) -> Result<Self> {
        Self::from_facts(
            source,
            ticket,
            pin,
            files.into_iter().map(SourceFact::File).collect(),
        )
    }
    pub fn from_snapshots(
        source: SourceCapability,
        ticket: Ticket,
        pin: Pin,
        snapshots: Vec<Snapshot>,
    ) -> Result<Self> {
        Self::from_facts(
            source,
            ticket,
            pin,
            snapshots.into_iter().map(SourceFact::Snapshot).collect(),
        )
    }
    fn from_facts(
        source: SourceCapability,
        ticket: Ticket,
        pin: Pin,
        files: Vec<SourceFact>,
    ) -> Result<Self> {
        source.check_ticket(&ticket)?;
        pin.check()?;
        if !pin.same_domain(&source.domain()) {
            return Err(Error::ForeignEpoch);
        }
        if files.is_empty() {
            return Err(Error::Invalid("prepared source leases required"));
        }
        for (key, spec) in &pin.inner.specs {
            let valid=match key{
                ResourceKey::Physical(path)=>files.iter().any(|f|matches!(f,SourceFact::File(f)if f.path()==path&&f.sha256()==spec.payload&&f.len()==spec.bytes)),
                ResourceKey::Snapshot{..}=>pin.inner.snapshots.get(key).is_some_and(|s|s.sha256()==spec.payload&&s.len()==spec.bytes),
            };
            if !valid {
                return Err(Error::Invalid("reserved payload lease missing"));
            }
        }
        Ok(Self {
            inner: Arc::new(PreparedData {
                source,
                ticket,
                pin,
                _files: files,
                closed: AtomicBool::new(false),
            }),
        })
    }
    pub fn check(&self) -> Result<()> {
        if self.inner.closed.load(Ordering::Acquire) {
            return Err(Error::Revoked);
        }
        self.inner.source.check_ticket(&self.inner.ticket)?;
        self.inner.pin.check()
    }
    pub fn require_source(&self, source: &SourceCapability) -> Result<()> {
        self.check()?;
        if !self.inner.source.same_owner(source) {
            return Err(Error::ForeignEpoch);
        }
        Ok(())
    }
    pub fn revoke(&self) {
        self.inner.closed.store(true, Ordering::Release);
    }
    pub fn pin(&self) -> Result<Pin> {
        self.check()?;
        Ok(self.inner.pin.clone())
    }
    pub fn ticket(&self) -> &Ticket {
        &self.inner.ticket
    }
    /// The returned immutable bytes are a read admitted at this check, not a
    /// permit to publish residency later. Final publication checks stay separate.
    pub fn snapshot_payload(&self, id: [u8; 32]) -> Result<&Snapshot> {
        self.check()?;
        self.inner.pin.snapshot(id)
    }
}
