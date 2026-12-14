//! Rabies carrier timer and the installed plague's contagion projectiles.
use super::{sweep_on, Read};
use crate::map_particles::{cast::MISSILES_TXT, hitend::CASTER};
use crate::map_units::{self, D2Seed, UnitHitResult, UnitId, UnitRegistry};
use d2r_game::missile_collision::{cell_of, world_to_q16, MissileRow, MissileTracer, TickOutcome, UnknownPolicy};
use d2r_game::missile_unit_hit::{HitRolls, MissileUnitState, TargetUnit, UnitContact};
use d2r_game::{skills::Tsv, walkability::CollisionGrid};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

const SKILL: &str = "Rabies";
const PLAGUE: &str = "rabiesplague";
const CHILD: &str = "rabiescontagion";
const MIN_TRANSFER_TICKS: u64 = 10;
static ACTIVE: Mutex<Option<Runtime>> = Mutex::new(None);

pub(super) struct Source {
    period: u64,
    radius: i32,
    missile: MissileRow,
}

impl Source {
    pub(super) fn load(read: Read) -> Result<Arc<Self>, String> {
        let table = Tsv::parse(&read(MISSILES_TXT)?);
        let plague = MissileRow::find(&table, PLAGUE).ok_or("Rabies carrier missile missing")?;
        let child = MissileRow::find(&table, CHILD).ok_or("Rabies contagion missile missing")?;
        let cells = table.rows.iter().find(|r| table.get(r, "Missile") == PLAGUE)
            .ok_or("Rabies carrier row missing")?;
        let number = |field| table.get(cells, field).trim().parse::<i32>().ok();
        let period = number("Param1").filter(|&n| n > 0).ok_or("Rabies carrier period invalid")? as u64;
        let radius = number("Param2").filter(|n| (1..100).contains(n)).ok_or("Rabies child aim radius invalid")?;
        if plague.id != 515 || plague.srv_do_func != 30 || table.get(cells, "SubMissile1") != CHILD
            || plague.vel != 0 || plague.srv_hit_func != 0 || plague.srv_dmg_func != 0
            || child.id != 516 || child.srv_do_func != 1 || child.srv_hit_func != 53 || child.srv_dmg_func != 11
            || child.skill != SKILL || child.src_damage != 0 || child.vel <= 0 || child.accel != 0
            || child.range <= child.activate || child.collide_type != 3 || child.size != 1
            || !child.last_collide || child.to_hit || child.next_hit || child.collide_kill || child.collide_friend || child.pierce
        {
            return Err("Rabies carrier or contagion callback differs from the supported source".into());
        }
        Ok(Arc::new(Self { period, radius, missile: child }))
    }
}

#[derive(Clone)]
struct Chain {
    source: Arc<Source>,
    grid: Arc<CollisionGrid>,
    deadline: u64,
    duration: u64,
}

struct Carrier {
    chain: Chain,
    attached: u64,
    overlay_started: bool,
}

struct Child {
    serial: u64,
    parent: UnitId,
    chain: Chain,
    tracer: MissileTracer,
    contact: MissileUnitState,
}

struct Runtime {
    carriers: BTreeMap<UnitId, Carrier>,
    children: Vec<Child>,
    // The original draws from the player. The viewer reserves an independent deterministic stream.
    rng: D2Seed,
    serial: u64,
    frame: u64,
}

impl Runtime {
    fn new(frame: u64) -> Self {
        Self {
            carriers: BTreeMap::new(), children: Vec::new(), rng: D2Seed::for_unit(0, 238),
            serial: 0, frame,
        }
    }

    fn attach(&mut self, unit: UnitId, chain: Chain, frame: u64, parent: Option<UnitId>) -> bool {
        if self.carriers.get(&unit).is_some_and(|carrier| carrier.chain.deadline > frame) {
            return false;
        }
        if sweep_on() {
            println!("906 classes rabies carrier {}", serde_json::json!({
                "unit": unit, "parent": parent, "frame": frame, "deadline": chain.deadline,
            }));
        }
        self.carriers.insert(unit, Carrier { chain, attached: frame, overlay_started: false });
        true
    }

    fn tick(&mut self, registry: &mut UnitRegistry) {
        let now = registry.frame;
        if now < self.frame {
            *self = Self::new(now);
            return;
        }
        for frame in self.frame + 1..=now {
            self.step(registry, frame);
        }
        self.frame = now;
    }

