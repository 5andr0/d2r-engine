//! The selected player's server Do66. The client Gleam has its own clock and never hits.
use super::{Read, Row, int};
use crate::classfx::transformed_melee::ManaCost;
use crate::map_units::{
    UnitHitResult, UnitRegistry, aura_proximity_damage, with_units,
};
use d2r_game::{path as nav, skills::Tsv};
use std::{collections::BTreeSet, sync::Mutex};

struct Rules {
    period: u64,
    hit_class: u8,
    cost: ManaCost,
    undead: BTreeSet<String>,
}

impl Rules {
    fn read(read: Read, row: &Row) -> Result<Self, String> {
        for (key, expected) in [
            ("*Id", "119"),
            ("charclass", "pal"),
            ("srvdofunc", "66"),
            ("aurafilter", "59270"),
            ("aurarangecalc", "ln12"),
            ("auratargetstate", ""),
            ("EType", "mag"),
            ("HitFlags", ""),
            ("ResultFlags", "11"),
            ("immediate", ""),
            ("EDmgSymPerCalc", "skill('Cleansing'.blvl)*par8"),
            ("srvstfunc", ""),
            ("usemanaondo", ""),
        ] {
            if row.get(key).map(|s| s.trim_matches('"')) != Some(expected) {
                return Err(format!("unrecognized Sanctuary {key}"));
            }
        }
        let period = int(row, "perdelay")
            .filter(|&v| v >= 5)
            .ok_or("missing perdelay")? as u64;
        let hit_class = int(row, "HitClass")
            .and_then(|v| u8::try_from(v).ok())
            .ok_or("missing HitClass")?;
        let bytes = read("data/global/excel/monstats.txt")?;
        let table = Tsv::parse(&bytes);
        if !["Id", "lUndead", "hUndead"].iter().all(|k| table.has(k)) {
            return Err("missing undead classification".into());
        }
        let undead = table
            .rows
            .iter()
            .filter(|r| table.get(r, "lUndead") == "1" || table.get(r, "hUndead") == "1")
            .map(|r| table.get(r, "Id").to_owned())
            .collect();
        Ok(Self {
            period,
            hit_class,
            cost: ManaCost::parse(row)?,
            undead,
        })
    }

    fn first(&self, frame: u64) -> u64 {
        frame.div_ceil(self.period) * self.period + 1
    }

    fn apply(
        &self,
        reg: &mut UnitRegistry,
        grid: &(impl nav::PathGrid + ?Sized),
        owner: [f32; 3],
        knock_mode: &impl Fn(usize) -> bool,
        knocks: &mut Vec<u64>,
    ) {
        let Some(tables) = reg.damage_tables().filter(|t| t.level > 0) else {
            return;
        };
        let Some(skill) = tables.skill("Sanctuary") else {
            return;
        };
        let radius = skill.params[0] + (tables.level - 1) * skill.params[1];
        let bonus = skill.params[6] as f32 / 100.;
        if radius <= 0 {
            return;
        }
        let range = skill.elem_range256(tables.level);
        let rolled = reg.roll_aura_damage(range);
        let center = nav::cell_of([owner[0], owner[2]]);
        let mut targets = Vec::new();
        for u in reg.units() {
            if !reg.companion_enemy(u)
                || reg.curse_neutral(u.id)
                || reg.kind(u.kind).boss
                || !self.undead.contains(&u.monstats)
            {
                continue;
            }
            let cell = nav::cell_of([u.pos[0], u.pos[2]]);
            let dx = i64::from(cell[0]) - i64::from(center[0]);
            let dz = i64::from(cell[1]) - i64::from(center[1]);
            if dx.abs() > i64::from(radius) || dz.abs() > i64::from(radius) {
                continue;
            }
            let squared = dx * dx + dz * dz;
            if squared <= i64::from(radius).pow(2)
                && !crate::map_monsters::collision_ray_trace(
                    grid,
                    center,
                    cell,
                    nav::mask::MISSILE_BARRIER,
                )
            {
                let damage = aura_proximity_damage(rolled, radius, squared as i32, bonus);
                targets.push((u.id, damage, knock_mode(u.kind)));
            }
        }
        for (id, damage, kb) in targets {
            // mKB takes priority over recovery, including a surviving magic-immune target.
            // A monster without mKB receives the original get-hit fallback.
            let result = reg.sanctuary_packet(id, damage, self.hit_class, !kb);
            if kb && matches!(result, UnitHitResult::Hit { hp_left } if hp_left > 0) {
                knocks.push(id);
            }
        }
    }
}

#[derive(Default)]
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

impl State {
    fn select(&mut self, active: bool, frame: u64) {
        if !active {
            self.next = None;
        } else if self.next.is_none() {
            self.last = frame;
            self.next = self.rules.as_ref().map(|r| r.first(frame));
        }
    }

    fn advance(
        &mut self,
        reg: &mut UnitRegistry,
        grid: &(impl nav::PathGrid + ?Sized),
        owner: [f32; 3],
        alive: bool,
        knock_mode: impl Fn(usize) -> bool,
    ) -> Vec<u64> {
        let mut knocks = Vec::new();
        let (Some(rules), Some(next)) = (&self.rules, &mut self.next) else {
            return knocks;
        };
        if reg.frame < self.last {
            *next = rules.first(reg.frame);
        }
        self.last = reg.frame;
        while *next <= reg.frame {
            *next += rules.period;
            let Some(rank) = reg
                .damage_tables()
                .map(|t| t.level)
                .filter(|&r| alive && r > 0)
            else {
                continue;
            };
            if !crate::corpse::in_town(reg, owner) {
                rules.apply(reg, grid, owner, &knock_mode, &mut knocks);
            }
            // The periodic executor attempts the ordinary cost after Do66. This row
            // has no use-mana-on-do precheck and its target callback adds no extra cost.
            crate::map_player_hit::spend_player_mana(rules.cost.cost256(rank));
        }
        knocks
    }
}

pub(super) fn install(read: Read, row: &Row) {
    let rules = Rules::read(read, row)
        .inspect_err(|e| eprintln!("Sanctuary pulse unavailable: {e}"))
        .ok();
    let mut state = STATE.lock().unwrap();
    if rules.is_none() {
        state.next = None;
    }
    state.rules = rules;
}

pub(in crate::classfx) fn installed() -> bool {
    STATE.lock().unwrap().rules.is_some()
}

/// Selection uses the authoritative game frame and survives repeated UI ticks.
pub fn select(active: bool) {
    if STATE.lock().unwrap().next.is_some() == active {
        return;
    }
    let frame = if active {
        with_units(|r| r.frame)
    } else {
        0
    };
    STATE.lock().unwrap().select(active, frame);
}

pub(crate) fn tick(
    reg: &mut UnitRegistry,
    grid: &(impl nav::PathGrid + ?Sized),
    owner: [f32; 3],
    map_seed: u64,
    knock_mode: impl Fn(usize) -> bool,
) -> Vec<u64> {
    let mut state = STATE.lock().unwrap();
    let Some(next) = state.next else {
        return Vec::new();
    };
    if reg.frame >= state.last && reg.frame < next {
        state.last = reg.frame;
        return Vec::new();
    }
    let alive =
        crate::map_player_hit::with_player(map_seed, |p| p.life256 > 0).unwrap_or(false);
    state.advance(reg, grid, owner, alive, knock_mode)
}

#[cfg(test)]
mod tests;
