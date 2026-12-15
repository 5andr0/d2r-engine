//! The frame's scoped workers on persistent threads (AUTHORED host scheduling; no source value changes).
//!
//! Measured (GPU result, character select, builds b40 and b41): `Scene::frame` started a thread for its particle work
//! in every frame and joined it. While loader threads worked, the frame thread waited up to 54 ms in that join after
//! the worker's work had ended (the thread's exit), and a new worker began up to 33 ms after it was asked for.
//!
//! [`scope`] runs such a job on one of two threads that live as long as the process. A job may borrow from the
//! frame like a scoped thread: the scope returns only after every job it started has ended. A join returns when the
//! job's result is stored; no thread starts or exits in a frame. With both workers busy, or without the pool, a job
//! gets its own scoped thread as before.
//! Off: `D2R_FRAME_WORKER=0` (a thread per job).
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, OnceLock};
use std::time::Instant;

const WORKERS: usize = 2;
/// A wait of the frame thread, or a late begin, from which a line is printed (ms).
const TELL_MS: f64 = 8.;

type Job = Box<dyn FnOnce() + Send + 'static>;
/// A job's result with the instants its work began and ended.
type Timed<T> = (T, Instant, Instant);

struct Pool {
    tx: Mutex<mpsc::Sender<Job>>,
    busy: AtomicUsize,
}

fn pool() -> Option<&'static Pool> {
    static POOL: OnceLock<Option<Pool>> = OnceLock::new();
    POOL.get_or_init(|| {
        if std::env::var("D2R_FRAME_WORKER").is_ok_and(|v| v.trim() == "0") {
            println!("FRAMEWORKER off (D2R_FRAME_WORKER=0): a thread per frame job");
            return None;
        }
        let (tx, rx) = mpsc::channel::<Job>();
        let rx = Arc::new(Mutex::new(rx));
        for i in 0..WORKERS {
            let rx = rx.clone();
            let spawned = std::thread::Builder::new().name(format!("906 frame worker {i}")).spawn(move || {
                let mut ran_since_collect = false;
                loop {
                    let job = {
                        let guard = rx.lock().unwrap_or_else(|p| p.into_inner());
                        if ran_since_collect {
                            guard.recv_timeout(std::time::Duration::from_millis(300))
                        } else {
                            guard.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected)
                        }
                    };
                    match job {
                        Ok(job) => {
                            job();
                            ran_since_collect = true;
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            ran_since_collect = false;
                            d2r_assets::mem_hooks::collect_current_thread();
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
            if let Err(e) = spawned {
                // Workers already started end when the sender is dropped here.
                println!("FRAMEWORKER worker thread not started ({e}); a thread per frame job as before");
                return None;
            }
        }
        println!("FRAMEWORKER {WORKERS} persistent frame workers (D2R_FRAME_WORKER=0: a thread per frame job)");
        Some(Pool { tx: Mutex::new(tx), busy: AtomicUsize::new(0) })
    })
    .as_ref()
}

struct Slot<T> {
    value: Mutex<Option<std::thread::Result<Timed<T>>>>,
    ready: Condvar,
}

#[derive(Default)]
struct Pending {
    jobs: Mutex<usize>,
    none: Condvar,
}

/// Jobs of one frame scope. Made by [`scope`] only.
pub struct Scope<'scope, 'env: 'scope> {
    threads: &'scope std::thread::Scope<'scope, 'env>,
    pending: Arc<Pending>,
}

enum Inner<'scope, T> {
    Thread(std::thread::ScopedJoinHandle<'scope, Timed<T>>),
    Worker(Arc<Slot<T>>),
}

/// A started job; [`Self::join`] as on a scoped thread's handle.
pub struct Handle<'scope, T> {
    inner: Inner<'scope, T>,
    name: &'static str,
    asked: Instant,
}

/// Runs `f` with a scope for frame jobs inside the thread scope `threads`, and returns after every job it started
/// on a persistent worker has ended (also when `f` panics).
pub fn scope<'scope, 'env, R>(threads: &'scope std::thread::Scope<'scope, 'env>, f: impl FnOnce(&Scope<'scope, 'env>) -> R) -> R {
    struct Wait<'a>(&'a Pending);
    impl Drop for Wait<'_> {
        fn drop(&mut self) {
            let mut jobs = self.0.jobs.lock().unwrap_or_else(|p| p.into_inner());
            while *jobs > 0 {
                jobs = self.0.none.wait(jobs).unwrap_or_else(|p| p.into_inner());
            }
        }
    }
    let scope = Scope { threads, pending: Arc::default() };
    let _wait = Wait(&*scope.pending);
    f(&scope)
}

