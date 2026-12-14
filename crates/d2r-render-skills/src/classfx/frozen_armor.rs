//! Sorceress Frozen Armor 40 in ordinary Play (CL1.skill-40). The sorccold state chain keeps the visible
//! effect it already draws from the installed tables: skills.txt `castoverlay` ice_cast_1 on the caster, states.txt
//! `frozenarmor` `overlay1` on the avatar for the state, `cltoverlaya` frozenarmor_hit on a melee attacker and the
//! monster freeze look. This file adds the parts that follow the skill rank and the character:
//!
//! - release: the Sorceress cast action's release point (hth_cast 1/3 s), as Ice Bolt 39; the installed cost (mana 7,
//!   lvlmana 0, manashift 8: 1792/256 at every rank) is checked there and charged once after the state units are
//!   built; a release the pool cannot cover is refused and starts no state. The original payment instant is not
//!   source-verified (viewer instant).
//! - rank: the host skill rank (`D2R_SKILL_LEVEL`, default 20, HOST POLICY). SOURCE `SKILLS_SrvDo018_DefensiveBuff`
//!   (D2MOO 2eef3a65 SkillSor.cpp) evaluates `auralencalc` for the state length and `SKILLS_ApplyAuraStatsToStatList`
//!   sets `aurastat1` from `aurastatcalc1` at the cast's skill level; `SKILLS_EventFunc02_FrozenArmor` evaluates
//!   `calc1` for the attacker's `dwFrzLen` at the event's skill level. Installed: duration ln34 = 3600 + 300 per rank
//!   frames (144 s at rank 1, 372 s at rank 20), skill_armor_percent ln12 = 30 + 5 per rank (125 % at rank 20),
//!   freeze ln56 = 30 + 3 per rank frames (87 at rank 20, before the cold resist). The synergy terms over Shiver /
//!   Chilling Armor base levels are 0 (HOST POLICY: no other skill points).
//! - defence: SOURCE D2Common `UNITS_GetDefense`: `DEX / 4 + ARMORCLASS`, plus that value x (item + skill armor
//!   percent) / 100 (the magnitude when the value is <= 0). The Seam A blows (melee to-hit and missile `ToHit` rolls)
//!   read it while the state holds: from the release for the rank duration, until a later cast of states.txt group 1
//!   (`SKILLS_RemoveStatesInGroup`, sorccold order4) or a recast.
//! - retaliation freeze: SOURCE `SKILLS_EventFunc02_FrozenArmor` returns at once when the blow's `dwPhysDamage <= 0`,
//!   then freezes the attacker and sets `cltoverlaya` on it. With Seam A on, a melee blow freezes only when its
//!   resolved hit dealt physical damage (a miss or a fully absorbed blow does nothing); with Seam A off every melee
//!   blow counts (the sorccold HYPOTHESIS). The cold resist, `MonsterFreezeDivisor` and the boss rule stay in
//!   sorccold's `FreezeOnHit::outcome`.
//!
//! `D2R_FROZEN_ARMOR40=0` restores the sorccold path unchanged (built at the press, no charge, level 1, no
//! defence, every melee blow).
use super::transformed_melee::ManaCost;
use super::{int, Read};
use crate::map_particles::castapi::state::{
    armor_freeze_on, holds_group, units_of_buff, BuffPlan, HitTicker, ARMOR_FREEZE_ENV,
    HIT_ENV, STATES_TXT,
};
use crate::map_particles::castapi::{CastInput, CastTicker, TickCtx, TickOut, EffectUnit};
use crate::map_particles::buff::AvatarRoot;
use crate::map_player_hit::PlayerHit;
use crate::map_units::UnitId;
use d2r_game::missile_unit_hit::{eval_skill_calc, ColdOutcome};
use std::collections::BTreeMap;
use std::sync::{Mutex, RwLock};

pub(crate) const ID: u32 = 40;
const NAME: &str = "Frozen Armor";
const STATE: &str = "frozenarmor";
pub(crate) const OFF_ENV: &str = "D2R_FROZEN_ARMOR40";
const DEFENSE_RULE: &str = "SOURCE UNITS_GetDefense: DEX / 4 + ARMORCLASS, + that x (item + skill armor percent) / 100";

