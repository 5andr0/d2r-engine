use super::{Unit, UnitClass, UnitId, UnitRegistry};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Slowed {
    until: u64,
    velocity: i32,
    attack: i32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_units::{UnitKind, UnitMode};
    use SlowEvent::{DealtMelee, ReceivedMelee};

    #[test]
    fn clay_golem_slow_caps_refresh_expiry_and_resurrection() {
        let mut reg = UnitRegistry::new();
        let mut monster = UnitKind::blank("fallen1", "fallen1");
        monster.corpse.hostile = true;
        let normal = reg.add_kind(monster.clone());
        monster.monstats = "andariel".into();
        monster.boss = true;
        let boss = reg.add_kind(monster);
        for (kind, class, dealt, received) in [
            (normal, UnitClass::Normal, 90, 90),
            (normal, UnitClass::Champion, 50, 50),
            (normal, UnitClass::Unique, 50, 50),
            (normal, UnitClass::SuperUnique(0), 75, 90),
            (boss, UnitClass::Normal, 50, 90),
        ] {
            let id = reg.spawn(kind, [1., 0., 1.], 0.);
            reg.unit_mut(id).unwrap().class = class;
            let rates = |r: &UnitRegistry| r.unit(id).unwrap().slow_rates(r.frame);
            reg.apply_slowed(id, 100, DealtMelee);
            assert_eq!(rates(&reg), (-dealt, -dealt));
            reg.frame += 749;
            reg.apply_slowed(id, 11, ReceivedMelee);
            assert_eq!(rates(&reg), (-dealt, -11));
            reg.frame += 749;
            assert_eq!(rates(&reg), (-dealt, -11));
            reg.frame += 1;
            assert_eq!(rates(&reg), (0, 0));
            reg.apply_slowed(id, 100, ReceivedMelee);
            assert_eq!(rates(&reg), (-received, -received));
            reg.kill(id, "Attack", None);
            reg.set_mode(id, UnitMode::Dead);
            reg.apply_slowed(id, 63, DealtMelee);
            assert_eq!(rates(&reg), (0, 0));
            reg.resurrect(0, id).unwrap();
            assert_eq!(rates(&reg), (0, 0));
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum SlowEvent {
    DealtMelee,
    ReceivedMelee,
}

impl Unit {
    pub(crate) fn slow_rates(&self, now: u64) -> (i32, i32) {
        self.slowed
            .filter(|s| self.live() && now < s.until)
            .map_or((0, 0), |s| (s.velocity, s.attack))
    }
}

impl UnitRegistry {
    pub(crate) fn apply_slowed(&mut self, id: UnitId, percent: i32, event: SlowEvent) {
        let Some(u) = self.unit(id) else { return };
        let kind = self.kind(u.kind);
        if percent <= 0 || !u.live() || !kind.corpse.hostile {
            return;
        }
        // Event 19 also checks boss and hireling (the host has no hostile hirelings).
        // Event 27 caps by the monster's champion/unique bits only.
        let cap = match (u.class, event) {
            (UnitClass::Champion | UnitClass::Unique, _) => 50,
            (_, SlowEvent::DealtMelee) if kind.boss => 50,
            (UnitClass::SuperUnique(_), SlowEvent::DealtMelee) => 75,
            _ => 90,
        };
        let amount = -percent.min(cap);
        let until = self.frame + 750;
        // Refreshing the existing state list extends its life and rewrites attackrate and
        // other_animrate. The initial velocity stat stays until the list expires.
        let velocity = u
            .slowed
            .filter(|s| self.frame < s.until)
            .map_or(amount, |s| s.velocity);
        self.unit_mut(id).unwrap().slowed = Some(Slowed {
            until,
            velocity,
            attack: amount,
        });
    }
}
