//! Sorceress Telekinesis 43 in ordinary Play (CL1.skill-43). The sorclight port keeps what it already does from
//! the installed row: the approved caster `light_cast_2`, no target overlay (SOURCE: none), the lightning hit through
//! monster at the release (the skills.txt 43 table range at the host rank, with the lightning mastery), the 35 %
//! knockback roll (`Param2`) with the row's ResultFlags / HitFlags / HitClass, and the knockback hand-over to
//! collide (map_knockback). This file adds the start of the skill:
//!
//! - target: the hostile living unit the press selected (viewer `living_hostile_at`, the same pick as the
//!   Necromancer curses), locked at the press and hit at the release wherever it stands then. LEGACY: D2MOO 2eef3a65
//!   SkillSor.cpp `SKILLS_SrvSt12_Telekinesis_DragonFlight` and `SKILLS_SrvDo021_Telekinesis` both act on
//!   `SUNIT_GetTargetUnit` (the clicked unit); SrvDo021 does not test the range again. Without a pressed unit the
//!   press falls back to the sorclight footprint pick at the pressed ground point.
//! - start rule (LEGACY SrvSt12, run at the press): a target unit exists; its squared sub-tile distance from the
//!   caster is at most `aurarangecalc` par1 squared (installed Param1 25 at every rank); a monster must be hostile
//!   and neither it nor the caster may stand in town (`DUNGEON_IsRoomInTown`; viewer: the town level rectangles).
//!   A failed start refuses the press: no cast, no charge.
//! - mana (LEGACY `SKILLS_StartSkill`): the cost is checked before the start function and consumed when it succeeds,
//!   because the row has a start function and no `usemanaondo` (`SKILLS_ExecuteSkill` charges only skills without
//!   one). Installed mana 7, lvlmana 0, minmana 1, manashift 8: 1792/256 at every rank, paid once when the press is
//!   accepted.
//!
//! D2R evidence: the installed D2R tables (skills.txt 43: srvstfunc 12, srvdofunc 21, aurarangecalc par1, Param1 25,
//! Param2 35, EType ltng, EMin 1 / EMax 2 with 1 per level, HitShift 8, ResultFlags 5, HitFlags 2, HitClass 109,
//! TargetItem 1, InTown 1). No D2R native reading of the two functions exists yet: the rules above are LEGACY.
//!
//! - release recheck (LEGACY SrvDo021, run when the scheduled hit comes due): the locked unit is resolved again by
//!   its current identity (`LivingHandle`: same unit id and life generation), then hostility (`SUNIT_AreUnitsHostile`;
//!   viewer: hostile kind and not converted) and the town rooms of the target and the caster at that moment
//!   (`DUNGEON_IsRoomInTown`; caster = the current Sorceress avatar root). Any failure skips the hit: no damage, no
//!   knockback, no refund (the charge stays paid at the press, LEGACY `SKILLS_StartSkill`). SrvDo021 has no range
//!   test, so none runs at the release. Outcomes by source:
//!   - unit removed or its slot reused by another life (`SUNIT_GetTargetUnit` -> `SUNIT_ValidateTargetUnit` clears a
//!     target whose GUID no longer resolves): SrvDo021 returns 0, no hit.
//!   - unit died (corpse still present): SrvDo021 still passes and rolls the hit, but `SUNITDMG_ExecuteMissileDamage`
//!     returns for a monster in MONMODE_DEATH / MONMODE_DEAD: no damage, no knockback. Viewer: skipped (not live).
//!     LEGACY also runs `SUNITDMG_ExecuteEvents` on that corpse first (attacker item events); the viewer has no item
//!     UNSUPPORTED, no visible difference.
//!   - converted or friendly: SrvDo021 returns 0 (`SUNIT_AreUnitsHostile`: aligned, or the caster's own minion).
//!   - target or caster in town: SrvDo021 returns 0.
//!   - `PLAYER_IsBusy` at the do frame: UNRESOLVED (the viewer has no trade / menu busy state; not checked).
//!
//! Not modelled: item targets (LEGACY: scroll, gold, potion, key and missile items are picked up, other items are
//! dropped again on the ground with sound 0x13; the viewer has no inventory and its only ground items are the Iron
//! Golem weapons and armour: UNSUPPORTED) and object targets (LEGACY `OBJECTS_OperateHandler`; the viewer has no
//! operable objects: UNSUPPORTED); `interrupt` 1 UNSUPPORTED (no player get-hit mode); HitClass 109 client use
//! UNRESOLVED.
//!
//! `D2R_TELEKINESIS43=0` restores the sorclight path unchanged (cursor pick at the release, no charge, no town
//! rule).
use super::transformed_melee::ManaCost;
use super::int;
use crate::corpse::{in_town, resolve_living, LivingHandle};
use std::collections::BTreeMap;
use std::sync::{Mutex, RwLock};

