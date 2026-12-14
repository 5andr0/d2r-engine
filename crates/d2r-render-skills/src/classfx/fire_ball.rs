//! Sorceress Fire Ball 47 on the ordinary cast path, the same rule as Fire Bolt 36: the installed default
//! missile keeps its cast table-chain visuals (trail sparks and impact material are fireball47's), the
//! missile is built at the Sorceress cast action's release point, and the installed rank cost is charged
//! once from the live pool there. The viewer charges at the release; the original payment instant (cast
//! start or action frame) is not source-verified. `D2R_FIRE_BALL_ACTION47=0` restores the unpaid build at the press.
use super::transformed_melee::ManaCost;
use super::{int, Read};
use crate::map_units::with_units;
use d2r_game::missile_collision::MissileRow;
use d2r_game::skills::Tsv;
use std::collections::BTreeMap;
use std::sync::RwLock;

pub const ID: u32 = 47;
const NAME: &str = "Fire Ball";
pub(crate) const MISSILE: &str = "fireball";
pub(crate) const OFF_ENV: &str = "D2R_FIRE_BALL_ACTION47";

struct Source {
    mana: ManaCost,
}

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);

/// Validate the installed Fire Ball rows; `publish` makes the result the live source.
pub(super) fn install(read: Read, skill: &BTreeMap<String, String>, publish: bool) -> Result<(), String> {
    let source = read_source(read, skill);
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Fire Ball source lock poisoned")?;
        *live = None;
        return source.map(|source| *live = Some(source));
    }
    source.map(|_| ())
}

fn read_source(read: Read, skill: &BTreeMap<String, String>) -> Result<Source, String> {
    let text = |key: &str| skill.get(key).map(|value| value.trim().trim_matches('"')).unwrap_or("");
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Fire Ball *Id".into());
    }
    for (key, value) in [("skill", NAME), ("charclass", "sor"), ("anim", "SC"), ("srvmissile", MISSILE), ("EType", "fire")] {
        if text(key) != value {
            return Err(format!("unsupported Fire Ball {key}"));
        }
    }
    // The classic default missile creation: no server start or do function of its own.
    if ["srvstfunc", "srvdofunc", "srvmissilea", "srvmissileb"].into_iter().any(|key| !matches!(text(key), "" | "0")) {
        return Err("Fire Ball no longer uses the default missile creation".into());
    }
    let missiles = Tsv::parse(&read(super::cast::MISSILES_TXT)?);
    let row = MissileRow::find(&missiles, MISSILE).ok_or("Fire Ball missile missing")?;
    if !matches_row(&row) {
        return Err("Fire Ball missile callbacks or contact rule differ from the supported source".into());
    }
    Ok(Source { mana: ManaCost::parse(skill)? })
}

/// The supported installed `fireball` row: straight server/client movement, the area hit callback,
/// removal on the first contact and the `explodingarrowexp` impact.
pub(crate) fn matches_row(row: &MissileRow) -> bool {
    row.id == 62
        && row.name == MISSILE
        && row.skill == NAME
        && (row.srv_do_func, row.clt_do_func, row.srv_hit_func) == (1, 1, 1)
        && row.collide_type == 3
        && row.collide_kill
        && row.size == 1
        && row.accel == 0
        && row.explosion_missile == "explodingarrowexp"
}

pub(crate) fn installed() -> bool {
    SOURCE.read().is_ok_and(|source| source.is_some())
}

/// The release build and its payment are on (installed rows, no off switch).
pub fn on() -> bool {
    installed() && std::env::var(OFF_ENV).map_or(true, |value| value.trim() != "0")
}

fn cast_rank() -> Option<i32> {
    with_units(|reg| reg.damage_tables().map(|tables| tables.level)).filter(|&rank| rank > 0)
}

/// The installed cast charge in 1/256 mana at the active skill rank.
pub(crate) fn release_cost256() -> Result<i32, &'static str> {
    let source = SOURCE.read().map_err(|_| "Fire Ball source lock poisoned")?;
    let source = source.as_ref().ok_or("Fire Ball source unavailable")?;
    Ok(source.mana.cost256(cast_rank().ok_or("Fire Ball cast rank unavailable")?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_monsters as monster;
    use crate::map_particles::cast::{self, tsv_rows};
    use crate::map_units::DamageRule;

    fn installed_files() -> impl Fn(&str) -> Result<Vec<u8>, String> {
        let files = d2r_assets::gamefiles::require();
        move |path: &str| files.read(path).map_err(|error| error.to_string())
    }

    fn table(read: &dyn Fn(&str) -> Result<Vec<u8>, String>, name: &str) -> String {
        String::from_utf8_lossy(&read(&format!("data/global/excel/{name}.txt")).unwrap()).into_owned()
    }

    /// Installed rows: the rank cost (mana 10, lvlmana 1, manashift 7), the fire table at the skill-test
    /// rank, the shared hth_cast release and the release travel route.
    #[test]
    #[ignore = "changes process-global skill, unit or player state that parallel tests read; run alone with --include-ignored --exact"]
    fn installed_fire_ball_cost_damage_and_action() {
        let read = installed_files();
        let (skills, missiles) = (table(&read, "skills"), table(&read, "missiles"));
        let rows = tsv_rows(skills.as_bytes());
        let row = rows.iter().find(|row| int(row, "*Id") == Some(ID as i32)).unwrap();
        install(&read, row, true).unwrap();
        assert!(installed());
        let source = SOURCE.read().unwrap();
        let mana = &source.as_ref().unwrap().mana;
        // (10 + 1 * (rank - 1)) << 7: 5 mana at rank 1, 14.5 at the skill-test rank 20.
        for (rank, cost) in [(1, 1280), (20, 3712)] {
            assert_eq!(mana.cost256(rank), cost, "rank {rank}");
        }
        drop(source);
        for rank in [1, 20] {
            let tables = monster::damage_tables(&skills, &missiles, None, rank).unwrap();
            let rule = tables.rule(NAME, Some(MISSILE));
            eprintln!("Fire Ball rank {rank}: {rule:?}");
            assert!(matches!(rule, DamageRule::Table { elem: 2, .. }), "rank {rank}: {rule:?}");
        }
        let timelines: serde_json::Value = serde_json::from_slice(
            &read("data/hd/character/player/sorceress/animation/combined.timelines").unwrap(),
        )
        .unwrap();
        let release = cast::clip_release(&timelines, "hth_cast").unwrap();
        assert!((release.time - 1. / 3.).abs() < 1e-6, "{release:?}");
        if super::super::on() && on() {
            assert_eq!(super::super::action_projectile_class(ID), Some("sor"));
            assert!(super::super::class_ring_travel_from_release(ID, MISSILE));
        }
    }
}
