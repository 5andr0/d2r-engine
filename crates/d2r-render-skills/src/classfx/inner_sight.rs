//! Amazon Inner Sight 8 on the ordinary cast path (CL1.skill-8, classes).
//!
//! Before this module the skill ran only through the generic target-state plan (`target_state.rs`): at the press,
//! the installed `innersight` overlay was drawn on every hostile within the level-1 radius for the level-1 length
//! (`auralencalc` ln34 at level 1 = 200 frames, at every rank), nothing was charged, and no target stat changed, so
//! every player and companion to-hit (`battle_cry_defense`) ignored the defence reduction. The installed rows
//! and the classic source give the remaining behaviour:
//!
//! - release and charge: `anim` SC with `srvdofunc` 6 (`SKILLS_SrvDo006_InnerSight_SlowMissiles`, SkillAma.cpp
//!   393-412) and no `srvstfunc`: the effect is the do function at the cast clip's release point (`rightskill` 1, the
//!   SC action as the other release-action casts), and the rank mana `(mana + (rank - 1) x lvlmana) << manashift`
//!   (10, 0, 7; minmana 1: 5 mana at every rank) is checked and paid once there.
//! - SrvDo006: duration = `auralencalc` ln34 (Param3 200 + Param4 100 per rank, 25 Hz frames), value = `aurastatcalc1`
//!   `-edmn` on `aurastat1` armorclass, range = `aurarangecalc` ln56 (Param5 27 + Param6 0 per rank, subtiles), all at
//!   the cast rank. `edmn` = `SKILLS_GetMinElemDamage >> 8`: (EMin 40 + the EMinLev 25/45/60/80/100 steps) <<
//!   HitShift 8 >> 8 (the Thorns `flat256` reading): 40 at rank 1, 65 at rank 2, 215 at rank 8, 260 at rank 9.
//! - targets (`SKILLS_IterateAuraTargets`, Skills.cpp 652-720, `bCheckMonAuraFlag` 1): units in the adjacent rooms
//!   with `range^2 >= squared distance` between the caster and the unit position (no unit size term), the aura
//!   filter, and no monstats `noAura` row. The registry holds the hostile monsters only (the filter's other unit
//!   types have no equivalent here).
//! - `SKILLS_ApplyStateEffect` (Skills.cpp 1287): a monster target needs monstats `npc` 0 and monstats2 `isAtt`. The
//!   states.txt `innersight` row has no `curse` flag, so the stat goes to the state's own stat list (not the shared
//!   curse list: it stacks with Battle Cry and the necromancer curses, no curse resistance); same state + same skill:
//!   equal rank refreshes the expire, a lower rank is refused, a higher rank replaces. The stat list value is
//!   `armorclass = -edmn`.
//! - defence (`UNITS_GetDefense`, Units.cpp 2444): `armorclass` sums every stat list (base + Inner Sight) before the
//!   `armorclass_percent` change, so the registry applies Inner Sight first and the Battle Cry percent after
//!   (map_units HOOK, patch).
//! - overlay: the `innersight` overlay (states.txt `overlay1`) on each unit that took the state, for the rank length.
//!
//! UNRESOLVED (listed, not ported): `LineOfSight` 4 and the room adjacency test (the registry has no room graph;
//! the whole radius counts); a refresh draws a second overlay over the running one until the older one ends (the
//! follow overlays have no handle to extend); item-charge casts of skill 8 (no charged-skill source in this build);
//! player and companion targets (not in the registry). `D2R_INNER_SIGHT8=0` turns the release action, charge, rank
//! values and the defence reduction off (the generic level-1 overlay at the press, as before).
use super::target_state::TargetStatePlan;
use super::{cast_mana_cost256, int, sweep_on, tsv_rows, Read};
use crate::map_particles::castapi::state::STATES_TXT;
use crate::map_particles::castapi::{CastInput, EffectUnit};
use crate::map_units::{level_bonus, with_units, InnerSight, Unit, UnitRegistry, HD_PER_SUBTILE};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, RwLock};

pub const ID: u32 = 8;
pub(crate) const NAME: &str = "Inner Sight";
pub(crate) const STATE: &str = "innersight";
pub(crate) const OFF_ENV: &str = "D2R_INNER_SIGHT8";
const MONSTATS_TXT: &str = "data/global/excel/monstats.txt";
const MONSTATS2_TXT: &str = "data/global/excel/monstats2.txt";
type Row = BTreeMap<String, String>;

