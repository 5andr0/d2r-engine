//! Sorceress Charged Bolt 38 on the ordinary cast path (CL1.skill-38), the Fire Bolt 36 / Ice Bolt 39 rule on the
//! approved castapi port (sorclight `chargedbolt`): the bolts keep the approved path builder, motion71
//! step, particle program and seeds; they are built at the Sorceress cast action's release point (hth_cast 1/3 s)
//! and the installed cost (mana 24, lvlmana 4, manashift 5, minmana 1: 768/256 at rank 1, 3200/256 at rank 20) is
//! charged once from the live pool there; a release the pool cannot cover is refused (no bolt, no travel voice).
//! The viewer charges at the release; the original payment instant is not source-verified.
//! `D2R_CHARGED_BOLT_ACTION38=0` restores the unpaid build at the press.
//!
//! Count: the installed `calc1` min(24, ln12) (Param1 3, Param2 1) takes the cast's skill level in the classic
//! `SKILLS_SrvDo017_ChargedBolt`; the port evaluated it at the authored level 1 (3 bolts) while the damage table
//! already used the skill-test rank. The plan HOOK takes the same rank (HOST POLICY `D2R_SKILL_LEVEL`, default 20:
//! 22 bolts). `D2R_CHARGED_BOLT_RANK38=0` keeps the authored level 1.
//!
//! Hits: the shared hitend per-update test on each drawn bolt path (CollideKill, Size 1), lightning table
//! damage at the rank (HitShift 7, EMin 4 / EMax 8 + 1 / 2 / 3 / 4 per level band: 13.5..15.5 at rank 20).
use super::transformed_melee::ManaCost;
use super::{int, Read};
use crate::map_units::with_units;
use d2r_game::missile_collision::MissileRow;
use d2r_game::skills::Tsv;
use std::collections::BTreeMap;
use std::sync::RwLock;

pub(crate) const ID: u32 = 38;
const NAME: &str = "Charged Bolt";
pub(crate) const MISSILE: &str = "chargedbolt";
pub(crate) const OFF_ENV: &str = "D2R_CHARGED_BOLT_ACTION38";
pub(crate) const RANK_ENV: &str = "D2R_CHARGED_BOLT_RANK38";

struct Source {
    mana: ManaCost,
    count: (i32, i32),
    /// Move-test mask of the installed CollideType (0x184 for type 3), the wall contact of `charged_bolt_path`.
    move_test_mask: u16,
}

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);

/// Validate the installed Charged Bolt rows; `publish` makes the result the live source.
pub(super) fn install(read: Read, skill: &BTreeMap<String, String>, publish: bool) -> Result<(), String> {
    let source = read_source(read, skill);
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Charged Bolt source lock poisoned")?;
        *live = None;
        return source.map(|source| *live = Some(source));
    }
    source.map(|_| ())
}

fn read_source(read: Read, skill: &BTreeMap<String, String>) -> Result<Source, String> {
    let text = |key: &str| skill.get(key).map(|value| value.trim().trim_matches('"').replace(' ', "")).unwrap_or_default();
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Charged Bolt *Id".into());
    }
    for (key, value) in [("skill", "ChargedBolt"), ("charclass", "sor"), ("anim", "SC"), ("srvdofunc", "17"), ("srvmissilea", MISSILE), ("calc1", "min(24,ln12)"), ("EType", "ltng")] {
        if text(key) != value {
            return Err(format!("unsupported Charged Bolt {key}"));
        }
    }
    if !matches!(text("srvstfunc").as_str(), "" | "0") {
        return Err("Charged Bolt has a server start function".into());
    }
    let missiles = Tsv::parse(&read(super::cast::MISSILES_TXT)?);
    let row = MissileRow::find(&missiles, MISSILE).ok_or("Charged Bolt missile missing")?;
    if !matches_row(&row) {
        return Err("Charged Bolt missile callbacks or contact rule differ from the supported source".into());
    }
    let count = (int(skill, "Param1").unwrap_or(0), int(skill, "Param2").unwrap_or(0));
    Ok(Source { mana: ManaCost::parse(skill)?, count, move_test_mask: row.move_test_mask() })
}

