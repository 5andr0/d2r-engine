//! Sorceress Ice Bolt 39 on the ordinary cast path (CL1.skill-39), the Fire Bolt 36 rule: the installed default
//! missile keeps its approved cast table-chain visuals, flight, contacts and `iceexplode` impact; the missile is
//! built at the Sorceress cast action's release point (hth_cast 1/3 s) and the installed cost (mana 3, manashift 8:
//! 768/256 at every rank) is charged once from the live pool there; a release the pool cannot cover is refused.
//! The viewer charges at the release; the original payment instant (cast start or action frame) is not
//! source-verified. `D2R_ICE_BOLT_ACTION39=0` restores the unpaid build at the press.
//!
//! Cold hit: the shared hit path (hitend) deals the installed cold table at the skill-test rank and applies the
//! chill from the skill's elemental length, which its once-per-load table evaluates at level 1. Classic
//! `SKILLS_GetElementalLength` / `MISSILE_CalculateDamageData` take the cast's skill level, so this file gives the
//! hitend HOOK Ice Bolt's length at the same rank as its damage: `ELen` 150 + `ELevLen1..3` 35 per level
//! (815 frames at rank 20), synergy term 0 (HOST POLICY, no other skill points). `D2R_ICE_BOLT_COLD_RANK39=0` keeps
//! the level-1 length.
use super::transformed_melee::ManaCost;
use super::{int, Read};
use crate::map_units::with_units;
use d2r_game::missile_collision::MissileRow;
use d2r_game::missile_unit_hit::{missile_cold_lengths, skill_elemental_length};
use d2r_game::skills::Tsv;
use std::collections::BTreeMap;
use std::sync::RwLock;

pub(crate) const ID: u32 = 39;
const NAME: &str = "Ice Bolt";
pub(crate) const MISSILE: &str = "icebolt";
pub(crate) const OFF_ENV: &str = "D2R_ICE_BOLT_ACTION39";
pub(crate) const COLD_RANK_ENV: &str = "D2R_ICE_BOLT_COLD_RANK39";

struct Source {
    mana: ManaCost,
    e_len: i32,
    lev_len: [i32; 3],
    src_dam: i32,
}

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);

/// Validate the installed Ice Bolt rows; `publish` makes the result the live source.
pub(super) fn install(read: Read, skill: &BTreeMap<String, String>, publish: bool) -> Result<(), String> {
    let source = read_source(read, skill);
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Ice Bolt source lock poisoned")?;
        *live = None;
        return source.map(|source| *live = Some(source));
    }
    source.map(|_| ())
}

fn read_source(read: Read, skill: &BTreeMap<String, String>) -> Result<Source, String> {
    let text = |key: &str| skill.get(key).map(|value| value.trim().trim_matches('"')).unwrap_or("");
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Ice Bolt *Id".into());
    }
    for (key, value) in [("skill", NAME), ("charclass", "sor"), ("anim", "SC"), ("srvmissile", MISSILE), ("EType", "cold")] {
        if text(key) != value {
            return Err(format!("unsupported Ice Bolt {key}"));
        }
    }
    // The classic default missile creation: no server start or do function of its own.
    if ["srvstfunc", "srvdofunc", "srvmissilea", "srvmissileb"].into_iter().any(|key| !matches!(text(key), "" | "0")) {
        return Err("Ice Bolt no longer uses the default missile creation".into());
    }
    // The cold length synergy term is not modelled (no other skill points): refuse a row that would need it.
    if !text("ELenSymPerCalc").is_empty() {
        return Err("Ice Bolt ELenSymPerCalc is not supported".into());
    }
    let missiles = Tsv::parse(&read(super::cast::MISSILES_TXT)?);
    let row = MissileRow::find(&missiles, MISSILE).ok_or("Ice Bolt missile missing")?;
    if !matches_row(&row) {
        return Err("Ice Bolt missile callbacks or contact rule differ from the supported source".into());
    }
    let lev_len = std::array::from_fn(|i| int(skill, &format!("ELevLen{}", i + 1)).unwrap_or(0));
    Ok(Source { mana: ManaCost::parse(skill)?, e_len: int(skill, "ELen").unwrap_or(0), lev_len, src_dam: int(skill, "SrcDam").unwrap_or(0) })
}

