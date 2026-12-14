//! Sorceress Static Field 42 in ordinary Play (CL1.skill-42). The sorclight port keeps what it already does
//! from the installed tables (approved caster `light_cast_1`, the static145 target overlay only on hit units, every
//! live unit within the aura radius with line of sight at the release game frame, 25 % of the current life through
//! monster, the hp - 1 cap, the calc2 minimum, the negative-resist pre-compensation, immunity through the
//! monster resist step). This file adds the parts that follow the skill rank, the mana pool and the game:
//!
//! - release: the Sorceress cast action's release point (as Frozen Armor 40); the installed cost (mana 9, lvlmana 0,
//!   minmana 1, manashift 8: 2304/256 at every rank) is checked there and charged once after the cast is built; a
//!   release the pool cannot cover is refused and hits nothing. The original payment instant is not source-verified
//!   (viewer instant).
//! - rank: the host skill rank (`D2R_SKILL_LEVEL`, default 20, HOST POLICY). The radius is `aurarangecalc` ln12 =
//!   Param1 + (rank - 1) x Param2 sub-tiles (installed 5 + 1 per rank: 24 at rank 20; skilldesc shows it x 2/3
//!   yards). LEGACY: D2MOO 2eef3a65 SkillSor.cpp `SKILLS_SrvDo020_StaticField` evaluates `aurarangecalc` at the cast's
//!   skill level. D2R: the native caller reads `aurarangecalc`.
//! - difficulty floor: no hit at or under `StaticFieldMin` percent of max life (installed difficultylevels.txt
//!   Normal 0, Nightmare 33, Hell 50), selected by `D2R_STATIC_DIFFICULTY42` = normal | nightmare | hell. Unset, it
//!   keeps the sorclight Hell practice fallback (user order 2026-11-21 "like ingame hell"; the viewer has no game
//!   difficulty of its own): Hell, or Normal with that lane's off switch `D2R_STATIC_HELL=0`. The override is
//!   separate from the offline player count (`D2R_PLAYERS`, players `/players N`): it selects only the
//!   StaticFieldMin row, never the player count, and the player count (monster life and experience bonus) never
//!   selects the floor; monster rows stay Normal. LEGACY: D2MOO
//!   reads the row of the game difficulty and applies it only when `pGame->bExpansion`. D2R: the native caller reads
//!   DifficultyLevels row [+0x68] = `StaticFieldMin` of the difficulty, or 0 when byte 5 of the game-info value is 1
//!   (meaning UNRESOLVED). `D2R_STATIC_CLASSIC42=1` takes the floor-0 branch (a classic, non-expansion game); the
//!   default is an expansion game (HOST POLICY). There is no clamp to the floor after a hit (D2R native reading and
//!   LEGACY agree): from just above the floor one hit removes 25 % of the current life.
//!
//! Not modelled here: monster life and resists stay on the monster Normal rows (HOST POLICY) whatever floor is
//! selected; the damage step keeps the monster floor (Normal 0) because the floor gate already ran on the same
//! release frame's picks; aurafilter 0x100 (IGNINTOWN) UNRESOLVED; `interrupt` 1 UNSUPPORTED (no player get-hit
//! mode); the overlay on an immune target (resist >= 100, 0 damage) follows the hit pick: UNRESOLVED.
//!
//! `D2R_STATIC_FIELD42=0` restores the sorclight path unchanged (built at the press, no charge, level 1 radius,
//! the sorclight Hell floor).
use super::transformed_melee::ManaCost;
use super::{int, Read};
use std::collections::BTreeMap;
use std::sync::RwLock;

pub(crate) const ID: u32 = 42;
const NAME: &str = "Static Field";
pub(crate) const OFF_ENV: &str = "D2R_STATIC_FIELD42";
pub(crate) const DIFFICULTY_ENV: &str = "D2R_STATIC_DIFFICULTY42";
pub(crate) const CLASSIC_ENV: &str = "D2R_STATIC_CLASSIC42";
pub(crate) const DIFFICULTYLEVELS_TXT: &str = "data/global/excel/difficultylevels.txt";
const DIFFICULTIES: [&str; 3] = ["Normal", "Nightmare", "Hell"];
/// skills.txt 42 aurafilter: FINDPLAYER | FINDMONSTER | FINDISATT | IGNINTOWN | USELOS | FINDISSEL | IGNALLY.
const AURA_FILTER: i32 = 0x8783;