/// The supported installed `chargedbolt` row: the generic server movement on the path, no own hit / damage
/// function, unit and wall contacts, removal on the first hit, Size 1, no explosion.
pub(crate) fn matches_row(row: &MissileRow) -> bool {
    row.id == 56
        && row.name == MISSILE
        && row.skill == NAME
        && (row.srv_do_func, row.srv_hit_func, row.srv_dmg_func) == (1, 0, 0)
        && row.collide_type == 3
        && row.collide_kill
        && row.size == 1
        && !row.to_hit
        && row.explosion_missile.is_empty()
}

pub(crate) fn installed() -> bool {
    SOURCE.read().is_ok_and(|source| source.is_some())
}

/// Move-test mask of the installed row (None before the install).
pub(crate) fn move_test_mask() -> Option<u16> {
    SOURCE.read().ok().and_then(|source| source.as_ref().map(|source| source.move_test_mask))
}

/// The release build and its payment are on (installed rows, no off switch).
pub(crate) fn on() -> bool {
    installed() && std::env::var(OFF_ENV).map_or(true, |value| value.trim() != "0")
}

fn cast_rank() -> Option<i32> {
    with_units(|reg| reg.damage_tables().map(|tables| tables.level)).filter(|&rank| rank > 0)
}

/// The installed cast charge in 1/256 mana at the active skill rank.
pub(crate) fn release_cost256() -> Result<i32, &'static str> {
    let source = SOURCE.read().map_err(|_| "Charged Bolt source lock poisoned")?;
    let source = source.as_ref().ok_or("Charged Bolt source unavailable")?;
    Ok(source.mana.cost256(cast_rank().ok_or("Charged Bolt cast rank unavailable")?))
}

/// The bolt count of the installed calc1 at `rank`: min(24, Param1 + (rank - 1) * Param2), as `plan`.
fn count_at(source: &Source, rank: i32) -> i32 {
    (source.count.0 + (rank - 1) * source.count.1).clamp(0, 24)
}

/// The level of the bolt plan. The Sorceress plans load before this lane's
/// install, so this reads only the switches: the skill-test rank (HOST POLICY `D2R_SKILL_LEVEL`) while the classes
/// lane is on, None (the authored level 1) with `D2R_CHARGED_BOLT_RANK38=0`. `plan` still validates calc1 / ln12.
pub(crate) fn plan_level() -> Option<i32> {
    if !super::on() || std::env::var(RANK_ENV).is_ok_and(|value| value.trim() == "0") {
        return None;
    }
    Some(crate::map_monsters::skill_level().0.max(1))
}

