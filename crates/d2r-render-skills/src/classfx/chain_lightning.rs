//! Sorceress Chain Lightning 53 in ordinary Play (CL1.skill-53). What already ran before this file and stays as it
//! is: the sorclight castapi port (`map_particles/castapi/chainlightning.rs` + `units.rs`): the
//! approved light_cast_1 caster, the approved chainlightningBolt legs (70.3125 world/s, owner stop at the contact), the
//! live 25 Hz chain ticker with the SOURCE hit12 next-target rule (`SKILLS_FindNextAuraTarget` id order, radius
//! aurarangecalc par1 = Param1 20 sub-tiles, equality / no candidate / budget <= 1 stop), the missile_collision
//! unit probe (Size 2, CollideKill, NextHit / NextDelay 4), the approved impact on every hit, and the lightning damage
//! of each hit from the skill table at HOST POLICY `D2R_SKILL_LEVEL` (monster `SKILL_DAMAGE`: `chainlightning`
//! carries `Skill` Chain Lightning, 1 .. 40 at rank 1, 1 .. 281 at rank 20). The ticker already starts at the release
//! tick of a deferred press (runcast `UNITS_AT_RELEASE`). Missing before this file (the port started the chain
//! at the press from idle, with the jump budget at skill level 1, AUTHORED, and no cost), added here:
//!
//! - release and mana (LEGACY D2MOO 2eef3a65 Skills.cpp 2495-2616 `SKILLS_ExecuteSkill`: srvdofunc 26 runs at the do
//!   frame; no `srvstfunc`, no `usemanaondo`, so the cost is consumed there when the do function returned 1): the cast
//!   waits for the Sorceress cast action's release point even from idle (`action_projectile_class`; the installed
//!   `SKILL_CHAINLIGHTNING` clip is the shared hth_cast, AnimationReleasePoint 1/3 s, wiki 053 "identical cast
//!   bindings"), checks the installed cost (mana 9, lvlmana 1, minmana 1, manashift 8: (9 + rank - 1) << 8, 2304/256 =
//!   9 mana at rank 1, 7168/256 = 28 at rank 20) before the chain and pays it once.
//! - jump budget (LEGACY SkillSor.cpp 834-857 `SKILLS_SrvDo026_ChainLightning`: calc1 at the cast's skill level set
//!   on the first missile by `MISSILE_SetTargetX`; MissMode.cpp 2579-2644 `MISSMODE_SrvHit12`: each hit hands
//!   budget - 1 to the next missile and stops at <= 1; native proof on wiki 053 / Technical "Chain Lightning targeting
//!   and timing": floor((level + 25) / 5), 5 at ranks 1-4, 6 at 5-9, 9 at 20): installed calc1 `ln34/par5` (Param3 26,
//!   Param4 1, Param5 5) at the rank, so the chain hits up to 9 units at rank 20.
//! - town admission (LEGACY Skills.cpp 2385-2410 `SKILLS_StartSkill` and 2510-2526 `SKILLS_ExecuteSkill`: a skill
//!   without the skills.txt `InTown` flag is refused while the caster's room is in town, `DUNGEON_IsRoomInTown`; the
//!   player goes to `PLRMODE_TOWNNEUTRAL`, no do function, no charge). Installed row 53 has `InTown` blank, so: a press
//!   with the caster in town is refused before the clip (no clip, no mana, no chain), and a release whose caster
//!   root stands in town at the release tick (the do frame check) builds no chain and charges nothing. Viewer town
//!   test: the unit registry's town rectangles (the Blaze / Fire Wall rule); the town-neutral mode change itself is
//!   not drawn (the hero keeps its idle; UNRESOLVED for the HD town idle).
//!
//! Gaps: damage synergy `EDmgSymPerCalc` (Charged Bolt + Lightning + Nova blvl x Param8 4 %) 0 under HOST POLICY;
//! `interrupt` 1 UNSUPPORTED; `UseAttackRate` 1 (the cast clip rate follows the attack rate, not the cast rate): the
//! viewer clip rate has no IAS / FCR terms (HOST POLICY, unchanged); the modern exclusion record that constrains target
//! eligibility (wiki 053, lifecycle and revisit interval UNRESOLVED) and the GUID order of the registry ids
//! (HYPOTHESIS) stay as the port has them; `SKILLS_CreateMissileAtOffset` failing (no first missile = no charge) has
//! no viewer case. D2R native reading of the do-frame charge and the town admission: none yet, the rules are LEGACY on
//! the installed D2R rows.
//!
//! `D2R_CHAIN_LIGHTNING_ACTION53=0` restores the press start without a charge; `D2R_CHAIN_LIGHTNING_RANK53=0` keeps the
//! authored level-1 budget.
use super::transformed_melee::ManaCost;
use super::{int, Read};
use d2r_game::missile_collision::MissileRow;
use d2r_game::skills::Tsv;
use std::collections::BTreeMap;
use std::sync::RwLock;

