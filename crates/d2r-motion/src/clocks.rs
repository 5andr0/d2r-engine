use crate::{Result, require};
pub const FADE_SECONDS: f64 = 0.15_f32 as f64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Phase {
    pub locomotion_seconds: f64,
    pub action_seconds: f64,
    pub upper_weight: f32,
}

/// One instance per actor. Rate setters affect future increments only.
#[derive(Clone, Debug)]
pub struct ActorClocks {
    run: f64,
    action: f64,
    age: f64,
    duration: f64,
    end_age: f64,
    run_rate: f64,
    action_rate: f64,
    active: bool,
    ended: bool,
}
impl Default for ActorClocks {
    fn default() -> Self {
        Self {
            run: 0.,
            action: 0.,
            age: 0.,
            duration: 0.,
            end_age: 0.,
            run_rate: 1.,
            action_rate: 1.,
            active: false,
            ended: false,
        }
    }
}
fn rate(value: f64) -> Result<()> {
    require(
        value.is_finite() && value > 0.,
        "rate must be finite and positive",
    )
}
pub(crate) fn smooth(value: f64) -> f32 {
    let x = value.clamp(0., 1.) as f32;
    x * x * (3. - 2. * x)
}
impl ActorClocks {
    pub fn set_run_rate(&mut self, value: f64) -> Result<()> {
        rate(value)?;
        self.run_rate = value;
        Ok(())
    }
    pub fn set_action_rate(&mut self, value: f64) -> Result<()> {
        rate(value)?;
        self.action_rate = value;
        Ok(())
    }
    pub fn begin_action(&mut self, original_duration: f64) -> Result<()> {
        rate(original_duration)?;
        self.duration = original_duration;
        self.action = 0.;
        self.age = 0.;
        self.end_age = 0.;
        self.active = true;
        self.ended = false;
        Ok(())
    }
    pub fn advance(&mut self, dt: f64) -> Result<()> {
        require(
            dt.is_finite() && dt >= 0.,
            "delta time must be finite and nonnegative",
        )?;
        let run = self.run + dt * self.run_rate;
        let action = self.action
            + if self.active {
                dt * self.action_rate
            } else {
                0.
            };
        let age = self.age + if self.active { dt } else { 0. };
        require(
            run.is_finite() && action.is_finite() && age.is_finite(),
            "accumulated clock overflow",
        )?;
        if self.active && !self.ended && action >= self.duration {
            self.end_age = self.age + (self.duration - self.action) / self.action_rate;
            self.ended = true;
        }
        self.run = run;
        self.action = action;
        self.age = age;
        Ok(())
    }
    pub fn phase(&self) -> Phase {
        let weight = if !self.active {
            0.
        } else if self.ended {
            smooth(self.end_age / FADE_SECONDS)
                * (1. - smooth((self.age - self.end_age) / FADE_SECONDS))
        } else {
            smooth(self.age / FADE_SECONDS)
        };
        Phase {
            locomotion_seconds: self.run,
            action_seconds: self.action,
            upper_weight: weight,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rates_preserve_phase_and_advance_independently() {
        let mut clock = ActorClocks::default();
        clock.advance(0.8).unwrap();
        clock.begin_action(1.).unwrap();
        clock.advance(0.2).unwrap();
        let before = clock.phase();
        clock.set_run_rate(2.25).unwrap();
        clock.set_action_rate(0.5).unwrap();
        clock.advance(0.).unwrap();
        assert_eq!(clock.phase(), before);
        clock.advance(0.1).unwrap();
        assert!(
            (clock.phase().locomotion_seconds - before.locomotion_seconds - 0.225).abs() < 1e-12
        );
        assert!((clock.phase().action_seconds - before.action_seconds - 0.05).abs() < 1e-12);
    }
    #[test]
    fn invalid_updates_are_atomic() {
        let mut c = ActorClocks::default();
        let before = c.phase();
        for bad in [-1., f64::NAN, f64::INFINITY] {
            assert!(c.advance(bad).is_err());
        }
        for bad in [0., -1., f64::NAN, f64::INFINITY] {
            assert!(c.set_run_rate(bad).is_err());
            assert!(c.set_action_rate(bad).is_err());
        }
        assert_eq!(c.phase(), before);
    }
    #[test]
    fn fast_action_does_not_snap_at_end() {
        let mut c = ActorClocks::default();
        c.set_action_rate(10.).unwrap();
        c.begin_action(1.).unwrap();
        c.advance(0.1 - 1e-8).unwrap();
        let a = c.phase().upper_weight;
        c.advance(2e-8).unwrap();
        assert!((a - c.phase().upper_weight).abs() < 1e-5);
    }
}
