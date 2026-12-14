//! Amazon Magic Arrow 6 on the ordinary cast path (CL1.skill-6, classes).
//!
//! Before this module the skill ran only through the generic class table chain: the installed `magicarrow` default
//! missile (approved cast visuals, the `safe_arrow` program, `teethexplode` at the contact) was built at the press
//! with no charge, and its unit hit took the AUTHORED 1 damage (`DamageRule::Unresolved`: skills.txt `EType` is
//! empty and there are no `EMin` columns). The installed rows and the classic source give the remaining behaviour:
//!
//! - release and charge: no `srvstfunc` / `srvdofunc`, so the classic default missile creation runs at the A1 do frame.
//!   As for Fire Bolt (CL1.skill-36), the missile waits for the Amazon attack clip's release point even from idle, and
//!   the rank mana `(mana + (rank - 1) x lvlmana) << manashift` (12, -1, 5; minmana 0: 1.5 mana at rank 1, none from
//!   rank 13) is checked and paid once there. A refused release creates no missile (cast hooks in classfx).
//! - damage, SOURCE (classic reference D2MOO 2eef3a65): the missile row names the skill, so
//!   `MISSILE_CalculateDamageData` (D2Common Missile.cpp 501-760) takes the skill's physical range
//!   `(MinDam + SKILLS_CalculateDamageBonusByLevel(MinLevDam1..5)) << HitShift` (1, 1 per rank, HitShift 8: 1 + (rank
//!   - 1) hit points) plus `SrcDam x weapon damage / 128` (SrcDam 128: the whole bow damage), and the weapon's
//!   `StrBonus x str / 100 + DexBonus x dex / 100` as damage percent. `MISSMODE_FillDamageParams` (MissMode.cpp) rolls
//!   the physical value once and adds the percent. `MISSMODE_SrvDmg01_FireArrow_MagicArrow_ColdArrow` (MissMode.cpp
//!   4418-4443) then moves `min(DmgCalc1, 100)` percent of that roll to the missile's `EType` (`mag`):
//!   `MISSMODE_AddDamageValue` (MissMode.cpp 488). Both parts go into one hit with their own resistances (ResDm,
//!   ResMa).
//! - DmgCalc1 `dl12`: HYPOTHESIS `dParam1 + (rank - 1) x dParam2` (5 + 2 per rank), the linear `lnXY` form on the
//!   missile's dParam columns, as the bestiary damage panel reads it; the missile formula compiler is not in the
//!   pinned source.
//! - to hit, SOURCE (`MISSMODE_SrvDmgHitHandler`, MissMode.cpp 5183-5214): the row has `ToHit`, so a contact first
//!   rolls `SUNITDMG_IsHitSuccessful` with the missile's to-hit bonus (skills.txt `ToHit` 10 + `LevToHit` 9 per rank,
//!   percent of the attack rating). A miss deals nothing and still removes the arrow (return 2, CollideKill). The
//!   attack rating is the Poison Dagger reading of the class base (`5 x dex - 35 + ToHitFactor`, charstats).
//! - weapon: the cast needs the ready mounted starter bow (`itypea1 miss`, the classes equipment selection). Its
//!   weapons.txt `mindam` / `maxdam`, `StrBonus` / `DexBonus` are armed at the accepted press (viewer HOOK, patch) and
//!   read at the hit. HOST: the classic missile keeps the damage of its creation; a weapon change while an arrow
//!   flies is not tracked.
//!
//! UNRESOLVED (listed, not ported): a monster block against missiles; owner pierce (`Pierce` row flag needs the
//! owner's pierce stat, none in this build: no pass-through); the client `teethexplode` on a miss (ClientCol dispatch
//! is the client's own collision, kept as before); wield type 2 secondary damage (bows read `mindam` / `maxdam`).
//! `D2R_MAGIC_ARROW6=0` turns the release action, charge and damage off (the generic table chain as before).
//!
//! CL1.skill-9: [`roll_arrow`] takes the Amazon Critical Strike creation roll before the to-hit roll and doubles the
//! physical after its damage percent, before the dl12 conversion (`critical_strike`, `D2R_CRITICAL_STRIKE9=0` off).
use super::transformed_melee::{defend, Defense, ManaCost};
use super::{int, sweep_on, tsv_rows, Read};
use crate::map_player_hit::{chance_to_hit, player_level, roll_to_hit};
use crate::map_units::{level_bonus, roll_damage256, with_units, D2Seed, UnitHitResult, UnitId, UnitRegistry};
use crate::weaponcast::MountedWeaponStats;
use d2r_game::missile_collision::MissileRow;
use d2r_game::skills::Tsv;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, RwLock};

