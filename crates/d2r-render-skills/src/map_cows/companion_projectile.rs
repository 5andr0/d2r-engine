use super::*;
use crate::map_monster_missile::{self as missile, FlightShared, Launch};
use d2r_game::missile_collision::{
    self as movement, End, MissileRow, MissileTracer, TickOutcome, UnitHit, UnknownPolicy,
};
use d2r_game::missile_unit_hit::{
    MissileUnitState, TargetUnit, UnitRef, UnitType, find_target,
};
use d2r_game::walkability::CollisionGrid;
use std::sync::Arc;

pub(super) use missile::COMPANION_MISSILES as NAMES;

#[derive(Debug, Clone)]
pub struct Shot {
    pub row: MissileRow,
    pub skill: String,
    pub rank: i32,
    pub radius: i32,
    pub(super) donor: Option<DonorShot>,
}

#[derive(Debug, Clone)]
pub(super) enum DonorShot {
    Spike(QuillSpike),
    ShamanFire { fire256: [i32; 2], crit: i32 },
}

#[derive(Debug, Clone)]
pub(super) struct QuillSpike {
    tables: Arc<missile::Tables>,
    damage256: [i32; 2],
    attack_rating: i32,
    owner_level: i32,
}

impl Shot {
    pub(super) fn quill(tables: &Arc<missile::Tables>, monster: &missile::MonsterDamage) -> Result<(Self, [i32; 2]), String> {
        let (base, damage) = tables.missiles.get("spike1").ok_or("Quill Rat spike row missing")?;
        let rank = missile::missile_level(tables.skill_bonus);
        let (min, max, attack_rating) = missile::owner_stats(tables, monster, 1);
        let mut row = base.clone();
        row.vel = missile::missile_vel(damage, rank);
        row.range = missile::missile_range(damage, rank);
        let damage256 = missile::damage_range(damage, rank, min, max)?;
        let spike = QuillSpike {
            tables: tables.clone(),
            damage256,
            attack_rating,
            owner_level: monster.level.max(1).min(crate::map_player_hit::player_level()),
        };
        Ok((Self { row, skill: "Revive".into(), rank, radius: 0, donor: Some(DonorShot::Spike(spike)) }, damage256))
    }

    pub(super) fn shaman(tables: &missile::Tables, monster: &str, fire: &units::MonSkill) -> Result<Self, String> {
        let name = tables.skill_missile(monster, &fire.skill)?;
        if name != "shafire1" || name != fire.missile { return Err("ShamanFire missile unresolved".into()); }
        let (base, damage) = tables.missiles.get(&name).ok_or("ShamanFire missile missing")?;
        let rank = fire.level + tables.skill_bonus;
        let (element, fire256) = missile::elem_range(damage, rank)?.ok_or("ShamanFire damage missing")?;
        if element != "fire" || damage.src_damage != 0 || base.to_hit || base.srv_hit_func != 0 {
            return Err("ShamanFire contact unresolved".into());
        }
        let mut row = base.clone();
        row.vel = missile::missile_vel(damage, rank);
        row.range = missile::missile_range(damage, rank);
        let crit = tables.monsters[monster].crit;
        Ok(Self { row, skill: fire.skill.clone(), rank, radius: 0, donor: Some(DonorShot::ShamanFire { fire256, crit }) })
    }

    pub(super) fn at_action(&self, attack: &Attack, might_percent: i32) -> Self {
        let mut shot = self.clone();
        if let (Some(DonorShot::Spike(spike)), Attack::Original(ranges)) = (&mut shot.donor, attack) {
            // SrcDamage carries the donor's physical percent, including the owner's trained Revive damage.
            spike.damage256 = ranges.range(1, might_percent);
        }
        shot
    }

    #[cfg(test)]
    pub(super) fn assert_might_spike_snapshot(&self, attack: &Attack) {
        let damage = |shot: &Shot| match shot.donor.as_ref().unwrap() {
            DonorShot::Spike(spike) => spike.damage256,
            _ => panic!("expected installed spike1"),
        };
        let airborne = self.at_action(attack, 40);
        let after_expiry = self.at_action(attack, 0);
        assert_eq!(damage(&after_expiry), [358, 716]); // 40% mastery only
        assert_eq!(damage(&airborne), [460, 921]); // 40% mastery + 40% Might, once
        assert_eq!(damage(self), [256, 512]);
    }
}
pub struct Flight {
    owner: u64,
    serial: u64,
    monster: String,
    shot: Shot,
    tracer: MissileTracer,
    state: MissileUnitState,
    age: f32,
    shared: Arc<FlightShared>,
    seed: D2Seed,
}

