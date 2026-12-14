//! One fitted local body from the post-filter sample through the Standard colour command.
use std::sync::Arc;

use crate::frame_gpu::Pass;
use crate::world_frame::{LocalHero, OtherPlayer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scope {
    pub ordinal: u64,
    pub lease: (u64, u64),
    pub era: u64,
    pub output: [u32; 2],
    pub player: u32,
    pub assignment: u64,
}

/// Created from the synthetic append result and the slice returned by split.
/// The host supplies a confirmed human only when fallback, resident and form ownership are excluded.
pub struct Selection<'a> {
    row: &'a OtherPlayer,
    scope: Scope,
    hero: LocalHero,
}

impl<'a> Selection<'a> {
    pub fn select(
        scope: Scope,
        confirmed: Option<(u32, u64)>,
        unshaped_hero: Option<LocalHero>,
        appended: Option<u32>,
        post_filter: &'a [OtherPlayer],
    ) -> Option<Self> {
        let hero = unshaped_hero?;
        let row = post_filter.last()?;
        (scope.ordinal != 0
            && scope.era != 0
            && !scope.output.contains(&0)
            && confirmed == Some((scope.player, scope.assignment))
            && appended == Some(hero.player)
            && row.id == hero.player
            && row.id == scope.player
            && row.generation == 0
            && row.corpse_of.is_none()
            && row.class == hero.class
            && row.ground_hd == hero.ground_hd
            && hero.ground_hd.iter().all(|v| v.is_finite())
            && !post_filter[..post_filter.len() - 1]
                .iter()
                .any(|other| other.id == row.id))
        .then_some(Self { scope, row, hero })
    }

    pub(super) fn belongs_to(&self, players: &[OtherPlayer]) -> bool {
        players.last().is_some_and(|p| std::ptr::eq(p, self.row))
            && players.iter().filter(|p| p.id == self.row.id).count() == 1
    }

    pub(super) fn placed(
        &self,
        row: &OtherPlayer,
        at: [f32; 3],
        actual: [f32; 3],
        actor_owner: &mut Option<u64>,
    ) -> Option<Body> {
        if !std::ptr::eq(row, self.row) || !at.iter().all(|v| v.is_finite()) || actual != at {
            return None;
        }
        // A reused actor cannot inherit a different local assignment. Only natural actor replacement
        // clears its stamp. Sampling and drawing continue normally while the witness is withheld.
        (*actor_owner.get_or_insert(self.scope.assignment) == self.scope.assignment).then_some(
            Body {
                scope: self.scope,
                hero: self.hero,
                root: actual,
            },
        )
    }
}

/// A grounded body. Stage replaces the sampled root with the translation read from the body bank.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub scope: Scope,
    pub hero: LocalHero,
    pub root: [f32; 3],
}

impl Body {
    pub(super) fn bound(&self, id: u32, owner: Option<u64>) -> bool {
        id == self.scope.player && owner == Some(self.scope.assignment)
    }

    pub(super) fn staged(
        self,
        bank_root: Option<[f32; 3]>,
        at: [f32; 3],
        bound: bool,
    ) -> Option<Self> {
        let root = bank_root?;
        (bound && root == at && root == self.root).then_some(Self { root, ..self })
    }

    pub(super) fn recorded(
        self,
        pass: &ColourSegment,
        at: [f32; 3],
        bound: bool,
    ) -> Option<Recorded> {
        (bound && self.root == at && self.scope == pass.scope && pass.kind == Pass::Standard).then(
            || Recorded {
                body: self,
                pass: pass.clone(),
            },
        )
    }
}

/// Mint once for the actual open Standard colour encoder. The receiver carries this handle
/// with the outgoing encoder until its caller submission or an observed worker push.
#[derive(Clone, Debug)]
pub struct ColourSegment {
    scope: Scope,
    kind: Pass,
    identity: Arc<()>,
}

impl ColourSegment {
    pub fn new(scope: Scope, kind: Pass) -> Self {
        Self {
            scope,
            kind,
            identity: Arc::new(()),
        }
    }
}

pub struct Recorded {
    body: Body,
    pass: ColourSegment,
}

impl Recorded {
    /// The observed colour command remains inspectable while queue attribution is pending.
    pub(in crate::world_host) fn body_in_frame(&self, current: Scope) -> Option<Body> {
        (current == self.body.scope).then_some(self.body)
    }

    /// Join only with the receiver's attribution of this colour command to an actual queue submission.
    pub fn at_submission<Q>(
        self,
        current: Scope,
        submitted: Option<(&ColourSegment, Q)>,
    ) -> Option<(Body, Q)> {
        let (pass, index) = submitted?;
        let body = self.body_in_frame(current)?;
        (Arc::ptr_eq(&pass.identity, &self.pass.identity)
            && pass.scope == current
            && pass.kind == Pass::Standard)
            .then_some((body, index))
    }
}