pub const ID: u32 = 43;
const NAME: &str = "Telekinesis";
pub const OFF_ENV: &str = "D2R_TELEKINESIS43";
/// AUTHORED guard: a locked target older than this (cast clock seconds) is not taken by a later spawn.
const LOCK_MAX_AGE_S: f64 = 2.0;

type Row = BTreeMap<String, String>;

/// The installed Telekinesis columns this file evaluates.
struct Source {
    mana: ManaCost,
    range: i64,
    knockback_pct: i32,
}

/// One accepted start: the unit and the charge paid when the press is accepted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    pub target: LivingHandle,
    pub cost256: i32,
    pub origin: [f32; 3],
}

#[derive(Clone, Copy, Debug)]
struct Locked {
    target: LivingHandle,
    /// The caster position at the press: the town test of the release falls back to it without an avatar root.
    origin: [f32; 3],
    at: f64,
}

/// Why the release recheck skipped the hit (LEGACY SrvDo021 order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Skip {
    Gone,
    Dead,
    NotHostile,
    TargetInTown,
    CasterInTown,
}

impl Skip {
    fn reason(self) -> &'static str {
        match self {
            Skip::Gone => "unit removed or another life (SUNIT_GetTargetUnit: no target)",
            Skip::Dead => "unit died (LEGACY ExecuteMissileDamage returns for MONMODE_DEATH / DEAD)",
            Skip::NotHostile => "unit is no longer hostile (converted or friendly; SUNIT_AreUnitsHostile)",
            Skip::TargetInTown => "unit is in town (DUNGEON_IsRoomInTown)",
            Skip::CasterInTown => "caster is in town (DUNGEON_IsRoomInTown)",
        }
    }
}

/// AUTHORED bound of the armed releases (one per Telekinesis cast in flight).
const ARMED_MAX: usize = 8;

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);
static LOCKED: Mutex<Option<Locked>> = Mutex::new(None);
/// The locks a spawn took and whose scheduled hit has not come due yet.
static ARMED: Mutex<Vec<Locked>> = Mutex::new(Vec::new());

fn text<'a>(row: &'a Row, key: &str) -> &'a str {
    row.get(key).map(|value| value.trim().trim_matches('"')).unwrap_or("")
}

fn read_source(skill: &Row) -> Result<Source, String> {
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Telekinesis *Id".into());
    }
    for (key, value) in [
        ("skill", NAME), ("charclass", "sor"), ("anim", "SC"), ("srvstfunc", "12"), ("srvdofunc", "21"),
        ("aurarangecalc", "par1"), ("calc1", "par2"), ("EType", "ltng"), ("TargetItem", "1"),
    ] {
        if !text(skill, key).eq_ignore_ascii_case(value) {
            return Err(format!("unsupported Telekinesis {key}"));
        }
    }
    // The start charge follows from a start function without usemanaondo; a missile or state is not modelled.
    for key in ["usemanaondo", "srvmissilea", "aurastate"] {
        if !text(skill, key).is_empty() {
            return Err(format!("Telekinesis {key} is not supported"));
        }
    }
    let range = i64::from(int(skill, "Param1").unwrap_or(0));
    let knockback_pct = int(skill, "Param2").unwrap_or(-1);
    if range <= 0 || !(0..=100).contains(&knockback_pct) {
        return Err("Telekinesis range or knockback percent out of range".into());
    }
    Ok(Source { mana: ManaCost::parse(skill)?, range, knockback_pct })
}

/// Validate the installed row; `publish` makes the result the live source.
pub(super) fn install(skill: &Row, publish: bool) -> Result<(), String> {
    let source = read_source(skill);
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Telekinesis source lock poisoned")?;
        *live = None;
        if let Ok(mut locked) = LOCKED.lock() {
            *locked = None;
        }
        if let Ok(mut armed) = ARMED.lock() {
            armed.clear();
        }
        return source.map(|source| *live = Some(source));
    }
    source.map(|_| ())
}

pub fn installed() -> bool {
    SOURCE.read().is_ok_and(|source| source.is_some())
}