impl Flight {
    pub fn launch(
        serial: u64,
        owner: u64,
        monster: &str,
        shot: Shot,
        origin: [f32; 3],
        toward: [f32; 3],
    ) -> Option<Self> {
        let from = movement::world_to_q16(origin[0], origin[2]);
        let (dir, aim) = if shot.donor.is_some() {
            missile::monster_aim(origin, toward)?
        } else {
            let aim = movement::aim_to_cell_q12(from, movement::cell_of(movement::world_to_q16(toward[0], toward[2])));
            if aim == [0, 0] { return None; }
            ([aim[0] as f32 / 4096., 0., aim[1] as f32 / 4096.], aim)
        };
        let tracer = MissileTracer::new(&shot.row, from, aim, None, UnknownPolicy::Block);
        let state = MissileUnitState::new(
            &shot.row,
            Some(UnitRef {
                kind: UnitType::Player,
                id: 0,
            }),
        );
        let shared = Arc::new(FlightShared::default());
        missile::publish(vec![Launch {
            serial: serial | FRIENDLY_BIT,
            unit: owner | FRIENDLY_BIT,
            monstats: monster.into(),
            missile: shot.row.name.clone(),
            plan_key: missile::plan_key(shot.row.id),
            origin,
            dir,
            speed_world_per_s: missile::speed_world_per_s(shot.row.vel),
            life_s: shot.row.range as f32 / 25.,
            shared: shared.clone(),
            policies: vec![],
        }]);
        Some(Self {
            owner,
            serial: serial | FRIENDLY_BIT,
            monster: monster.into(),
            shot,
            tracer,
            state,
            shared,
            age: 0.,
            seed: D2Seed::for_unit(owner, serial),
        })
    }

    pub fn tick(&mut self, dt: f32, grid: &CollisionGrid, enemies: &mut UnitRegistry) -> bool {
        self.age += dt;
        while self.tracer.tick < (self.age * 25. + 0.0001).floor() as u32 {
            let targets: Vec<_> = enemies
                .units()
                .iter()
                .filter(|u| enemies.companion_enemy(u))
                .filter_map(|u| {
                    let cell = movement::cell_of(movement::world_to_q16(u.pos[0], u.pos[2]));
                    Some(TargetUnit::monster(
                        u32::try_from(u.id).ok()?,
                        cell,
                        u.size[0] as u8,
                    ))
                })
                .collect();
            let mut probe = |q: movement::UnitQuery| {
                let i = find_target(
                    &self.shot.row,
                    &self.state,
                    &targets,
                    q.cell,
                    q.size,
                    enemies.frame,
                )?;
                Some(UnitHit {
                    cell: q.cell,
                    unit: targets[i].id,
                })
            };
            if let TickOutcome::Ended(contact) = self.tracer.tick(grid, Some(&mut probe)) {
                self.shared.set_end(contact.time_s() as f32);
                let hit = movement::hit_result(&self.shot.row, contact.end.kind());
                let centre = movement::cell_of(contact.pos_q16);
                // One impact cue per projectile: a registry hit that names this missile already
                // places its HitSound at the victim, so the end event keeps only the effects.
                let carried = enemies.with_companion_attacker(self.owner | FRIENDLY_BIT, |enemies| {
                    let mut carried = false;
                    if hit.server_hit_func == Some(1) {
                        let ids = d2r_game::missile_unit_hit::area_damage_targets(
                            centre,
                            self.shot.radius,
                            &targets,
                            None,
                        );
                        if let Some(t) = enemies
                            .damage_tables()
                            .and_then(|d| d.skill(&self.shot.skill))
                        {
                            let roll = units::roll_damage256(
                                &mut self.seed,
                                t.elem_range256(self.shot.rank),
                            );
                            for id in ids {
                                carried |= carries_cue(enemies.damage_element_table(
                                    u64::from(id.id),
                                    &self.shot.skill,
                                    Some(&self.shot.row.name),
                                    2,
                                    [roll; 2],
                                ));
                            }
                        }
                    } else if let End::Unit(unit) = contact.end {
                        carried = self.apply(enemies, u64::from(unit.unit));
                    }
                    carried
                });
                let mut hit = hit;
                if carried {
                    hit.hit_sound = None;
                }
                missile::publish_end(missile::EndFx {
                    serial: self.serial,
                    monstats: self.monster.clone(),
                    missile: self.shot.row.name.clone(),
                    world_xz: contact.world(),
                    cell: centre,
                    tick: contact.tick,
                    hit,
                });
                return false;
            }
        }
        true
    }

