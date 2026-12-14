//! modules: the module framework and its init graph (wiki: Technical/Module system and init graph).
//!
//! The engine supplies only this framework; every game binary owns one init root that builds a
//! [`Registry`] from the modules it links (Cargo features), applies the runtime [`Switches`] and starts
//! a [`Boot`]. The root opens the phases when their inputs exist ([`Boot::open`]); each module runs on
//! its own thread as soon as its phase is open and its dependencies finished, so independent inits run
//! in parallel. The root waits for a module where it first needs its handle ([`Boot::wait`], always
//! with a deadline) and prints the timing lines ([`Boot::report`]).
//!
//! Failure isolation: an `Err` or a panic inside `init` fails that module only; modules that depend on
//! it are skipped; everything else continues. Nothing in here runs on the caller's (window) thread
//! except the bookkeeping of `open`, `wait` and `take`.
//!
//! Pure `std`; no dependencies.

use std::any::{Any, TypeId};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

/// Start phases in their order. A phase is opened by the root once its inputs exist; a module of a phase
/// runs when its phase (and every earlier one) is open. A module whose dependency belongs to a later
/// phase simply waits for that dependency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Phase {
    /// Process start: options, environment, caches, file indexes.
    Config,
    /// CPU preparation: tables, assets, decoding, network logons.
    Cpu,
    /// The GPU device exists: pipelines, GPU resources.
    Device,
    /// The UI host exists.
    Ui,
    /// The world is ready; last-minute work before the first interactive frame.
    Ready,
}

impl Phase {
    pub const ALL: [Phase; 5] = [Phase::Config, Phase::Cpu, Phase::Device, Phase::Ui, Phase::Ready];
    pub fn label(self) -> &'static str {
        match self {
            Phase::Config => "config",
            Phase::Cpu => "cpu",
            Phase::Device => "device",
            Phase::Ui => "ui",
            Phase::Ready => "ready",
        }
    }
}

/// What a module's init returns; the root takes it with [`Boot::take`].
pub type Handle = Box<dyn Any + Send>;

/// One module of a game. `name` is its stable id (dependencies, switches, log lines).
pub trait Module: Send + 'static {
    fn name(&self) -> &'static str;
    /// Ids of the modules whose init must finish first (their services are then available).
    fn deps(&self) -> Vec<&'static str> {
        Vec::new()
    }
    fn phase(&self) -> Phase {
        Phase::Cpu
    }
    /// The module's existing off switch (`D2R_…`): the value `0` (or `off`) disables the module the same
    /// way as `D2R_MODULE_<NAME>=0`, so earlier switches keep working.
    fn legacy_off(&self) -> Option<&'static str> {
        None
    }
    /// Runs on the module's own thread.
    fn init(self: Box<Self>, ctx: &InitCtx) -> Result<Handle, String>;
}

/// A module from a closure (tests, small roots).
pub struct FnModule<F> {
    pub name: &'static str,
    pub phase: Phase,
    pub deps: Vec<&'static str>,
    pub legacy_off: Option<&'static str>,
    pub init: F,
}

impl<F> FnModule<F>
where
    F: FnOnce(&InitCtx) -> Result<Handle, String> + Send + 'static,
{
    pub fn new(name: &'static str, phase: Phase, init: F) -> Self {
        FnModule { name, phase, deps: Vec::new(), legacy_off: None, init }
    }
    pub fn after(mut self, deps: &[&'static str]) -> Self {
        self.deps.extend_from_slice(deps);
        self
    }
    pub fn legacy(mut self, var: &'static str) -> Self {
        self.legacy_off = Some(var);
        self
    }
}

impl<F> Module for FnModule<F>
where
    F: FnOnce(&InitCtx) -> Result<Handle, String> + Send + 'static,
{
    fn name(&self) -> &'static str {
        self.name
    }
    fn deps(&self) -> Vec<&'static str> {
        self.deps.clone()
    }
    fn phase(&self) -> Phase {
        self.phase
    }
    fn legacy_off(&self) -> Option<&'static str> {
        self.legacy_off
    }
    fn init(self: Box<Self>, ctx: &InitCtx) -> Result<Handle, String> {
        (self.init)(ctx)
    }
}