pub(crate) const ID: u32 = 53;
const NAME: &str = "Chain Lightning";
pub(crate) const MISSILE: &str = "chainlightning";
pub(crate) const OFF_ENV: &str = "D2R_CHAIN_LIGHTNING_ACTION53";
pub(crate) const RANK_ENV: &str = "D2R_CHAIN_LIGHTNING_RANK53";

struct Source {
    mana: ManaCost,
    /// calc1 `ln34/par5`: Param3, Param4, Param5.
    budget: [i32; 3],
    /// The next-target radius in sub-tiles (HitPar1 if > 0, else aurarangecalc par1 = Param1).
    radius: i32,
    /// skills.txt `InTown`: the skill may start and execute with the caster in town.
    in_town: bool,
}

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);

type Row = BTreeMap<String, String>;

/// Validate the installed Chain Lightning rows; `publish` makes the result the live source.
pub(super) fn install(read: Read, skill: &Row, publish: bool) -> Result<(), String> {
    let source = read_missile(read).and_then(|row| read_source(skill, &row));
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Chain Lightning source lock poisoned")?;
        *live = None;
        return source.map(|source| *live = Some(source));
    }
    source.map(|_| ())
}

fn read_missile(read: Read) -> Result<MissileRow, String> {
    let missiles = Tsv::parse(&read(super::cast::MISSILES_TXT)?);
    MissileRow::find(&missiles, MISSILE).ok_or_else(|| "Chain Lightning missile missing".to_string())
}

fn read_source(skill: &Row, missile: &MissileRow) -> Result<Source, String> {
    let text = |key: &str| skill.get(key).map(|value| value.trim().trim_matches('"').replace(' ', "")).unwrap_or_default();
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Chain Lightning *Id".into());
    }
    for (key, value) in [
        ("skill", "ChainLightning"), ("charclass", "sor"), ("anim", "SQ"), ("srvdofunc", "26"), ("srvmissilea", MISSILE),
        ("calc1", "ln34/par5"), ("aurarangecalc", "par1"), ("EType", "ltng"),
    ] {
        if text(key) != value {
            return Err(format!("unsupported Chain Lightning {key}"));
        }
    }
    // The do-frame charge follows from a row without a start function and without usemanaondo; no default missile
    // beside the do function's own.
    for key in ["srvstfunc", "usemanaondo", "srvmissile"] {
        if !matches!(text(key).as_str(), "" | "0") {
            return Err(format!("Chain Lightning {key} is not supported"));
        }
    }
    if !matches_row(missile) {
        return Err("Chain Lightning missile callbacks or contact rule differ from the supported source".into());
    }
    let p = |n: usize| int(skill, &format!("Param{n}")).unwrap_or(0);
    if p(5) <= 0 {
        return Err("Chain Lightning Param5 must be positive (ln34/par5)".into());
    }
    let radius = if missile.srv_hit_par[0] > 0 { missile.srv_hit_par[0] } else { p(1).max(1) };
    let in_town = match text("InTown").as_str() {
        "" | "0" => false,
        "1" => true,
        _ => return Err("Chain Lightning InTown is not a flag".into()),
    };
    Ok(Source { mana: ManaCost::parse(skill)?, budget: [p(3), p(4), p(5)], radius, in_town })
}

/// The supported installed `chainlightning` row: straight movement (`SrvDo01`), the chain hit `SrvHit12`, no damage
/// callback, generic unit contacts that end the missile (CollideKill) with NextHit / NextDelay, the damage of the
/// Chain Lightning skill row.
pub(crate) fn matches_row(row: &MissileRow) -> bool {
    row.id == 93
        && row.name == MISSILE
        && row.skill == NAME
        && (row.srv_do_func, row.srv_hit_func, row.srv_dmg_func) == (1, 12, 0)
        && row.collide_type == 3
        && row.collide_kill
        && row.next_hit
}

