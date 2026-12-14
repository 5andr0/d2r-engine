//! The installed BasicShout server ring and each admitted skill's contact payload.
use super::{battle_cry, battle_cry_presentation, cast, int, poison_nova, ring_presentation, sweep_on, tsv_rows, war_cry_presentation, BTreeMap, Mutex, Read};
use super::transformed_melee::ManaCost;
use crate::map_particles::castapi::collision;
use crate::map_particles::diablo::{ring_dir, CLASSIC_HZ, RING_X};
use crate::map_particles::hitend::{units_on, UnitFlight};
use crate::map_player_hit::spend_player_mana;
use crate::map_units::{level_bonus, with_units, MonsterCurseKind, UnitId, UnitRegistry};
use d2r_game::missile_collision::{q16_to_world, MissileRow};
use std::sync::Arc;

pub(super) const WAR_CRY: u32 = 154;
pub(super) const SKILL: &str = "War Cry";
pub(super) const MISSILE: &str = "warcry";
pub(super) const MISSILE_ID: i32 = 235;

type Row = BTreeMap<String, String>;

static WAR_CRY_SOURCE: Mutex<Option<Arc<WarCry>>> = Mutex::new(None);
static SESSION: Mutex<Session> = Mutex::new(Session {
    pending: None,
    rings: Vec::new(),
    stuns: BTreeMap::new(),
    curses: BTreeMap::new(),
    poison: None,
});

struct WarCry {
    missile: Arc<MissileRow>,
    damage: [i32; 2],
    tiers: [[i32; 5]; 2],
    shift: u32,
    stun: [i32; 2],
    mana: ManaCost,
}

fn text<'a>(row: &'a Row, name: &str) -> &'a str {
    row.get(name).map_or("", |value| value.trim())
}

impl WarCry {
    fn read(read: Read, skill: &Row) -> Result<Self, String> {
        if text(skill, "skill") != SKILL || int(skill, "*Id") != Some(WAR_CRY as i32)
            || text(skill, "charclass") != "bar" || text(skill, "anim") != "SC"
            || int(skill, "srvdofunc") != Some(68) || text(skill, "srvmissilea") != MISSILE
            || ["srvmissile", "srvmissileb", "srvmissilec", "aurastate", "auratargetstate", "EType"]
                .into_iter().any(|column| !text(skill, column).is_empty())
            || int(skill, "SrcDam").unwrap_or(0) != 0 || text(skill, "calc4") != "ln12"
        {
            return Err("War Cry differs from the supported physical BasicShout source".into());
        }
        let bytes = read(cast::MISSILES_TXT)?;
        let table = d2r_game::skills::Tsv::parse(&bytes);
        let missile = MissileRow::find(&table, MISSILE).ok_or("War Cry missile missing")?;
        if missile.id != MISSILE_ID || missile.skill != SKILL || missile.srv_do_func != 1
            || missile.srv_hit_func != 0 || missile.srv_dmg_func != 7 || missile.src_damage != 0
            || missile.to_hit || missile.collide_type != 3 || missile.collide_friend
            || !missile.last_collide || !missile.next_hit || missile.next_delay <= 0
            || missile.vel <= 0 || missile.range <= 0
        {
            return Err("War Cry missile differs from the supported hostile physical stun contact".into());
        }
        let rows = tsv_rows(&bytes);
        let row = rows.iter().find(|row| text(row, "Missile") == MISSILE).ok_or("War Cry missile row missing")?;
        if !matches!(text(row, "VelLev"), "" | "0") {
            return Err("War Cry missile now requires level-dependent velocity".into());
        }
        let required = |column| int(skill, column).ok_or_else(|| format!("War Cry missing {column}"));
        let damage = [required("MinDam")?, required("MaxDam")?];
        let shift = u32::try_from(required("HitShift")?).ok().filter(|shift| *shift <= 8).ok_or("War Cry HitShift")?;
        let stun = [required("Param1")?, required("Param2")?];
        let tiers = ["MinLevDam", "MaxLevDam"].map(|prefix| {
            std::array::from_fn(|i| int(skill, &format!("{prefix}{}", i + 1)).unwrap_or(0))
        });
        let source = Self { missile: Arc::new(missile), damage, tiers, shift, stun, mana: ManaCost::parse(skill)? };
        source.hit(1).ok_or("War Cry damage range or stun invalid")?;
        Ok(source)
    }

