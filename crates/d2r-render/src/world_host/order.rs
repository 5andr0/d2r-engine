//! prep #1b (root 12:17, pretrans row 1b): start order of the prewarm items.
//!
//! `Scene::new` takes the AlphaThreshold programs in its fifth lap (shadow casters + AlphaThreshold),
//! long before the particle catalogue (its last item). On a loaded host the AlphaThreshold item ran
//! 9.7 s on its start thread while the catalogue's pair translations and record-texture decodes
//! (up to 8 threads each) took the cores, and `Scene::new` waited 1.2-12.6 s for it (pretrans).
//! Here the AlphaThreshold item starts first, and the catalogue's CPU-wide translate/decode step
//! waits until that item is done. The catalogue's own loading still runs at once. The programs,
//! their inputs and the results do not change. Only the start order changes.
//! `D2R_ALPHA_FIRST=0` turns it off (the former order: every item at once).
//!
//! That order dates from the in-process translations. With the translator program the pair
//! translations run in its worker processes, not on this process's threads, and the wait only put the largest
//! translation job of a cold start behind a serial one: on a cold translation cache the pair step stood idle
//! 2.7 s on a quiet host (GPU result; up to 9.4 s beside other compiles), with the scene waiting for it at the
//! end. So the order is now off by default; `D2R_ALPHA_FIRST=1` turns it on.
use std::sync::{Arc, Condvar, Mutex};

/// `D2R_ALPHA_FIRST`: "0" off, any other value on. Not set: off (the translations run in the translator
/// program, loadperf, see the module note).
pub fn alpha_first() -> bool {
    alpha_first_from(std::env::var("D2R_ALPHA_FIRST").ok().as_deref(), false)
}

fn alpha_first_from(set: Option<&str>, in_process: bool) -> bool {
    set.map_or(in_process, |v| v != "0")
}

/// A one-shot gate: closed until [`Gate::open`]. Waiting on an open gate returns at once.
#[derive(Default)]
pub struct Gate {
    open: Mutex<bool>,
    cv: Condvar,
}
impl Gate {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
    pub fn open(&self) {
        *self.open.lock().unwrap_or_else(|p| p.into_inner()) = true;
        self.cv.notify_all();
    }
    pub fn is_open(&self) -> bool {
        *self.open.lock().unwrap_or_else(|p| p.into_inner())
    }
    /// Blocks until the gate is open; returns the ms waited.
    pub fn wait(&self) -> f64 {
        let t = std::time::Instant::now();
        let mut g = self.open.lock().unwrap_or_else(|p| p.into_inner());
        while !*g {
            g = self.cv.wait(g).unwrap_or_else(|p| p.into_inner());
        }
        t.elapsed().as_secs_f64() * 1e3
    }
}

/// Opens its gate when dropped: the item's work finished, failed, was not needed or panicked.
/// Waiters are never left blocked.
pub struct OpenOnDrop(pub Arc<Gate>);
impl Drop for OpenOnDrop {
    fn drop(&mut self) {
        self.0.open();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[test]
    fn the_order_follows_the_switch_and_else_the_translation_route() {
        assert!(alpha_first_from(None, true));
        assert!(!alpha_first_from(None, false));
        assert!(alpha_first_from(Some("1"), false));
        assert!(!alpha_first_from(Some("0"), true));
    }

    /// The heavy step runs only after the first item finished; the light part before the gate runs at once.
    #[test]
    fn heavy_step_waits_for_the_first_item() {
        let gate = Gate::new();
        let seq = Arc::new(Mutex::new(Vec::<&'static str>::new()));
        let step = Arc::new(AtomicUsize::new(0));
        let (g2, s2, st2) = (gate.clone(), seq.clone(), step.clone());
        let heavy = std::thread::spawn(move || {
            s2.lock().unwrap().push("catalogue load");
            st2.store(1, Ordering::SeqCst);
            g2.wait();
            s2.lock().unwrap().push("translate");
        });
        while step.load(Ordering::SeqCst) == 0 {
            std::thread::yield_now();
        }
        std::thread::sleep(Duration::from_millis(30));
        assert!(!gate.is_open());
        assert_eq!(*seq.lock().unwrap(), ["catalogue load"], "the heavy step must not start before the gate opens");
        let (g3, s3) = (gate.clone(), seq.clone());
        let first = std::thread::spawn(move || {
            let _open = OpenOnDrop(g3);
            s3.lock().unwrap().push("AlphaThreshold");
        });
        first.join().unwrap();
        heavy.join().unwrap();
        assert_eq!(*seq.lock().unwrap(), ["catalogue load", "AlphaThreshold", "translate"]);
    }

    /// A panicking first item still opens the gate (no waiter stays blocked).
    #[test]
    fn panic_in_the_first_item_opens_the_gate() {
        let gate = Gate::new();
        let g = gate.clone();
        let r = std::thread::spawn(move || {
            let _open = OpenOnDrop(g);
            panic!("first item failed");
        })
        .join();
        assert!(r.is_err());
        assert!(gate.is_open());
        assert!(gate.wait() < 1000.);
    }

    /// An open gate does not block.
    #[test]
    fn open_gate_returns_at_once() {
        let gate = Gate::new();
        gate.open();
        assert!(gate.wait() < 1000.);
    }
}
