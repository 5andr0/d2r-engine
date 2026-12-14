//! Ownership of the two startup translations and the scene's optional water pass.
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::thread::{self, JoinHandle, Scope, ScopedJoinHandle};
use std::time::Instant;

enum Translation<'s, T> {
    Ready(T),
    Worker(ScopedJoinHandle<'s, Result<T, String>>),
    Refused(String),
}

impl<'s, T: Send + 's> Translation<'s, T> {
    fn start<'env>(
        scope: &'s Scope<'s, 'env>,
        prepared: Option<T>,
        build: impl FnOnce() -> Result<T, String> + Send + 's,
    ) -> Self {
        match prepared {
            Some(data) => Self::Ready(data),
            None => match thread::Builder::new().spawn_scoped(scope, build) {
                Ok(worker) => Self::Worker(worker),
                Err(e) => Self::Refused(e.to_string()),
            },
        }
    }

    fn finish(self) -> Result<T, String> {
        match self {
            Self::Ready(data) => Ok(data),
            Self::Worker(job) => job.join().unwrap_or_else(|_| Err("worker panicked".into())),
            Self::Refused(e) => Err(e),
        }
    }
}

pub(super) fn translate<A: Send, B: Send, C>(
    terrain: Option<A>,
    standard: Option<B>,
    build_terrain: impl FnOnce() -> Result<A, String> + Send,
    build_standard: impl FnOnce() -> Result<B, String> + Send,
    reflection: impl FnOnce() -> Result<C, String>,
) -> Result<(A, B, C), String> {
    thread::scope(|scope| {
        let terrain = Translation::start(scope, terrain, build_terrain);
        let standard = Translation::start(scope, standard, build_standard);
        let reflection = catch_unwind(AssertUnwindSafe(reflection))
            .unwrap_or_else(|_| Err("startup panicked".into()));
        match (terrain.finish(), standard.finish(), reflection) {
            (Ok(a), Ok(b), Ok(c)) => Ok((a, b, c)),
            (a, b, c) => {
                let failures = [
                    ("terrain", a.err()),
                    ("standard", b.err()),
                    ("reflection", c.err()),
                ];
                Err(failures
                    .into_iter()
                    .filter_map(|(name, e)| e.map(|e| format!("{name}: {e}")))
                    .collect::<Vec<_>>()
                    .join("; "))
            }
        }
    })
}

/// A water job belongs to the scene that supplied its plan, samplers and device.
pub struct DeferredWater<T> {
    job: Option<(Instant, JoinHandle<Result<T, String>>)>,
    sealed: bool,
    panicked: bool,
}

impl<T> Default for DeferredWater<T> {
    fn default() -> Self {
        Self {
            job: None,
            sealed: false,
            panicked: false,
        }
    }
}

impl<T> DeferredWater<T> {
    // The viewer's resize guard uses the actual worker's completion status.
    pub fn as_ref(&self) -> Option<&(Instant, JoinHandle<Result<T, String>>)> {
        self.job.as_ref()
    }
    pub fn is_some(&self) -> bool {
        self.job.is_some()
    }

    pub(super) fn poll<S>(
        &mut self,
        deferred: &mut Option<S>,
        first_frame: bool,
        launch: impl FnOnce(S) -> io::Result<JoinHandle<Result<T, String>>>,
    ) -> Option<(Instant, T)> {
        if self.sealed {
            return None;
        }
        if !first_frame
            && self.job.is_none()
            && let Some(samplers) = deferred.take()
        {
            match launch(samplers) {
                Ok(job) => self.job = Some((Instant::now(), job)),
                Err(e) => println!("906 water WITHHELD (load thread: {e})"),
            }
        }
        if self.job.as_ref().is_some_and(|(_, job)| job.is_finished()) {
            self.join()
        } else {
            None
        }
    }

    fn join(&mut self) -> Option<(Instant, T)> {
        let (start, job) = self.job.take()?;
        match job.join() {
            Ok(Ok(pass)) => Some((start, pass)),
            Ok(Err(e)) => {
                println!("906 water WITHHELD ({e})");
                None
            }
            Err(_) => {
                self.panicked = true;
                println!("906 water WITHHELD (load thread panicked)");
                None
            }
        }
    }

    pub(super) fn seal(&mut self) {
        self.sealed = true;
    }

    pub(super) fn finish(&mut self) -> Result<(), String> {
        self.seal();
        drop(self.join());
        if self.panicked {
            Err("water load thread panicked".into())
        } else {
            Ok(())
        }
    }
}

impl<T> Drop for DeferredWater<T> {
    fn drop(&mut self) {
        self.seal();
        drop(self.join());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pending first frame holds the launch; without it the load starts at the first
    /// poll and is taken once when it finished. Only `0` turns the switch off.
    #[test]
    fn the_water_load_starts_at_the_first_poll_when_ahead() {
        let mut job = DeferredWater::<u32>::default();
        let mut deferred = Some(7u32);
        let launch = |v: u32| std::thread::Builder::new().spawn(move || Ok::<u32, String>(v + 1));
        assert!(job.poll(&mut deferred, true, launch).is_none());
        assert!(deferred.is_some() && !job.is_some(), "held while the first frame is pending");
        let mut got = job.poll(&mut deferred, false, launch);
        assert!(deferred.is_none(), "started at the first poll");
        for _ in 0..400 {
            if got.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            got = job.poll(&mut deferred, false, launch);
        }
        assert_eq!(got.map(|g| g.1), Some(8));
        assert!(job.poll(&mut deferred, false, launch).is_none() && !job.is_some(), "taken once, not started again");
        let on = super::super::scene::water_ahead_value;
        assert!(on(None) && on(Some("1")) && on(Some("")) && !on(Some("0")) && !on(Some(" 0 ")));
        let hole = super::super::scene::hole_fast_upload_value;
        assert!(hole(None) && hole(Some("1")) && hole(Some("")) && !hole(Some("0")) && !hole(Some(" 0 ")));
        let cold = crate::map_cold::cold_ahead_value;
        assert!(cold(None) && cold(Some("1")) && cold(Some("")) && !cold(Some("0")) && !cold(Some(" 0 ")));
    }
}
