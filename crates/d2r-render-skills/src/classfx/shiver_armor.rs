//! Sorceress Shiver Armor 50 in ordinary Play (CL1.skill-50). What already ran before this file and stays as it is:
//! the sorccold state chain (`castapi/state.rs` `SHIVER_ARMOR`) draws the installed tables (skills.txt
//! `castoverlay` ice_cast_2 on the caster, states.txt `shiverarmor` `overlay1` on the avatar for the state,
//! `cltoverlaya` shiverarmor_hit on a melee attacker), takes states.txt group 1 (a later Frozen / Shiver / Chilling
//! Armor cast ends it, `SKILLS_RemoveStatesInGroup`), and its hit watch runs `SKILLS_EventFunc03_ShiverArmor` (D2MOO
//! 2eef3a65 SkillSor.cpp 1288-1318) on every `attackedinmelee` blow (monster PlayerAttacked melee events, hit or
//! miss, no physical-damage gate): the attacker's cold state through the shared cold rules and the skill table cold
//! damage through monster's registry (`SKILL_DAMAGE`, already at HOST POLICY `D2R_SKILL_LEVEL`). Missing
//! before this file, added here:
//!
//! - release: the Sorceress cast action's release point (SC clip), as Frozen Armor 40; the installed cost (mana 11,
//!   lvlmana 0, manashift 8: 2816/256 at every rank, LEGACY `SKILLS_StartSkill` refuses an unaffordable cast before
//!   SrvDo018) is checked there and charged once after the state units are built; a refused release starts no state
//!   and ends no running armour. The original payment instant is not source-verified (viewer instant).
//! - rank (HOST POLICY `D2R_SKILL_LEVEL`): SOURCE `SKILLS_SrvDo018_DefensiveBuff` evaluates `auralencalc` for the state
//!   length and `SKILLS_ApplyAuraStatsToStatList` sets `aurastat1` from `aurastatcalc1` at the cast's skill level.
//!   Installed: ln34 = 3600 + 300 per rank frames (144 s at rank 1, 372 s at rank 20); skill_armor_percent ln12 = 45 +
//!   6 per rank (159 % at rank 20). The sorccold plan evaluated both at level 1.
//! - defence: the Frozen Armor 40 rule (SOURCE `UNITS_GetDefense`), through `frozen_armor::defense`, which now
//!   sums the running armour percents of both skills (a stat list sum; the group rule normally leaves one).
//! - cold length at the rank: EventFunc03 rolls `D2GAME_RollElementalDamage` at the state's skill level, so
//!   `SKILLS_GetElementalLength` takes the rank: `ELen` 100 + `ELevLen1..3` 0 / 25 / 50 per level, 500 frames at rank
//!   20 (the sorccold plan used level 1: 100). `ELenSymPerCalc` is empty for this row (a row that needs it is
//!   refused).
//!
//! Damage synergy `EDmgSymPerCalc` (Frozen + Chilling Armor blvl) x Param8 9 % and the `auralencalc` synergy term:
//! 0 under HOST POLICY (the skill test has no other skill points). `interrupt` 1: UNSUPPORTED. `cltmissilea` sparkle
//! (cltcalc1..3 delay / radius / height) and states.txt `cltactivefunc` 87: client sparkle not drawn (unchanged,
//! UNRESOLVED). D2R native reading: none yet, LEGACY on the installed D2R rows.
//!
//! `D2R_SHIVER_ARMOR50=0` restores the sorccold path unchanged (built at the press, no charge, level 1, no
//! defence).
use super::frozen_armor::Active;
use super::transformed_melee::ManaCost;
use super::{int, Read};
use crate::map_particles::castapi::state::{units_of_buff, BuffPlan, HitTicker, HIT_ENV, STATES_TXT};
use crate::map_particles::castapi::{CastInput, CastTicker, EffectUnit};
use crate::map_particles::buff::AvatarRoot;
use d2r_game::missile_unit_hit::{eval_skill_calc, skill_elemental_length};
use std::collections::BTreeMap;
use std::sync::{Mutex, RwLock};

