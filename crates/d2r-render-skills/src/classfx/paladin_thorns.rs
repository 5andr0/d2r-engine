//! Thorns (103): the installed aura stats and their retaliation against monster melee, on the Paladin and on
//! the companions inside the aura.
//!
//! - installed skills.txt row: aurastate and auratargetstate `thorns`, aurastat1 `item_attackertakesdamage` = `edmn`
//!   (EMin + EMinLev1-5, HitShift), aurastat2 `thorns_percent` = `ln34` (Param3 + (rank - 1) x Param4), aurafilter
//!   73731, aurarangecalc `ln12` (Param1 + (rank - 1) x Param2), perdelay 50 (the same recipient rules as Might).
//! - public documentation (D2R patch 2.4 notes): Thorns "now deals a flat amount of damage when attacked in addition to
//!   returning a percentage of damage taken to the enemy when hit".
//! - classic source (D2MOO 2eef3a65, legacy code reconstruction; D2R parity is a hypothesis), SUnitDmg.cpp 2407-2417:
//!   the `attackedinmelee` event (itemstatcost `item_attackertakesdamage` itemeventfunc 6) runs for every resolved melee
//!   attack, then `SKILLS_ApplyThornsDamage` runs only for a successful hit whose attacker survived the melee events.
use super::{int, paladin_resistance, selected_aura};
use crate::map_units::{UnitId, UnitRegistry, apply_ratio, level_bonus};
use std::collections::BTreeMap;
use std::sync::RwLock;

pub const ID: u32 = 103;
/// SOURCE hit class of both retaliation packets (`SKILLS_ApplyThornsDamage`, `SKILLITEM_EventFunc06`: 0x8D;
/// the 0x80 layer is `paladin_thorns_hit` in sound's impact table).
pub const HIT_CLASS: u8 = 0x8d;
type Row = BTreeMap<String, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rule {
    emin: i32,
    emin_lev: [i32; 5],
    hit_shift: i32,
    percent_base: i32,
    percent_step: i32,
    radius: [i32; 2],
    period: u64,
}

impl Rule {
    pub(crate) fn read(row: &Row) -> Option<Self> {
        let expected = [
            ("*Id", "103"),
            ("charclass", "pal"),
            ("srvdofunc", "65"),
            ("aurafilter", "73731"),
            ("aurastate", "thorns"),
            ("auratargetstate", "thorns"),
            ("aurarangecalc", "ln12"),
            ("aurastat1", "item_attackertakesdamage"),
            ("aurastatcalc1", "edmn"),
            ("aurastat2", "thorns_percent"),
            ("aurastatcalc2", "ln34"),
        ];
        if expected.iter().any(|&(key, value)| row.get(key).is_none_or(|actual| actual.trim() != value)) {
            return None;
        }
        Some(Self {
            emin: int(row, "EMin")?,
            emin_lev: std::array::from_fn(|i| int(row, &format!("EMinLev{}", i + 1)).unwrap_or(0)),
            hit_shift: int(row, "HitShift")?,
            percent_base: int(row, "Param3")?,
            percent_step: int(row, "Param4")?,
            radius: [int(row, "Param1")?, int(row, "Param2")?],
            period: u64::try_from(int(row, "perdelay")?).ok().filter(|&p| p > 0)?,
        })
    }

    /// `item_attackertakesdamage` in 1/256 life: `edmn` = SKILLS_GetMinElemDamage >> 8 (EMin + level steps, shifted by
    /// HitShift; Thorns names no synergy), then the event packet's `nDamage << 8`.
    pub(crate) fn flat256(&self, rank: i32) -> i32 {
        if rank <= 0 {
            return 0;
        }
        (((self.emin + level_bonus(rank, self.emin_lev)) << self.hit_shift) >> 8) << 8
    }

    /// `thorns_percent` = `ln34`.
    pub(crate) fn percent(&self, rank: i32) -> i32 {
        if rank <= 0 { 0 } else { self.percent_base + (rank - 1) * self.percent_step }
    }

