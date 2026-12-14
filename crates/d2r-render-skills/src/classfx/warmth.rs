//! Sorceress Warmth 37 on the ordinary Play mana pool (CL1.skill-37).
//!
//! Installed row: a passive (`passive` 1, no cast function, no missile) whose `passivestat1` is
//! `manarecoverybonus` with `passivecalc1` `ln12` over Param1 30 / Param2 12, so the bonus is 30 % at rank 1 and
//! +12 % per further rank (258 % at rank 20). Classic `EVENTS_ManaRegen` (D2MOO 2eef3a65 `PlrModes.cpp`, run once
//! per 25 Hz game frame by `D2GAME_EVENTS_StatRegen`) adds per frame
//! `CalculatePercentage(max(1, max mana / (25 x charstats ManaRegen)), manarecoverybonus + 100, 100)` plus the flat
//! `manarecovery` stat (0 here: no gear). The viewer's pool already ran that frame rule with a bonus of 0; this file
//! supplies the passive's bonus for the Sorceress.
//!
//! Rank: HOST POLICY one skill level for every skill (`D2R_SKILL_LEVEL`, default 20), so an ordinary Sorceress has
//! Warmth at that level; `D2R_WARMTH_RANK37=<0..60>` overrides it and `D2R_WARMTH37=0` turns the bonus off (rank 0).
//! A skill test sweep can switch the rank inside one run with the `select_class` tokens `warmth:<rank>`,
//! `warmth:default` and print the live pool with `warmth:sample` ([`script_token`]).
//! Classic passives of an unlearned skill give no stat list, so rank 0 is no bonus (not `ln12` at level 0).
use super::int;
use d2r_game::missile_unit_hit::eval_skill_calc;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::sync::RwLock;

pub const ID: u32 = 37;
const NAME: &str = "Warmth";
const STAT: &str = "manarecoverybonus";
pub const OFF_ENV: &str = "D2R_WARMTH37";
pub const RANK_ENV: &str = "D2R_WARMTH_RANK37";
const CLASS: &str = "sorceress";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Source {
    calc: String,
    params: [i32; 8],
}

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);
/// Sweep override of the rank; -1 = none (the env / host rank applies).
static SCRIPT_RANK: AtomicI32 = AtomicI32::new(-1);
/// The last printed (rank, multiplier, per-frame) receipt key, so the regen line prints once per change.
static LAST_RECEIPT: AtomicU64 = AtomicU64::new(u64::MAX);

/// Validate the installed Warmth row; `publish` makes it the live source.
pub(super) fn install(skill: &BTreeMap<String, String>, publish: bool) -> Result<(), String> {
    let source = read_source(skill);
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Warmth source lock poisoned")?;
        *live = None;
        return source.map(|source| *live = Some(source));
    }
    source.map(|_| ())
}

fn read_source(skill: &BTreeMap<String, String>) -> Result<Source, String> {
    let text = |key: &str| skill.get(key).map(|value| value.trim().trim_matches('"')).unwrap_or("");
    if int(skill, "*Id") != Some(ID as i32) {
        return Err("unsupported Warmth *Id".into());
    }
    for (key, value) in [("skill", NAME), ("charclass", "sor"), ("passive", "1"), ("passivestat1", STAT)] {
        if text(key) != value {
            return Err(format!("unsupported Warmth {key}"));
        }
    }
    // One passive stat, no cast function and no missile: anything else is a different skill shape.
    if (2..=5).any(|n| !text(&format!("passivestat{n}")).is_empty())
        || ["srvstfunc", "srvdofunc", "srvmissile", "aurastate"].into_iter().any(|key| !matches!(text(key), "" | "0"))
    {
        return Err("Warmth is no longer a single-stat passive".into());
    }
    let calc = text("passivecalc1").to_string();
    let params = std::array::from_fn(|i| int(skill, &format!("Param{}", i + 1)).unwrap_or(0));
    let source = Source { calc, params };
    // The formula must evaluate with the ported calc subset at every rank.
    for rank in [1, 20, 60] {
        bonus_of(&source, rank)?;
    }
    Ok(source)
}

fn bonus_of(source: &Source, rank: i32) -> Result<i32, String> {
    if rank <= 0 {
        return Ok(0);
    }
    eval_skill_calc(&source.calc, &source.params, rank, &|_| None)
}

pub fn installed() -> bool {
    SOURCE.read().is_ok_and(|source| source.is_some())
}

/// The passive bonus is on (installed row, no off switch).
pub fn on() -> bool {
    installed() && std::env::var(OFF_ENV).map_or(true, |value| value.trim() != "0")
}

/// The active Warmth rank and where it came from.
pub fn rank() -> (i32, &'static str) {
    if !on() {
        return (0, "off");
    }
    let script = SCRIPT_RANK.load(Ordering::Relaxed);
    if script >= 0 {
        return (script, "sweep token");
    }
    if let Some(rank) = std::env::var(RANK_ENV).ok().and_then(|value| value.trim().parse::<i32>().ok()) {
        return (rank.clamp(0, 60), RANK_ENV);
    }
    (crate::map_monsters::skill_level().0, "host skill level")
}

/// The installed `manarecoverybonus` percent at `rank` (0 when not installed or unlearned).
pub fn bonus_pct(rank: i32) -> i32 {
    SOURCE.read().ok().and_then(|source| source.as_ref().and_then(|source| bonus_of(source, rank).ok())).unwrap_or(0)
}

