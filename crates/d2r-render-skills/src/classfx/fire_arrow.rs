//! Amazon Fire Arrow 7 on the ordinary cast path (CL1.skill-7, classes).
//!
//! Before this module the skill ran only through the generic class table chain: the installed `firearrow` default
//! missile (cast visuals, `fireexplode` at the contact) was built at the press with no charge, and its unit hit
//! was one table fire roll (`DamageRule::Table`, the skill's `EMin`/`EMax` range at the table rank), with no bow
//! damage, no physical-to-fire conversion and no to-hit roll. The installed rows and the classic source give the
//! remaining behaviour, through the bow arrow machinery shared with Magic Arrow (`magic_arrow::{parse_bow,
//! parse_conversion, read_attacker, roll_arrow}`):
//!
//! - release and charge: `srvstfunc` 4 (`SKILLS_SrvSt04_Arrow_Bolt`, SkillAma.cpp 57-67) is only the ammo check at
//!   the start; there is no `srvdofunc`, so the classic default missile creation runs at the A1 do frame. As for Magic
//!   Arrow, the missile waits for the attack clip's release point, and the rank mana `(mana + (rank - 1) x lvlmana) <<
//!   manashift` (24, 0, 5; minmana 1: 3 mana at every rank) is checked and paid once there.
//! - damage, SOURCE (classic reference D2MOO 2eef3a65): `MISSILE_CalculateDamageData` (D2Common Missile.cpp 501-790)
//!   takes the skill's physical range (blank `MinDam`/`MaxDam` = 0) plus `SrcDam x weapon damage / 128` (SrcDam 128:
//!   the whole bow damage) with the weapon's `StrBonus`/`DexBonus` damage percent, and the skill's elemental range
//!   `SKILLS_GetMin/MaxElemDamage` (EType fire, `EMin` 1 / `EMax` 4 with the `EMinLev`/`EMaxLev` steps, HitShift 8)
//!   as the missile's fire. `MISSMODE_FillDamageParams` (MissMode.cpp 193) rolls physical (plus the percent) and fire
//!   separately; `MISSMODE_SrvDmg01_FireArrow_MagicArrow_ColdArrow` (MissMode.cpp 4418-4443) then moves
//!   `min(DmgCalc1, 100)` percent of the physical roll to the missile's `EType` fire (`MISSMODE_AddDamageValue` 488).
//!   One hit, ResDm on the physical part and ResFi on the fire part. The fire range is the shared table rule for this
//!   skill and missile (the same rank and synergy policy as every other table skill).
//! - DmgCalc1 `dl12`: HYPOTHESIS `dParam1 + (rank - 1) x dParam2` (3 + 2 per rank), the Magic Arrow reading.
//! - to hit (`MISSMODE_SrvDmgHitHandler`, MissMode.cpp 5183-5214): the row has `ToHit`, so a contact first rolls the
//!   to-hit with skills.txt `ToHit` 10 + `LevToHit` 9 per rank; a miss deals nothing and still removes the arrow.
//! - weapon: the ready mounted bow (`itypea1 miss`) armed at the accepted press (viewer HOOK, patch), as Magic Arrow.
//!
//! UNRESOLVED (listed, not ported): the `srvstfunc` 4 ammo check and the arrow use (`decquant` 1, no `noammo`): no
//! quiver or arrow quantity is tracked in this build, so the start check is not run (HOST); damage synergy
//! `EDmgSymPerCalc` (Exploding Arrow blvl x Param8 12 %) as in the shared table (0 under HOST POLICY); owner pierce
//! (`Pierce` row flag, no pierce stat); missile block; Enchant / item elemental bonus stats on the missile.
//! `D2R_FIRE_ARROW7=0` turns the release action, charge and the bow damage off (the generic table chain as before).
//!
//! CL1.skill-9: the shared [`roll_arrow`] carries the Amazon Critical Strike roll (physical doubled before the dl12
//! conversion; the skill fire roll is not doubled); a crit with fire damage keeps the fire hit class.
use super::magic_arrow::{parse_bow, parse_conversion, read_attacker, roll_arrow, Source};
use super::{int, sweep_on, Read};
use crate::map_units::{elem_index, roll_damage256, with_units, D2Seed, DamageRule, UnitHitResult, UnitId, UnitRegistry};
use crate::weaponcast::MountedWeaponStats;
use d2r_game::missile_collision::MissileRow;
use d2r_game::skills::Tsv;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, RwLock};