/// Shared services by type: the root provides them before opening a phase, modules may provide more for
/// their dependents.
#[derive(Default)]
pub struct Services {
    map: Mutex<BTreeMap<TypeIdKey, Arc<dyn Any + Send + Sync>>>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct TypeIdKey(TypeId);

impl Services {
    pub fn provide<T: Any + Send + Sync>(&self, value: T) {
        self.provide_arc(Arc::new(value));
    }
    pub fn provide_arc<T: Any + Send + Sync>(&self, value: Arc<T>) {
        lock(&self.map).insert(TypeIdKey(TypeId::of::<T>()), value);
    }
    pub fn get<T: Any + Send + Sync>(&self) -> Option<Arc<T>> {
        let any = lock(&self.map).get(&TypeIdKey(TypeId::of::<T>())).cloned()?;
        any.downcast::<T>().ok()
    }
}

/// What a module's init sees.
pub struct InitCtx {
    name: &'static str,
    services: Arc<Services>,
    cancel: Arc<AtomicBool>,
}

impl InitCtx {
    pub fn name(&self) -> &'static str {
        self.name
    }
    /// A service by type (provided by the root or by a finished dependency).
    pub fn service<T: Any + Send + Sync>(&self) -> Option<Arc<T>> {
        self.services.get::<T>()
    }
    /// A required service; the error names the module and the type.
    pub fn require<T: Any + Send + Sync>(&self) -> Result<Arc<T>, String> {
        self.service::<T>().ok_or_else(|| format!("{}: service {} not provided", self.name, std::any::type_name::<T>()))
    }
    /// Publishes a service for the modules that depend on this one.
    pub fn provide<T: Any + Send + Sync>(&self, value: T) {
        self.services.provide(value);
    }
    /// Set when the root stops the boot (process exit, stop request); long inits may check it.
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// Runtime switches. `D2R_MODULES=-a,-b` excludes modules, `D2R_MODULES=only:a,b` keeps only those,
/// `D2R_MODULE_<NAME>=0` (name upper case, `-` as `_`) excludes one, and a module's legacy switch
/// (`legacy_off`) `=0` / `off` excludes it too.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Switches {
    only: Option<BTreeSet<String>>,
    off: BTreeSet<String>,
}

impl Switches {
    pub fn from_env() -> Self {
        Self::parse(std::env::var("D2R_MODULES").ok().as_deref())
    }
    pub fn parse(spec: Option<&str>) -> Self {
        let mut s = Switches::default();
        let Some(spec) = spec.map(str::trim).filter(|v| !v.is_empty()) else { return s };
        if let Some(list) = spec.strip_prefix("only:") {
            s.only = Some(list.split(',').map(|v| v.trim().to_ascii_lowercase()).filter(|v| !v.is_empty()).collect());
            return s;
        }
        for item in spec.split(',').map(str::trim).filter(|v| !v.is_empty()) {
            if let Some(name) = item.strip_prefix('-') {
                s.off.insert(name.trim().to_ascii_lowercase());
            }
        }
        s
    }
    /// Why `module` is switched off, if it is. `env` looks up an environment variable.
    pub fn off_reason(&self, module: &dyn Module, env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
        let name = module.name().to_ascii_lowercase();
        if let Some(only) = &self.only
            && !only.contains(&name)
        {
            return Some("D2R_MODULES only-list".into());
        }
        if self.off.contains(&name) {
            return Some(format!("D2R_MODULES=-{name}"));
        }
        let var = format!("D2R_MODULE_{}", name.to_ascii_uppercase().replace('-', "_"));
        if env(&var).is_some_and(|v| is_off(&v)) {
            return Some(format!("{var}=0"));
        }
        if let Some(var) = module.legacy_off()
            && env(var).is_some_and(|v| is_off(&v))
        {
            return Some(format!("{var}=0"));
        }
        None
    }
}

