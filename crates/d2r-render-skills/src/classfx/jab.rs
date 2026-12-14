//! CL1.skill-10: ordinary Amazon Jab with the mounted spear, three melee hits per press.
//!
//! SOURCE (classic reference D2MOO 2eef3a65):
//! - SkillAma.cpp 71-79 `SKILLS_SrvSt05_Jab`: the skill starts only on a target unit (TargetableOnly press).
//! - SkillAma.cpp 438-484 `SKILLS_SrvDo007_Jab`, run on every MELEE_ATTACK event of the sequence: to-hit with the
//!   skill's ToHit / LevToHit percent (`SKILLS_GetToHitFactor`), and on a successful hit `dwEnDmgPct` = calc1 (ln34:
//!   Param3 + (rank - 1) * Param4), no conversion (EType empty), SrcDam 128.
//! - SUnitDmg.cpp 151-249 `SUNITDMG_ApplyDamageBonuses`: the two-handed wield takes the secondary (2handmindam)
//!   damage, a total min below 1 becomes 256 and a max at or below it min + 256; the percent is dwEnDmgPct +
//!   str * StrBonus / 100 + dex * DexBonus / 100 (no mastery), at least -90, added to min and max; the hit is
//!   min + one limited roll of the attacker seed.
//! - SUnitDmg.cpp 323-355: then weapon mastery (0 here, no roll), then Critical Strike (`chance > 0 && roll % 100 <
//!   chance`, x2), then deadly strike (0, no roll).
//! - SequenceTbls.cpp `gPlayerWeaponsSequenceJab` with weapon index 1 = 1HT (18 points, MELEE_ATTACK at 3, 9, 15)
//!   and index 2 = 2HT (21 points, at 3, 10, 17) (`gWeaponIndexToClassMap`); `DATATBLS_ComputeSequenceAnimation`
//!   reports the event of every point crossed, so point p fires on the first tick k with k * speed >= p * 256.
//! - Units.cpp 1403-1486 `UNITS_UpdateAttackAnimRateAndVelocity` (UseAttackRate 1): rate = attackrate (player 100,
//!   PlayerStats.cpp 59) - weapon speed (the item's attackrate is -speed, as ground_item/loot.rs) - 30 in
//!   PLRMODE_SEQUENCE, clamped 15..175; speed = rate * base / 100.
//!
//! HOST POLICY / UNRESOLVED (listed in the receipt):
//! - The host checks and pays mana once at the first hit point. Without the
//!   mana, AttackNoMana turns the press into a normal attack: one hit with no skill to-hit or damage percent, the
//!   other two events are dropped (the Jab clip keeps playing; the classic A1 swing is not substituted).
//! - The installed Amazon A1 AnimData record supplies base speed for the sequence's installed seqtrans=A1.
//! - The D2R clip plays at its own length; a weapon whose third classic hit falls after the clip end is refused.
//! - Durability drain (SUNITDMG_DrainItemDurability) and the per-swing PLAY_SOUND events are not modelled.
//! - Each release rechecks the same hostile and its reach, including collision (SUNITDMG_GetResultFlags).
use super::battle_cry::text;
use super::critical_strike;
use super::transformed_melee::{Defense, defend};
use super::{Read, int, sweep_on, tsv_rows};
use crate::corpse::{LivingHandle, pressed_living, resolve_living};
use crate::map_monsters::{MASK_PLAYER_FLYING, units_test_collision};
use crate::map_particles::castapi::{
    collision,
    diabskills::{ANIMDATA, read_animdata, event_tick},
};
use crate::map_particles::diablo::CLASSIC_HZ;
use crate::map_player_hit::{chance_to_hit, player_level, roll_to_hit, spend_player_mana};
use crate::map_units::{
    D2Seed, PLAYER_SIZE, Unit, UnitRegistry, apply_ratio, in_melee_range, with_units,
};
use crate::weaponcast::MountedWeaponStats;
use d2r_game::{path::cell_of, walkability::CollisionGrid};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

pub const ID: u32 = 10;
const NAME: &str = "Jab";
/// `D2R_JAB10=0` turns the hits off (the clip still plays, as before).
pub const OFF_ENV: &str = "D2R_JAB10";
/// SequenceTbls.cpp `gPlayerWeaponsSequenceJab`: (weapon class, sequence points, MELEE_ATTACK points).
const SEQUENCES: [(&str, [u32; 3]); 2] = [("1ht", [3, 9, 15]), ("2ht", [3, 10, 17])];
/// PlayerStats.cpp 59: a player's base attackrate.
const PLAYER_ATTACK_RATE: i32 = 100;
/// Units.cpp 1451: the PLRMODE_SEQUENCE rate penalty.
const SEQUENCE_RATE_PENALTY: i32 = 30;
type Row = BTreeMap<String, String>;

static SOURCE: Mutex<Option<Arc<Source>>> = Mutex::new(None);
static SESSION: Mutex<Session> = Mutex::new(Session { pending: None, seed: None });

/// One installed weapons.txt row that may carry Jab (its type is a spear by itemtypes.txt).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Weapon {
    code: String,
    wclass: String,
    damage: [i32; 2],
    speed: i32,
    str_bonus: i32,
    dex_bonus: i32,
}