/// The installed Inner Sight values.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Source {
    emin: i32,
    emin_lev: [i32; 5],
    hit_shift: u32,
    /// ln34: Param3, Param4.
    duration: [i32; 2],
    /// ln56: Param5, Param6.
    radius: [i32; 2],
    /// The mana columns for `cast_mana_cost256`.
    mana: Row,
    /// monstats `Id`s with `npc` 0, `noAura` 0 and a monstats2 `isAtt` row.
    eligible: BTreeSet<String>,
}

impl Source {
    /// `armorclass` change at `rank`: `-edmn`.
    pub(crate) fn armorclass(&self, rank: i32) -> i32 {
        if rank <= 0 {
            return 0;
        }
        -(((self.emin + level_bonus(rank, self.emin_lev)) << self.hit_shift) >> 8)
    }

    /// ln34 in 25 Hz frames.
    pub(crate) fn frames(&self, rank: i32) -> i32 {
        self.duration[0] + (rank - 1) * self.duration[1]
    }

    /// ln56 in subtiles.
    pub(crate) fn radius(&self, rank: i32) -> i32 {
        self.radius[0] + (rank - 1) * self.radius[1]
    }

    pub(crate) fn cost256(&self, rank: i32) -> Result<i32, String> {
        cast_mana_cost256(&self.mana, rank)
    }

    /// `SKILLS_SrvDo006` on the registry: every eligible hostile whose position lies within the rank radius of
    /// `center` takes the state (`SKILLS_ApplyStateEffect` rules in `apply_inner_sight`). Returns the units that
    /// took it, with true for a new or replaced state and false for a refresh.
    pub(crate) fn apply(&self, registry: &mut UnitRegistry, center: [f32; 3], rank: i32) -> Vec<(Unit, bool)> {
        let (radius, frames) = (self.radius(rank), self.frames(rank));
        if rank <= 0 || radius <= 0 || frames <= 0 {
            return Vec::new();
        }
        let range = radius as f32 * HD_PER_SUBTILE;
        let state = InnerSight { rank, expire: registry.frame + frames as u64, armorclass: self.armorclass(rank) };
        let mut out = Vec::new();
        for unit in registry.units_in_radius(center, range) {
            let distance = (unit.pos[0] - center[0]).hypot(unit.pos[2] - center[2]);
            if distance > range || !self.eligible.contains(&unit.monstats) {
                continue;
            }
            if let Some(fresh) = registry.apply_inner_sight(unit.id, state) {
                out.push((unit, fresh));
            }
        }
        out
    }
}

static SOURCE: RwLock<Option<Arc<Source>>> = RwLock::new(None);

fn text<'a>(row: &'a Row, key: &str) -> &'a str {
    row.get(key).map(|value| value.trim().trim_matches('"')).unwrap_or("")
}

/// Validate the installed Inner Sight rows; `publish` makes the result the live source.
pub(super) fn install(read: Read, skill: &Row, publish: bool) -> Result<(), String> {
    let source = read_source(read, skill);
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Inner Sight source lock poisoned")?;
        *live = None;
        return source.map(|source| *live = Some(Arc::new(source)));
    }
    source.map(|_| ())
}

fn read_source(read: Read, skill: &Row) -> Result<Source, String> {
    let states = tsv_rows(&read(STATES_TXT)?);
    check_state(&states)?;
    let monstats = tsv_rows(&read(MONSTATS_TXT)?);
    let monstats2 = tsv_rows(&read(MONSTATS2_TXT)?);
    parse_skill(skill, eligible(&monstats, &monstats2)?)
}

/// states.txt `innersight`: no curse flag (own stat list), stat armorclass.
fn check_state(states: &[Row]) -> Result<(), String> {
    let row = states.iter().find(|r| text(r, "state") == STATE).ok_or("states.txt has no innersight")?;
    if !matches!(text(row, "curse"), "" | "0") || text(row, "stat") != "armorclass" {
        return Err("states.txt innersight is no longer a non-curse armorclass state".into());
    }
    Ok(())
}