fn is_off(v: &str) -> bool {
    matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
}

/// The modules a root links, before the start.
#[derive(Default)]
pub struct Registry {
    modules: Vec<Box<dyn Module>>,
    refused: Vec<(&'static str, String)>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }
    /// Adds a module; a second module with the same id is refused (reported, not started).
    pub fn add(&mut self, module: impl Module) -> &mut Self {
        self.add_boxed(Box::new(module))
    }
    pub fn add_boxed(&mut self, module: Box<dyn Module>) -> &mut Self {
        let name = module.name();
        if self.modules.iter().any(|m| m.name() == name) {
            self.refused.push((name, "duplicate module id".into()));
        } else {
            self.modules.push(module);
        }
        self
    }
    pub fn names(&self) -> Vec<&'static str> {
        self.modules.iter().map(|m| m.name()).collect()
    }
    /// Starts the graph with the process environment's switches.
    pub fn start(self, switches: &Switches) -> Boot {
        self.start_with(switches, &|var| std::env::var(var).ok())
    }
    /// Starts the graph; `env` looks up the switch variables (tests).
    pub fn start_with(self, switches: &Switches, env: &dyn Fn(&str) -> Option<String>) -> Boot {
        let t0 = Instant::now();
        let mut slots = BTreeMap::new();
        let mut order = Vec::new();
        for module in self.modules {
            let name = module.name();
            let deps = module.deps();
            let phase = module.phase();
            let state = match switches.off_reason(module.as_ref(), env) {
                Some(why) => State::Off(why),
                None => State::Pending(module),
            };
            order.push(name);
            slots.insert(name, Slot { phase, deps, state, eligible: None, started: None, finished: None, blocked: Duration::ZERO, taken: false });
        }
        let mut refused = Vec::new();
        for (name, why) in self.refused {
            refused.push(format!("MODULE {name} refused: {why}"));
        }
        let inner = Arc::new(Inner {
            t0,
            state: Mutex::new(Graph { slots, order, open: BTreeSet::new() }),
            changed: Condvar::new(),
            services: Arc::new(Services::default()),
            cancel: Arc::new(AtomicBool::new(false)),
        });
        {
            let mut g = lock(&inner.state);
            mark_cycles(&mut g);
            settle(&inner, &mut g);
        }
        Boot { inner, refused }
    }
}

/// A module's state in the running graph.
enum State {
    Pending(Box<dyn Module>),
    Running,
    Done(Option<Handle>),
    Failed(String),
    Skipped(String),
    Off(String),
}

/// The finished (or current) status of one module, as the root sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Its phase is not open yet or a dependency is still running.
    Waiting,
    Running,
    Done,
    Failed(String),
    /// A dependency failed, was skipped or is off.
    Skipped(String),
    /// Switched off at run time.
    Off(String),
}

impl Status {
    pub fn finished(&self) -> bool {
        !matches!(self, Status::Waiting | Status::Running)
    }
    pub fn label(&self) -> &'static str {
        match self {
            Status::Waiting => "waiting",
            Status::Running => "running",
            Status::Done => "done",
            Status::Failed(_) => "failed",
            Status::Skipped(_) => "skipped",
            Status::Off(_) => "off",
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Status::Failed(why) | Status::Skipped(why) | Status::Off(why) => write!(f, "{} ({why})", self.label()),
            _ => f.write_str(self.label()),
        }
    }
}

struct Slot {
    phase: Phase,
    deps: Vec<&'static str>,
    state: State,
    eligible: Option<Instant>,
    started: Option<Instant>,
    finished: Option<Instant>,
    /// Time the root spent blocked in `wait` for this module.
    blocked: Duration,
    taken: bool,
}

impl Slot {
    fn status(&self) -> Status {
        match &self.state {
            State::Pending(_) => Status::Waiting,
            State::Running => Status::Running,
            State::Done(_) => Status::Done,
            State::Failed(why) => Status::Failed(why.clone()),
            State::Skipped(why) => Status::Skipped(why.clone()),
            State::Off(why) => Status::Off(why.clone()),
        }
    }
}