pub const ID: u32 = 7;
pub(crate) const NAME: &str = "Fire Arrow";
pub(crate) const MISSILE: &str = "firearrow";
pub(crate) const OFF_ENV: &str = "D2R_FIRE_ARROW7";
/// `SKILLS_SrvSt04_Arrow_Bolt`: the ammo check.
const ARROW_START: &str = "4";
type Row = BTreeMap<String, String>;

struct Session {
    weapon: Option<MountedWeaponStats>,
    seed: Option<D2Seed>,
}

static SOURCE: RwLock<Option<Arc<Source>>> = RwLock::new(None);
static SESSION: Mutex<Session> = Mutex::new(Session { weapon: None, seed: None });

/// Validate the installed Fire Arrow rows; `publish` makes the result the live source.
pub(super) fn install(read: Read, skill: &Row, publish: bool) -> Result<(), String> {
    let source = read_source(read, skill);
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Fire Arrow source lock poisoned")?;
        *live = None;
        return source.map(|source| *live = Some(Arc::new(source)));
    }
    source.map(|_| ())
}

fn text<'a>(row: &'a Row, key: &str) -> &'a str {
    row.get(key).map(|value| value.trim().trim_matches('"')).unwrap_or("")
}

fn read_source(read: Read, skill: &Row) -> Result<Source, String> {
    let mut source = parse_skill(skill)?;
    let missiles = Tsv::parse(&read(super::cast::MISSILES_TXT)?);
    let row = MissileRow::find(&missiles, MISSILE).ok_or("Fire Arrow missile missing")?;
    if !matches_row(&row) {
        return Err("Fire Arrow missile callbacks, contact or damage rule differ from the supported source".into());
    }
    let raw = missiles.rows.iter().find(|r| missiles.get(r, "Missile") == MISSILE).ok_or("Fire Arrow missile missing")?;
    source.set_conversion(parse_conversion(NAME, |key: &str| missiles.get(raw, key).trim().to_owned())?);
    read_attacker(read, &mut source)?;
    Ok(source)
}

/// The skills.txt part: identity, the arrow start function with the default missile creation, then the shared bow
/// columns.
fn parse_skill(skill: &Row) -> Result<Source, String> {
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Fire Arrow *Id".into());
    }
    for (key, value) in [("skill", NAME), ("charclass", "ama"), ("anim", "A1"), ("itypea1", "miss"), ("srvmissile", MISSILE), ("EType", "fire"), ("srvstfunc", ARROW_START)] {
        if text(skill, key) != value {
            return Err(format!("unsupported Fire Arrow {key}"));
        }
    }
    let set = |key: &str| !matches!(text(skill, key), "" | "0");
    if ["srvdofunc", "srvmissilea", "srvmissileb"].into_iter().any(set) {
        return Err("Fire Arrow no longer uses the default missile creation".into());
    }
    parse_bow(NAME, skill)
}

/// The supported installed `firearrow` row: straight movement, generic unit and wall contacts with a to-hit roll,
/// removal on the first contact, the SrvDmg01 conversion to fire and the `fireexplode` impact.
pub(crate) fn matches_row(row: &MissileRow) -> bool {
    row.id == 12
        && row.name == MISSILE
        && row.skill == NAME
        && (row.srv_do_func, row.clt_do_func, row.srv_hit_func, row.srv_dmg_func) == (1, 1, 0, 1)
        && row.collide_type == 3
        && row.collide_kill
        && row.to_hit
        && row.size == 1
        && row.accel == 0
        && row.etype == "fire"
        && row.explosion_missile == "fireexplode"
}

