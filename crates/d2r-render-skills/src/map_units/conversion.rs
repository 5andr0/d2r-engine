use super::*;
use crate::corpse::LivingHandle;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Converted {
    generation: u64,
    until: u64,
    saved: Option<(i32, i32)>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Might {
    pub(crate) generation: u64,
    pub(crate) rank: i32,
    pub(crate) percent: i32,
    pub(crate) until: u64,
}

impl Unit {
    pub(super) fn clear_conversion_on_raise(&mut self) {
        if let Some((level, max)) = self.conversion.take().and_then(|c| c.saved) {
            self.level_add = level;
            self.hp_max = max;
        }
        self.conversion_might = None;
        self.allegiance_changed = false;
    }
    pub(crate) fn converted(&self) -> bool {
        self.conversion
            .is_some_and(|c| c.generation == self.life_generation)
            && self.live()
    }
    pub(crate) fn converted_might(&self, frame: u64) -> i32 {
        self.conversion_might
            .filter(|a| a.generation == self.life_generation && a.until > frame && self.live())
            .map_or(0, |a| a.percent)
    }
}

impl UnitRegistry {
    pub(crate) fn convertible(&self, u: &Unit) -> bool {
        self.kind(u.kind).corpse.switch_ai
            && !self.curse_neutral(u.id)
            && self.companion_enemy(u)
            && matches!(u.class, UnitClass::Normal | UnitClass::Minion)
    }
    pub(crate) fn convert(
        &mut self,
        h: LivingHandle,
        duration: u64,
        owner_level: i32,
        target_level: i32,
    ) -> bool {
        if !crate::corpse::resolve_living(self, h).is_some_and(|u| self.convertible(u))
            || owner_level < 1
            || target_level < 1
            || duration == 0
        {
            return false;
        }
        let until = self.frame.saturating_add(duration);
        let u = self.unit_mut(h.id).unwrap();
        let saved = (target_level > owner_level).then(|| {
            let old = (u.level_add, u.hp_max);
            u.level_add -= target_level - owner_level;
            u.hp_max = ((i64::from(u.hp_max) * i64::from(owner_level) / i64::from(target_level))
                as i32)
                .max(1);
            u.hp256 = (((i64::from(u.hp256 >> 8) * i64::from(owner_level)
                / i64::from(target_level))
                << 8) as i32)
                .clamp(1, u.hp_max.saturating_mul(256));
            u.hp = u.hp256 >> 8;
            old
        });
        u.conversion_might = None;
        u.conversion = Some(Converted {
            generation: h.life_generation,
            until,
            saved,
        });
        u.allegiance_changed = true;
        u.cast = None;
        self.has_converted = true;
        self.set_mode(h.id, UnitMode::Neutral);
        true
    }

    pub(super) fn expire_conversions(&mut self) {
        self.has_converted = false;
        for u in &mut self.units {
            let Some(c) = u.conversion else { continue };
            if u.life_generation == c.generation && u.live() && self.frame < c.until {
                self.has_converted = true;
                continue;
            }
            u.conversion = None;
            if u.life_generation != c.generation {
                continue;
            }
            if let Some((level, max)) = c.saved {
                u.conversion_might = None;
                let hp = i64::from(max) * i64::from(u.hp256 >> 8) / i64::from(u.hp_max.max(1));
                u.hp_max = max;
                u.level_add = level;
                if u.live() && u.hp256 > 0 {
                    u.hp256 = (hp as i32)
                        .saturating_mul(256)
                        .clamp(1, max.saturating_mul(256));
                    u.hp = u.hp256 >> 8;
                }
            }
            u.allegiance_changed = true;
        }
    }

    pub(crate) fn conversion_opponents(&self, actor: &Unit, h: LivingHandle) -> bool {
        crate::corpse::resolve_actor(self, h).is_some_and(|t| actor.converted() != t.converted())
    }

    pub(crate) fn conversion_target(
        &self,
        actor: &Unit,
        normal_target: [f32; 3],
        normal_size: u32,
        ai_range: i32,
        grid: &(impl d2r_game::path::PathGrid + ?Sized),
    ) -> Option<LivingHandle> {
        use d2r_game::path::{cell_of, mask};
        if !self.has_converted {
            return None;
        }
        let own = cell_of([actor.pos[0], actor.pos[2]]);
        let dist = |p: [f32; 3], size| {
            crate::map_monster_ai::ai_distance_sized(own, cell_of([p[0], p[2]]), size)
        };
        let range = if actor.converted() {
            ai_range
        } else {
            dist(normal_target, normal_size as i32).min(ai_range)
        };
        self.units
            .iter()
            .filter(|t| {
                t.converted() != actor.converted()
                    && t.targetable()
                    && self.kind(t.kind).corpse.hostile
                    && !crate::corpse::in_town(self, t.pos)
            })
            .filter_map(|t| {
                let d = dist(t.pos, t.size[0] as i32);
                (d <= range
                    && !crate::map_monsters::units_test_collision(
                        grid,
                        own,
                        actor.size[0],
                        cell_of([t.pos[0], t.pos[2]]),
                        t.size[0],
                        mask::MISSILE_BARRIER,
                    ))
                .then_some((d, t.id, t))
            })
            .min_by_key(|(d, id, _)| (*d, *id))
            .map(|(_, id, t)| LivingHandle {
                id,
                life_generation: t.life_generation,
            })
    }
}