/// `SKILLS_ApplyStateEffect` + `SKILLS_IterateAuraTargets` monster checks: `npc` 0, `noAura` 0, monstats2 `isAtt`.
fn eligible(monstats: &[Row], monstats2: &[Row]) -> Result<BTreeSet<String>, String> {
    let blank = |row: &Row, key: &str| matches!(text(row, key), "" | "0");
    let attackable: BTreeSet<&str> = monstats2.iter().filter(|r| text(r, "isAtt") == "1").map(|r| text(r, "Id")).collect();
    let out: BTreeSet<String> = monstats
        .iter()
        .filter(|r| blank(r, "npc") && blank(r, "noAura") && attackable.contains(text(r, "MonStatsEx")))
        .map(|r| text(r, "Id").to_owned())
        .collect();
    if out.is_empty() {
        return Err("no monstats row can take the state".into());
    }
    Ok(out)
}

fn parse_skill(skill: &Row, eligible: BTreeSet<String>) -> Result<Source, String> {
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Inner Sight *Id".into());
    }
    for (key, value) in [
        ("skill", NAME),
        ("charclass", "ama"),
        ("anim", "SC"),
        ("srvdofunc", "6"),
        ("aurafilter", "34179"),
        ("auratargetstate", STATE),
        ("auralencalc", "ln34"),
        ("aurarangecalc", "ln56"),
        ("aurastat1", "armorclass"),
        ("aurastatcalc1", "-edmn"),
    ] {
        if text(skill, key) != value {
            return Err(format!("unsupported Inner Sight {key}"));
        }
    }
    let set = |key: &str| !matches!(text(skill, key), "" | "0");
    if ["srvstfunc", "aurastat2", "EDmgSymPerCalc"].into_iter().any(set) {
        return Err("Inner Sight has a start function, a second stat or a synergy the port does not run".into());
    }
    let number = |key: &str| int(skill, key).ok_or_else(|| format!("Inner Sight {key} missing"));
    let param = |key: &str| int(skill, key).unwrap_or(0);
    let mut emin_lev = [0; 5];
    for (i, step) in emin_lev.iter_mut().enumerate() {
        *step = number(&format!("EMinLev{}", i + 1))?;
    }
    let hit_shift = number("HitShift")?;
    if !(0..=8).contains(&hit_shift) {
        return Err("Inner Sight HitShift out of range".into());
    }
    let mana = ["mana", "lvlmana", "minmana", "manashift"].into_iter().map(|key| (key.to_owned(), text(skill, key).to_owned())).collect();
    let source = Source {
        emin: number("EMin")?,
        emin_lev,
        hit_shift: hit_shift as u32,
        duration: [param("Param3"), param("Param4")],
        radius: [param("Param5"), param("Param6")],
        mana,
        eligible,
    };
    source.cost256(1)?;
    if source.frames(1) <= 0 || source.radius(1) <= 0 {
        return Err("Inner Sight length or radius is nonpositive".into());
    }
    Ok(source)
}

pub(crate) fn installed() -> bool {
    SOURCE.read().is_ok_and(|source| source.is_some())
}

/// The release action, charge, rank values and defence reduction are on (installed rows; `D2R_INNER_SIGHT8=0` off).
pub fn on() -> bool {
    installed() && std::env::var(OFF_ENV).map_or(true, |value| value.trim() != "0")
}

fn source() -> Option<Arc<Source>> {
    SOURCE.read().ok()?.clone()
}

fn cast_rank() -> Option<i32> {
    with_units(|reg| reg.damage_tables().map(|tables| tables.level))
        .filter(|&rank| rank > 0)
        // Connected d2r-client has no offline damage tables; use the confirmed skill rank (else 1) so
        // Inner Sight's caster overlay (`cast_innersight`) still plays cleanly when cast.
        .or_else(|| super::war_cry_presentation::local_level(ID).map(i32::from).filter(|&rank| rank > 0))
        .or_else(|| crate::map_player_hit::server_owned_resources().then_some(1))
}

/// The installed cast charge in 1/256 mana at the active skill rank.
pub(crate) fn release_cost256() -> Result<i32, &'static str> {
    let source = source().ok_or("Inner Sight source unavailable")?;
    source.cost256(cast_rank().ok_or("Inner Sight cast rank unavailable")?).map_err(|_| "Inner Sight mana columns unsupported")
}

