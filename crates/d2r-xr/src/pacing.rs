//! The runtime frame clock and frame-cost statistics.
//!
//! The VR runtime paces the application: `xrWaitFrame` returns once per display refresh (72, 80, 90 or 120 Hz on a
//! Quest streamed to the PC) with the predicted display time of the frame. A frame whose cost (both eyes, CPU and GPU)
//! exceeds the refresh period misses its display slot; the runtime then shows the previous frame again (reprojected).
//! [`FrameClock`] is that model for the headless replay: the next display time moves by `ceil(cost / period)`
//! periods (at least one). MODEL: the real compositor may in addition halve the application rate (Meta ASW, SteamVR
//! motion smoothing); that is runtime policy and needs the headset to observe.

use serde::Serialize;

/// The refresh period of a rate in nanoseconds.
pub fn period_ns(rate_hz: f32) -> i64 {
    (1e9 / rate_hz.max(1.) as f64).round() as i64
}

/// The timing of one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct FrameTiming {
    /// Frames begun so far (0 for the first).
    pub index: u64,
    /// Predicted display time (nanoseconds, runtime clock).
    pub display_time_ns: i64,
    /// The display refresh period.
    pub period_ns: i64,
    /// Display slots skipped since the previous frame (0: on time).
    pub missed: u32,
    /// False when the runtime asks not to render (the session not visible): the frame is ended without layers.
    pub should_render: bool,
}

/// The simulated runtime clock of the replay.
#[derive(Clone, Copy, Debug)]
pub struct FrameClock {
    pub period_ns: i64,
    next_ns: i64,
    index: u64,
}
impl FrameClock {
    pub fn new(rate_hz: f32) -> Self {
        let p = period_ns(rate_hz);
        FrameClock { period_ns: p, next_ns: p, index: 0 }
    }
    /// The next frame after one that cost `previous_cost_ns` (ignored for the first frame; None after the first: the
    /// cost is unknown, one period).
    pub fn next(&mut self, previous_cost_ns: Option<i64>) -> FrameTiming {
        let mut missed = 0;
        if self.index > 0 {
            let c = previous_cost_ns.unwrap_or(0);
            let slots = ((c.max(0) + self.period_ns - 1) / self.period_ns).max(1);
            missed = (slots - 1) as u32;
            self.next_ns += slots * self.period_ns;
        }
        let t = FrameTiming { index: self.index, display_time_ns: self.next_ns, period_ns: self.period_ns, missed, should_render: true };
        self.index += 1;
        t
    }
}

/// Frame-cost statistics against a refresh rate.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct PacingStats {
    pub rate_hz: f32,
    pub budget_ms: f32,
    pub frames: usize,
    pub mean_ms: f32,
    pub p50_ms: f32,
    pub p90_ms: f32,
    pub p99_ms: f32,
    pub max_ms: f32,
    /// Frames over the budget (each misses at least one display slot).
    pub over_budget: usize,
    /// Display slots missed in total ([`FrameClock`] model).
    pub missed_slots: u64,
    /// Frames shown per second under the model: frames / (frames + missed slots) times the rate.
    pub effective_hz: f32,
}
impl PacingStats {
    /// Statistics of per-frame costs in milliseconds (nearest-rank percentiles).
    pub fn of(costs_ms: &[f32], rate_hz: f32) -> PacingStats {
        let budget = 1000. / rate_hz;
        let mut s: Vec<f32> = costs_ms.iter().copied().filter(|c| c.is_finite()).collect();
        s.sort_by(f32::total_cmp);
        let n = s.len();
        if n == 0 {
            return PacingStats { rate_hz, budget_ms: budget, ..Default::default() };
        }
        let pct = |p: f32| s[(((p / 100.) * n as f32).ceil() as usize).clamp(1, n) - 1];
        let missed: u64 = s.iter().map(|&c| ((c / budget).ceil().max(1.) - 1.) as u64).sum();
        PacingStats {
            rate_hz,
            budget_ms: budget,
            frames: n,
            mean_ms: s.iter().sum::<f32>() / n as f32,
            p50_ms: pct(50.),
            p90_ms: pct(90.),
            p99_ms: pct(99.),
            max_ms: s[n - 1],
            over_budget: s.iter().filter(|&&c| c > budget).count(),
            missed_slots: missed,
            effective_hz: rate_hz * n as f32 / (n as u64 + missed) as f32,
        }
    }
}
