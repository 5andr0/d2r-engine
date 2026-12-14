//! startgate (arrow; root 23:21, human statement on zip -20 at 23:17: "Keep showing the intro
//! loop until grass is fully rendered. I noticed before i saw the raw ground and then seconds later the
//! grass started to appear").
//!
//! AUTHORED host policy: the first presented world frame (window: the loading screen hand-over;
//! headless: the first script frame) waits until every gated start window is settled in every domain
//! that the first camera draws.
//! - Former gate (`Scene::ready`): terrain bound; Standard bound (or no models); floor present; grass
//!   and foliage bound only if their facts had ALREADY arrived. A window whose grass/foliage facts were
//!   still on the facts worker, or whose foliage pipelines were not built yet, counted as ready. On
//!   zip -20 the grass and foliage of the start windows bound ~1000 frames after terrain and Standard,
//!   because the facts queued behind the foliage pair translation (pairthread fixes that queue).
//! - Added here (`Scene::start_domains_missing`): grass and foliage facts arrived; foliage with draws is
//!   bound, which needs its mesh kind's pipelines; refused, absent or switched-off domains count as
//!   settled. Clutter (grass_clutter) draws from the bound grass + foliage of a window. The foliage casters
//!   (light1124) are gated when the foliage window binds. The raw24 prepass + opaque pipelines
//!   are armed before the raw24 weighted pipeline exists. So all of these are covered by "foliage bound".
//! - Drawn: after the gate opens, the window path draws one full offscreen frame before the hand-over,
//!   and headless dumps the first script frame. Both draw every bound domain.
//!
//! Time-out: when the former gate is satisfied, the added domains get [`timeout`] more (default 90 s,
//! `D2R_START_GATE_TIMEOUT_S`). Then one console line names the pending windows and domains, and the
//! world is shown anyway, so the loading screen cannot hang.
//! `D2R_START_GATE_DOMAINS=0` = the former gate.
use std::time::Duration;

/// The gate's state on one start iteration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    /// The former gate is not satisfied yet (its own time-out applies).
    WaitBase,
    /// The former gate is satisfied; grass / foliage of a start window are still pending.
    WaitDomains,
    /// Every start window is settled in every domain: show the world.
    Open,
    /// The domains did not settle within the time-out after the former gate: show the world anyway.
    TimedOut,
}

/// Pure gate decision. `since_base` = time since the former gate was first satisfied.
pub fn decide(enabled: bool, base_ready: bool, domains_pending: bool, since_base: Option<Duration>, timeout: Duration) -> Gate {
    if !base_ready {
        return Gate::WaitBase;
    }
    if !enabled || !domains_pending {
        return Gate::Open;
    }
    match since_base {
        Some(t) if t >= timeout => Gate::TimedOut,
        _ => Gate::WaitDomains,
    }
}

/// Per-window domain rule (pure): the first pending domain, or `None` when the window is settled.
/// - `extra_on`: the grass/foliage facts worker runs (grass domain or foliage on).
/// - `facts_in`: this window's grass/foliage facts arrived from the facts worker.
/// - `foliage_needs_bind`: foliage on, the facts hold draws, and they were not refused.
/// - `foliage_bound`: the window's foliage bound (its mesh kind's pipelines existed).
pub fn window_pending(extra_on: bool, facts_in: bool, foliage_needs_bind: bool, foliage_bound: bool) -> Option<&'static str> {
    if extra_on && !facts_in {
        return Some("grass/foliage facts");
    }
    if foliage_needs_bind && !foliage_bound {
        return Some("foliage pipelines/bind");
    }
    None
}

/// `D2R_START_GATE_DOMAINS` (default on; `0` = former gate).
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = enabled_from(std::env::var("D2R_START_GATE_DOMAINS").ok().as_deref());
        println!(
            "906 startgate: {}",
            if on { format!("the first world frame waits for grass and foliage of the start windows too (time-out {} s after terrain/Standard, D2R_START_GATE_TIMEOUT_S; D2R_START_GATE_DOMAINS=0 off)", timeout().as_secs()) } else { "OFF (D2R_START_GATE_DOMAINS=0): former gate".to_string() }
        );
        on
    })
}
fn enabled_from(v: Option<&str>) -> bool {
    v.is_none_or(|v| v.trim() != "0")
}

