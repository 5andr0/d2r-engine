//! Amazon Critical Strike 9 on the ordinary Play bow hits (CL1.skill-9, classes).
//!
//! Installed row: a passive (`passive` 1, no cast function, no missile, no aura) whose `passivestat1` is
//! `passive_critical_strike` with `passivecalc1` `dm12` over Param1 5 / Param2 80; `passivestate` `criticalstrike`
//! only marks the stat list (states.txt nosend: nothing reaches the client, no overlay).
//!
//! SOURCE (classic reference D2MOO 2eef3a65):
//! - `dmXY` is D2Common #11033 (D2Skills.cpp 3346-3356): `parX + (parY - parX) x (110 x lvl / (lvl + 6)) / 100`,
//!   at most `parY`. Critical Strike: 16 % at rank 1, 68 % at rank 20, 80 % from rank 60 (the classic tooltip
//!   values). An unlearned passive gives no stat list, so rank 0 is 0 % (not dm12 at level 0).
//! - missiles: `MISSILE_CalculateDamageData` (D2Common Missile.cpp 634) calls `MISSILE_HasBonusStats` (Missile.cpp
//!   833-860) for a player owner with its weapon. It first rolls `SEED_RollRandomNumber % 100 >= critical strike`
//!   (a roll on every missile, even at 0 %), then deadly strike, then weapon mastery. A success sets damage flag 2,
//!   which becomes the missile stat `item_deadlystrike` 1 (Missile.cpp 1025). `MISSMODE_FillDamageParams`
//!   (MissMode.cpp 255-267) then doubles the physical roll after the damage percent and sets
//!   `DAMAGERESULTFLAG_CRITICALSTRIKE`. `MISSMODE_SrvDmg01_FireArrow_MagicArrow_ColdArrow` (MissMode.cpp 4418-4443)
//!   runs after that, so the dl12 conversion moves its share of the doubled physical.
//! - melee (for the coming Amazon melee rows, e.g. Jab 10; no Amazon melee hit exists in this build):
//!   `SUNITDMG_FillDamageValues` (SUnitDmg.cpp 323-355) applies the physical bonuses, then weapon mastery, then
//!   `passive_critical_strike > 0 && ITEMS_RollRandomNumber % 100 < it`, then deadly strike; any success doubles the
//!   physical and sets the flag.
//! - hit class: `SUNITDMG_GetHitClass` (SUnitDmg.cpp 2256-2306) takes the element layer first (cold, fire, lightning,
//!   poison with damage, from the rotating start); only with no element does the critical flag give 0x10 (magic is
//!   not in that table). Magic Arrow crits store `base | 0x10`; a Fire Arrow crit with fire damage keeps the fire
//!   layer. A class that already has a high nibble is kept.
//!
//! HOST (listed):
//! - the viewer arrow keeps no per-missile stat list, so the creation roll runs at the arrow's contact, from the
//!   arrow session seed before the to-hit roll (the classic order: creation, then `MISSMODE_SrvDmgHitHandler`).
//!   With no pierce in this build each arrow hits one unit, so one roll per missile as in the source.
//! - the seed roll is taken unsigned (`(u32)roll % 100`, as `SEED_RollPercentage`). D2MOO prints an cast at
//!   Missile.cpp 841; read signed, about half of all missiles would crit at 0 %, which classic play does not show.
//!   UNRESOLVED for D2R.
//! - deadly strike and weapon mastery: no item stats and no Amazon weapon mastery in this build (0, not rolled).
//! - rank: HOST POLICY one skill level for every skill (`D2R_SKILL_LEVEL`, default 20), as Warmth 37;
//!   `D2R_CRITICAL_STRIKE_RANK9=<0..60>` overrides it and `D2R_CRITICAL_STRIKE9=0` turns the passive off (no roll:
//!   the arrow seed stream is the one before this module).
//!
//! UNRESOLVED: the D2R client's critical hit cue (the viewer's impact sound chooses its class in the audio tables,
//! `d2r-audio` `element_hit_class`, which has no critical input); damage numbers are not drawn in this build.
use super::int;
use crate::map_units::{D2Seed, UnitId, UnitRegistry};
use d2r_game::missile_unit_hit::eval_skill_calc;
use std::collections::BTreeMap;
use std::sync::RwLock;