/// The supported installed `icebolt` row: straight server/client movement, generic unit and wall contacts,
/// removal on the first hit and the `iceexplode` impact.
pub(crate) fn matches_row(row: &MissileRow) -> bool {
    row.id == 59
        && row.name == MISSILE
        && row.skill == NAME
        && (row.srv_do_func, row.clt_do_func, row.srv_hit_func, row.srv_dmg_func) == (1, 1, 0, 0)
        && row.collide_type == 3
        && row.collide_kill
        && row.size == 1
        && !row.to_hit
        && row.accel == 0
        && row.explosion_missile == "iceexplode"
}

pub(crate) fn installed() -> bool {
    SOURCE.read().is_ok_and(|source| source.is_some())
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
    let source = SOURCE.read().map_err(|_| "Ice Bolt source lock poisoned")?;
    let source = source.as_ref().ok_or("Ice Bolt source unavailable")?;
    Ok(source.mana.cost256(cast_rank().ok_or("Ice Bolt cast rank unavailable")?))
}

/// The (cold, freeze) lengths of one Ice Bolt hit at `rank` (`row_cold_lengths` with the skill's own rank).
fn cold_lengths_at(source: &Source, row: &MissileRow, rank: i32) -> (i32, i32) {
    let length = skill_elemental_length(source.e_len, source.lev_len, 0, rank);
    let src = if row.src_damage == -1 || row.src_damage == 255 { 0 } else { source.src_dam };
    missile_cold_lengths("cold", length, src, row.srv_dmg_func, row.d_param1)
}