    fn hit(&self, level: i32) -> Option<([i32; 2], i32)> {
        if level <= 0 {
            return None;
        }
        let amount = |i: usize| {
            self.damage[i].checked_add(level_bonus(level, self.tiers[i]))?.checked_mul(1 << self.shift)
        };
        let range = [amount(0)?, amount(1)?];
        let stun = if self.missile.d_param1 > 0 {
            self.missile.d_param1
        } else {
            self.stun[0].checked_add((level - 1).checked_mul(self.stun[1])?)?
        };
        (range[0] > 0 && range[0] <= range[1] && stun > 0).then_some((range, stun))
    }
}

pub(super) fn load(read: Read, skill: &Row) -> Result<(), String> {
    let result = WarCry::read(read, skill);
    let mut installed = WAR_CRY_SOURCE.lock().map_err(|_| "War Cry source lock poisoned")?;
    *installed = None;
    *installed = Some(Arc::new(result?));
    Ok(())
}

fn source() -> Option<Arc<WarCry>> {
    WAR_CRY_SOURCE.lock().ok()?.clone()
}

pub(super) fn hit(level: i32) -> Option<([i32; 2], i32)> {
    source()?.hit(level)
}

struct Session {
    pending: Option<(u32, u64)>,
    rings: Vec<Ring>,
    stuns: BTreeMap<UnitId, u64>,
    curses: BTreeMap<UnitId, u64>,
    poison: Option<poison_nova::Observations>,
}

struct Ring {
    skill: u32,
    level: i32,
    battle_cry: Option<Arc<battle_cry::Source>>,
    born: u64,
    origin: [f32; 3],
    step: u64,
    flights: Vec<UnitFlight>,
    rays: Vec<Arc<war_cry_presentation::Ray>>,
    moved: bool,
    delivered: usize,
}

impl Drop for Ring {
    fn drop(&mut self) {
        for ray in &self.rays {
            ray.stop();
        }
    }
}

fn clock_frame() -> u64 {
    (cast::clock(0.) * f64::from(CLASSIC_HZ) + 1e-6).floor().max(0.) as u64
}

fn name(skill: u32) -> &'static str {
    match skill {
        battle_cry::ID => battle_cry::SKILL,
        poison_nova::ID => poison_nova::SKILL,
        _ => SKILL,
    }
}

fn event(skill: u32) -> &'static str {
    match skill {
        battle_cry::ID => "battle cry",
        poison_nova::ID => poison_nova::EVENT,
        _ => "war cry",
    }
}

pub(super) fn begin(skill: u32, clip: &str, clip_s: f32) {
    let ready = match skill {
        battle_cry::ID => battle_cry::source().is_some(),
        poison_nova::ID => poison_nova::source().is_some(),
        _ => source().is_some(),
    };
    if !ready {
        return;
    }
    let hd = super::timelines(skill).and_then(|table| {
        let point = cast::clip_release(&table, clip).ok()?;
        let evidence = format!("{clip} AnimationReleasePoint");
        Some((point, evidence))
    });
    let Some((release, evidence)) = hd.or_else(|| super::ring_action(skill, clip, clip_s))
        .filter(|(point, _)| point.time.is_finite() && (0.0..=clip_s).contains(&point.time))
    else {
        println!("906 classes {} gameplay WITHHELD (no installed cast action for {clip})", name(skill));
        return;
    };
    let due = clock_frame() + (release.time * CLASSIC_HZ - 1e-5).ceil().max(0.) as u64;
    if let Ok(mut session) = SESSION.lock() {
        session.pending = Some((skill, due));
        if sweep_on() {
            println!("906 classes {} action {}", event(skill), serde_json::json!({
                "due": due, "clip": clip, "seconds": release.time, "source": evidence,
            }));
        }
    }
}

