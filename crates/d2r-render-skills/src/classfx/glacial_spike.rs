//! Sorceress Glacial Spike 55 in ordinary Play (CL1.skill-55). What already ran before this file and stays as it is:
//! the cast table chain builds the installed default missile (`glacialspike`, Vel 16, Range 40, Light 5) with the
//! Glacial Spike program and its client hit look (`pCltHitFunc` 14, `freezingarrowexp1` / `freezingarrowexp2`); the
//! hitend contacts (CollideType 3, CollideKill: removed on the first unit or wall) and the classic
//! `MISSMODE_SrvHit13_GlacialSpike_HellMeteorDown` area hit (`SKILLS_ApplyAreaDamage` at the missile cell, every unit
//! of `area_damage_targets` within the radius; EType `frze` puts the length into `dwFrzLen`, then the shared freeze
//! path: cold resist, monstats `coldeffect`, boss = cold instead, `MonsterFreezeDivisor`, STATE_UNINTERRUPTABLE,
//! states.txt `freeze` with monstaydeath / shatter); the cold damage from the installed skill table at the skill-test
//! rank (HOST POLICY `D2R_SKILL_LEVEL`, EMin 32 / EMax 48 with the Lev ladders, HitShift 7). Missing before this file
//! (the missile was built at the press, charged nothing, and the area radius and freeze length were noted once at
//! skill level 1 with every `skill('X'.blvl)` at 1), added here:
//!
//! - release (LEGACY D2MOO 2eef3a65 Skills.cpp 2551-2598 `SKILLS_ExecuteSkill`, the default `wSrvMissile` creation of
//!   a row without `srvdofunc`): the missile is created at the do frame, i.e. at the Sorceress `SC` clip's release
//!   point, not at the press. The table chain now waits for the release like Ice Blast (`action_projectile_class`).
//! - mana (LEGACY Skills.cpp 2609-2616: no start function and no `usemanaondo`, so the cost is consumed at the do
//!   frame after the missile creation). Installed mana 20, lvlmana 1, minmana 1, manashift 7: (20 + rank - 1) << 7,
//!   2560/256 = 10 mana at rank 1, 4992/256 = 19.5 at rank 20; checked at the release (refused release = no missile)
//!   and paid once after the missile is built.
//! - area at the rank (LEGACY MissMode.cpp 2648-2700 `MISSMODE_SrvHit13`: `nLevel = MISSILE_GetLevel`, the cast's
//!   skill level; radius = `sHitPar1` if > 0, else max(aurarangecalc, 1); length = `sHitPar2` if > 0, else
//!   auralencalc): installed aurarangecalc `ln12` (Param1 4, Param2 0) = 4 sub-tiles at every rank; installed
//!   auralencalc `ln34 * (100 + skill('Blizzard'.blvl) * par7) / 100` (Param3 50, Param4 3, Param7 3) = 50 frames at
//!   rank 1, 107 at rank 20 before resist. The Blizzard synergy term is 0 under HOST POLICY (the skill test has no
//!   Blizzard points, as Ice Blast's Glacial Spike term); the shared note had 51 (Blizzard blvl 1). Only the installed
//!   formula texts are accepted (another calc is refused).
//!
//! Damage synergy `EDmgSymPerCalc` (Ice Bolt + Ice Blast + Frozen Orb blvl) x Param8 5 %: 0 under HOST POLICY.
//! `interrupt` 1: UNSUPPORTED (no player get-hit mode). Interaction with an already frozen or chilled unit: the shared
//! registry (unchanged). D2R native reading of the default creation and of SrvHit13: none yet, the rules are LEGACY on
//! the installed D2R rows.
//!
//! `D2R_GLACIAL_SPIKE_ACTION55=0` restores the press build without a charge; `D2R_GLACIAL_SPIKE_AREA_RANK55=0` keeps
//! the shared level-1 radius and freeze length.
use super::transformed_melee::ManaCost;
use super::{int, Read};
use d2r_game::missile_collision::MissileRow;
use d2r_game::missile_unit_hit::{eval_skill_calc, srv_hit13_length, srv_hit_area_radius};
use d2r_game::skills::Tsv;
use std::collections::BTreeMap;
use std::sync::RwLock;

