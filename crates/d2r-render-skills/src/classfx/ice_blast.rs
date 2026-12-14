//! Sorceress Ice Blast 45 in ordinary Play (CL1.skill-45). What already ran before this file and stays as it is:
//! the cast table chain builds the installed default missile (`iceblast`, Vel 12, Range 50, Light 7) with the
//! approved Ice Blast program and the sorccold hit look (`freezingarrowexp1`); the hitend contacts
//! (CollideType 3, CollideKill: removed on the first unit or wall); the cold damage from the installed skill table at
//! the skill-test rank (damage tables at HOST POLICY `D2R_SKILL_LEVEL`, EMin 16 / EMax 24 with the Lev ladders,
//! HitShift 7) and the freeze through the shared freeze path (`pSrvDmgFunc` 4 = the whole length is freeze; cold
//! resist, monstats `coldeffect`, boss = cold instead, `MonsterFreezeDivisor`, STATE_UNINTERRUPTABLE). Missing
//! before this file, added here:
//!
//! - release (LEGACY D2MOO 2eef3a65 Skills.cpp 2551-2598 `SKILLS_ExecuteSkill`, the default `wSrvMissile` creation
//!   of a row without `srvdofunc`): the missile is created at the do frame, i.e. at the Sorceress `SC` clip's release
//!   point, not at the press. The table chain now waits for the release like Ice Bolt (`action_projectile_class`).
//! - mana (LEGACY Skills.cpp 2609-2616 `SKILLS_ExecuteSkill`): no start function and no `usemanaondo`, so the cost
//!   is consumed at the do frame, after the missile creation. Installed mana 12, lvlmana 1, minmana 1, manashift 7:
//!   (12 + rank - 1) / 2 mana, 1536/256 at rank 1, 3968/256 at rank 20; checked at the release (refused release = no
//!   missile) and paid once after the missile is built.
//! - freeze length at the rank (LEGACY `SKILLS_GetElementalLength` / `MISSILE_CalculateDamageData` take the cast's
//!   skill level): `ELen` 75 + `ELevLen1..3` 5 per level, 170 frames at rank 20. The shared table was evaluated at
//!   level 1 with every other skill at blvl 1, so its `ELenSymPerCalc` term (Glacial Spike blvl x Param7 10 %) added
//!   7 frames (82). Under HOST POLICY the skill test has no Glacial Spike points: the term is 0 at every rank
//!   (75 frames at rank 1). Only the installed synergy text is accepted (another calc is refused).
//!
//! Damage synergy `EDmgSymPerCalc` (Ice Bolt + Blizzard + Frozen Orb blvl) x Param8 8 %: 0 under HOST POLICY, as
//! Ice Bolt. `interrupt` 1: UNSUPPORTED (no player get-hit mode). Interaction with an already frozen or chilled unit:
//! the shared registry (unchanged). D2R native reading of the default creation: none yet, the rules are LEGACY on
//! the installed D2R rows.
//!
//! `D2R_ICE_BLAST_ACTION45=0` restores the press build without a charge; `D2R_ICE_BLAST_COLD_RANK45=0` keeps the
//! shared level-1 freeze length.
use super::transformed_melee::ManaCost;
use super::{int, Read};
use d2r_game::missile_collision::MissileRow;
use d2r_game::missile_unit_hit::{missile_cold_lengths, skill_elemental_length};
use d2r_game::skills::Tsv;
use std::collections::BTreeMap;
use std::sync::RwLock;

pub(crate) const ID: u32 = 45;
const NAME: &str = "Ice Blast";
pub(crate) const MISSILE: &str = "iceblast";
pub(crate) const OFF_ENV: &str = "D2R_ICE_BLAST_ACTION45";
pub(crate) const COLD_RANK_ENV: &str = "D2R_ICE_BLAST_COLD_RANK45";
/// The installed freeze length synergy (spaces removed); its term is 0 under HOST POLICY (no Glacial Spike points).
const LENGTH_SYNERGY: &str = "(skill('GlacialSpike'.blvl))*par7";

struct Source {
    mana: ManaCost,
    e_len: i32,
    lev_len: [i32; 3],
    src_dam: i32,
}

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);

type Row = BTreeMap<String, String>;