pub(crate) const ID: u32 = 50;
const NAME: &str = "Shiver Armor";
const STATE: &str = "shiverarmor";
pub(crate) const OFF_ENV: &str = "D2R_SHIVER_ARMOR50";

type Row = BTreeMap<String, String>;

/// The installed Shiver Armor columns this file evaluates.
struct Source {
    mana: ManaCost,
    params: [i32; 8],
    duration: String,
    armor: String,
    e_len: i32,
    lev_len: [i32; 3],
    e_min: i32,
    e_min_lev: [i32; 5],
    e_max: i32,
    e_max_lev: [i32; 5],
    hit_shift: i32,
}

/// The rank values of one cast.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ranked {
    pub rank: i32,
    pub cost256: i32,
    pub frames: i32,
    pub armor_pct: i32,
    pub cold_frames: i32,
    pub damage256: [i32; 2],
}

impl Source {
    fn eval(&self, formula: &str, rank: i32) -> Result<i32, String> {
        // HOST POLICY: no other skill points, so every synergy base level is 0.
        eval_skill_calc(formula, &self.params, rank, &|_| Some(0)).map_err(|e| format!("{formula:?}: {e}"))
    }

    fn at(&self, rank: i32) -> Result<Ranked, String> {
        use crate::map_units::level_bonus;
        let rank = rank.max(1);
        let shift = self.hit_shift.clamp(0, 30);
        Ok(Ranked {
            rank,
            cost256: self.mana.cost256(rank),
            frames: self.eval(&self.duration, rank)?,
            armor_pct: self.eval(&self.armor, rank)?,
            cold_frames: skill_elemental_length(self.e_len, self.lev_len, 0, rank),
            damage256: [(self.e_min + level_bonus(rank, self.e_min_lev)) << shift, (self.e_max + level_bonus(rank, self.e_max_lev)) << shift],
        })
    }
}

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);
static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);

fn text<'a>(row: &'a Row, key: &str) -> &'a str {
    row.get(key).map(|value| value.trim().trim_matches('"')).unwrap_or("")
}

fn read_source(skill: &Row, states: &[Row]) -> Result<Source, String> {
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Shiver Armor *Id".into());
    }
    for (key, value) in [
        ("skill", NAME), ("charclass", "sor"), ("anim", "SC"), ("srvdofunc", "18"), ("aurastate", STATE),
        ("aurastat1", "skill_armor_percent"), ("auraevent1", "attackedinmelee"), ("auraeventfunc1", "3"),
        ("cltoverlaya", "shiverarmor_hit"), ("EType", "cold"),
    ] {
        if !text(skill, key).eq_ignore_ascii_case(value) {
            return Err(format!("unsupported Shiver Armor {key}"));
        }
    }
    // Only the one aura stat, the one event and the do-frame charge are modelled: refuse a row that adds more.
    for key in ["aurastat2", "aurastat3", "auraevent2", "passivestat1", "srvmissilea", "srvstfunc", "usemanaondo", "ELenSymPerCalc"] {
        if !matches!(text(skill, key), "" | "0") {
            return Err(format!("Shiver Armor {key} is not supported"));
        }
    }
    let state = states.iter().find(|row| text(row, "state").eq_ignore_ascii_case(STATE)).ok_or("states.txt shiverarmor missing")?;
    if !text(state, "stat").eq_ignore_ascii_case("skill_armor_percent") || int(state, "group").unwrap_or(0) == 0 || text(state, "overlay1").is_empty() {
        return Err("unsupported states.txt shiverarmor binding".into());
    }
    let params = std::array::from_fn(|k| int(skill, &format!("Param{}", k + 1)).unwrap_or(0));
    let formula = |key: &str| Some(text(skill, key).to_string()).filter(|f| !f.is_empty()).ok_or_else(|| format!("Shiver Armor {key} empty"));
    let lev = |prefix: &str| std::array::from_fn(|i| int(skill, &format!("{prefix}{}", i + 1)).unwrap_or(0));
    let source = Source {
        mana: ManaCost::parse(skill)?,
        params,
        duration: formula("auralencalc")?,
        armor: formula("aurastatcalc1")?,
        e_len: int(skill, "ELen").unwrap_or(0),
        lev_len: std::array::from_fn(|i| int(skill, &format!("ELevLen{}", i + 1)).unwrap_or(0)),
        e_min: int(skill, "EMin").unwrap_or(0),
        e_min_lev: lev("EMinLev"),
        e_max: int(skill, "EMax").unwrap_or(0),
        e_max_lev: lev("EMaxLev"),
        hit_shift: int(skill, "HitShift").unwrap_or(8),
    };
    let one = source.at(1)?;
    if one.frames <= 0 || one.cold_frames <= 0 {
        return Err("Shiver Armor rank 1 length is not positive".into());
    }
    Ok(source)
}