/// The ordinary Play path is on (installed row, no off switch).
pub fn on() -> bool {
    installed() && std::env::var(OFF_ENV).map_or(true, |value| value.trim() != "0")
}

/// The host skill rank (HOST POLICY `D2R_SKILL_LEVEL`, as Frozen Armor 40).
fn rank() -> i32 {
    crate::map_monsters::skill_level().0.max(1)
}

/// The installed cast charge in 1/256 mana at the active rank.
pub fn cost256() -> Result<i32, &'static str> {
    let source = SOURCE.read().map_err(|_| "Telekinesis source lock poisoned")?;
    source.as_ref().map(|s| s.mana.cost256(rank())).ok_or("Telekinesis cost unavailable")
}

fn range() -> Option<i64> {
    SOURCE.read().ok()?.as_ref().map(|s| s.range)
}

/// LEGACY SrvSt12 on plain values: the squared sub-tile distance against `range` squared, then hostility and the
/// town rooms of the target and the caster.
fn start_rule(caster: [i64; 2], target: [i64; 2], range: i64, hostile: bool, target_in_town: bool, caster_in_town: bool) -> Result<(), &'static str> {
    let (dx, dy) = (target[0] - caster[0], target[1] - caster[1]);
    if dx * dx + dy * dy > range * range {
        return Err("Telekinesis target out of range (SrvSt12: squared distance over par1 squared)");
    }
    if !hostile {
        return Err("Telekinesis target is not hostile");
    }
    if target_in_town || caster_in_town {
        return Err("Telekinesis cannot hit a monster in town");
    }
    Ok(())
}

/// LEGACY SrvDo021 on plain values, in its order: the target unit resolves (same life), it is alive (a corpse takes
/// no damage), hostile and not converted, then the town rooms of the target and the caster. No range test.
fn release_rule(present: bool, live: bool, hostile: bool, target_in_town: bool, caster_in_town: bool) -> Result<(), Skip> {
    if !present {
        return Err(Skip::Gone);
    }
    if !live {
        return Err(Skip::Dead);
    }
    if !hostile {
        return Err(Skip::NotHostile);
    }
    if target_in_town {
        return Err(Skip::TargetInTown);
    }
    if caster_in_town {
        return Err(Skip::CasterInTown);
    }
    Ok(())
}

fn cell(p: [f32; 3]) -> [i64; 2] {
    use d2r_game::missile_collision::{cell_of, world_to_q16};
    cell_of(world_to_q16(p[0], p[2]))
}

/// The hostile live unit whose footprint touches the pressed ground cell (the sorclight cursor pick).
fn footprint_pick(at: [f32; 3], caster: [f32; 3], range: i64) -> Option<LivingHandle> {
    use crate::map_particles::castapi::units::{live_targets, telekinesis_target};
    let units = live_targets();
    let i = telekinesis_target(&units, cell(caster), cell(at), range)?;
    let id = units[i].id;
    crate::map_units::with_units(|reg| reg.unit(id).map(LivingHandle::from))
}

/// The LEGACY StartSkill checks for one press. None: path off. `pressed` is the
/// hostile the press selected; `at` the pressed point (footprint fallback). Err: the press is refused (no charge).
pub fn start(pressed: Option<LivingHandle>, origin: [f32; 3], at: [f32; 3]) -> Option<Result<Start, String>> {
    if !on() {
        return None;
    }
    Some((|| {
        let cost256 = cost256().map_err(str::to_string)?;
        if crate::map_player_hit::can_afford_cast_mana(cost256) != Some(true) {
            return Err(format!("{NAME} requires mana ({cost256}/256)"));
        }
        let range = range().ok_or("Telekinesis range unavailable")?;
        let target = pressed.or_else(|| footprint_pick(at, origin, range)).ok_or_else(|| format!("{NAME} requires a hostile under the cursor (SrvSt12: no target unit)"))?;
        crate::map_units::with_units(|reg| {
            let unit = resolve_living(reg, target).ok_or("Telekinesis target left or is not a live hostile")?;
            start_rule(cell(origin), cell(unit.pos), range, true, in_town(reg, unit.pos), in_town(reg, origin)).map_err(str::to_string)
        })?;
        Ok(Start { target, cost256, origin })
    })())
}