/// Validate the installed Ice Blast rows; `publish` makes the result the live source.
pub(super) fn install(read: Read, skill: &Row, publish: bool) -> Result<(), String> {
    let source = read_missile(read).and_then(|row| read_source(skill, &row));
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Ice Blast source lock poisoned")?;
        *live = None;
        return source.map(|source| *live = Some(source));
    }
    source.map(|_| ())
}

fn read_missile(read: Read) -> Result<MissileRow, String> {
    let missiles = Tsv::parse(&read(super::cast::MISSILES_TXT)?);
    MissileRow::find(&missiles, MISSILE).ok_or_else(|| "Ice Blast missile missing".to_string())
}

fn read_source(skill: &Row, missile: &MissileRow) -> Result<Source, String> {
    let text = |key: &str| skill.get(key).map(|value| value.trim().trim_matches('"')).unwrap_or("");
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Ice Blast *Id".into());
    }
    for (key, value) in [("skill", NAME), ("charclass", "sor"), ("anim", "SC"), ("srvmissile", MISSILE), ("EType", "cold")] {
        if text(key) != value {
            return Err(format!("unsupported Ice Blast {key}"));
        }
    }
    // The classic default missile creation at the do frame and its do-frame charge: no start or do function of its
    // own, no usemanaondo.
    for key in ["srvstfunc", "srvdofunc", "srvmissilea", "srvmissileb", "usemanaondo"] {
        if !matches!(text(key), "" | "0") {
            return Err(format!("Ice Blast {key} is not supported"));
        }
    }
    let synergy = text("ELenSymPerCalc").replace(' ', "");
    if !synergy.is_empty() && synergy != LENGTH_SYNERGY {
        return Err(format!("unrecognized Ice Blast ELenSymPerCalc {synergy}"));
    }
    if !matches_row(missile) {
        return Err("Ice Blast missile callbacks or contact rule differ from the supported source".into());
    }
    let lev_len = std::array::from_fn(|i| int(skill, &format!("ELevLen{}", i + 1)).unwrap_or(0));
    Ok(Source { mana: ManaCost::parse(skill)?, e_len: int(skill, "ELen").unwrap_or(0), lev_len, src_dam: int(skill, "SrcDam").unwrap_or(0) })
}

/// The supported installed `iceblast` row: straight server/client movement, generic unit and wall contacts, removal
/// on the first hit, the freeze damage function (`pSrvDmgFunc` 4) and the `freezingarrowexp1` impact.
pub(crate) fn matches_row(row: &MissileRow) -> bool {
    row.id == 91
        && row.name == MISSILE
        && row.skill == NAME
        && (row.srv_do_func, row.clt_do_func, row.srv_hit_func, row.srv_dmg_func) == (1, 1, 0, 4)
        && row.collide_type == 3
        && row.collide_kill
        && row.size == 1
        && !row.to_hit
        && row.accel == 0
        && row.explosion_missile == "freezingarrowexp1"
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
    let source = SOURCE.read().map_err(|_| "Ice Blast source lock poisoned")?;
    Ok(source.as_ref().ok_or("Ice Blast source unavailable")?.mana.cost256(rank()))
}

/// The freeze length of one Ice Blast hit at `rank` before the target's resist (synergy term 0, HOST POLICY).
fn length_at(source: &Source, rank: i32) -> i32 {
    skill_elemental_length(source.e_len, source.lev_len, 0, rank)
}

/// The (cold, freeze) lengths of one Ice Blast hit at `rank`: `pSrvDmgFunc` 4 puts the whole length into freeze.
fn cold_lengths_at(source: &Source, row: &MissileRow, rank: i32) -> (i32, i32) {
    let src = if row.src_damage == -1 || row.src_damage == 255 { 0 } else { source.src_dam };
    missile_cold_lengths("cold", length_at(source, rank), src, row.srv_dmg_func, row.d_param1)
}