struct Graph {
    slots: BTreeMap<&'static str, Slot>,
    order: Vec<&'static str>,
    open: BTreeSet<Phase>,
}

struct Inner {
    t0: Instant,
    state: Mutex<Graph>,
    changed: Condvar,
    services: Arc<Services>,
    cancel: Arc<AtomicBool>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Modules on a dependency cycle fail (they could never start).
fn mark_cycles(g: &mut Graph) {
    let names: Vec<&'static str> = g.order.clone();
    for name in names {
        // Depth-first search from `name` through the dependency edges looking for `name` again.
        let mut stack: Vec<&'static str> = g.slots.get(name).map(|s| s.deps.clone()).unwrap_or_default();
        let mut seen = BTreeSet::new();
        let mut cyclic = false;
        while let Some(d) = stack.pop() {
            if d == name {
                cyclic = true;
                break;
            }
            if seen.insert(d)
                && let Some(s) = g.slots.get(d)
            {
                stack.extend(s.deps.iter().copied());
            }
        }
        if cyclic && let Some(s) = g.slots.get_mut(name) && matches!(s.state, State::Pending(_)) {
            s.state = State::Failed("dependency cycle".into());
            s.finished = Some(Instant::now());
        }
    }
}

/// Propagates skips and starts every module whose phase is open and whose dependencies are done.
fn settle(inner: &Arc<Inner>, g: &mut Graph) {
    loop {
        let mut progressed = false;
        let names = g.order.clone();
        for name in names {
            let Some(slot) = g.slots.get(name) else { continue };
            if !matches!(slot.state, State::Pending(_)) {
                continue;
            }
            // A missing, failed, skipped or switched-off dependency skips this module.
            let mut skip = None;
            let mut ready = true;
            for dep in &slot.deps {
                match g.slots.get(dep).map(|d| &d.state) {
                    None => {
                        skip = Some(format!("dependency {dep} not linked"));
                        break;
                    }
                    Some(State::Done(_)) => {}
                    Some(State::Failed(_)) => {
                        skip = Some(format!("dependency {dep} failed"));
                        break;
                    }
                    Some(State::Skipped(_)) => {
                        skip = Some(format!("dependency {dep} skipped"));
                        break;
                    }
                    Some(State::Off(_)) => {
                        skip = Some(format!("dependency {dep} off"));
                        break;
                    }
                    Some(State::Pending(_) | State::Running) => ready = false,
                }
            }
            let phase_open = Phase::ALL.iter().filter(|p| **p <= slot.phase).all(|p| g.open.contains(p));
            let slot = g.slots.get_mut(name).expect("slot");
            if let Some(why) = skip {
                slot.state = State::Skipped(why);
                slot.finished = Some(Instant::now());
                progressed = true;
                continue;
            }
            if !(ready && phase_open) {
                continue;
            }
            let State::Pending(module) = std::mem::replace(&mut slot.state, State::Running) else { unreachable!() };
            slot.eligible = Some(Instant::now());
            spawn(inner, name, module, slot);
            progressed = true;
        }
        if !progressed {
            break;
        }
    }
    inner.changed.notify_all();
}

fn spawn(inner: &Arc<Inner>, name: &'static str, module: Box<dyn Module>, slot: &mut Slot) {
    let worker = inner.clone();
    let ctx = InitCtx { name, services: inner.services.clone(), cancel: inner.cancel.clone() };
    // The module could fail to start only when the OS refuses the thread; that fails this module.
    let (tx, rx) = std::sync::mpsc::channel::<Box<dyn Module>>();
    let spawned = std::thread::Builder::new().name(format!("module {name}")).spawn(move || {
        let Ok(module) = rx.recv() else { return };
        {
            let mut g = lock(&worker.state);
            if let Some(s) = g.slots.get_mut(name) {
                s.started = Some(Instant::now());
            }
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| module.init(&ctx)));
        let state = match result {
            Ok(Ok(handle)) => State::Done(Some(handle)),
            Ok(Err(why)) => State::Failed(why),
            Err(panic) => State::Failed(format!("panicked: {}", panic_text(&panic))),
        };
        let mut g = lock(&worker.state);
        if let Some(s) = g.slots.get_mut(name) {
            s.state = state;
            s.finished = Some(Instant::now());
        }
        settle(&worker, &mut g);
    });
    match spawned {
        Ok(_) => {
            let _ = tx.send(module);
        }
        Err(e) => {
            slot.state = State::Failed(format!("thread not started: {e}"));
            slot.finished = Some(Instant::now());
        }
    }
}