/// Pay the start charge and lock the target for the release build.
pub fn begin(start: Start) -> bool {
    let paid = crate::map_player_hit::spend_player_mana(start.cost256);
    let ok = paid.is_some_and(|(_, _, paid)| paid);
    if super::sweep_on() {
        println!("906 classes Telekinesis start {}", serde_json::json!({
            "unit": start.target.id, "cost256": start.cost256, "paid": ok,
            "before256": paid.map(|(b, _, _)| b.current256), "after256": paid.map(|(_, a, _)| a.current256),
        }));
    }
    if let Ok(mut locked) = LOCKED.lock() {
        let at = crate::map_particles::cast::clock(0.0);
        *locked = ok.then_some(Locked { target: start.target, origin: start.origin, at });
    }
    ok
}

/// The locked unit of this cast, taken once and armed for the release
/// recheck. None: path off or nothing locked (the sorclight cursor pick runs). Some(None): the locked unit is
/// gone (no hit).
pub fn take_target() -> Option<Option<u64>> {
    if !on() {
        return None;
    }
    let locked = LOCKED.lock().ok()?.take()?;
    let now = crate::map_particles::cast::clock(f64::NAN);
    if now.is_finite() && now - locked.at > LOCK_MAX_AGE_S {
        return None;
    }
    let id = crate::map_units::with_units(|reg| resolve_living(reg, locked.target).map(|u| u.id));
    if id.is_some() {
        if let Ok(mut armed) = ARMED.lock() {
            armed.retain(|a| a.target.id != locked.target.id);
            if armed.len() >= ARMED_MAX {
                armed.remove(0);
            }
            armed.push(locked);
        }
    }
    Some(id)
}

/// The LEGACY SrvDo021 recheck of an armed
/// Telekinesis hit on `unit`, taken once. None: not an armed Telekinesis hit (the hit applies as before).
/// Some(false): skip the damage and the knockback (the charge stays paid). Runs outside the registry lock.
pub fn release_admits(unit: u64, skill: &str) -> Option<bool> {
    if !skill.eq_ignore_ascii_case(NAME) {
        return None;
    }
    let locked = {
        let mut armed = ARMED.lock().ok()?;
        let i = armed.iter().position(|a| a.target.id == unit)?;
        armed.remove(i)
    };
    use crate::map_avatar::AvatarId;
    let root = crate::map_particles::buff::avatar_root().filter(|r| r.avatar == AvatarId::Sorceress);
    let caster = root.map_or(locked.origin, |r| r.at);
    let verdict = crate::map_units::with_units(|reg| {
        let unit = reg.unit(locked.target.id).filter(|u| u.life_generation == locked.target.life_generation);
        let rule = release_rule(
            unit.is_some(),
            unit.is_some_and(|u| u.targetable()),
            unit.is_some_and(|u| reg.kind(u.kind).corpse.hostile && !u.converted()),
            unit.is_some_and(|u| in_town(reg, u.pos)),
            in_town(reg, caster),
        );
        debug_assert!(rule.is_err() || resolve_living(reg, locked.target).is_some());
        rule
    });
    if super::sweep_on() || verdict.is_err() {
        println!("906 classes Telekinesis release {}", serde_json::json!({
            "unit": unit, "hit": verdict.is_ok(), "reason": verdict.err().map(Skip::reason),
            "caster": if root.is_some() { "avatar root" } else { "press position (no avatar root)" },
            "range_check": false, "busy": "UNRESOLVED",
        }));
    }
    Some(verdict.is_ok())
}