pub const ID: u32 = 6;
pub(crate) const NAME: &str = "Magic Arrow";
pub(crate) const MISSILE: &str = "magicarrow";
pub(crate) const OFF_ENV: &str = "D2R_MAGIC_ARROW6";
const CHARSTATS: &str = "data/global/excel/charstats.txt";
type Row = BTreeMap<String, String>;

/// The bow arrow source shared by the Amazon arrow skills (CL1.skill-6 Magic Arrow, CL1.skill-7 Fire Arrow).
pub(super) struct Source {
    mana: ManaCost,
    /// skills.txt `SrcDam` (128 = the whole weapon damage).
    src_dam: i32,
    /// skills.txt `HitShift` and `MinDam` / `MaxDam` with their five `*LevDam` steps.
    shift: u32,
    base: [i32; 2],
    tiers: [[i32; 5]; 2],
    /// skills.txt `ToHit` / `LevToHit` (percent of the attack rating).
    to_hit: [i32; 2],
    /// missiles.txt `dParam1` / `dParam2` of `DmgCalc1` `dl12`.
    convert: [i32; 2],
    strength: i32,
    dexterity: i32,
    base_attack: i32,
    defense: BTreeMap<String, Defense>,
}

struct Session {
    weapon: Option<MountedWeaponStats>,
    seed: Option<D2Seed>,
}

static SOURCE: RwLock<Option<Arc<Source>>> = RwLock::new(None);
static SESSION: Mutex<Session> = Mutex::new(Session { weapon: None, seed: None });

/// Validate the installed Magic Arrow rows; `publish` makes the result the live source.
pub(super) fn install(read: Read, skill: &Row, publish: bool) -> Result<(), String> {
    let source = read_source(read, skill);
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Magic Arrow source lock poisoned")?;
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
    let row = MissileRow::find(&missiles, MISSILE).ok_or("Magic Arrow missile missing")?;
    if !matches_row(&row) {
        return Err("Magic Arrow missile callbacks, contact or damage rule differ from the supported source".into());
    }
    let raw = missiles.rows.iter().find(|r| missiles.get(r, "Missile") == MISSILE).ok_or("Magic Arrow missile missing")?;
    source.convert = parse_conversion(NAME, |key: &str| missiles.get(raw, key).trim().to_owned())?;
    read_attacker(read, &mut source)?;
    Ok(source)
}

/// The Amazon base strength, dexterity and attack rating (charstats) and the monster defense table, shared by the
/// arrow skills.
pub(super) fn read_attacker(read: Read, source: &mut Source) -> Result<(), String> {
    let stats = tsv_rows(&read(CHARSTATS)?);
    let amazon = stats.iter().find(|row| text(row, "class") == "Amazon").ok_or("Amazon charstats missing")?;
    source.strength = int(amazon, "str").ok_or("Amazon base strength missing")?;
    source.dexterity = int(amazon, "dex").ok_or("Amazon base dexterity missing")?;
    source.base_attack = 5 * source.dexterity - 35 + int(amazon, "ToHitFactor").ok_or("Amazon ToHitFactor missing")?;
    let monsters = tsv_rows(&read("data/global/excel/monstats.txt")?);
    let levels = tsv_rows(&read("data/global/excel/monlvl.txt")?);
    source.defense = defend(&monsters, &levels);
    Ok(())
}

/// The skills.txt part: identity, default missile creation, bow requirement, cost, physical range and to-hit bonus.
fn parse_skill(skill: &Row) -> Result<Source, String> {
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Magic Arrow *Id".into());
    }
    for (key, value) in [("skill", NAME), ("charclass", "ama"), ("anim", "A1"), ("itypea1", "miss"), ("srvmissile", MISSILE), ("EType", ""), ("noammo", "1")] {
        if text(skill, key) != value {
            return Err(format!("unsupported Magic Arrow {key}"));
        }
    }
    // The classic default missile creation: no server start or do function, no extra missiles, one weapon type.
    let set = |key: &str| !matches!(text(skill, key), "" | "0");
    if ["srvstfunc", "srvdofunc", "srvmissilea", "srvmissileb"].into_iter().any(set) {
        return Err("Magic Arrow no longer uses the default missile creation".into());
    }
    parse_bow(NAME, skill)
}