    /// Applies the contact and returns whether the registry hit named this missile
    /// (that hit event carries the projectile's one impact cue).
    fn apply(&mut self, enemies: &mut UnitRegistry, id: u64) -> bool {
        if let Some(DonorShot::ShamanFire { fire256, crit }) = &self.shot.donor {
            let mut roll = units::roll_damage256(&mut self.seed, *fire256);
            if crate::map_player_hit::roll_crit(&mut self.seed, *crit) { roll *= 2; }
            let before = enemies.unit(id).map(|u| u.hp256);
            let carried = carries_cue(enemies.damage_element_table(id, &self.shot.skill, Some(&self.shot.row.name), 2, [roll; 2]));
            println!(
                "906 companion projectile {} hit hostile={id} fire256={roll} hp256={before:?}->{:?} impact cue {}",
                self.shot.row.name,
                enemies.unit(id).map(|u| u.hp256),
                if carried { "on the registry hit" } else { "at the contact end" }
            );
            return carried;
        }
        if let Some(DonorShot::Spike(spike)) = &self.shot.donor {
            let Some((armor, level)) = enemies.unit(id).and_then(|u| spike.tables.target_defense(enemies, u)) else {
                return false;
            };
            // A monster's A2 to-hit supplies both its attack rating and the missile attack bonus.
            let chance = crate::map_player_hit::chance_to_hit(
                spike.attack_rating + spike.attack_rating, 0, armor, spike.owner_level, level
            );
            if !self.shot.row.to_hit || crate::map_player_hit::roll_to_hit(&mut self.seed, chance) {
                let roll = units::roll_damage256(&mut self.seed, spike.damage256);
                return carries_cue(enemies.damage_physical_table(id, &self.shot.skill, Some(&self.shot.row.name), [roll; 2]));
            }
            return false;
        }
        let Some(t) = enemies.damage_tables() else {
            return false;
        };
        let Some(m) = t.missile(&self.shot.row.name) else {
            return false;
        };
        let rank = self.shot.rank;
        let (kind, range, frames) = if !m.skill.is_empty() {
            let Some(skill) = t.skill(&m.skill) else {
                return false;
            };
            (
                &skill.etype,
                skill.elem_range256(rank),
                units::elem_length(rank, skill.e_len, skill.e_lev_len),
            )
        } else {
            (
                &m.etype,
                m.elem_range256(rank),
                units::elem_length(rank, m.e_len, m.e_lev_len),
            )
        };
        let Some(elem) = units::elem_index(kind) else {
            return false;
        };
        if range[1] <= 0 {
            return false;
        }
        let before = enemies.unit(id).map(|u| u.hp256);
        let result = if elem == 5 {
            enemies.damage_poison_range(
                id,
                &self.shot.skill,
                &self.shot.row.name,
                range,
                frames,
            )
        } else {
            enemies.damage_element_table(
                id,
                &self.shot.skill,
                Some(&self.shot.row.name),
                elem,
                range,
            )
        };
        println!(
            "906 companion projectile {} hit hostile={id} hp256={before:?}->{:?}",
            self.shot.row.name,
            enemies.unit(id).map(|u| u.hp256)
        );
        carries_cue(result)
    }
}

/// A table packet that reached the victim pushes a Hit or Died event naming the missile;
/// the audio places that missile's HitSound at the victim for that event.
fn carries_cue(result: units::UnitHitResult) -> bool {
    matches!(result, units::UnitHitResult::Hit { .. } | units::UnitHitResult::Killed)
}
impl Drop for Flight {
    fn drop(&mut self) {
        self.shared.set_end(self.age);
    }
}