/// The release build. The state goes on the registry units
/// within the rank radius of the caster, the overlay on each unit that took it for the rank length.
pub(super) fn units(plan: &TargetStatePlan, cast: &CastInput) -> Result<Vec<EffectUnit>, String> {
    let source = source().ok_or("Inner Sight source unavailable")?;
    let rank = cast_rank().ok_or("Inner Sight cast rank unavailable")?;
    let applied = with_units(|registry| source.apply(registry, cast.origin, rank));
    let frames = source.frames(rank);
    if sweep_on() {
        println!("906 classes Inner Sight applied {}", serde_json::json!({
            "rank": rank, "frames": frames, "radius_subtiles": source.radius(rank), "armorclass": source.armorclass(rank),
            "units": applied.iter().map(|(unit, fresh)| serde_json::json!({"unit": unit.id, "fresh": fresh})).collect::<Vec<_>>(),
        }));
    }
    let radius_hd = source.radius(rank) as f32 * HD_PER_SUBTILE;
    Ok(plan.units_on(cast, applied.into_iter().map(|(unit, _)| unit).collect(), frames, radius_hd))
}

/// One install line for the class plan print.
pub(super) fn receipt() -> String {
    source().map_or_else(
        || "source unavailable".into(),
        |s| format!("rank 1: armorclass {} for {} frames within {} subtiles, {} mana256; {} monstats rows can take it", s.armorclass(1), s.frames(1), s.radius(1), s.cost256(1).unwrap_or(-1), s.eligible.len()),
    )
}

#[cfg(test)]
mod tests {
    //! Hand-built rows with the installed Inner Sight values (no game file).
    use super::*;
    use crate::map_units::{MonsterCurse, MonsterCurseKind, UnitKind};

    fn row(entries: &[(&str, &str)]) -> Row {
        entries.iter().map(|&(k, v)| (k.to_owned(), v.to_owned())).collect()
    }

    fn skill() -> Row {
        row(&[
            ("*Id", "8"), ("skill", "Inner Sight"), ("charclass", "ama"), ("anim", "SC"), ("srvdofunc", "6"), ("aurafilter", "34179"),
            ("auratargetstate", "innersight"), ("auralencalc", "ln34"), ("aurarangecalc", "ln56"), ("aurastat1", "armorclass"),
            ("aurastatcalc1", "-edmn"), ("mana", "10"), ("manashift", "7"), ("minmana", "1"), ("Param1", "40"), ("Param2", "25"),
            ("Param3", "200"), ("Param4", "100"), ("Param5", "27"), ("HitShift", "8"), ("EMin", "40"), ("EMinLev1", "25"),
            ("EMinLev2", "45"), ("EMinLev3", "60"), ("EMinLev4", "80"), ("EMinLev5", "100"),
        ])
    }

    fn source() -> Source {
        let monstats = [
            row(&[("Id", "hellbovine"), ("MonStatsEx", "hellbovine")]),
            row(&[("Id", "cain1"), ("MonStatsEx", "cain1"), ("npc", "1")]),
            row(&[("Id", "bonewall"), ("MonStatsEx", "bonewall"), ("noAura", "1")]),
            row(&[("Id", "barricade"), ("MonStatsEx", "barricade")]),
        ];
        let monstats2 = [
            row(&[("Id", "hellbovine"), ("isAtt", "1")]),
            row(&[("Id", "cain1"), ("isAtt", "1")]),
            row(&[("Id", "bonewall"), ("isAtt", "1")]),
            row(&[("Id", "barricade")]),
        ];
        parse_skill(&skill(), eligible(&monstats, &monstats2).unwrap()).unwrap()
    }

    #[test]
    fn rank_values_follow_the_installed_formulas() {
        let s = source();
        assert_eq!(s.eligible.iter().map(String::as_str).collect::<Vec<_>>(), ["hellbovine"]);
        assert_eq!([1, 2, 8, 9, 20].map(|rank| s.armorclass(rank)), [-40, -65, -215, -260, -815]);
        assert_eq!([1, 3, 20].map(|rank| s.frames(rank)), [200, 400, 2100]);
        assert_eq!([1, 20].map(|rank| s.radius(rank)), [27, 27]);
        assert_eq!([1, 20].map(|rank| s.cost256(rank).unwrap()), [1280, 1280]);
        let curse = [row(&[("state", "innersight"), ("curse", "1"), ("stat", "armorclass")])];
        assert!(check_state(&curse).is_err());
        assert!(check_state(&[row(&[("state", "innersight"), ("stat", "armorclass"), ("overlay1", "innersight")])]).is_ok());
        let mut other = skill();
        other.insert("aurastatcalc1".into(), "-edmx".into());
        assert!(parse_skill(&other, s.eligible.clone()).is_err());
    }