    fn retaliation(&self, rank: i32) -> Retaliation {
        Retaliation { flat256: self.flat256(rank), percent: self.percent(rank) }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Retaliation {
    pub(crate) flat256: i32,
    pub(crate) percent: i32,
}

impl Retaliation {
    /// SOURCE `SKILLS_ApplyThornsDamage`: the stored physical damage (after the defender's resistances, capped at its
    /// life) times the percent / 100. A player or hireling attacker gets (percent + 4) / 8; the viewer's
    /// melee attackers of the hero and its companions are monsters only.
    pub(crate) fn returned256(&self, physical256: i32) -> i32 {
        if physical256 <= 0 || self.percent <= 0 {
            return 0;
        }
        apply_ratio(physical256, self.percent, 100)
    }
}

struct Book {
    rule: Option<Rule>,
    rank: i32,
}

static BOOK: RwLock<Book> = RwLock::new(Book { rule: None, rank: 0 });

pub(super) fn install(skills: &[Row]) {
    let rule = skills.iter().find(|r| int(r, "*Id") == Some(ID as i32)).and_then(Rule::read);
    if rule.is_none() {
        eprintln!("Paladin Thorns {ID}: unrecognized installed skill row (retaliation off)");
    }
    *BOOK.write().unwrap_or_else(|e| e.into_inner()) = Book { rule, rank: crate::map_monsters::skill_level().0 };
}

fn installed() -> Option<Rule> {
    BOOK.read().unwrap_or_else(|e| e.into_inner()).rule
}

/// The Paladin's own Thorns stats: only while the class is the Paladin and Thorns is the selected right-slot aura.
/// Turning the aura off (another aura, Attack or a class switch) removes both stats at once: the classic right-skill
/// switch frees the old aura's self state list and clears its state immediately (D2MOO 2eef3a65 Skills.cpp 2987-3007,
/// legacy code reconstruction; D2R parity is a hypothesis). Recipient states keep their pulse duration.
pub(crate) fn player_retaliation() -> Option<Retaliation> {
    let book = BOOK.read().unwrap_or_else(|e| e.into_inner());
    active(paladin_resistance::paladin(), selected_aura(), book.rule, book.rank)
}

fn active(paladin: bool, selected: u32, rule: Option<Rule>, rank: i32) -> Option<Retaliation> {
    rule.filter(|_| paladin && selected == ID && rank > 0).map(|rule| rule.retaliation(rank))
}

/// The recipient area of the selected Thorns aura for the companion aura tick: `ln12` radius columns and perdelay.
pub(crate) fn area() -> Option<([i32; 2], u64)> {
    installed().map(|rule| (rule.radius, rule.period))
}

/// Thorns on one aura recipient (a companion): the rank of the latest refresh and the frame it ends, the same timed
/// rule as the Might recipient (a refresh replaces an ended state or one of a lower or equal rank).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recipient {
    rank: i32,
    until: u64,
}

impl Recipient {
    pub(crate) fn refresh(&mut self, rank: i32, frame: u64, until: u64) {
        if self.until <= frame || self.rank <= rank {
            *self = Self { rank, until };
        }
    }

    /// The recipient's Thorns stats at `frame`, or `None` once the state ended.
    pub(crate) fn retaliation(&self, frame: u64) -> Option<Retaliation> {
        let rule = installed()?;
        (frame < self.until && self.rank > 0).then(|| rule.retaliation(self.rank))
    }
}

/// One resolved monster melee attack on the hero: `hit_physical256` is the stored physical damage of a successful
/// hit, `None` for a miss.
pub(crate) fn melee_attack(r: &mut UnitRegistry, attacker: UnitId, hit_physical256: Option<i32>) {
    if let Some(retaliation) = player_retaliation() {
        retaliate(r, attacker, hit_physical256, retaliation);
    }
}

/// thornshit switch (read once): the attacker's `hit_thorns` overlay (class 0x8D, overlay 21) after a Thorns
/// packet, on a kill and on a soft-hit survivor. D2R_THORNS_HIT_OVERLAY=0 off.
pub(crate) fn hit_overlay_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_THORNS_HIT_OVERLAY").map_or(true, |v| v.trim() != "0"))
}

/// Both Thorns packets of one resolved melee attack on a holder of `t` (the hero or a recipient companion).
pub(crate) fn retaliate(r: &mut UnitRegistry, attacker: UnitId, hit_physical256: Option<i32>, t: Retaliation) {
    use crate::map_units::UnitHitResult;
    let live = |r: &UnitRegistry| r.unit(attacker).is_some_and(|u| u.targetable());
    let mut shown = false;
    // SOURCE (classic, D2MOO 2eef3a65 SUNITDMG_ExecuteMissileDamage SOFTHIT branch +
    // MONSTERMSG_SendMonsterUpdates action 19; client redivivus 44edd320 `UNITMODE_ShowElementalHitOverlay(unit, 0xd)`):
    // a soft hit sets the unit's
    // update flag and AI state 19, the next monster update sends action 19 with the last hit class, and the client
    // runs the hit-class selector: 0x8D picks overlay 21 `hit_thorns`. The flag is per unit, so both packets of one
    // attack show one overlay. A kill runs the same selector on entering death. D2R parity HYPOTHESIS; the percent
    // packet's SOFTHIT bit is UNRESOLVED (same rule assumed). D2R_THORNS_HIT_OVERLAY=0 off.
    let mut packet = |r: &mut UnitRegistry, raw256: i32, basis: &str| {
        let result = r.paladin_thorns(attacker, raw256, basis);
        shown |= matches!(result, UnitHitResult::Hit { .. } | UnitHitResult::Killed);
    };
    // `attackedinmelee`: every resolved melee attack. HYPOTHESIS for D2R: the installed aura stat registers this event
    // (the classic code registers item events for item stat lists only; the D2R 2.4 notes say "when attacked").
    if t.flat256 > 0 && live(r) {
        packet(r, t.flat256, "item_attackertakesdamage");
    }
    // A successful hit whose attacker survived the melee events (Iron Maiden, the flat Thorns packet).
    if let Some(physical) = hit_physical256 {
        let returned = t.returned256(physical);
        if returned > 0 && live(r) {
            packet(r, returned, "thorns_percent");
        }
    }
    if shown && hit_overlay_on() {
        if let Some(u) = r.unit(attacker) {
            crate::map_cows::companions::death_fx::queue(u);
        }
    }
}

#[cfg(test)]
mod tests;
