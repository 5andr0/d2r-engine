//! Host-local admission for windows on a transferable device store.
use std::collections::BTreeSet;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long a checked boundary waits, after its own device poll, for receipts that another thread's poll
/// already took from the device but has not run yet. A receipt still open after this is reported.
pub const CALLBACK_SETTLE: Duration = Duration::from_secs(2);

type Health = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

#[derive(Default)]
struct State {
    sealed: bool,
    calls: usize,
    callbacks: usize,
    failures: BTreeSet<String>,
    health: Vec<Health>,
}

#[derive(Default)]
pub struct Epoch {
    state: Mutex<State>,
    idle: Condvar,
}
impl Epoch {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub(super) fn seal(&self) {
        self.lock().sealed = true;
    }
    pub(super) fn wait_for_calls(&self) {
        let s = self.lock();
        drop(self.idle.wait_while(s, |s| s.calls != 0).unwrap_or_else(|e| e.into_inner()));
    }
    pub(super) fn after_poll(&self) -> Result<(), String> {
        self.after_poll_within(CALLBACK_SETTLE)
    }
    // wgpu hands a finished submission's closures to whichever thread polls first and runs them after that
    // poll has released the device. When a concurrent poller (the store worker, a frame loop) takes a receipt,
    // this thread's waiting poll can return before the receipt runs, so the count is read after a bounded wait.
    fn after_poll_within(&self, limit: Duration) -> Result<(), String> {
        let start = Instant::now();
        let s = self.lock();
        let open = s.callbacks;
        let mut s = if open != 0 && s.sealed && s.calls == 0 {
            self.idle.wait_timeout_while(s, limit, |s| s.callbacks != 0).unwrap_or_else(|e| e.into_inner()).0
        } else {
            s
        };
        if open != 0 && s.callbacks == 0 {
            eprintln!("upload epoch: {open} outgoing upload callbacks confirmed {} ms after device poll (run by another poller)",
                start.elapsed().as_millis());
        }
        if !s.sealed || s.calls != 0 {
            s.failures.insert("upload admission still active".into());
        }
        if s.callbacks != 0 {
            let missing = s.callbacks;
            s.failures.insert(format!("{missing} outgoing upload callbacks unconfirmed {} ms after device poll",
                start.elapsed().as_millis()));
        }
        let checks = s.health.clone();
        drop(s);
        for check in checks {
            if let Err(e) = check() { self.lock().failures.insert(e); }
        }
        let errors = self.lock().failures.clone();
        if errors.is_empty() { Ok(()) } else { Err(errors.into_iter().collect::<Vec<_>>().join("; ")) }
    }
}

#[derive(Clone, Default)]
pub struct Owner(pub(super) Option<Arc<Epoch>>);
impl Owner {
    pub fn same(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Arc::ptr_eq(a,b),
            (None,None) => true,
            _ => false,
        }
    }
    pub fn closed(&self) -> bool {
        self.0.as_ref().is_some_and(|e| e.lock().sealed)
    }
    pub fn enter(&self) -> Result<Call<'_>, &'static str> {
        if let Some(e) = &self.0 {
            let mut s = e.lock();
            if s.sealed { return Err("retiring upload generation"); }
            s.calls += 1;
        }
        Ok(Call(self))
    }
    pub fn watch(&self, check: impl Fn() -> Result<(), String> + Send + Sync + 'static) -> Result<(), &'static str> {
        if let Some(e) = &self.0 {
            let mut s = e.lock();
            if s.sealed { return Err("retiring upload generation"); }
            s.health.push(Arc::new(check));
        }
        Ok(())
    }
    pub fn fail(&self, cause: String) {
        if let Some(e) = &self.0 { e.lock().failures.insert(cause); }
    }
}
/// The immutable proof service can outlive a scene. Its individual requests cannot.
pub struct ProofCall {
    epoch: Option<Arc<Epoch>>,
    completed: bool,
}
impl Owner {
    pub fn start_proof(&self) -> Option<ProofCall> {
        if let Some(epoch) = &self.0 {
            let mut s = epoch.lock();
            if s.sealed { return None; }
            s.calls += 1;
        }
        Some(ProofCall { epoch: self.0.clone(), completed: false })
    }
}
impl ProofCall {
    pub fn complete(mut self) { self.completed = true; }
}
impl Drop for ProofCall {
    fn drop(&mut self) {
        if let Some(epoch) = &self.epoch {
            let mut s = epoch.lock();
            if !self.completed { s.failures.insert("actor mip proof delivery or execution failed".into()); }
            s.calls -= 1;
            if s.calls == 0 { epoch.idle.notify_all(); }
        }
    }
}

pub struct Call<'a>(&'a Owner);
impl Call<'_> {
    /// Reserve before the submit or callback registration can enter the provider.
    pub fn callback(&self) -> Callback {
        if let Some(e) = &self.0.0 { e.lock().callbacks += 1; }
        Callback(self.0.clone())
    }
}
impl Drop for Call<'_> {
    fn drop(&mut self) {
        if let Some(e) = &self.0.0 {
            let mut s = e.lock();
            if std::thread::panicking() { s.failures.insert("upload operation unwound".into()); }
            s.calls -= 1;
            if s.calls == 0 { e.idle.notify_all(); }
        }
    }
}
// Only the actual device callback acknowledges this reservation. Dropping its closure
// or unwinding a submit leaves an outstanding receipt visible at the checked boundary.
pub struct Callback(Owner);
impl Callback {
    pub fn complete(self) {
        if let Some(e) = &self.0.0 {
            let mut s = e.lock();
            s.callbacks -= 1;
            if s.callbacks == 0 { e.idle.notify_all(); }
        }
    }
}

#[cfg(test)]
#[path = "upload_epoch_tests.rs"]
mod tests;
