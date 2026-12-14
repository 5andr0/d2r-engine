//! Draw-only placement for the connected local body on Harrogath's verified platform.
//! Sampling, casting, and camera/pointer/entry policy keep their own inputs.
use super::super::platform_frame::{Generation, PlatformFrame};
use super::SORCERESS;
use crate::map_viewer::HeightField;
use crate::world_frame::{LocalHero, OtherPlayer};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) struct Draw {
    pub generation: Generation,
    pub extent: [u32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Path {
    Fitted,
    Fallback,
    Resident,
}

// These are the two immutable handles from the placed HarrogathPlatform::fields().
// An aggregate field is never an actor-root supplier.
struct Support<'a> {
    candidate: &'a PlatformFrame,
    unit: &'a Arc<HeightField>,
    world: &'a Arc<HeightField>,
}

impl Support<'_> {
    fn root(&self, draw: Draw, hero: LocalHero) -> Option<[f32; 3]> {
        let [x, z] = hero.ground_hd;
        let height = self.unit.sample(x, z)?;
        let point = self.candidate.point(draw.generation, hero.ground_hd)?;
        (height == point.world[1]
            && self.world.sample(point.world[0], point.world[2]) == Some(height))
        .then_some(point.world)
    }
}

/// A frozen pre-submit draw. Only the CPU fixture can currently construct one.
/// The host's completed PlatformFrame cannot be converted into a prediction.
pub(in super::super) struct PredictedDraw<'a> {
    draw: Draw,
    local: LocalHero,
    support: Support<'a>,
}

impl<'a> PredictedDraw<'a> {
    /// The caller supplies the appended local equipment row from the current draw plan.
    pub(in super::super) fn fitted(
        self,
        draw: Draw,
        peers: &[OtherPlayer],
        row: &OtherPlayer,
    ) -> Option<([f32; 3], Pending<'a>)> {
        if row.generation != 0
            || row.corpse_of.is_some()
            || peers.iter().any(|peer| peer.id == row.id)
        {
            return None;
        }
        let hero = LocalHero {
            player: row.id,
            class: row.class,
            ground_hd: row.ground_hd,
        };
        self.select(draw, hero, Path::Fitted)
    }

    /// The actual local sample chosen after equipment and shape selection.
    pub(in super::super) fn fallback(
        self,
        draw: Draw,
        sample: Option<LocalHero>,
    ) -> Option<([f32; 3], Pending<'a>)> {
        self.select(draw, sample?, Path::Fallback)
    }

    /// Called only for a resident local avatar. The world-effects-only tick has no body.
    pub(in super::super) fn resident(
        self,
        draw: Draw,
        hero: Option<LocalHero>,
        avatar_resident: bool,
    ) -> Option<([f32; 3], Pending<'a>)> {
        let hero = hero?;
        if !avatar_resident || hero.class != SORCERESS {
            return None;
        }
        self.select(draw, hero, Path::Resident)
    }

    fn select(
        self,
        draw: Draw,
        hero: LocalHero,
        path: Path,
    ) -> Option<([f32; 3], Pending<'a>)> {
        if self.draw != draw || draw.extent.contains(&0) || hero != self.local {
            return None;
        }
        let root = self.support.root(draw, hero)?;
        Some((
            root,
            Pending {
                predicted: self,
                path,
                root,
            },
        ))
    }
}

/// Returned alongside the root for a single body draw. Selection alone proves no presentation.
pub(in super::super) struct Pending<'a> {
    predicted: PredictedDraw<'a>,
    path: Path,
    root: [f32; 3],
}

pub(in super::super) struct BodyObservation {
    pub draw: Draw,
    pub path: Path,
    pub hero: LocalHero,
    pub world: [f32; 3],
}

pub(in super::super) struct CameraObservation {
    pub draw: Draw,
    pub logical_focus: [f32; 2],
    pub target: [f32; 3],
}

impl Pending<'_> {
    /// The owner must report the actual presented callback's ordinal/extent, logical focus and
    /// camera target, and the roots independently observed in the local body draws of that submit.
    /// This consumes the prediction and returns only a placement comparison.
    pub(in super::super) fn confirmed(
        self,
        presented: Draw,
        frame: Option<&PlatformFrame>,
        fields: Option<(Arc<HeightField>, Arc<HeightField>)>,
        camera: Option<CameraObservation>,
        bodies: &[BodyObservation],
    ) -> bool {
        let (Some(frame), Some((unit, world)), Some(camera), [body]) =
            (frame, fields, camera, bodies)
        else {
            return false;
        };
        let expected = self.predicted;
        presented == expected.draw
            && !std::ptr::eq(frame, expected.support.candidate)
            && camera.draw == presented
            && body.draw == presented
            && body.path == self.path
            && body.hero == expected.local
            && body.world == self.root
            && Arc::ptr_eq(&unit, expected.support.unit)
            && Arc::ptr_eq(&world, expected.support.world)
            && frame.agrees(
                presented.generation,
                body.hero.ground_hd,
                camera.logical_focus,
                camera.target,
                body.world,
            )
    }
}
