use super::{Roster, UnitRegistry, nav, xz};
use std::collections::BTreeSet;

impl Roster {
    pub(crate) fn heal_prayer_allies(
        &mut self,
        reg: &UnitRegistry,
        owner: [f32; 3],
        radius: i32,
        heal: i32,
        eligible: &BTreeSet<String>,
    ) -> bool {
        let center = nav::cell_of(xz(owner));
        let mut healed = false;
        for pet in &self.pets {
            let Some(unit) = self.actors.unit_mut(pet.id) else {
                continue;
            };
            if !unit.live()
                || unit.hp256 <= 0
                || unit.hp256 >= pet.max_life256
                || !eligible.contains(&unit.monstats)
                || crate::corpse::in_town(reg, unit.pos)
            {
                continue;
            }
            let [x, y] = nav::cell_of(xz(unit.pos));
            let dx = i64::from(x) - i64::from(center[0]);
            let dy = i64::from(y) - i64::from(center[1]);
            if dx * dx + dy * dy > i64::from(radius).pow(2) {
                continue;
            }
            unit.hp256 = unit.hp256.saturating_add(heal).min(pet.max_life256);
            unit.hp = unit.hp256 >> 8;
            healed = true;
        }
        healed
    }
}
