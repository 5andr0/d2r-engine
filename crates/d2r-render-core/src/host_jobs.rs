//! Worker receipts for the exclusive renderer host. Standalone callers retain native thread handles.
pub mod upload_epoch;
pub mod entry;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

#[derive(Default)]
struct Jobs {
    closed: bool,
    threads: Vec<thread::JoinHandle<()>>,
    failures: Vec<String>,
}

#[derive(Default)]
struct Generation {
    entry: std::sync::OnceLock<Arc<entry::Entry>>,
    #[cfg(feature = "map-viewer")]
    objects: std::sync::OnceLock<Arc<dyn WorldObjectsSlot>>,
    #[cfg(feature = "map-viewer")]
    images: std::sync::OnceLock<Arc<dyn std::any::Any + Send + Sync>>,
    jobs: Mutex<Jobs>,
    monitor: Arc<MonitorStop>,
    reaper: Mutex<()>,
    uploads: Arc<upload_epoch::Epoch>,
}
static ACTIVE: Mutex<Option<Arc<Generation>>> = Mutex::new(None);
thread_local! {
    // None is an entry thread. Some(None) is a child launched by a standalone renderer.
    static BINDING: std::cell::RefCell<Option<Option<Arc<Generation>>>> = const { std::cell::RefCell::new(None) };
}
fn current() -> Option<Arc<Generation>> {
    BINDING
        .with(|b| b.borrow().clone())
        .unwrap_or_else(|| ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).clone())
}

// The typed accessors (`bind_app_images`, `world_objects`, ...) are in d2r-render-skills.
#[cfg(feature = "map-viewer")]
pub trait WorldObjectsSlot: std::any::Any + Send + Sync {
    fn retire(&self) -> Result<(), String>;
}
#[cfg(feature = "map-viewer")]
pub fn bind_app_images_any(images: Arc<dyn std::any::Any + Send + Sync>) -> Result<(), String> {
    let owner=current().ok_or("missing renderer host for app image retention")?;
    owner.images.set(images).map_err(|_|"duplicate renderer app image retention".into())
}
#[cfg(feature = "map-viewer")]
pub fn app_images_any() -> Option<Arc<dyn std::any::Any + Send + Sync>> {
    current().and_then(|owner|owner.images.get().cloned())
}
#[cfg(feature = "map-viewer")]
pub fn bind_world_objects_with(world: impl FnOnce() -> Result<Arc<dyn WorldObjectsSlot>, String>) -> Result<(), String> {
    let owner = current().ok_or("missing object FX host generation")?;
    let world = world()?;
    owner.objects.set(world).map_err(|_| "duplicate object FX owner".into())
}
#[cfg(feature = "map-viewer")]
pub fn world_objects_any() -> Option<Arc<dyn WorldObjectsSlot>> {
    current().and_then(|owner| owner.objects.get().cloned())
}
// Installed only by an opted-in leased World constructor, before it starts cast work.
pub fn bind_entry(lease: (u64, u64), before: u64) -> Option<Arc<entry::Entry>> {
    let owner = current()?;
    let entry = Arc::new(entry::Entry::new(lease, before));
    owner.entry.set(entry.clone()).ok()?;
    Some(entry)
}

pub fn entry() -> Option<Arc<entry::Entry>> {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ENABLED.get_or_init(|| std::env::var_os("D2R_ENTRY_TIMING").is_some_and(|v| v == "1")) {
        return None;
    }
    let owner = current()?;
    let entry = owner.entry.get()?;
    if owner.jobs.lock().ok()?.closed { return None }
    Some(entry.clone())
}

