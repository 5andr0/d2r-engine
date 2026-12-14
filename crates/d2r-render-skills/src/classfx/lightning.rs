//! Sorceress Lightning 49 in ordinary Play (CL1.skill-49). What already ran before this file and stays as it is:
//! the sorclight castapi table entry (`castapi/lightning.rs`) builds the installed default missile
//! through the cast single-missile chain (`lightningbolt`, Vel 30, Range 25, Light 4) with the lightning_strike
//! program; the release point is the Sorceress `SKILL_LIGHTNING` `*_cast` clip's AnimationReleasePoint (0.333 s);
//! the hitend beam contacts (CollideType 3, no CollideKill, LastCollide 1: the bolt passes through every unit on
//! its line and does not hit the unit it just hit again, no NextHit); the lightning damage from the installed skill
//! table at the skill-test rank (monster damage tables at HOST POLICY `D2R_SKILL_LEVEL`, EMin 1 / EMax 40 with the
//! `EMaxLev` ladder 8-36, HitShift 8, Sorceress lightning mastery). Missing before this file, added here:
//!
//! - release (LEGACY D2MOO 2eef3a65 Skills.cpp 2551-2598 `SKILLS_ExecuteSkill`, the default `wSrvMissile` creation
//!   of a row without `srvdofunc`): the bolt is created at the do frame, i.e. at the cast clip's release point, not at
//!   the press. The table chain now waits for the release like Ice Blast (`action_projectile_class`).
//! - mana (LEGACY Skills.cpp 2609-2616 `SKILLS_ExecuteSkill`): no start function and no `usemanaondo`, so the cost
//!   is consumed at the do frame, after the missile creation. Installed mana 16, lvlmana 1, minmana 1, manashift 7:
//!   (16 + rank - 1) / 2 mana, 2048/256 at rank 1, 4480/256 at rank 20; checked at the release (refused release = no
//!   bolt) and paid once after the bolt is built.
//!
//! The beam damage and contacts needed no new rule: both already take the installed rows at the rank (the receipt
//! prints the rank range by the same SOURCE rule, `SKILLS_GetMin/MaxElemDamage`). Damage synergy `EDmgSymPerCalc`
//! (Charged Bolt + Chain Lightning + Nova blvl) x Param8 8 %: 0 under HOST POLICY (the skill test has no other skill
//! points). `interrupt` 1: UNSUPPORTED (no player get-hit mode). `UseAttackRate` 1 / `seqnum` 12: the clip timing is
//! the existing avatar path (unchanged). D2R native reading of the default creation: none yet, the rules are LEGACY
//! on the installed D2R rows.
//!
//! `D2R_LIGHTNING_ACTION49=0` restores the press build without a charge.
use super::transformed_melee::ManaCost;
use super::{int, Read};
use d2r_game::missile_collision::MissileRow;
use d2r_game::skills::Tsv;
use std::collections::BTreeMap;
use std::sync::RwLock;

pub(crate) const ID: u32 = 49;
const NAME: &str = "Lightning";
pub(crate) const MISSILE: &str = "lightningbolt";
pub(crate) const OFF_ENV: &str = "D2R_LIGHTNING_ACTION49";

struct Source {
    mana: ManaCost,
    e_min: i32,
    e_min_lev: [i32; 5],
    e_max: i32,
    e_max_lev: [i32; 5],
    hit_shift: i32,
}

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);

type Row = BTreeMap<String, String>;

/// Validate the installed Lightning rows; `publish` makes the result the live source.
pub(super) fn install(read: Read, skill: &Row, publish: bool) -> Result<(), String> {
    let source = read_missile(read).and_then(|row| read_source(skill, &row));
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Lightning source lock poisoned")?;
        *live = None;
        return source.map(|source| *live = Some(source));
    }
    source.map(|_| ())
}

fn read_missile(read: Read) -> Result<MissileRow, String> {
    let missiles = Tsv::parse(&read(super::cast::MISSILES_TXT)?);
    MissileRow::find(&missiles, MISSILE).ok_or_else(|| "Lightning missile missing".to_string())
}