type Row = BTreeMap<String, String>;

/// The installed Static Field columns and the difficulty floors this file evaluates.
struct Source {
    mana: ManaCost,
    radius_base: i64,
    radius_per_rank: i64,
    pct: i32,
    min_par: i32,
    floors: [i32; 3],
}

impl Source {
    fn radius(&self, rank: i32) -> i64 {
        self.radius_base + (i64::from(rank.max(1)) - 1) * self.radius_per_rank
    }
}

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);

fn text<'a>(row: &'a Row, key: &str) -> &'a str {
    row.get(key).map(|value| value.trim().trim_matches('"')).unwrap_or("")
}

fn read_source(skill: &Row, difficulties: &[Row]) -> Result<Source, String> {
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Static Field *Id".into());
    }
    for (key, value) in [
        ("skill", NAME), ("charclass", "sor"), ("anim", "SC"), ("srvdofunc", "20"), ("aurarangecalc", "ln12"),
        ("calc1", "par4"), ("calc2", "par3"), ("EType", "ltng"),
    ] {
        if !text(skill, key).eq_ignore_ascii_case(value) {
            return Err(format!("unsupported Static Field {key}"));
        }
    }
    if int(skill, "aurafilter") != Some(AURA_FILTER) {
        return Err("unsupported Static Field aurafilter".into());
    }
    // The port has no channel, state or missile for this skill: refuse a row that adds one.
    for key in ["srvstfunc", "srvmissilea", "aurastate", "usemanaondo"] {
        if !text(skill, key).is_empty() {
            return Err(format!("Static Field {key} is not supported"));
        }
    }
    let param = |k: &str| int(skill, k).unwrap_or(0);
    let floor = |name: &str| {
        let row = difficulties.iter().find(|r| text(r, "Name").eq_ignore_ascii_case(name)).ok_or(format!("difficultylevels.txt has no row {name}"))?;
        let v = int(row, "StaticFieldMin").ok_or(format!("difficultylevels.txt {name}: no StaticFieldMin"))?;
        if (0..100).contains(&v) { Ok(v) } else { Err(format!("difficultylevels.txt {name}: StaticFieldMin {v} out of 0..99")) }
    };
    let source = Source {
        mana: ManaCost::parse(skill)?,
        radius_base: i64::from(param("Param1")),
        radius_per_rank: i64::from(param("Param2")),
        pct: param("Param4"),
        min_par: param("Param3"),
        floors: [floor(DIFFICULTIES[0])?, floor(DIFFICULTIES[1])?, floor(DIFFICULTIES[2])?],
    };
    if source.radius(1) <= 0 || source.radius_per_rank < 0 || !(1..=100).contains(&source.pct) {
        return Err("Static Field radius or percent out of range".into());
    }
    Ok(source)
}

/// Validate the installed rows; `publish` makes the result the live source.
pub(super) fn install(read: Read, skill: &Row, publish: bool) -> Result<(), String> {
    let difficulties = super::tsv_rows(&read(DIFFICULTYLEVELS_TXT)?);
    let source = read_source(skill, &difficulties);
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Static Field source lock poisoned")?;
        *live = None;
        return source.map(|source| *live = Some(source));
    }
    source.map(|_| ())
}

pub(crate) fn installed() -> bool {
    SOURCE.read().is_ok_and(|source| source.is_some())
}

/// The ordinary Play path is on (installed rows, no off switch).
pub(crate) fn on() -> bool {
    installed() && std::env::var(OFF_ENV).map_or(true, |value| value.trim() != "0")
}

/// The host skill rank (HOST POLICY `D2R_SKILL_LEVEL`, as Frozen Armor 40).
fn rank() -> i32 {
    crate::map_monsters::skill_level().0.max(1)
}