pub(crate) const ID: u32 = 55;
const NAME: &str = "Glacial Spike";
pub(crate) const MISSILE: &str = "glacialspike";
pub(crate) const OFF_ENV: &str = "D2R_GLACIAL_SPIKE_ACTION55";
pub(crate) const AREA_RANK_ENV: &str = "D2R_GLACIAL_SPIKE_AREA_RANK55";
/// The installed formulas (spaces removed).
const RANGE_CALC: &str = "ln12";
const LENGTH_CALC: &str = "ln34*(100+skill('Blizzard'.blvl)*par7)/100";

struct Source {
    mana: ManaCost,
    params: [i32; 8],
    range_calc: String,
    length_calc: String,
    /// missiles.txt `sHitPar1` / `sHitPar2` (> 0 replaces the skill formula).
    hit_par: [i32; 2],
}

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);

type Row = BTreeMap<String, String>;

/// Validate the installed Glacial Spike rows; `publish` makes the result the live source.
pub(super) fn install(read: Read, skill: &Row, publish: bool) -> Result<(), String> {
    let source = read_missile(read).and_then(|row| read_source(skill, &row));
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Glacial Spike source lock poisoned")?;
        *live = None;
        return source.map(|source| *live = Some(source));
    }
    source.map(|_| ())
}

fn read_missile(read: Read) -> Result<MissileRow, String> {
    let missiles = Tsv::parse(&read(super::cast::MISSILES_TXT)?);
    MissileRow::find(&missiles, MISSILE).ok_or_else(|| "Glacial Spike missile missing".to_string())
}

fn read_source(skill: &Row, missile: &MissileRow) -> Result<Source, String> {
    let text = |key: &str| skill.get(key).map(|value| value.trim().trim_matches('"')).unwrap_or("");
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Glacial Spike *Id".into());
    }
    for (key, value) in [("skill", NAME), ("charclass", "sor"), ("anim", "SC"), ("srvmissile", MISSILE), ("EType", "cold")] {
        if text(key) != value {
            return Err(format!("unsupported Glacial Spike {key}"));
        }
    }
    // The classic default missile creation at the do frame and its do-frame charge: no start or do function of its
    // own, no usemanaondo.
    for key in ["srvstfunc", "srvdofunc", "srvmissilea", "srvmissileb", "usemanaondo"] {
        if !matches!(text(key), "" | "0") {
            return Err(format!("Glacial Spike {key} is not supported"));
        }
    }
    let range_calc = text("aurarangecalc").replace(' ', "");
    if range_calc != RANGE_CALC {
        return Err(format!("unrecognized Glacial Spike aurarangecalc {range_calc}"));
    }
    let length_calc = text("auralencalc").replace(' ', "");
    if length_calc != LENGTH_CALC {
        return Err(format!("unrecognized Glacial Spike auralencalc {length_calc}"));
    }
    if !matches_row(missile) {
        return Err("Glacial Spike missile callbacks or contact rule differ from the supported source".into());
    }
    let params = std::array::from_fn(|k| int(skill, &format!("Param{}", k + 1)).unwrap_or(0));
    Ok(Source { mana: ManaCost::parse(skill)?, params, range_calc, length_calc, hit_par: [missile.srv_hit_par[0], missile.srv_hit_par[1]] })
}

/// The supported installed `glacialspike` row: straight server/client movement, generic unit and wall contacts,
/// removal on the first hit, the area hit `pSrvHitFunc` 13 with the freeze element, the client hit 14.
pub(crate) fn matches_row(row: &MissileRow) -> bool {
    row.id == 96
        && row.name == MISSILE
        && row.skill == NAME
        && (row.srv_do_func, row.clt_do_func, row.srv_hit_func, row.clt_hit_func) == (1, 1, 13, 14)
        && row.collide_type == 3
        && row.collide_kill
        && row.etype == "frze"
}

