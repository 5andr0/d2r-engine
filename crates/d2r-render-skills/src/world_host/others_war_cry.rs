#[derive(Clone, Copy)]
pub(super) struct ReleaseMarker {
    assignment: u64,
    serial: u64,
    seconds: f32,
    trace_cast: u64,
    reached: bool,
    /// The warcry whose ring this marker releases (War Cry 154 or a `RING_SKILLS` row).
    skill: u32,
}

impl ReleaseMarker {
    pub(super) fn new(assignment: u64, serial: u64, seconds: f32) -> Self {
        Self { assignment, serial, seconds, trace_cast: 0, reached: false, skill: 154 }
    }

    pub(super) fn marker(&self) -> (u64, f32) {
        (self.serial, self.seconds)
    }

    pub(super) fn sampled(slot: &mut Option<Self>, current: Option<u64>, reached: bool) {
        if let Some(marker) = slot {
            if reached {
                if !marker.reached {
                    war_cry_trace::event(marker.trace_cast, format_args!("marker_crossed action_serial={}", marker.serial));
                }
                marker.reached = true;
            } else if current != Some(marker.serial) {
                war_cry_trace::event(marker.trace_cast, format_args!("marker_cancelled current={current:?}"));
                *slot = None;
            }
        }
    }

    pub(super) fn take(slot: &mut Option<Self>, assignment: u64) -> Option<u64> {
        let marker = (*slot)?;
        if marker.assignment != assignment || marker.reached {
            *slot = None;
        }
        (marker.assignment == assignment && marker.reached).then_some(marker.serial)
    }
}

use crate::classfx::{war_cry_presentation, war_cry_trace};
use crate::world_frame::{LocalWarCryOwner, OtherPlayerPose};

impl super::Others {
    /// Called only after equip accepted the local War Cry clip.
    pub fn arm_local_war_cry(&mut self, owner: LocalWarCryOwner, skill: u32, trace_cast: u64) {
        let refused = |reason| war_cry_trace::event(trace_cast, format_args!("marker_refused reason={reason}"));
        let Some(unit) = self.units.get_mut(&owner.player) else { refused("unit"); return };
        unit.local_war_cry = None;
        if !unit.ready || unit.corpse_of.is_some() || !matches!(unit.pose, Some(OtherPlayerPose::Loco(_))) {
            refused("unit_pose_or_readiness");
            return;
        }
        let Some((look, actor)) = unit.actor.as_ref() else { refused("actor"); return };
        let Some((clip, serial)) = actor.action().zip(actor.action_serial()) else { refused("action"); return };
        let Ok(duration) = actor.set().duration(clip) else { refused("clip_duration"); return };
        let marker = war_cry_presentation::local_marker(&look.family, clip, duration);
        war_cry_trace::event(trace_cast, format_args!(
            "equipped_marker family={} clip={clip} action_serial={serial} duration={duration} seconds={marker:?}", look.family
        ));
        if let Some(seconds) = marker {
            unit.local_war_cry = Some(ReleaseMarker { trace_cast, skill, ..ReleaseMarker::new(owner.assignment, serial, seconds) });
        }
    }

    /// A local Leap / Leap Attack: the landing ring releases when the land step begins (after
    /// `action` started the sequence). Uses the War Cry marker slot and its owner checks.
    pub fn arm_local_leap(&mut self, owner: LocalWarCryOwner, skill: u32, trace_cast: u64) {
        let refused = |reason| war_cry_trace::event(trace_cast, format_args!("leap_marker_refused reason={reason}"));
        let Some(unit) = self.units.get_mut(&owner.player) else { refused("unit"); return };
        unit.local_war_cry = None;
        if !unit.ready || unit.corpse_of.is_some() || !matches!(unit.pose, Some(OtherPlayerPose::Loco(_))) {
            refused("unit_pose_or_readiness");
            return;
        }
        let Some((_, actor)) = unit.actor.as_ref() else { refused("actor"); return };
        let current = actor.action_serial();
        let Some((_, serial, land)) = unit.leap_land.filter(|&(s, serial, _)| s == skill && Some(serial) == current) else {
            refused("no_leap_sequence");
            return;
        };
        war_cry_trace::event(trace_cast, format_args!("leap_marker skill={skill} action_serial={serial} land={land}"));
        unit.local_war_cry = Some(ReleaseMarker { trace_cast, skill, ..ReleaseMarker::new(owner.assignment, serial, land) });
    }

    pub fn clear_local_war_cry(&mut self, player: u32) {
        if let Some(unit) = self.units.get_mut(&player) {
            unit.local_war_cry = None;
        }
    }

    pub fn release_local_war_cry(&mut self, owner: LocalWarCryOwner) -> Option<war_cry_presentation::LocalRelease> {
        let unit = self.units.get_mut(&owner.player).filter(|unit| unit.ready)?;
        let (trace_cast, skill) = unit.local_war_cry.map(|m| (m.trace_cast, m.skill))?;
        let serial = ReleaseMarker::take(&mut unit.local_war_cry, owner.assignment)?;
        let (_, actor) = unit.actor.as_ref()?;
        war_cry_presentation::release_local(skill, serial, actor.at(), trace_cast)
    }
}
