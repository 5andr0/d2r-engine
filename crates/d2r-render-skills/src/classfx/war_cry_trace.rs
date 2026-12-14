//! Opt-in diagnostics for the equipped local War Cry ring. Cast IDs are process-local.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

pub fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("D2R_WAR_CRY_RING_TRACE").as_deref() == Ok("1"))
}

pub fn start() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    if enabled() { NEXT.fetch_add(1, Ordering::Relaxed) } else { 0 }
}

pub fn event(cast: u64, message: fmt::Arguments<'_>) {
    if cast != 0 {
        eprintln!("war_cry_ring cast={cast} {message}");
    }
}

#[derive(Clone, Debug, Default)]
struct Counts {
    live: usize,
    selected_records: usize,
    drawn_units: BTreeSet<u64>,
    indexed_draws: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Frame {
    owners: BTreeMap<u64, u64>,
    casts: BTreeMap<u64, Counts>,
}

impl Frame {
    pub fn collect(live: impl Iterator<Item = (u64, u64)>, selected: impl Iterator<Item = u64>) -> Option<Box<Self>> {
        let mut frame = Self::default();
        for (instance, cast) in live.filter(|&(_, cast)| cast != 0) {
            frame.owners.insert(instance, cast);
            frame.casts.entry(cast).or_default().live += 1;
        }
        if frame.owners.is_empty() {
            return None;
        }
        for instance in selected {
            if let Some(counts) = frame.counts(instance) {
                counts.selected_records += 1;
            }
        }
        Some(Box::new(frame))
    }

    fn counts(&mut self, instance: u64) -> Option<&mut Counts> {
        self.casts.get_mut(self.owners.get(&instance)?)
    }

    /// Called only after recording the indexed draw, including the per-instance batch path.
    pub(crate) fn encoded(&mut self, instance: u64, indices: u32) {
        if indices > 0 && let Some(counts) = self.counts(instance) {
            counts.drawn_units.insert(instance);
            counts.indexed_draws += 1;
        }
    }

    pub fn submitted(&self, frame: u64) {
        for (&cast, counts) in &self.casts {
            event(cast, format_args!(
                "scene_submitted frame={frame} live_units={} selected_records={} drawn_units={} indexed_draws={}",
                counts.live, counts.selected_records, counts.drawn_units.len(), counts.indexed_draws
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_casts_keep_their_own_draws_and_zero_draw_frames() {
        let mut frame = Frame::collect(
            [(100, 1), (101, 2), (102, 1), (103, 0)].into_iter(),
            [100, 100, 101, 103].into_iter(),
        ).unwrap();
        frame.encoded(100, 6);
        frame.encoded(100, 12);
        frame.encoded(101, 0);
        frame.encoded(103, 6);
        let a = &frame.casts[&1];
        assert_eq!((a.live, a.selected_records, a.drawn_units.len(), a.indexed_draws), (2, 2, 1, 2));
        let b = &frame.casts[&2];
        assert_eq!((b.live, b.selected_records, b.drawn_units.len(), b.indexed_draws), (1, 1, 0, 0));
        assert_eq!(frame.casts.len(), 2);
        assert!(Frame::collect([(103, 0)].into_iter(), [103].into_iter()).is_none());
    }
}
