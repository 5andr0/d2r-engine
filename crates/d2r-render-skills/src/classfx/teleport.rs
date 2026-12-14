//! Sorceress Teleport 54 in ordinary Play (CL1.skill-54). What already ran before this file and stays as it is: the
//! sorclight castapi caster-only port (`casteronly` `TELEPORT`: the approved castoverlay `teleport`
//! at the press, no unit) and the teleport_rules move (`d2r_game::teleport_rules` + map-viewer `teleport_rules.rs`):
//! the cast queues its target for the release on the cast clock; the viewer then applies the LEGACY
//! `SKILLS_SrvDo027_Teleport` rule (the target point, the caster level's levels.txt `Teleport` column: 0 refuses, 2
//! line test vs mask 0x0804) and `SUNIT_TeleportUnit` (no room or no free cell refuses; else
//! `COLLISION_GetFreeCoordinates` size 2, mask 0x1C09, rings 1..=49), moves `Play.player`, clears the walk, re-poses
//! the rig and the avatar, and sets the particle teleport byte. The run + cast exclusion (runcast `TELEPORT`)
//! stays. Missing before this file (the port queued the move at the press from idle and charged nothing), added here:
//!
//! - release and mana (LEGACY D2MOO 2eef3a65 Skills.cpp 2495-2616 `SKILLS_ExecuteSkill`: srvdofunc 27 runs at the do
//!   frame; no `srvstfunc` and no `usemanaondo`, so the cost is checked before the do function and consumed only when
//!   it returned 1): the cast waits for the Sorceress `SC` release point even from idle (`action_projectile_class`;
//!   the queued move then falls on that release tick), checks the installed cost there (mana 24, lvlmana -1, minmana
//!   1, manashift 8: (24 - (rank - 1)) << 8, 6144/256 = 24 mana at rank 1, 1280/256 = 5 at rank 20, never below 1).
//! - charge only for a placed jump (LEGACY SkillSor.cpp 897-917: SrvDo027 returns `SUNIT_TeleportUnit`'s result;
//!   SUnit.cpp 2356-2440: no room at the target or no free cell returns 0; a levels.txt `Teleport` 0 or a blocked
//!   value-2 line returns 0 before it): the paid release holds its cost ([`hold`]) and the viewer's jump spends it
//!   when the rule places the caster or drops it on a refusal ([`jump`]). With `D2R_TELEPORT_MOVE=0` no move is
//!   queued, so the release pays at once (HOST POLICY: the cast is overlay-only then).
//! - town admission (LEGACY Skills.cpp 2385-2410 `SKILLS_StartSkill` and 2510-2526 `SKILLS_ExecuteSkill`, as Chain
//!   Lightning 53): installed row 54 has `InTown` blank, so a press with the caster in town is refused before the clip
//!   (no clip, no overlay, no mana) and a release with the caster root in town queues no move and charges nothing.
//!   Viewer town test: the unit registry's town rectangles (the Blaze / Fire Wall / Chain Lightning rule).
//!
//! Gaps: `PLAYERPETS_UpdatePetsForOwnerMove` (SUnit.cpp 2423, after the move: `warp` pets follow, `range` pets die;
//! wiki "Player companions in ordinary play") has no viewer hook: its body (PlayerPets.cpp) is not in the local source
//! set, so the follower placement is UNRESOLVED and left to the companions owner (coord note). The 50-frame
//! `lastTeleport` coordinates (`EVENTTYPE_REMOVESKILLCOOLDOWN`) are client sync, not modelled. `interrupt` 1
//! UNSUPPORTED. A target unit's position (SrvDo027 prefers it over the click) is the cursor point (the cast carries no
//! unit). D2R native reading of the placed-jump charge: none yet, the rules are LEGACY on the installed D2R row.
//!
//! `D2R_TELEPORT_ACTION54=0` restores the press-time move without a charge.
use super::int;
use super::transformed_melee::ManaCost;
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Mutex, RwLock};

pub const ID: u32 = 54;
pub(crate) const OFF_ENV: &str = "D2R_TELEPORT_ACTION54";

struct Source {
    mana: ManaCost,
    /// skills.txt `InTown`: the skill may start and execute with the caster in town.
    in_town: bool,
}

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);
/// Paid releases waiting for their jump, oldest first (one per queued teleport_rules request).
static HELD: Mutex<VecDeque<i32>> = Mutex::new(VecDeque::new());

