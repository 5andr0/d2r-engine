//! Reconstructed Sorceress spell mastery stages. The practice character learns each passive independently.
use super::{Unit, UnitRegistry, apply_ratio}; // DamageRule moved with SpellDamageDisplay
use std::collections::HashMap;

const MASTERIES: [(&str, &str, &str, &str); 3] = [
    ("61", "Fire Mastery", "passive_fire_mastery", "D2R_FIRE_MASTERY_RANK"),
    ("63", "Lightning Mastery", "passive_ltng_mastery", "D2R_LIGHTNING_MASTERY_RANK"),
    ("65", "Cold Mastery", "passive_cold_pierce", "D2R_COLD_MASTERY_RANK"),
];

pub(crate) fn mastery_max(row: &HashMap<String, String>) -> Option<u8> {
    let get = |key: &str| row.get(key).map(String::as_str).unwrap_or("");
    if get("charclass") != "sor" || get("passive") != "1" || get("passivecalc1") != "ln12" {
        return None;
    }
    MASTERIES.iter().find(|&&(id, name, stat, _)| {
        get("*Id") == id && get("skill") == name && get("passivestat1") == stat
    })?;
    get("Param1").parse::<i32>().ok()?;
    get("Param2").parse::<i32>().ok()?;
    get("maxlvl").parse().ok().filter(|&max| max > 0)
}

pub fn practice_ranks() -> [u8; 3] {
    MASTERIES.map(|(_, _, _, key)| {
        let rank = std::env::var(key).ok().and_then(|s| s.trim().parse::<i32>().ok()).unwrap_or(0);
        rank.clamp(0, i32::from(u8::MAX)) as u8
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct SorceressMasteries {
    fire: i32,
    lightning: i32,
    cold_pierce: i32,
}

impl SorceressMasteries {
    pub(super) const NONE: Self = Self { fire: 0, lightning: 0, cold_pierce: 0 };

    pub(super) fn fire_percent(self) -> i32 {
        self.fire
    }

    pub(super) fn damage_range(self, element: usize, base: [i32; 2]) -> [i32; 2] {
        let percent = match element {
            2 => self.fire,
            3 => self.lightning,
            _ => return base,
        };
        base.map(|v| v + apply_ratio(v, percent, 100))
    }
}

impl UnitRegistry {
    /// Learned ranks in Fire, Lightning, Cold order. Replacing damage tables clears the owner.
    pub fn set_sorceress_mastery_ranks(&mut self, ranks: [u8; 3]) {
        let Some(tables) = self.damage_tables() else { return };
        let [fire, lightning, cold_pierce] = std::array::from_fn(|i| {
            if ranks[i] == 0 { return 0; }
            let name = MASTERIES[i].1;
            let Some(row) = tables.skill(name).filter(|r| r.mastery_max > 0) else {
                eprintln!("906 {name} rank {} withheld: installed passive formula unavailable", ranks[i]);
                return 0;
            };
            let rank = i32::from(ranks[i].min(row.mastery_max));
            row.params[0] + (rank - 1) * row.params[1]
        });
        self.sorceress_masteries = SorceressMasteries { fire, lightning, cold_pierce };
    }

    /// One log line: requested and effective learned ranks with the owner stat each one sets.
    pub fn sorceress_mastery_summary(&self, ranks: [u8; 3]) -> String {
        let m = self.sorceress_masteries;
        let values = [format!("+{}% fire", m.fire), format!("+{}% lightning", m.lightning), format!("-{} cold resistance", m.cold_pierce)];
        let caps = MASTERIES.map(|(_, name, _, _)| self.damage_tables().and_then(|t| t.skill(name)).map_or(0, |r| r.mastery_max));
        (0..3).map(|i| {
            let (_, name, stat, key) = MASTERIES[i];
            format!("{name} {key}={} learned {} ({stat} {})", ranks[i], ranks[i].min(caps[i]), values[i])
        }).collect::<Vec<_>>().join("; ")
    }

    /// The owner's mastery on a range that already carries the skill's synergy
    /// (SOURCE `SKILLS_GetMin/MaxElemDamage`: synergy first, mastery on the raised value).
    #[cfg(feature = "map-particles")]
    pub(crate) fn sorceress_mastery_range(&self, skill: &str, element: usize, base: [i32; 2]) -> [i32; 2] {
        self.masteries_for(skill).damage_range(element, base)
    }

    pub(super) fn masteries_for(&self, skill: &str) -> SorceressMasteries {
        if self.sorceress_masteries != SorceressMasteries::NONE && self.companion_attacker.is_none()
            && self.damage_tables().and_then(|t| t.skill(skill)).is_some_and(|row| row.sorceress)
        {
            self.sorceress_masteries
        } else {
            SorceressMasteries::NONE
        }
    }

    pub(super) fn skill_resistances(&self, unit: &Unit, masteries: SorceressMasteries) -> [i32; 6] {
        let mut resist = self.effective_resist(unit);
        if masteries.cold_pierce != 0 && resist[4] < 100 {
            let original = self.kinds[unit.kind].resist[4].saturating_add(unit.resist_add[4]);
            let pierce = if original >= 100 { masteries.cold_pierce / 5 } else { masteries.cold_pierce };
            resist[4] = resist[4].saturating_sub(pierce).max(-100);
        }
        resist
    }

    /// Cold duration and cold HP damage use the same recipient-specific resistance.
    pub(crate) fn sorceress_cold_resist(&self, id: u64, skill: &str) -> Option<i32> {
        if !self.damage_tables()?.skill(skill)?.sorceress || self.companion_attacker.is_some() {
            return None;
        }
        Some(self.skill_resistances(self.unit(id)?, self.sorceress_masteries)[4])
    }
}

// The retail hover display math moved to `retail_display` (feature `retail-display`, off in
// ES and client builds); re-exported here under its old path for the reference viewer and the tests.
#[cfg(any(test, feature = "retail-display"))]
pub use super::retail_display::SpellDamageDisplay;

#[cfg(test)]
mod tests;
