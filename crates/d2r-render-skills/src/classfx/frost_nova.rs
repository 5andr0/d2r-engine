//! Sorceress Frost Nova 44 in ordinary Play (CL1.skill-44). What already ran before this file and stays as it is:
//! the cast table chain builds the installed ring (srvdofunc 22, 64 `frostnova` missiles along the offset tables,
//! velocity calc1 0 + Vel 24, Accel -1000, Range 14) with the approved Frost Nova program; the runcast nova follow
//! (USER-REQUESTED AUTHORED DEVIATION, `D2R_NOVA_FOLLOW=0` off); the hitend contacts (NextHit / NextDelay 4,
//! no CollideKill: each unit is hit once per cast, the missile passes through); the cold damage from the installed
//! skill table at the skill-test rank (damage tables at HOST POLICY `D2R_SKILL_LEVEL`) and the chill through the
//! shared chill registry (cold resist, monstats coldeffect). Missing before this file, added here:
//!
//! - release (LEGACY D2MOO 2eef3a65 SkillSor.cpp 595-619 `SKILLS_SrvDo022_NovaAttack`): the ring is created by the
//!   do function, i.e. at the cast action's release point (Sorceress `SC` clip AnimationReleasePoint), not at the
//!   press. The table chain now waits for the release like Ice Bolt / Fire Ball (`action_projectile_class`).
//! - mana (LEGACY Skills.cpp 2385-2490 `SKILLS_StartSkill` / around 2610 `SKILLS_ExecuteSkill`): the row has no
//!   start function, so the cost is consumed by ExecuteSkill at the do frame. Installed mana 9, lvlmana 1, minmana
//!   1, manashift 8: (9 + rank - 1) mana, 2304/256 at rank 1, 7168/256 at rank 20; checked at the release (refused
//!   release = no ring) and paid once after the ring is built.
//! - chill length at the rank (LEGACY `SKILLS_GetElementalLength` / `MISSILE_CalculateDamageData` take the cast's
//!   skill level): `ELen` 200 + `ELevLen1..3` 25 per level, 675 frames (27 s) at rank 20; the shared table was
//!   evaluated at level 1 (200 frames). `ELenSymPerCalc` is empty for this row (a row that needs it is refused).
//!
//! Damage synergy `EDmgSymPerCalc` (Blizzard + Frozen Orb blvl) x Param8 10 %: 0 under HOST POLICY (the skill test
//! has no other skill points), as Ice Bolt. `interrupt` 1: UNSUPPORTED (no player get-hit mode). D2R native reading
//! of SrvDo022: none yet, the rules are LEGACY on the installed D2R rows.
//!
//! `D2R_FROST_NOVA_ACTION44=0` restores the press build without a charge; `D2R_FROST_NOVA_COLD_RANK44=0` keeps the
//! level-1 chill length.
use super::transformed_melee::ManaCost;
use super::{int, Read};
use d2r_game::missile_collision::MissileRow;
use d2r_game::missile_unit_hit::{missile_cold_lengths, skill_elemental_length};
use d2r_game::skills::Tsv;
use std::collections::BTreeMap;
use std::sync::RwLock;

pub(crate) const ID: u32 = 44;
const NAME: &str = "Frost Nova";
pub(crate) const MISSILE: &str = "frostnova";
pub(crate) const OFF_ENV: &str = "D2R_FROST_NOVA_ACTION44";
pub(crate) const COLD_RANK_ENV: &str = "D2R_FROST_NOVA_COLD_RANK44";

struct Source {
    mana: ManaCost,
    e_len: i32,
    lev_len: [i32; 3],
    src_dam: i32,
}

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);

type Row = BTreeMap<String, String>;

/// Validate the installed Frost Nova rows; `publish` makes the result the live source.
pub(super) fn install(read: Read, skill: &Row, publish: bool) -> Result<(), String> {
    let source = read_missile(read).and_then(|row| read_source(skill, &row));
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Frost Nova source lock poisoned")?;
        *live = None;
        return source.map(|source| *live = Some(source));
    }
    source.map(|_| ())
}