/// Validate the installed rows; `publish` makes the result the live source.
pub(super) fn install(read: Read, skill: &Row, publish: bool) -> Result<(), String> {
    let states = super::tsv_rows(&read(STATES_TXT)?);
    let source = read_source(skill, &states);
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Shiver Armor source lock poisoned")?;
        *live = None;
        if let Ok(mut active) = ACTIVE.lock() {
            *active = None;
        }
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

fn rank() -> i32 {
    crate::map_monsters::skill_level().0
}

fn ranked() -> Result<Ranked, String> {
    let source = SOURCE.read().map_err(|_| "Shiver Armor source lock poisoned")?;
    source.as_ref().ok_or("Shiver Armor source unavailable")?.at(rank())
}

/// The installed cast charge in 1/256 mana at the active rank.
pub(crate) fn release_cost256() -> Result<i32, &'static str> {
    ranked().map(|r| r.cost256).map_err(|_| "Shiver Armor cost unavailable")
}

/// The console receipt of the install line.
pub(crate) fn receipt() -> String {
    match ranked() {
        Ok(r) => format!(
            "rank {} (HOST POLICY D2R_SKILL_LEVEL): mana {}/256 at the SC release, state {} frames = {} s, skill_armor_percent {} % (the Frozen Armor defence rule), attackedinmelee cold length {} frames before the cold resist and cold damage {:.1} .. {:.1} from the shared tables at the rank (SOURCE SKILLS_EventFunc03_ShiverArmor); synergy base levels 0 (HOST POLICY)",
            r.rank, r.cost256, r.frames, r.frames as f32 / 25.0, r.armor_pct, r.cold_frames, r.damage256[0] as f32 / 256.0, r.damage256[1] as f32 / 256.0
        ),
        Err(error) => format!("rank values WITHHELD ({error})"),
    }
}

/// `plan` with the rank state length and cold length (skill 50 only; others unchanged).
fn ranked_plan(mut b: BuffPlan, r: &Ranked) -> BuffPlan {
    if b.skill != ID {
        return b;
    }
    b.frames = r.frames;
    b.formula = format!("{} at rank {} (classes)", b.formula, r.rank);
    if let Some(chill) = b.hit.as_mut().and_then(|h| h.chill.as_mut()) {
        chill.length = Ok(r.cold_frames);
    }
    b
}

/// The state units at the rank length; None when off.
pub(crate) fn units(b: &BuffPlan, cast: &CastInput, root: Option<AvatarRoot>) -> Option<Vec<EffectUnit>> {
    if b.skill != ID || !on() {
        return None;
    }
    let r = match ranked() {
        Ok(r) => r,
        Err(error) => {
            println!("906 classes Shiver Armor rank WITHHELD ({error}): level 1 state");
            return None;
        }
    };
    let b = ranked_plan(b.clone(), &r);
    let mut units = units_of_buff(&b, cast, root);
    if let Some(first) = units.first_mut() {
        first.policies.push(format!("classes CL1.skill-50: rank {} supersedes the AUTHORED level 1 above; {}", r.rank, receipt()));
    }
    Some(units)
}