fn launch(skill: u32, caster: [f32; 3], born: u64) -> Result<Ring, &'static str> {
    let (level, registry_tick, poison_payload) = with_units(|registry| {
        let tables = registry.damage_tables();
        let poison_payload = if skill == poison_nova::ID { tables.and_then(poison_nova::payload) } else { None };
        (tables.map(|table| table.level), registry.frame, poison_payload)
    });
    let level = level.filter(|&level| level > 0).ok_or("skill level unavailable")?;
    let battle_cry = if skill == battle_cry::ID {
        Some(battle_cry::source().ok_or("source unavailable")?)
    } else {
        None
    };
    let nova = if skill == poison_nova::ID {
        poison_payload.ok_or("installed poison table route unavailable")?;
        Some(poison_nova::source().ok_or("source unavailable")?)
    } else {
        None
    };
    let (missile, cost) = if let Some(source) = &nova {
        (source.missile.clone(), source.mana.cost256(level))
    } else if let Some(source) = &battle_cry {
        source.state(level, registry_tick).ok_or("curse formulas unavailable at skill level")?;
        (source.missile.clone(), source.mana.cost256(level))
    } else {
        let source = source().ok_or("source unavailable")?;
        source.hit(level).ok_or("damage unavailable at skill level")?;
        (source.missile.clone(), source.mana.cost256(level))
    };
    let grid = collision().filter(|_| units_on(skill)).ok_or("collision or unit tests disabled")?;
    let (before, after, spent) = spend_player_mana(cost).ok_or("active player mana unavailable")?;
    if !spent {
        if skill != WAR_CRY && sweep_on() {
            println!("906 classes {} mana refused {}", event(skill), serde_json::json!({
                "cast_tick": born, "before256": before.current256, "after256": after.current256, "cost256": cost,
            }));
        }
        return Err("insufficient mana");
    }
    let dirs: Vec<_> = (0..RING_X.len()).map(ring_dir).collect();
    let flights = dirs.iter().map(|&dir| {
        UnitFlight::straight(missile.clone(), grid.clone(), caster, dir, name(skill), skill)
    }).collect();
    if sweep_on() {
        println!("906 classes {} release {}", event(skill), serde_json::json!({
            "cast_tick": born, "registry_tick": registry_tick, "origin": caster,
            "missile": missile.id, "level": level, "count": RING_X.len(),
            "mana_before256": before.current256, "mana_after256": after.current256, "mana_cost256": cost,
        }));
        if let Some((range, ticks)) = poison_payload {
            println!("906 classes poison nova payload {}", serde_json::json!({
                "cast_tick": born, "range256": range, "ticks": ticks,
            }));
        }
    }
    let rays = if let Some(source) = &nova {
        poison_nova::release(source, born, caster, &dirs)
    } else if skill == battle_cry::ID {
        battle_cry_presentation::release(born, caster, &dirs, missile.range)
    } else {
        war_cry_presentation::release(born, caster, &dirs, missile.range)
    };
    Ok(Ring { skill, level, battle_cry, born, origin: caster, step: 0, flights, rays, moved: false, delivered: 0 })
}

fn battle_contact(registry: &mut UnitRegistry, source: &battle_cry::Source, id: u32, level: i32, curses: &mut BTreeMap<UnitId, u64>) -> bool {
    let Some(unit) = registry.units().iter().find(|unit| unit.id as u32 == id && source.can_affect(unit)) else {
        return false;
    };
    let (id, hp, at, facing) = (unit.id, unit.hp256, unit.pos, unit.facing);
    let armor = super::transformed_melee::base_defense(&unit.monstats);
    let Some(payload) = source.state(level, registry.frame) else { return false };
    let Some(fresh) = registry.apply_monster_curse(id, payload) else { return false };
    if fresh {
        battle_cry_presentation::state(id, at, facing, payload);
    }
    if sweep_on() {
        curses.insert(id, payload.expire);
        println!("906 classes battle cry hit {}", serde_json::json!({
            "unit": id, "registry_tick": registry.frame, "expire": payload.expire, "rank": level, "fresh": fresh,
            "armor_pct": payload.armor_pct, "base_armor": armor,
            "effective_armor": armor.map(|base| registry.battle_cry_defense(id, base)),
            "damage_pct": registry.battle_cry(id).map_or(0, |state| state.damage_pct),
            "before256": hp, "after256": registry.unit(id).map(|unit| unit.hp256),
        }));
    }
    true
}

pub(super) fn cancel_pending() {
    if let Ok(mut session) = SESSION.lock() {
        session.pending = None;
    }
}