pub(crate) fn installed() -> bool {
    SOURCE.read().is_ok_and(|source| source.is_some())
}

/// The release build, its payment and the bow hit damage are on (installed rows; `D2R_FIRE_ARROW7=0` off).
pub fn on() -> bool {
    installed() && std::env::var(OFF_ENV).map_or(true, |value| value.trim() != "0")
}

fn source() -> Option<Arc<Source>> {
    SOURCE.read().ok()?.clone()
}

fn cast_rank() -> Option<i32> {
    with_units(|reg| reg.damage_tables().map(|tables| tables.level)).filter(|&rank| rank > 0)
}

/// The installed cast charge in 1/256 mana at the active skill rank.
pub(crate) fn release_cost256() -> Result<i32, &'static str> {
    let source = source().ok_or("Fire Arrow source unavailable")?;
    Ok(source.cost256(cast_rank().ok_or("Fire Arrow cast rank unavailable")?))
}

/// The ready mounted bow of an accepted Fire Arrow press.
pub fn arm(weapon: MountedWeaponStats) -> Result<(), &'static str> {
    if !on() {
        return Ok(());
    }
    if weapon.damage[0] <= 0 || weapon.damage[1] < weapon.damage[0] {
        return Err("Fire Arrow requires a bow with installed damage");
    }
    SESSION.lock().map_err(|_| "Fire Arrow session lock poisoned")?.weapon = Some(weapon);
    Ok(())
}

/// The skill's fire range at the table rank: the shared table rule for this skill and missile, element fire only.
fn fire_range256(registry: &UnitRegistry) -> Result<[i32; 2], String> {
    let tables = registry.damage_tables().ok_or("damage tables unavailable")?;
    match tables.rule(NAME, Some(MISSILE)) {
        DamageRule::Table { elem, range256, .. } if Some(elem) == elem_index("fire") => Ok(range256),
        other => Err(format!("fire range not a fire table rule ({other:?})")),
    }
}