/// The defence part of a paid cast (cast-clock seconds; `release_s` = the cast context's release time after `now`).
fn begin(r: &Ranked, release_s: f32, group: Option<(i32, u64)>, now: f64) -> Active {
    let begin_s = now + f64::from(release_s.max(0.0));
    Active { armor_pct: r.armor_pct, begin_s, until_s: begin_s + f64::from(r.frames) / 25.0, group }
}

/// The defence state starts at the paid release (a recast
/// replaces it) and the sorccold hit watch runs with the rank plan. None when off (the sorccold watch).
pub(crate) fn ticker(plan: Option<&BuffPlan>, cast: &CastInput, group: Option<(i32, u64)>) -> Option<Option<Box<dyn CastTicker>>> {
    if !on() {
        return None;
    }
    let r = match ranked() {
        Ok(r) => r,
        Err(error) => {
            println!("906 classes Shiver Armor rank WITHHELD ({error}): level 1 watch, no defence");
            return None;
        }
    };
    let now = crate::map_particles::cast::clock(f64::NAN);
    let active = begin(&r, cast.release.time, group, now);
    if let Ok(mut slot) = ACTIVE.lock() {
        *slot = Some(active);
    }
    println!(
        "906 classes Shiver Armor state: rank {}, skill_armor_percent {} % for {} frames from {:.3} s (cast clock), group {:?}, cold length {} frames ({OFF_ENV}=0 off)",
        r.rank, r.armor_pct, r.frames, active.begin_s, group, r.cold_frames
    );
    if std::env::var(HIT_ENV).is_ok_and(|v| v == "0") {
        return Some(None);
    }
    let b = ranked_plan(plan?.clone(), &r);
    let hit = b.hit.clone()?;
    Some(Some(Box::new(HitTicker::new(&b, hit, cast).in_group(group))))
}