type Row = BTreeMap<String, String>;

/// Validate the installed Teleport row; `publish` makes the result the live source.
pub(super) fn install(skill: &Row, publish: bool) -> Result<(), String> {
    let source = read_source(skill);
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Teleport source lock poisoned")?;
        *live = None;
        return source.map(|source| *live = Some(source));
    }
    source.map(|_| ())
}

fn read_source(skill: &Row) -> Result<Source, String> {
    let text = |key: &str| skill.get(key).map(|value| value.trim().trim_matches('"').replace(' ', "")).unwrap_or_default();
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Teleport *Id".into());
    }
    for (key, value) in [("skill", "Teleport"), ("charclass", "sor"), ("anim", "SC"), ("srvdofunc", "27")] {
        if text(key) != value {
            return Err(format!("unsupported Teleport {key}"));
        }
    }
    // The do-frame charge follows from a row without a start function and without usemanaondo; no missile.
    for key in ["srvstfunc", "usemanaondo", "srvmissile", "srvmissilea"] {
        if !matches!(text(key).as_str(), "" | "0") {
            return Err(format!("Teleport {key} is not supported"));
        }
    }
    let in_town = match text("InTown").as_str() {
        "" | "0" => false,
        "1" => true,
        _ => return Err("Teleport InTown is not a flag".into()),
    };
    Ok(Source { mana: ManaCost::parse(skill)?, in_town })
}

pub(crate) fn installed() -> bool {
    SOURCE.read().is_ok_and(|source| source.is_some())
}

/// The release build and its payment are on (installed row, no off switch).
pub fn on() -> bool {
    installed() && std::env::var(OFF_ENV).map_or(true, |value| value.trim() != "0")
}

fn rank() -> i32 {
    crate::map_monsters::skill_level().0.max(1)
}

/// The installed cast charge in 1/256 mana at the active skill rank.
pub(crate) fn release_cost256() -> Result<i32, &'static str> {
    let source = SOURCE.read().map_err(|_| "Teleport source lock poisoned")?;
    Ok(source.as_ref().ok_or("Teleport source unavailable")?.mana.cost256(rank()))
}

/// The town admission of a caster at `caster` (LEGACY StartSkill / ExecuteSkill without InTown): Some(reason) =
/// refused. None when off, for a row with InTown, or outside town. Takes the unit registry lock.
fn town_refusal(caster: [f32; 3], instant: &str) -> Option<String> {
    if !on() || SOURCE.read().ok()?.as_ref()?.in_town || !super::blaze::caster_in_town(caster) {
        return None;
    }
    Some(format!("Teleport caster in town at the {instant} (LEGACY {} without InTown: no move, no charge)", if instant == "press" { "SKILLS_StartSkill" } else { "SKILLS_ExecuteSkill" }))
}

/// Some(reason) refuses a Teleport press with the caster in town
/// before the clip.
pub fn press_town(skill: u32, caster: [f32; 3]) -> Option<String> {
    (skill == ID).then(|| town_refusal(caster, "press")).flatten()
}

/// Some(reason) when the caster root of that tick stands in town; the spawn error queues no move and pays nothing.
pub(crate) fn release_town(caster: [f32; 3]) -> Option<String> {
    town_refusal(caster, "release")
}

/// Some(true) = the paid Teleport release holds its cost for the jump (the move request
/// was queued by the spawn); None = pay at once (another skill, off, or `D2R_TELEPORT_MOVE=0`: no jump will come).
pub(crate) fn hold(skill: u32, cost256: i32) -> Option<bool> {
    if skill != ID || !on() || !d2r_game::teleport_rules::enabled() {
        return None;
    }
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    if held.len() >= 64 {
        held.pop_front(); // the teleport_rules queue bound (AUTHORED)
    }
    held.push_back(cost256);
    Some(true)
}