struct Source {
    skill: Row,
    strength: i32,
    dexterity: i32,
    base_attack: i32,
    to_hit: [i32; 2],
    damage_pct: [i32; 2],
    base_speed: BTreeMap<String, u32>,
    weapons: BTreeMap<String, Weapon>,
    defense: BTreeMap<String, Defense>,
    shields: BTreeSet<String>,
}

struct Pending {
    action: String,
    next: usize,
    paid: Option<bool>,
    strike: Strike,
}

struct Session {
    pending: Option<Pending>,
    seed: Option<D2Seed>,
}

pub struct Strike {
    source: Arc<Source>,
    target: LivingHandle,
    weapon: Weapon,
    range_adder: u32,
    grid: Arc<CollisionGrid>,
    due: [u32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Contact {
    OutOfReach,
    Miss,
    Block,
    Hit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Swing {
    contact: Contact,
    critical: bool,
    damage256: i32,
}

/// The installed row must be the classic Jab route.
fn check_row(skill: &Row) -> Result<(), String> {
    let fields = [
        ("skill", NAME),
        ("charclass", "ama"),
        ("anim", "SQ"),
        ("seqtrans", "A1"),
        ("seqnum", "1"),
        ("itypea1", "spea"),
        ("srvstfunc", "5"),
        ("srvdofunc", "7"),
        ("UseAttackRate", "1"),
        ("AttackNoMana", "1"),
        ("TargetableOnly", "1"),
        ("SrcDam", "128"),
        ("EType", ""),
        ("calc1", "ln34"),
        ("ToHitCalc", ""),
        ("range", "h2h"),
        ("InTown", ""),
    ];
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("Jab row id differs".into());
    }
    if let Some((key, _)) = fields.into_iter().find(|(key, value)| text(skill, key) != *value) {
        return Err(format!("Jab {key} differs from the classic SrvDo007 route"));
    }
    Ok(())
}

/// itemtypes.txt: `code` is `want` through its Equiv1 / Equiv2 chain.
fn is_type(types: &BTreeMap<String, [String; 2]>, code: &str, want: &str, depth: u32) -> bool {
    code == want
        || depth < 16
            && types.get(code).is_some_and(|equiv| {
                equiv.iter().any(|next| !next.is_empty() && is_type(types, next, want, depth + 1))
            })
}

/// The weapons.txt rows of the item type `itype` in a sequence weapon class (one-or-two-handed rows left out).
fn weapons_of(weapons: &[Row], itemtypes: &[Row], itype: &str) -> BTreeMap<String, Weapon> {
    let types: BTreeMap<String, [String; 2]> = itemtypes
        .iter()
        .map(|row| (text(row, "Code").to_owned(), [text(row, "Equiv1").to_owned(), text(row, "Equiv2").to_owned()]))
        .collect();
    let number = |row: &Row, key: &str| int(row, key).unwrap_or(0);
    weapons
        .iter()
        .filter(|row| !text(row, "code").is_empty() && text(row, "1or2handed") != "1")
        .filter(|row| is_type(&types, text(row, "type"), itype, 0))
        .filter(|row| SEQUENCES.iter().any(|(wclass, ..)| *wclass == text(row, "wclass")))
        .map(|row| {
            let damage = if text(row, "2handed") == "1" {
                [number(row, "2handmindam"), number(row, "2handmaxdam")]
            } else {
                [number(row, "mindam"), number(row, "maxdam")]
            };
            let weapon = Weapon {
                code: text(row, "code").to_owned(),
                wclass: text(row, "wclass").to_owned(),
                damage,
                speed: number(row, "speed"),
                str_bonus: number(row, "StrBonus"),
                dex_bonus: number(row, "DexBonus"),
            };
            (weapon.code.clone(), weapon)
        })
        .collect()
}

/// Units.cpp `UNITS_UpdateAttackAnimRateAndVelocity` in PLRMODE_SEQUENCE with no IAS: the Q8 sequence increment.
fn sequence_speed(base: u32, weapon_speed: i32) -> u32 {
    let rate = (PLAYER_ATTACK_RATE - weapon_speed - SEQUENCE_RATE_PENALTY).clamp(15, 175);
    (rate as u32 * base / 100).min(0x7fff)
}

/// The ticks after the start at which the three MELEE_ATTACK points of `wclass` fire.
fn due_ticks(wclass: &str, speed: u32) -> Option<[u32; 3]> {
    let (_, points) = SEQUENCES.iter().find(|(class, _)| *class == wclass)?;
    let ticks = points.map(|point| event_tick(point, speed));
    Some([ticks[0]?, ticks[1]?, ticks[2]?])
}

/// The next classic event crossed by the live action's playhead.
fn due_event(elapsed: f32, next: usize, due: &[u32; 3]) -> Option<usize> {
    due.get(next)
        .filter(|&&tick| tick as f32 / CLASSIC_HZ <= elapsed)
        .map(|_| next)
}

fn load_source(read: Read, skill: &Row) -> Result<Source, String> {
    check_row(skill)?;
    let stats = tsv_rows(&read("data/global/excel/charstats.txt")?);
    let amazon = stats.iter().find(|row| text(row, "class") == "Amazon").ok_or("Amazon charstats missing")?;
    let dexterity = int(amazon, "dex").ok_or("Amazon base dexterity missing")?;
    let strength = int(amazon, "str").ok_or("Amazon base strength missing")?;
    let base_attack = 5 * dexterity - 35 + int(amazon, "ToHitFactor").ok_or("Amazon ToHitFactor missing")?;
    let to_hit = [
        int(skill, "ToHit").ok_or("Jab ToHit missing")?,
        int(skill, "LevToHit").ok_or("Jab LevToHit missing")?,
    ];
    let damage_pct = [
        int(skill, "Param3").ok_or("Jab Param3 missing")?,
        int(skill, "Param4").ok_or("Jab Param4 missing")?,
    ];
    let animdata = read(ANIMDATA)?;
    let mut base_speed = BTreeMap::new();
    for (wclass, ..) in SEQUENCES {
        let record = read_animdata(&animdata, &format!("AMA1{}", wclass.to_ascii_uppercase()))?;
        if record.speed == 0 {
            return Err(format!("Amazon A1 {wclass} speed missing"));
        }
        base_speed.insert(wclass.to_owned(), record.speed);
    }
    let weapons = weapons_of(
        &tsv_rows(&read("data/global/excel/weapons.txt")?),
        &tsv_rows(&read("data/global/excel/itemtypes.txt")?),
        text(skill, "itypea1"),
    );
    if weapons.is_empty() {
        return Err("no installed spear for Jab".into());
    }
    let monsters = tsv_rows(&read("data/global/excel/monstats.txt")?);
    let levels = tsv_rows(&read("data/global/excel/monlvl.txt")?);
    let armor = tsv_rows(&read("data/global/excel/armor.txt")?);
    let shields = armor
        .iter()
        .filter(|row| matches!(text(row, "type"), "shie" | "ashd" | "head"))
        .map(|row| text(row, "code").to_owned())
        .collect();
    Ok(Source {
        skill: skill.clone(),
        strength,
        dexterity,
        base_attack,
        to_hit,
        damage_pct,
        base_speed,
        weapons,
        defense: defend(&monsters, &levels),
        shields,
    })
}

/// The hub's install: reads the row and the installed tables once.
pub(super) fn install(read: Read, skill: &Row, publish: bool) -> Result<(), String> {
    let source = load_source(read, skill).map(Arc::new);
    if publish {
        *SOURCE.lock().unwrap_or_else(|e| e.into_inner()) = source.as_ref().ok().cloned();
    }
    source.map(|_| ())
}

fn installed() -> bool {
    SOURCE.lock().is_ok_and(|source| source.is_some())
}

/// Installed row and no off switch.
pub fn on() -> bool {
    installed() && std::env::var(OFF_ENV).map_or(true, |value| value.trim() != "0")
}

/// The install print of the hub.
pub(super) fn receipt() -> String {
    let Some(source) = SOURCE.lock().ok().and_then(|source| source.clone()) else {
        return "not installed".into();
    };
    let spear = source.weapons.get("spr").map_or_else(String::new, |weapon| {
        let speed = sequence_speed(source.base_speed[&weapon.wclass], weapon.speed);
        format!("; spr {} hits at ticks {:?} (sequence speed {speed})", weapon.wclass, due_ticks(&weapon.wclass, speed))
    });
    format!(
        "three SrvDo007 hits per press on the classic sequence points, damage {} + (rank - 1) * {} %, to-hit {} + (rank - 1) * {} %, Critical Strike melee roll, {} installed spear rows{spear} ({}=0 off)",
        source.damage_pct[0], source.damage_pct[1], source.to_hit[0], source.to_hit[1], source.weapons.len(), OFF_ENV
    )
}

impl Source {
    fn block_rate(&self, defense: &Defense, registry: &UnitRegistry, unit: &Unit) -> i32 {
        match defense.shield_override {
            1 => defense.block_rate,
            0 if unit
                .component_code(registry.kind(unit.kind), 7)
                .is_some_and(|code| code != "tch" && self.shields.contains(code)) =>
            {
                defense.block_rate
            }
            _ => 0,
        }
    }

    /// calc1 ln34 at `rank`.
    fn skill_damage_pct(&self, rank: i32) -> i32 {
        self.damage_pct[0] + (rank - 1) * self.damage_pct[1]
    }

    /// `SUNITDMG_ApplyDamageBonuses` before its roll: the Q8 min / max with `skill_pct` (dwEnDmgPct) and the
    /// strength / dexterity bonus of the weapon.
    fn physical(&self, weapon: &Weapon, skill_pct: i32) -> [i32; 2] {
        let mut min = weapon.damage[0] << 8;
        let mut max = weapon.damage[1] << 8;
        if min < 1 {
            min = 256;
        }
        if max <= min {
            max = min + 256;
        }
        let percent = (skill_pct
            + weapon.str_bonus * self.strength / 100
            + weapon.dex_bonus * self.dexterity / 100)
            .max(-90);
        [min + apply_ratio(min, percent, 100), max + apply_ratio(max, percent, 100)]
    }
}

fn reach(
    registry: &UnitRegistry,
    unit: &Unit,
    grid: &CollisionGrid,
    origin: [f32; 3],
    range_adder: u32,
) -> Result<(), &'static str> {
    if crate::corpse::in_town(registry, origin) || crate::corpse::in_town(registry, unit.pos) {
        return Err("Jab requires the player and target outside town");
    }
    let [at, target] = [origin, unit.pos].map(|p| cell_of([p[0], p[2]]));
    // SUNITDMG_GetResultFlags uses nRange=1 for a player with nRangeOffset=0.
    if !in_melee_range(at, target, PLAYER_SIZE, unit.size[0], range_adder, 1) {
        return Err("Jab target is out of melee reach");
    }
    if units_test_collision(grid, at, PLAYER_SIZE, target, unit.size[0], MASK_PLAYER_FLYING) {
        return Err("Jab approach is obstructed");
    }
    Ok(())
}

/// The press: the ready mounted spear, the playing Jab clip and the pressed hostile in reach (SrvSt05).
pub fn prepare(mounted: MountedWeaponStats, origin: [f32; 3], clip: &str, clip_s: f32) -> Result<Strike, &'static str> {
    let source = SOURCE
        .lock()
        .ok()
        .and_then(|source| source.clone())
        .ok_or("Jab source unavailable")?;
    let grid = collision().ok_or("Jab collision grid missing")?;
    with_units(|registry| Strike::from_press(registry, source, grid, origin, &mounted, clip, clip_s))
}