/// The Fire Arrow unit hit. None for every other missile.
pub(crate) fn unit_hit(registry: &mut UnitRegistry, unit: UnitId, skill: &str, missile: &str) -> Option<bool> {
    if (skill, missile) != (NAME, MISSILE) || !on() {
        return None;
    }
    let withheld = |reason: &str| {
        println!("906 classes Fire Arrow hit WITHHELD ({reason})");
        Some(false)
    };
    let Some(source) = source() else { return withheld("source unavailable") };
    let Ok(mut session) = SESSION.lock() else { return withheld("session lock poisoned") };
    let Some(weapon) = session.weapon.clone() else { return withheld("no armed bow") };
    let Some(rank) = registry.damage_tables().map(|tables| tables.level).filter(|&rank| rank > 0) else {
        return withheld("damage tables unavailable");
    };
    let fire_range = match fire_range256(registry) {
        Ok(range) => range,
        Err(reason) => return withheld(&reason),
    };
    // MISSILE_AddStatsToDamage joins the hero's Enchant fire (Param3 ranged percent,
    // attacker mastery, SrcDam) to the missile's fire range before its one fire roll.
    let enchant_range = registry.enchant_missile_fire(NAME, MISSILE);
    let fire_range = enchant_range.map_or(fire_range, |extra| [fire_range[0].saturating_add(extra[0]), fire_range[1].saturating_add(extra[1])]);
    let Some(before) = registry.unit(unit).map(|target| target.hp256) else { return Some(false) };
    let seed = session.seed.get_or_insert_with(|| D2Seed::for_unit(u64::from(ID), 0));
    let roll = match roll_arrow(registry, unit, &source, &weapon, rank, seed) {
        Ok(Some(roll)) => roll,
        Ok(None) => return Some(false),
        Err(reason) => return withheld(reason),
    };
    let fire_roll = if roll.landed { roll_damage256(seed, fire_range) } else { 0 };
    let fire = fire_roll.saturating_add(roll.moved256);
    let result = roll.landed.then(|| registry.damage_physical_fire(unit, NAME, Some(MISSILE), roll.physical256, fire));
    super::critical_strike::mark_hit(registry, unit, roll.critical);
    if sweep_on() {
        println!("906 classes Fire Arrow hit {}", serde_json::json!({
            "unit": unit, "rank": rank, "equipped": weapon.code, "chance": roll.chance, "landed": roll.landed,
            "range256": roll.range256, "roll256": roll.roll256, "damage_percent": source.damage_percent(&weapon),
            "convert_pct": source.convert_pct(rank), "critical": roll.critical, "physical256": roll.physical256, "fire_range256": fire_range,
            "fire_roll256": fire_roll, "converted256": roll.moved256, "fire256": fire,
            "enchant_fire_range256": enchant_range, "enchant_to_hit_pct": registry.enchant_to_hit_pct(),
            "result": format!("{result:?}"), "before256": before, "after256": registry.unit(unit).map(|u| u.hp256),
        }));
    }
    Some(result.is_some_and(|result| result != UnitHitResult::NoUnit))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthetic rows in the installed column layout (no game data).
    fn skill_row() -> Row {
        [
            ("*Id", "7"), ("skill", "Fire Arrow"), ("charclass", "ama"), ("anim", "A1"), ("itypea1", "miss"),
            ("srvstfunc", "4"), ("srvmissile", "firearrow"), ("EType", "fire"), ("decquant", "1"), ("mana", "24"),
            ("lvlmana", "0"), ("manashift", "5"), ("minmana", "1"), ("ToHit", "10"), ("LevToHit", "9"),
            ("HitShift", "8"), ("SrcDam", "128"), ("EMin", "1"), ("EMax", "4"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
    }

    fn bow(min: i32, max: i32) -> MountedWeaponStats {
        MountedWeaponStats {
            code: "sbw".into(), item_type: "bow".into(), family: "bow".into(), damage: [min, max],
            str_bonus: 0, dex_bonus: 0, range_adder: 0,
        }
    }

    #[test]
    fn skill_row_cost_bow_range_and_to_hit() {
        let mut source = parse_skill(&skill_row()).unwrap();
        assert_eq!(source.cost256(1), 3 << 8, "3 mana");
        assert_eq!(source.cost256(20), 3 << 8, "lvlmana 0");
        assert_eq!(source.physical256(&bow(1, 4), 1), [1 << 8, 4 << 8], "no skill physical: the whole bow");
        assert_eq!(source.physical256(&bow(1, 4), 20), [1 << 8, 4 << 8]);
        assert_eq!((source.to_hit_pct(1), source.to_hit_pct(20)), (10, 181));
        source.set_conversion(parse_conversion(NAME, |key: &str| match key {
            "DmgCalc1" => "dl12".into(),
            "dParam1" => "3".into(),
            "dParam2" => "2".into(),
            _ => String::new(),
        }).unwrap());
        assert_eq!((source.convert_pct(1), source.convert_pct(20)), (3, 41));
        // 10 hit points, 41 % moved to fire.
        assert_eq!(super::super::magic_arrow::split256(10 << 8, 0, 41), (2560 - 1049, 1049));
    }

    #[test]
    fn rows_outside_the_arrow_route_are_refused() {
        for (key, value) in [("srvstfunc", ""), ("srvdofunc", "1"), ("EType", "mag"), ("itypea1", "mele"), ("itypeb1", "bow"), ("SrcDam", "0")] {
            let mut row = skill_row();
            row.insert(key.into(), value.into());
            assert!(parse_skill(&row).is_err(), "{key} {value}");
        }
    }
}