fn read_missile(read: Read) -> Result<MissileRow, String> {
    let missiles = Tsv::parse(&read(super::cast::MISSILES_TXT)?);
    MissileRow::find(&missiles, MISSILE).ok_or_else(|| "Frost Nova missile missing".to_string())
}

fn read_source(skill: &Row, missile: &MissileRow) -> Result<Source, String> {
    let text = |key: &str| skill.get(key).map(|value| value.trim().trim_matches('"')).unwrap_or("");
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Frost Nova *Id".into());
    }
    for (key, value) in [("skill", NAME), ("charclass", "sor"), ("anim", "SC"), ("srvdofunc", "22"), ("srvmissilea", MISSILE), ("EType", "cold")] {
        if text(key) != value {
            return Err(format!("unsupported Frost Nova {key}"));
        }
    }
    // The do-frame charge follows from a row without a start function and without usemanaondo.
    for key in ["srvstfunc", "usemanaondo", "ELenSymPerCalc"] {
        if !matches!(text(key), "" | "0") {
            return Err(format!("Frost Nova {key} is not supported"));
        }
    }
    if !matches_row(missile) {
        return Err("Frost Nova missile callbacks or contact rule differ from the supported source".into());
    }
    let lev_len = std::array::from_fn(|i| int(skill, &format!("ELevLen{}", i + 1)).unwrap_or(0));
    Ok(Source { mana: ManaCost::parse(skill)?, e_len: int(skill, "ELen").unwrap_or(0), lev_len, src_dam: int(skill, "SrcDam").unwrap_or(0) })
}

/// The supported installed `frostnova` row: straight movement, generic unit contacts that pass through (NextHit,
/// no CollideKill), the damage of the Frost Nova skill row, no hit or damage callback.
pub(crate) fn matches_row(row: &MissileRow) -> bool {
    row.id == 119
        && row.name == MISSILE
        && row.skill == NAME
        && (row.srv_do_func, row.srv_hit_func, row.srv_dmg_func) == (1, 0, 0)
        && row.collide_type == 3
        && !row.collide_kill
        && row.next_hit
        && !row.to_hit
}

pub(crate) fn installed() -> bool {
    SOURCE.read().is_ok_and(|source| source.is_some())
}

/// The release build and its payment are on (installed rows, no off switch).
pub(crate) fn on() -> bool {
    installed() && std::env::var(OFF_ENV).map_or(true, |value| value.trim() != "0")
}

fn rank() -> i32 {
    crate::map_monsters::skill_level().0.max(1)
}

/// The installed cast charge in 1/256 mana at the active skill rank.
pub(crate) fn release_cost256() -> Result<i32, &'static str> {
    let source = SOURCE.read().map_err(|_| "Frost Nova source lock poisoned")?;
    Ok(source.as_ref().ok_or("Frost Nova source unavailable")?.mana.cost256(rank()))
}

/// The (cold, freeze) lengths of one Frost Nova hit at `rank`.
fn cold_lengths_at(source: &Source, row: &MissileRow, rank: i32) -> (i32, i32) {
    let length = skill_elemental_length(source.e_len, source.lev_len, 0, rank);
    let src = if row.src_damage == -1 || row.src_damage == 255 { 0 } else { source.src_dam };
    missile_cold_lengths("cold", length, src, row.srv_dmg_func, row.d_param1)
}

/// Frost Nova's chill length at the skill
/// rank. None for every other skill / missile, when not installed or `D2R_FROST_NOVA_COLD_RANK44=0`. Lock-free apart
/// from the lane source (callers may hold the units registry).
pub(crate) fn cold_lengths(skill: &str, row: &MissileRow) -> Option<(i32, i32)> {
    if skill != NAME || row.name != MISSILE || !installed() || std::env::var(COLD_RANK_ENV).is_ok_and(|value| value.trim() == "0") {
        return None;
    }
    let source = SOURCE.read().ok()?;
    Some(cold_lengths_at(source.as_ref()?, row, rank()))
}