type Row = BTreeMap<String, String>;

/// The installed Frozen Armor columns this file evaluates.
struct Source {
    mana: ManaCost,
    params: [i32; 8],
    duration: String,
    armor: String,
    freeze: String,
}

/// The rank values of one cast.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ranked {
    pub rank: i32,
    pub cost256: i32,
    pub frames: i32,
    pub armor_pct: i32,
    pub freeze_frames: i32,
}

impl Source {
    fn eval(&self, formula: &str, rank: i32) -> Result<i32, String> {
        // HOST POLICY: no other skill points, so every synergy base level is 0.
        eval_skill_calc(formula, &self.params, rank, &|_| Some(0)).map_err(|e| format!("{formula:?}: {e}"))
    }

    fn at(&self, rank: i32) -> Result<Ranked, String> {
        let rank = rank.max(1);
        Ok(Ranked {
            rank,
            cost256: self.mana.cost256(rank),
            frames: self.eval(&self.duration, rank)?,
            armor_pct: self.eval(&self.armor, rank)?,
            freeze_frames: self.eval(&self.freeze, rank)?,
        })
    }
}

/// The running state's defence part (one per character: a recast replaces it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Active {
    pub armor_pct: i32,
    pub begin_s: f64,
    pub until_s: f64,
    /// (states.txt group, this cast's serial) from sorccold `take_group`.
    pub group: Option<(i32, u64)>,
}

impl Active {
    /// The armor percent at cast-clock `now` while the state holds (`holds` = the group serial test).
    pub fn percent_at(&self, now: f64, holds: impl Fn(i32, u64) -> bool) -> i32 {
        let live = now.is_finite() && now + 1e-9 >= self.begin_s && now < self.until_s;
        if live && self.group.is_none_or(|(g, s)| holds(g, s)) { self.armor_pct } else { 0 }
    }
}

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);
static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);

fn text<'a>(row: &'a Row, key: &str) -> &'a str {
    row.get(key).map(|value| value.trim().trim_matches('"')).unwrap_or("")
}

fn read_source(skill: &Row, states: &[Row]) -> Result<Source, String> {
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Frozen Armor *Id".into());
    }
    for (key, value) in [
        ("skill", NAME), ("charclass", "sor"), ("anim", "SC"), ("srvdofunc", "18"), ("aurastate", STATE),
        ("aurastat1", "skill_armor_percent"), ("auraevent1", "damagedinmelee"), ("auraeventfunc1", "2"),
        ("cltoverlaya", "frozenarmor_hit"),
    ] {
        if !text(skill, key).eq_ignore_ascii_case(value) {
            return Err(format!("unsupported Frozen Armor {key}"));
        }
    }
    // Only the one aura stat and the one event are modelled: refuse a row that adds more.
    for key in ["aurastat2", "aurastat3", "auraevent2", "passivestat1", "srvmissilea"] {
        if !text(skill, key).is_empty() {
            return Err(format!("Frozen Armor {key} is not supported"));
        }
    }
    let state = states.iter().find(|row| text(row, "state").eq_ignore_ascii_case(STATE)).ok_or("states.txt frozenarmor missing")?;
    if !text(state, "stat").eq_ignore_ascii_case("skill_armor_percent") || int(state, "group").unwrap_or(0) == 0 || text(state, "overlay1").is_empty() {
        return Err("unsupported states.txt frozenarmor binding".into());
    }
    let params = std::array::from_fn(|k| int(skill, &format!("Param{}", k + 1)).unwrap_or(0));
    let formula = |key: &str| Some(text(skill, key).to_string()).filter(|f| !f.is_empty()).ok_or_else(|| format!("Frozen Armor {key} empty"));
    let source = Source { mana: ManaCost::parse(skill)?, params, duration: formula("auralencalc")?, armor: formula("aurastatcalc1")?, freeze: formula("calc1")? };
    let one = source.at(1)?;
    if one.frames <= 0 || one.freeze_frames <= 0 {
        return Err("Frozen Armor rank 1 length is not positive".into());
    }
    Ok(source)
}

