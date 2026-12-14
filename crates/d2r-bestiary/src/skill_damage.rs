//! Per-hit monster damage from installed tables and the classic D2MOO damage routes.
//! See `Bestiary monster attack and skill damage.md` in the technical wiki for evidence and limits.

use crate::catalog::{Info, SkillSlot};
use crate::stats::{element_name, Stats, DIFFICULTY_NAMES};
use crate::tsv::Tsv;
use crate::Tables;

const HP_SHIFT: u32 = 8;
const HP_UNIT: i64 = 1 << HP_SHIFT;
type FixedRange = [i64; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DamageRange {
    /// Nominal table endpoints in whole HP, truncated after fixed-point arithmetic.
    pub min: i32,
    pub max: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DamageComponent {
    pub kind: String,
    pub range: DamageRange,
    /// The same endpoints in 1/256 HP. For poison and burn these are damage over the full duration.
    pub range_256: [i64; 2],
    pub duration_frames: Option<i32>,
    /// An authored chance to apply the component, when less than 100 percent.
    pub chance_percent: Option<i32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Damage {
    pub components: Vec<DamageComponent>,
    /// Combined nominal endpoints for one impact when every part is immediate and calculable.
    /// A table-only missile may have a total while its actual firing route is unresolved.
    pub total: Option<DamageRange>,
    /// Evidence of variation specific to this route, such as a generated weapon's affixes.
    pub variance: Option<String>,
    /// Missing data or behavior outside the verified calculation. Empty results with no reason are non-damaging.
    pub unresolved: Option<String>,
    pub sources: Vec<String>,
}

impl Damage {
    fn unknown(reason: impl Into<String>) -> Self {
        Self { unresolved: Some(reason.into()), ..Self::default() }
    }

    fn note(&mut self, reason: &str) {
        if let Some(previous) = &mut self.unresolved {
            previous.push(' ');
            previous.push_str(reason);
        } else {
            self.unresolved = Some(reason.to_owned());
        }
    }

    fn component(&mut self, kind: &str, range_256: FixedRange, duration_frames: Option<i32>, chance_percent: Option<i32>) {
        if range_256 == [0, 0] && duration_frames.is_none() {
            return;
        }
        self.components.push(DamageComponent {
            kind: kind.to_owned(), range: display_range(range_256), range_256, duration_frames, chance_percent,
        });
    }

    fn finish_impact(&mut self) {
        let immediate = |c: &DamageComponent| c.chance_percent.is_none() &&
            matches!(c.kind.as_str(), "Physical" | "Fire" | "Lightning" | "Magic" | "Cold");
        if self.variance.is_none() && self.unresolved.is_none() && !self.components.is_empty() && self.components.iter().all(immediate) {
            let [min, max] = self.components.iter().fold([0, 0], |[min, max], c| [min + c.range_256[0], max + c.range_256[1]]);
            self.total = Some(display_range([min, max]));
        }
    }
}

fn display_range([min, max]: FixedRange) -> DamageRange {
    DamageRange { min: (min / HP_UNIT) as i32, max: (max / HP_UNIT) as i32 }
}

/// Damage of an ordinary attack mode, or base damage of its authored `Miss*` row.
pub fn attack_damage(t: &Tables, info: &Info, stats: &Stats, mode: &str) -> Damage {
    let Some(mon) = t.monstats.find("Id", &info.monstats_id) else { return Damage::unknown("Monster table row is unavailable.") };
    let mode = mode.to_ascii_uppercase();
    let col = if mode == "SC" { "MissC".to_owned() } else { format!("Miss{mode}") };
    let missile = t.monstats.get(mon, &col);
    if !missile.is_empty() {
        let Some(level) = difficulty_bonus(t, stats).map(|bonus| 1 + bonus) else { return Damage::unknown("Missile level needs difficultylevels MonsterSkillBonus.") };
        let mut result = missile_damage(t, mon, stats, &mode, missile, level, None);
        result.sources.insert(0, format!("monstats {} {col}. Missile level 1 + difficultylevels MonsterSkillBonus = {level}.", info.monstats_id));
        if mode == "SQ" {
            result.note("The table defines this sequence missile. Its firing route in the installed game is unresolved.");
        }
        return result;
    }

    let Some(slot) = stats.attacks.iter().find(|a| a.mode == mode) else { return Damage::unknown("No base attack damage route is established for this mode.") };
    let mut result = Damage::default();
    if t.monstats.flag(mon, "inventory") {
        result.note("The equipped weapon's contribution to this melee attack is unresolved.");
    }
    if stats.no_ratio || stats.monlvl[3].is_some() {
        result.component("Physical", [slot.min, slot.max].map(|v| i64::from(v) * HP_UNIT), None, None);
        result.sources.push(format!("monstats {} {} damage and selected monlvl DM", info.monstats_id, slot.mode));
    } else {
        result.note("The selected monlvl damage ratio is unavailable.");
    }
    add_owner_elements(&mut result, stats, &mode, None);
    result.finish_impact();
    result
}

/// Damage of a skill assigned in this monster's `monstats` row.
pub fn skill_damage(t: &Tables, info: &Info, stats: &Stats, slot: &SkillSlot) -> Damage {
    let Some(mon) = t.monstats.find("Id", &info.monstats_id) else { return Damage::unknown("Monster table row is unavailable.") };
    let Some(skill) = t.skills.find("skill", &slot.skill) else { return Damage::unknown("Skill table row is unavailable.") };
    let sk = &t.skills;
    let server_do = sk.int(skill, "srvdofunc");
    if slot.level <= 0 {
        return Damage::unknown("This skill has no assigned monster skill level.");
    }
    if matches!(server_do, 91 | 97) {
        let action = if server_do == 91 { "Summons a monster" } else { "Resurrects a monster" };
        return Damage { sources: vec![format!("{action} through skills {} server function {server_do}.", slot.skill)], ..Damage::default() };
    }
    let Some(level) = difficulty_bonus(t, stats).map(|bonus| slot.level + bonus) else { return Damage::unknown("Effective skill level needs difficultylevels MonsterSkillBonus.") };
    let mode = if slot.mode.starts_with("seq_") { "SQ" } else { &slot.mode };
    let primary = sk.get(skill, "srvmissile");
    let missile_a = sk.get(skill, "srvmissilea");
    let missile = match server_do {
        0 if matches!(sk.int(skill, "srvstfunc"), 0 | 4) => primary,
        85 => chain_missile(t, mon, missile_a).unwrap_or_default(),
        88 => missile_a,
        92 if !missile_a.is_empty() => missile_a,
        92 => t.monstats.get(mon, &format!("Miss{mode}")),
        _ => "",
    };
    let mut result = if missile.is_empty() {
        let mut partial = Damage::unknown("The skill's impact damage route is unresolved. Any listed values are intrinsic skill-table damage.");
        add_intrinsic(&mut partial, sk, skill, level);
        partial
    } else {
        missile_damage(t, mon, stats, mode, missile, level, Some(skill))
    };
    result.sources.insert(0, format!("monstats Skill{} {}. Skill level {} + difficultylevels MonsterSkillBonus = {level}.", slot.slot, slot.skill, slot.level));
    result
}

fn difficulty_bonus(t: &Tables, stats: &Stats) -> Option<i32> {
    let row = t.difficulty_levels.find("Name", DIFFICULTY_NAMES.get(stats.difficulty)?)?;
    t.difficulty_levels.int_opt(row, "MonsterSkillBonus")
}

/// SrvDo085 uses the offset of the monster in its BaseId / NextInClass chain.
fn chain_missile<'a>(t: &'a Tables, mon: usize, base_missile: &str) -> Option<&'a str> {
    let ms = &t.monstats;
    let mut current = ms.find("Id", ms.get(mon, "BaseId"))?;
    let missiles = &t.missiles;
    let base = missiles.find("Missile", base_missile)?;
    let base_id: usize = missiles.get(base, "*ID").parse().ok()?;
    for offset in 0..ms.len() {
        if current == mon {
            let row = missiles.find("*ID", &(base_id + offset).to_string())?;
            return Some(missiles.get(row, "Missile"));
        }
        current = ms.find("Id", ms.get(current, "NextInClass"))?;
    }
    None
}

fn missile_damage(t: &Tables, mon: usize, stats: &Stats, mode: &str, missile: &str, level: i32, casting_skill: Option<usize>) -> Damage {
    let mi = &t.missiles;
    let Some(row) = mi.find("Missile", missile) else { return Damage::unknown(format!("Missile {missile} is unavailable.")) };
    let mut result = Damage { sources: vec![format!("missiles {missile} at level {level}. Damage is per projectile impact.")], ..Damage::default() };

    // MISSILE_CalculateDamageData chooses the spawned skill only if MissileSkill is set.
    let linked = mi.get(row, "Skill");
    let use_skill = mi.flag(row, "MissileSkill") || !linked.is_empty();
    let (data, damage_row, source) = if use_skill {
        let explicit = || t.skills.find("skill", linked);
        let skill = if mi.flag(row, "MissileSkill") { casting_skill.or_else(explicit) } else { explicit() };
        let Some(skill) = skill else { return Damage::unknown(format!("Missile {missile}'s linked skill is unavailable.")) };
        result.sources.push(format!("skills {} supplies the missile damage fields", t.skills.get(skill, "skill")));
        let suppress_source = matches!(mi.int(row, "SrcDamage"), -1 | 255);
        (&t.skills, skill, if suppress_source { 0 } else { t.skills.int(skill, "SrcDam") })
    } else {
        (mi, row, mi.int(row, "SrcDamage"))
    };
    if !use_skill && mi.int(row, "SrcMissDmg") != 0 {
        result.note("Damage inherited from the originating missile is unresolved.");
    }
    if source != 0 && mi.flag(row, "Half2HSrc") && t.monstats.flag(mon, "inventory") {
        result.note("The missile halves source damage for a two-handed weapon. The equipped source is unresolved.");
        return result;
    }

    let (mut physical, element, duration) = intrinsic(&mut result, data, damage_row, level, use_skill);
    if source != 0 {
        let weapon = owner_physical(&mut result, t, mon, stats, mode);
        physical = [physical[0] + weapon[0] * i64::from(source) / 128, physical[1] + weapon[1] * i64::from(source) / 128];
    }
    let kind = data.get(damage_row, "EType");
    let mut reported_element = if source == 0 { element } else { element.map(|v| v * i64::from(source) / 128) };
    let reported_duration = if source != 0 && matches!(kind, "cold" | "frze") { duration * source / 128 } else { duration };
    // The `dl12` formula in the arrow damage callback converts the same physical roll.
    let conversion = mi.int(row, "pSrvDmgFunc");
    if conversion == 1 && mi.get(row, "DmgCalc1") == "dl12" && mi.get(row, "EType") == kind && matches!(kind, "fire" | "mag" | "cold") {
        let percent = (i64::from(mi.int(row, "dParam1")) + i64::from(level - 1) * i64::from(mi.int(row, "dParam2"))).clamp(0, 100);
        for (physical, elemental) in physical.iter_mut().zip(&mut reported_element) {
            let converted = *physical * percent / 100;
            *physical -= converted;
            *elemental += converted;
        }
        result.sources.push(format!("missiles {missile} pSrvDmgFunc 1, dl12 converts {percent}% of base physical damage"));
    } else if conversion != 0 {
        result.note("Values are before the missile's impact damage function.");
    }
    result.component("Physical", physical, None, None);
    add_element(&mut result, kind, reported_element, reported_duration, None);
    if source != 0 {
        add_owner_elements(&mut result, stats, mode, Some(source));
    }

    if mi.int(row, "pSrvHitFunc") != 0 || mi.int(row, "pSrvDoFunc") > 1 {
        result.note("Additional hit or missile behavior is unresolved.");
    }
    if result.components.is_empty() && result.unresolved.is_none() {
        result.note("No directly calculable damage was found for this projectile.");
    }
    result.finish_impact();
    result
}

fn intrinsic(result: &mut Damage, data: &Tsv, row: usize, level: i32, skill: bool) -> (FixedRange, FixedRange, i32) {
    if !data.has("HitShift") {
        result.note("The HitShift column is unavailable.");
        return ([0, 0], [0, 0], 0);
    }
    let (physical_base, elem_tiers) = if skill { (["MinDam", "MaxDam"], ["EMinLev", "EMaxLev"]) } else { (["MinDamage", "MaxDamage"], ["MinELev", "MaxELev"]) };
    let value = |base, tiers| scaled_column(data, row, level, base, tiers, &[1, 8, 16, 22, 28]);
    let shift = data.int(row, "HitShift").clamp(0, 31);
    let physical = [value(physical_base[0], "MinLevDam"), value(physical_base[1], "MaxLevDam")].map(|v| v << shift);
    let element = [value("EMin", elem_tiers[0]), value("EMax", elem_tiers[1])].map(|v| v << shift);
    let length = scaled_column(data, row, level, "ELen", "ELevLen", &[1, 8, 16]) as i32;
    if ["DmgSymPerCalc", "EDmgSymPerCalc", "ELenSymPerCalc"].iter().any(|c| !data.get(row, c).is_empty()) {
        result.note("Values are before the table's synergy formulas.");
    }
    (physical, element, length)
}

fn add_intrinsic(result: &mut Damage, data: &Tsv, row: usize, level: i32) {
    let (physical, element, length) = intrinsic(result, data, row, level, true);
    result.component("Physical", physical, None, None);
    add_element(result, data.get(row, "EType"), element, length, None);
}

fn scaled_column(data: &Tsv, row: usize, level: i32, base: &str, tier: &str, breaks: &[i32]) -> i64 {
    let mut value = i64::from(data.int(row, base));
    for (i, &lower) in breaks.iter().enumerate() {
        let steps = (level.min(breaks.get(i + 1).copied().unwrap_or(level)) - lower).max(0);
        value += i64::from(steps) * i64::from(data.int(row, &format!("{tier}{}", i + 1)));
    }
    value
}

fn add_element(result: &mut Damage, kind: &str, mut range: FixedRange, duration: i32, chance: Option<i32>) {
    if kind.is_empty() || (range == [0, 0] && duration <= 0) {
        return;
    }
    if matches!(kind, "pois" | "burn") {
        if duration <= 0 {
            result.note("Damage over time has no known duration.");
            return;
        }
        range = range.map(|v| v * i64::from(duration));
    }
    if range[0] > range[1] {
        range.swap(0, 1);
    }
    result.component(element_name(kind), range, (duration > 0).then_some(duration), chance);
}

fn add_owner_elements(result: &mut Damage, stats: &Stats, mode: &str, missile_source: Option<i32>) {
    let source = missile_source.unwrap_or(128);
    for e in stats.elementals.iter().filter(|e| e.mode.eq_ignore_ascii_case(mode) && e.pct > 0) {
        // The generic missile source copy does not include the owner's stun stat.
        if e.etype == "stun" && missile_source.is_some() {
            continue;
        }
        if stats.no_ratio || stats.monlvl[3].is_none() {
            result.note("The monstats elemental damage ratio is unresolved.");
            continue;
        }
        if !matches!(e.etype.as_str(), "fire" | "ltng" | "mag" | "cold" | "pois" | "stun") {
            result.note("This monstats elemental mode effect is unresolved.");
            continue;
        }
        let (multiplier, duration) = match e.etype.as_str() {
            "pois" => (10, 2 * e.dur),
            "cold" => (HP_UNIT, e.dur * source / 128),
            "stun" => (0, e.dur),
            _ => (HP_UNIT, 0),
        };
        let range = [e.min, e.max].map(|v| i64::from(v) * multiplier * i64::from(source) / 128);
        result.sources.push(format!("monstats El{} scales with the selected monlvl DM and has a {}% application chance.", e.slot, e.pct));
        add_element(result, &e.etype, range, duration, (e.pct < 100).then_some(e.pct));
    }
}

fn owner_physical(result: &mut Damage, t: &Tables, mon: usize, stats: &Stats, mode: &str) -> FixedRange {
    if t.monstats.flag(mon, "inventory") {
        if let Some(range) = equipped_bow(result, t, mon, stats.level) {
            return range;
        }
        result.note("The equipped weapon's source damage is unresolved.");
        return [0, 0];
    }

    let slot = match mode {
        "A2" => "A2",
        "BL" | "SC" | "S1" => "S1",
        _ => "A1",
    };
    if !stats.no_ratio && stats.monlvl[3].is_none() {
        result.note("The selected monlvl damage ratio is unavailable.");
        return [0, 0];
    }
    let mut range = [0, 0];
    if let Some(a) = stats.attacks.iter().find(|a| a.mode == slot) {
        result.sources.push(format!("monstats {slot} damage and selected monlvl DM supply the owner's physical damage"));
        range = [a.min, a.max].map(|v| i64::from(v) * HP_UNIT);
    }
    range
}

/// A sole authored on-init bow uses the two-handed stat path. Scope this to rows that
/// establish a single equipment outcome and leave other inventory routes unresolved.
fn equipped_bow(result: &mut Damage, t: &Tables, mon: usize, level: i32) -> Option<FixedRange> {
    let id = t.monstats.get(mon, "Id");
    let eq = &t.mon_equip;
    let row = eq.find("monster", id)?;
    if (row + 1..eq.len()).any(|r| eq.get(r, "monster").eq_ignore_ascii_case(id)) ||
        !eq.flag(row, "oninit") || eq.int_opt(row, "level")? > level || eq.get(row, "loc1") != "rarm" ||
        !eq.has("loc2") || !eq.has("loc3") || !eq.get(row, "loc2").is_empty() || !eq.get(row, "loc3").is_empty() {
        return None;
    }
    let code = eq.get(row, "item1");
    let w = &t.weapons;
    let weapon = w.find("code", code)?;
    if !matches!(w.get(weapon, "type"), "bow" | "xbow") || !w.flag(weapon, "2handed") {
        return None;
    }
    let range = [w.int_opt(weapon, "2handmindam")?, w.int_opt(weapon, "2handmaxdam")?];
    let quality = eq.int_opt(row, "mod1")?;
    let name = t.item_name(code).unwrap_or_else(|| code.to_owned());
    result.sources.push(format!("monequip {id} oninit, {code} in rarm, mod1 {quality}. The legacy two-handed source path uses weapons {code} base damage."));
    result.variance = Some(match quality {
        6 => format!("{name} base damage before generated Rare affixes. Affixes can vary by spawn and item level."),
        4 => format!("{name} base damage before generated Magic affixes. Affixes can vary by spawn and item level."),
        _ => format!("{name} base damage before equipped item modifiers."),
    });
    Some(range.map(|v| i64::from(v) * HP_UNIT))
}

#[cfg(test)]
mod tests;