/// The shared bow part of an arrow skill row: one bow weapon type, cost, `SrcDam`, the skill physical range (blank
/// `MinDam` / `MaxDam` = 0, as the classic table loader) and the to-hit bonus. Identity and start/do functions are
/// checked by the caller.
pub(super) fn parse_bow(label: &str, skill: &Row) -> Result<Source, String> {
    if ["itypea2", "itypea3", "etypea1", "etypea2", "itypeb1", "itypeb2", "itypeb3", "etypeb1", "etypeb2"].into_iter().any(|key| !text(skill, key).is_empty()) {
        return Err(format!("{label} weapon requirement differs from the single bow type"));
    }
    let required = |key: &str| int(skill, key).ok_or_else(|| format!("{label} missing {key}"));
    let src_dam = required("SrcDam")?;
    if !(1..=255).contains(&src_dam) {
        return Err(format!("{label} SrcDam out of range"));
    }
    let shift = u32::try_from(required("HitShift")?).ok().filter(|shift| *shift <= 8).ok_or_else(|| format!("{label} HitShift"))?;
    let base = [int(skill, "MinDam").unwrap_or(0), int(skill, "MaxDam").unwrap_or(0)];
    if base[0] < 0 || base[0] > base[1] {
        return Err(format!("{label} physical range is invalid"));
    }
    let tiers = ["MinLevDam", "MaxLevDam"].map(|prefix| std::array::from_fn(|i| int(skill, &format!("{prefix}{}", i + 1)).unwrap_or(0)));
    Ok(Source {
        mana: ManaCost::parse(skill)?,
        src_dam,
        shift,
        base,
        tiers,
        to_hit: [required("ToHit")?, int(skill, "LevToHit").unwrap_or(0)],
        convert: [0, 0],
        strength: 0,
        dexterity: 0,
        base_attack: 0,
        defense: BTreeMap::new(),
    })
}

/// missiles.txt `DmgCalc1` `dl12` with its two parameters; no half source damage for two-handed weapons.
pub(super) fn parse_conversion(label: &str, get: impl Fn(&str) -> String) -> Result<[i32; 2], String> {
    if get("DmgCalc1") != "dl12" {
        return Err(format!("{label} DmgCalc1 is no longer dl12"));
    }
    if !matches!(get("Half2HSrc").as_str(), "" | "0") {
        return Err(format!("{label} halves the source damage for two-handed weapons (not ported)"));
    }
    let number = |key: &str| get(key).parse::<i32>().map_err(|_| format!("{label} {key} missing"));
    Ok([number("dParam1")?, number("dParam2")?])
}

/// The supported installed `magicarrow` row: straight movement, generic unit and wall contacts with a to-hit roll,
/// removal on the first contact, the SrvDmg01 conversion to magic and the `teethexplode` impact.
pub(crate) fn matches_row(row: &MissileRow) -> bool {
    row.id == 27
        && row.name == MISSILE
        && row.skill == NAME
        && (row.srv_do_func, row.clt_do_func, row.srv_hit_func, row.srv_dmg_func) == (1, 1, 0, 1)
        && row.collide_type == 3
        && row.collide_kill
        && row.to_hit
        && row.size == 1
        && row.accel == 0
        && row.etype == "mag"
        && row.explosion_missile == "teethexplode"
}

pub(crate) fn installed() -> bool {
    SOURCE.read().is_ok_and(|source| source.is_some())
}

/// The release build, its payment and the hit damage are on (installed rows, no off switch).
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
    let source = source().ok_or("Magic Arrow source unavailable")?;
    Ok(source.mana.cost256(cast_rank().ok_or("Magic Arrow cast rank unavailable")?))
}