fn panic_text(p: &Box<dyn Any + Send>) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        "non-text panic".into()
    }
}

/// A wait that ended before the module finished.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimedOut {
    pub module: &'static str,
    pub status: Status,
    pub after: Duration,
}

impl fmt::Display for TimedOut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "module {} still {} after {:.0} ms", self.module, self.status, self.after.as_secs_f64() * 1000.)
    }
}

/// One module's timing record (milliseconds since the boot start).
#[derive(Clone, Debug, PartialEq)]
pub struct Timing {
    pub name: &'static str,
    pub phase: Phase,
    pub status: Status,
    /// When the phase was open and the dependencies were done.
    pub eligible_ms: Option<f64>,
    pub started_ms: Option<f64>,
    pub finished_ms: Option<f64>,
    /// Init run time (start → finish).
    pub run_ms: Option<f64>,
    /// Time the root spent blocked waiting for it.
    pub blocked_ms: f64,
}

impl Timing {
    pub fn line(&self) -> String {
        let f = |v: Option<f64>| v.map_or("-".to_owned(), |v| format!("{v:.1}"));
        format!(
            "MODULE {} {} phase {} start +{} ms run {} ms done +{} ms root blocked {:.1} ms",
            self.name, self.status, self.phase.label(), f(self.started_ms), f(self.run_ms), f(self.finished_ms), self.blocked_ms
        )
    }
}

/// The running init graph of one game root.
pub struct Boot {
    inner: Arc<Inner>,
    refused: Vec<String>,
}