/// The console receipt of the install line.
pub fn receipt() -> String {
    let Ok(source) = SOURCE.read() else { return "values WITHHELD (source lock poisoned)".into() };
    let Some(s) = source.as_ref() else { return "values WITHHELD (source unavailable)".into() };
    let rank = rank();
    format!(
        "rank {rank} (HOST POLICY D2R_SKILL_LEVEL): mana {}/256 paid when the press is accepted (LEGACY StartSkill: srvstfunc 12, no usemanaondo); target = the pressed hostile, locked to the release; start rule range {} sub-tiles (par1, squared distance), hostile, not in town (LEGACY SrvSt12); release recheck by current identity: alive, hostile, not converted, target and caster not in town, no range test, no refund (LEGACY SrvDo021; PLAYER_IsBusy UNRESOLVED); knockback {} % (sorclight roll, collide); items and objects UNSUPPORTED; interrupt 1 UNSUPPORTED",
        s.mana.cost256(rank), s.range, s.knockback_pct
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_particles::cast::tsv_rows;

    fn row(pairs: &[(&str, &str)]) -> Row {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// The installed Telekinesis columns (skills.txt row 43) as the unit tests use them.
    fn fixture() -> Row {
        row(&[
            ("skill", "Telekinesis"), ("*Id", "43"), ("charclass", "sor"), ("srvstfunc", "12"), ("srvdofunc", "21"),
            ("aurarangecalc", "par1"), ("anim", "SC"), ("TargetItem", "1"), ("InTown", "1"), ("minmana", "1"),
            ("manashift", "8"), ("mana", "7"), ("lvlmana", "0"), ("interrupt", "1"), ("calc1", "par2"), ("Param1", "25"),
            ("Param2", "35"), ("ResultFlags", "5"), ("HitFlags", "2"), ("HitClass", "109"), ("HitShift", "8"), ("EType", "ltng"),
        ])
    }

    #[test]
    fn row_values_and_refusals() {
        let skill = fixture();
        let s = read_source(&skill).unwrap();
        assert_eq!((s.range, s.knockback_pct), (25, 35));
        for rank in [1, 2, 20, 99] {
            assert_eq!(s.mana.cost256(rank), 7 * 256, "rank {rank}");
        }
        for (key, value) in [("srvstfunc", "0"), ("srvdofunc", "20"), ("aurarangecalc", "ln12"), ("EType", "fire"), ("usemanaondo", "1"), ("TargetItem", ""), ("Param1", "0"), ("Param2", "101"), ("*Id", "42")] {
            let mut bad = skill.clone();
            bad.insert(key.into(), value.into());
            assert!(read_source(&bad).is_err(), "{key} {value}");
        }
    }

    /// LEGACY SrvSt12: inclusive squared distance at par1, then hostility, then the town rooms of both units.
    #[test]
    fn start_rule_range_hostility_and_town() {
        let c = [100, 100];
        assert_eq!(start_rule(c, [125, 100], 25, true, false, false), Ok(()), "exactly on the radius");
        assert_eq!(start_rule(c, [115, 120], 25, true, false, false), Ok(()), "15^2 + 20^2 = 25^2");
        assert!(start_rule(c, [126, 100], 25, true, false, false).is_err(), "one sub-tile out");
        assert!(start_rule(c, [118, 118], 25, true, false, false).is_err(), "18^2 * 2 = 648 > 625");
        assert!(start_rule(c, [110, 100], 25, false, false, false).is_err(), "not hostile");
        assert!(start_rule(c, [110, 100], 25, true, true, false).is_err(), "target in town");
        assert!(start_rule(c, [110, 100], 25, true, false, true).is_err(), "caster in town");
    }

    /// LEGACY SrvDo021 at the release: identity, then alive, hostile, the target's town room and the caster's; no
    /// range input exists, so a unit that moved away is still hit.
    #[test]
    fn release_rule_identity_death_hostility_and_town() {
        assert_eq!(release_rule(true, true, true, false, false), Ok(()));
        assert_eq!(release_rule(false, false, false, false, false), Err(Skip::Gone), "removed or another life");
        assert_eq!(release_rule(true, false, true, false, false), Err(Skip::Dead), "died during the cast");
        assert_eq!(release_rule(true, true, false, false, false), Err(Skip::NotHostile), "converted or friendly");
        assert_eq!(release_rule(true, true, true, true, false), Err(Skip::TargetInTown));
        assert_eq!(release_rule(true, true, true, false, true), Err(Skip::CasterInTown));
        assert_eq!(release_rule(true, false, false, true, true), Err(Skip::Dead), "SrvDo021 order: death before hostility and town");
        assert_eq!(release_rule(true, true, false, true, true), Err(Skip::NotHostile), "hostility before town");
    }

    /// A Telekinesis hit nobody armed, or another skill's hit, is not touched by the recheck.
    #[test]
    fn release_recheck_only_takes_armed_telekinesis_hits() {
        assert_eq!(release_admits(u64::MAX - 7, "Static Field"), None);
        assert_eq!(release_admits(u64::MAX - 7, NAME), None);
    }

    /// The installed row: range 25, knockback 35, 7 mana.
    #[test]
    fn installed_telekinesis_row() {
        let game = d2r_assets::gamefiles::require();
        let excel = |name: &str| game.read(&format!("data/global/excel/{name}")).unwrap_or_else(|e| panic!("{name}: {}", e.0));
        let skills = excel("skills.txt");
        let skills = tsv_rows(&skills);
        let skill = skills.iter().find(|r| int(r, "*Id") == Some(ID as i32)).expect("skills.txt row 43");
        let s = read_source(skill).unwrap();
        assert_eq!((s.range, s.knockback_pct, s.mana.cost256(20)), (25, 35, 1792));
    }
}