pub struct Scope(Arc<Generation>);
impl Scope {
    // The existing HostScope CAS has already excluded every other attached opener.
    pub fn begin() -> Self {
        let owner = Arc::new(Generation::default());
        let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        assert!(active.is_none(), "renderer worker generation still owned");
        *active = Some(owner.clone());
        Self(owner)
    }
    pub fn finish(&self) -> Result<(), String> {
        self.seal();
        self.0.uploads.wait_for_calls();
        let _reap = self.0.reaper.lock().unwrap_or_else(|e| e.into_inner());
        let threads = {
            let mut jobs = self.0.jobs.lock().unwrap_or_else(|e| e.into_inner());
            jobs.closed = true;
            std::mem::take(&mut jobs.threads)
        };
        // Nested launches can acquire the lock, see the closed generation and use their ordinary refusal path.
        for job in threads {
            let name = job.thread().name().unwrap_or("renderer worker").to_owned();
            if job.join().is_err() {
                record(&self.0, format!("{name} panicked during thread shutdown"));
            }
        }
        #[cfg(feature = "map-viewer")]
        let objects = self.0.objects.get().map_or(Ok(()), |world| world.retire());
        #[cfg(not(feature = "map-viewer"))]
        let objects: Result<(), String> = Ok(());
        let jobs = self.0.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(error) = objects {
            let mut errors = jobs.failures.clone();
            errors.push(error);
            return Err(errors.join("; "));
        }
        if jobs.failures.is_empty() {
            Ok(())
        } else {
            Err(jobs.failures.join("; "))
        }
    }
    pub fn seal(&self) {
        self.0.jobs.lock().unwrap_or_else(|e| e.into_inner()).closed = true;
        self.0.uploads.seal();
        self.0.monitor.stop();
    }
    pub fn uploads_after_poll(&self) -> Result<(), String> { self.0.uploads.after_poll() }
    pub fn leave(&self) {
        let _ = self.finish();
        let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        if active.as_ref().is_some_and(|g| Arc::ptr_eq(g, &self.0)) {
            active.take();
        }
    }
}
fn record(g: &Generation, cause: String) {
    g.jobs
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .failures
        .push(cause);
}
/// The bound a checked retirement waits, after its device poll, for completion closures another poller took.
pub const RETIRE_CALLBACK_SETTLE: std::time::Duration = upload_epoch::CALLBACK_SETTLE;
pub fn uploads() -> upload_epoch::Owner {
    upload_epoch::Owner(current().map(|g| g.uploads.clone()))
}
#[derive(Default)]
pub struct MonitorStop {
    claimed: AtomicBool,
    stopped: Mutex<bool>,
    wake: std::sync::Condvar,
}
impl MonitorStop {
    pub fn claim(&self) -> bool {
        !self.claimed.swap(true, Ordering::AcqRel)
    }
    fn stop(&self) {
        *self.stopped.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.wake.notify_all();
    }
    pub fn wait(&self, interval: std::time::Duration) -> bool {
        let stopped = self.stopped.lock().unwrap_or_else(|e| e.into_inner());
        let (stopped, _) = self.wake.wait_timeout_while(stopped, interval, |v| !*v)
            .unwrap_or_else(|e| e.into_inner());
        *stopped
    }
}

#[derive(Clone)]
pub struct WorkerOwner(Option<Arc<Generation>>);
impl WorkerOwner {
    pub fn capture() -> Self { Self(current()) }
    pub fn monitor(&self) -> Option<Arc<MonitorStop>> {
        self.0.as_ref().map(|g| g.monitor.clone())
    }
    pub fn uploads(&self) -> upload_epoch::Owner {
        upload_epoch::Owner(self.0.as_ref().map(|g| g.uploads.clone()))
    }
    pub fn closed(&self) -> bool {
        self.0.as_ref().is_some_and(|g| g.jobs.lock().unwrap_or_else(|e| e.into_inner()).closed)
    }
    pub fn spawn<T: Send + 'static>(&self, name: String, work: impl FnOnce() -> T + Send + 'static) -> io::Result<Job<T>> {
        Builder::new().name(name).spawn_in(self.0.clone(), work)
    }
}
/// Test only: an owner of a generation of its own (not the active one) and a reader of the failures its workers
/// recorded.
pub fn test_owner() -> (WorkerOwner, impl Fn() -> Vec<String>) {
    let g = Arc::new(Generation::default());
    let read = g.clone();
    (WorkerOwner(Some(g)), move || read.jobs.lock().unwrap_or_else(|e| e.into_inner()).failures.clone())
}
pub fn record_failure(cause: String) {
    if let Some(g) = current() { record(&g, cause); }
}
pub fn record_panic(role: &str) {
    if let Some(g) = current() {
        record(&g, format!("{role} panicked"));
    }
}
pub fn closing() -> bool {
    current().is_some_and(|g| g.jobs.lock().unwrap_or_else(|e| e.into_inner()).closed)
}

