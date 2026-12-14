/// Active game seconds fed by the selected live, background, or deterministic driver.
/// The native catch-up budget is 120 ticks. Drop time beyond a single such stall.
#[derive(Default)]
pub struct WorldTime {
    pub seconds: f64,
    rounding: f64,
    previous: f64,
}

impl WorldTime {
    /// Fractions along the current interval at which 60 Hz world ticks fell.
    pub fn tick_fractions(&self) -> impl Iterator<Item = f32> + use<> {
        use crate::map_particles::placement_frame;
        let start = self.previous;
        let elapsed = self.seconds - start;
        let first = placement_frame(start, 0.) + 1;
        let last = placement_frame(self.seconds, 0.);
        (first..=last).map(move |tick| ((tick as f64 / 60. - start) / elapsed).clamp(0., 1.) as f32)
    }

    pub fn advance(&mut self, dt: f64) -> f64 {
        self.previous = self.seconds;
        if !dt.is_finite() || dt <= 0. {
            return 0.;
        }
        let step = dt.min(2.);
        let corrected = step - self.rounding;
        let next = self.seconds + corrected;
        self.rounding = (next - self.seconds) - corrected;
        self.seconds = next;
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_particles::placement_frame;

    #[test]
    fn orb_world_ticks_are_independent_of_presentations() {
        for deltas in [vec![1. / 30.; 30], vec![1. / 60.; 60], vec![1. / 150.; 150],
                       vec![0.007, 0.039, 0., 0.011, 0.143, 0.25, 0.55]] {
            let mut clock = WorldTime::default();
            let mut ticks = 0;
            for dt in deltas {
                let start = clock.seconds;
                clock.advance(dt);
                for fraction in clock.tick_fractions() {
                    ticks += 1;
                    let time = start + dt * f64::from(fraction);
                    assert!((time - f64::from(ticks) / 60.).abs() < 1e-7);
                }
            }
            assert_eq!(ticks, 60);
            clock.advance(0.);
            assert_eq!(clock.tick_fractions().count(), 0);
            clock.advance(10.);
            assert_eq!(clock.tick_fractions().count(), 120);
        }
    }

    #[test]
    fn fire_elapsed_pause_stall_and_new_placement() {
        let mut clock = WorldTime::default();
        clock.advance(0.125);
        let born = clock.seconds;
        for _ in 0..150 {
            clock.advance(1. / 150.);
        }
        assert_eq!(placement_frame(clock.seconds, born), 60);
        for dt in [0., -1., f64::NAN, f64::INFINITY] {
            assert_eq!(clock.advance(dt), 0.);
        }
        assert_eq!(placement_frame(clock.seconds, born), 60);
        assert_eq!(clock.advance(3600.), 2.);
        assert_eq!(placement_frame(clock.seconds, born), 180);
        clock.advance(1. / 60.);
        assert_eq!(placement_frame(clock.seconds, born), 181);
    }

    #[test]
    #[ignore = "requires installed game programs"]
    fn fire_elapsed_original_particles_and_lights() {
        use d2r_particles::pvm::{capture, EffectInstance, EffectProgram, InstanceConfig, SeedPolicy};
        use crate::map_particle_lights::{light_renderers, light_samples};
        let game = d2r_assets::gamefiles::require();
        let schedules = [vec![1. / 15.; 15], vec![1. / 60.; 60], vec![1. / 150.; 150],
                         vec![0.007, 0.039, 0., 0.011, 0.143, 0.25, 0.55]];
        let identity = std::array::from_fn(|i| if i % 5 == 0 { 1. } else { 0. });
        for (key, mode) in [
            ("data/hd/vfx/particles/objects/env_wood/rogue_bonfire/rogue_bonfire.particles", 1), // world: the viewer's campfire::BONFIRE_PROGRAM key
            ("data/hd/vfx/particles/objects/braziers/hell_brazier_1/vfx_hellbrazier1_neutral.particles", 0),
            ("data/hd/vfx/particles/objects/braziers/hell_brazier_2/vfx_hellbrazier2_neutral.particles", 0),
        ] {
            let program = std::sync::Arc::new(EffectProgram::bind(&game.read(key).unwrap()).unwrap());
            let plans = capture::plan(&program).unwrap();
            let lights = light_renderers(&program, &plans).unwrap();
            let mut reference = None;
            for steps in &schedules {
                let mut clock = WorldTime::default();
                let cfg = InstanceConfig { seed: SeedPolicy::Native { root_word: 3101 }, object_state: Some(mode), ..Default::default() };
                let mut sim = EffectInstance::new(program.clone(), cfg).unwrap();
                let mut checkpoints = Vec::new();
                for sec in 1..=3 {
                    for &dt in steps {
                        clock.advance(dt);
                        let target = placement_frame(clock.seconds, 0.);
                        while sim.frame <= target as u64 {
                            sim.tick_frame(1. / 60.).unwrap();
                        }
                    }
                    assert_eq!(sim.frame, sec * 60 + 1);
                    let records: Vec<_> = light_samples(&sim, &plans, &lights, &identity)
                        .iter().filter_map(|l| l.record()).collect();
                    assert!(!records.is_empty(), "{key} missing light at {sec}s");
                    checkpoints.push((sim.frame_json(&plans, sim.frame, usize::MAX), records));
                }
                assert_ne!(checkpoints[0].1, checkpoints[1].1, "{key} light must animate");
                if let Some(expected) = &reference {
                    assert!(expected == &checkpoints, "{key} renderer inputs or lights changed with cadence");
                } else {
                    reference = Some(checkpoints);
                }
            }
            println!("{key}: identical renderer input words and light records at ticks 61,121,181 for 15/60/150 Hz and irregular steps");
        }
    }
}