pub(super) fn tick(caster: Option<[f32; 3]>) {
    let Ok(mut session) = SESSION.lock() else { return };
    let Some(caster) = caster else {
        session.pending = None;
        session.rings.clear();
        return;
    };
    if session.pending.is_none() && session.rings.is_empty() && session.stuns.is_empty() && session.curses.is_empty() && session.poison.is_none() {
        return;
    }
    let frame = clock_frame();
    if let Some((skill, _)) = session.pending.filter(|&(_, due)| frame >= due) {
        session.pending = None;
        match launch(skill, caster, frame) {
            Ok(ring) => session.rings.push(ring),
            Err(reason) => println!("906 classes {} gameplay WITHHELD ({reason})", name(skill)),
        }
    }
    with_units(|registry| {
        let Session { rings, stuns, curses, poison, .. } = &mut *session;
        rings.retain_mut(|ring| {
            let due = frame.saturating_sub(ring.born);
            // Step every ray at each game tick so shared NextDelay sees contacts in order.
            while ring.step < due && ring.flights.iter().any(|flight| !flight.done) {
                ring.step += 1;
                let age = ring.step as f32 / CLASSIC_HZ;
                for (index, flight) in ring.flights.iter_mut().enumerate().filter(|(_, flight)| !flight.done) {
                    for strike in flight.advance(age, ring.born, registry, &|_| ring.origin) {
                        if let Some(source) = &ring.battle_cry {
                            if !strike.removed && !strike.damaged && !strike.area
                                && battle_contact(registry, source, strike.unit, ring.level, curses)
                            {
                                ring.delivered += 1;
                            }
                        } else if strike.dealt {
                            ring.delivered += 1;
                            if !sweep_on() {
                                continue;
                            }
                            if ring.skill == poison_nova::ID {
                                poison.get_or_insert_with(Default::default).contact(registry, strike.unit, ring.born, index);
                                continue;
                            }
                            let unit = u64::from(strike.unit);
                            if let Some(end) = registry.stunned_until(unit) {
                                stuns.insert(unit, end);
                            }
                        }
                    }
                    if let (Some(ray), Some(position)) = (ring.rays.get(index), flight.tracer_position()) {
                        ray.update(position, flight.done);
                        if sweep_on() && !ring.moved && !flight.done {
                            let [x, z] = q16_to_world(position);
                            if (x - ring.origin[0]).hypot(z - ring.origin[2]) > 0.01 {
                                ring.moved = true;
                                println!("906 classes {} travel position {}", event(ring.skill), serde_json::json!({
                                    "cast_tick": ring.born, "ray": index, "step": ring.step,
                                    "anchor": ring.origin, "position": [x, ring.origin[1], z],
                                }));
                            }
                        }
                    }
                }
            }
            let active = ring.flights.iter().any(|flight| !flight.done);
            if !active && sweep_on() {
                println!("906 classes {} end {}", event(ring.skill), serde_json::json!({
                    "cast_tick": ring.born, "contact_count": ring.delivered,
                }));
            }
            active
        });
        stuns.retain(|&unit, end| {
            if registry.frame < *end {
                return registry.unit(unit).is_some_and(|unit| unit.live());
            }
            if registry.stunned_until(unit).is_some() {
                return true;
            }
            println!("906 classes war cry stun end {}", serde_json::json!({
                "unit": unit, "due": end, "registry_tick": registry.frame,
                "alive": registry.unit(unit).is_some_and(|unit| unit.live()),
            }));
            false
        });
        curses.retain(|&id, &mut due| {
            if registry.battle_cry(id).is_some() {
                return true;
            }
            let unit = registry.unit(id);
            let armor = unit.and_then(|unit| super::transformed_melee::base_defense(&unit.monstats));
            println!("906 classes battle cry state end {}", serde_json::json!({
                "unit": id, "registry_tick": registry.frame, "due": due,
                "alive": unit.is_some_and(|unit| unit.live()), "base_armor": armor,
                "effective_armor": armor.map(|base| registry.battle_cry_defense(id, base)),
                "damage_pct": registry.battle_cry(id).map_or(0, |state| state.damage_pct),
            }));
            false
        });
        if let Some(observations) = poison.as_mut() {
            observations.update(registry);
            if observations.is_empty() {
                *poison = None;
            }
        }
    });
}

pub(super) fn clear() {
    if let Ok(mut session) = SESSION.lock() {
        session.pending = None;
        session.rings.clear();
        session.stuns.clear();
        session.curses.clear();
        session.poison = None;
    }
    war_cry_presentation::clear();
    drop(ring_presentation::take());
    drop(ring_presentation::take_state_sounds());
    let count = with_units(|registry| registry.clear_monster_curse(MonsterCurseKind::BattleCry));
    if count > 0 && sweep_on() {
        println!("906 classes battle cry swap clear {}", serde_json::json!({ "states": count }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfx::json_of;

    #[test]
    fn installed_war_cry_has_physical_stun_and_source_mana() {
        let game = d2r_assets::gamefiles::require();
        let read = |path: &str| game.read(path).map_err(|error| error.to_string());
        let skills = tsv_rows(&read(cast::SKILLS_TXT).unwrap());
        let row = skills.iter().find(|row| text(row, "skill") == SKILL).unwrap();
        let source = WarCry::read(&read, row).unwrap();
        assert_eq!(source.hit(1), Some(([30 << 8, 40 << 8], 25)));
        assert_eq!(source.hit(20), Some(([198 << 8, 208 << 8], 120)));
        assert_eq!(source.mana.cost256(20), 97 << 6);
        assert_eq!((source.missile.vel, source.missile.accel, source.missile.range), (12, -600, 16));
        assert_eq!(source.missile.next_delay, 6);
        assert_eq!(RING_X.len(), 64);
        let map = json_of(&read, cast::MISSILES_JSON).unwrap();
        assert_eq!(map[MISSILE], "warcry_shockwave");
    }
}