/// Domain time-out after the former gate (AUTHORED 90 s; `D2R_START_GATE_TIMEOUT_S`).
pub fn timeout() -> Duration {
    Duration::from_secs(timeout_from(std::env::var("D2R_START_GATE_TIMEOUT_S").ok().as_deref()))
}
fn timeout_from(v: Option<&str>) -> u64 {
    v.and_then(|v| v.trim().parse().ok()).unwrap_or(90)
}

/// Tracks the time since the former gate was satisfied and prints one line when the gate opens or times out.
#[derive(Default)]
pub struct StartGate {
    base_at: Option<std::time::Instant>,
}
impl StartGate {
    /// One iteration: `pending` = start windows with a pending added domain ("key:domain").
    pub fn step(&mut self, base_ready: bool, pending: &[String], what: &str, frame: u64) -> Gate {
        if base_ready && self.base_at.is_none() {
            self.base_at = Some(std::time::Instant::now());
            if enabled() && !pending.is_empty() {
                println!("906 START GATE (startgate) {what}: terrain/Standard ready at frame {frame}; waiting for grass/foliage of {} start windows: {:?}", pending.len(), first(pending));
            }
        }
        let g = decide(enabled(), base_ready, !pending.is_empty(), self.base_at.map(|t| t.elapsed()), timeout());
        let waited = self.base_at.map_or(0., |t| t.elapsed().as_secs_f64());
        if matches!(g, Gate::Open | Gate::TimedOut) {
            crate::timeline::gate_open(frame);
        }
        match g {
            Gate::Open if enabled() => println!("906 START GATE (startgate) {what}: open at frame {frame}: every start window settled in terrain, Standard, grass, foliage; {waited:.1} s after terrain/Standard"),
            Gate::TimedOut => println!(
                "906 START GATE (startgate) {what}: TIME-OUT after {waited:.1} s at frame {frame} (D2R_START_GATE_TIMEOUT_S {}): the world is shown with {} start windows pending: {:?}",
                timeout().as_secs(),
                pending.len(),
                first(pending)
            ),
            _ => {}
        }
        g
    }
}
fn first(p: &[String]) -> &[String] {
    &p[..p.len().min(12)]
}

#[cfg(test)]
mod startgate_tests {
    use super::*;
    const T: Duration = Duration::from_secs(90);

    #[test]
    fn the_world_waits_for_grass_and_foliage_after_terrain() {
        assert_eq!(decide(true, false, true, None, T), Gate::WaitBase);
        assert_eq!(decide(true, false, false, None, T), Gate::WaitBase);
        assert_eq!(decide(true, true, true, Some(Duration::from_secs(5)), T), Gate::WaitDomains);
        assert_eq!(decide(true, true, false, Some(Duration::from_secs(5)), T), Gate::Open);
    }

    #[test]
    fn a_domain_that_never_settles_times_out() {
        assert_eq!(decide(true, true, true, Some(Duration::from_secs(89)), T), Gate::WaitDomains);
        assert_eq!(decide(true, true, true, Some(T), T), Gate::TimedOut);
    }

    #[test]
    fn switched_off_is_the_former_gate() {
        assert_eq!(decide(false, true, true, Some(Duration::ZERO), T), Gate::Open);
        assert_eq!(decide(false, false, false, None, T), Gate::WaitBase);
        assert!(enabled_from(None) && enabled_from(Some("1")) && !enabled_from(Some("0")));
        assert_eq!(timeout_from(None), 90);
        assert_eq!(timeout_from(Some("30")), 30);
        assert_eq!(timeout_from(Some("x")), 90);
    }

    #[test]
    fn facts_on_the_worker_keep_a_window_pending() {
        // zip -20: facts queued behind the foliage pair translation; the former gate passed them.
        assert_eq!(window_pending(true, false, false, false), Some("grass/foliage facts"));
        assert_eq!(window_pending(true, true, true, false), Some("foliage pipelines/bind"));
        assert_eq!(window_pending(true, true, true, true), None);
        // no foliage draws, refused, or foliage off: settled once the facts are in
        assert_eq!(window_pending(true, true, false, false), None);
        // neither grass nor foliage on: nothing to wait for
        assert_eq!(window_pending(false, false, false, false), None);
    }
}
