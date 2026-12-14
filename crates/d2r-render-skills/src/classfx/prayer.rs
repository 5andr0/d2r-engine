//! Original Prayer costs and healing on the game's 25 Hz periodic skill clock.
//!
//! Recipients (SOURCE D2MOO 2eef3a65, legacy code reconstruction; D2R parity is a hypothesis): `SKILLS_SrvDo065_BasicAura`
//! (SkillPal.cpp 231-310) heals the Paladin, then every aurafilter 73731 (0x12003) target in the `ln12` range:
//! living players and monsters aligned with the Paladin, no NPC and no `noAura` row, outside town rooms
//! (`SKILLS_CheckAuraTarget` Skills.cpp 406-541, `SKILLS_IterateAuraTargets` 652-722). In the viewer these are the
//! companions and the converted monsters (CL1.skill-99).
use super::{Read, int, transformed_melee::ManaCost, tsv_rows};
use crate::{
    map_cows::companions::Roster,
    map_player_hit as player,
    map_units::{UnitRegistry, level_bonus, with_units},
};
use d2r_game::path::cell_of;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Mutex,
};

pub const ID: u32 = 99;
type Row = BTreeMap<String, String>;
struct Rules {
    period: u64,
    radius: [i32; 2],
    base: i32,
    tiers: [i32; 5],
    shift: u32,
    cost: ManaCost,
    eligible: BTreeSet<String>,
}

impl Rules {
    fn read(read: Read, row: &Row) -> Result<Self, String> {
        for (key, value) in [
            ("skill", "Prayer"),
            ("srvdofunc", "65"),
            ("aurafilter", "73731"),
            ("aurastate", "prayer"),
            ("auratargetstate", "prayer"),
            ("aurarangecalc", "ln12"),
            ("aurastat1", "hitpoints"),
            ("aurastatcalc1", "edns"),
            ("immediate", ""),
        ] {
            if !row.get(key).is_some_and(|s| s == value) {
                return Err(format!("unexpected {key}"));
            }
        }
        let number = |key: &str| int(row, key).ok_or_else(|| format!("missing {key}"));
        let mut tiers = [0; 5];
        for (i, v) in tiers.iter_mut().enumerate() {
            *v = number(&format!("EMinLev{}", i + 1))?;
        }
        let shift = number("HitShift")?;
        if !(0..=8).contains(&shift) {
            return Err("invalid HitShift".into());
        }
        let monsters = tsv_rows(&read("data/global/excel/monstats.txt")?);
        let eligible = monsters
            .iter()
            .filter(|r| {
                ["npc", "noAura"]
                    .iter()
                    .all(|key| r.get(*key).is_some_and(|v| v.is_empty() || v == "0"))
            })
            .filter_map(|r| r.get("Id").cloned())
            .collect();
        Ok(Self {
            period: number("perdelay")?.max(5) as u64,
            radius: [number("Param1")?, number("Param2")?],
            base: number("EMin")?,
            tiers,
            shift: shift as u32,
            cost: ManaCost::parse(row)?,
            eligible,
        })
    }
    fn next(&self, frame: u64) -> u64 {
        frame.div_ceil(self.period) * self.period + 1
    }
}

struct State {
    rules: Option<Rules>,
    next: Option<u64>,
    last: u64,
}
static STATE: Mutex<State> = Mutex::new(State {
    rules: None,
    next: None,
    last: 0,
});

pub(super) fn install(read: Read, row: &Row) {
    let rules = Rules::read(read, row)
        .inspect_err(|e| eprintln!("Prayer healing unavailable: {e}"))
        .ok();
    let mut state = STATE.lock().unwrap();
    if rules.is_none() && state.next.take().is_some() {
        player::end_prayer();
    }
    state.rules = rules;
}

/// Record the right-slot transition. Holding or re-selecting Prayer keeps its pending event.
pub fn select(active: bool) {
    if STATE.lock().unwrap().next.is_some() == active {
        return;
    }
    if active {
        let frame = with_units(|r| r.frame);
        let mut state = STATE.lock().unwrap();
        state.last = frame;
        state.next = state.rules.as_ref().map(|r| r.next(frame));
    } else {
        STATE.lock().unwrap().next = None;
        player::end_prayer();
    }
}

pub(crate) fn tick(reg: &mut UnitRegistry, roster: &Mutex<Roster>, owner: [f32; 3]) {
    let mut state = STATE.lock().unwrap();
    let State {
        rules: Some(rules),
        next: Some(next),
        last,
    } = &mut *state
    else {
        return;
    };
    if reg.frame < *last {
        *next = rules.next(reg.frame);
        player::end_prayer();
    }
    *last = reg.frame;
    if reg.frame < *next {
        return;
    }
    let Some(rank) = reg.damage_tables().map(|t| t.level).filter(|r| *r > 0) else {
        *next = rules.next(reg.frame);
        player::end_prayer();
        return;
    };
    let heal = (rules.base + level_bonus(rank, rules.tiers)) << rules.shift;
    let radius = rules.radius[0] + (rank - 1) * rules.radius[1];
    let mut roster = roster.lock().unwrap_or_else(|e| e.into_inner());
    while *next <= reg.frame {
        player::prayer_pulse(*next, rules.cost.cost256(rank), heal, || {
            let pets = roster.heal_prayer_allies(reg, owner, radius, heal, &rules.eligible);
            heal_converted(reg, owner, radius, heal, &rules.eligible) | pets
        });
        *next += rules.period;
    }
}

/// The converted monsters inside the Prayer range take the `hitpoints` aura stat, capped at their maximum life (the
/// `ITEMSTATCOSTFLAGINDEX_DIRECT` branch of `SKILLS_AuraCallback_BasicAura`, SkillPal.cpp 404-421). Returns whether a
/// value changed, which counts toward the extra aura mana payment (`field_40`).
fn heal_converted(reg: &mut UnitRegistry, owner: [f32; 3], radius: i32, heal: i32, eligible: &BTreeSet<String>) -> bool {
    if !reg.has_converted || heal <= 0 {
        return false;
    }
    let [cx, cy] = cell_of([owner[0], owner[2]]);
    let ids: Vec<_> = reg
        .units()
        .iter()
        .filter(|u| {
            let [x, y] = cell_of([u.pos[0], u.pos[2]]);
            let (dx, dy) = (i64::from(x) - i64::from(cx), i64::from(y) - i64::from(cy));
            u.converted()
                && u.hp256 > 0
                && u.hp256 < u.hp_max.saturating_mul(256)
                && eligible.contains(&u.monstats)
                && !crate::corpse::in_town(reg, u.pos)
                && dx * dx + dy * dy <= i64::from(radius).pow(2)
        })
        .map(|u| u.id)
        .collect();
    for &id in &ids {
        if let Some(u) = reg.unit_mut(id) {
            u.hp256 = u.hp256.saturating_add(heal).min(u.hp_max.saturating_mul(256));
            u.hp = u.hp256 >> 8;
        }
    }
    !ids.is_empty()
}

#[cfg(test)]
mod tests;
