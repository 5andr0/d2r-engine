//! The classic spell clock over an HD cast clip.
//!
//! Two presentations share one type ([`ClassicSpellPose`]):
//!
//! - **Forwarded rate (cast-rate, default).** The HD clip plays from offset 0 at the classic rate ratio
//!   (live Q8 increment / AnimData base increment = rate% / 100, so 1.0 at 0 FCR and 1.75 at the cap) until its own
//!   end. The classic cycle still ends the cast mode: from then the hero may cast again or move, and the rest of the
//!   clip is a tail that a new action or locomotion cuts with the state machine crossfade. The effect release stays
//!   at the classic action tick. Evidence: the retained original client forwards the ratio to the HD controller with
//!   no duration normalisation (wiki "Original animation speed and breakpoints180": monster casts, controlled test).
//!   For player casts it is a HYPOTHESIS. Off: `D2R_CAST_HD_RATE=0`.
//! - **Release-mapped.** The HD windup `0..release` spans the classic action interval and the HD recovery
//!   spans the rest of the classic cycle, so the whole clip ends with the classic mode. This compresses the recovery
//!   (a 0.967 s Sorceress clip in a 0.36 s cycle), which played Teleport "really really fast" (user, 2026-12-11).
//!   It stays for attack-rate timings, which carry no forwarded rate, and as the off switch of the rule above.

/// Classic game frames per second.
pub const CLASSIC_HZ: f32 = 25.0;

/// One ordinary spell's action and recovery for a connected animation.
#[derive(Clone, Debug)]
pub struct SpellTiming {
    pub action_ticks: u32,
    pub cycle_ticks: u32,
    pub action_s: f32,
    pub cycle_s: f32,
    pub source: String,
    /// The HD playback rate the original client forwards for this mode (live increment / base increment), when the
    /// timing comes from the cast rate law. None: the release-mapped pose applies.
    pub hd_rate: Option<f32>,
}

/// The forwarded HD rate rule is on (default) unless `D2R_CAST_HD_RATE=0`.
pub fn forwarded_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_CAST_HD_RATE").map_or(true, |v| v.trim() != "0"))
}

/// The classic cast rate percent of a player at `fcr` faster cast rate: 100 + floor(120 FCR / (120 + FCR)), at most
/// 175. SOURCE: D2MOO `Units.cpp` cast-mode rate (legacy code reconstruction of 1.14d).
pub fn cast_rate_pct(fcr: u32) -> u32 {
    let f = u64::from(fcr);
    (100 + (120 * f) / (120 + f)).min(175) as u32
}

/// Wall time follows the classic SC clock. Each redraw samples the HD windup
/// or recovery continuously on its own side of the original release event,
/// or the forwarded-rate clip (module note).
#[derive(Clone, Copy, Debug)]
pub struct ClassicSpellPose {
    elapsed_s: f64,
    action_s: f64,
    cycle_s: f64,
    release_s: f32,
    duration_s: f32,
    /// Forwarded HD rate: the clip plays at this rate to its own end.
    rate: Option<f32>,
}

impl ClassicSpellPose {
    pub fn new(timing: &SpellTiming, release_s: f32, duration_s: f32) -> Option<Self> {
        if !(release_s.is_finite() && duration_s.is_finite() && release_s > 0.0
            && release_s < duration_s && timing.action_ticks > 0 && timing.action_ticks < timing.cycle_ticks)
        {
            return None;
        }
        Some(Self {
            elapsed_s: 0.0,
            action_s: f64::from(timing.action_ticks) / f64::from(CLASSIC_HZ),
            cycle_s: f64::from(timing.cycle_ticks) / f64::from(CLASSIC_HZ),
            release_s,
            duration_s,
            rate: None,
        })
    }

    /// The forwarded-rate presentation of `timing` over a clip of `duration_s` (None: the timing has no forwarded
    /// rate, the rule is off, or the inputs are not usable).
    pub fn forwarded(timing: &SpellTiming, duration_s: f32) -> Option<Self> {
        let rate = timing.hd_rate.filter(|r| r.is_finite() && *r > 0.0 && forwarded_on())?;
        if !(duration_s.is_finite() && duration_s > 0.0 && timing.cycle_ticks > 0 && timing.action_ticks <= timing.cycle_ticks) {
            return None;
        }
        Some(Self {
            elapsed_s: 0.0,
            action_s: f64::from(timing.action_ticks) / f64::from(CLASSIC_HZ),
            cycle_s: f64::from(timing.cycle_ticks) / f64::from(CLASSIC_HZ),
            release_s: 0.0,
            duration_s,
            rate: Some(rate),
        })
    }

    /// The forwarded HD rate (None: release-mapped).
    pub fn rate(&self) -> Option<f32> {
        self.rate
    }

