//! Holy Fire (102) and Holy Shock (118): the selected player's server Do66 elemental packet on every enemy in
//! range, and Holy Fire's caster fire damage for weapon attacks.
//!
//! SOURCE (classic reference D2MOO 2eef3a65 SkillPal.cpp 491-615, a public legacy code reconstruction;
//! installed skills.txt rows 102 and 118): on each periodic frame Do66 first applies the aura state to the caster
//! with the row's `passivestat` / `passivecalc` values (lasting until the frame after the next periodic frame),
//! then returns in town. Outside town it rolls one elemental packet (`D2GAME_RollElementalDamage`: EType `fire`
//! sets hit class 0x20, `ltng` 0x40, Do66 adds 0x0D; an installed HitClass replaces it), ORs ResultFlags with 0x20
//! and hands a copy to every aura target within `ln12` subtiles. The installed ResultFlags 16385 are a successful
//! soft hit (0x4000): a surviving monster takes the damage without a get-hit or knockback (classic SUnitDmg.cpp
//! 2160-2167). The current client's recipient adjuster reads Param6 for both skill IDs (the skill-ID
//! column switch); its proximity curve is [`aura_proximity_damage`].
//! The aura filter 42883 hits monsters including bosses, needs line of sight and skips allies and units in town.
//!
//! Synergies (installed `EDmgSymPerCalc`, classic `SKILLS_GetMin/MaxElemDamage`, D2Skills.cpp 2728-2825): a percent
//! of the shifted endpoint added to it. The maximum always takes it; the minimum only when it exceeds 256 or
//! `EMinLev1` is set. The terms read `blvl`, the hard (invested) rank without item or other bonus skills (classic
//! skill-calc code 41: `SKILLS_GetSkillLevel(.., FALSE)`). The viewer has no skill tree or character save, so the
//! practice player has no hard rank in Resist Fire, Resist Lightning or Salvation and the bonus is 0
//! ([`HardRanks::PRACTICE`]).
//!
//! Caster stats (Holy Fire `firemindam = enms*par5/256`, `firemaxdam = exms*par5/256`): `enms` / `exms` are the
//! skill's elemental endpoints with synergy and without mastery (classic skill-calc codes 38 / 39). A source-damage
//! 128 attack rolls them as `SUNITDMG_RollDamageValueInRange(min << 8, max << 8)` when `max << 8 >= 8` (classic
//! SUnitDmg.cpp 354-367); Smite (no SrcDam) multiplies them by 0. Holy Shock's `lightmindam` / `lightmaxdam` need
//! a physical-plus-lightning strike packet the unit registry does not have yet (UNRESOLVED, not applied).
use super::{Read, int};
use crate::map_units::{
    UnitHitResult, SkillDamageRow, UnitRegistry, apply_ratio, aura_proximity_damage, elem_index,
    with_units,
};
use d2r_game::path as nav;
use std::{collections::BTreeMap, sync::Mutex};

/// softhit switch (read once): the victim hit overlay on Holy Shock soft-hit survivors.
/// D2R_SOFTHIT_OVERLAY=0 off.
pub(crate) fn softhit_overlay_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_SOFTHIT_OVERLAY").map_or(true, |v| v.trim() != "0"))
}

/// firehit switch (read once): the same survivor overlay (`fire_hit`, class 0x2D) on Holy Fire soft-hit
/// survivors. D2R_FIREHIT_OVERLAY=0 off.
pub(crate) fn firehit_overlay_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_FIREHIT_OVERLAY").map_or(true, |v| v.trim() != "0"))
}

pub(super) const HOLY_FIRE: u32 = 102;
pub(super) const HOLY_SHOCK: u32 = 118;
type Row = BTreeMap<String, String>;

/// D2MOO D2Skills.h `D2C_AuraFilters`.
const FIND_MONSTER: i32 = 0x02;
const FIND_UNDEAD: i32 = 0x04;
const USE_LOS: i32 = 0x200;
const IGN_BOSS: i32 = 0x4000;
const IGN_ALLY: i32 = 0x8000;
/// D2MOO SUnitDmg.h result flags.
const KNOCKBACK: i32 = 0x08;
const SOFT_HIT: i32 = 0x4000;
/// Do66: `damage.dwHitClass |= 0xD` after the elemental roll.
const DO66_HIT_CLASS: u8 = 0x0d;