/// The oldest held release cost is
/// spent when the jump placed the caster and dropped on a refusal (LEGACY: SrvDo027 returned 0, no charge). Returns
/// the console line (None = nothing held: off, or a request from the press-time path).
pub fn jump(placed: bool) -> Option<String> {
    let cost256 = HELD.lock().unwrap_or_else(|e| e.into_inner()).pop_front()?;
    if !placed {
        return Some(format!("906 classes Teleport: jump refused, held charge {cost256}/256 dropped (LEGACY SrvDo027 returned 0: no charge)"));
    }
    let line = match crate::map_player_hit::spend_player_mana(cost256) {
        Some((before, after, paid)) => format!(
            "906 classes Teleport: jump placed, charge {cost256}/256 {} (mana {}/256 -> {}/256; LEGACY ExecuteSkill: the do function returned 1)",
            if paid { "paid" } else { "NOT paid" }, before.current256, after.current256
        ),
        None => format!("906 classes Teleport: jump placed, charge {cost256}/256 not paid (no player mana pool)"),
    };
    Some(line)
}

/// The console receipt of the install line.
pub(crate) fn receipt() -> String {
    let Ok(source) = SOURCE.read() else { return "values WITHHELD (source lock poisoned)".into() };
    let Some(s) = source.as_ref() else { return "values WITHHELD (source unavailable)".into() };
    let rank = rank();
    format!(
        "rank {rank} (HOST POLICY D2R_SKILL_LEVEL): move queued at the cast release (LEGACY SrvDo027 at the do frame); mana {}/256 checked at the release and paid only when the jump places the caster (no room / no free cell / levels.txt refusal: no charge){}; {}; teleport target, levels.txt and free-cell rule unchanged; owner-move pet relocation UNRESOLVED (no viewer hook); interrupt UNSUPPORTED",
        s.mana.cost256(rank),
        if d2r_game::teleport_rules::enabled() { "" } else { " (D2R_TELEPORT_MOVE=0: no move, paid at the release)" },
        if s.in_town { "InTown: town casts admitted" } else { "no press and no move with the caster in town (InTown blank: StartSkill / ExecuteSkill)" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pairs: &[(&str, &str)]) -> Row {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// The installed Teleport columns (skills.txt row 54) the file evaluates.
    fn fixture() -> Row {
        row(&[
            ("skill", "Teleport"), ("*Id", "54"), ("charclass", "sor"), ("srvdofunc", "27"), ("castoverlay", "teleport"), ("anim", "SC"),
            ("warp", "1"), ("interrupt", "1"), ("ItemEffect", "1"), ("minmana", "1"), ("manashift", "8"), ("mana", "24"), ("lvlmana", "-1"),
        ])
    }

    #[test]
    fn rank_cost() {
        let s = read_source(&fixture()).unwrap();
        for (rank, mana) in [(1, 24), (2, 23), (10, 15), (20, 5), (24, 1), (30, 1)] {
            assert_eq!(s.mana.cost256(rank), mana * 256, "rank {rank}");
        }
        assert!(!s.in_town, "installed row 54 has InTown blank");
    }

    #[test]
    fn row_refusals() {
        let skill = fixture();
        for (key, value) in [
            ("srvdofunc", "26"), ("srvstfunc", "1"), ("usemanaondo", "1"), ("srvmissile", "x"), ("srvmissilea", "x"), ("anim", "SQ"),
            ("charclass", "nec"), ("*Id", "53"), ("InTown", "2"),
        ] {
            let mut bad = skill.clone();
            bad.insert(key.into(), value.into());
            assert!(read_source(&bad).is_err(), "{key} {value}");
        }
        let mut town = skill.clone();
        town.insert("InTown".into(), "1".into());
        assert!(read_source(&town).unwrap().in_town);
    }

    #[test]
    fn nothing_held_spends_nothing() {
        assert_eq!(hold(53, 256), None, "another skill pays at once");
        if !on() {
            assert_eq!(jump(true), None);
        }
    }

    /// The installed row: 24 mana at rank 1, 5 at rank 20, InTown blank.
    #[test]
    fn installed_teleport_row() {
        let game = d2r_assets::gamefiles::require();
        let excel = |name: &str| game.read(&format!("data/global/excel/{name}")).unwrap_or_else(|e| panic!("{name}: {}", e.0));
        let skills = excel("skills.txt");
        let skills = crate::map_particles::cast::tsv_rows(&skills);
        let skill = skills.iter().find(|r| int(r, "*Id") == Some(ID as i32)).expect("skills.txt row 54");
        let s = read_source(skill).unwrap();
        assert_eq!((s.mana.cost256(1), s.mana.cost256(20), s.in_town), (6144, 1280, false));
    }
}