/// Validate the installed rows; `publish` makes the result the live source.
pub(super) fn install(read: Read, skill: &Row, publish: bool) -> Result<(), String> {
    let states = super::tsv_rows(&read(STATES_TXT)?);
    let source = read_source(skill, &states);
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Frozen Armor source lock poisoned")?;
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

/// The host skill rank (HOST POLICY `D2R_SKILL_LEVEL`, as the cold lengths of Ice Bolt 39).
fn rank() -> i32 {
    crate::map_monsters::skill_level().0
}

fn ranked() -> Result<Ranked, String> {
    let source = SOURCE.read().map_err(|_| "Frozen Armor source lock poisoned")?;
    source.as_ref().ok_or("Frozen Armor source unavailable")?.at(rank())
}

/// The installed cast charge in 1/256 mana at the active rank.
pub(crate) fn release_cost256() -> Result<i32, &'static str> {
    ranked().map(|r| r.cost256).map_err(|_| "Frozen Armor cost unavailable")
}

/// The console receipt of the install line.
pub(crate) fn receipt() -> String {
    match ranked() {
        Ok(r) => format!(
            "rank {} (HOST POLICY D2R_SKILL_LEVEL): mana {}/256, state {} frames = {} s, skill_armor_percent {} % ({DEFENSE_RULE}), melee attacker freeze {} frames before the cold resist when the blow dealt physical damage (SOURCE SKILLS_EventFunc02_FrozenArmor); synergy base levels 0 (HOST POLICY)",
            r.rank, r.cost256, r.frames, r.frames as f32 / 25.0, r.armor_pct, r.freeze_frames
        ),
        Err(error) => format!("rank values WITHHELD ({error})"),
    }
}

/// `plan` with the rank state length and freeze length (skill 40 only; others unchanged).
fn ranked_plan(mut b: BuffPlan, r: &Ranked) -> BuffPlan {
    if b.skill != ID {
        return b;
    }
    b.frames = r.frames;
    b.formula = format!("{} at rank {} (classes)", b.formula, r.rank);
    if let Some(freeze) = b.hit.as_mut().and_then(|h| h.freeze.as_mut()) {
        freeze.length = Ok(r.freeze_frames);
        freeze.formula = format!("{} at rank {}", freeze.formula, r.rank);
    }
    b
}

/// The state units at the rank length; None for every other skill or when off.
pub(crate) fn units(b: &BuffPlan, cast: &CastInput, root: Option<AvatarRoot>) -> Option<Vec<EffectUnit>> {
    // CL1.skill-50: Shiver Armor's rank state units (same sorccold hook).
    if b.skill == super::shiver_armor::ID {
        return super::shiver_armor::units(b, cast, root);
    }
    if b.skill != ID || !on() {
        return None;
    }
    let r = match ranked() {
        Ok(r) => r,
        Err(error) => {
            println!("906 classes Frozen Armor rank WITHHELD ({error}): level 1 state");
            return None;
        }
    };
    let b = ranked_plan(b.clone(), &r);
    let mut units = units_of_buff(&b, cast, root);
    if let Some(first) = units.first_mut() {
        first.policies.push(format!("classes CL1.skill-40: rank {} supersedes the AUTHORED level 1 above; {}", r.rank, receipt()));
    }
    Some(units)
}

/// The defence part of a cast (cast-clock seconds; `release_s` = the cast context's release time after `now`).
fn begin(r: &Ranked, release_s: f32, group: Option<(i32, u64)>, now: f64) -> Active {
    let begin_s = now + f64::from(release_s.max(0.0));
    Active { armor_pct: r.armor_pct, begin_s, until_s: begin_s + f64::from(r.frames) / 25.0, group }
}

