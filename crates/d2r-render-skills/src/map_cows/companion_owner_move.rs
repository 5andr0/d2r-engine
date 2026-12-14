//! Owner move of the player's pets (CL1.skill-54 Teleport; companions owner). After a placed owner jump, the classic
//! server runs `PLAYERPETS_UpdatePetsForOwnerMove` with the owner's placed sub-tile. LEGACY code reconstruction,
//! D2MOO 2eef3a65 (public):
//! - `SUNIT_TeleportUnit` (D2Game SUnit.cpp 2356-2440): only a player unit, only after `COLLISION_GetFreeCoordinates`
//!   and `D2Common_10229` placed it, calls `PLAYERPETS_UpdatePetsForOwnerMove(pGame, pUnit, coords.nX, coords.nY)`
//!   with the placed coordinates. A refused jump (no room, no free cell, levels.txt) returns 0 before the call, so no
//!   pet moves.
//! - `PLAYERPETS_UpdatePetsForOwnerMove` (D2Game PLAYER/PlayerPets.cpp 810-876), per pet type 1.. in pettype.txt order:
//!   - `warp` (pettype flag bit 0): every pet not flagged dead goes through `PLAYERPETS_RelocatePet` to the owner's
//!     room and the same coordinates;
//!   - else `range` (bit 1): a live pet whose squared sub-tile distance to the owner (owner coordinates after the
//!     move) is above 1600 (40 sub-tiles) is removed with the kill flag (`PLAYERPETS_RemovePet(.., 1)`);
//!   - else every pet of the type is killed (`PLAYERPETS_KillPet`) and the list is emptied.
//! - The flag bits: D2Common DataTbls/DataTbls.cpp 476-479 `DATATBLS_LoadPetTypeTxt` (warp bit 0, range bit 1).
//! - `PLAYERPETS_RelocatePet` (PlayerPets.cpp 880-911): `D2Common_10229(path, pet, room, x, y)` places the pet on that
//!   sub-tile, no free-cell search (D2Common PathMisc.cpp 1331 / Step.cpp 771 relocation helper: collision mask moved,
//!   the position set to the sub-tile centre, `dwPathPoints = 0` drops the path), then
//!   `MONSTER_UpdateAiCallbackEvent` (Monster.cpp 388): the pending AI think is deleted and, for a pet in neutral
//!   mode, set again 2 game frames later. The facing and the mode are not changed.
//!
//! Viewer: the landing point is the owner's placed world point (teleport_rules `world_of_cell`, the centre of the
//! placed 2 HD sub-tile), unchanged; the pet's cached path is dropped; a neutral pet waits 2 frames at 25 Hz before
//! its next step. A walking pet keeps its mode until its next step (the classic walk end after the dropped path is
//! not sequenced). A revived pet (skill 95) is moved too, but its monster AI path and think are dropped only once
//! the monster AI hook `MonsterAi::relocated` is in (map_monster_ai owner); until then it keeps them.
//! Rooms, acts and client sync have no viewer counterpart. D2R parity is a HYPOTHESIS (classic
//! reconstruction on the installed D2R pettype.txt). `D2R_PET_OWNER_MOVE=0` keeps every pet where it stands.
use super::*;

/// The owner-move branch of one pet type (pettype.txt `warp` / `range`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OwnerMove {
    Warp,
    Range,
    Kill,
}

/// Squared sub-tile distance above which a `range` pet is removed (PlayerPets.cpp 851: `> 1600`).
pub(super) const RANGE_SQUARED_SUBTILES: i64 = 1600;
/// Game frames from a relocation to a neutral pet's next AI think (Monster.cpp 398: `dwGameFrame + 2`).
const NEUTRAL_THINK_FRAMES: f32 = 2.0;
const OFF_ENV: &str = "D2R_PET_OWNER_MOVE";

/// pettype.txt rows -> (row index, branch). Row 0 (`none`) is skipped like the classic loop from type 1.
pub(super) fn read_owner_moves(types: &Tsv) -> BTreeMap<String, (usize, OwnerMove)> {
    types
        .rows
        .iter()
        .enumerate()
        .skip(1)
        .map(|(row, r)| {
            let flag = |key: &str| matches!(types.get(r, key).trim(), "1");
            let rule = if flag("warp") {
                OwnerMove::Warp
            } else if flag("range") {
                OwnerMove::Range
            } else {
                OwnerMove::Kill
            };
            (types.get(r, "pet type").to_owned(), (row, rule))
        })
        .collect()
}

pub(super) fn on() -> bool {
    std::env::var(OFF_ENV).map_or(true, |v| v.trim() != "0")
}

/// Squared sub-tile distance of two HD world points (`PATH_ComputeSquaredDistance` on the unit sub-tiles).
pub(super) fn squared_subtiles(a: [f32; 3], b: [f32; 3]) -> i64 {
    let (ca, cb) = (nav::cell_of([a[0], a[2]]), nav::cell_of([b[0], b[2]]));
    let (dx, dy) = (i64::from(ca[0] - cb[0]), i64::from(ca[1] - cb[1]));
    dx * dx + dy * dy
}

