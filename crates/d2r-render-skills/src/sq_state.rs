//! Which clip a server monster draws in the sequence mode
//! (SQ, monmode 14) and the cast mode (SC, monmode 7), chosen by the skill the server named in its `0x4C` / `0x4D`
//! mode message.
//!
//! Behaviour:
//! - D2R (HYPOTHESIS until a retail capture):
//!   - SQ requests only the state keyed (used skill, step 0) in the kind's installed state machine;
//!   - SC requests that state first and the mode-7 state after it;
//!   - a miss leaves the current state playing. There is no Cast / A2 / A1 chain and no NU fallback.
//! - Classic:
//!   - `0x4C` / `0x4D` set the current skill;
//!   - every other mode message clears it.
//!   The connected client forwards that skill as `WorldUnit::skill`.
//!
//! The port:
//! - [`resolve`] walks the unit's current mode entry, then the entries it held before (newest first).
//! - The first entry that names a drawable state is drawn, with its own clock (a held looped clip keeps wrapping;
//!   a held one-shot keeps its end).
//! - A unit with nothing drawable draws NU from its oldest known start. That is AUTHORED (the state machine's start
//!   state is assumed to be the neutral one): HYPOTHESIS.
//!
//! Each kind's skill-bound clips are read from its installed state machine when the kind loads:
//! - states with `skillIndex` >= 0 and `stepIndex` 0;
//! - the binding is chosen as stance first, then `hth`, then an unambiguous binding;
//! - the clip is that binding's archive key (`map_cows::npc_animation::skill_clips`).
//! The clips are registered here by monstats (`register_skill_clips`).
//!
//! Off switch: `D2R_MONSTER_SQ=0` draws the requested mode as before (the `drawn_mode` chain).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use crate::map_units::UnitMode;

/// How many earlier mode entries a unit keeps for a miss ([`resolve`]). AUTHORED bound: a miss needs only the
/// newest drawable one, and four covers a miss after a miss after a miss.
pub const HELD_MAX: usize = 4;

/// true unless `D2R_MONSTER_SQ=0`.
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_MONSTER_SQ").map_or(true, |v| v.trim() != "0"))
}

/// One requested mode of a server unit: the mode, the used skill of its `0x4C` / `0x4D` message (None for every
/// other mode message), and the host seconds when it began.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModeEntry {
    pub mode: UnitMode,
    pub skill: Option<u16>,
    pub since: f64,
}

/// What the unit draws: the mode whose clock law applies, the clock start and the skill-bound clip (None: the mode's
/// own clip through `map_cows::drawn_mode`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawn {
    pub mode: UnitMode,
    pub since: f64,
    pub clip: Option<&'static str>,
}

impl Drawn {
    /// The requested mode drawn as it is (no skill state).
    pub fn plain(e: ModeEntry) -> Self {
        Self { mode: e.mode, since: e.since, clip: None }
    }
}

/// The draw of one entry, or None when it requests a state the kind does not have (a miss).
fn entry_draw(e: ModeEntry, clip_of: &dyn Fn(u16) -> Option<&'static str>) -> Option<Drawn> {
    match e.mode {
        // SQ: the (skill, step 0) state only. No used skill requests mode 14's own token, which no installed state
        // carries: a miss.
        UnitMode::HirelingJab => e.skill.and_then(clip_of).map(|clip| Drawn { mode: e.mode, since: e.since, clip: Some(clip) }),
        // SC: the skill state first, else the mode-7 state (the kind's cast clip).
        UnitMode::Cast => Some(Drawn { mode: e.mode, since: e.since, clip: e.skill.and_then(clip_of) }),
        _ => Some(Drawn::plain(e)),
    }
}

/// Option A state selection (module notes): the current entry, else the newest held entry that draws, else NU.
/// `held` is oldest first. `clip_of(skill)` is the kind's clip bound to (skill, step 0), if it has one.
pub fn resolve(current: ModeEntry, held: &[ModeEntry], clip_of: impl Fn(u16) -> Option<&'static str>) -> Drawn {
    let clip_of: &dyn Fn(u16) -> Option<&'static str> = &clip_of;
    std::iter::once(current)
        .chain(held.iter().rev().copied())
        .find_map(|e| entry_draw(e, clip_of))
        .unwrap_or_else(|| Drawn { mode: UnitMode::Neutral, since: held.first().map_or(current.since, |e| e.since), clip: None })
}

/// Pushes `e` onto the held entries (oldest first), keeping the newest [`HELD_MAX`].
pub fn hold(held: &mut Vec<ModeEntry>, e: ModeEntry) {
    held.push(e);
    if held.len() > HELD_MAX {
        held.drain(..held.len() - HELD_MAX);
    }
}

/// A process-lifetime copy of a clip name (the renderer keys skinned poses by `&'static str`). Each distinct name
/// leaks once.
pub fn intern(s: &str) -> &'static str {
    static NAMES: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    let names = names.get_or_insert_with(HashSet::new);
    if let Some(&n) = names.get(s) {
        return n;
    }
    let n: &'static str = Box::leak(s.to_owned().into_boxed_str());
    names.insert(n);
    n
}