/// Arm only after the viewer has started the installed Jab action.
pub fn begin(strike: Strike, action: &str) {
    if let Ok(mut session) = SESSION.lock() {
        session.pending = Some(Pending { action: action.to_owned(), next: 0, paid: None, strike });
    }
}

/// Drop the current sequence on a new action, class change, or avatar switch.
pub fn cancel() {
    if let Ok(mut session) = SESSION.lock() {
        session.pending = None;
    }
}

/// Once per frame: run every newly crossed hit point, provided this action still owns the actor.
pub fn tick(caster: Option<[f32; 3]>, action: Option<&str>, elapsed: Option<f32>) {
    let Ok(mut guard) = SESSION.lock() else {
        return;
    };
    let Session { pending, seed } = &mut *guard;
    let Some(p) = pending.as_mut() else {
        return;
    };
    let Some((caster, elapsed)) = caster.zip(elapsed).filter(|_| action == Some(p.action.as_str())) else {
        *pending = None;
        return;
    };
    if due_event(elapsed, p.next, &p.strike.due).is_none() {
        return;
    }
    let seed = seed.get_or_insert_with(|| D2Seed::for_unit(u64::from(ID), 0));
    let chance = if critical_strike::on() { critical_strike::chance_pct(critical_strike::rank().0) } else { 0 };
    let result = with_units(|registry| {
        p.advance(registry, caster, seed, elapsed, chance, |cost| {
            spend_player_mana(cost).map(|(_, _, paid)| paid)
        })
    });
    match result {
        Ok(false) => {}
        Ok(true) => *pending = None,
        Err(reason) => {
            println!("906 classes Jab hit {} WITHHELD ({reason})", p.next + 1);
            *pending = None;
        }
    }
}