impl Boot {
    /// Services the modules can read (provide them before opening the phase that needs them).
    pub fn services(&self) -> &Services {
        &self.inner.services
    }
    pub fn provide<T: Any + Send + Sync>(&self, value: T) -> &Self {
        self.inner.services.provide(value);
        self
    }
    /// Opens `phase` (and every earlier one) and starts the modules that became eligible.
    pub fn open(&self, phase: Phase) {
        let mut g = lock(&self.inner.state);
        for p in Phase::ALL.into_iter().filter(|p| *p <= phase) {
            g.open.insert(p);
        }
        settle(&self.inner, &mut g);
    }
    pub fn is_open(&self, phase: Phase) -> bool {
        lock(&self.inner.state).open.contains(&phase)
    }
    /// Whether `name` is linked (registered) at all.
    pub fn linked(&self, name: &str) -> bool {
        lock(&self.inner.state).slots.contains_key(name)
    }
    pub fn status(&self, name: &str) -> Option<Status> {
        lock(&self.inner.state).slots.get(name).map(Slot::status)
    }
    /// Blocks until `name` finished (done, failed, skipped or off) or `timeout` passed. Unknown names are
    /// `Off("not linked")`. A timeout leaves the module running; a later wait can still get it.
    pub fn wait(&self, name: &str, timeout: Duration) -> Result<Status, TimedOut> {
        let start = Instant::now();
        let deadline = start + timeout;
        let mut g = lock(&self.inner.state);
        loop {
            let Some(slot) = g.slots.get(name) else { return Ok(Status::Off("not linked".into())) };
            let status = slot.status();
            if status.finished() {
                if let Some(s) = g.slots.get_mut(name) {
                    s.blocked += start.elapsed();
                }
                return Ok(status);
            }
            let now = Instant::now();
            if now >= deadline {
                let module = g.slots.get_key_value(name).map(|(k, _)| *k).unwrap_or("?");
                if let Some(s) = g.slots.get_mut(name) {
                    s.blocked += start.elapsed();
                }
                return Err(TimedOut { module, status, after: start.elapsed() });
            }
            g = self.inner.changed.wait_timeout(g, deadline - now).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
    /// Waits for every started or startable module (modules of unopened phases are not waited for).
    pub fn wait_all(&self, timeout: Duration) -> Result<(), Vec<TimedOut>> {
        let deadline = Instant::now() + timeout;
        let names: Vec<&'static str> = lock(&self.inner.state).order.clone();
        let mut late = Vec::new();
        for name in names {
            let unopened = {
                let g = lock(&self.inner.state);
                g.slots.get(name).is_some_and(|s| {
                    matches!(s.state, State::Pending(_)) && !Phase::ALL.iter().filter(|p| **p <= s.phase).all(|p| g.open.contains(p))
                })
            };
            if unopened {
                continue;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if let Err(t) = self.wait(name, left) {
                late.push(t);
            }
        }
        if late.is_empty() { Ok(()) } else { Err(late) }
    }
    /// Takes the handle of a finished module once (non-blocking). `None` when it is not done, already
    /// taken, or of another type.
    pub fn take<T: Any + Send>(&self, name: &str) -> Option<T> {
        let mut g = lock(&self.inner.state);
        let slot = g.slots.get_mut(name)?;
        let State::Done(handle) = &mut slot.state else { return None };
        if !handle.as_ref().is_some_and(|h| (**h).is::<T>()) {
            return None;
        }
        let any = handle.take()?;
        slot.taken = true;
        any.downcast::<T>().ok().map(|b| *b)
    }
    /// `wait` then `take`; the error text names why there is no handle.
    pub fn wait_take<T: Any + Send>(&self, name: &str, timeout: Duration) -> Result<T, String> {
        match self.wait(name, timeout) {
            Ok(Status::Done) => self.take::<T>(name).ok_or_else(|| format!("module {name}: handle already taken or of another type")),
            Ok(status) => Err(format!("module {name} {status}")),
            Err(t) => Err(t.to_string()),
        }
    }
    /// Asks long inits to stop early (they check [`InitCtx::cancelled`]).
    pub fn cancel(&self) {
        self.inner.cancel.store(true, Ordering::Relaxed);
    }
    /// Timing records in registration order.
    pub fn timings(&self) -> Vec<Timing> {
        let g = lock(&self.inner.state);
        let ms = |t: Option<Instant>| t.map(|t| t.saturating_duration_since(self.inner.t0).as_secs_f64() * 1000.);
        g.order
            .iter()
            .filter_map(|name| g.slots.get(name).map(|s| (name, s)))
            .map(|(name, s)| Timing {
                name,
                phase: s.phase,
                status: s.status(),
                eligible_ms: ms(s.eligible),
                started_ms: ms(s.started),
                finished_ms: ms(s.finished),
                run_ms: s.started.zip(s.finished).map(|(a, b)| b.saturating_duration_since(a).as_secs_f64() * 1000.),
                blocked_ms: s.blocked.as_secs_f64() * 1000.,
            })
            .collect()
    }
    /// The log lines: refused registrations, one `MODULE` line per module and a `MODULES` summary.
    pub fn report(&self) -> Vec<String> {
        let timings = self.timings();
        let mut lines = self.refused.clone();
        lines.extend(timings.iter().map(Timing::line));
        let done = timings.iter().filter(|t| t.status == Status::Done).count();
        let last = timings.iter().filter_map(|t| t.finished_ms).fold(0f64, f64::max);
        let blocked: f64 = timings.iter().map(|t| t.blocked_ms).sum();
        let slowest = timings.iter().filter_map(|t| t.run_ms.map(|r| (t.name, r))).max_by(|a, b| a.1.total_cmp(&b.1));
        lines.push(format!(
            "MODULES {done}/{} done, last finished +{last:.1} ms, root blocked {blocked:.1} ms{}",
            timings.len(),
            slowest.map_or(String::new(), |(n, r)| format!(", slowest {n} {r:.1} ms"))
        ));
        lines
    }
}