/// What separates the two installed Do66 elemental auras.
struct Spec {
    id: u32,
    name: &'static str,
    etype: &'static str,
    /// `SKILLS_AddElementalDamage`: the hit class of the element.
    element_class: u8,
    /// The installed synergy formula; any other one is refused (not evaluated).
    synergy: &'static str,
    /// The caster stats ported for weapon attacks: (min stat, max stat).
    caster_stats: Option<[&'static str; 2]>,
    label: &'static str,
}

const SPECS: [Spec; 2] = [
    Spec {
        id: HOLY_FIRE,
        name: "Holy Fire",
        etype: "fire",
        element_class: 0x20,
        synergy: "skill('Resist Fire'.blvl)*par8+skill('Salvation'.blvl)*par7",
        caster_stats: Some(["firemindam", "firemaxdam"]),
        label: "fire",
    },
    Spec {
        id: HOLY_SHOCK,
        name: "Holy Shock",
        etype: "ltng",
        element_class: 0x40,
        synergy: "skill('Resist Lightning'.blvl)*par8+skill('Salvation'.blvl)*par7",
        caster_stats: None,
        label: "lightning",
    },
];

/// The hard (invested) ranks the synergy formula reads: the matching Resist aura and Salvation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct HardRanks {
    resist: i32,
    salvation: i32,
}

impl HardRanks {
    /// HOST: no skill tree or save supplies invested ranks; the uniform viewer rank is an effective rank of the
    /// selected skill and is not a `blvl` of other skills. Same as Sanctuary's Cleansing and Sacrifice's terms.
    const PRACTICE: Self = Self { resist: 0, salvation: 0 };
}

/// One `passivecalc` of a caster stat: a constant or `e(n|x)ms*parN/256`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum StatCalc {
    Constant(i32),
    /// (endpoint index: 0 `enms`, 1 `exms`; multiplier).
    Endpoint(usize, i32),
}

impl StatCalc {
    fn read(row: &Row, calc: &str) -> Option<Self> {
        let calc = calc.trim_matches('"').trim();
        if let Ok(v) = calc.parse() {
            return Some(Self::Constant(v));
        }
        let (endpoint, rest) = calc.split_once('*')?;
        let index = match endpoint {
            "enms" => 0,
            "exms" => 1,
            _ => return None,
        };
        let param = rest.strip_suffix("/256")?.strip_prefix("par")?;
        let multiplier = int(row, &format!("Param{}", param.parse::<u8>().ok().filter(|p| (1..=8).contains(p))?))?;
        Some(Self::Endpoint(index, multiplier))
    }

    /// Whole points, the skill-calc evaluator's integer arithmetic.
    fn value(self, range256: [i32; 2]) -> i32 {
        match self {
            Self::Constant(v) => v,
            Self::Endpoint(index, multiplier) => range256[index] * multiplier / 256,
        }
    }
}

struct Rules {
    spec: &'static Spec,
    period: u64,
    channel: usize,
    hit_class: u8,
    recover: bool,
    /// Percent per hard rank: [the Resist aura (Param8), Salvation (Param7)].
    synergy: [i32; 2],
    /// [min, max] caster stat calcs for weapon attacks.
    caster: Option<[StatCalc; 2]>,
}