    fn step(&mut self, registry: &mut UnitRegistry, frame: u64) {
        let mut flying = std::mem::take(&mut self.children);
        for mut child in flying.drain(..) {
            if child.step(self, registry, frame) {
                self.children.push(child);
            }
        }
        self.carriers.retain(|id, carrier| {
            let reason = if frame >= carrier.chain.deadline {
                "expired"
            } else if !registry.unit(*id).is_some_and(|unit| unit.live()) {
                "carrier lost"
            } else {
                return true;
            };
            if sweep_on() {
                println!("906 classes rabies carrier end {}", serde_json::json!({
                    "unit": id, "frame": frame, "deadline": carrier.chain.deadline, "reason": reason,
                }));
            }
            false
        });
        for (&parent, carrier) in &self.carriers {
            // SrvDo30 checks the current missile count before its collision step decrements it.
            if frame <= carrier.attached || (carrier.chain.deadline - frame + 1) % carrier.chain.source.period != 0 {
                continue;
            }
            let Some(unit) = registry.unit(parent) else { continue };
            let chain = carrier.chain.clone();
            let radius = chain.source.radius;
            let mut aim = std::array::from_fn::<_, 2, _>(|_| self.rng.roll_limited(2 * radius + 1) as i32 - radius);
            if aim == [0, 0] {
                aim = [1, 1];
            }
            let norm = f64::from(aim[0]).hypot(f64::from(aim[1]));
            let dir = aim.map(|axis| (4096.0 * f64::from(axis) / norm).trunc() as i64);
            let row = &chain.source.missile;
            let origin = world_to_q16(unit.pos[0], unit.pos[2]);
            let tracer = MissileTracer::new(row, origin, dir, None, UnknownPolicy::Block);
            let contact = MissileUnitState::new(row, Some(CASTER));
            self.serial += 1;
            if sweep_on() {
                println!("906 classes rabies child {}", serde_json::json!({
                    "serial": self.serial, "parent": parent, "frame": frame,
                    "deadline": chain.deadline, "offset": aim, "origin_cell": cell_of(origin),
                }));
            }
            self.children.push(Child { serial: self.serial, parent, chain, tracer, contact });
        }
    }
}

fn valid_remaining(deadline: u64, frame: u64, duration: u64) -> bool {
    (MIN_TRANSFER_TICKS..=duration).contains(&deadline.saturating_sub(frame))
}

struct ContagionHit {
    allowed: bool,
}

impl HitRolls for ContagionHit {
    fn to_hit(&mut self, _to_hit_stat: i32, _unit: &TargetUnit) -> bool {
        true
    }

    fn srv_hit(&mut self, func: u16, unit: Option<&TargetUnit>, _frames_left: i32) -> Option<u32> {
        // SrvHit53 returns damage (2), or removal (1) once the inherited timer is too short.
        (func == 53).then_some(if self.allowed && unit.is_some() { 2 } else { 1 })
    }
}

impl Child {
    fn step(&mut self, runtime: &mut Runtime, registry: &mut UnitRegistry, trace_frame: u64) -> bool {
        let now = registry.frame;
        let allowed = valid_remaining(self.chain.deadline, now, self.chain.duration);
        let mut targets: Vec<_> = registry.units().iter()
            .filter(|unit| unit.targetable())
            .filter_map(|unit| Some(TargetUnit::monster(
                u32::try_from(unit.id).ok()?,
                cell_of(world_to_q16(unit.pos[0], unit.pos[2])),
                unit.size[0].min(3) as u8,
            )))
            .collect();
        let row = &self.chain.source.missile;
        let last_collide = self.contact.last_collide.map(|unit| unit.id);
        let mut contact = UnitContact::new(row, &mut targets, Some(CASTER), ContagionHit { allowed });
        contact.state = self.contact.clone();
        contact.frame0 = trace_frame.saturating_sub(u64::from(self.tracer.tick) + 1);
        contact.frames_left = self.tracer.frame - 1;
        let outcome = self.tracer.tick(&self.chain.grid, Some(&mut |query| contact.probe(query)));
        self.contact = contact.state;
        if let Some(hit) = contact.outcomes.into_iter().find(|hit| hit.guard.is_none()) {
            let id = UnitId::from(hit.unit.id);
            let before = registry.unit(id).map(|unit| unit.hp256);
            let mut attached = false;
            let mut inherited = None;
            let mut accepted = false;
            if hit.damage {
                attached = runtime.attach(id, self.chain.clone(), now, Some(self.parent));
                accepted = registry.damage_poison_missile(id, row, self.chain.deadline) != UnitHitResult::NoUnit;
                inherited = registry.poisoned_until(id);
            }
            if sweep_on() {
                println!("906 classes rabies child contact {}", serde_json::json!({
                    "serial": self.serial, "parent": self.parent, "unit": id, "frame": now, "trace_frame": trace_frame,
                    "deadline": self.chain.deadline, "remaining": self.chain.deadline.saturating_sub(now),
                    "last_collide_before": last_collide,
                    "attached": attached, "accepted": accepted, "until": inherited,
                    "before256": before, "after256": registry.unit(id).map(|unit| unit.hp256),
                }));
            }
            return !hit.removed;
        }
        !matches!(outcome, TickOutcome::Ended(_))
    }
}

pub(super) fn start(
    registry: &UnitRegistry, unit: UnitId, duration: i32,
    source: Arc<Source>, grid: Arc<CollisionGrid>,
) {
    let Ok(mut active) = ACTIVE.lock() else { return };
    let now = registry.frame;
    let duration = duration as u64;
    let runtime = active.get_or_insert_with(|| Runtime::new(now));
    runtime.attach(unit, Chain { source, grid, duration, deadline: now + duration }, now, None);
}