impl<'scope, 'env> Scope<'scope, 'env> {
    /// Starts `f` on a persistent worker, or on its own scoped thread named `name` (off, pool missing, workers busy).
    pub fn spawn<F, T>(&self, name: &'static str, f: F) -> std::io::Result<Handle<'scope, T>>
    where
        F: FnOnce() -> T + Send + 'scope,
        T: Send + 'scope,
    {
        let asked = Instant::now();
        let timed = move || {
            let began = Instant::now();
            let out = f();
            (out, began, Instant::now())
        };
        let Some(pool) = pool().filter(|p| p.busy.fetch_add(1, Ordering::AcqRel) < WORKERS || { p.busy.fetch_sub(1, Ordering::AcqRel); false }) else {
            let thread = std::thread::Builder::new().name(name.into()).spawn_scoped(self.threads, timed)?;
            return Ok(Handle { inner: Inner::Thread(thread), name, asked });
        };
        let slot = Arc::new(Slot { value: Mutex::new(None), ready: Condvar::new() });
        let (theirs, pending) = (slot.clone(), self.pending.clone());
        *pending.jobs.lock().unwrap_or_else(|p| p.into_inner()) += 1;
        let job: Box<dyn FnOnce() + Send + 'scope> = Box::new(move || {
            let result = catch_unwind(AssertUnwindSafe(timed));
            *theirs.value.lock().unwrap_or_else(|p| p.into_inner()) = Some(result);
            theirs.ready.notify_all();
            // Everything of the scope's lifetime is given up before the scope is told: the job's captures were
            // consumed by the call above, and the result now belongs to the slot (dropped here if the handle is
            // gone already).
            drop(theirs);
            pool.busy.fetch_sub(1, Ordering::AcqRel);
            let mut jobs = pending.jobs.lock().unwrap_or_else(|p| p.into_inner());
            *jobs -= 1;
            pending.none.notify_all();
        });
        // SAFETY: the job borrows for 'scope. `scope` does not return before the pending count is zero, the job
        // lowers the count as its last action touching nothing of 'scope afterwards, and `scope` runs inside
        // the thread scope whose reference has the lifetime 'scope. A `Scope` is only made by `scope` and
        // only lent to its closure, so no job is started after the wait.
        let job: Job = unsafe { std::mem::transmute::<Box<dyn FnOnce() + Send + 'scope>, Job>(job) };
        let sent = pool.tx.lock().unwrap_or_else(|p| p.into_inner()).send(job);
        if let Err(mpsc::SendError(job)) = sent {
            // No worker is left to take it: the job runs here (it fills the slot and lowers the counts).
            job();
        }
        Ok(Handle { inner: Inner::Worker(slot), name, asked })
    }
}

impl<T> Handle<'_, T> {
    /// Waits for the job and returns its result (`Err`: the job panicked, with its payload).
    pub fn join(self) -> std::thread::Result<T> {
        let t = Instant::now();
        let (result, how) = match self.inner {
            Inner::Thread(thread) => (thread.join(), "its own thread"),
            Inner::Worker(slot) => {
                let mut value = slot.value.lock().unwrap_or_else(|p| p.into_inner());
                loop {
                    match value.take() {
                        Some(result) => break (result, "persistent worker"),
                        None => value = slot.ready.wait(value).unwrap_or_else(|p| p.into_inner()),
                    }
                }
            }
        };
        let now = Instant::now();
        result.map(|(out, began, ended)| {
            let ms = |a: Instant, b: Instant| b.saturating_duration_since(a).as_secs_f64() * 1e3;
            let (late, waited) = (ms(self.asked, began), ms(t, now));
            let after = waited.min(ms(ended, now));
            if late >= TELL_MS || after >= TELL_MS {
                println!(
                    "FRAMEWORKER {} ({how}): began {late:.1} ms after it was asked for; the frame thread waited {waited:.1} ms in the join, {after:.1} ms of it after the work had ended (t {:.0} ms)",
                    self.name,
                    crate::world_limits::t_ms(),
                );
            }
            out
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs_borrow_and_end_before_the_scope() {
        let mut total = 0u64;
        let data: Vec<u64> = (0..1000).collect();
        for round in 0..200u64 {
            let got = std::thread::scope(|threads| {
                scope(threads, |jobs| {
                    let a = jobs.spawn("test a", || data.iter().sum::<u64>() + round).unwrap();
                    let b = jobs.spawn("test b", || data.len() as u64).unwrap();
                    // A third job while two run: its own thread or a freed worker.
                    let c = jobs.spawn("test c", || 1u64).unwrap();
                    a.join().unwrap() + b.join().unwrap() + c.join().unwrap()
                })
            });
            total += got;
        }
        assert_eq!(total, (0..200u64).map(|r| 499_500 + r + 1000 + 1).sum::<u64>());
    }

    #[test]
    fn an_unjoined_job_ends_before_the_scope_returns() {
        let mut touched = false;
        std::thread::scope(|threads| {
            scope(threads, |jobs| {
                let _ = jobs.spawn("test unjoined", || {
                    std::thread::sleep(std::time::Duration::from_millis(30));
                    touched = true;
                });
            })
        });
        assert!(touched);
    }

    #[test]
    fn a_panic_reaches_the_join() {
        let r = std::thread::scope(|threads| scope(threads, |jobs| jobs.spawn("test panic", || -> u32 { panic!("told") }).unwrap().join()));
        assert!(r.is_err());
        // The worker lives on.
        let ok = std::thread::scope(|threads| scope(threads, |jobs| jobs.spawn("test after", || 7u32).unwrap().join()));
        assert_eq!(ok.unwrap(), 7);
    }
}