pub(crate) fn installed() -> bool {
    SOURCE.read().is_ok_and(|source| source.is_some())
}

/// The release build and its payment are on (installed rows, no off switch).
pub(crate) fn on() -> bool {
    installed() && std::env::var(OFF_ENV).map_or(true, |value| value.trim() != "0")
}

fn rank_on() -> bool {
    on() && std::env::var(RANK_ENV).map_or(true, |value| value.trim() != "0")
}

fn rank() -> i32 {
    crate::map_monsters::skill_level().0.max(1)
}

/// The installed cast charge in 1/256 mana at the active skill rank.
pub(crate) fn release_cost256() -> Result<i32, &'static str> {
    let source = SOURCE.read().map_err(|_| "Chain Lightning source lock poisoned")?;
    Ok(source.as_ref().ok_or("Chain Lightning source unavailable")?.mana.cost256(rank()))
}

/// calc1 `ln34/par5` at `rank`: (Param3 + (rank - 1) x Param4) / Param5 (integer division, the skill calc rule).
fn budget_at(s: &Source, rank: i32) -> i32 {
    (s.budget[0] + (rank - 1) * s.budget[1]) / s.budget[2]
}

/// The first missile's jump
/// budget at the skill rank. None = the port as it was (off or `D2R_CHAIN_LIGHTNING_RANK53=0`).
pub(crate) fn budget() -> Option<i32> {
    if !rank_on() {
        return None;
    }
    let source = SOURCE.read().ok()?;
    Some(budget_at(source.as_ref()?, rank()))
}

/// The town admission of a caster at `caster` (LEGACY StartSkill / ExecuteSkill without InTown): Some(reason) =
/// refused. None when off, for a row with InTown, or outside town. Takes the unit registry lock (call outside
/// `with_units`).
fn town_refusal(caster: [f32; 3], instant: &str) -> Option<String> {
    if !on() || SOURCE.read().ok()?.as_ref()?.in_town || !super::blaze::caster_in_town(caster) {
        return None;
    }
    Some(format!("Chain Lightning caster in town at the {instant} (LEGACY {} without InTown: no chain, no charge)", if instant == "press" { "SKILLS_StartSkill" } else { "SKILLS_ExecuteSkill" }))
}

/// Some(reason) refuses a Chain Lightning press with the caster in
/// town before the clip.
pub fn press_town(skill: u32, caster: [f32; 3]) -> Option<String> {
    (skill == ID).then(|| town_refusal(caster, "press")).flatten()
}

/// Some(reason) when the
/// caster root of that tick stands in town; the spawn error leaves the mana and the chain ticker idle.
pub(crate) fn release_town(caster: [f32; 3]) -> Option<String> {
    town_refusal(caster, "release")
}

/// The first leg's policy line (None = the port as it was).
pub(crate) fn policy() -> Option<String> {
    on().then(|| format!("classes CL1.skill-53: {}", receipt()))
}

