//! framecap: the game's "Framerate Cap" row of Options > Video, ported (CPU).
//!
//! The original (STATIC):
//! - The row is a slider (layout videooptionspanelhd.json "Row FramerateCap", increment 1,
//!   message SetFramerateCap). Settings.json key "Framerate Cap"; the setting's registered default is
//!   0 and its validator range is 0..300. The slider has 101 positions (the setting's second field,
//!   100, is the last position) over the frame-rate table it shares with Framerate Target, shifted by
//!   one: positions 0..99 = 8..300 (bands of step 1 / 2 / 3 / 4 / 6), the right end 100 = 0 = no cap.
//!   That mapping is the Options owner's (d2r-options `video::cap_value` / `cap_position`); this
//!   module keeps the value. This host's Settings.json holds 0.
//! - The change callback writes the value into the renderer variable "r_frame_limit" ("Maximum frame
//!   rate"); nothing else is done with it.
//! - One reader: the renderer's frame end, right after the swap chain Present. With limit <= 0 there is
//!   no pacing at all (so "0" = uncapped) and the debt below is left as it is. Else rate =
//!   max(limit, Framerate Target) (the cap never paces below the target), period = 1e9 / rate ns
//!   (double, truncated to integer ns), and a signed debt `g` (ns, one global):
//!   1. `work` = this frame's start-to-start interval minus the time the previous frame spent in this
//!      limiter (so the sleep is not counted twice);
//!   2. `g += work - period`;
//!   3. if `g > period`, whole periods are dropped until `g <= period` (no catch-up burst);
//!   4. if `g < 0`: Sleep(ms) with ms = trunc(-g / 1e6) (a 0 is a Sleep(0)), then `g += the measured
//!      sleep time`;
//!   5. the limiter's own time (from the frame time stamp to after the sleep) is stored for step 1.
//!   No spin, no waitable timer. The timer resolution the Sleep runs at is UNRESOLVED (the import names
//!   are not in the image; no timeBeginPeriod string): the debt carries any oversleep into the next
//!   frame either way.
//! - VSync is a separate row (present interval); the limiter runs the same with it on or off. The
//!   panel has no NVIDIA Reflex / low latency row; "r_lowLatencyAcquire" is a renderer variable
//!   (default 1, not on the panel) read once at device creation. No cap for an unfocused / minimised
//!   window or for menus goes through this variable; on a handheld device (variable
//!   "r_device_handheld_status", else the OS device family or the CPU name) the controller overlay
//!   menu saves the user's limit, forces 30 while open and restores it on close. Desktop viewer: not
//!   ported.
//! - Framerate Target (Options row "FramerateTarget", tooltip "@MinimumFramerateTooltip", right after
//!   the Dynamic Resolution Scaling toggle): 0..300, 0 = off, 101 slider positions over the same table
//!   unshifted (0 -> 0, 1..22 -> 8..29, ..., 100 -> 300); default 0, 60 on a handheld device. Two
//!   readers: this limiter (the floor above, only while the cap > 0) and the dynamic resolution
//!   controller (frame-time goal 1 / target while the DRS toggle is on). No code enables or disables
//!   the row. The viewer has no Framerate Target row and no DRS (USER 2026-11-22 23:10), so
//!   [`viewer::set_target`] has no caller and the target stays 0 = the original default.
//!
//! The port: [`Pacer`] is the debt arithmetic (pure, CPU tests); [`viewer`] is the viewer's single
//! call after its present ([`viewer::after_present`]) with a live setter for ui's row. Default =
//! 0 (the registered value and this host's Settings.json): the viewer stays uncapped. HOST POLICY:
//! `D2R_FRAMECAP=0|off` turns the port off (never paces), `D2R_FRAMECAP=<n>` sets the
//! starting value (for a measurement; the Options row still changes it). The sleep is
//! `std::thread::sleep` of whole ms (the original's ms truncation is kept; the host's timer resolution
//! is the standard library's, HOST POLICY).