    /// The classic cast mode has ended: a forwarded clip now plays its tail. A release-mapped pose ends with the
    /// cycle, so this is false for it while it plays.
    pub fn cycle_done(&self) -> bool {
        self.rate.is_some() && self.elapsed_s + 1e-6 >= self.cycle_s
    }

    /// Wall seconds from the cast start until the action ends: a forwarded clip's own end at its rate, held on its
    /// last pose until the classic cycle when it is shorter.
    pub fn wall_s(&self) -> f32 {
        match self.rate {
            Some(rate) => (f64::from(self.duration_s) / f64::from(rate)).max(self.cycle_s) as f32,
            None => self.cycle_s as f32,
        }
    }

    pub fn advance(&mut self, dt: f32) {
        self.elapsed_s += f64::from(dt.max(0.0));
    }

    /// The exact clip sample, or the wall time since the clip (forwarded) or the classic cycle (release-mapped) ended.
    pub fn sample_after(self, dt: f32) -> Result<f32, f32> {
        let at = self.elapsed_s + f64::from(dt.max(0.0));
        if let Some(rate) = self.rate {
            let end = f64::from(self.wall_s());
            let last = (self.duration_s - 1e-4).max(0.0);
            return if at >= end { Err((at - end) as f32) } else { Ok(((at * f64::from(rate)) as f32).min(last)) };
        }
        if at >= self.cycle_s {
            Err((at - self.cycle_s) as f32)
        } else if at < self.action_s {
            Ok(self.release_s * (at / self.action_s) as f32)
        } else {
            let recovery = ((at - self.action_s) / (self.cycle_s - self.action_s)) as f32;
            Ok(self.release_s + (self.duration_s - self.release_s) * recovery)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timing(action_ticks: u32, cycle_ticks: u32, hd_rate: Option<f32>) -> SpellTiming {
        SpellTiming {
            action_ticks,
            cycle_ticks,
            action_s: action_ticks as f32 / CLASSIC_HZ,
            cycle_s: cycle_ticks as f32 / CLASSIC_HZ,
            source: "test".into(),
            hd_rate,
        }
    }

    #[test]
    fn cast_rate_percent_follows_the_classic_law() {
        // EFCR = floor(120 FCR / (120 + FCR)); rate = min(100 + EFCR, 175).
        for (fcr, pct) in [(0, 100), (9, 108), (20, 117), (37, 128), (63, 141), (70, 144), (105, 156), (200, 175), (9999, 175)] {
            assert_eq!(cast_rate_pct(fcr), pct, "FCR {fcr}");
        }
    }

    #[test]
    fn forwarded_clip_keeps_its_duration_and_ends_the_mode_at_the_cycle() {
        // Sorceress 1hs_cast 0.9666668 s at 70 FCR (rate 1.44): cycle 9 ticks, action 5 ticks.
        let mut p = ClassicSpellPose::forwarded(&timing(5, 9, Some(1.44)), 0.966_666_8).expect("forwarded");
        assert_eq!(p.rate(), Some(1.44));
        assert!((p.wall_s() - 0.671_296).abs() < 1e-4, "{}", p.wall_s());
        assert!((p.sample_after(0.2).unwrap() - 0.288).abs() < 1e-5);
        p.advance(0.355);
        assert!(!p.cycle_done(), "8.9 ticks: the mode still runs");
        p.advance(0.006);
        assert!(p.cycle_done(), "9 ticks: the classic cycle ended");
        assert!(p.sample_after(0.0).is_ok(), "the clip tail still plays");
        p.advance(0.32);
        let over = p.sample_after(0.0).expect_err("the clip ended");
        assert!((over - (0.681 - 0.671_296)).abs() < 1e-4, "{over}");
    }

    #[test]
    fn a_short_forwarded_clip_holds_its_last_pose_until_the_cycle() {
        // A 0.4167 s clip at rate 1 inside a 19-tick (0.76 s) sequence cycle.
        let mut p = ClassicSpellPose::forwarded(&timing(7, 19, Some(1.0)), 0.416_666_7).unwrap();
        assert!((p.wall_s() - 0.76).abs() < 1e-6);
        p.advance(0.6);
        assert!((p.sample_after(0.0).unwrap() - (0.416_666_7 - 1e-4)).abs() < 1e-6, "held on the last pose");
        assert!(!p.cycle_done());
        p.advance(0.17);
        assert!(p.cycle_done() && p.sample_after(0.0).is_err());
    }

    #[test]
    fn release_mapped_pose_is_unchanged_without_a_forwarded_rate() {
        assert!(ClassicSpellPose::forwarded(&timing(5, 9, None), 0.97).is_none());
        let p = ClassicSpellPose::new(&timing(5, 9, None), 0.333, 0.966_666_8).expect("mapped");
        assert_eq!(p.rate(), None);
        assert!(!p.cycle_done());
        assert!((p.sample_after(0.2).unwrap() - 0.333).abs() < 1e-5);
        assert!((p.sample_after(0.36).unwrap_err()).abs() < 1e-5);
    }
}