/// The console receipt of the install line.
pub(crate) fn receipt() -> String {
    let Ok(source) = SOURCE.read() else { return "values WITHHELD (source lock poisoned)".into() };
    let Some(s) = source.as_ref() else { return "values WITHHELD (source unavailable)".into() };
    let rank = rank();
    format!(
        "rank {rank} (HOST POLICY D2R_SKILL_LEVEL): ring at the SC release (LEGACY SrvDo022 at the do frame); mana {}/256 checked at the release and paid once after the ring is built (LEGACY ExecuteSkill: no srvstfunc); chill length {} frames at the rank ({}=0 keeps level 1); damage synergy 0 (HOST POLICY); interrupt UNSUPPORTED",
        s.mana.cost256(rank), skill_elemental_length(s.e_len, s.lev_len, 0, rank), COLD_RANK_ENV
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pairs: &[(&str, &str)]) -> Row {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// The installed Frost Nova columns (skills.txt row 44) the file evaluates.
    fn fixture() -> Row {
        row(&[
            ("skill", "Frost Nova"), ("*Id", "44"), ("charclass", "sor"), ("srvdofunc", "22"), ("srvmissilea", "frostnova"),
            ("anim", "SC"), ("minmana", "1"), ("manashift", "8"), ("mana", "9"), ("lvlmana", "1"), ("interrupt", "1"),
            ("HitShift", "7"), ("EType", "cold"), ("EMin", "4"), ("EMax", "8"), ("ELen", "200"), ("ELevLen1", "25"),
            ("ELevLen2", "25"), ("ELevLen3", "25"), ("Param8", "10"),
        ])
    }

    /// The installed `frostnova` columns the contact rule needs.
    fn missile() -> MissileRow {
        MissileRow { name: MISSILE.into(), id: 119, vel: 24, max_vel: 24, accel: -1000, range: 14, collide_type: 3, last_collide: true, next_hit: true, next_delay: 4, size: 1, srv_do_func: 1, skill: NAME.into(), ..Default::default() }
    }

    #[test]
    fn rank_cost_and_chill_length() {
        let s = read_source(&fixture(), &missile()).unwrap();
        for (rank, mana) in [(1, 9), (2, 10), (20, 28)] {
            assert_eq!(s.mana.cost256(rank), mana * 256, "rank {rank}");
        }
        // ELen 200 + 25 per level (the ladder keeps 25 for levels 2-8, 9-16 and 17+).
        for (rank, frames) in [(1, 200), (2, 225), (20, 675)] {
            assert_eq!(cold_lengths_at(&s, &missile(), rank), (frames, 0), "rank {rank}");
        }
    }

    #[test]
    fn row_refusals() {
        let skill = fixture();
        for (key, value) in [("srvdofunc", "0"), ("srvstfunc", "1"), ("usemanaondo", "1"), ("ELenSymPerCalc", "1"), ("EType", "fire"), ("anim", "SQ"), ("*Id", "45")] {
            let mut bad = skill.clone();
            bad.insert(key.into(), value.into());
            assert!(read_source(&bad, &missile()).is_err(), "{key} {value}");
        }
        let mut killing = missile();
        killing.collide_kill = true;
        assert!(read_source(&skill, &killing).is_err(), "CollideKill would stop at the first unit");
    }

    /// The installed rows: cost 7168/256 and chill 675 frames at rank 20.
    #[test]
    fn installed_frost_nova_rows() {
        let game = d2r_assets::gamefiles::require();
        let excel = |name: &str| game.read(&format!("data/global/excel/{name}")).unwrap_or_else(|e| panic!("{name}: {}", e.0));
        let (skills, missiles) = (excel("skills.txt"), excel("missiles.txt"));
        let skills = crate::map_particles::cast::tsv_rows(&skills);
        let skill = skills.iter().find(|r| int(r, "*Id") == Some(ID as i32)).expect("skills.txt row 44");
        let missile = MissileRow::find(&Tsv::parse(&missiles), MISSILE).expect("frostnova row");
        let s = read_source(skill, &missile).unwrap();
        assert_eq!((s.mana.cost256(20), cold_lengths_at(&s, &missile, 20)), (7168, (675, 0)));
    }
}
