//! An arrival is a one-shot permission from the loot filter, never inferred
//! from a visible pillar. The supplier key can survive a pickup and re-drop
//! between frames, so also remember the renderer's arrival revision.
use super::{Arc, BTreeMap, BTreeSet, CastFx, GleamOwner, GroundItemActors, Landing, ParticleStreamer};
use crate::classfx::barbarian_warcries::OverlayHeight;

const VALKYRIE_START: u16 = 165;

#[derive(Default)]
pub(super) struct Bursts(BTreeMap<u64, Ticket>);

#[derive(Default)]
struct Ticket {
    notified: bool,
    revision: Option<u64>,
    pending: bool,
    // Keep the receipt after natural expiry. A refreshed pillar is not a new drop.
    serial: Option<u64>,
}

#[derive(Clone, Copy)]
enum Ground {
    Loading,
    Culled(u64),
    Destination(Landing),
}

#[derive(Debug, PartialEq)]
enum Change {
    Stop(u64),
    Start(u64, Landing),
}

impl Bursts {
    pub(super) fn arriving(&mut self, keys: impl Iterator<Item = u64>) {
        for key in keys {
            self.0.entry(key).or_default().notified = true;
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn clear(&mut self, s: &mut ParticleStreamer) {
        for ticket in self.0.values() {
            if let Some(serial) = ticket.serial
                && let Some(fx) = s.casts.iter_mut().find(|fx| fx.serial() == serial && !fx.report.finished)
            {
                fx.hard_kill();
            }
        }
        self.0.clear();
    }

    #[cfg(test)]
    pub(super) fn serial(&self, key: u64) -> Option<u64> {
        self.0.get(&key)?.serial
    }

    fn changes(
        &mut self,
        selected: &BTreeSet<u64>,
        mut ground: impl FnMut(u64) -> Option<Ground>,
        ready: impl FnOnce() -> bool,
    ) -> Vec<Change> {
        let prepared = std::cell::LazyCell::new(ready);
        let mut changes = Vec::new();
        self.0.retain(|&key, ticket| {
            let Some(state) = ground(key) else {
                if let Some(serial) = ticket.serial {
                    changes.push(Change::Stop(serial));
                }
                return false;
            };
            // A resolved but culled drop must not flash on later camera entry.
            let selected_now = selected.contains(&key) && !matches!(state, Ground::Culled(_));
            if !selected_now {
                ticket.pending = false;
                ticket.notified = false;
                if let Some(serial) = ticket.serial.take() {
                    changes.push(Change::Stop(serial));
                }
            }
            let revision = match state {
                Ground::Loading => {
                    if let Some(serial) = ticket.serial.take() {
                        changes.push(Change::Stop(serial));
                    }
                    return true;
                }
                Ground::Culled(r) | Ground::Destination((r, _)) => r,
            };
            if ticket.revision != Some(revision) {
                if let Some(serial) = ticket.serial.take() {
                    changes.push(Change::Stop(serial));
                }
                ticket.revision = Some(revision);
                ticket.pending = ticket.notified && selected_now;
            }
            ticket.notified = false;
            if ticket.pending && let Ground::Destination(landing) = state && *prepared {
                ticket.pending = false;
                changes.push(Change::Start(key, landing));
            }
            true
        });
        changes
    }

    pub(super) fn frame(
        &mut self,
        selected: &BTreeSet<u64>,
        s: &mut ParticleStreamer,
        actors: Option<&GroundItemActors>,
        active: &BTreeMap<u64, usize>,
    ) {
        if self.is_empty() {
            return;
        }
        // Use the floor destination even while the mesh follows the drop arc.
        // Query flight revisions only to distinguish culling from unresolved loads.
        let flights = std::cell::OnceCell::new();
        let changes = self.changes(
            selected,
            |key| {
                let g = actors?;
                if !g.has_ground_item(key) {
                    return None;
                }
                if let Some(target) = g.destination_item(key) {
                    return Some(Ground::Destination(target));
                }
                if let Some((revision, _)) = g.landed_item(key) {
                    return Some(Ground::Culled(revision));
                }
                let revision = flights.get_or_init(|| g.flights()).iter()
                    .find_map(|&(k, r)| (k == key).then_some(r));
                Some(revision.map_or(Ground::Loading, Ground::Culled))
            },
            || CastFx::unit_overlay_ready(&s.catalogue, VALKYRIE_START),
        );
        for change in changes {
            match change {
                Change::Stop(serial) => {
                    if let Some(&index) = active.get(&serial) {
                        s.casts[index].hard_kill();
                    }
                }
                Change::Start(key, (revision, at)) => {
                    // The native one-shot supplies the definition offset, lift, clock and tail.
                    match CastFx::overlay_effects(
                        &s.catalogue, VALKYRIE_START, at, Arc::new(GleamOwner), OverlayHeight::Other,
                    ) {
                        Ok(fx) => {
                            if let Some(ticket) = self.0.get_mut(&key) {
                                ticket.serial = Some(fx.serial());
                                s.casts.push(fx);
                            }
                        }
                        Err(e) => eprintln!("Loot burst withheld for {key:#x} arrival {revision} (overlay 165): {e}"),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::Pillars;

    const FIRST: Landing = (1, [2., 3., 4.]);
    const NEXT: Landing = (2, [5., 6., 7.]);

    fn step(p: &mut Pillars, state: Option<Ground>, ready: bool) -> Vec<Change> {
        p.bursts.changes(&p.selected, |key| {
            assert_eq!(key, 7);
            state
        }, || ready)
    }

    #[test]
    fn fresh_glow_and_pillar_start_together_at_destination() {
        let mut p = Pillars::default();
        p.select([7].into_iter());
        let target = Some(Ground::Destination(FIRST));
        // A rejoined item without an arrival only qualifies for the pillar.
        assert!(step(&mut p, target, true).is_empty());
        assert_eq!(p.changes(|_| Some(FIRST), |_| false).1, vec![(7, FIRST)]);

        p.arriving([7, 7].into_iter());
        assert!(step(&mut p, Some(Ground::Loading), true).is_empty());
        assert!(p.changes(|_| None, |_| false).1.is_empty());
        // First flight frame has a floor destination: both burst and pillar start together.
        assert_eq!(step(&mut p, target, true), [Change::Start(7, FIRST)]);
        assert_eq!(p.changes(|_| Some(FIRST), |_| true), (vec![], vec![(7, FIRST)]));
        p.bursts.0.get_mut(&7).unwrap().serial = Some(42);
        p.live.insert(7, (FIRST, 100));
        // Subsequent flight and landing frames keep both live with zero restart or duplication.
        assert!(step(&mut p, target, true).is_empty());
        assert_eq!(p.changes(|_| Some(FIRST), |_| true), (vec![], vec![]));
        assert_eq!(p.burst_serial(7), Some(42));
        assert_eq!(p.pillar_serial(7), Some(100));
    }

    #[test]
    fn culled_flight_or_hidden_selection_cannot_replay() {
        let mut p = Pillars::default();
        let target = Some(Ground::Destination(FIRST));
        p.arriving([7].into_iter());
        assert!(step(&mut p, target, true).is_empty());
        p.select([7].into_iter());
        assert!(step(&mut p, target, true).is_empty());

        p.arriving([7].into_iter());
        assert!(step(&mut p, Some(Ground::Culled(2)), true).is_empty());
        let next = Some(Ground::Destination(NEXT));
        assert!(step(&mut p, next, true).is_empty());
        p.arriving([7].into_iter());
        assert_eq!(step(&mut p, target, true), [Change::Start(7, FIRST)]);
        p.bursts.0.get_mut(&7).unwrap().serial = Some(42);
        assert_eq!(step(&mut p, Some(Ground::Culled(1)), true), [Change::Stop(42)]);
        assert!(step(&mut p, target, true).is_empty());
    }

    #[test]
    fn refresh_reselection_and_recreated_pillar_do_not_replay() {
        let mut p = Pillars::default();
        p.select([7].into_iter());
        p.arriving([7].into_iter());
        let landed = Some(Ground::Destination(FIRST));
        assert_eq!(step(&mut p, landed, true), [Change::Start(7, FIRST)]);
        p.bursts.0.get_mut(&7).unwrap().serial = Some(42);
        p.live.insert(7, (FIRST, 100));
        p.select([7].into_iter());
        assert_eq!(p.changes(|_| Some(FIRST), |_| false), (vec![100], vec![(7, FIRST)]));
        p.arriving([7].into_iter());
        assert!(step(&mut p, landed, true).is_empty());
        assert_eq!(p.burst_serial(7), Some(42));
        assert!(step(&mut p, Some(Ground::Destination((1, NEXT.1))), true).is_empty());
        p.select(std::iter::empty());
        assert_eq!(step(&mut p, landed, true), [Change::Stop(42)]);
        p.select([7].into_iter());
        assert!(step(&mut p, landed, true).is_empty());
    }

    #[test]
    fn pickup_and_replacement_retire_pending_and_live_bursts() {
        let mut p = Pillars::default();
        p.select([7].into_iter());
        p.arriving([7].into_iter());
        assert!(step(&mut p, Some(Ground::Destination(FIRST)), false).is_empty());
        assert!(step(&mut p, None, true).is_empty());
        assert!(p.bursts.is_empty());
        assert!(step(&mut p, Some(Ground::Destination(FIRST)), true).is_empty());
        p.arriving([7].into_iter());
        assert!(step(&mut p, Some(Ground::Destination(FIRST)), false).is_empty());
        assert!(step(&mut p, Some(Ground::Destination(NEXT)), true).is_empty());
        p.arriving([7].into_iter());
        assert_eq!(step(&mut p, Some(Ground::Destination(FIRST)), true), [Change::Start(7, FIRST)]);
        p.bursts.0.get_mut(&7).unwrap().serial = Some(42);
        p.arriving([7].into_iter());
        assert_eq!(
            step(&mut p, Some(Ground::Destination(NEXT)), true),
            [Change::Stop(42), Change::Start(7, NEXT)]
        );
        assert!(step(&mut p, Some(Ground::Destination(NEXT)), true).is_empty());
        p.bursts.0.get_mut(&7).unwrap().serial = Some(43);
        assert_eq!(step(&mut p, None, true), [Change::Stop(43)]);
        assert_eq!(p.burst_serial(7), None);
        assert!(p.bursts.is_empty());
    }

    #[test]
    fn unprepared_overlay_waits_without_restarting() {
        let mut p = Pillars::default();
        p.select([7].into_iter());
        p.arriving([7].into_iter());
        let landed = Some(Ground::Destination(FIRST));
        assert!(step(&mut p, landed, false).is_empty());
        assert!(!p.refused);
        assert_eq!(step(&mut p, landed, true), [Change::Start(7, FIRST)]);
        assert!(step(&mut p, landed, false).is_empty());
        assert!(step(&mut p, landed, true).is_empty());
        p.arriving([7].into_iter());
        assert!(step(&mut p, Some(Ground::Destination(NEXT)), false).is_empty());
        assert!(step(&mut p, None, false).is_empty());
        assert!(step(&mut p, Some(Ground::Destination(NEXT)), true).is_empty());
    }

    #[test]
    fn full_valuable_drop_flight_burst_landing_pillar_and_pickup_teardown() {
        let mut p = Pillars::default();
        p.select([7].into_iter());
        p.arriving([7].into_iter());

        // Fresh drop in flight: destination is known, item has not landed yet.
        // Both arrival burst and light pillar start together on the same frame and anchor.
        let flight_anchor = Some(FIRST).or(None);
        assert_eq!(step(&mut p, Some(Ground::Destination(FIRST)), true), [Change::Start(7, FIRST)]);
        assert_eq!(p.changes(|_| flight_anchor, |_| true), (vec![], vec![(7, FIRST)]));
        p.bursts.0.get_mut(&7).unwrap().serial = Some(42);
        p.live.insert(7, (FIRST, 100));
        assert_eq!(p.burst_serial(7), Some(42));
        assert_eq!(p.pillar_serial(7), Some(100));

        // Still airborne on subsequent frame: neither effect replays, restarts, or duplicates.
        assert!(step(&mut p, Some(Ground::Destination(FIRST)), true).is_empty());
        assert_eq!(p.changes(|_| flight_anchor, |_| true), (vec![], vec![]));
        assert_eq!(p.burst_serial(7), Some(42));
        assert_eq!(p.pillar_serial(7), Some(100));

        // Landing: destination_item transitions to landed_item at the exact same anchor.
        // Pillar persists smoothly with the same serial and burst continues undisturbed.
        let landed_anchor = Some(FIRST).or(Some(FIRST));
        assert!(step(&mut p, Some(Ground::Destination(FIRST)), true).is_empty());
        assert_eq!(p.changes(|_| landed_anchor, |_| true), (vec![], vec![]));
        assert_eq!(p.burst_serial(7), Some(42));
        assert_eq!(p.pillar_serial(7), Some(100));

        // Already-landed item leaving view still keeps its pillar via landed_item fallback.
        let offscreen_landed = None.or(Some(FIRST));
        assert_eq!(p.changes(|_| offscreen_landed, |_| true), (vec![], vec![]));
        assert_eq!(p.pillar_serial(7), Some(100));

        // Pickup while selection still holds key: both burst and pillar are retired cleanly.
        assert_eq!(step(&mut p, None, true), [Change::Stop(42)]);
        assert_eq!(p.changes(|_| None, |_| true), (vec![100], vec![]));
        assert_eq!(p.burst_serial(7), None);
        assert_eq!(p.pillar_serial(7), None);
        assert!(p.bursts.is_empty());
        assert!(p.live.is_empty());
    }

    #[test]
    fn filter_deselect_and_reselect_tears_down_both_then_restores_only_pillar() {
        let mut p = Pillars::default();
        p.select([7].into_iter());
        p.arriving([7].into_iter());
        let target = Some(Ground::Destination(FIRST));

        // Launch both effects together in flight.
        assert_eq!(step(&mut p, target, true), [Change::Start(7, FIRST)]);
        assert_eq!(p.changes(|_| Some(FIRST), |_| true), (vec![], vec![(7, FIRST)]));
        p.bursts.0.get_mut(&7).unwrap().serial = Some(42);
        p.live.insert(7, (FIRST, 100));

        // Filter deselect stops both effects immediately.
        p.select(std::iter::empty());
        assert_eq!(step(&mut p, target, true), [Change::Stop(42)]);
        assert_eq!(p.changes(|_| Some(FIRST), |_| true), (vec![100], vec![]));
        assert_eq!(p.burst_serial(7), None);
        assert_eq!(p.pillar_serial(7), None);

        // Filter re-enable on the same item restores only the pillar without replaying the burst.
        p.select([7].into_iter());
        assert!(step(&mut p, target, true).is_empty());
        assert_eq!(p.changes(|_| Some(FIRST), |_| true), (vec![], vec![(7, FIRST)]));
    }
}