    #[test]
    fn state_lowers_defense_before_battle_cry_and_follows_the_rank_rules() {
        let s = source();
        let mut registry = UnitRegistry::new();
        let kind = registry.add_kind(UnitKind::hell_bovine());
        let near = registry.spawn(kind, [10.0, 0.0, 0.0], 0.0);
        let far = registry.spawn(kind, [27.0 * HD_PER_SUBTILE + 0.5, 0.0, 0.0], 0.0);
        let applied = s.apply(&mut registry, [0.0; 3], 2);
        assert_eq!(applied.iter().map(|(u, fresh)| (u.id, *fresh)).collect::<Vec<_>>(), [(near, true)], "position test, no unit size");
        assert_eq!(registry.battle_cry_defense(near, 147), 82);
        assert_eq!(registry.battle_cry_defense(far, 147), 147);
        assert_eq!(registry.battle_cry_defense(near, 30), -35);
        let curse = MonsterCurse { kind: MonsterCurseKind::BattleCry, rank: 20, began: 0, expire: 1000, armor_pct: -88, damage_pct: -44 };
        assert_eq!(registry.apply_monster_curse(near, curse), Some(true));
        // (147 - 65) - 82 x 88 / 100 = 82 - 72: the curse list and the state list stack.
        assert_eq!(registry.battle_cry_defense(near, 147), 10);
        assert_eq!(registry.inner_sight(near).unwrap().expire, 300);
        registry.step_frames(0.4);
        assert!(s.apply(&mut registry, [0.0; 3], 1).is_empty(), "lower rank refused");
        assert_eq!(registry.inner_sight(near).unwrap().rank, 2);
        assert_eq!(s.apply(&mut registry, [0.0; 3], 2).iter().map(|(u, fresh)| (u.id, *fresh)).collect::<Vec<_>>(), [(near, false)]);
        assert_eq!(registry.inner_sight(near).unwrap().expire, 310, "equal rank refreshes the expire");
        assert_eq!(s.apply(&mut registry, [0.0; 3], 3)[0].1, true, "higher rank replaces");
        assert_eq!(registry.inner_sight(near).unwrap().armorclass, -90);
        registry.step_frames(20.0);
        assert_eq!(registry.inner_sight(near), None);
        assert_eq!(registry.battle_cry_defense(near, 147), 18, "Battle Cry alone after the state ended");
    }

    fn installed_files() -> impl Fn(&str) -> Result<Vec<u8>, String> {
        let files = d2r_assets::gamefiles::require();
        move |path: &str| files.read(path).map_err(|error| error.to_string())
    }

    /// Installed rows: the strict install check, the rank
    /// values, the 5 mana release charge, the monstats eligibility (npc / noAura / isAtt) and the release action.
    #[test]
    fn installed_inner_sight_rows_rank_values_and_targets() {
        let read = installed_files();
        let skills = read("data/global/excel/skills.txt").unwrap();
        let rows = tsv_rows(&skills);
        let row = rows.iter().find(|row| int(row, "*Id") == Some(ID as i32)).unwrap();
        install(&read, row, false).unwrap();
        let s = read_source(&read, row).unwrap();
        assert_eq!([1, 2, 8, 9, 20].map(|rank| s.armorclass(rank)), [-40, -65, -215, -260, -815]);
        assert_eq!([1, 20].map(|rank| s.frames(rank)), [200, 2100]);
        assert_eq!([1, 20].map(|rank| s.radius(rank)), [27, 27]);
        assert_eq!([1, 20].map(|rank| s.cost256(rank).unwrap()), [1280, 1280]);
        for id in ["hellbovine", "fallen1", "andariel", "diablo"] {
            assert!(s.eligible.contains(id), "{id} can take the state");
        }
        assert!(!s.eligible.contains("cain1"), "npc 1");
        assert!(!s.eligible.contains("bonewall"), "noAura 1");
        if on() {
            assert_eq!(super::super::action_projectile_class(ID), Some("ama"));
        }
    }
}