type SkillClips = Arc<[(u16, &'static str)]>;

static SKILL_CLIPS: Mutex<Option<HashMap<String, SkillClips>>> = Mutex::new(None);

/// Records the loaded skill-bound clips of kind `monstats` (every engine instance of the process loads the same
/// installed state machine, so the last load stands).
pub fn register_skill_clips(monstats: &str, clips: Vec<(u16, &'static str)>) {
    let mut map = SKILL_CLIPS.lock().unwrap_or_else(|e| e.into_inner());
    map.get_or_insert_with(HashMap::new).insert(monstats.to_owned(), clips.into());
}

/// The registered skill-bound clips of kind `monstats` (None: the kind has not loaded).
pub fn skill_clips(monstats: &str) -> Option<SkillClips> {
    SKILL_CLIPS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(monstats).cloned()
}

/// The clip of kind `clips` bound to (`skill`, step 0).
pub fn clip_for(clips: &[(u16, &'static str)], skill: u16) -> Option<&'static str> {
    clips.iter().find(|(s, _)| *s == skill).map(|(_, c)| *c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use UnitMode as M;

    fn e(mode: M, skill: Option<u16>, since: f64) -> ModeEntry {
        ModeEntry { mode, skill, since }
    }

    /// fallenshaman1: Resurrect (181) is bound to `attack2` in the installed state machine.
    fn shaman(skill: u16) -> Option<&'static str> {
        clip_for(&[(181, "attack2"), (160, "attack2")], skill)
    }

    #[test]
    fn sq_a_skill_hit_draws_the_bound_clip_from_the_cast_start() {
        let held = [e(M::Neutral, None, 1.0)];
        let d = resolve(e(M::HirelingJab, Some(181), 5.0), &held, shaman);
        assert_eq!(d, Drawn { mode: M::HirelingJab, since: 5.0, clip: Some("attack2") });
    }

    #[test]
    fn sq_a_miss_keeps_the_current_state_and_its_clock() {
        // sandmaggot1 MagottLay (163) has no (163, 0) state: the walk it held goes on from its own start.
        let held = [e(M::Neutral, None, 1.0), e(M::Walk, None, 3.0)];
        let d = resolve(e(M::HirelingJab, Some(163), 5.0), &held, |_| None);
        assert_eq!(d, Drawn { mode: M::Walk, since: 3.0, clip: None });
        // No used skill: the mode-14 token, no state: also a miss.
        assert_eq!(resolve(e(M::HirelingJab, None, 5.0), &held, shaman), Drawn { mode: M::Walk, since: 3.0, clip: None });
    }

    #[test]
    fn sq_a_miss_after_a_hit_keeps_the_hit_clip() {
        let held = [e(M::Neutral, None, 1.0), e(M::HirelingJab, Some(181), 4.0)];
        let d = resolve(e(M::HirelingJab, Some(999), 5.0), &held, shaman);
        assert_eq!(d, Drawn { mode: M::HirelingJab, since: 4.0, clip: Some("attack2") });
    }

    #[test]
    fn sq_nothing_drawable_draws_neutral_from_the_oldest_start() {
        let d = resolve(e(M::HirelingJab, Some(7), 5.0), &[], |_| None);
        assert_eq!(d, Drawn { mode: M::Neutral, since: 5.0, clip: None });
        let held = [e(M::HirelingJab, Some(8), 2.0)];
        assert_eq!(resolve(e(M::HirelingJab, Some(7), 5.0), &held, |_| None).since, 2.0);
    }

    #[test]
    fn sq_cast_takes_the_skill_state_first_then_its_own() {
        let bound = |s| clip_for(&[(327, "cast"), (157, "sequence")], s);
        assert_eq!(resolve(e(M::Cast, Some(157), 2.0), &[], bound).clip, Some("sequence"));
        assert_eq!(resolve(e(M::Cast, Some(1), 2.0), &[], bound), Drawn { mode: M::Cast, since: 2.0, clip: None });
        assert_eq!(resolve(e(M::Cast, None, 2.0), &[], bound).clip, None);
    }

    #[test]
    fn sq_other_modes_draw_as_requested() {
        for m in [M::Neutral, M::Walk, M::Attack1, M::Attack2, M::GetHit, M::Death, M::Dead, M::Run] {
            assert_eq!(resolve(e(m, Some(181), 2.0), &[], shaman), Drawn { mode: m, since: 2.0, clip: None });
        }
    }

    #[test]
    fn sq_a_new_cast_restarts_the_bound_clip() {
        // Two casts of the same skill: the second entry starts the clip again; the first is only held.
        let mut held = vec![e(M::Neutral, None, 1.0)];
        hold(&mut held, e(M::HirelingJab, Some(181), 4.0));
        assert_eq!(resolve(e(M::HirelingJab, Some(181), 6.5), &held, shaman).since, 6.5);
    }

    #[test]
    fn sq_held_entries_keep_the_newest() {
        let mut held = Vec::new();
        for i in 0..7 {
            hold(&mut held, e(M::Walk, None, f64::from(i)));
        }
        assert_eq!(held.len(), HELD_MAX);
        assert_eq!(held.first().unwrap().since, 3.0);
        assert_eq!(held.last().unwrap().since, 6.0);
    }

    #[test]
    fn sq_registry_and_interning() {
        let a = intern("jab_test");
        assert!(std::ptr::eq(a, intern("jab_test")));
        register_skill_clips("sq-test-kind", vec![(10, a)]);
        let clips = skill_clips("sq-test-kind").unwrap();
        assert_eq!(clip_for(&clips, 10), Some("jab_test"));
        assert_eq!(clip_for(&clips, 11), None);
        assert!(skill_clips("sq-unloaded-kind").is_none());
    }
}