/// The console receipt of the install line.
pub(crate) fn receipt() -> String {
    let Ok(source) = SOURCE.read() else { return "values WITHHELD (source lock poisoned)".into() };
    let Some(s) = source.as_ref() else { return "values WITHHELD (source unavailable)".into() };
    let rank = rank();
    format!(
        "rank {rank} (HOST POLICY D2R_SKILL_LEVEL): chain at the cast release (LEGACY SrvDo026 at the do frame); mana {}/256 checked at the release and paid once (LEGACY ExecuteSkill: no srvstfunc); jump budget {} (calc1 ln34/par5 at {}); radius {} sub-tiles; {}; hit12 target order, contacts and table damage unchanged; damage synergy 0 (HOST POLICY); interrupt UNSUPPORTED; UseAttackRate clip rate not modelled",
        s.mana.cost256(rank),
        budget_at(s, if rank_on() { rank } else { 1 }),
        if rank_on() { format!("the rank; {RANK_ENV}=0 keeps level 1") } else { "the authored level 1".into() },
        s.radius,
        if s.in_town { "InTown: town casts admitted" } else { "no press and no chain with the caster in town (InTown blank: StartSkill / ExecuteSkill)" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pairs: &[(&str, &str)]) -> Row {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// The installed Chain Lightning columns (skills.txt row 53) the file evaluates.
    fn fixture() -> Row {
        row(&[
            ("skill", "Chain Lightning"), ("*Id", "53"), ("charclass", "sor"), ("srvdofunc", "26"), ("srvmissilea", "chainlightning"),
            ("srvmissileb", "chainlightning"), ("srvmissilec", "chainlightning"), ("aurarangecalc", "par1"), ("anim", "SQ"), ("seqnum", "12"),
            ("minmana", "1"), ("manashift", "8"), ("mana", "9"), ("lvlmana", "1"), ("interrupt", "1"), ("calc1", "ln34/par5"), ("Param1", "20"),
            ("Param3", "26"), ("Param4", "1"), ("Param5", "5"), ("Param8", "4"), ("HitShift", "8"), ("EType", "ltng"), ("EMin", "1"), ("EMax", "40"),
        ])
    }

    /// The installed `chainlightning` columns the contact rule needs.
    fn missile() -> MissileRow {
        MissileRow {
            name: MISSILE.into(), id: 93, vel: 30, max_vel: 30, range: 25, collide_type: 3, collide_kill: true, last_collide: true, next_hit: true,
            next_delay: 4, size: 2, srv_do_func: 1, srv_hit_func: 12, skill: NAME.into(), ..Default::default()
        }
    }

    #[test]
    fn rank_cost_and_budget() {
        let s = read_source(&fixture(), &missile()).unwrap();
        for (rank, mana) in [(1, 9), (2, 10), (20, 28)] {
            assert_eq!(s.mana.cost256(rank), mana * 256, "rank {rank}");
        }
        // Native proof (wiki 053): floor((level + 25) / 5): 5 at ranks 1-4, 6 at 5-9, 9 at 20.
        for (rank, budget) in [(1, 5), (4, 5), (5, 6), (9, 6), (10, 7), (20, 9)] {
            assert_eq!(budget_at(&s, rank), budget, "rank {rank}");
        }
        assert_eq!(s.radius, 20);
        assert!(!s.in_town, "installed row 53 has InTown blank");
    }

    #[test]
    fn row_refusals() {
        let skill = fixture();
        for (key, value) in [
            ("srvdofunc", "22"), ("srvstfunc", "1"), ("usemanaondo", "1"), ("srvmissile", "lightningbolt"), ("calc1", "ln12"),
            ("aurarangecalc", "par2"), ("Param5", "0"), ("EType", "fire"), ("anim", "SC"), ("srvmissilea", "lightningbolt"), ("*Id", "49"),
            ("InTown", "2"),
        ] {
            let mut bad = skill.clone();
            bad.insert(key.into(), value.into());
            assert!(read_source(&bad, &missile()).is_err(), "{key} {value}");
        }
        let mut passing = missile();
        passing.collide_kill = false;
        assert!(read_source(&skill, &passing).is_err(), "without CollideKill the leg would pass through");
        let mut other = missile();
        other.srv_hit_func = 0;
        assert!(read_source(&skill, &other).is_err(), "no hit12 = no chain");
        let mut ranged = missile();
        ranged.srv_hit_par[0] = 12;
        assert_eq!(read_source(&skill, &ranged).unwrap().radius, 12, "HitPar1 > 0 wins over aurarangecalc");
        let mut town = skill.clone();
        town.insert("InTown".into(), "1".into());
        assert!(read_source(&town, &missile()).unwrap().in_town);
    }

    /// The installed rows: cost 7168/256 and budget 9 at rank 20.
    #[test]
    fn installed_chain_lightning_rows() {
        let game = d2r_assets::gamefiles::require();
        let excel = |name: &str| game.read(&format!("data/global/excel/{name}")).unwrap_or_else(|e| panic!("{name}: {}", e.0));
        let (skills, missiles) = (excel("skills.txt"), excel("missiles.txt"));
        let skills = crate::map_particles::cast::tsv_rows(&skills);
        let skill = skills.iter().find(|r| int(r, "*Id") == Some(ID as i32)).expect("skills.txt row 53");
        let missile = MissileRow::find(&Tsv::parse(&missiles), MISSILE).expect("chainlightning row");
        let s = read_source(skill, &missile).unwrap();
        assert_eq!((s.mana.cost256(20), budget_at(&s, 20), s.radius, s.in_town), (7168, 9, 20, false));
    }
}
