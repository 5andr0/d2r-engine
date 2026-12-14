//! prep #1a (root 12:17 / 17:30): the GPU particle preparation on the prewarm thread.
//!
//! `Scene::new` spent its "particles" lap first waiting for the particle catalogue, then building the
//! particle pipelines, records, textures, OIT targets and the resolve (`MapParticlesGpu::prepare_at`:
//! 2.6-5.8 s, of which 4.1-4.3 s are render pipelines, on the test machine). That build needs the GPU
//! device but not the scene: only the soft depth view (t38) binds the scene's depth target. So the device
//! goes to the prewarm particle thread once `Scene::new` has it (after the render target pool is
//! switched on). After the catalogue, that thread builds `prepare_core` with the host's depth compare.
//! `Scene::new` then only adds the soft depth view (`Core::finish`). A missing, failed or
//! mismatched core (another compare or extent) falls back to today's `prepare_at` in `Scene::new`.
//! The programs, records and draws do not change; only where and when they are built changes.
//! `D2R_PARTICLE_PREWARM=0` turns it off (today's order).
use std::sync::{Arc, Condvar, Mutex};

pub const ENV: &str = "D2R_PARTICLE_PREWARM";

/// `D2R_PARTICLE_PREWARM`: ON unless "0".
pub fn particle_prewarm() -> bool {
    on(std::env::var(ENV).ok().as_deref())
}
fn on(v: Option<&str>) -> bool {
    v.map_or(true, |v| v != "0")
}

enum State<T> {
    Empty,
    Put(T),
    Taken,
    Closed,
}

/// A one-shot hand-over from `Scene::new` to one prewarm thread: [`HandOver::put`] once, or
/// [`HandOver::close`] (the prewarm set is dropped, e.g. `Scene::new` failed before it had a
/// device). [`HandOver::wait`] never stays blocked after either.
pub struct HandOver<T> {
    state: Mutex<State<T>>,
    cv: Condvar,
}
impl<T> HandOver<T> {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { state: Mutex::new(State::Empty), cv: Condvar::new() })
    }
    /// Hands `v` over; ignored after a close or an earlier put.
    pub fn put(&self, v: T) {
        let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if matches!(*s, State::Empty) {
            *s = State::Put(v);
            self.cv.notify_all();
        }
    }
    /// No value will come; waiters return None.
    pub fn close(&self) {
        let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if matches!(*s, State::Empty) {
            *s = State::Closed;
        }
        self.cv.notify_all();
    }
    /// Blocks until a put or a close; the first waiter takes the value. Returns (value, ms waited).
    pub fn wait(&self) -> (Option<T>, f64) {
        let t = std::time::Instant::now();
        let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
        while matches!(*s, State::Empty) {
            s = self.cv.wait(s).unwrap_or_else(|p| p.into_inner());
        }
        let v = match std::mem::replace(&mut *s, State::Taken) {
            State::Put(v) => Some(v),
            State::Closed => {
                *s = State::Closed;
                None
            }
            State::Empty | State::Taken => None,
        };
        (v, t.elapsed().as_secs_f64() * 1e3)
    }
}

/// Closes its hand-over when dropped (the prewarm set's owner is gone).
pub struct CloseOnDrop<T>(pub Arc<HandOver<T>>);
impl<T> Drop for CloseOnDrop<T> {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// How `Scene::new` got its particle GPU state (one console line).
pub fn route_line(route: &str, own_ms: f64, waited_device_ms: f64) -> String {
    format!("906 START particles: {route} (core own {own_ms:.0} ms, device waited {waited_device_ms:.0} ms on the prewarm thread; {ENV}=0 builds it in Scene::new)")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn handover_delivers_once() {
        let h = HandOver::new();
        let w = {
            let h = h.clone();
            std::thread::spawn(move || h.wait().0)
        };
        std::thread::sleep(Duration::from_millis(20));
        h.put(7u32);
        h.put(8u32); // ignored
        assert_eq!(w.join().unwrap(), Some(7));
        // the value was taken; a second waiter gets nothing and does not block
        assert_eq!(h.wait().0, None);
    }

    #[test]
    fn close_releases_waiter() {
        let h = HandOver::<u32>::new();
        let w = {
            let h = h.clone();
            std::thread::spawn(move || h.wait().0)
        };
        std::thread::sleep(Duration::from_millis(20));
        drop(CloseOnDrop(h.clone()));
        assert_eq!(w.join().unwrap(), None);
        h.put(3); // after a close: ignored
        assert_eq!(h.wait().0, None);
    }

    #[test]
    fn put_before_wait_and_close_after_put() {
        let h = HandOver::new();
        h.put("dev");
        h.close(); // the value stays for the waiter
        assert_eq!(h.wait().0, Some("dev"));
    }

    #[test]
    fn env_switch() {
        assert!(on(None));
        assert!(on(Some("1")));
        assert!(!on(Some("0")));
    }
}