/// Ice Blast's freeze length at the skill
/// rank. None for every other skill / missile, when not installed or `D2R_ICE_BLAST_COLD_RANK45=0`. Lock-free apart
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
        "rank {rank} (HOST POLICY D2R_SKILL_LEVEL): missile at the SC release (LEGACY default creation at the do frame); mana {}/256 checked at the release and paid once after the missile is built (LEGACY ExecuteSkill: no srvstfunc); freeze length {} frames at the rank before resist (pSrvDmgFunc 4, Glacial Spike synergy 0 HOST POLICY; {}=0 keeps the shared level-1 length); damage synergy 0 (HOST POLICY); interrupt UNSUPPORTED",
        s.mana.cost256(rank), length_at(s, rank), COLD_RANK_ENV
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pairs: &[(&str, &str)]) -> Row {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// The installed Ice Blast columns (skills.txt row 45) the file evaluates.
    fn fixture() -> Row {
        row(&[
            ("skill", "Ice Blast"), ("*Id", "45"), ("charclass", "sor"), ("srvmissile", "iceblast"), ("cltmissile", "iceblast"),
            ("anim", "SC"), ("minmana", "1"), ("manashift", "7"), ("mana", "12"), ("lvlmana", "1"), ("interrupt", "1"),
            ("Param7", "10"), ("Param8", "8"), ("HitShift", "7"), ("EType", "cold"), ("EMin", "16"), ("EMax", "24"),
            ("EDmgSymPerCalc", "(skill('Ice Bolt'.blvl)+skill('Blizzard'.blvl)+skill('Frozen Orb'.blvl))*par8"),
            ("ELen", "75"), ("ELevLen1", "5"), ("ELevLen2", "5"), ("ELevLen3", "5"), ("ELenSymPerCalc", "(skill('Glacial Spike'.blvl))*par7"),
        ])
    }

    /// The installed `iceblast` columns the contact rule needs.
    fn missile() -> MissileRow {
        MissileRow {
            name: MISSILE.into(), id: 91, vel: 12, max_vel: 12, range: 50, collide_type: 3, collide_kill: true, last_collide: true,
            client_col: true, size: 1, srv_do_func: 1, clt_do_func: 1, srv_dmg_func: 4, skill: NAME.into(),
            explosion_missile: "freezingarrowexp1".into(), ..Default::default()
        }
    }

    #[test]
    fn rank_cost_and_freeze_length() {
        let s = read_source(&fixture(), &missile()).unwrap();
        // (12 + rank - 1) << 7: half mana steps.
        for (rank, cost256) in [(1, 1536), (2, 1664), (20, 3968)] {
            assert_eq!(s.mana.cost256(rank), cost256, "rank {rank}");
        }
        // ELen 75 + 5 per level, all of it freeze (pSrvDmgFunc 4), Glacial Spike term 0.
        for (rank, frames) in [(1, 75), (2, 80), (20, 170)] {
            assert_eq!(cold_lengths_at(&s, &missile(), rank), (0, frames), "rank {rank}");
        }
    }

    #[test]
    fn row_refusals() {
        let skill = fixture();
        for (key, value) in [("srvdofunc", "22"), ("srvstfunc", "1"), ("srvmissilea", "x"), ("usemanaondo", "1"), ("ELenSymPerCalc", "lvl*par7"), ("EType", "fire"), ("anim", "SQ"), ("*Id", "44")] {
            let mut bad = skill.clone();
            bad.insert(key.into(), value.into());
            assert!(read_source(&bad, &missile()).is_err(), "{key} {value}");
        }
        let mut chill = missile();
        chill.srv_dmg_func = 0;
        assert!(read_source(&skill, &chill).is_err(), "a row without the freeze damage function");
        let mut no_synergy = skill.clone();
        no_synergy.remove("ELenSymPerCalc");
        assert!(read_source(&no_synergy, &missile()).is_ok(), "an empty synergy is the same 0 term");
    }

    /// The installed rows: cost 3968/256 and freeze 170 frames at rank 20.
    #[test]
    fn installed_ice_blast_rows() {
        let game = d2r_assets::gamefiles::require();
        let excel = |name: &str| game.read(&format!("data/global/excel/{name}")).unwrap_or_else(|e| panic!("{name}: {}", e.0));
        let (skills, missiles) = (excel("skills.txt"), excel("missiles.txt"));
        let skills = crate::map_particles::cast::tsv_rows(&skills);
        let skill = skills.iter().find(|r| int(r, "*Id") == Some(ID as i32)).expect("skills.txt row 45");
        let missile = MissileRow::find(&Tsv::parse(&missiles), MISSILE).expect("iceblast row");
        let s = read_source(skill, &missile).unwrap();
        assert_eq!((s.mana.cost256(20), cold_lengths_at(&s, &missile, 20)), (3968, (0, 170)));
    }
}