pub(crate) fn installed() -> bool {
    SOURCE.read().is_ok_and(|source| source.is_some())
}

/// The release build and its payment are on (installed rows, no off switch).
pub(crate) fn on() -> bool {
    installed() && std::env::var(OFF_ENV).map_or(true, |value| value.trim() != "0")
}

fn area_on() -> bool {
    installed() && std::env::var(AREA_RANK_ENV).map_or(true, |value| value.trim() != "0")
}

fn rank() -> i32 {
    crate::map_monsters::skill_level().0.max(1)
}

/// The installed cast charge in 1/256 mana at the active skill rank.
pub(crate) fn release_cost256() -> Result<i32, &'static str> {
    let source = SOURCE.read().map_err(|_| "Glacial Spike source lock poisoned")?;
    Ok(source.as_ref().ok_or("Glacial Spike source unavailable")?.mana.cost256(rank()))
}

/// Other skills' levels in a formula: 0 (HOST POLICY: the skill test has points in the cast skill only).
fn no_points(_: &str) -> Option<i32> {
    Some(0)
}

/// SrvHit13 radius at `rank` in sub-tiles.
fn radius_at(s: &Source, rank: i32) -> Result<i32, String> {
    srv_hit_area_radius(s.hit_par[0], &s.range_calc, &s.params, rank)
}

/// SrvHit13 freeze length at `rank` in frames before the defender's resist.
fn length_at(s: &Source, rank: i32) -> Result<i32, String> {
    srv_hit13_length(s.hit_par[1], eval_skill_calc(&s.length_calc, &s.params, rank, &no_points))
}

/// Glacial Spike's SrvHit13 radius at the
/// cast rank. None for every other skill, when not installed or `D2R_GLACIAL_SPIKE_AREA_RANK55=0`.
pub(crate) fn area_radius(skill_id: u32) -> Option<Result<i32, String>> {
    if skill_id != ID || !area_on() {
        return None;
    }
    let source = SOURCE.read().ok()?;
    Some(radius_at(source.as_ref()?, rank()))
}

/// Glacial Spike's SrvHit13 freeze length at
/// the cast rank (EType `frze`). None for every other skill, when not installed or `D2R_GLACIAL_SPIKE_AREA_RANK55=0`.
pub(crate) fn area_length(skill_id: u32) -> Option<crate::map_particles::hitend::AreaLength> {
    if skill_id != ID || !area_on() {
        return None;
    }
    let source = SOURCE.read().ok()?;
    Some(crate::map_particles::hitend::AreaLength { freeze: true, length: length_at(source.as_ref()?, rank()) })
}