/// The ready mounted bow of an accepted Magic Arrow press.
pub fn arm(weapon: MountedWeaponStats) -> Result<(), &'static str> {
    if !on() {
        return Ok(());
    }
    if weapon.damage[0] <= 0 || weapon.damage[1] < weapon.damage[0] {
        return Err("Magic Arrow requires a bow with installed damage");
    }
    SESSION.lock().map_err(|_| "Magic Arrow session lock poisoned")?.weapon = Some(weapon);
    Ok(())
}

impl Source {
    /// The installed cast charge in 1/256 mana at `rank`.
    pub(super) fn cost256(&self, rank: i32) -> i32 {
        self.mana.cost256(rank)
    }

    pub(super) fn set_conversion(&mut self, convert: [i32; 2]) {
        self.convert = convert;
    }

    /// The missile's physical range in 1/256 hit points at `rank` (before the damage percent).
    pub(super) fn physical256(&self, weapon: &MountedWeaponStats, rank: i32) -> [i32; 2] {
        std::array::from_fn(|i| {
            let skill = (self.base[i] + level_bonus(rank, self.tiers[i])) << self.shift;
            let source = (i64::from(self.src_dam) * (i64::from(weapon.damage[i]) << 8) / 128) as i32;
            skill.saturating_add(source)
        })
    }

    /// The weapon's strength and dexterity bonus as damage percent (separate integer divisions, as the source).
    pub(super) fn damage_percent(&self, weapon: &MountedWeaponStats) -> i32 {
        weapon.str_bonus * self.strength / 100 + weapon.dex_bonus * self.dexterity / 100
    }

    /// `dl12` at `rank`, at most 100 (SrvDmg01 `std::min`); 0 or less converts nothing.
    pub(super) fn convert_pct(&self, rank: i32) -> i32 {
        (self.convert[0] + (rank - 1) * self.convert[1]).min(100)
    }

    pub(super) fn to_hit_pct(&self, rank: i32) -> i32 {
        self.to_hit[0] + (rank - 1) * self.to_hit[1]
    }
}

/// One rolled physical value with its damage percent, split by SrvDmg01: (physical, magic) in 1/256 hit points.
pub(super) fn split256(physical: i32, percent: i32, convert_pct: i32) -> (i32, i32) {
    let physical = physical.saturating_add((i64::from(percent.max(-90)) * i64::from(physical) / 100) as i32);
    if convert_pct <= 0 {
        return (physical, 0);
    }
    let moved = ((i64::from(physical) * i64::from(convert_pct) / 100) as i32).min(physical);
    (physical - moved, moved)
}

/// The Magic Arrow unit hit. None for every other missile.
pub(crate) fn unit_hit(registry: &mut UnitRegistry, unit: UnitId, skill: &str, missile: &str) -> Option<bool> {
    if (skill, missile) != (NAME, MISSILE) || !on() {
        return None;
    }
    let withheld = |reason: &str| {
        println!("906 classes Magic Arrow hit WITHHELD ({reason})");
        Some(false)
    };
    let Some(source) = source() else { return withheld("source unavailable") };
    let Ok(mut session) = SESSION.lock() else { return withheld("session lock poisoned") };
    let Some(weapon) = session.weapon.clone() else { return withheld("no armed bow") };
    let Some(rank) = registry.damage_tables().map(|tables| tables.level).filter(|&rank| rank > 0) else {
        return withheld("damage tables unavailable");
    };
    let Some(before) = registry.unit(unit).map(|target| target.hp256) else { return Some(false) };
    // The hero's Enchant fire on the arrow (MISSILE_AddStatsToDamage), rolled once
    // after the arrow's own rolls as the hit's fire part; no roll without an active state.
    let enchant_range = registry.enchant_missile_fire(NAME, MISSILE);
    let seed = session.seed.get_or_insert_with(|| D2Seed::for_unit(u64::from(ID), 0));
    let roll = match roll_arrow(registry, unit, &source, &weapon, rank, seed) {
        Ok(Some(roll)) => roll,
        Ok(None) => return Some(false),
        Err(reason) => return withheld(reason),
    };
    let enchant_fire = match enchant_range {
        Some(range) if roll.landed => roll_damage256(seed, range),
        _ => 0,
    };
    let result = roll.landed
        .then(|| registry.damage_physical_magic_fire(unit, NAME, Some(MISSILE), roll.physical256, roll.moved256, enchant_fire));
    super::critical_strike::mark_hit(registry, unit, roll.critical);
    if sweep_on() {
        println!("906 classes Magic Arrow hit {}", serde_json::json!({
            "unit": unit, "rank": rank, "equipped": weapon.code, "chance": roll.chance, "landed": roll.landed,
            "range256": roll.range256, "roll256": roll.roll256, "damage_percent": source.damage_percent(&weapon),
            "convert_pct": source.convert_pct(rank), "critical": roll.critical, "physical256": roll.physical256, "magic256": roll.moved256,
            "enchant_fire_range256": enchant_range, "enchant_fire256": enchant_fire, "enchant_to_hit_pct": registry.enchant_to_hit_pct(),
            "result": format!("{result:?}"), "before256": before, "after256": registry.unit(unit).map(|u| u.hp256),
        }));
    }
    Some(result.is_some_and(|result| result != UnitHitResult::NoUnit))
}

