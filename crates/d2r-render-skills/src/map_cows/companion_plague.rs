//! SrvDo130 creates cardinal charged paths. SrvDo26 drops stationary poison trails on these paths.
use super::*;
use crate::map_particles::castapi::chargedbolt as path;
use d2r_game::missile_collision::MissileRow;
use d2r_game::missile_unit_hit::{MissileUnitState, TargetUnit, find_target};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct Plague {
    count: usize,
    maker: MissileRow,
    trail: MissileRow,
    wither: MissileRow,
    period: u32,
    duration: u32,
    length: i32,
    poison: [i32; 2],
    pub cooldown: f32,
}
impl Plague {
    pub fn read(
        skills: &Tsv,
        missiles: &Tsv,
        level: i32,
        poison: [i32; 2],
        cooldown: i32,
    ) -> Option<Self> {
        let row = skills
            .rows
            .iter()
            .find(|r| skills.get(r, "skill") == "Vine Attack")?;
        let s = |key| skills.get(row, key);
        if s("srvdofunc") != "130" || s("calc1").trim_matches('"') != "min(ln12,24)" {
            return None;
        }
        let n = |key| s(key).parse::<i32>().ok();
        let raw = missiles
            .rows
            .iter()
            .find(|r| missiles.get(r, "Missile") == s("srvmissilea"))?;
        let field = |key| missiles.get(raw, key);
        let maker = MissileRow::from_tsv(missiles, raw);
        let raw_trail = missiles
            .rows
            .iter()
            .find(|r| missiles.get(r, "Missile") == field("SubMissile1"))?;
        let trail = MissileRow::from_tsv(missiles, raw_trail);
        let wither = MissileRow::find(missiles, trail.clt_hit_sub_missiles.first()?)?;
        let src = skills
            .rows
            .iter()
            .find(|r| skills.get(r, "skill") == trail.skill)?;
        if maker.srv_do_func != 26
            || trail.srv_hit_func != 50
            || trail.clt_hit_func != 54
            || !trail.last_collide
            || trail.skill != "Plague Poppy"
            || skills.get(src, "EType") != "pois"
            || missiles
                .get(raw_trail, "Range")
                .split_whitespace()
                .collect::<String>()
                != "100+(lvl*25)"
        {
            return None;
        }
        Some(Self {
            count: (n("Param1")? + (level - 1) * n("Param2")?).clamp(1, 24) as usize,
            maker,
            trail,
            wither,
            period: field("Param1").parse::<u32>().ok()?.max(1),
            duration: (100 + level * 25) as u32,
            length: skills.get(src, "ELen").parse().ok()?,
            poison,
            cooldown: cooldown as f32 / 25.,
        })
    }
}

struct Patch {
    cell: [i32; 2],
    age: u32,
    state: MissileUnitState,
    visible: Arc<crate::map_monster_missile::FlightShared>,
}
impl Drop for Patch {
    fn drop(&mut self) {
        self.visible.set_end(self.age as f32 / 25.)
    }
}
pub struct Trails {
    spec: Arc<Plague>,
    pet: u64,
    height: f32,
    frame: u32,
    time: f64,
    drops: Vec<(u32, [i32; 2])>,
    patches: Vec<Patch>,
}
impl Trails {
    pub fn start(spec: Arc<Plague>, pet: u64, target: [f32; 3]) -> Self {
        let origin = path::world_cell(target);
        let life = spec.maker.range.clamp(0, 77) as u32;
        let mut drops = Vec::new();
        for lane in 0..spec.count {
            let [dx, dy] = [[0, 1], [0, -1], [1, 0], [-1, 0]][lane % 4];
            let aim = [origin[0] + dx, origin[1] + dy];
            let seed = path::Seed {
                low: (aim[0] as u32).wrapping_add(lane as u32),
                high: path::PATH_HIGH_SEED,
            };
            let p = path::waypoints(origin, aim, seed, life);
            let positions = path::inner_positions(
                origin,
                &p.points,
                path::charged_bolt_velocity(spec.maker.vel),
                life as usize,
            );
            for frame in 1..=life {
                if (life - frame) % spec.period == 0 && frame < life {
                    let (pos, _) = positions[frame as usize];
                    drops.push((frame, pos.map(|q| (q >> 16) as i32)));
                }
            }
        }
        Self {
            spec,
            pet,
            height: target[1],
            frame: 0,
            time: 0.,
            drops,
            patches: vec![],
        }
    }
    pub fn tick(
        &mut self,
        dt: f32,
        enemies: &mut UnitRegistry,
        serial: &mut u64,
        floor: &dyn Fn(f32, f32) -> Option<f32>,
    ) -> bool {
        self.time += f64::from(dt);
        let now = (self.time * 25. + 0.00001) as u32;
        if self.frame >= now {
            return true;
        }
        let targets: Vec<_> = enemies
            .units()
            .iter()
            .filter(|u| enemies.companion_enemy(u))
            .filter_map(|u| {
                Some(TargetUnit::monster(
                    u32::try_from(u.id).ok()?,
                    path::world_cell(u.pos).map(i64::from),
                    u.size[0] as u8,
                ))
            })
            .collect();
        let location = |cell| {
            let mut p = path::cell_centre_world(cell, self.height);
            p[1] = floor(p[0], p[2]).unwrap_or(p[1]);
            p
        };
        while self.frame < now {
            self.frame += 1;
            for &(_, cell) in self.drops.iter().filter(|(t, _)| *t == self.frame) {
                let row = &self.spec.trail;
                let visible = vines::stationary(
                    row,
                    self.pet | FRIENDLY_BIT,
                    "plaguepoppy",
                    location(cell),
                    0.,
                    None,
                    self.spec.duration as f32 / 25.,
                    serial,
                );
                self.patches.push(Patch {
                    cell,
                    age: 0,
                    state: MissileUnitState::new(row, None),
                    visible,
                });
            }
            let row = &self.spec.trail;
            self.patches.retain_mut(|p| {
                p.age += 1;
                if p.age >= self.spec.duration {
                    vines::stationary(
                        &self.spec.wither,
                        self.pet | FRIENDLY_BIT,
                        "plaguepoppy",
                        location(p.cell),
                        0.,
                        None,
                        self.spec.wither.range as f32 / 25.,
                        serial,
                    );
                    return false;
                }
                if let Some(idx) = find_target(
                    row,
                    &p.state,
                    &targets,
                    p.cell.map(i64::from),
                    row.size,
                    enemies.frame,
                ) {
                    let u = &targets[idx];
                    p.state.last_collide = Some(u.unit_ref());
                    if p.age > row.srv_hit_par[0] as u32 {
                        enemies.with_companion_attacker(self.pet | FRIENDLY_BIT, |e| {
                            e.damage_poison_range(
                                u64::from(u.id),
                                &row.skill,
                                &row.name,
                                self.spec.poison,
                                self.spec.length,
                            )
                        });
                    }
                }
                true
            });
            if self.frame >= self.spec.maker.range as u32 && self.patches.is_empty() {
                return false;
            }
        }
        true
    }
}