/// The console receipt of the install line.
pub(crate) fn receipt() -> String {
    let Ok(source) = SOURCE.read() else { return "values WITHHELD (source lock poisoned)".into() };
    let Some(s) = source.as_ref() else { return "values WITHHELD (source unavailable)".into() };
    let rank = rank();
    let show = |v: Result<i32, String>| v.map_or_else(|e| format!("WITHHELD ({e})"), |v| v.to_string());
    format!(
        "rank {rank} (HOST POLICY D2R_SKILL_LEVEL): missile at the SC release (LEGACY default creation at the do frame); mana {}/256 checked at the release and paid once after the missile is built (LEGACY ExecuteSkill: no srvstfunc); SrvHit13 area at the rank: radius {} sub-tiles (aurarangecalc ln12), freeze length {} frames before resist (auralencalc, Blizzard synergy 0 HOST POLICY; {}=0 keeps the shared level-1 values); damage synergy 0 (HOST POLICY); interrupt UNSUPPORTED",
        s.mana.cost256(rank), show(radius_at(s, rank)), show(length_at(s, rank)), AREA_RANK_ENV
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pairs: &[(&str, &str)]) -> Row {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// The installed Glacial Spike columns (skills.txt row 55) the file evaluates.
    fn fixture() -> Row {
        row(&[
            ("skill", "Glacial Spike"), ("*Id", "55"), ("charclass", "sor"), ("srvmissile", "glacialspike"), ("cltmissile", "glacialspike"),
            ("auralencalc", "ln34 * (100 + skill('Blizzard'.blvl) * par7) / 100"), ("aurarangecalc", "ln12"), ("anim", "SC"),
            ("minmana", "1"), ("manashift", "7"), ("mana", "20"), ("lvlmana", "1"), ("interrupt", "1"), ("Param1", "4"), ("Param2", "0"),
            ("Param3", "50"), ("Param4", "3"), ("Param7", "3"), ("Param8", "5"), ("HitShift", "7"), ("EType", "cold"), ("EMin", "32"), ("EMax", "48"),
        ])
    }

    /// The installed `glacialspike` columns the contact rule needs.
    fn missile() -> MissileRow {
        MissileRow {
            name: MISSILE.into(), id: 96, vel: 16, max_vel: 16, range: 40, collide_type: 3, collide_kill: true, last_collide: true,
            client_col: true, size: 1, srv_do_func: 1, clt_do_func: 1, srv_hit_func: 13, clt_hit_func: 14, skill: NAME.into(),
            etype: "frze".into(), ..Default::default()
        }
    }

    #[test]
    fn rank_cost_radius_and_freeze_length() {
        let s = read_source(&fixture(), &missile()).unwrap();
        // (20 + rank - 1) << 7: half mana steps.
        for (rank, cost256) in [(1, 2560), (2, 2688), (20, 4992)] {
            assert_eq!(s.mana.cost256(rank), cost256, "rank {rank}");
        }
        for rank in [1, 10, 20] {
            assert_eq!(radius_at(&s, rank), Ok(4), "rank {rank}");
        }
        // ln34 = 50 + (rank - 1) x 3; Blizzard blvl 0 (HOST POLICY).
        for (rank, len) in [(1, 50), (2, 53), (20, 107)] {
            assert_eq!(length_at(&s, rank), Ok(len), "rank {rank}");
        }
    }

    #[test]
    fn hit_params_win_over_the_formulas() {
        let mut m = missile();
        m.srv_hit_par = [6, 30, 0];
        let s = read_source(&fixture(), &m).unwrap();
        assert_eq!((radius_at(&s, 20), length_at(&s, 20)), (Ok(6), Ok(30)));
    }

    #[test]
    fn row_refusals() {
        let skill = fixture();
        for (key, value) in [
            ("srvdofunc", "22"), ("srvstfunc", "1"), ("usemanaondo", "1"), ("srvmissilea", "x"), ("srvmissile", "iceblast"), ("anim", "SQ"),
            ("EType", "fire"), ("*Id", "45"), ("aurarangecalc", "par1"), ("auralencalc", "ln34"),
        ] {
            let mut bad = skill.clone();
            bad.insert(key.into(), value.into());
            assert!(read_source(&bad, &missile()).is_err(), "{key} {value}");
        }
        let mut other = missile();
        other.srv_hit_func = 1;
        assert!(read_source(&skill, &other).is_err(), "no SrvHit13 = no area freeze");
        let mut cold = missile();
        cold.etype = "cold".into();
        assert!(read_source(&skill, &cold).is_err(), "cold element = chill, not freeze");
    }

    /// The installed rows: 4992/256 mana, radius 4 and 107 frames at rank 20.
    #[test]
    fn installed_glacial_spike_rows() {
        let game = d2r_assets::gamefiles::require();
        let excel = |name: &str| game.read(&format!("data/global/excel/{name}")).unwrap_or_else(|e| panic!("{name}: {}", e.0));
        let (skills, missiles) = (excel("skills.txt"), excel("missiles.txt"));
        let skills = crate::map_particles::cast::tsv_rows(&skills);
        let skill = skills.iter().find(|r| int(r, "*Id") == Some(ID as i32)).expect("skills.txt row 55");
        let missile = MissileRow::find(&Tsv::parse(&missiles), MISSILE).expect("glacialspike row");
        let s = read_source(skill, &missile).unwrap();
        assert_eq!((s.mana.cost256(20), radius_at(&s, 20), length_at(&s, 20)), (4992, Ok(4), Ok(107)));
    }
}