/// Classic per-frame mana recovery from the base multiplier `max(1, max / (25 x ManaRegen))` and the bonus percent.
pub fn per_frame256(multiplier: i32, bonus: i32) -> i32 {
    crate::map_monsters::calculate_percentage(multiplier, bonus + 100, 100)
}

/// The per-frame recovery of the active class's pool. `multiplier` is the
/// pool's base rate (the classic multiplier, bonus 0). Called under the player lock: no other lock is taken.
pub(crate) fn regen_per_frame256(class: &str, multiplier: i32) -> i32 {
    if !class.eq_ignore_ascii_case(CLASS) || !on() {
        return multiplier;
    }
    let (rank, from) = rank();
    let bonus = bonus_pct(rank);
    let per = per_frame256(multiplier, bonus);
    let key = (rank as u64 & 0xffff) << 48 | (multiplier as u64 & 0xff_ffff) << 24 | (per as u64 & 0xff_ffff);
    if LAST_RECEIPT.swap(key, Ordering::Relaxed) != key {
        println!(
            "906 classes warmth regen: Sorceress Warmth rank {rank} ({from}) {STAT} {bonus} -> {per}/256 mana per game frame (base {multiplier}/256; classic EVENTS_ManaRegen CalculatePercentage(base, {}, 100); {OFF_ENV}=0 off)",
            bonus + 100
        );
    }
    per
}

/// Sweep tokens of a `select_class` segment: `warmth:<rank>`, `warmth:default` (the env / host rank again) and
/// `warmth:sample` (prints the pool advanced to the registry frame). False for every other name.
pub fn script_token(name: &str, sweep: bool) -> bool {
    let Some(arg) = name.trim().strip_prefix("warmth:") else { return false };
    if !sweep {
        println!("906 classes warmth token {name:?} ignored outside the skill test sweep");
        return true;
    }
    match arg.trim() {
        "sample" => sample(),
        "default" => {
            SCRIPT_RANK.store(-1, Ordering::Relaxed);
            println!("906 classes warmth token: rank {:?}", rank());
            sample();
        }
        value => match value.parse::<i32>() {
            Ok(n) => {
                SCRIPT_RANK.store(n.clamp(0, 60), Ordering::Relaxed);
                println!("906 classes warmth token: rank {:?}", rank());
                sample();
            }
            Err(_) => println!("906 classes warmth token {name:?} unreadable"),
        },
    }
    true
}

fn sample() {
    if crate::map_player_hit::current_player_mana().is_none() {
        println!("906 classes warmth sample: no live player mana pool");
        return;
    }
    let frame = crate::map_units::with_units(|registry| registry.frame);
    // The pool exists (checked above), so the map seed of a first creation is never used.
    crate::map_player_hit::with_player(0, |player| player.advance(frame));
    let Some(mana) = crate::map_player_hit::current_player_mana() else { return };
    let (rank, from) = rank();
    println!(
        "906 classes warmth sample registry frame {frame}: mana {}/{} rank {rank} ({from}) {STAT} {}",
        mana.current256,
        mana.max256,
        bonus_pct(rank)
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row() -> BTreeMap<String, String> {
        [
            ("skill", "Warmth"), ("*Id", "37"), ("charclass", "sor"), ("passive", "1"), ("passivestate", "warmth"),
            ("passivestat1", "manarecoverybonus"), ("passivecalc1", "ln12"), ("Param1", "30"), ("Param2", "12"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
    }

    #[test]
    fn warmth_bonus_and_classic_frame_rule() {
        let source = read_source(&row()).unwrap();
        assert_eq!(bonus_of(&source, 0), Ok(0));
        assert_eq!(bonus_of(&source, 1), Ok(30));
        assert_eq!(bonus_of(&source, 20), Ok(258));
        // Level 32 Sorceress: max 24832/256, ManaRegen 120 -> base multiplier 24832 / 3000 = 8.
        assert_eq!(per_frame256(8, 0), 8);
        assert_eq!(per_frame256(8, 30), 10);
        assert_eq!(per_frame256(8, 258), 28);
        // A level 1 Sorceress (35 energy): 8960 / 3000 = 2 -> 2, 2 (2.6 truncated), 7 (7.16).
        assert_eq!(per_frame256(2, 30), 2);
        assert_eq!(per_frame256(2, 258), 7);
    }

    #[test]
    fn other_shapes_are_withheld() {
        let mut second = row();
        second.insert("passivestat2".into(), "item_fireskill".into());
        assert!(read_source(&second).is_err());
        let mut stat = row();
        stat.insert("passivestat1".into(), "manarecovery".into());
        assert!(read_source(&stat).is_err());
    }

    /// The installed row, when the extracted tables are present.
    #[test]
    fn installed_warmth_row() {
        let files = d2r_assets::gamefiles::require();
        let bytes = files.read("data/global/excel/skills.txt").unwrap();
        let rows = crate::map_particles::cast::tsv_rows(&bytes);
        let row = rows.iter().find(|s| int(s, "*Id") == Some(ID as i32)).expect("Warmth row");
        let source = read_source(row).unwrap();
        assert_eq!((bonus_of(&source, 1), bonus_of(&source, 20)), (Ok(30), Ok(258)));
    }
}