/// Settings.json key of the row, Options label string key and tooltip string key.
pub const SETTINGS_KEY: &str = "Framerate Cap";
pub const LABEL_KEY: &str = "FramerateCap";
pub const TOOLTIP_KEY: &str = "OptionsMenuFramerateCapTooltip";
/// Settings.json key of Framerate Target, the floor the cap never paces below (also the DRS goal).
pub const TARGET_SETTINGS_KEY: &str = "Framerate Target";
/// The setting's registered value (0 = uncapped).
pub const DEFAULT: i32 = 0;
/// The setting validator's range.
pub const MIN: i32 = 0;
pub const MAX: i32 = 300;
/// The cap a handheld device forces while its controller overlay menu is open (STATIC; not ported).
pub const HANDHELD_CAP: i32 = 30;
/// ns per second (the original's double constant).
pub const NS_PER_S: f64 = 1e9;

/// The pacing rate of the original: none when the limit is <= 0, else max(limit, target).
pub fn rate(limit: i32, target: i32) -> Option<i32> {
    (limit > 0).then(|| limit.max(target))
}

/// The frame period in integer ns (1e9 / rate in double, truncated like the original's convert).
pub fn period_ns(rate: i32) -> i64 {
    (NS_PER_S / rate as f64) as i64
}

/// The original's debt state (one signed ns value) and the previous frame's limiter time.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pacer {
    /// `g`: positive = behind (at most one period kept), negative = ahead (to sleep off).
    pub debt_ns: i64,
    /// The time the previous frame spent in the limiter (ns), taken off the next interval.
    pub limiter_ns: i64,
}

impl Pacer {
    /// Steps 1-4 up to the sleep: `interval_ns` is this frame's start-to-start interval. Returns the
    /// whole ms to sleep (`Some(0)` = a Sleep(0)), or `None` when there is no pacing (rate None) or the
    /// frame is behind.
    pub fn plan(&mut self, interval_ns: i64, rate: Option<i32>) -> Option<u32> {
        let rate = rate?;
        let period = period_ns(rate);
        let work = interval_ns - self.limiter_ns;
        self.debt_ns += work - period;
        if self.debt_ns > period {
            self.debt_ns = ((self.debt_ns - 1) % period) + 1;
        }
        if self.debt_ns >= 0 {
            return None;
        }
        // The original: -g / 1e6 truncated toward zero; a value that does not fit 32 bits becomes
        // 0xffffffff (cannot happen with a period of at least 1/300 s).
        let ms = -self.debt_ns / 1_000_000;
        Some(u32::try_from(ms).unwrap_or(u32::MAX))
    }
    /// Step 4 after the sleep: the measured sleep time goes back into the debt.
    pub fn slept(&mut self, measured_ns: i64) {
        self.debt_ns += measured_ns;
    }
    /// Step 5: the limiter's own time this frame (frame time stamp to after the sleep).
    pub fn end(&mut self, limiter_ns: i64) {
        self.limiter_ns = limiter_ns;
    }
}

/// The viewer side: live value, env switch, log lines and the single call after the present.
pub mod viewer {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    static VALUE: AtomicI32 = AtomicI32::new(i32::MIN);
    static TARGET: AtomicI32 = AtomicI32::new(0);
    static LOGGED: AtomicBool = AtomicBool::new(false);
    struct Clock {
        pacer: Pacer,
        last: Option<Instant>,
        frames: u32,
        sum_ns: i64,
    }
    static CLOCK: Mutex<Clock> = Mutex::new(Clock { pacer: Pacer { debt_ns: 0, limiter_ns: 0 }, last: None, frames: 0, sum_ns: 0 });
    /// Frames per interval log line (10 s at 60 fps).
    pub const LOG_EVERY: u32 = 600;