pub const ID: u32 = 9;
const NAME: &str = "Critical Strike";
const STAT: &str = "passive_critical_strike";
pub const OFF_ENV: &str = "D2R_CRITICAL_STRIKE9";
pub const RANK_ENV: &str = "D2R_CRITICAL_STRIKE_RANK9";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Source {
    calc: String,
    params: [i32; 8],
}

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);

/// Validate the installed Critical Strike row; `publish` makes it the live source.
pub(super) fn install(skill: &BTreeMap<String, String>, publish: bool) -> Result<(), String> {
    let source = read_source(skill);
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Critical Strike source lock poisoned")?;
        *live = None;
        return source.map(|source| *live = Some(source));
    }
    source.map(|_| ())
}

fn read_source(skill: &BTreeMap<String, String>) -> Result<Source, String> {
    let text = |key: &str| skill.get(key).map(|value| value.trim().trim_matches('"')).unwrap_or("");
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Critical Strike *Id".into());
    }
    for (key, value) in [("skill", NAME), ("charclass", "ama"), ("passive", "1"), ("passivestat1", STAT)] {
        if text(key) != value {
            return Err(format!("unsupported Critical Strike {key}"));
        }
    }
    // One passive stat, no weapon-type gate, no cast function and no missile: anything else is a different shape.
    if (2..=5).any(|n| !text(&format!("passivestat{n}")).is_empty())
        || ["passiveitype", "srvstfunc", "srvdofunc", "srvmissile", "aurastate"].into_iter().any(|key| !matches!(text(key), "" | "0"))
    {
        return Err("Critical Strike is no longer a single-stat passive".into());
    }
    let calc = text("passivecalc1").to_string();
    let params = std::array::from_fn(|i| int(skill, &format!("Param{}", i + 1)).unwrap_or(0));
    let source = Source { calc, params };
    for rank in [1, 20, 60] {
        let pct = chance_of(&source, rank)?;
        if !(0..=100).contains(&pct) {
            return Err(format!("Critical Strike chance {pct} % at rank {rank} is outside 0..100"));
        }
    }
    Ok(source)
}

/// D2Common #11033 (`dmXY`): `min + (max - min) x (110 x level / (level + 6)) / 100`, at most `max`.
pub(super) fn diminishing(level: i32, min: i32, max: i32) -> i32 {
    super::transformed_melee::diminishing_stat(level, [min, max])
}

fn chance_of(source: &Source, rank: i32) -> Result<i32, String> {
    if rank <= 0 {
        return Ok(0);
    }
    let digits = source.calc.strip_prefix("dm").filter(|d| d.len() == 2).map(|d| d.as_bytes());
    if let Some(&[x @ b'1'..=b'8', y @ b'1'..=b'8']) = digits {
        let par = |d: u8| source.params[usize::from(d - b'1')];
        return Ok(diminishing(rank, par(x), par(y)));
    }
    eval_skill_calc(&source.calc, &source.params, rank, &|_| None)
}

pub fn installed() -> bool {
    SOURCE.read().is_ok_and(|source| source.is_some())
}

/// The passive is on (installed row, no off switch).
pub fn on() -> bool {
    installed() && std::env::var(OFF_ENV).map_or(true, |value| value.trim() != "0")
}

/// The active Critical Strike rank and where it came from.
pub fn rank() -> (i32, &'static str) {
    if !on() {
        return (0, "off");
    }
    if let Some(rank) = std::env::var(RANK_ENV).ok().and_then(|value| value.trim().parse::<i32>().ok()) {
        return (rank.clamp(0, 60), RANK_ENV);
    }
    (crate::map_monsters::skill_level().0, "host skill level")
}

