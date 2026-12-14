//! Read-only join observation owned by one leased world. No renderer decision consults this state.
use std::sync::Mutex;

pub struct Entry {
    pub lease: (u64, u64),
    before: u64,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    era: u64,
    invalid: bool,
    first_pending: bool,
    released: bool,
    avatar_clear: bool,
    avatar_on_time: bool,
}

impl Entry {
    pub fn new(lease: (u64, u64), before: u64) -> Self {
        Self { lease, before, state: Mutex::new(State::default()) }
    }

    pub fn arm(&self, era: u64) {
        if let Ok(mut s) = self.state.lock() {
            s.invalid |= era <= self.before || s.era != 0;
            s.era = era;
        }
    }

    fn update(&self, era: u64, apply: impl FnOnce(&mut State)) {
        if let Ok(mut s) = self.state.lock() {
            if era != 0 && s.era == era && !s.invalid {
                apply(&mut s);
            }
        }
    }

    pub fn first(&self, era: u64) {
        self.update(era, |s| s.first_pending = true);
    }
    pub fn first_delivered(&self, era: u64) {
        self.update(era, |s| s.first_pending = false);
    }
    pub fn released(&self, era: u64, avatar_pending: bool) {
        self.update(era, |s| {
            s.released = !s.first_pending;
            s.avatar_on_time = s.released && s.avatar_clear && !avatar_pending;
        });
    }
    pub fn avatar(&self, era: u64, pending: bool, within_limit: bool) {
        self.update(era, |s| {
            s.avatar_clear = !pending;
            s.avatar_on_time |= s.released && !pending && within_limit;
        });
    }
    pub fn timeout(&self, era: u64) {
        self.update(era, |s| s.invalid = true);
    }
    pub fn frame_era(&self, lease: (u64, u64), current: u64) -> u64 {
        if self.lease == lease && self.state.lock().is_ok_and(|s| !s.invalid && s.era == current) {
            current
        } else {
            0
        }
    }
    pub fn natural(&self, era: u64) -> bool {
        era != 0 && self.state.lock().is_ok_and(|s| s.era == era && !s.invalid && s.released && s.avatar_on_time)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cast_entry_requires_current_complete_delivery_and_timely_avatar() {
        let start = || {
            let entry = Entry::new((1, 2), 7);
            entry.arm(8);
            entry.first(8);
            entry
        };
        for (expected, sent, failed) in [(0, 0, 0), (3, 2, 0), (3, 3, 1)] {
            assert!(!delivered(expected, sent, failed));
        }
        assert!(delivered(3, 3, 0));
        let stale = start();
        stale.first_delivered(7);
        stale.avatar(8, false, true);
        stale.released(8, false);
        assert!(!stale.natural(8), "an earlier world's first part cannot qualify this join");

        let current = start();
        current.first_delivered(8);
        current.released(8, true);
        assert!(!current.natural(8));
        current.avatar(8, false, true);
        assert!(current.natural(8));
        assert!(!current.natural(7));

        let timed_out = start();
        timed_out.first_delivered(8);
        timed_out.released(8, true);
        timed_out.timeout(8);
        timed_out.avatar(8, false, true);
        assert!(!timed_out.natural(8), "late placement cannot turn a timeout into clean evidence");
    }
}

/// A last item removed before a failed send has not been delivered.
pub fn delivered(expected: usize, sent: usize, failed: usize) -> bool {
    expected != 0 && expected == sent && failed == 0
}

/// `camera`: the rig focus, straight above the logical point or on its unit ray.
pub fn same_ground(hero: [f32; 2], focus: [f32; 2], camera: [f32; 3]) -> bool {
    let along_ray = || {
        let [x, z] = crate::unit_ray::plan(camera);
        (x - hero[0]).abs() < 1e-2 && (z - hero[1]).abs() < 1e-2
    };
    hero.iter().all(|v| v.is_finite()) && hero == focus && (hero == [camera[0], camera[2]] || along_ray())
}