pub(super) fn tick() {
    // Lock order matches start, which is called with the registry already borrowed.
    map_units::with_units(|registry| {
        if let Ok(mut active) = ACTIVE.lock() {
            if let Some(runtime) = active.as_mut() {
                runtime.tick(registry);
            }
        }
    });
}

pub(super) fn clear() {
    if let Ok(mut active) = ACTIVE.lock() {
        *active = None;
    }
}

pub(super) struct OverlayTarget {
    pub unit: UnitId,
    pub deadline: u64,
    pub remaining: u64,
    pub pos: [f32; 3],
    pub facing: f32,
    /// The carrier's monstats `Id` (overlay height).
    pub monstats: String,
}

/// Multiple cast tickers can coexist. Each carrier starts its overlay only once.
pub(super) fn claim_overlays() -> (Vec<OverlayTarget>, bool) {
    map_units::with_units(|registry| {
        let Ok(mut active) = ACTIVE.lock() else { return (Vec::new(), false) };
        let Some(runtime) = active.as_mut() else { return (Vec::new(), false) };
        let mut targets = Vec::new();
        for (&id, carrier) in &mut runtime.carriers {
            let deadline = carrier.chain.deadline;
            let remaining = deadline.saturating_sub(registry.frame);
            if carrier.overlay_started || remaining == 0 {
                continue;
            }
            let Some(unit) = registry.unit(id).filter(|u| u.live()) else { continue };
            carrier.overlay_started = true;
            targets.push(OverlayTarget { unit: id, deadline, remaining, pos: unit.pos, facing: unit.facing, monstats: unit.monstats.clone() });
        }
        (targets, !runtime.carriers.is_empty() || !runtime.children.is_empty())
    })
}

pub(super) fn overlay_left(id: UnitId, deadline: u64) -> Option<u64> {
    map_units::with_units(|registry| {
        let active = ACTIVE.lock().ok()?;
        let carrier = active.as_ref()?.carriers.get(&id)?;
        (carrier.chain.deadline == deadline && registry.unit(id).is_some_and(|u| u.live()))
            .then_some(deadline.saturating_sub(registry.frame))
            .filter(|&remaining| remaining > 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_units::{DamageTables, MissileDamageRow, SkillDamageRow, UnitKind};

    #[test]
    fn separate_children_hit_once_and_transfer_the_absolute_deadline() {
        let mut registry = UnitRegistry::new();
        let mut kind = UnitKind::blank("eligible", "");
        kind.hp_range = [100, 100];
        kind.size = [1, 1];
        let kind = registry.add_kind(kind);
        let target = registry.spawn(kind, [15., 0., 11.], 0.);
        registry.set_damage_tables(Some(DamageTables {
            level: 20,
            skills: vec![SkillDamageRow {
                skill: SKILL.into(), etype: "pois".into(), e_min: 100, e_max: 100, e_len: 290,
                ..Default::default()
            }],
            missiles: vec![MissileDamageRow {
                missile: CHILD.into(), skill: SKILL.into(), ..Default::default()
            }],
            ..Default::default()
        }), D2Seed::for_unit(0, 0));
        let grid = Arc::new(CollisionGrid {
            width: 24, height: 24, flags: vec![0; 24 * 24], known: vec![1; 24 * 24], sha256: String::new(),
        });
        let source = Arc::new(Source {
            period: 4, radius: 7,
            missile: MissileRow {
                name: CHILD.into(), id: 516, skill: SKILL.into(), srv_hit_func: 53, srv_dmg_func: 11,
                range: 20, activate: 2, collide_type: 3, size: 1, vel: 5, max_vel: 5, last_collide: true,
                ..Default::default()
            },
        });
        let chain = Chain { source, grid, deadline: 290, duration: 290 };
        let mut runtime = Runtime::new(0);
        let row = &chain.source.missile;
        let before = registry.unit(target).unwrap().hp256;
        for serial in 1..=2 {
            let mut child = Child {
                serial, parent: 99, chain: chain.clone(),
                tracer: MissileTracer::new(row, world_to_q16(11., 11.), [4096, 0], None, UnknownPolicy::Block),
                contact: MissileUnitState::new(row, Some(CASTER)),
            };
            loop {
                registry.frame += 1;
                let frame = registry.frame;
                if !child.step(&mut runtime, &mut registry, frame) {
                    break;
                }
            }
            assert_eq!(registry.unit(target).unwrap().hp256, before - serial as i32 * 100);
            assert_eq!(registry.poisoned_until(target), Some(290));
        }
        assert!(runtime.carriers[&target].attached < registry.frame);
        assert_eq!(runtime.carriers[&target].chain.deadline, 290);
        registry.frame = 281;
        assert_eq!(registry.damage_poison_missile(target, row, 290), UnitHitResult::NoUnit);
        assert_eq!(registry.unit(target).unwrap().hp256, before - 200);
        runtime.frame = 289;
        registry.frame = 290;
        runtime.tick(&mut registry);
        assert!(runtime.carriers.is_empty());
        assert!(!registry.is_poisoned(target));
    }
}