    /// `D2R_FRAMECAP`: `0`/`off` = the port is off; a number = the starting value; else the default.
    fn env() -> Option<Option<i32>> {
        let v = std::env::var("D2R_FRAMECAP").ok()?;
        let v = v.trim();
        if v == "0" || v.eq_ignore_ascii_case("off") {
            return Some(None);
        }
        v.parse::<i32>().ok().map(|n| Some(n.clamp(MIN, MAX)))
    }
    /// False when `D2R_FRAMECAP=0|off`.
    pub fn enabled() -> bool {
        static E: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *E.get_or_init(|| !matches!(env(), Some(None)))
    }
    fn describe(v: i32, t: i32) -> String {
        match rate(v, t) {
            None => format!("{SETTINGS_KEY} {v}: uncapped"),
            Some(r) => format!("{SETTINGS_KEY} {v} (Framerate Target {t}): paced to {r} fps, period {:.3} ms", period_ns(r) as f64 / 1e6),
        }
    }
    /// The live value of the row (validator range 0..300).
    pub fn value() -> i32 {
        let v = VALUE.load(Ordering::Relaxed);
        if v != i32::MIN {
            return v;
        }
        let start = match env() {
            Some(Some(n)) => n,
            _ => DEFAULT,
        };
        let _ = VALUE.compare_exchange(i32::MIN, start, Ordering::Relaxed, Ordering::Relaxed);
        if !LOGGED.swap(true, Ordering::Relaxed) {
            if enabled() {
                println!("906 framecap start: {} (default = the registered value and this host's Settings.json; D2R_FRAMECAP=0 off)", describe(start, TARGET.load(Ordering::Relaxed)));
            } else {
                println!("906 framecap start: off (D2R_FRAMECAP=0), the viewer is not paced");
            }
        }
        VALUE.load(Ordering::Relaxed)
    }
    /// Live setter for ui's Options row; clamped like the setting validator; one log line per change.
    pub fn set(v: i32) {
        let old = value();
        let v = v.clamp(MIN, MAX);
        VALUE.store(v, Ordering::Relaxed);
        if v != old {
            println!("906 framecap change: {}", describe(v, TARGET.load(Ordering::Relaxed)));
        }
    }
    /// Live setter for the dynamic resolution target the cap never paces below (0 = none).
    pub fn set_target(t: i32) {
        let old = TARGET.swap(t.max(0), Ordering::Relaxed);
        if old != t.max(0) {
            println!("906 framecap change: {}", describe(value(), t.max(0)));
        }
    }
    /// Resets transient frame-pacing debt and interval state at a session boundary without
    /// altering the user's configured cap or target rate. Idempotent.
    pub fn reset() {
        let mut c = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
        c.pacer = Pacer::default();
        c.last = None;
        c.frames = 0;
        c.sum_ns = 0;
    }