impl Roster {
    /// The owner's placed jump to `to` (world point of the placed sub-tile): the classic owner-move rule over the live
    /// pets. Returns the console lines.
    pub fn owner_moved(&mut self, to: [f32; 3]) -> Vec<String> {
        let mut lines = Vec::new();
        if self.pets.is_empty() {
            return lines;
        }
        if !on() {
            lines.push(format!("906 companions owner move: off ({OFF_ENV}=0), {} pets stay", self.pets.len()));
            return lines;
        }
        if self.owner_moves.is_empty() {
            lines.push("906 companions owner move WITHHELD: pettype.txt not loaded, pets stay".into());
            return lines;
        }
        // Pet type order of the classic loop (pettype row), then the roster order within a type.
        let mut order: Vec<(usize, OwnerMove, u64)> = Vec::new();
        for p in &self.pets {
            match self.owner_moves.get(&p.spec.pet_type) {
                Some(&(row, rule)) => order.push((row, rule, p.id)),
                None => lines.push(format!(
                    "906 companions owner move: pet {} {} pettype {:?} not in pettype.txt, stays",
                    p.id | FRIENDLY_BIT, p.spec.monster, p.spec.pet_type
                )),
            }
        }
        order.sort_by_key(|&(row, _, _)| row);
        for (_, rule, id) in order {
            let Some(index) = self.pets.iter().position(|p| p.id == id) else { continue };
            let Some(u) = self.actors.unit(id) else { continue };
            let (live, from, mode) = (u.live(), u.pos, u.mode);
            let name = format!("pet {} {} pettype {}", id | FRIENDLY_BIT, self.pets[index].spec.monster, self.pets[index].spec.pet_type);
            match rule {
                OwnerMove::Warp if live => {
                    let p = &mut self.pets[index];
                    p.path.reset();
                    if mode == Mode::Neutral {
                        p.wait = NEUTRAL_THINK_FRAMES / 25.0;
                    }
                    if let Some(u) = self.actors.unit_mut(id) {
                        u.pos = to;
                    }
                    // A revived pet (skill 95) walks by the monster AI, which keeps its own path and think.
                    if let Some(book) = self.revives.as_mut() {
                        book.ai.relocated(&mut self.actors, id);
                    }
                    lines.push(format!(
                        "906 companions owner move: {name} warp [{:.1},{:.1}] -> [{:.1},{:.1}] (LEGACY PLAYERPETS_RelocatePet: the owner's placed sub-tile, no free-cell search; path dropped{})",
                        from[0], from[2], to[0], to[2],
                        if mode == Mode::Neutral { ", neutral: next think in 2 frames" } else { "" }
                    ));
                }
                OwnerMove::Range if live => {
                    let d2 = squared_subtiles(to, from);
                    if d2 > RANGE_SQUARED_SUBTILES {
                        self.retire(index, "Owner move range");
                        lines.push(format!("906 companions owner move: {name} range, {d2} > {RANGE_SQUARED_SUBTILES} squared sub-tiles: removed with the kill flag (LEGACY PLAYERPETS_RemovePet)"));
                    } else {
                        lines.push(format!("906 companions owner move: {name} range, {d2} <= {RANGE_SQUARED_SUBTILES} squared sub-tiles: stays"));
                    }
                }
                OwnerMove::Kill => {
                    self.retire(index, "Owner move");
                    lines.push(format!("906 companions owner move: {name} neither warp nor range: killed (LEGACY PLAYERPETS_KillPet)"));
                }
                // A dead pet is skipped by the warp and range branches (PETFLAG_DEAD).
                OwnerMove::Warp | OwnerMove::Range => {}
            }
        }
        lines
    }
}

/// The owner-move rule over the live roster.
pub fn owner_moved(to: [f32; 3]) {
    let lines = ROSTER.lock().unwrap_or_else(|e| e.into_inner()).owner_moved(to);
    for line in lines {
        println!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The installed D2R pettype.txt columns this file evaluates (header + rows as installed).
    const PETTYPE: &str = "pet type\tgroup\tpool\tbasemax\twarp\trange\tpartysend\tunsummon\n\
none\t\t\t\t\t\t\t\n\
single\t\t\t1\t1\t\t1\t\n\
golem\t\t\t0\t1\t\t1\t1\n\
skeletonmage\t\t\t0\t1\t\t1\t1\n\
dopplezon\t\t\t0\t\t\t\t1\n\
hydra\t\t\t0\t\t1\t\t\n";

    #[test]
    fn pettype_branches() {
        let moves = read_owner_moves(&Tsv::parse(PETTYPE.as_bytes()));
        assert!(!moves.contains_key("none"), "the classic loop starts at type 1");
        assert_eq!(moves["golem"], (2, OwnerMove::Warp));
        assert_eq!(moves["skeletonmage"].1, OwnerMove::Warp);
        assert_eq!(moves["dopplezon"].1, OwnerMove::Kill);
        assert_eq!(moves["hydra"], (5, OwnerMove::Range));
    }

    #[test]
    fn range_threshold_is_forty_subtiles() {
        let o = [1.0, 0.0, 1.0];
        // 2 HD per sub-tile: 40 sub-tiles straight = 1600 (stays), 41 = 1681 (removed).
        assert_eq!(squared_subtiles(o, [1.0 + 80.0, 0.0, 1.0]), 1600);
        assert_eq!(squared_subtiles(o, [1.0 + 82.0, 0.0, 1.0]), 1681);
        assert_eq!(squared_subtiles(o, [1.0 + 58.0, 0.0, 1.0 + 58.0]), 29 * 29 * 2);
    }
}
