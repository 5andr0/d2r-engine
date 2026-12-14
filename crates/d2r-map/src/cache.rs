//! Cache-only single-writer catalog transactions. No whole-world offer, source
//! switch, renderer residency or emitter membership can be published here.
use crate::{
    authority::{Authority, ClaimedIntent, Ticket},
    encoded::{self, PreparedWindow, Resolver, WindowValidator, fields, number, string},
};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    marker::PhantomData,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("graph: {0}")]
    Graph(#[from] encoded::Error),
    #[error("authority: {0}")]
    Authority(#[from] crate::authority::Error),
    #[error("durable I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("cache transaction: {0}")]
    Invalid(&'static str),
    #[error("controlled interruption at {0:?}; reopen required")]
    Interrupted(Stage),
}
pub type Result<T> = std::result::Result<T, Error>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    BeforeClaim,
    AfterClaim,
    AfterIntent,
    AfterCatalog,
    AfterAck,
    AfterTempSync,
    AfterRecoveryValidation,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Continue,
    Interrupt,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Metrics {
    pub writes: u64,
    pub syncs: u64,
    pub written_bytes: u64,
}
/// Handles exclude a second cooperating writer. Windows opens also deny delete;
/// POSIX exclusion is advisory and is not an immutable-file claim.
pub struct WriterLock {
    _file: File,
}
impl WriterLock {
    pub fn acquire(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(3);
        }
        let mut file = options.open(path)?;
        file.try_lock()
            .map_err(|_| Error::Invalid("writer exclusion held"))?;
        if file.metadata()?.len() == 0 {
            file.write_all(b"0")?;
            file.sync_all()?;
        }
        Ok(Self { _file: file })
    }
}
fn read(path: &Path) -> Result<Value> {
    let f = File::open(path)?;
    if f.metadata()?.len() > 16 * 1024 * 1024 {
        return Err(Error::Invalid("state bound"));
    }
    let mut b = Vec::new();
    f.take(16 * 1024 * 1024 + 1).read_to_end(&mut b)?;
    if b.len() > 16 * 1024 * 1024 {
        return Err(Error::Invalid("state grew"));
    }
    Ok(encoded::parse_json(&b)?)
}
#[cfg(windows)]
fn replace_sync(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    }
    let a: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let b: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    // Temporary file was synced before this replace; WRITE_THROUGH preserves the
    // existing Windows durable-replace API contract, not a power-loss experiment.
    if unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), 1 | 8) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}
#[cfg(unix)]
fn replace_sync(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::rename(from, to)?;
    File::open(to.parent().ok_or_else(|| std::io::Error::other("parent"))?)?.sync_all()
}
#[cfg(not(any(unix, windows)))]
fn replace_sync(_: &Path, _: &Path) -> std::io::Result<()> {
    Err(std::io::Error::other("durable replacement unsupported"))
}