/// The difficulty row of `D2R_STATIC_DIFFICULTY42`. Unset: the sorclight Hell practice fallback (user order
/// 2026-11-21 "like ingame hell"), Normal when `hell_practice` is off (`D2R_STATIC_HELL=0`). An unknown value is
/// refused, not guessed. Not the offline player count (`D2R_PLAYERS`): that value is never read here.
fn difficulty_of(value: Option<&str>, hell_practice: bool) -> Result<usize, String> {
    let Some(v) = value.map(str::trim).filter(|v| !v.is_empty()) else { return Ok(if hell_practice { 2 } else { 0 }) };
    match v.to_ascii_lowercase().as_str() {
        "normal" | "0" => Ok(0),
        "nightmare" | "1" => Ok(1),
        "hell" | "2" => Ok(2),
        other => Err(format!("{DIFFICULTY_ENV}={other:?} is not normal / nightmare / hell")),
    }
}

fn difficulty() -> Result<usize, String> {
    difficulty_of(std::env::var(DIFFICULTY_ENV).ok().as_deref(), crate::map_particles::castapi::units::static_hell_on())
}

fn classic_game() -> bool {
    std::env::var(CLASSIC_ENV).is_ok_and(|v| v.trim() == "1")
}

/// The floor percent the callback receives: 0 in a classic game, else the selected row's `StaticFieldMin`.
fn floor_of(source: &Source, difficulty: usize, classic: bool) -> i32 {
    if classic { 0 } else { source.floors[difficulty.min(2)] }
}

/// The radius (sub-tiles) and the rank of this cast; None = the sorclight level 1 radius.
pub(crate) fn radius() -> Option<(i64, i32)> {
    if !on() {
        return None;
    }
    let source = SOURCE.read().ok()?;
    let rank = rank();
    source.as_ref().map(|s| (s.radius(rank), rank))
}

/// The floor percent of this cast and its row name; None = the sorclight floor. A bad
/// difficulty value falls back to the sorclight floor (printed once in the install line).
pub(crate) fn floor() -> Option<(i32, &'static str)> {
    if !on() {
        return None;
    }
    let difficulty = difficulty().ok()?;
    let source = SOURCE.read().ok()?;
    let classic = classic_game();
    source.as_ref().map(|s| (floor_of(s, difficulty, classic), if classic { "classic game (0)" } else { DIFFICULTIES[difficulty] }))
}

/// The installed cast charge in 1/256 mana at the active rank.
pub(crate) fn release_cost256() -> Result<i32, &'static str> {
    let source = SOURCE.read().map_err(|_| "Static Field source lock poisoned")?;
    source.as_ref().map(|s| s.mana.cost256(rank())).ok_or("Static Field cost unavailable")
}