impl Pending {
    /// Return true when nothing from this action remains queued.
    fn advance(
        &mut self,
        registry: &mut UnitRegistry,
        caster: [f32; 3],
        seed: &mut D2Seed,
        elapsed: f32,
        critical_chance: i32,
        pay: impl FnOnce(i32) -> Option<bool>,
    ) -> Result<bool, &'static str> {
        let Some(mut event) = due_event(elapsed, self.next, &self.strike.due) else {
            return Ok(false);
        };
        let rank = registry.damage_tables().map(|tables| tables.level).ok_or("Jab damage tables unavailable")?;
        if resolve_living(registry, self.strike.target).is_none() {
            return Err("Jab target left");
        }
        if crate::corpse::in_town(registry, caster) {
            return Err("Jab player entered town");
        }
        let paid = match self.paid {
            Some(paid) => paid,
            None => {
                let cost = super::cast_mana_cost256(&self.strike.source.skill, rank)
                    .map_err(|_| "Jab mana formula unresolved")?;
                let paid = pay(cost).ok_or("Jab resource unavailable")?;
                self.paid = Some(paid);
                paid
            }
        };
        loop {
            self.strike.swing(registry, caster, seed, event, rank, paid, critical_chance)?;
            self.next = event + 1;
            // AttackNoMana has one ordinary weapon hit. A dead target ends even a paid sequence.
            if !paid || self.next == self.strike.due.len() || resolve_living(registry, self.strike.target).is_none() {
                return Ok(true);
            }
            let Some(next) = due_event(elapsed, self.next, &self.strike.due) else {
                return Ok(false);
            };
            event = next;
        }
    }
}