/// The running Shiver Armor percent at cast-clock `now` (0 when off, expired or removed by a later group cast).
pub(crate) fn percent_at(now: f64, holds: impl Fn(i32, u64) -> bool) -> i32 {
    if !on() {
        return 0;
    }
    ACTIVE.lock().ok().and_then(|slot| *slot).map_or(0, |active| active.percent_at(now, holds))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_particles::cast::tsv_rows;

    /// The defence of `flat` with `pct` (the Frozen Armor rule).
    fn defense_with(flat: i32, pct: i32) -> i32 {
        flat + super::super::frozen_armor::armor_bonus(flat, pct)
    }

    fn row(pairs: &[(&str, &str)]) -> Row {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// The installed Shiver Armor columns (skills.txt row 50, states.txt shiverarmor) as the unit tests use them.
    fn fixture() -> (Row, Vec<Row>) {
        let skill = row(&[
            ("skill", "Shiver Armor"), ("*Id", "50"), ("charclass", "sor"), ("srvdofunc", "18"), ("aurastate", "shiverarmor"),
            ("auralencalc", "ln34+(skill('Frozen Armor'.blvl)+skill('Chilling Armor'.blvl))*par7"),
            ("aurastat1", "skill_armor_percent"), ("aurastatcalc1", "ln12"), ("auraevent1", "attackedinmelee"), ("auraeventfunc1", "3"),
            ("cltoverlaya", "shiverarmor_hit"), ("anim", "SC"), ("minmana", "1"), ("manashift", "8"), ("mana", "11"), ("lvlmana", "0"),
            ("Param1", "45"), ("Param2", "6"), ("Param3", "3600"), ("Param4", "300"), ("Param7", "250"), ("Param8", "9"),
            ("HitShift", "7"), ("EType", "cold"), ("EMin", "12"), ("EMinLev1", "6"), ("EMinLev2", "8"), ("EMinLev3", "10"),
            ("EMinLev4", "12"), ("EMinLev5", "14"), ("EMax", "16"), ("EMaxLev1", "7"), ("EMaxLev2", "9"), ("EMaxLev3", "11"),
            ("EMaxLev4", "13"), ("EMaxLev5", "15"), ("ELen", "100"), ("ELevLen2", "25"), ("ELevLen3", "50"),
        ]);
        let states = vec![row(&[("state", "shiverarmor"), ("*ID", "88"), ("group", "1"), ("active", "1"), ("armblue", "1"), ("overlay1", "shiverarmor"), ("stat", "skill_armor_percent"), ("cltactivefunc", "87")])];
        (skill, states)
    }

    /// Rank ladder: cost at every rank, state length, armor percent, cold length and damage (synergies 0), with the
    /// negative controls of an unsupported row.
    #[test]
    fn rank_values_and_row_controls() {
        let (skill, states) = fixture();
        let source = read_source(&skill, &states).unwrap();
        // ELevLen1 is empty: levels 2-8 add nothing, 9-16 add 25, 17+ add 50.
        for (rank, frames, armor, cold, damage) in [(1, 3600, 45, 100, [12, 16]), (2, 3900, 51, 100, [18, 23]), (20, 9300, 159, 500, [158, 181])] {
            assert_eq!(
                source.at(rank).unwrap(),
                Ranked { rank, cost256: 11 * 256, frames, armor_pct: armor, cold_frames: cold, damage256: damage.map(|v| v << 7) },
                "rank {rank}"
            );
        }
        assert_eq!(source.at(0).unwrap().rank, 1, "rank below 1 evaluates as 1");
        for (key, value) in [("auraeventfunc1", "2"), ("auraevent1", "damagedinmelee"), ("aurastat1", "item_armor_percent"), ("aurastat2", "fireresist"), ("srvdofunc", "0"), ("srvstfunc", "1"), ("usemanaondo", "1"), ("ELenSymPerCalc", "par1"), ("EType", "frze"), ("*Id", "40")] {
            let mut bad = skill.clone();
            bad.insert(key.into(), value.into());
            assert!(read_source(&bad, &states).is_err(), "{key} {value}");
        }
        let mut ungrouped = states.clone();
        ungrouped[0].insert("group".into(), "0".into());
        assert!(read_source(&skill, &ungrouped).is_err(), "no states.txt group");
        assert!(read_source(&skill, &[]).is_err(), "no states.txt row");
    }

    /// The defence step of the rank percents and the state window / group gate of a paid cast.
    #[test]
    fn defense_window_and_group() {
        assert_eq!(defense_with(6, 45), 8, "rank 1, gearless DEX 25 / 4 = 6");
        assert_eq!(defense_with(6, 159), 15, "rank 20");
        let (skill, states) = fixture();
        let r = read_source(&skill, &states).unwrap().at(20).unwrap();
        let a = begin(&r, 0.5, Some((1, 3)), 10.0);
        assert_eq!(a, Active { armor_pct: 159, begin_s: 10.5, until_s: 382.5, group: Some((1, 3)) });
        let holds = |g: i32, s: u64| (g, s) == (1, 3);
        assert_eq!(a.percent_at(10.4, holds), 0, "before the release");
        assert_eq!(a.percent_at(200.0, holds), 159);
        assert_eq!(a.percent_at(382.5, holds), 0, "expired");
        assert_eq!(a.percent_at(200.0, |_, _| false), 0, "a later Frozen / Chilling Armor cast took group 1");
    }

    /// The installed rows: rank 20 cost, length, percent, cold length and damage.
    #[test]
    fn installed_shiver_armor_rows() {
        let game = d2r_assets::gamefiles::require();
        let excel = |name: &str| game.read(&format!("data/global/excel/{name}")).unwrap_or_else(|e| panic!("{name}: {}", e.0));
        let (skills, states) = (excel("skills.txt"), excel("states.txt"));
        let skills = tsv_rows(&skills);
        let skill = skills.iter().find(|r| int(r, "*Id") == Some(ID as i32)).expect("skills.txt row 50");
        let r = read_source(skill, &tsv_rows(&states)).unwrap().at(20).unwrap();
        assert_eq!((r.cost256, r.frames, r.armor_pct, r.cold_frames, r.damage256), (2816, 9300, 159, 500, [158 << 7, 181 << 7]));
    }
}