fn read_source(skill: &Row, missile: &MissileRow) -> Result<Source, String> {
    let text = |key: &str| skill.get(key).map(|value| value.trim().trim_matches('"')).unwrap_or("");
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Lightning *Id".into());
    }
    for (key, value) in [("skill", NAME), ("charclass", "sor"), ("anim", "SQ"), ("srvmissile", MISSILE), ("EType", "ltng")] {
        if text(key) != value {
            return Err(format!("unsupported Lightning {key}"));
        }
    }
    // The classic default missile creation at the do frame and its do-frame charge: no start or do function of its
    // own, no usemanaondo.
    for key in ["srvstfunc", "srvdofunc", "srvmissilea", "srvmissileb", "usemanaondo"] {
        if !matches!(text(key), "" | "0") {
            return Err(format!("Lightning {key} is not supported"));
        }
    }
    if !matches_row(missile) {
        return Err("Lightning missile callbacks or contact rule differ from the supported source".into());
    }
    let lev = |prefix: &str| std::array::from_fn(|i| int(skill, &format!("{prefix}{}", i + 1)).unwrap_or(0));
    Ok(Source {
        mana: ManaCost::parse(skill)?,
        e_min: int(skill, "EMin").unwrap_or(0),
        e_min_lev: lev("EMinLev"),
        e_max: int(skill, "EMax").unwrap_or(0),
        e_max_lev: lev("EMaxLev"),
        hit_shift: int(skill, "HitShift").unwrap_or(8),
    })
}

/// The supported installed `lightningbolt` row: straight server movement, generic unit and wall contacts that pass
/// through (no CollideKill) and skip the unit just hit (LastCollide, no NextHit), the damage of the Lightning skill
/// row, no hit or damage callback, no explosion.
pub(crate) fn matches_row(row: &MissileRow) -> bool {
    row.id == 98
        && row.name == MISSILE
        && row.skill == NAME
        && (row.srv_do_func, row.srv_hit_func, row.srv_dmg_func) == (1, 0, 0)
        && row.collide_type == 3
        && !row.collide_kill
        && row.last_collide
        && !row.next_hit
        && !row.to_hit
        && !row.explosion
        && row.explosion_missile.is_empty()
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
    let source = SOURCE.read().map_err(|_| "Lightning source lock poisoned")?;
    Ok(source.as_ref().ok_or("Lightning source unavailable")?.mana.cost256(rank()))
}

/// The lightning range of one bolt hit at `rank` in 1/256 hp before mastery (SOURCE `SKILLS_GetMin/MaxElemDamage`,
/// the rule of the shared damage tables; synergy 0).
fn damage256_at(source: &Source, rank: i32) -> [i32; 2] {
    use crate::map_units::level_bonus;
    let shift = source.hit_shift.clamp(0, 30);
    [(source.e_min + level_bonus(rank, source.e_min_lev)) << shift, (source.e_max + level_bonus(rank, source.e_max_lev)) << shift]
}