impl Strike {
    fn from_press(
        registry: &UnitRegistry,
        source: Arc<Source>,
        grid: Arc<CollisionGrid>,
        origin: [f32; 3],
        mounted: &MountedWeaponStats,
        clip: &str,
        clip_s: f32,
    ) -> Result<Self, &'static str> {
        let weapon = source
            .weapons
            .get(&mounted.code)
            .filter(|weapon| weapon.wclass == mounted.family && clip == format!("{}_jab", weapon.wclass))
            .cloned()
            .ok_or("Jab requires the ready installed spear and its jab clip")?;
        let base = *source.base_speed.get(&weapon.wclass).ok_or("Jab weapon class speed missing")?;
        let due = due_ticks(&weapon.wclass, sequence_speed(base, weapon.speed)).ok_or("Jab sequence speed unavailable")?;
        if clip_s <= due[2] as f32 / CLASSIC_HZ {
            return Err("Jab clip ends before the third classic hit of this weapon");
        }
        let target = pressed_living(ID).ok_or("Jab requires a selected hostile")?;
        let unit = resolve_living(registry, target).ok_or("Jab target left")?;
        let range_adder = u32::try_from(mounted.range_adder).map_err(|_| "Jab weapon range invalid")?;
        reach(registry, unit, &grid, origin, range_adder)?;
        if !source.defense.contains_key(&unit.monstats) {
            return Err("Jab target defense unresolved");
        }
        Ok(Self { source, target, weapon, range_adder, grid, due })
    }

    /// One SrvDo007 event: to-hit, block, damage roll, Critical Strike, table damage.
    fn swing(
        &self,
        registry: &mut UnitRegistry,
        caster: [f32; 3],
        seed: &mut D2Seed,
        event: usize,
        rank: i32,
        paid: bool,
        critical_chance: i32,
    ) -> Result<Swing, &'static str> {
        let target = self.target.id;
        let unit = resolve_living(registry, self.target).ok_or("Jab target left")?;
        let in_reach = reach(registry, unit, &self.grid, caster, self.range_adder).is_ok();
        let defense = self.source.defense.get(&unit.monstats).ok_or("Jab target defense unresolved")?;
        let block_rate = self.source.block_rate(defense, registry, unit);
        let hp = unit.hp256;
        let [base, per_rank] = self.source.to_hit;
        let base_armor = registry.battle_cry_defense(target, defense.armor);
        let chance = chance_to_hit(
            self.source.base_attack,
            registry.enchant_to_hit_pct() + if paid { base + (rank - 1) * per_rank } else { 0 },
            base_armor,
            player_level(),
            defense.level + unit.level_add,
        );
        let contact = if !in_reach {
            Contact::OutOfReach
        } else if !roll_to_hit(seed, chance) {
            Contact::Miss
        } else if block_rate > 0
            && registry.unit_mut(target).unwrap().corpse_seed.roll_limited(100) < block_rate as u32
        {
            // Only a successful attack advances the eligible defender's unit seed.
            registry.set_mode(target, crate::map_units::UnitMode::Block);
            Contact::Block
        } else {
            Contact::Hit
        };
        let mut swing = Swing { contact, critical: false, damage256: 0 };
        let mut result = None;
        if contact == Contact::Hit {
            let [min, max] = self.source.physical(&self.weapon, if paid { self.source.skill_damage_pct(rank) } else { 0 });
            swing.damage256 = min + if max > min { seed.roll_limited(max - min) as i32 } else { 0 };
            swing.critical = critical_chance > 0 && critical_strike::missile_roll(seed, critical_chance);
            if swing.critical {
                swing.damage256 = swing.damage256.saturating_mul(2);
            }
            let skill = if paid { NAME } else { "Attack" };
            result = Some(registry.damage_physical_table(target, skill, None, [swing.damage256; 2]));
            critical_strike::mark_hit(registry, target, swing.critical);
        }
        if sweep_on() {
            println!(
                "906 classes jab {}",
                serde_json::json!({
                    "id": target, "event": event + 1, "equipped": self.weapon.code, "rank": rank, "paid": paid, "chance": chance,
                    "contact": format!("{contact:?}"), "block_chance": block_rate, "critical": swing.critical,
                    "damage256": swing.damage256, "result": format!("{result:?}"), "before256": hp,
                    "after256": registry.unit(target).map(|unit| unit.hp256),
                })
            );
        }
        Ok(swing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_particles::cast;

    fn row(pairs: &[(&str, &str)]) -> Row {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn jab_row() -> Row {
        row(&[
            ("*Id", "10"), ("skill", "Jab"), ("charclass", "ama"), ("anim", "SQ"), ("seqtrans", "A1"), ("seqnum", "1"), ("itypea1", "spea"),
            ("srvstfunc", "5"), ("srvdofunc", "7"), ("UseAttackRate", "1"), ("AttackNoMana", "1"), ("TargetableOnly", "1"),
            ("SrcDam", "128"), ("EType", ""), ("calc1", "ln34"), ("range", "h2h"), ("ToHit", "10"), ("LevToHit", "9"),
            ("Param3", "-15"), ("Param4", "3"), ("minmana", "1"), ("manashift", "6"), ("mana", "8"), ("lvlmana", "1"),
        ])
    }

    fn source(weapons: BTreeMap<String, Weapon>) -> Source {
        Source {
            skill: jab_row(),
            strength: 20,
            dexterity: 25,
            base_attack: 95,
            to_hit: [10, 9],
            damage_pct: [-15, 3],
            base_speed: [("1ht".to_owned(), 256), ("2ht".to_owned(), 256)].into_iter().collect(),
            weapons,
            defense: BTreeMap::new(),
            shields: BTreeSet::new(),
        }
    }

    #[test]
    fn the_classic_jab_row_is_required() {
        assert!(check_row(&jab_row()).is_ok());
        for (key, value) in [("*Id", "11"), ("anim", "A1"), ("srvdofunc", "6"), ("EType", "fire"), ("calc1", "par3"), ("SrcDam", "64")] {
            let mut other = jab_row();
            other.insert(key.into(), value.into());
            assert!(check_row(&other).is_err(), "{key}");
        }
    }

    #[test]
    fn spear_rows_follow_the_item_type_chain_and_the_wield() {
        let weapons = [
            row(&[("code", "spr"), ("type", "spea"), ("wclass", "2ht"), ("2handed", "1"), ("2handmindam", "3"), ("2handmaxdam", "15"), ("speed", "-10"), ("StrBonus", "100")]),
            row(&[("code", "jav"), ("type", "jave"), ("wclass", "1ht"), ("mindam", "1"), ("maxdam", "5"), ("speed", "-10"), ("StrBonus", "75"), ("DexBonus", "75")]),
            row(&[("code", "am3"), ("type", "aspe"), ("wclass", "2ht"), ("2handed", "1"), ("2handmindam", "18"), ("2handmaxdam", "37")]),
            row(&[("code", "ssd"), ("type", "swor"), ("wclass", "1hs"), ("mindam", "2"), ("maxdam", "7")]),
            row(&[("code", "pax"), ("type", "pole"), ("wclass", "stf"), ("2handed", "1"), ("2handmindam", "5"), ("2handmaxdam", "9")]),
        ];
        let types = [
            row(&[("Code", "spea"), ("Equiv1", "sppl")]),
            row(&[("Code", "jave"), ("Equiv1", "comb"), ("Equiv2", "spea")]),
            row(&[("Code", "aspe"), ("Equiv1", "spea"), ("Equiv2", "amaz")]),
            row(&[("Code", "swor"), ("Equiv1", "blde")]),
            row(&[("Code", "pole"), ("Equiv1", "sppl")]),
        ];
        let found = weapons_of(&weapons, &types, "spea");
        assert_eq!(found.keys().map(String::as_str).collect::<Vec<_>>(), ["am3", "jav", "spr"]);
        let spr = &found["spr"];
        assert_eq!((spr.wclass.as_str(), spr.damage, spr.speed, spr.str_bonus, spr.dex_bonus), ("2ht", [3, 15], -10, 100, 0));
        let jav = &found["jav"];
        assert_eq!((jav.wclass.as_str(), jav.damage, jav.speed, jav.str_bonus, jav.dex_bonus), ("1ht", [1, 5], -10, 75, 75));
        assert_eq!(found["am3"].speed, 0);
    }

    #[test]
    fn the_hits_fall_on_the_classic_sequence_points_at_the_weapon_rate() {
        // Spear speed -10: rate 100 + 10 - 30 = 80, 80 * 256 / 100 = 204.
        assert_eq!(sequence_speed(256, -10), 204);
        assert_eq!(due_ticks("2ht", 204), Some([4, 13, 22]));
        assert_eq!(due_ticks("1ht", 204), Some([4, 12, 19]));
        // Trident speed 0: rate 70, 179.
        assert_eq!(sequence_speed(256, 0), 179);
        assert_eq!(due_ticks("2ht", 179), Some([5, 15, 25]));
        // The rate clamps at 15 and 175.
        assert_eq!(sequence_speed(256, 200), 38);
        assert_eq!(sequence_speed(256, -200), 448);
        assert_eq!(due_ticks("1hs", 204), None);
        assert_eq!(due_ticks("2ht", 0), None);
        let due = [4, 13, 22];
        assert_eq!(due_event(3. / CLASSIC_HZ, 0, &due), None);
        assert_eq!(due_event(4. / CLASSIC_HZ, 0, &due), Some(0));
        assert_eq!(due_event(12. / CLASSIC_HZ, 1, &due), None);
        assert_eq!(due_event(13. / CLASSIC_HZ, 1, &due), Some(1));
        assert_eq!(due_event(1., 2, &due), Some(2));
        assert_eq!(due_event(1., 3, &due), None);
    }

    #[test]
    fn damage_follows_apply_damage_bonuses() {
        let spear = Weapon { code: "spr".into(), wclass: "2ht".into(), damage: [3, 15], speed: -10, str_bonus: 100, dex_bonus: 0 };
        let src = source(BTreeMap::new());
        assert_eq!((src.skill_damage_pct(1), src.skill_damage_pct(20)), (-15, 42));
        // rank 1: -15 + 20 * 100 / 100 = 5 %.
        assert_eq!(src.physical(&spear, src.skill_damage_pct(1)), [768 + 38, 3840 + 192]);
        // rank 20: 42 + 20 = 62 %.
        assert_eq!(src.physical(&spear, src.skill_damage_pct(20)), [768 + 476, 3840 + 2380]);
        // The unpaid normal attack: the strength bonus only.
        assert_eq!(src.physical(&spear, 0), [768 + 153, 3840 + 768]);
        // The percent stops at -90; an empty weapon row takes 256..512.
        assert_eq!(src.physical(&spear, -500), [768 - 691, 3840 - 3456]);
        let blank = Weapon { damage: [0, 0], ..spear };
        assert_eq!(src.physical(&blank, -20), [256, 512]);
    }

    const CASTER: [f32; 3] = [20., 0., 20.];
    const TARGET: [f32; 3] = [28., 0., 20.];

    fn grid(obstructed: bool) -> Arc<CollisionGrid> {
        let mut bytes = b"BMCW1150".to_vec();
        bytes.extend(32u32.to_le_bytes());
        bytes.extend(32u32.to_le_bytes());
        for cell in 0..1024 {
            let flags = if obstructed && cell == 10 * 32 + 12 {
                d2r_game::path::mask::DOOR
            } else {
                0
            };
            bytes.extend(flags.to_le_bytes());
        }
        bytes.extend([1; 1024]);
        Arc::new(CollisionGrid::from_bmcw(&bytes).unwrap())
    }

    fn fixture(block_rate: i32) -> (Arc<Source>, UnitRegistry, MountedWeaponStats, LivingHandle) {
        let spear = Weapon {
            code: "spr".into(),
            wclass: "2ht".into(),
            damage: [3, 15],
            speed: -10,
            str_bonus: 100,
            dex_bonus: 0,
        };
        let mut src = source([(spear.code.clone(), spear)].into_iter().collect());
        src.defense = defend(
            &[row(&[
                ("Id", "defender"), ("Level", "1"), ("AC", "0"), ("noRatio", "1"),
                ("ToBlock", &block_rate.to_string()), ("ShieldBlockOverride", "1"),
            ])],
            &[],
        );
        let mut reg = UnitRegistry::new();
        let mut kind = crate::map_units::UnitKind::blank("defender", "dummy");
        kind.corpse.hostile = true;
        kind.block_mode = true;
        kind.block_recovery_ticks = 5;
        kind.clip_seconds.push(("block".into(), 0.2));
        kind.hp_range = [100; 2];
        let kind = reg.add_kind(kind);
        let id = reg.spawn(kind, TARGET, 0.);
        let handle = LivingHandle::from(reg.unit(id).unwrap());
        let tables = crate::map_monsters::damage_tables(
            "skill\tEMin\tHitShift\tSrcDam\nJab\t0\t8\t128\nAttack\t0\t8\t128\n",
            "Missile\tSkill\nnone\t\n",
            None,
            20,
        ).unwrap();
        reg.set_damage_tables(Some(tables), D2Seed::for_unit(1, 10));
        let mounted = MountedWeaponStats {
            code: "spr".into(),
            item_type: "spea".into(),
            family: "2ht".into(),
            damage: [0, 0],
            str_bonus: 100,
            dex_bonus: 0,
            range_adder: 3,
        };
        (Arc::new(src), reg, mounted, handle)
    }

    fn press(reg: &UnitRegistry, source: Arc<Source>, mounted: &MountedWeaponStats, target: LivingHandle) -> Strike {
        crate::corpse::with_living_press(ID, Some(target), || {
            Strike::from_press(reg, source, grid(false), CASTER, mounted, "2ht_jab", 1.1)
        }).unwrap()
    }

    fn pending(strike: Strike) -> Pending {
        Pending { action: "2ht_jab".into(), next: 0, paid: None, strike }
    }

    #[test]
    fn press_requires_a_ready_spear_and_hostile_in_open_melee_reach() {
        let (src, mut reg, mut mounted, target) = fixture(0);
        let prepare = |reg: &UnitRegistry, mounted: &MountedWeaponStats, grid| {
            Strike::from_press(reg, src.clone(), grid, CASTER, mounted, "2ht_jab", 1.1)
        };
        assert!(prepare(&reg, &mounted, grid(false)).is_err());
        crate::corpse::with_living_press(ID, Some(target), || {
            assert!(prepare(&reg, &mounted, grid(false)).is_ok());
            assert!(Strike::from_press(&reg, src.clone(), grid(false), CASTER, &mounted, "1ht_jab", 1.1).is_err());
            assert!(Strike::from_press(&reg, src.clone(), grid(false), CASTER, &mounted, "2ht_jab", 22. / CLASSIC_HZ).is_err());
            assert_eq!(prepare(&reg, &mounted, grid(true)).err(), Some("Jab approach is obstructed"));
            mounted.code = "ssd".into();
            assert!(prepare(&reg, &mounted, grid(false)).is_err());
            mounted.code = "spr".into();
            reg.corpse_towns.push([19., 19., 21., 21.]);
            assert!(prepare(&reg, &mounted, grid(false)).is_err());
            reg.corpse_towns.clear();
            reg.unit_mut(target.id).unwrap().pos = [100., 0., 100.];
            assert!(prepare(&reg, &mounted, grid(false)).is_err());
            reg.remove(target.id);
            assert!(prepare(&reg, &mounted, grid(false)).is_err());
        });
    }

    #[test]
    fn release_runs_each_crossed_hit_and_charges_only_once() {
        let (src, mut reg, mounted, target) = fixture(0);
        let mut action = pending(press(&reg, src, &mounted, target));
        let mut seed = D2Seed { lo: 0, hi: 0 };
        let before = reg.unit(target.id).unwrap().hp256;
        assert!(!action.advance(&mut reg, CASTER, &mut seed, 0.15, 0, |_| panic!("before hit")).unwrap());
        assert_eq!(reg.unit(target.id).unwrap().hp256, before);
        assert!(!action.advance(&mut reg, CASTER, &mut seed, 0.16, 0, |cost| {
            assert_eq!(cost, 27 * 64);
            Some(true)
        }).unwrap());
        assert_eq!((action.next, reg.unit(target.id).unwrap().hp256), (1, before - 1244));
        assert!(action.advance(&mut reg, CASTER, &mut seed, 0.9, 0, |_| panic!("charged twice")).unwrap());
        assert_eq!((action.next, reg.unit(target.id).unwrap().hp256), (3, before - 3 * 1244));
    }

    #[test]
    fn an_unpaid_action_falls_back_to_one_ordinary_weapon_hit() {
        let (src, mut reg, mounted, target) = fixture(0);
        let mut action = pending(press(&reg, src, &mounted, target));
        let mut seed = D2Seed { lo: 0, hi: 0 };
        let before = reg.unit(target.id).unwrap().hp256;
        assert!(action.advance(&mut reg, CASTER, &mut seed, 0.9, 0, |_| Some(false)).unwrap());
        assert_eq!((action.next, action.paid), (1, Some(false)));
        assert_eq!(reg.unit(target.id).unwrap().hp256, before - 921);
    }

    #[test]
    fn a_miss_block_or_lost_reach_does_not_deal_damage() {
        let (src, mut reg, mounted, target) = fixture(75);
        let strike = press(&reg, src, &mounted, target);
        let before = reg.unit(target.id).unwrap().hp256;
        let mut miss = D2Seed { lo: 0, hi: 99 };
        let mut hit = D2Seed { lo: 0, hi: 0 };
        reg.unit_mut(target.id).unwrap().corpse_seed = D2Seed { lo: 0, hi: 1 };
        assert_eq!(strike.swing(&mut reg, CASTER, &mut miss, 0, 20, true, 100).unwrap().contact, Contact::Miss);
        assert_eq!(reg.unit(target.id).unwrap().corpse_seed.hi, 1);
        assert_eq!(strike.swing(&mut reg, CASTER, &mut hit, 1, 20, true, 100).unwrap().contact, Contact::Block);
        let unit = reg.unit(target.id).unwrap();
        assert_eq!(unit.corpse_seed.hi, 0);
        assert_eq!(unit.mode, crate::map_units::UnitMode::Block);
        assert_eq!(unit.hp256, before);
        reg.unit_mut(target.id).unwrap().pos = [100., 0., 100.];
        assert_eq!(strike.swing(&mut reg, CASTER, &mut hit, 2, 20, true, 100).unwrap().contact, Contact::OutOfReach);
        assert_eq!((hit.lo, hit.hi, reg.unit(target.id).unwrap().hp256), (0, 0, before));
    }

    #[test]
    fn release_stops_when_the_target_dies_or_its_generation_changes() {
        let (src, mut reg, mounted, target) = fixture(0);
        let mut stale = pending(press(&reg, src.clone(), &mounted, target));
        let mut action = pending(press(&reg, src, &mounted, target));
        let mut seed = D2Seed { lo: 0, hi: 0 };
        let victim = reg.unit_mut(target.id).unwrap();
        victim.life_generation += 1;
        assert!(stale.advance(&mut reg, CASTER, &mut seed, 0.9, 100, |_| panic!("stale target")).is_err());
        let victim = reg.unit_mut(target.id).unwrap();
        victim.life_generation = target.life_generation;
        victim.hp = 1;
        victim.hp256 = 256;
        assert!(action.advance(&mut reg, CASTER, &mut seed, 0.9, 100, |_| Some(true)).unwrap());
        assert_eq!(action.next, 1);
        assert!(resolve_living(&reg, target).is_none());
    }

    #[test]
    fn a_landed_critical_doubles_the_weapon_roll() {
        let (src, mut reg, mounted, target) = fixture(0);
        let strike = press(&reg, src, &mounted, target);
        let hp = |reg: &UnitRegistry| reg.unit(target.id).unwrap().hp256;
        let before = hp(&reg);
        let mut seed = D2Seed { lo: 0, hi: 0 };
        let swing = strike.swing(&mut reg, CASTER, &mut seed, 0, 20, true, 100).unwrap();
        assert_eq!((swing.contact, swing.critical, swing.damage256), (Contact::Hit, true, 2 * 1244));
        assert_eq!(hp(&reg), before - swing.damage256);
    }

    #[test]
    fn installed_jab_row_and_weapon_inputs() {
        let game = d2r_assets::gamefiles::require();
        let read = |path: &str| game.read(path).map_err(|error| error.to_string());
        let skills = tsv_rows(&read(cast::SKILLS_TXT).unwrap());
        let row = skills.iter().find(|row| int(row, "*Id") == Some(ID as i32)).unwrap();
        let source = load_source(&read, row).unwrap();
        assert_eq!((source.strength, source.dexterity, source.base_attack), (20, 25, 95));
        assert_eq!((source.to_hit, source.damage_pct), ([10, 9], [-15, 3]));
        assert_eq!((source.base_speed["1ht"], source.base_speed["2ht"]), (256, 256));
        let spr = &source.weapons["spr"];
        assert_eq!((spr.wclass.as_str(), spr.damage, spr.speed, spr.str_bonus), ("2ht", [3, 15], -10, 100));
        assert!(source.weapons.contains_key("jav") && !source.weapons.contains_key("ssd"));
        assert_eq!(due_ticks("2ht", sequence_speed(256, spr.speed)), Some([4, 13, 22]));
        assert_eq!(source.physical(spr, source.skill_damage_pct(1)), [806, 4032]);
        assert_eq!(super::super::cast_mana_cost256(row, 1).unwrap(), 2 * 256);
    }
}