pub enum Job<T> {
    Native(thread::JoinHandle<T>),
    Attached {
        result: Mutex<mpsc::Receiver<thread::Result<T>>>,
        done: Arc<AtomicBool>,
    },
}
impl<T> Job<T> {
    pub fn is_finished(&self) -> bool {
        match self {
            Self::Native(h) => h.is_finished(),
            Self::Attached { done, .. } => done.load(Ordering::Acquire),
        }
    }
    pub fn join(self) -> thread::Result<T> {
        match self {
            Self::Native(h) => h.join(),
            Self::Attached { result, .. } => result
                .into_inner()
                .unwrap_or_else(|e| e.into_inner())
                .recv()
                .unwrap_or_else(|_| Err(Box::new("renderer worker result disconnected"))),
        }
    }
}

/// A job of no generation. A load started in character select for the next
/// world outlives the stage's generation (its close does not wait for it) and is adopted by the world.
pub fn spawn_unowned<T: Send + 'static>(name: &str, work: impl FnOnce() -> T + Send + 'static) -> io::Result<Job<T>> {
    Builder::new().name(name.into()).spawn_in(None, work)
}

pub struct Builder(thread::Builder);
impl Builder {
    pub fn new() -> Self {
        Self(thread::Builder::new())
    }
    pub fn name(self, name: String) -> Self {
        Self(self.0.name(name))
    }
    pub fn spawn<T: Send + 'static>(
        self,
        f: impl FnOnce() -> T + Send + 'static,
    ) -> io::Result<Job<T>> {
        self.spawn_in(current(), f)
    }
    fn spawn_in<T: Send + 'static>(self, owner: Option<Arc<Generation>>, f: impl FnOnce() -> T + Send + 'static) -> io::Result<Job<T>> {
        let Some(g) = owner else {
            return self
                .0
                .spawn(move || {
                    BINDING.with(|b| b.replace(Some(None)));
                    f()
                })
                .map(Job::Native);
        };
        if let Ok(_reap) = g.reaper.try_lock() {
            let finished: Vec<_> = g
                .jobs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .threads
                .extract_if(.., |worker| worker.is_finished())
                .collect();
            for h in finished {
                let name = h.thread().name().unwrap_or("renderer worker").to_owned();
                if h.join().is_err() {
                    record(&g, format!("{name} panicked during thread shutdown"));
                }
            }
        }
        let mut jobs = g.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if jobs.closed {
            return Err(io::Error::other("retiring renderer generation"));
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let done = Arc::new(AtomicBool::new(false));
        let completed = done.clone();
        let thread_owner = g.clone();
        let h = self.0.spawn(move || {
            BINDING.with(|b| b.replace(Some(Some(thread_owner.clone()))));
            let value = catch_unwind(AssertUnwindSafe(f));
            if value.is_err() {
                record(
                    &thread_owner,
                    format!(
                        "{} panicked",
                        thread::current().name().unwrap_or("renderer worker")
                    ),
                );
            }
            let _ = tx.send(value);
            completed.store(true, Ordering::Release);
        })?;
        jobs.threads.push(h);
        Ok(Job::Attached {
            result: Mutex::new(rx),
            done,
        })
    }
}