impl Rules {
    fn read(spec: &'static Spec, row: &Row) -> Result<Self, String> {
        let name = spec.name;
        let id = spec.id.to_string();
        for (key, expected) in [
            ("*Id", id.as_str()),
            ("charclass", "pal"),
            ("srvdofunc", "66"),
            ("aurarangecalc", "ln12"),
            ("auratargetstate", ""),
            ("EType", spec.etype),
            ("HitFlags", ""),
            ("srvstfunc", ""),
            ("usemanaondo", ""),
            ("immediate", ""),
            // Do66 consumes aura mana only when the cost is positive; these rows have none.
            ("mana", "0"),
            ("lvlmana", "0"),
            ("minmana", "0"),
            ("EDmgSymPerCalc", spec.synergy),
            ("passivestat3", ""),
            ("passivestat4", ""),
            ("passivestat5", ""),
        ] {
            if row.get(key).map(|s| s.trim_matches('"')).unwrap_or("") != expected {
                return Err(format!("unrecognized {name} {key}"));
            }
        }
        // The target rule below is the one of this filter: monsters, line of sight, bosses kept, allies skipped.
        let filter = int(row, "aurafilter").ok_or("missing aurafilter")?;
        if filter & (FIND_MONSTER | USE_LOS | IGN_ALLY) != (FIND_MONSTER | USE_LOS | IGN_ALLY)
            || filter & (FIND_UNDEAD | IGN_BOSS) != 0
        {
            return Err(format!("unrecognized {name} aurafilter {filter}"));
        }
        let flags = int(row, "ResultFlags").ok_or("missing ResultFlags")?;
        if flags & KNOCKBACK != 0 {
            return Err(format!("{name} knockback is not ported"));
        }
        let period = int(row, "perdelay")
            .filter(|&v| v >= 5)
            .ok_or("missing perdelay")? as u64;
        let channel = elem_index(spec.etype).ok_or("missing element channel")?;
        let hit_class = match int(row, "HitClass").unwrap_or(0) {
            0 => spec.element_class | DO66_HIT_CLASS,
            v => u8::try_from(v).map_err(|_| "HitClass out of range")?,
        };
        let synergy = [
            int(row, "Param8").ok_or("missing Param8")?,
            int(row, "Param7").ok_or("missing Param7")?,
        ];
        let caster = match spec.caster_stats {
            None => None,
            Some(stats) => {
                let mut calcs = [StatCalc::Constant(0); 2];
                for (i, stat) in stats.iter().enumerate() {
                    let n = i + 1;
                    if row.get(&format!("passivestat{n}")).map(String::as_str) != Some(*stat) {
                        return Err(format!("unrecognized {name} passivestat{n}"));
                    }
                    let calc = row.get(&format!("passivecalc{n}")).map(String::as_str).unwrap_or("");
                    calcs[i] = StatCalc::read(row, calc).ok_or_else(|| format!("unrecognized {name} passivecalc{n}"))?;
                }
                Some(calcs)
            }
        };
        Ok(Self {
            spec,
            period,
            channel,
            hit_class,
            recover: flags & SOFT_HIT == 0,
            synergy,
            caster,
        })
    }

    /// SKILL_ComputePeriodicRate: the next multiple of perdelay, plus one.
    fn first(&self, frame: u64) -> u64 {
        frame.div_ceil(self.period) * self.period + 1
    }

    fn synergy_percent(&self, hard: HardRanks) -> i32 {
        hard.resist * self.synergy[0] + hard.salvation * self.synergy[1]
    }

    /// SKILLS_GetMinElemDamage / SKILLS_GetMaxElemDamage without mastery (a Paladin has no elemental mastery stat).
    fn range256(&self, skill: &SkillDamageRow, level: i32, hard: HardRanks) -> [i32; 2] {
        let [mut min, mut max] = skill.elem_range256(level);
        let bonus = self.synergy_percent(hard);
        if bonus != 0 {
            if min > 256 || skill.e_min_lev[0] != 0 {
                min += apply_ratio(min, bonus, 100);
            }
            max += apply_ratio(max, bonus, 100);
        }
        [min, max]
    }

    /// The caster's [min, max] elemental damage for a source-damage 128 attack, 1/256 hp; None below the
    /// `max << 8 >= 8` threshold or without ported caster stats.
    fn caster_range256(&self, skill: &SkillDamageRow, level: i32, hard: HardRanks) -> Option<[i32; 2]> {
        let [min, max] = self.caster?;
        let range = self.range256(skill, level, hard);
        let [min, max] = [min.value(range), max.value(range)];
        (level > 0 && (max << 8) >= 8).then_some([min << 8, max << 8])
    }

