//! hitch: a window's Standard / foliage bind waits for the caster warm worker (AUTHORED host
//! scheduling; rules, culls and draws are unchanged).
//!
//! Measured (f1a hold, 4K, bin-f1): window 48-32's Standard bind ran `add_generated_timed` on the frame
//! thread (233.6 ms, 232 ms of model reads, 9.9 MiB) one frame before the caster-prep thread finished
//! the same window's culls (`caster_warm` at the next frame); its foliage gate (`gate_window`) then
//! read the foliage culls on the frame thread while the `#foliage` warm was one frame from done
//! (110 ms frame). After the loading screen, a window whose caster key was sent to the warm worker and
//! has not come back is not bound yet (Standard props / foliage stay undrawn for those frames); it
//! binds when the warm returns, or after [`CAP_MS`] (then the frame thread reads the missing culls as
//! before). Each held window prints one line with its delay (a visible difference: those props or that
//! foliage appear later than they did before). Off: `D2R_CASTER_WAIT=0`.
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;

/// Longest hold of one window's bind (AUTHORED: the f1a warm of a 9.9 MiB window took 1.2 s on a
/// loaded host; a later bind reads the remaining culls on the frame thread).
pub const CAP_MS: f64 = 3000.0;

static LIVE: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<Option<CasterWait>> = Mutex::new(None);

/// The hold runs unless `D2R_CASTER_WAIT=0`.
pub fn on() -> bool {
    std::env::var("D2R_CASTER_WAIT").map_or(true, |v| v != "0")
}

/// The loading screen has ended (holds start; during priming the frame thread reads as before).
pub fn set_live() {
    LIVE.store(true, Ordering::Relaxed);
}

/// Resets `LIVE` and clears accumulated per-window warm/hold state at a session boundary so
/// reused window keys in the next game still wait for their caster warms. Idempotent.
pub fn reset() {
    LIVE.store(false, Ordering::Relaxed);
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    *g = None;
}

fn with<R>(f: impl FnOnce(&mut CasterWait) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(CasterWait::default))
}

/// The warm worker returned `key`.
pub fn warmed(key: &str) {
    with(|s| s.warmed(key));
}

/// Whether the `domain` bind of caster key `key` waits this frame (`sent`: the key went to the warm
/// worker). Prints the window's line when a held bind is released.
pub fn hold(key: &str, domain: &str, sent: bool, frame: u64) -> bool {
    if !on() || !LIVE.load(Ordering::Relaxed) {
        return false;
    }
    let (h, line) = with(|s| s.hold(key, domain, sent, frame, Instant::now()));
    if let Some(l) = line {
        println!("{l}");
    }
    h
}

/// Held windows so far (play report).
pub fn summary() -> String {
    with(|s| format!("caster wait: {} binds held, {} reached the {CAP_MS:.0} ms cap, longest {:.0} ms", s.released, s.capped, s.longest_ms))
}

#[derive(Default)]
pub struct CasterWait {
    done: HashSet<String>,
    held: HashMap<String, (Instant, u64, u64)>,
    released: u64,
    capped: u64,
    longest_ms: f64,
}

impl CasterWait {
    pub fn warmed(&mut self, key: &str) {
        self.done.insert(key.to_owned());
    }

    /// (hold, line to print). Pure apart from `now` (CPU-tested).
    pub fn hold(&mut self, key: &str, domain: &str, sent: bool, frame: u64, now: Instant) -> (bool, Option<String>) {
        if !sent || self.done.contains(key) {
            return (false, self.held.remove(key).map(|(t, n, f0)| self.release(key, domain, now.saturating_duration_since(t).as_secs_f64() * 1e3, n, f0, false)));
        }
        let e = self.held.entry(key.to_owned()).or_insert((now, 0, frame));
        let waited = now.saturating_duration_since(e.0).as_secs_f64() * 1e3;
        if waited >= CAP_MS {
            let (_, n, f0) = self.held.remove(key).unwrap_or((now, 0, frame));
            self.done.insert(key.to_owned()); // bound now; a later rebind does not wait again
            return (false, Some(self.release(key, domain, waited, n, f0, true)));
        }
        e.1 += 1;
        (true, None)
    }

    fn release(&mut self, key: &str, domain: &str, waited: f64, frames: u64, f0: u64, cap: bool) -> String {
        self.released += 1;
        self.capped += cap as u64;
        self.longest_ms = self.longest_ms.max(waited);
        let why = if cap { format!("the {CAP_MS:.0} ms cap was reached (the missing culls are read on the frame thread)") } else { "the caster warm returned".to_owned() };
        format!("906 hitch caster wait {key}: {domain} bind held {frames} frames / {waited:.0} ms from frame {f0} until {why}; VISIBLE DIFFERENCE: this window's {domain} drawn {waited:.0} ms later (D2R_CASTER_WAIT=0 off)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn bind_waits_for_the_warm_and_prints_its_delay() {
        let t0 = Instant::now();
        let mut s = CasterWait::default();
        assert_eq!(s.hold("48-32", "standard", false, 1, t0), (false, None), "a key never sent does not wait");
        assert_eq!(s.hold("48-32", "standard", true, 10, t0), (true, None));
        assert_eq!(s.hold("48-32", "standard", true, 11, t0 + Duration::from_millis(16)), (true, None));
        s.warmed("48-32");
        let (h, l) = s.hold("48-32", "standard", true, 12, t0 + Duration::from_millis(40));
        assert!(!h);
        assert_eq!(l.unwrap(), "906 hitch caster wait 48-32: standard bind held 2 frames / 40 ms from frame 10 until the caster warm returned; VISIBLE DIFFERENCE: this window's standard drawn 40 ms later (D2R_CASTER_WAIT=0 off)");
        assert_eq!(s.hold("48-32", "standard", true, 13, t0 + Duration::from_millis(50)), (false, None), "printed once");
    }

    #[test]
    fn bind_proceeds_at_the_cap() {
        let t0 = Instant::now();
        let mut s = CasterWait::default();
        assert!(s.hold("48-32#foliage", "foliage", true, 5, t0).0);
        let (h, l) = s.hold("48-32#foliage", "foliage", true, 400, t0 + Duration::from_millis(3000));
        assert!(!h);
        assert!(l.unwrap().contains("held 1 frames / 3000 ms from frame 5 until the 3000 ms cap was reached"));
        assert!(!s.hold("48-32#foliage", "foliage", true, 401, t0 + Duration::from_millis(3016)).0, "no second hold after the cap");
        assert_eq!((s.released, s.capped), (1, 1));
    }

    #[test]
    fn reset_clears_live_flag_and_warmed_keys_idempotently() {
        set_live();
        warmed("48-32");
        reset();
        reset();
        assert!(!LIVE.load(Ordering::Relaxed));
        assert!(!hold("48-32", "standard", true, 1), "loading phase before set_live does not hold");
        set_live();
        assert!(hold("48-32", "standard", true, 2), "reused window key holds again after reset");
        reset();
    }
}