/// The build that ends the earlier armour's
/// running instances and tickers is the paid release (or the whole cast), never the run + cast press. SOURCE
/// SKILLS_StartSkill refuses an unaffordable cast before SKILLS_SrvDo018_DefensiveBuff, whose
/// SKILLS_RemoveStatesInGroup (this state included) and fresh auralencalc length are the refresh; a refused release
/// reaches neither, so the earlier state, its expiration, stats and damagedinmelee event stay.
pub(crate) fn ends_running_at(part: &crate::runcast::Part) -> bool {
    matches!(part, crate::runcast::Part::Release { .. } | crate::runcast::Part::All)
}

/// The defence part after a release: a paid one (`Some`) replaces the running part with its fresh full length; a
/// refused one (`None`, cast returns before the spawn, the debit and the ticker) leaves it as it was.
fn release_active(slot: &mut Option<Active>, paid: Option<Active>) {
    if let Some(next) = paid {
        *slot = Some(next);
    }
}

/// For skill 40 while on, the defence state starts (a recast replaces it)
/// and the hit watch is this file's [`Ticker`]. None for every other skill or when off (the sorccold watch).
pub(crate) fn ticker(skill: u32, plan: Option<&BuffPlan>, cast: &CastInput, group: Option<(i32, u64)>) -> Option<Option<Box<dyn CastTicker>>> {
    // CL1.skill-50: Shiver Armor's rank defence state and rank hit watch (same sorccold hook).
    if skill == super::shiver_armor::ID {
        return super::shiver_armor::ticker(plan, cast, group);
    }
    if skill != ID || !on() {
        return None;
    }
    let r = match ranked() {
        Ok(r) => r,
        Err(error) => {
            println!("906 classes Frozen Armor rank WITHHELD ({error}): level 1 watch, no defence");
            return None;
        }
    };
    let now = crate::map_particles::cast::clock(f64::NAN);
    let active = begin(&r, cast.release.time, group, now);
    if let Ok(mut slot) = ACTIVE.lock() {
        release_active(&mut slot, Some(active));
    }
    println!(
        "906 classes Frozen Armor state: rank {}, skill_armor_percent {} % for {} frames from {:.3} s (cast clock), group {:?}; {DEFENSE_RULE} ({OFF_ENV}=0 off)",
        r.rank, r.armor_pct, r.frames, active.begin_s, group
    );
    if std::env::var(HIT_ENV).is_ok_and(|v| v == "0") {
        return Some(None);
    }
    let b = ranked_plan(plan?.clone(), &r);
    let hit = b.hit.clone()?;
    Some(Some(Box::new(Ticker::new(&b, hit, cast, group))))
}