/// Install receipt detail: the charge and the count at the skill-test rank.
pub(super) fn receipt() -> String {
    let rank = crate::map_monsters::skill_level().0.max(1);
    let Ok(source) = SOURCE.read() else { return String::new() };
    let Some(source) = source.as_ref() else { return String::new() };
    let level = plan_level();
    format!(
        "rank {rank}: cost {}/256, {} bolts at the plan level {} ({})",
        source.mana.cost256(rank),
        count_at(source, level.unwrap_or(1)),
        level.unwrap_or(1),
        if level.is_some() { format!("skill-test rank; {RANK_ENV}=0 keeps the authored level 1") } else { "authored level 1".into() },
    ) + &format!(
        "; wall contact {} (classic move-test mask {:#x}, {}=0 off); unit heading {} ({}=0 keeps the common aim); client hit 10 {} ({}=0 off)",
        if super::charged_bolt_path::walls_on() { "on" } else { "off" },
        source.move_test_mask,
        super::charged_bolt_path::WALL_ENV,
        if super::charged_bolt_path::heading_on() { "per segment" } else { "common aim" },
        super::charged_bolt_path::HEADING_ENV,
        if super::charged_bolt_hit::hit_on() { "ProgOverlay on the struck unit" } else { "off" },
        super::charged_bolt_hit::HIT_ENV,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_monsters as monster;
    use crate::map_particles::castapi::chargedbolt::{self as port, ChargedMotion};
    use crate::map_particles::cast::{self, tsv_rows};
    use crate::map_particles::hitend::UnitFlight;
    use crate::map_units::{D2Seed, DamageRule, UnitKind, UnitRegistry};
    use std::sync::Arc;

    fn installed_files() -> impl Fn(&str) -> Result<Vec<u8>, String> {
        let files = d2r_assets::gamefiles::require();
        move |path: &str| files.read(path).map_err(|error| error.to_string())
    }

    fn table(read: &dyn Fn(&str) -> Result<Vec<u8>, String>, name: &str) -> String {
        String::from_utf8_lossy(&read(&format!("data/global/excel/{name}.txt")).unwrap()).into_owned()
    }

    /// Installed rows: rank cost, rank count, the lightning table at ranks 1 and 20, the release action and the
    /// release-only travel route.
    #[test]
    fn installed_charged_bolt_cost_count_damage_and_action() {
        let read = installed_files();
        let (skills, missiles) = (table(&read, "skills"), table(&read, "missiles"));
        let rows = tsv_rows(skills.as_bytes());
        let row = rows.iter().find(|row| int(row, "*Id") == Some(ID as i32)).unwrap();
        install(&read, row, false).unwrap();
        let missile = MissileRow::find(&Tsv::parse(missiles.as_bytes()), MISSILE).unwrap();
        assert!(matches_row(&missile));
        assert_eq!((missile.vel, missile.range), (12, 98));
        let source = read_source(&read, row).unwrap();
        // (24 + 4 * (rank - 1)) << 5, at least minmana 1.
        for (rank, cost) in [(1, 768), (2, 896), (20, 3200), (60, 8320)] {
            assert_eq!(source.mana.cost256(rank), cost, "rank {rank}");
        }
        for (rank, count) in [(1, 3), (2, 4), (20, 22), (22, 24), (60, 24)] {
            assert_eq!(count_at(&source, rank), count, "rank {rank}");
            assert_eq!(port::plan(&read, rank).unwrap().count, count as usize, "plan rank {rank}");
        }
        // HitShift 7: EMin 4 / EMax 8, + 1 per level 2-8 and 9-16, + 2 for 17-22.
        for (rank, range) in [(1, [512, 1024]), (20, [3456, 3968])] {
            let tables = monster::damage_tables(&skills, &missiles, None, rank).unwrap();
            match tables.rule(NAME, Some(MISSILE)) {
                DamageRule::Table { row, range256, .. } => assert_eq!((row.as_str(), range256), (NAME, range), "rank {rank}"),
                other => panic!("rank {rank}: {other:?}"),
            }
        }
        let timelines: serde_json::Value = serde_json::from_slice(
            &read("data/hd/character/player/sorceress/animation/combined.timelines").unwrap(),
        )
        .unwrap();
        let release = cast::clip_release(&timelines, "hth_cast").unwrap();
        assert!((release.time - 1. / 3.).abs() < 1e-6, "{release:?}");
        if super::super::on() && on() {
            assert!(super::super::class_ring_travel_from_release(ID, MISSILE));
            assert_eq!(super::super::action_projectile_class(ID), Some("sor"));
        }
    }

    /// The rank-20 spread on the approved port: 22 bolts from one origin cell toward one target, each on its own
    /// seeded mode-10 path for the full lifetime min(Range 98, 77) = 77 updates, all distinct, none beyond the
    /// axis step bound, fanned to both sides of the aim.
    #[test]
    fn installed_charged_bolt_rank_spread_and_range() {
        let read = installed_files();
        let plan = port::plan(&read, 20).unwrap();
        assert_eq!((plan.count, plan.lifetime_ticks, plan.vel, plan.stored_vel), (22, 77, 12, 2304));
        let (origin, target) = ([301.0, 0.0, 201.0], [341.0, 0.0, 201.0]);
        let lanes = port::lanes(&plan, origin, target);
        assert_eq!(lanes.len(), 22);
        let bound = port::axis_speed(&plan) * port::life_s(plan.lifetime_ticks) + 1.0;
        let mut ends = Vec::new();
        let (mut left, mut right) = (0, 0);
        for lane in &lanes {
            assert_eq!(lane.origin_cell, port::world_cell(origin));
            assert_eq!(lane.lifetime_ticks, 77);
            assert_eq!(lane.path.points.len(), 77 / 2 + 1);
            let end = lane.offset_after(77);
            let dist = (end[0] * end[0] + end[2] * end[2]).sqrt();
            assert!(dist <= bound, "lane {} end {end:?} beyond {bound}", lane.lane);
            assert!(end[0] > 0.0, "lane {} does not advance toward the target: {end:?}", lane.lane);
            if end[2] < 0.0 { left += 1 } else if end[2] > 0.0 { right += 1 }
            ends.push([(end[0] * 100.0).round() as i64, (end[2] * 100.0).round() as i64]);
        }
        ends.sort();
        ends.dedup();
        assert!(ends.len() >= 18, "{} distinct end points of 22", ends.len());
        assert!(left > 0 && right > 0, "spread to both sides: {left} / {right}");
        println!("Charged Bolt rank 20: 22 bolts, {} distinct ends, {left} left / {right} right, bound {bound:.2}", ends.len());
    }

    /// A rank-20 bolt on its drawn port path strikes the unit standing on it once with lightning table damage and
    /// is removed (CollideKill); the hit path is the shared hitend per-update test.
    #[test]
    #[ignore = "changes process-global skill, unit or player state that parallel tests read; run alone with --include-ignored --exact"]
    fn installed_charged_bolt_path_hits_with_rank_table() {
        let read = installed_files();
        let (skills, missiles) = (table(&read, "skills"), table(&read, "missiles"));
        let (monstats, ext) = (table(&read, "monstats"), table(&read, "monstats2"));
        let row = Arc::new(MissileRow::find(&Tsv::parse(missiles.as_bytes()), MISSILE).unwrap());
        let plan = port::plan(&read, 20).unwrap();
        let (origin, target) = ([301.0, 0.0, 201.0], [341.0, 0.0, 201.0]);
        let lane = port::lanes(&plan, origin, target).remove(5);
        let anchor = port::cell_centre_world(port::world_cell(origin), 0.0);
        let on_path = lane.offset_after(30);
        let at = [anchor[0] + on_path[0], 0.0, anchor[2] + on_path[2]];
        let mut reg = UnitRegistry::new();
        reg.set_damage_tables(Some(monster::damage_tables(&skills, &missiles, None, 20).unwrap()), D2Seed::for_unit(38, 0));
        let (kind, _) = monster::kind_from_tables(UnitKind::blank("quillrat1", "quillrat1"), &monstats, &ext);
        let kind = reg.add_kind(kind);
        let id = reg.spawn(kind, at, 0.);
        {
            let unit = reg.unit_mut(id).unwrap();
            (unit.hp, unit.hp_max, unit.hp256) = (100, 100, 100 * 256);
        }
        let motion = ChargedMotion::new(lane.clone(), anchor, target);
        let pos = |age: f32| {
            let d = motion.path(age).0;
            [anchor[0] + d[0], 0.0, anchor[2] + d[2]]
        };
        let mut flight = UnitFlight::path(row, lane.lifetime_ticks as i32, NAME, ID);
        let strikes = flight.advance(lane.life_s() + 0.2, 0, &mut reg, &pos);
        assert_eq!(strikes.len(), 1, "{strikes:?}");
        let strike = &strikes[0];
        assert_eq!(strike.unit as u64, id);
        assert!(strike.removed && strike.damaged && strike.dealt && flight.done);
        assert!(strike.tick <= 31, "struck at update {} (unit on update 30)", strike.tick);
        let resist = reg.unit(id).map(|u| reg.kind(u.kind).resist[3]).unwrap();
        let lost = 100 * 256 - reg.unit(id).unwrap().hp256;
        let scale = |v: i32| v * (100 - resist) / 100;
        assert!((scale(3456) - 256..=scale(3968)).contains(&lost), "lost {lost} at lightning resist {resist}");
        println!("Charged Bolt rank 20 lane 5: struck at update {}, lost {lost}/256 at lightning resist {resist}", strike.tick);
    }
}