/// Ice Bolt's chill length at the skill-test rank (the damage rank, HOST POLICY
/// `D2R_SKILL_LEVEL`). None for every other skill / missile, when not installed or `D2R_ICE_BOLT_COLD_RANK39=0`.
/// Lock-free apart from the lane source (callers may hold the units registry).
pub(crate) fn cold_lengths(skill: &str, row: &MissileRow) -> Option<(i32, i32)> {
    if skill != NAME || row.name != MISSILE || !installed() || std::env::var(COLD_RANK_ENV).is_ok_and(|value| value.trim() == "0") {
        return None;
    }
    let source = SOURCE.read().ok()?;
    let rank = crate::map_monsters::skill_level().0;
    Some(cold_lengths_at(source.as_ref()?, row, rank))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_monsters as monster;
    use crate::map_particles::cast::{self, tsv_rows};
    use crate::map_particles::hitend::UnitFlight;
    use crate::map_units::{D2Seed, DamageRule, UnitKind, UnitRegistry};
    use d2r_game::walkability::CollisionGrid;
    use std::sync::Arc;

    fn installed_files() -> impl Fn(&str) -> Result<Vec<u8>, String> {
        let files = d2r_assets::gamefiles::require();
        move |path: &str| files.read(path).map_err(|error| error.to_string())
    }

    fn table(read: &dyn Fn(&str) -> Result<Vec<u8>, String>, name: &str) -> String {
        String::from_utf8_lossy(&read(&format!("data/global/excel/{name}.txt")).unwrap()).into_owned()
    }

    /// Installed rows: cost at every rank, the cold table at ranks 1 and 20, the chill length ladder, the
    /// Sorceress cast action that releases the bolt and the release travel route.
    #[test]
    #[ignore = "changes process-global skill, unit or player state that parallel tests read; run alone with --include-ignored --exact"]
    fn installed_ice_bolt_cost_damage_length_and_action() {
        let read = installed_files();
        let (skills, missiles) = (table(&read, "skills"), table(&read, "missiles"));
        let rows = tsv_rows(skills.as_bytes());
        let row = rows.iter().find(|row| int(row, "*Id") == Some(ID as i32)).unwrap();
        // Not published: the live source would change the shared hitend tests' Ice Bolt chill in this process.
        install(&read, row, false).unwrap();
        let missile = MissileRow::find(&Tsv::parse(missiles.as_bytes()), MISSILE).unwrap();
        assert!(matches_row(&missile));
        {
            let source = read_source(&read, row).unwrap();
            let source = &source;
            // mana 3, lvlmana 0, minmana 1, manashift 8: 3 mana at every rank.
            for rank in [1, 20, 60] {
                assert_eq!(source.mana.cost256(rank), 768, "rank {rank}");
            }
            // ELen 150, ELevLen 35 / 35 / 35: 6 s at rank 1, 32.6 s at rank 20, cold only (no freeze).
            for (rank, frames) in [(1, 150), (2, 185), (20, 815)] {
                assert_eq!(cold_lengths_at(source, &missile, rank), (frames, 0), "rank {rank}");
            }
        }
        // HitShift 7: EMin 6 / EMax 10, + 2 / 3 per level 2-8, 4 / 5 for 9-16, 6 / 7 from 17.
        for (rank, range) in [(1, [768, 1280]), (20, [9728, 12672])] {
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

    /// Generic contact on the installed row: one cold packet at the skill-test rank, removal and the original
    /// `iceexplode` impact; a target one plus-footprint beside the line is not touched.
    #[test]
    #[ignore = "changes process-global skill, unit or player state that parallel tests read; run alone with --include-ignored --exact"]
    fn installed_ice_bolt_hits_with_table_cold_and_explodes() {
        let read = installed_files();
        let (skills, missiles) = (table(&read, "skills"), table(&read, "missiles"));
        let (monstats, ext) = (table(&read, "monstats"), table(&read, "monstats2"));
        let row = Arc::new(MissileRow::find(&Tsv::parse(missiles.as_bytes()), MISSILE).unwrap());
        assert!(matches_row(&row));
        let mut reg = UnitRegistry::new();
        reg.set_damage_tables(Some(monster::damage_tables(&skills, &missiles, None, 20).unwrap()), D2Seed::for_unit(39, 0));
        let (kind, _) = monster::kind_from_tables(UnitKind::blank("quillrat1", "quillrat1"), &monstats, &ext);
        let kind = reg.add_kind(kind);
        let grid = Arc::new(CollisionGrid { width: 96, height: 32, flags: vec![0; 3072], known: vec![1; 3072], sha256: String::new() });
        let origin = [21., 0., 21.];
        let spawn = |reg: &mut UnitRegistry, at: [f32; 3]| {
            let id = reg.spawn(kind, at, 0.);
            let unit = reg.unit_mut(id).unwrap();
            (unit.hp, unit.hp_max, unit.hp256) = (100, 100, 100 * 256);
            id
        };
        let target = spawn(&mut reg, [41., 0., 21.]);
        let beside = spawn(&mut reg, [31., 0., 25.]);
        let mut flight = UnitFlight::straight(row.clone(), grid, origin, [1., 0., 0.], NAME, ID);
        let strikes = flight.advance(3., 0, &mut reg, &|_| origin);
        assert!(flight.done);
        assert_eq!(strikes.len(), 1, "{strikes:?}");
        let strike = &strikes[0];
        assert_eq!(strike.unit as u64, target);
        assert!(strike.removed && strike.damaged && strike.dealt);
        assert_eq!(strike.hit.explosion.as_ref().map(|e| e.name.as_str()), Some("iceexplode"));
        assert_eq!(strike.hit.hit_sound.as_deref(), Some("impact_cold_1"));
        let left = reg.unit(target).unwrap().hp256;
        let resist = reg.unit(target).map(|u| reg.kind(u.kind).resist[4]).unwrap();
        let lost = 100 * 256 - left;
        let scale = |v: i32| v * (100 - resist) / 100;
        assert!((scale(9728) - 256..=scale(12_672)).contains(&lost), "lost {lost} at cold resist {resist}");
        assert_eq!(reg.unit(beside).unwrap().hp256, 100 * 256);
        println!("Ice Bolt rank 20: target lost {lost}/256 at cold resist {resist}; impact iceexplode");
    }
}