/// The console receipt of the install line.
pub(crate) fn receipt() -> String {
    let difficulty = difficulty();
    let classic = classic_game();
    let Ok(source) = SOURCE.read() else { return "values WITHHELD (source lock poisoned)".into() };
    let Some(s) = source.as_ref() else { return "values WITHHELD (source unavailable)".into() };
    let rank = rank();
    let floor = match difficulty {
        Ok(_) if classic => format!("floor 0 ({CLASSIC_ENV}=1: classic game; D2R native byte 5 branch, meaning UNRESOLVED)"),
        Ok(d) => format!("floor {} % of max life ({} StaticFieldMin; {DIFFICULTY_ENV}=normal|nightmare|hell, unset = the sorclight Hell practice fallback, rows {:?}; separate from the offline player count {} = {} (monster rows stay Normal); expansion game HOST POLICY, {CLASSIC_ENV}=1 floor 0)", floor_of(s, d, false), DIFFICULTIES[d], s.floors, crate::map_units::PLAYERS_ENV, crate::map_units::players_from_env()),
        Err(e) => format!("floor WITHHELD ({e}): the sorclight floor"),
    };
    format!(
        "rank {rank} (HOST POLICY D2R_SKILL_LEVEL): mana {}/256, radius {} sub-tiles (aurarangecalc ln12 = {} + (rank - 1) x {}), {floor}; damage {} % of current life, minimum par3 = {}, hp - 1 cap, negative resist pre-compensated, resist >= 100 = 0 (monster); interrupt 1 UNSUPPORTED (no player get-hit mode); aurafilter 0x100 town rule UNRESOLVED",
        s.mana.cost256(rank), s.radius(rank), s.radius_base, s.radius_per_rank, s.pct, s.min_par
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_particles::cast::tsv_rows;

    fn row(pairs: &[(&str, &str)]) -> Row {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// The installed Static Field columns (skills.txt row 42) and difficultylevels.txt floors as the unit tests use them.
    fn fixture() -> (Row, Vec<Row>) {
        let skill = row(&[
            ("skill", "Static Field"), ("*Id", "42"), ("charclass", "sor"), ("srvdofunc", "20"), ("aurafilter", "34691"),
            ("aurarangecalc", "ln12"), ("Param1", "5"), ("Param2", "1"), ("Param3", "0"), ("Param4", "25"), ("calc1", "par4"),
            ("calc2", "par3"), ("EType", "ltng"), ("HitShift", "8"), ("mana", "9"), ("manashift", "8"), ("lvlmana", "0"),
            ("minmana", "1"), ("anim", "SC"), ("interrupt", "1"),
        ]);
        let difficulties = vec![
            row(&[("Name", "Normal"), ("StaticFieldMin", "0")]),
            row(&[("Name", "Nightmare"), ("StaticFieldMin", "33")]),
            row(&[("Name", "Hell"), ("StaticFieldMin", "50")]),
        ];
        (skill, difficulties)
    }

    /// Rank ladder of radius and cost, the difficulty floors and the classic branch, with negative row controls.
    #[test]
    fn rank_floor_and_row_controls() {
        let (skill, difficulties) = fixture();
        let s = read_source(&skill, &difficulties).unwrap();
        for (rank, radius) in [(0, 5), (1, 5), (2, 6), (20, 24), (99, 103)] {
            assert_eq!(s.radius(rank), radius, "rank {rank}");
            assert_eq!(s.mana.cost256(rank.max(1)), 9 * 256, "rank {rank}");
        }
        assert_eq!((s.pct, s.min_par, s.floors), (25, 0, [0, 33, 50]));
        assert_eq!([floor_of(&s, 0, false), floor_of(&s, 1, false), floor_of(&s, 2, false)], [0, 33, 50]);
        assert_eq!(floor_of(&s, 2, true), 0, "classic game: no floor");
        for (key, value) in [("srvdofunc", "19"), ("aurarangecalc", "par1"), ("calc1", "ln12"), ("EType", "fire"), ("aurafilter", "34690"), ("aurastate", "x"), ("*Id", "43")] {
            let mut bad = skill.clone();
            bad.insert(key.into(), value.into());
            assert!(read_source(&bad, &difficulties).is_err(), "{key} {value}");
        }
        assert!(read_source(&skill, &difficulties[..2]).is_err(), "no Hell row");
        let mut over = difficulties.clone();
        over[2].insert("StaticFieldMin".into(), "100".into());
        assert!(read_source(&skill, &over).is_err(), "floor 100 refused");
    }

    #[test]
    fn difficulty_values() {
        // Unset: the sorclight Hell practice fallback, Normal with D2R_STATIC_HELL=0.
        assert_eq!(difficulty_of(None, true), Ok(2));
        assert_eq!(difficulty_of(Some(" "), true), Ok(2));
        assert_eq!(difficulty_of(None, false), Ok(0));
        // An explicit row wins over the fallback either way.
        assert_eq!(difficulty_of(Some("Normal"), true), Ok(0));
        assert_eq!(difficulty_of(Some("nightmare"), false), Ok(1));
        assert_eq!(difficulty_of(Some("HELL"), false), Ok(2));
        assert_eq!(difficulty_of(Some("1"), true), Ok(1));
        assert!(difficulty_of(Some("torment"), true).is_err());
        // A player count is not a difficulty: "8" (a D2R_PLAYERS value) is refused here.
        assert!(difficulty_of(Some("8"), true).is_err());
    }

    /// The installed rows: radius 24 at rank 20, 9 mana, floors 0 / 33 / 50.
    #[test]
    fn installed_static_field_rows() {
        let game = d2r_assets::gamefiles::require();
        let excel = |name: &str| game.read(&format!("data/global/excel/{name}")).unwrap_or_else(|e| panic!("{name}: {}", e.0));
        let (skills, levels) = (excel("skills.txt"), excel("difficultylevels.txt"));
        let skills = tsv_rows(&skills);
        let skill = skills.iter().find(|r| int(r, "*Id") == Some(ID as i32)).expect("skills.txt row 42");
        let s = read_source(skill, &tsv_rows(&levels)).unwrap();
        assert_eq!((s.radius(20), s.mana.cost256(20), s.pct, s.min_par, s.floors), (24, 2304, 25, 0, [0, 33, 50]));
    }
}