#[derive(Clone)]
pub struct ReadyWindow {
    pub(crate) graph: PreparedWindow,
    pub(crate) content: [u8; 32],
    pub(crate) catalog_sequence: u64,
}
impl ReadyWindow {
    pub fn check(&self) -> Result<()> {
        self.graph.check()?;
        Ok(())
    }
    pub fn for_demand(&self, ticket: &Ticket) -> Result<&PreparedWindow> {
        self.graph.check_ticket(ticket)?;
        if ticket.content() != self.content {
            return Err(Error::Invalid("current demand content"));
        }
        Ok(&self.graph)
    }
    pub fn key(&self) -> &str {
        self.graph.key()
    }
    pub fn catalog_sequence(&self) -> u64 {
        self.catalog_sequence
    }
    /// Immutable disk readiness is not a future draw or world-membership permit.
    pub fn graph(&self) -> Result<&PreparedWindow> {
        self.check()?;
        Ok(&self.graph)
    }
}
pub enum Outcome {
    Ready(ReadyWindow),
    AppliedStale,
    NoPending,
}
pub struct Config {
    pub directory: PathBuf,
    pub active: Value,
    pub active_revision: u64,
    pub world_seed: u64,
}
/// Not Send/Sync: one I/O worker owns state and filesystem cursors. Authority
/// publication/revocation remains independently thread safe and never waits on
/// file I/O. ReadyWindow/pins can travel to renderer workers.
pub struct CacheJournal {
    config: Config,
    authority: Arc<Authority>,
    validator: WindowValidator,
    _baseline: encoded::BaseOwners,
    state: Value,
    journal: PathBuf,
    catalog: PathBuf,
    _journal_lock: WriterLock,
    _catalog_lock: WriterLock,
    key: String,
    uncertain: bool,
    negative: Option<String>,
    metrics: Metrics,
    _worker: PhantomData<Rc<()>>,
}
impl CacheJournal {
    pub fn open(
        config: Config,
        authority: Arc<Authority>,
        validator: WindowValidator,
        baseline: encoded::BaseOwners,
        bootstrap: bool,
    ) -> Result<Self> {
        if !authority.source().same_owner(validator.source()) {
            return Err(Error::Invalid("canonical source owner mismatch"));
        }
        authority.source().check()?;
        baseline.validate_for(&validator)?;
        if &config.active != validator.active() {
            return Err(Error::Invalid("verified active bundle mismatch"));
        }
        if config.active["schema"] != "d2r-world-storage-bundle151/v2"
            || crate::authority::parse_sha(string(&config.active["logical"]["assemblySHA256"])?)?
                != authority.source().identity()
            || crate::authority::parse_sha(string(
                &config.active["runtimeStorage"]["manifest"]["sha256"],
            )?)? != validator.base_sha256()
        {
            return Err(Error::Invalid("active logical/storage binding"));
        }
        if config.active_revision > 9007199254740991 || config.world_seed > 9007199254740991 {
            return Err(Error::Invalid("journal numeric precision"));
        }
        fs::create_dir_all(&config.directory)?;
        let root = config.directory.canonicalize()?;
        // Never derive a mutable destination from a source packet path. The NEW
        // isolated runtime manifest and this journal must share the selected root.
        let manifest_path = PathBuf::from(string(
            &config.active["runtimeStorage"]["manifest"]["path"],
        )?)
        .canonicalize()?;
        if !manifest_path.starts_with(&root) {
            return Err(Error::Invalid(
                "mutable catalog must belong to isolated selected manifest",
            ));
        }
        let journal = root.join("journal/pipeline52.json");
        let catalog = manifest_path
            .parent()
            .ok_or(Error::Invalid("manifest parent"))?
            .join("cache-catalog50.json");
        let jl = WriterLock::acquire(&journal.with_file_name("writer52.lock"))?;
        let cl = WriterLock::acquire(&catalog.with_file_name("catalog-writer50.lock"))?;
        let key = string(&config.active["runtimeStorage"]["manifest"]["sha256"])?.to_string();
        let state = if bootstrap {
            if journal.exists() || catalog.exists() {
                return Err(Error::Invalid("fresh journal/catalog required"));
            }
            json!({"schema":"d2r-frontier-storage-journal151/v2","worldSeed":config.world_seed,"nextRevision":config.active_revision,"active":config.active,"activeRevision":config.active_revision,"session":null,"generations":{},"latest":null,"pending":null,"offers":[],"commits":[],"catalogs":{}})
        } else {
            read(&journal)?
        };
        let mut result = Self {
            config,
            authority,
            validator,
            _baseline: baseline,
            state,
            journal,
            catalog,
            _journal_lock: jl,
            _catalog_lock: cl,
            key,
            uncertain: false,
            negative: None,
            metrics: Metrics::default(),
            _worker: PhantomData,
        };
        result.validate_state(&result.state)?;
        result.validate_observed(&result.observe()?)?;
        if bootstrap {
            let initial = result.state.clone();
            result.persist(initial, &mut |_| Action::Continue)?;
        }
        Ok(result)
    }
    fn live(&self) -> Result<()> {
        if self.uncertain {
            return Err(Error::Invalid("uncertain writer requires reopen"));
        }
        self.authority.source().check()?;
        Ok(())
    }
    fn empty(&self) -> Value {
        json!({"schema":"d2r-cache-catalog-textures151/v1","sourceAssemblySHA256":self.config.active["logical"]["assemblySHA256"],"baseManifestSHA256":self.key,"sequence":0,"windows":{}})
    }
    fn validate_catalog(&self, v: &Value) -> Result<()> {
        fields(
            v,
            &[
                "schema",
                "sourceAssemblySHA256",
                "baseManifestSHA256",
                "sequence",
                "windows",
            ],
        )?;
        if v["schema"] != "d2r-cache-catalog-textures151/v1"
            || v["sourceAssemblySHA256"] != self.config.active["logical"]["assemblySHA256"]
            || v["baseManifestSHA256"] != self.key
        {
            return Err(Error::Invalid("catalog identity"));
        }
        let rows = v["windows"]
            .as_object()
            .ok_or(Error::Invalid("catalog rows"))?;
        if rows.len() > 4096 || number(&v["sequence"])? != rows.len() as u64 {
            return Err(Error::Invalid("catalog sequence/count"));
        }
        if rows
            .keys()
            .any(|k| !self.validator.base_rows()[k].is_null())
        {
            return Err(Error::Invalid("catalog replaces base window"));
        }
        Ok(())
    }
    fn validate_append(&self, before: &Value, after: &Value) -> Result<()> {
        self.validate_catalog(before)?;
        self.validate_catalog(after)?;
        if number(&after["sequence"])? != number(&before["sequence"])? + 1 {
            return Err(Error::Invalid("exact one append"));
        }
        for (k, v) in before["windows"].as_object().unwrap() {
            if &after["windows"][k] != v {
                return Err(Error::Invalid("prior row mutation/removal"));
            }
        }
        Ok(())
    }
    fn validate_state(&self, s: &Value) -> Result<()> {
        fields(
            s,
            &[
                "schema",
                "worldSeed",
                "nextRevision",
                "active",
                "activeRevision",
                "session",
                "generations",
                "latest",
                "pending",
                "offers",
                "commits",
                "catalogs",
            ],
        )?;
        if s["schema"] != "d2r-frontier-storage-journal151/v2"
            || s["active"] != self.config.active
            || number(&s["worldSeed"])? != self.config.world_seed
            || number(&s["activeRevision"])? != self.config.active_revision
        {
            return Err(Error::Invalid("journal active identity"));
        }
        if number(&s["nextRevision"])? != self.config.active_revision
            || !s["latest"].is_null()
            || !s["pending"].is_null()
            || !s["session"].is_null()
            || s["generations"] != json!({})
            || s["offers"] != json!([])
            || s["commits"] != json!([])
        {
            return Err(Error::Invalid("whole-world state unsupported"));
        }
        let history = s["catalogs"].as_object().ok_or(Error::Invalid("history"))?;
        if history.len() > 1 {
            return Err(Error::Invalid("foreign catalog history"));
        }
        for (key, h) in history {
            if key != &self.key {
                return Err(Error::Invalid("catalog history key"));
            }
            fields(h, &["manifest", "accepted", "pending"])?;
            if h["manifest"] != self.config.active["runtimeStorage"]["manifest"] {
                return Err(Error::Invalid("manifest alias"));
            }
            self.validate_catalog(&h["accepted"])?;
            if !h["pending"].is_null() {
                self.validate_append(&h["accepted"], &h["pending"])?;
            }
        }
        Ok(())
    }
    fn observe(&self) -> Result<Value> {
        let v = if self.catalog.exists() {
            read(&self.catalog)?
        } else {
            self.empty()
        };
        self.validate_catalog(&v)?;
        Ok(v)
    }
    fn validate_observed(&self, o: &Value) -> Result<()> {
        let h = &self.state["catalogs"][&self.key];
        if h.is_null() {
            if o != &self.empty() {
                return Err(Error::Invalid("unjournaled catalog"));
            }
        } else if o != &h["accepted"] && (h["pending"].is_null() || o != &h["pending"]) {
            return Err(Error::Invalid(
                "catalog rollback/rewrite/unconfirmed append",
            ));
        }
        Ok(())
    }
    fn hook(&mut self, stage: Stage, hook: &mut dyn FnMut(Stage) -> Action) -> Result<()> {
        if hook(stage) == Action::Interrupt {
            self.uncertain = true;
            return Err(Error::Interrupted(stage));
        }
        Ok(())
    }
    fn atomic(
        &mut self,
        path: &Path,
        value: &Value,
        hook: &mut dyn FnMut(Stage) -> Action,
    ) -> Result<()> {
        if self.uncertain {
            return Err(Error::Invalid("uncertain writer"));
        }
        if path != self.journal && path != self.catalog {
            return Err(Error::Invalid("unsupported durable destination"));
        }
        let mut bytes = serde_json::to_vec(value)?;
        bytes.push(b'\n');
        if bytes.len() > 16 * 1024 * 1024 {
            return Err(Error::Invalid("state size"));
        }
        if let Some(p) = path.parent() {
            fs::create_dir_all(p)?;
        }
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| Error::Invalid("temporary clock"))?
            .as_nanos();
        let temp = path.with_extension(format!(
            "json.rust-{}-{time}-{serial}",
            std::process::id()
        ));
        let result = (|| {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            self.metrics.syncs += 1;
            drop(file);
            self.hook(Stage::AfterTempSync, hook)?;
            replace_sync(&temp, path)?;
            self.metrics.writes += 1;
            self.metrics.written_bytes += bytes.len() as u64;
            Ok(())
        })();
        if result.is_err() {
            self.uncertain = true;
        }
        result
    }
    fn persist(&mut self, next: Value, hook: &mut dyn FnMut(Stage) -> Action) -> Result<()> {
        self.validate_state(&next)?;
        self.atomic(&self.journal.clone(), &next, hook)?;
        self.state = next;
        Ok(())
    }
    fn history(&self, accepted: Value, pending: Value) -> Value {
        json!({"manifest":self.config.active["runtimeStorage"]["manifest"],"accepted":accepted,"pending":pending})
    }
    fn intent(
        &mut self,
        before: &Value,
        after: &Value,
        _permit: &ClaimedIntent,
        hook: &mut dyn FnMut(Stage) -> Action,
    ) -> Result<()> {
        self.validate_observed(before)?;
        if !self.state["catalogs"][&self.key]["pending"].is_null() {
            return Err(Error::Invalid("pending recovery first"));
        }
        self.validate_append(before, after)?;
        let mut next = self.state.clone();
        next["catalogs"][&self.key] = self.history(before.clone(), after.clone());
        self.persist(next, hook)
    }
    fn ack(&mut self, after: &Value, hook: &mut dyn FnMut(Stage) -> Action) -> Result<()> {
        if self.observe()? != *after || self.state["catalogs"][&self.key]["pending"] != *after {
            return Err(Error::Invalid("ACK must match exact pending catalog"));
        }
        let mut next = self.state.clone();
        next["catalogs"][&self.key] = self.history(after.clone(), Value::Null);
        self.persist(next, hook)
    }
    pub fn state(&self) -> &Value {
        &self.state
    }
    pub fn metrics(&self) -> Metrics {
        self.metrics
    }
    /// The original immutable base manifest/transaction is already accepted by
    /// open() and held by BaseOwners. Resolve it through the SAME validator and
    /// current demand checks without appending a duplicate catalog row or ACK.
    /// Disk/source readiness remains distinct from GPU residency/publication.
    pub fn base_ready(
        &self,
        resolver: &mut dyn Resolver,
        key: &str,
        ticket: &Ticket,
    ) -> Result<ReadyWindow> {
        self.live()?;
        self._baseline.validate_for(&self.validator)?;
        let observed = self.observe()?;
        self.validate_observed(&observed)?;
        let row = self.validator.base_rows().get(key)
            .filter(|v| !v.is_null())
            .ok_or(Error::Invalid("key absent from immutable base"))?;
        let graph = self.validator.validate(resolver, key, row, Some(ticket))?;
        let content = self.validator.demand_content(key, row)?;
        self.live()?;
        graph.check_ticket(ticket)?;
        if self.observe()? != observed {
            return Err(Error::Invalid("catalog changed during base readiness"));
        }
        Ok(ReadyWindow {
            graph,
            content,
            // Zero only for the actual empty catalog. Existing accepted catalog
            // sequence is observed provenance, not an invented append/ACK.
            catalog_sequence: number(&observed["sequence"])?,
        })
    }
    pub fn append(
        &mut self,
        resolver: &mut dyn Resolver,
        key: &str,
        row: &Value,
        ticket: &Ticket,
        hook: &mut dyn FnMut(Stage) -> Action,
    ) -> Result<Outcome> {
        self.live()?;
        let observed = self.observe()?;
        self.validate_observed(&observed)?;
        if !self.state["catalogs"][&self.key]["pending"].is_null() {
            return Err(Error::Invalid("recover pending before live append"));
        }
        let graph = self.validator.validate(resolver, key, row, Some(ticket))?;
        let content = self.validator.demand_content(key, row)?;
        let existing = &observed["windows"][key];
        if !existing.is_null() {
            if existing != row {
                return Err(Error::Invalid("immutable row rebound"));
            }
            graph.check_ticket(ticket)?;
            return Ok(Outcome::Ready(ReadyWindow {
                graph,
                content,
                catalog_sequence: number(&observed["sequence"])?,
            }));
        }
        if !self.validator.base_rows()[key].is_null() {
            return Err(Error::Invalid("cannot append base window"));
        }
        let mut after = observed.clone();
        after["sequence"] = json!(number(&observed["sequence"])? + 1);
        after["windows"][key] = row.clone();
        self.hook(Stage::BeforeClaim, hook)?;
        let permit = self.authority.claim(ticket)?;
        self.hook(Stage::AfterClaim, hook)?;
        self.intent(&observed, &after, &permit, hook)?;
        self.hook(Stage::AfterIntent, hook)?;
        if !permit.current() {
            return Ok(Outcome::AppliedStale);
        }
        if self.observe()? != observed {
            return Err(Error::Invalid("catalog changed after intent"));
        }
        self.atomic(&self.catalog.clone(), &after, hook)?;
        self.hook(Stage::AfterCatalog, hook)?;
        if !permit.current() {
            return Ok(Outcome::AppliedStale);
        }
        self.ack(&after, hook)?;
        self.hook(Stage::AfterAck, hook)?;
        if !permit.current() {
            return Ok(Outcome::AppliedStale);
        }
        graph.check_ticket(ticket)?;
        Ok(Outcome::Ready(ReadyWindow {
            graph,
            content,
            catalog_sequence: number(&after["sequence"])?,
        }))
    }
    pub fn recover(
        &mut self,
        resolver: &mut dyn Resolver,
        hook: &mut dyn FnMut(Stage) -> Action,
    ) -> Result<Outcome> {
        self.live()?;
        let observed = self.observe()?;
        self.validate_observed(&observed)?;
        let history = &self.state["catalogs"][&self.key];
        if history.is_null() || history["pending"].is_null() {
            return Ok(Outcome::NoPending);
        }
        let before = history["accepted"].clone();
        let after = history["pending"].clone();
        self.validate_append(&before, &after)?;
        let (key, row) = after["windows"]
            .as_object()
            .unwrap()
            .iter()
            .find(|(k, _)| before["windows"][*k].is_null())
            .ok_or(Error::Invalid("missing pending delta"))?;
        // BOTH branches freshly validate the complete source graph and present budget.
        // Disk equality alone never acknowledges a pending transaction.
        let fingerprint = encoded::digest(&after)?;
        if self.negative.as_ref() == Some(&fingerprint) {
            return Err(Error::Invalid(
                "rejected pending requires restart or different intent",
            ));
        }
        let graph = match self.validator.validate(resolver, key, row, None) {
            Ok(v) => v,
            Err(e) => {
                self.negative = Some(fingerprint);
                return Err(e.into());
            }
        };
        let content = self.validator.demand_content(key, row)?;
        self.hook(Stage::AfterRecoveryValidation, hook)?;
        self.live()?;
        if self.observe()? != observed {
            return Err(Error::Invalid("catalog changed during recovery"));
        }
        if observed != after {
            let permit = self.authority.claim_recovery()?;
            self.atomic(&self.catalog.clone(), &after, hook)?;
            if !permit.current() {
                return Ok(Outcome::AppliedStale);
            }
        }
        self.hook(Stage::AfterCatalog, hook)?;
        let permit = self.authority.claim_recovery()?;
        self.ack(&after, hook)?;
        self.hook(Stage::AfterAck, hook)?;
        if !permit.current() {
            return Ok(Outcome::AppliedStale);
        }
        self.negative = None;
        Ok(Outcome::Ready(ReadyWindow {
            graph,
            content,
            catalog_sequence: number(&after["sequence"])?,
        }))
    }
}