/// The console receipt of the install line.
pub(crate) fn receipt() -> String {
    let Ok(source) = SOURCE.read() else { return "values WITHHELD (source lock poisoned)".into() };
    let Some(s) = source.as_ref() else { return "values WITHHELD (source unavailable)".into() };
    let rank = rank();
    let [min, max] = damage256_at(s, rank);
    format!(
        "rank {rank} (HOST POLICY D2R_SKILL_LEVEL): bolt at the cast release (LEGACY default creation at the do frame); mana {}/256 checked at the release and paid once after the bolt is built (LEGACY ExecuteSkill: no srvstfunc); lightning {:.1} .. {:.1} per hit from the shared damage tables at the rank (before mastery), damage synergy 0 (HOST POLICY); beam contacts unchanged (hitend pass-through, LastCollide); interrupt UNSUPPORTED",
        s.mana.cost256(rank), min as f32 / 256.0, max as f32 / 256.0
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pairs: &[(&str, &str)]) -> Row {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// The installed Lightning columns (skills.txt row 49) the file evaluates.
    fn fixture() -> Row {
        row(&[
            ("skill", "Lightning"), ("*Id", "49"), ("charclass", "sor"), ("srvmissile", "lightningbolt"), ("anim", "SQ"),
            ("seqnum", "12"), ("UseAttackRate", "1"), ("minmana", "1"), ("manashift", "7"), ("mana", "16"), ("lvlmana", "1"),
            ("interrupt", "1"), ("HitShift", "8"), ("EType", "ltng"), ("EMin", "1"), ("EMinLev1", "0"), ("EMinLev2", "0"),
            ("EMinLev3", "0"), ("EMinLev4", "0"), ("EMinLev5", "0"), ("EMax", "40"), ("EMaxLev1", "8"), ("EMaxLev2", "12"),
            ("EMaxLev3", "20"), ("EMaxLev4", "28"), ("EMaxLev5", "36"), ("Param8", "8"),
        ])
    }

    /// The installed `lightningbolt` columns the contact rule needs.
    fn missile() -> MissileRow {
        MissileRow { name: MISSILE.into(), id: 98, vel: 30, max_vel: 30, range: 25, collide_type: 3, last_collide: true, size: 2, srv_do_func: 1, clt_do_func: 8, skill: NAME.into(), ..Default::default() }
    }

    #[test]
    fn rank_cost_and_lightning_range() {
        let s = read_source(&fixture(), &missile()).unwrap();
        for (rank, cost) in [(1, 2048), (2, 2176), (20, 4480)] {
            assert_eq!(s.mana.cost256(rank), cost, "rank {rank}");
        }
        // 1 .. 40 at rank 1; max + 8 per level 2-8, + 12 per level 9-16, + 20 per level 17-22; min stays 1.
        for (rank, range) in [(1, [1, 40]), (2, [1, 48]), (20, [1, 272])] {
            assert_eq!(damage256_at(&s, rank), range.map(|v| v << 8), "rank {rank}");
        }
    }

    #[test]
    fn row_refusals() {
        let skill = fixture();
        for (key, value) in [("srvdofunc", "22"), ("srvstfunc", "1"), ("usemanaondo", "1"), ("srvmissilea", "nova"), ("EType", "cold"), ("anim", "SC"), ("srvmissile", "chargedbolt"), ("*Id", "48")] {
            let mut bad = skill.clone();
            bad.insert(key.into(), value.into());
            assert!(read_source(&bad, &missile()).is_err(), "{key} {value}");
        }
        let mut killing = missile();
        killing.collide_kill = true;
        assert!(read_source(&skill, &killing).is_err(), "CollideKill would stop the beam at the first unit");
        let mut repeat = missile();
        repeat.last_collide = false;
        assert!(read_source(&skill, &repeat).is_err(), "without LastCollide the beam would hit the same unit every frame");
        let mut hit = missile();
        hit.srv_hit_func = 1;
        assert!(read_source(&skill, &hit).is_err(), "a hit callback is another source");
    }

    /// The installed rows: cost 4480/256 and lightning 1 .. 272 at rank 20.
    #[test]
    fn installed_lightning_rows() {
        let game = d2r_assets::gamefiles::require();
        let excel = |name: &str| game.read(&format!("data/global/excel/{name}")).unwrap_or_else(|e| panic!("{name}: {}", e.0));
        let (skills, missiles) = (excel("skills.txt"), excel("missiles.txt"));
        let skills = crate::map_particles::cast::tsv_rows(&skills);
        let skill = skills.iter().find(|r| int(r, "*Id") == Some(ID as i32)).expect("skills.txt row 49");
        let missile = MissileRow::find(&Tsv::parse(&missiles), MISSILE).expect("lightningbolt row");
        let s = read_source(skill, &missile).unwrap();
        assert_eq!((s.mana.cost256(20), damage256_at(&s, 20)), (4480, [1 << 8, 272 << 8]));
    }
}