    /// The single call, right after the viewer's present. Paces like the original and logs the mean
    /// frame interval every [`LOG_EVERY`] frames while a cap is set.
    pub fn after_present() {
        let v = value();
        if !enabled() {
            return;
        }
        let r = rate(v, TARGET.load(Ordering::Relaxed));
        let now = Instant::now();
        let mut c = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
        let interval = c.last.map(|l| (now - l).as_nanos() as i64);
        c.last = Some(now);
        let Some(interval) = interval else { return };
        if let Some(ms) = c.pacer.plan(interval, r) {
            let t = Instant::now();
            std::thread::sleep(Duration::from_millis(ms as u64));
            let slept = t.elapsed().as_nanos() as i64;
            c.pacer.slept(slept);
        }
        let limiter = now.elapsed().as_nanos() as i64;
        c.pacer.end(limiter);
        if let Some(r) = r {
            c.frames += 1;
            c.sum_ns += interval;
            if c.frames >= LOG_EVERY {
                println!("906 framecap interval: mean {:.3} ms over {} frames (cap {r} fps = {:.3} ms)", c.sum_ns as f64 / c.frames as f64 / 1e6, c.frames, period_ns(r) as f64 / 1e6);
                c.frames = 0;
                c.sum_ns = 0;
            }
        } else {
            // Uncapped: the original skips its whole pacing block and leaves the debt as it is (STATIC,
            // evidence section 17 / 20); the limiter time above is still recorded.
            c.frames = 0;
            c.sum_ns = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framecap_rate_and_period_follow_the_original() {
        assert_eq!(rate(0, 0), None);
        assert_eq!(rate(0, 90), None, "the target alone never paces");
        assert_eq!(rate(-5, 0), None);
        assert_eq!(rate(60, 0), Some(60));
        assert_eq!(rate(60, 90), Some(90), "the cap never paces below the target");
        assert_eq!(rate(144, 60), Some(144));
        assert_eq!(period_ns(60), 16_666_666);
        assert_eq!(period_ns(144), 6_944_444);
        assert_eq!(period_ns(300), 3_333_333);
        assert_eq!(period_ns(1), 1_000_000_000);
    }

    #[test]
    fn framecap_debt_sleeps_whole_ms_and_carries_the_rest() {
        let mut p = Pacer::default();
        // A 5 ms frame at a 60 fps cap: 11.666666 ms ahead -> Sleep(11), 0.666666 ms carried.
        assert_eq!(p.plan(5_000_000, Some(60)), Some(11));
        p.slept(11_000_000);
        assert_eq!(p.debt_ns, -666_666);
        p.end(11_200_000); // the limiter took 11.2 ms (sleep + overhead)
        // Next interval 16.2 ms = 5 ms work + 11.2 ms limiter: the work alone is charged.
        assert_eq!(p.plan(16_200_000, Some(60)), Some(12));
        assert_eq!(p.debt_ns, -666_666 + 5_000_000 - 16_666_666);
    }

    #[test]
    fn framecap_oversleep_is_paid_back_next_frame() {
        let mut p = Pacer::default();
        assert_eq!(p.plan(10_000_000, Some(60)), Some(6)); // 6.666666 ms ahead
        p.slept(15_000_000); // a coarse timer overslept by 8.33 ms
        assert_eq!(p.debt_ns, -6_666_666 + 15_000_000);
        p.end(15_000_000);
        // 10 ms of work again: 8.333334 behind + (10 - 16.666666) = 1.666668 ms behind: no sleep.
        assert_eq!(p.plan(25_000_000, Some(60)), None);
        assert_eq!(p.debt_ns, 1_666_668);
    }

    #[test]
    fn framecap_debt_beyond_one_period_drops_whole_periods() {
        let mut p = Pacer::default();
        // A 100 ms hitch at 60 fps: 83.333334 ms behind -> wrapped to <= one period, no burst.
        assert_eq!(p.plan(100_000_000, Some(60)), None);
        let period = period_ns(60);
        assert!(p.debt_ns > 0 && p.debt_ns <= period, "{}", p.debt_ns);
        assert_eq!(p.debt_ns, 100_000_000 - 6 * period);
        // Exactly one period behind stays (the original subtracts only while > period).
        let mut q = Pacer { debt_ns: 0, limiter_ns: 0 };
        assert_eq!(q.plan(2 * period, Some(60)), None);
        assert_eq!(q.debt_ns, period);
    }

    #[test]
    fn framecap_sub_ms_ahead_is_a_sleep_zero_and_no_cap_is_untouched() {
        let mut p = Pacer::default();
        assert_eq!(p.plan(16_500_000, Some(60)), Some(0)); // 0.166666 ms ahead -> Sleep(0)
        let mut q = Pacer { debt_ns: -123, limiter_ns: 7 };
        assert_eq!(q.plan(1_000_000, None), None);
        assert_eq!(q, Pacer { debt_ns: -123, limiter_ns: 7 }, "no pacing leaves the debt alone");
    }

    #[test]
    fn framecap_steady_state_averages_the_period() {
        // Simulated host: 4 ms of work per frame, a sleep that overshoots by 0.9 ms, 0.05 ms limiter
        // overhead. The mean frame interval converges to the 60 fps period.
        let mut p = Pacer::default();
        let period = period_ns(60) as f64;
        let (mut total, n) = (0f64, 600);
        let mut interval = 4_000_000i64;
        for _ in 0..n {
            let mut limiter = 50_000i64;
            if let Some(ms) = p.plan(interval, Some(60)) {
                let s = ms as i64 * 1_000_000 + 900_000;
                p.slept(s);
                limiter += s;
            }
            p.end(limiter);
            interval = 4_000_000 + limiter;
            total += interval as f64;
        }
        let mean = total / n as f64;
        assert!((mean - period).abs() < 0.02 * period, "mean {mean} period {period}");
    }

    #[test]
    fn framecap_large_stall_drops_whole_periods_in_constant_time() {
        let period = period_ns(300);
        for stall in [
            60_000_000_000_i64,
            period * 2,
            period * 2 + 1,
            period * 10_000 + 123_456,
        ] {
            let mut p = Pacer::default();
            assert_eq!(p.plan(stall, Some(300)), None);
            let mut expected = stall - period;
            if expected > period {
                expected = ((expected - 1) % period) + 1;
            }
            assert!(p.debt_ns > 0 && p.debt_ns <= period, "stall {stall} debt {}", p.debt_ns);
            assert_eq!(p.debt_ns, expected, "stall {stall}");
        }
    }

    #[test]
    fn viewer_reset_is_idempotent_and_preserves_configured_cap() {
        let prev_val = viewer::value();
        viewer::set_target(90);
        viewer::reset();
        viewer::reset();
        assert_eq!(viewer::value(), prev_val);
        viewer::set_target(0);
    }
}