/// The installed `passive_critical_strike` percent at `rank` (0 when not installed or unlearned).
pub fn chance_pct(rank: i32) -> i32 {
    SOURCE.read().ok().and_then(|source| source.as_ref().and_then(|source| chance_of(source, rank).ok())).unwrap_or(0)
}

/// `MISSILE_HasBonusStats` with no deadly strike and no weapon mastery: one seed roll, a crit when
/// `roll % 100 < chance`.
pub(super) fn missile_roll(seed: &mut D2Seed, chance: i32) -> bool {
    ((seed.roll() as u32) % 100) < chance.max(0) as u32
}

/// The missile creation roll of an Amazon bow arrow at the active rank. False with no roll when the passive is off.
pub(super) fn arrow_roll(seed: &mut D2Seed) -> bool {
    on() && missile_roll(seed, chance_pct(rank().0))
}

/// `MISSMODE_FillDamageParams` physical with its damage percent (at least -90 %), doubled on a critical strike.
pub(super) fn physical256(roll256: i32, percent: i32, critical: bool) -> i32 {
    let physical = roll256.saturating_add((i64::from(percent.max(-90)) * i64::from(roll256) / 100) as i32);
    if critical { physical.saturating_mul(2) } else { physical }
}

/// `SUNITDMG_GetHitClass` with the critical flag: a resolved class with no element layer gets 0x10.
pub(super) fn hit_class(class: u8, critical: bool) -> u8 {
    if critical && class & 0xf0 == 0 { class | 0x10 } else { class }
}

/// After a landed critical arrow: the stored hit class of the unit takes the critical layer (the registry resolves
/// the base and element layer without the flag).
pub(super) fn mark_hit(registry: &mut UnitRegistry, unit: UnitId, critical: bool) {
    if !critical {
        return;
    }
    if let Some(target) = registry.unit_mut(unit) {
        target.last_hit_class = target.last_hit_class.map(|class| hit_class(class, true));
    }
}