    fn apply(&self, reg: &mut UnitRegistry, grid: &(impl nav::PathGrid + ?Sized), owner: [f32; 3], hard: HardRanks) -> usize {
        let Some(tables) = reg.damage_tables().filter(|t| t.level > 0) else {
            return 0;
        };
        let Some(skill) = tables.skill(self.spec.name) else {
            return 0;
        };
        let radius = skill.params[0] + (tables.level - 1) * skill.params[1];
        let bonus = skill.params[5] as f32 / 100.;
        if radius <= 0 {
            return 0;
        }
        let range = self.range256(skill, tables.level, hard);
        let rolled = reg.roll_aura_damage(range);
        let center = nav::cell_of([owner[0], owner[2]]);
        let mut targets = Vec::new();
        for u in reg.units() {
            if !reg.companion_enemy(u) || reg.curse_neutral(u.id) {
                continue;
            }
            let cell = nav::cell_of([u.pos[0], u.pos[2]]);
            let dx = i64::from(cell[0]) - i64::from(center[0]);
            let dz = i64::from(cell[1]) - i64::from(center[1]);
            if dx.abs() > i64::from(radius) || dz.abs() > i64::from(radius) {
                continue;
            }
            let squared = dx * dx + dz * dz;
            if squared <= i64::from(radius).pow(2)
                && !crate::map_monsters::collision_ray_trace(grid, center, cell, nav::mask::MISSILE_BARRIER)
            {
                targets.push((u.id, aura_proximity_damage(rolled, radius, squared as i32, bonus)));
            }
        }
        for &(id, damage) in &targets {
            let result = reg.aura_packet(id, self.spec.name, self.channel, damage, self.hit_class, self.recover);
            // The client's monster hit-class selector runs on entering death (also get-hit and knockback,
            // which a soft hit never starts): it picks the victim overlay of the packet's element.
            // A soft-hit survivor gets the same selector. SOURCE (classic client, legacy
            // code reconstruction redivivus 44edd320 D2Client/Unit/Monster.cpp, monster message 0x13 = the room
            // refresh that classic D2Game MonsterMsg.cpp 81-96 sends after a SOFTHIT): it sets life and the last hit
            // class, then calls `UNITMODE_ShowElementalHitOverlay(unit, 0xd)` (the knockback-mode branch of the same
            // selector), spawns blood particles and the mode-0xd sound. D2R parity HYPOTHESIS (the current client's
            // action-19 reader is not traced). Holy Shock (0x4D, `lightning`) and Holy Fire (firehit: 0x2D,
            // `fire_hit`); the overlay stays at the hit position like the death overlay (the original attaches it to
            // the unit: a walking survivor is not followed, UNRESOLVED). D2R_SOFTHIT_OVERLAY=0 /
            // D2R_FIREHIT_OVERLAY=0 off.
            let soft_survivor = matches!(result, UnitHitResult::Hit { .. })
                && !self.recover
                && match self.spec.id {
                    HOLY_SHOCK => softhit_overlay_on(),
                    HOLY_FIRE => firehit_overlay_on(),
                    _ => false,
                };
            if matches!(result, UnitHitResult::Killed) || soft_survivor {
                if let Some(victim) = reg.unit(id) {
                    crate::map_cows::companions::death_fx::queue(victim);
                }
            }
        }
        targets.len()
    }
}

#[derive(Default)]
struct State {
    rules: Option<Rules>,
    next: Option<u64>,
    last: u64,
    hard: HardRanks,
    /// The caster aura state's end: the frame after the next periodic frame of the last applied pulse.
    stats_until: u64,
}

impl State {
    const IDLE: Self = Self { rules: None, next: None, last: 0, hard: HardRanks::PRACTICE, stats_until: 0 };

    fn select(&mut self, active: bool, frame: u64) {
        if !active {
            self.next = None;
        } else if self.next.is_none() {
            self.last = frame;
            self.next = self.rules.as_ref().map(|r| r.first(frame));
        }
    }

