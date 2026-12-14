//! Same-frame local ownership and output-pixel bounds for the connected human body.
use super::ConnectedHero;
use crate::map_actor::{ActorSet, PlayerActor, gpuskin::bind_radius};
use crate::map_avatar::{AvatarId, Avatars};
use crate::map_cows::view::half_extent;
use crate::map_viewer::{M4, transform};
use crate::world_frame::{LocalHero, PeerOverheadPixels};
use crate::world_host::others::screen_box;
use std::sync::{Arc, Weak};

#[derive(Clone, Copy, PartialEq)]
enum Rig {
    Connected,
    Sorceress,
}

struct Placement {
    owner: (u32, u64),
    frame: u64,
    rig: Rig,
    class: u8,
    at: [f32; 3],
    vp: M4,
    extent: [u32; 2],
}

pub(in crate::world_host) struct LocalBody {
    owner: (u32, u64),
    frame: u64,
    pixels: PeerOverheadPixels,
}

impl LocalBody {
    pub(in crate::world_host) fn pixels(
        &self,
        frame: u64,
        id: u32,
        assignment: u64,
    ) -> Option<PeerOverheadPixels> {
        (self.frame == frame && self.owner == (id, assignment)).then_some(self.pixels)
    }
}

#[derive(Default)]
pub(in crate::world_host) struct LocalBodyStage {
    placement: Option<Placement>,
    staged: Option<LocalBody>,
    half: Option<(Weak<ActorSet>, f32)>,
}

impl LocalBodyStage {
    /// Begin once per attempt. Supply the actual post-split connected sample and the
    /// grounded Sorceress placement from Player::frame, when that branch ran.
    pub(in crate::world_host) fn begin(
        &mut self,
        frame: u64,
        confirmed: Option<(u32, u64)>,
        connected: Option<LocalHero>,
        placed_avatar: Option<LocalHero>,
        floor: impl FnOnce([f32; 2]) -> Option<f32>,
        vp: M4,
        extent: [u32; 2],
    ) {
        self.placement = None;
        self.staged = None;
        let Some(owner) = confirmed else { return };
        // On the adoption frame both rigs can have been placed. Use the connected
        // sample until the host suppresses it on the next sample.
        let (hero, rig) = match (connected, placed_avatar) {
            (Some(h), _) => (h, Rig::Connected),
            (None, Some(h)) if h.class == 1 => (h, Rig::Sorceress),
            _ => return,
        };
        if hero.player != owner.0 || extent.contains(&0) || !vp.into_iter().all(f32::is_finite) {
            return;
        }
        let Some(y) = floor(hero.ground_hd) else {
            return;
        };
        let at = [hero.ground_hd[0], y, hero.ground_hd[1]];
        if at.into_iter().all(f32::is_finite) {
            self.placement = Some(Placement {
                owner,
                frame,
                rig,
                class: hero.class,
                at,
                vp,
                extent,
            });
        }
    }

    /// Wrap the connected body's existing stage. Missing placement still skips
    /// the draw and errors still reach the existing refusal handler.
    pub(in crate::world_host) fn stage_connected<E>(
        &mut self,
        frame: u64,
        slot: &mut ConnectedHero,
        stage: impl FnOnce(&mut PlayerActor) -> Result<(), E>,
    ) -> Option<Result<(), E>> {
        let placed_owner = self
            .placement
            .as_ref()
            .filter(|p| p.rig == Rig::Connected && p.frame == frame)
            .map(|p| (p.owner.0, p.class));
        if placed_owner.is_some() {
            self.staged = None;
        }
        let owner = slot
            .last_player
            .zip(slot.binding.as_ref().map(|(class, _)| *class));
        let actor = slot.actor_mut()?;
        let result = stage(actor);
        if placed_owner.is_some() && owner == placed_owner {
            self.capture(actor, result.is_ok());
        }
        Some(result)
    }

    /// Wrap the Avatars body's stage, before its equipment or tint stages.
    pub(in crate::world_host) fn stage_avatar<E>(
        &mut self,
        frame: u64,
        avatars: &mut Avatars,
        stage: impl FnOnce(&mut PlayerActor) -> Result<(), E>,
    ) -> Result<(), E> {
        let sorceress = avatars.active() == AvatarId::Sorceress;
        let actor = avatars.active_actor_mut();
        let result = stage(actor);
        if self
            .placement
            .as_ref()
            .is_some_and(|p| p.rig == Rig::Sorceress && p.frame == frame)
        {
            self.capture(actor, sorceress && result.is_ok());
        }
        result
    }

    fn capture(&mut self, actor: &PlayerActor, succeeded: bool) {
        let p = self.placement.as_ref().expect("selected local stage");
        self.staged = None;
        if !succeeded || !actor.staged_on_frame() || actor.at() != p.at {
            return;
        }
        let set = actor.shared_set();
        let key = Arc::downgrade(&set);
        let half = match &self.half {
            Some((previous, half)) if previous.ptr_eq(&key) => *half,
            _ => {
                let half = half_extent(bind_radius(&set), [1.; 3]);
                self.half = Some((key, half));
                half
            }
        };
        let size = p.extent.map(|v| v as f32);
        let [x, y, z, w] = transform([p.at[0], p.at[1], p.at[2], 1.], &p.vp);
        if ![x, y, z, w].into_iter().all(f32::is_finite)
            || w <= 0.
            || z < 0.
            || z > w
            || !half.is_finite()
            || half <= 0.
        {
            return;
        }
        let Some(bounds_px) = screen_box(&p.vp, p.at, half, size) else {
            return;
        };
        let [l, t, width, height] = bounds_px;
        let root_px = [(1. + x / w) * 0.5 * size[0], (1. - y / w) * 0.5 * size[1]];
        if bounds_px.into_iter().chain(root_px).all(f32::is_finite)
            && width > 0.
            && height > 0.
            && l < size[0]
            && t < size[1]
            && l + width > 0.
            && t + height > 0.
        {
            self.staged = Some(LocalBody {
                frame: p.frame,
                owner: p.owner,
                pixels: PeerOverheadPixels { root_px, bounds_px },
            });
        }
    }

    /// Consume on every outcome, after the host has resolved this frame's copy
    /// callback, scene result and terrain residency.
    pub(in crate::world_host) fn finish(&mut self, frame: u64, accepted_resident_copy: bool) -> Option<LocalBody> {
        self.placement = None;
        self.staged
            .take()
            .filter(|body| accepted_resident_copy && body.frame == frame)
    }
}