/// The install print of the hub.
pub(super) fn receipt() -> String {
    let (rank, from) = rank();
    format!(
        "{STAT} {} % at rank {rank} ({from}) on Magic Arrow 6 / Fire Arrow 7 hits: one roll per arrow before its to-hit, physical doubled before the dl12 conversion, hit class 0x10 with no element ({RANK_ENV}=<0..60>; {OFF_ENV}=0 off)",
        chance_pct(rank)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Authored row in the installed column layout (no game data).
    fn row(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        let mut base: BTreeMap<String, String> = [
            ("*Id", "9"), ("skill", "Critical Strike"), ("charclass", "ama"), ("passive", "1"),
            ("passivestate", "criticalstrike"), ("passivestat1", STAT), ("passivecalc1", "dm12"), ("Param1", "5"),
            ("Param2", "80"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        for (k, v) in pairs {
            base.insert(k.to_string(), v.to_string());
        }
        base
    }

    #[test]
    fn dm12_chance_follows_the_classic_diminishing_formula() {
        let source = read_source(&row(&[])).unwrap();
        let chance = |rank| chance_of(&source, rank).unwrap();
        assert_eq!((chance(0), chance(1), chance(2), chance(10), chance(20)), (0, 16, 25, 56, 68));
        assert_eq!((chance(30), chance(60), chance(99)), (73, 80, 80), "capped at Param2");
        // D2Skills.cpp 3348 for every rank 1..60 (integer order: the 110 x lvl / (lvl + 6) quotient first).
        for rank in 1..=60 {
            assert_eq!(chance(rank), (5 + 75 * (110 * rank / (rank + 6)) / 100).min(80), "rank {rank}");
        }
    }

    #[test]
    fn other_row_shapes_are_refused() {
        for change in [("charclass", "sor"), ("passive", ""), ("passivestat1", "item_deadlystrike"), ("passivestat2", "tohit"),
            ("srvdofunc", "6"), ("srvmissile", "arrow"), ("passiveitype", "bow"), ("passivecalc1", "dm9"), ("Param2", "500")]
        {
            assert!(read_source(&row(&[change])).is_err(), "{change:?}");
        }
        assert!(read_source(&row(&[("passivecalc1", "par1")])).is_ok(), "other ported calcs still evaluate");
        assert!(read_source(&row(&[("passivecalc1", "ln12")])).is_err(), "ln12 over 5 / 80 passes 100 %");
    }

    #[test]
    fn missile_roll_takes_one_seed_roll_and_compares_its_percent() {
        let start = D2Seed { lo: 0x1234_5678, hi: 0x9abc_def0 };
        let mut probe = start;
        let pct = (probe.roll() as u32) % 100;
        for chance in [0, pct as i32, pct as i32 + 1, 100] {
            let mut seed = start;
            assert_eq!(missile_roll(&mut seed, chance), pct < chance as u32, "chance {chance}");
            assert_eq!(seed, probe, "one roll consumed, even at 0 %");
        }
        // Over many arrows the share follows the chance.
        let mut seed = D2Seed::for_unit(9, 0);
        let crits = (0..10_000).filter(|_| missile_roll(&mut seed, 68)).count();
        assert!((6_500..7_100).contains(&crits), "{crits} of 10000 at 68 %");
    }

    #[test]
    fn crit_doubles_the_physical_after_its_percent_and_before_the_conversion() {
        assert_eq!(physical256(1000, 0, false), 1000);
        assert_eq!(physical256(1000, 0, true), 2000);
        assert_eq!(physical256(1001, 50, true), (1001 + 500) * 2, "percent first, then x2");
        assert_eq!(physical256(1000, -200, true), 200, "the percent floor -90 % holds");
        // Without a crit: the classic `roll + percent x roll / 100` (the arrows' split before this module).
        for (roll, percent) in [(256, 0), (777, 35), (5000, -120), (1, 300), (9999, 15)] {
            assert_eq!(physical256(roll, percent, false), roll + percent.max(-90) * roll / 100, "{roll} {percent}");
        }
    }

    #[test]
    fn hit_class_takes_0x10_only_without_an_element_layer() {
        assert_eq!(hit_class(0x0d, true), 0x1d, "Magic Arrow: base 0 -> 0xD, magic has no layer");
        assert_eq!(hit_class(0x2d, true), 0x2d, "Fire Arrow with fire damage keeps the fire layer");
        assert_eq!(hit_class(0x0d, false), 0x0d);
        assert_eq!(hit_class(0x65, true), 0x65, "a fixed class with a high nibble is kept");
    }

    /// Installed row: the strict install check and the
    /// classic chance values, and states.txt `criticalstrike` stays a nosend state (nothing for the client to draw).
    #[test]
    fn installed_critical_strike_row_and_chances() {
        let files = d2r_assets::gamefiles::require();
        let skills = super::super::tsv_rows(&files.read("data/global/excel/skills.txt").unwrap());
        let row = skills.iter().find(|row| int(row, "*Id") == Some(ID as i32)).unwrap();
        install(row, false).unwrap();
        let source = read_source(row).unwrap();
        assert_eq!([0, 1, 20, 60].map(|rank| chance_of(&source, rank).unwrap()), [0, 16, 68, 80]);
        assert_eq!(row.get("passivestate").map(String::as_str), Some("criticalstrike"));
        let states = super::super::tsv_rows(&files.read("data/global/excel/states.txt").unwrap());
        let state = states.iter().find(|row| row.get("state").map(String::as_str) == Some("criticalstrike")).unwrap();
        assert_eq!(state.get("nosend").map(String::as_str), Some("1"));
    }
}
