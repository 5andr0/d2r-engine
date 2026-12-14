//! Source population and movement-document jobs. A closed owner cannot admit work or publish results.
use super::scene_workers::{Ingress, SceneWorkers, outcomes};
use std::io;
use std::sync::{Arc, RwLock, mpsc};

#[derive(Clone, Default)]
pub struct PopulationPermit(Arc<RwLock<bool>>); // true after cancellation

impl PopulationPermit {
    pub fn active(&self) -> bool { !*self.0.read().unwrap_or_else(|e| e.into_inner()) }

    pub fn publish<T>(&self, complete: impl FnOnce() -> T) -> Option<T> {
        let closed = self.0.read().unwrap_or_else(|e| e.into_inner());
        if *closed { None } else { Some(complete()) }
    }
}

#[derive(Default)]
pub struct PopulationJobs {
    workers: SceneWorkers,
    permit: PopulationPermit,
    launch_error: Option<String>,
    result: Option<Result<(), String>>,
}

impl PopulationJobs {
    pub fn channel<T: Send + 'static>(&mut self) -> io::Result<(Ingress<T>, mpsc::Receiver<T>)> {
        self.workers.channel()
    }

    pub fn spawn(&mut self, name: &str, run: impl FnOnce(PopulationPermit) + Send + 'static) -> io::Result<()> {
        self.spawn_checked(name, move |permit| { run(permit); Ok(()) })
    }

    pub fn spawn_checked(&mut self, name: &str, run: impl FnOnce(PopulationPermit) -> Result<(), String> + Send + 'static) -> io::Result<()> {
        if !self.permit.active() { return Err(io::Error::other("population owner closed")); }
        let permit = self.permit.clone();
        let launch = self.workers.spawner().spawn(name.into(), move |_| run(permit));
        if let Err(e) = &launch {
            self.launch_error.get_or_insert_with(|| format!("{name}: {e}"));
        }
        launch
    }

    pub fn cancel(&mut self) {
        *self.permit.0.write().unwrap_or_else(|e| e.into_inner()) = true;
        self.workers.close_inputs();
    }

    pub fn finish(&mut self) -> Result<(), String> {
        if let Some(result) = &self.result { return result.clone(); }
        self.cancel();
        let joined = self.workers.finish();
        let result = outcomes([self.launch_error.take().map_or(Ok(()), Err), joined]);
        self.result = Some(result.clone());
        result
    }
}

impl Drop for PopulationJobs {
    fn drop(&mut self) {
        if self.result.is_none() && let Err(e) = self.finish() { eprintln!("population retirement: {e}"); }
    }
}