    /// The number of packets handed out since the last call.
    fn advance(&mut self, reg: &mut UnitRegistry, grid: &(impl nav::PathGrid + ?Sized), owner: [f32; 3], alive: bool) -> usize {
        let (Some(rules), Some(next)) = (&self.rules, &mut self.next) else {
            return 0;
        };
        if reg.frame < self.last {
            *next = rules.first(reg.frame);
            self.stats_until = 0;
        }
        self.last = reg.frame;
        let mut hits = 0;
        while *next <= reg.frame {
            *next += rules.period;
            let ranked = reg.damage_tables().is_some_and(|t| t.level > 0);
            if alive && ranked {
                // The caster state is applied before the town test.
                self.stats_until = *next + 1;
                if !crate::corpse::in_town(reg, owner) {
                    hits += rules.apply(reg, grid, owner, self.hard);
                }
            }
        }
        hits
    }

    fn caster_range256(&self, reg: &UnitRegistry) -> Option<[i32; 2]> {
        let rules = self.rules.as_ref()?;
        if reg.frame >= self.stats_until {
            return None;
        }
        let tables = reg.damage_tables()?;
        rules.caster_range256(tables.skill(rules.spec.name)?, tables.level, self.hard)
    }
}

static STATES: [Mutex<State>; 2] = [Mutex::new(State::IDLE), Mutex::new(State::IDLE)];

fn slot(id: u32) -> Option<usize> {
    SPECS.iter().position(|spec| spec.id == id)
}

pub(super) fn handles(id: u32) -> bool {
    slot(id).is_some()
}

pub(super) fn install(_read: Read, row: &Row) {
    let Some(i) = int(row, "*Id").and_then(|id| u32::try_from(id).ok()).and_then(slot) else {
        return;
    };
    let spec = &SPECS[i];
    let rules = Rules::read(spec, row).inspect_err(|e| eprintln!("{} pulse unavailable: {e}", spec.name)).ok();
    let mut state = STATES[i].lock().unwrap();
    if rules.is_none() {
        state.next = None;
        state.stats_until = 0;
    }
    state.rules = rules;
}

pub(in crate::classfx) fn installed(id: u32) -> bool {
    slot(id).is_some_and(|i| STATES[i].lock().unwrap().rules.is_some())
}

/// The selected aura (None: no Paladin aura). Selection uses the authoritative game frame and survives repeated
/// UI ticks; the other aura's clock stops.
pub fn select(aura: Option<u32>) {
    for (i, spec) in SPECS.iter().enumerate() {
        let active = aura == Some(spec.id);
        if STATES[i].lock().unwrap().next.is_some() == active {
            continue;
        }
        let frame = if active { with_units(|r| r.frame) } else { 0 };
        STATES[i].lock().unwrap().select(active, frame);
    }
}

/// One monster frame: the due pulses of the selected aura. Returns the packets handed out.
pub(crate) fn tick(reg: &mut UnitRegistry, grid: &(impl nav::PathGrid + ?Sized), owner: [f32; 3], map_seed: u64) -> usize {
    let mut total = 0;
    for (i, spec) in SPECS.iter().enumerate() {
        let mut state = STATES[i].lock().unwrap();
        let Some(next) = state.next else {
            continue;
        };
        if reg.frame >= state.last && reg.frame < next {
            state.last = reg.frame;
            continue;
        }
        let alive = crate::map_player_hit::with_player(map_seed, |p| p.life256 > 0).unwrap_or(false);
        let hits = state.advance(reg, grid, owner, alive);
        if hits > 0 {
            let class = state.rules.as_ref().map_or(0, |r| r.hit_class);
            println!("906 {} pulse frame {}: {hits} {} packets (hit class {class:#x}, soft hit)", spec.name, reg.frame, spec.label);
        }
        total += hits;
    }
    total
}

/// Holy Fire's caster fire damage for a source-damage 128 weapon attack (1/256 hp), while its aura state lasts.
pub(crate) fn caster_fire256(reg: &UnitRegistry) -> Option<[i32; 2]> {
    STATES[slot(HOLY_FIRE)?].lock().unwrap().caster_range256(reg)
}

#[cfg(test)]
mod tests;