/// classic `UNITS_GetDefense` percent step: `defense` x `pct` / 100 on the magnitude, truncated toward zero.
pub(crate) fn armor_bonus(defense: i32, pct: i32) -> i32 {
    let product = i64::from(defense) * i64::from(pct);
    let bonus = if defense <= 0 { product / -100 } else { product / 100 };
    bonus.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// The character's defence with the running Frozen Armor percent. `flat` = the
/// gearless `DEX / 4`. Unchanged when off or no state holds. Callers hold the player lock: this reads only this
/// file's state, the cast clock and the sorccold group holder.
pub(crate) fn defense(flat: i32) -> i32 {
    let now = crate::map_particles::cast::clock(f64::NAN);
    let frozen = if on() { ACTIVE.lock().ok().and_then(|slot| *slot).map_or(0, |active| active.percent_at(now, holds_group)) } else { 0 };
    // CL1.skill-50: Shiver Armor's running skill_armor_percent joins the stat sum (the group rule normally leaves one).
    let pct = frozen + super::shiver_armor::percent_at(now, holds_group);
    if pct == 0 { flat } else { flat + armor_bonus(flat, pct) }
}

/// SOURCE `SKILLS_EventFunc02_FrozenArmor` gate on a resolved Seam A hit: a melee blow that dealt physical damage.
pub(crate) fn admits(hit: &PlayerHit) -> bool {
    hit.melee && hit.physical256 > 0
}

/// The hit watch of one Frozen Armor cast: the sorccold overlay unit and freeze rule, the rank freeze length and
/// the physical-damage gate.
struct Ticker {
    watch: HitTicker,
    freeze: Option<crate::map_particles::castapi::state::FreezeOnHit>,
    hit_cursor: u64,
    event_cursor: u64,
    start_s: f32,
    until_s: f32,
    gate_said: bool,
    freeze_said: bool,
}

impl Ticker {
    fn new(b: &BuffPlan, hit: crate::map_particles::castapi::state::Hit, cast: &CastInput, group: Option<(i32, u64)>) -> Self {
        // Blows before the cast are not this state's: both cursors start at the newest entry.
        let mut hit_cursor = 0;
        let _ = crate::map_player_hit::take_player_hits(&mut hit_cursor);
        let mut event_cursor = 0;
        let _ = crate::map_units::take_unit_events(&mut event_cursor);
        let freeze = hit.freeze.clone();
        let start_s = cast.release.time.max(0.0);
        Self {
            watch: HitTicker::new(b, hit, cast).in_group(group),
            freeze,
            hit_cursor,
            event_cursor,
            start_s,
            until_s: start_s + b.duration_s(),
            gate_said: false,
            freeze_said: false,
        }
    }

    /// Freeze a living attacker through monster's registry (sorccold's rule at the rank length).
    fn freeze_attacker(&mut self, attacker: UnitId, monstats: &str) {
        let Some(f) = &self.freeze else { return };
        if !armor_freeze_on() {
            return;
        }
        match f.outcome(monstats) {
            Ok(ColdOutcome::Freeze { frames }) => {
                let applied = crate::map_units::with_units(|r| r.unit(attacker).is_some_and(|u| u.live()) && r.freeze(attacker, frames));
                println!(
                    "906 classes Frozen Armor: attacker {attacker} ({monstats}) {} {frames} frames (SOURCE SKILLS_EventFunc02_FrozenArmor: calc1 {} -> dwFrzLen, cold resist, ApplyFreezeState; off: {ARMOR_FREEZE_ENV}=0)",
                    if applied { "frozen" } else { "not frozen (no live unit or D2R_MONSTER_FREEZE=0)" },
                    f.formula
                );
            }
            Ok(other) if !self.freeze_said => {
                println!("906 classes Frozen Armor: attacker {attacker} ({monstats}) not frozen: {other:?}");
                self.freeze_said = true;
            }
            Err(error) if !self.freeze_said => {
                println!("906 classes Frozen Armor: attacker freeze WITHHELD ({error})");
                self.freeze_said = true;
            }
            _ => {}
        }
    }

    /// One admitted blow: the freeze, then the hit overlay on the attacker.
    fn retaliate(&mut self, attacker: UnitId, monstats: &str, world: [f32; 3], facing: f32, caster_pos: [f32; 3], gate: &str) -> Vec<EffectUnit> {
        self.freeze_attacker(attacker, monstats);
        let mut units = self.watch.units_of(attacker, monstats, world, facing, true, caster_pos);
        if !self.gate_said {
            if let Some(first) = units.first_mut() {
                first.policies.push(format!("classes CL1.skill-40 gate: {gate}"));
                self.gate_said = true;
            }
        }
        units
    }
}

impl CastTicker for Ticker {
    fn frame(&mut self, _frame: u32, ctx: &TickCtx) -> TickOut {
        let hits = crate::map_player_hit::take_player_hits(&mut self.hit_cursor);
        let events = crate::map_units::take_unit_events(&mut self.event_cursor);
        if !self.watch.holds_state() {
            println!("906 classes Frozen Armor: state ended by a later cast of its states.txt group (sorccold order4)");
            return TickOut { units: Vec::new(), done: true };
        }
        let mut units = Vec::new();
        if ctx.t_s >= self.start_s && ctx.caster_active {
            if crate::map_player_hit::player_life().is_some() {
                // Seam A resolves the blow: only a melee hit with physical damage reaches the event function.
                for hit in hits.iter().filter(|hit| admits(hit)) {
                    let Some(unit) = crate::map_units::unit(hit.attacker) else { continue };
                    let gate = format!("Seam A melee hit with physical damage {}/256 (SOURCE EventFunc02 dwPhysDamage > 0; misses and absorbed blows do nothing)", hit.physical256);
                    units.extend(self.retaliate(hit.attacker, &unit.monstats, unit.pos, unit.facing, ctx.caster_pos, &gate));
                }
            } else {
                for e in events {
                    if let crate::map_units::UnitEventKind::PlayerAttacked { attacker, direction, melee: true, .. } = &e.kind {
                        let gate = "HYPOTHESIS: Seam A off, every melee blow counts as physical damage (sorccold rule)";
                        units.extend(self.retaliate(*attacker, &e.monstats, e.world, *direction, ctx.caster_pos, gate));
                    }
                }
            }
        }
        TickOut { units, done: ctx.t_s >= self.until_s }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_particles::cast::tsv_rows;

    fn row(pairs: &[(&str, &str)]) -> Row {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// The installed Frozen Armor columns (skills.txt row 40, states.txt frozenarmor) as the unit tests use them.
    fn fixture() -> (Row, Vec<Row>) {
        let skill = row(&[
            ("skill", "Frozen Armor"), ("*Id", "40"), ("charclass", "sor"), ("srvdofunc", "18"), ("aurastate", "frozenarmor"),
            ("auralencalc", "ln34+(skill('Shiver Armor'.blvl)+skill('Chilling Armor'.blvl))*par7"),
            ("aurastat1", "skill_armor_percent"), ("aurastatcalc1", "ln12"), ("auraevent1", "damagedinmelee"), ("auraeventfunc1", "2"),
            ("cltoverlaya", "frozenarmor_hit"), ("anim", "SC"), ("minmana", "1"), ("manashift", "8"), ("mana", "7"), ("lvlmana", "0"),
            ("calc1", "ln56*(100+((skill('Shiver Armor'.blvl)+skill('Chilling Armor'.blvl))*par8))/100"),
            ("Param1", "30"), ("Param2", "5"), ("Param3", "3600"), ("Param4", "300"), ("Param5", "30"), ("Param6", "3"), ("Param7", "250"), ("Param8", "5"),
        ]);
        let states = vec![row(&[("state", "frozenarmor"), ("*ID", "10"), ("group", "1"), ("armblue", "1"), ("overlay1", "frozenarmor"), ("stat", "skill_armor_percent")])];
        (skill, states)
    }

    /// Rank ladder: cost at every rank, state length, armor percent and freeze length (synergies 0), with the
    /// negative controls of an unsupported row.
    #[test]
    fn rank_values_and_row_controls() {
        let (skill, states) = fixture();
        let source = read_source(&skill, &states).unwrap();
        for (rank, frames, armor, freeze) in [(1, 3600, 30, 30), (2, 3900, 35, 33), (20, 9300, 125, 87)] {
            assert_eq!(source.at(rank).unwrap(), Ranked { rank, cost256: 7 * 256, frames, armor_pct: armor, freeze_frames: freeze }, "rank {rank}");
        }
        assert_eq!(source.at(0).unwrap().rank, 1, "rank below 1 evaluates as 1");
        for (key, value) in [("auraeventfunc1", "3"), ("aurastat1", "item_armor_percent"), ("aurastat2", "fireresist"), ("srvdofunc", "0")] {
            let mut bad = skill.clone();
            bad.insert(key.into(), value.into());
            assert!(read_source(&bad, &states).is_err(), "{key} {value}");
        }
        let mut ungrouped = states.clone();
        ungrouped[0].insert("group".into(), "0".into());
        assert!(read_source(&skill, &ungrouped).is_err(), "no states.txt group");
        assert!(read_source(&skill, &[]).is_err(), "no states.txt row");
    }

    /// Classic UNITS_GetDefense percent step with positive and negative defence, and the state window / group gate.
    #[test]
    fn defense_percent_window_and_group() {
        // The gearless Sorceress: DEX 25 / 4 = 6.
        assert_eq!(6 + armor_bonus(6, 0), 6, "no state");
        assert_eq!(6 + armor_bonus(6, 30), 7, "rank 1");
        assert_eq!(6 + armor_bonus(6, 125), 13, "rank 20");
        assert_eq!(-4 + armor_bonus(-4, 50), -2, "a negative value moves toward zero");
        assert_eq!(armor_bonus(0, 125), 0);
        let a = Active { armor_pct: 125, begin_s: 10.0, until_s: 382.0, group: Some((1, 7)) };
        let holds = |g: i32, s: u64| (g, s) == (1, 7);
        assert_eq!(a.percent_at(9.9, holds), 0, "before the release");
        assert_eq!(a.percent_at(10.0, holds), 125);
        assert_eq!(a.percent_at(381.9, holds), 125);
        assert_eq!(a.percent_at(382.0, holds), 0, "expired");
        assert_eq!(a.percent_at(f64::NAN, holds), 0, "no cast clock");
        assert_eq!(a.percent_at(20.0, |_, _| false), 0, "a later group cast removed it");
        assert_eq!(Active { group: None, ..a }.percent_at(20.0, |_, _| false), 125, "group rule off");
    }

    /// Failed recast: the endings wait for the paid release; a refused release keeps the running armour (percent,
    /// expiration, group); a paid one refreshes it to a fresh full length; no armour stays no armour on refusal.
    #[test]
    fn refused_release_refresh_and_expiration() {
        use crate::runcast::Part;
        assert!(!ends_running_at(&Part::Press), "the press never ends the running armour");
        assert!(!ends_running_at(&Part::Deferred { release_s: 0.4 }), "nor the deferred press");
        assert!(ends_running_at(&Part::Release { shift_s: 0.4 }), "the paid release does");
        assert!(ends_running_at(&Part::All), "the whole cast at once does");
        let (skill, states) = fixture();
        let source = read_source(&skill, &states).unwrap();
        let (r1, r20) = (source.at(1).unwrap(), source.at(20).unwrap());
        let holds = |g: i32, s: u64| g == 1 && s >= 1;
        // Rank 1 cast at clock 10 s, release 0.5 s later: 3600 frames = 144 s.
        let first = begin(&r1, 0.5, Some((1, 1)), 10.0);
        assert_eq!(first, Active { armor_pct: 30, begin_s: 10.5, until_s: 154.5, group: Some((1, 1)) });
        let mut slot = None;
        release_active(&mut slot, None);
        assert_eq!(slot, None, "no active armour: a refused release grants nothing");
        release_active(&mut slot, Some(first));
        // A refused recast at 100 s: same percent, expiration and group.
        release_active(&mut slot, None);
        assert_eq!(slot, Some(first), "refusal keeps the running armour");
        assert_eq!(slot.unwrap().percent_at(154.4, holds), 30, "still live before its own expiration");
        assert_eq!(slot.unwrap().percent_at(154.5, holds), 0, "it expires at its original end");
        // A paid rank 20 recast at 100 s (release at the press offset): a fresh full 9300 frames = 372 s.
        let refresh = begin(&r20, 0.0, Some((1, 2)), 100.0);
        release_active(&mut slot, Some(refresh));
        let now = slot.unwrap();
        assert_eq!((now.armor_pct, now.begin_s, now.until_s, now.group), (125, 100.0, 472.0, Some((1, 2))));
        assert_eq!(now.percent_at(154.5, holds), 125, "the refresh outlives the first expiration");
        assert_eq!(now.percent_at(472.0, holds), 0, "the refreshed state expires at its own end");
    }

    /// The EventFunc02 gate: a melee hit with physical damage only.
    #[test]
    fn retaliation_gate() {
        let hit = |melee: bool, physical256: i32| PlayerHit { seq: 1, attacker: 3, melee, damage256: physical256, physical256, life256: 100, max256: 200, recover: false };
        assert!(admits(&hit(true, 256)));
        assert!(!admits(&hit(true, 0)), "absorbed or zero physical damage");
        assert!(!admits(&hit(false, 256)), "missile blow");
    }

    /// The rank plan changes only skill 40's length and freeze length.
    #[test]
    fn ranked_plan_touches_only_frozen_armor() {
        let (skill, states) = fixture();
        let r = read_source(&skill, &states).unwrap().at(20).unwrap();
        let plan = |id: u32| BuffPlan {
            skill: id, name: "x".into(), state: "frozenarmor".into(), overlay: None, state_cast: None, caster: None,
            caster_withheld: None, frames: 3600, formula: "ln34".into(), not_drawn: Vec::new(), hit: None,
        };
        let fa = ranked_plan(plan(ID), &r);
        assert_eq!((fa.frames, fa.duration_s()), (9300, 372.0));
        let other = ranked_plan(plan(50), &r);
        assert_eq!(other.frames, 3600, "Shiver Armor keeps its own path");
    }

    /// Installed rows: the columns, the state binding and the overlay chain.
    #[test]
    #[ignore = "changes process-global skill, unit or player state that parallel tests read; run alone with --include-ignored --exact"]
    fn installed_frozen_armor_rows() {
        let files = d2r_assets::gamefiles::require();
        let read = |path: &str| files.read(path).map_err(|error| error.to_string());
        let skills = tsv_rows(&read(crate::map_particles::cast::SKILLS_TXT).unwrap());
        let skill = skills.iter().find(|r| int(r, "*Id") == Some(ID as i32)).unwrap();
        let states = tsv_rows(&read(STATES_TXT).unwrap());
        let source = read_source(skill, &states).unwrap();
        assert_eq!(source.at(1).unwrap(), Ranked { rank: 1, cost256: 1792, frames: 3600, armor_pct: 30, freeze_frames: 30 });
        assert_eq!(source.at(20).unwrap(), Ranked { rank: 20, cost256: 1792, frames: 9300, armor_pct: 125, freeze_frames: 87 });
        let b = crate::map_particles::castapi::state::buff_plan(&read, ID).unwrap();
        assert_eq!(b.overlay.as_ref().map(|o| o.overlay.as_str()), Some("frozenarmor"));
        assert_eq!(b.caster.as_ref().map(|o| o.overlay.as_str()), Some("ice_cast_1"));
        let h = b.hit.as_ref().unwrap();
        assert_eq!((h.event.as_str(), h.func, h.overlays[0].overlay.as_str()), ("damagedinmelee", 2, "frozenarmor_hit"));
        let ranked = ranked_plan(b.clone(), &source.at(20).unwrap());
        assert_eq!(ranked.hit.unwrap().freeze.unwrap().length, Ok(87));
        // Live Sorceress pool: the release check is affordable then charges 1792 once; below the charge it refuses,
        // with the pool and the running armour unchanged (the castapi branch returns before the spawn and debit).
        {
            use crate::map_player_hit as player;
            use super::super::{table_release_affordable, table_release_pay};
            player::note_tables_from(&read);
            player::select_player_mana_class("Sorceress");
            player::with_player(17, |_| ()).unwrap();
            player::set_unlimited_cast_mana(false);
            let start = player::current_player_mana().unwrap();
            assert!(start.current256 >= 1792, "{start:?}");
            assert!(table_release_affordable(ID, 1792));
            assert!(table_release_pay(ID, 1792));
            let paid = player::current_player_mana().unwrap();
            assert_eq!(paid.current256, start.current256 - 1792);
            let drain = paid.current256 - 1000;
            if drain > 0 {
                assert!(player::spend_player_mana(drain).unwrap().2);
            }
            let low = player::current_player_mana().unwrap();
            assert!(low.current256 < 1792, "{low:?}");
            let running = Active { armor_pct: 125, begin_s: 1.0, until_s: 373.0, group: Some((1, 1)) };
            let mut slot = Some(running);
            let affordable = table_release_affordable(ID, 1792);
            assert!(!affordable, "the refused release");
            release_active(&mut slot, affordable.then_some(running));
            assert_eq!(player::current_player_mana(), Some(low), "no debit on refusal");
            assert_eq!(slot, Some(running), "the running armour is unchanged");
        }
        println!("Frozen Armor overlay {} / caster {} / hit {}", b.overlay.unwrap().program, b.caster.unwrap().program, h.overlays[0].program);
    }
}