/// One arrow contact before delivery: the to-hit roll (`MISSMODE_SrvDmgHitHandler`), then on a hit the physical
/// roll with the damage percent split by SrvDmg01 (`moved256` goes to the missile's `EType`). All zero on a miss.
pub(super) struct ArrowRoll {
    pub(super) chance: i32,
    pub(super) landed: bool,
    pub(super) range256: [i32; 2],
    pub(super) roll256: i32,
    pub(super) physical256: i32,
    pub(super) moved256: i32,
    /// CL1.skill-9: a landed arrow whose Critical Strike roll succeeded (physical doubled).
    pub(super) critical: bool,
}

/// The shared arrow contact roll. `Ok(None)`: the unit is gone; `Err`: the target's defense is not resolved.
pub(super) fn roll_arrow(registry: &UnitRegistry, unit: UnitId, source: &Source, weapon: &MountedWeaponStats,
    rank: i32, seed: &mut D2Seed) -> Result<Option<ArrowRoll>, &'static str>
{
    let Some(target) = registry.unit(unit) else { return Ok(None) };
    let Some(defense) = source.defense.get(&target.monstats) else { return Err("target defense unresolved") };
    let armor = registry.battle_cry_defense(unit, defense.armor);
    // CL1.skill-9: the missile creation roll (MISSILE_HasBonusStats) comes before the hit handler's to-hit roll.
    let critical = super::critical_strike::arrow_roll(seed);
    // SUNITDMG_IsHitSuccessful adds the attacker's item_tohit_percent (Enchant's
    // toht while the state is on) to the missile's ToHit percent.
    let to_hit_pct = source.to_hit_pct(rank).saturating_add(registry.enchant_to_hit_pct());
    let chance = chance_to_hit(source.base_attack, to_hit_pct, armor, player_level(), defense.level);
    let landed = roll_to_hit(seed, chance);
    let range256 = source.physical256(weapon, rank);
    let (roll256, physical256, moved256) = if landed {
        let roll = roll_damage256(seed, range256);
        let physical = super::critical_strike::physical256(roll, source.damage_percent(weapon), critical);
        let (physical, moved) = split256(physical, 0, source.convert_pct(rank));
        (roll, physical, moved)
    } else {
        (0, 0, 0)
    };
    Ok(Some(ArrowRoll { chance, landed, range256, roll256, physical256, moved256, critical: landed && critical }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthetic rows in the installed column layout (no game data).
    fn skill_row() -> Row {
        [
            ("*Id", "6"), ("skill", "Magic Arrow"), ("charclass", "ama"), ("anim", "A1"), ("itypea1", "miss"),
            ("srvmissile", "magicarrow"), ("EType", ""), ("noammo", "1"), ("mana", "12"), ("lvlmana", "-1"),
            ("manashift", "5"), ("minmana", "0"), ("ToHit", "10"), ("LevToHit", "9"), ("HitShift", "8"),
            ("SrcDam", "128"), ("MinDam", "1"), ("MaxDam", "1"), ("MinLevDam1", "1"), ("MinLevDam2", "1"),
            ("MinLevDam3", "1"), ("MinLevDam4", "1"), ("MinLevDam5", "1"), ("MaxLevDam1", "1"), ("MaxLevDam2", "1"),
            ("MaxLevDam3", "1"), ("MaxLevDam4", "1"), ("MaxLevDam5", "1"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
    }

    fn bow(min: i32, max: i32, dex_bonus: i32) -> MountedWeaponStats {
        MountedWeaponStats {
            code: "sbw".into(), item_type: "bow".into(), family: "bow".into(), damage: [min, max],
            str_bonus: 0, dex_bonus, range_adder: 0,
        }
    }

    #[test]
    fn skill_row_cost_physical_range_and_to_hit_follow_the_rank() {
        let mut source = parse_skill(&skill_row()).unwrap();
        source.dexterity = 25;
        assert_eq!(source.mana.cost256(1), 384, "1.5 mana at rank 1");
        assert_eq!(source.mana.cost256(12), 32);
        assert_eq!(source.mana.cost256(13), 0, "free from rank 13 (minmana 0)");
        let short_bow = bow(1, 4, 100);
        assert_eq!(source.physical256(&short_bow, 1), [2 << 8, 5 << 8], "1 skill damage + the whole bow");
        assert_eq!(source.physical256(&short_bow, 20), [21 << 8, 24 << 8], "19 rank steps");
        assert_eq!(source.damage_percent(&short_bow), 25);
        assert_eq!(source.to_hit_pct(1), 10);
        assert_eq!(source.to_hit_pct(20), 181);
        let mut half = skill_row();
        half.insert("SrcDam".into(), "64".into());
        assert_eq!(parse_skill(&half).unwrap().physical256(&short_bow, 1), [(1 << 8) + 128, (1 << 8) + 512]);
    }

    #[test]
    fn rows_outside_the_default_bow_route_are_refused() {
        for (key, value) in [("srvdofunc", "1"), ("itypea1", "mele"), ("EType", "mag"), ("itypeb1", "bow"), ("SrcDam", "0")] {
            let mut row = skill_row();
            row.insert(key.into(), value.into());
            assert!(parse_skill(&row).is_err(), "{key} {value}");
        }
    }

    #[test]
    fn dl12_moves_part_of_the_rolled_physical_to_magic() {
        let get = |pairs: &'static [(&'static str, &'static str)]| move |key: &str| pairs.iter().find(|(k, _)| *k == key).map_or(String::new(), |(_, v)| v.to_string());
        let convert = parse_conversion(NAME, get(&[("DmgCalc1", "dl12"), ("dParam1", "5"), ("dParam2", "2")])).unwrap();
        assert_eq!(convert, [5, 2]);
        assert!(parse_conversion(NAME, get(&[("DmgCalc1", "dl12"), ("dParam1", "5"), ("dParam2", "2"), ("Half2HSrc", "1")])).is_err());
        assert!(parse_conversion(NAME, get(&[("DmgCalc1", "ln12"), ("dParam1", "5"), ("dParam2", "2")])).is_err());
        let mut source = parse_skill(&skill_row()).unwrap();
        source.convert = convert;
        assert_eq!(source.convert_pct(1), 5);
        assert_eq!(source.convert_pct(20), 43);
        assert_eq!(source.convert_pct(60), 100, "SrvDmg01 caps at 100");
        // 10 hit points, +25 %: 12.5, 43 % of it magic.
        assert_eq!(split256(10 << 8, 25, 43), (3200 - 1376, 1376));
        assert_eq!(split256(10 << 8, 0, 0), (10 << 8, 0));
        assert_eq!(split256(10 << 8, 0, 100), (0, 10 << 8));
    }

    /// CL1.skill-9: SrvDmg01 moves its share of the doubled physical; without a crit the split is the one before.
    #[test]
    fn a_critical_arrow_doubles_the_physical_before_the_dl12_split() {
        use super::super::critical_strike::physical256;
        assert_eq!(split256(physical256(10 << 8, 0, true), 0, 41), (5120 - 2099, 2099));
        assert_eq!(split256(physical256(10 << 8, 25, true), 0, 43), (6400 - 2752, 2752), "+25 % then x2, 43 % magic");
        for (roll, percent, convert) in [(256, 0, 0), (777, 35, 41), (5000, -120, 100), (1, 300, 7), (9999, 15, 0)] {
            assert_eq!(split256(physical256(roll, percent, false), 0, convert), split256(roll, percent, convert), "{roll} {percent} {convert}");
        }
    }
}
