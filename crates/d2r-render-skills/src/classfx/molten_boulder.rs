//! Installed Molten Boulder emerge, roll and fire-path ownership.
use super::{Read, cast, int, json_of, tsv_rows, transformed_melee::ManaCost};
use crate::map_particles::cast::{Creation, MissilePlan};
use crate::map_particles::castapi::{
    CastInput, CastSkill, CastTicker, LifeEvent, EffectMotion, TickCtx,
    TickOut, EffectUnit, diabclip::clip_plan, firewall, push_life, unit_sub,
};
use crate::map_particles::diablo::{CLASSIC_HZ, heading_quat};
use crate::map_particles::hitend::{CASTER, units_on};
use crate::map_units::{D2Seed, UnitRegistry, level_bonus, with_units};
use d2r_game::missile_collision::{
    End, MissileRow, MissileTracer, TickOutcome, UnknownPolicy, aim_to_cell_q12, cell_of,
    q16_to_world, world_to_q16,
};
use d2r_game::missile_unit_hit::{
    HitRolls, MissileUnitState, TargetUnit, UnitContact, area_damage_targets, srv_hit_area_radius,
};
use d2r_game::skills::Tsv;
use d2r_game::walkability::CollisionGrid;
use std::{collections::BTreeMap, sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}}};

pub(super) const ID: u32 = 229;
const NAME: &str = "Molten Boulder";
pub(super) const EMERGE: &str = "moltenboulderemerge";
const ROLL: &str = "moltenboulder";
const FIRE: &str = "moltenboulderfirepath";
const EXPLOSION: &str = "moltenboulderexplode";
pub(crate) const FRAGMENT: &str = "moltenboulder-flyingrocks";
const FIRE_PROGRAM: &str = "data/hd/vfx/particles/missiles/ground_fire_big/vfx_ground_fire_firewall.particles";
const FRAGMENT_PROGRAM: &str = "data/hd/vfx/particles/missiles/expansion_molten_fragment_d/vfx_expansion_molten_fragment_d.particles";
// The original Hit47 child positions, in the callback's iteration order.
const END_FIRE_OFFSETS: [[i64; 2]; 18] = [
    [2, -2], [-2, -2], [0, 2], [0, 5], [-3, 3], [0, 3], [3, 3], [-1, 2], [1, 1],
    [-1, -1], [2, -1], [-4, -2], [-3, -2], [-1, -3], [0, -4], [1, -3], [3, -3], [4, -2],
];

pub(super) static SKILL: Boulder = Boulder;
static SOURCE: Mutex<Option<Arc<Source>>> = Mutex::new(None);
static FRAGMENT_SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct Source {
    emerge: MissileRow,
    roll: MissileRow,
    fire: MissilePlan,
    fragments: Option<Fragments>,
    mana: ManaCost,
    base: [i32; 2],
    increments: [[i32; 5]; 2],
    shift: u32,
    area: i32,
    large: Vec<String>,
    root_yw: [f32; 2],
    explosion_frames: i32,
}

struct Fragments {
    path: MissileRow,
    plan: MissilePlan,
    attempts: i32,
    root_yw: [f32; 2],
}

impl Fragments {
    fn load(
        read: Read,
        map: &serde_json::Value,
        raw: &BTreeMap<String, String>,
        mut path: MissileRow,
        roll: &MissileRow,
    ) -> Result<Self, String> {
        let [attempts, velocity, _] = roll.clt_hit_par;
        if roll.clt_hit_sub_missiles.as_slice() != [EXPLOSION, FRAGMENT, FIRE]
            || (attempts, velocity) != (10, 15)
            || (path.id, path.clt_do_func, path.clt_hit_func) != (456, 1, 0)
            || (path.srv_do_func, path.srv_hit_func, path.srv_dmg_func) != (0, 0, 0)
            || (path.vel, path.accel, path.range, path.activate) != (0, 0, 16, 0)
            || (path.collide_type, path.size, path.client_col, path.always_explode) != (8, 1, true, true)
            || path.travel_sound != "impact_fire_1" || int(raw, "InitSteps") != Some(0)
        {
            return Err("unsupported Molten Boulder client fragment route".into());
        }
        // Hit52 supplies the lob speed in the child creator packet (0x524). The row's
        // table velocity is blank. Flag 0x400 replaces the table lifetime per child.
        path.vel = velocity;
        let mut plan = cast::missile_unit_plan(read, map, raw, ID, NAME, Creation::Single, velocity)?;
        if plan.entity != "expansion_molten_fragment_d" || plan.program != FRAGMENT_PROGRAM
            || plan.offset != [0.; 3] || plan.track_transition.is_some()
        {
            return Err("unexpected Molten Boulder fragment entity or program".into());
        }
        let definition = json_of(read, &format!("data/hd/missiles/{}.json", plan.entity))?;
        let root_yw = inherited_yaw(&definition, &plan.program)?;
        // Size the pack for the farthest admissible aim. Live instances use their own
        // distance-derived lifetime and can stop earlier on a collision.
        plan.range_frames = fragment_duration(i64::from(3 * attempts), &path) as f32;
        Ok(Self { path, plan, attempts, root_yw })
    }

    fn units(&self, cast: &CastInput, grid: Option<&CollisionGrid>, cell: [i64; 2], seed: &mut D2Seed) -> Vec<EffectUnit> {
        let origin = cell.map(|axis| (axis << 16) + 0x8000);
        let [x, z] = q16_to_world(origin);
        fragment_aims(self.attempts, cell, seed).map(|(aim, distance)| {
            let duration = fragment_duration(distance, &self.path);
            let direction = aim_to_cell_q12(origin, aim);
            let mut tracer = MissileTracer::new(&self.path, origin, direction, Some(duration), UnknownPolicy::Block);
            let motion = RollMotion::new(origin, &tracer, self.root_yw);
            loop {
                let stopped = matches!(super::amazon::tick_guided(&mut tracer, grid, None), TickOutcome::Ended(_));
                motion.record(tracer.pos, stopped);
                if stopped {
                    break;
                }
            }
            let mut unit = EffectUnit::missile(&self.plan, cast, [x, cast.origin[1], z], motion.direction, 0.);
            unit.delay_s = 0.;
            unit.life_s = tracer.tick as f32 / CLASSIC_HZ;
            unit.missile_frames = Some((duration as f32, CLASSIC_HZ));
            unit.motion = Arc::new(motion);
            unit.running_for_life = true;
            unit
        }).collect()
    }
}

fn fragment_duration(distance: i64, path: &MissileRow) -> i32 {
    ((distance << 16) / (16 * path.stored_vel())) as i32
}

fn fragment_aims(attempts: i32, cell: [i64; 2], seed: &mut D2Seed) -> impl Iterator<Item = ([i64; 2], i64)> + '_ {
    (0..attempts).filter_map(move |_| {
        let delta: [i64; 2] = std::array::from_fn(|_| {
            i64::from(seed.roll_limited(4 * attempts + 1)) - i64::from(2 * attempts)
        });
        let [x, z] = delta.map(i64::abs);
        let distance = x.max(z) + x.min(z) / 2;
        (distance > 3).then(|| (std::array::from_fn(|axis| cell[axis] + delta[axis]), distance))
    })
}

#[cfg(test)]
#[test]
fn molten_boulder_fragments_use_ten_attempts_without_replacing_a_short_aim() {
    let mut seed = D2Seed { lo: 7, hi: 0 };
    let aims: Vec<_> = fragment_aims(10, [20, 20], &mut seed).collect();
    assert_eq!(aims, [
        ([30, 7], 18), ([30, 40], 25), ([24, 12], 10), ([15, 25], 7),
        ([9, 12], 15), ([11, 29], 13), ([25, 15], 7), ([0, 7], 26), ([11, 29], 13),
    ]);
    assert_eq!(seed, D2Seed { lo: 0x42aa_defd, hi: 0x3075_00c9 });
}

fn source() -> Option<Arc<Source>> {
    SOURCE.lock().ok()?.clone()
}

pub(super) fn release_cost256() -> Result<i32, &'static str> {
    let source = source().ok_or("Molten Boulder source unavailable")?;
    let rank = with_units(|units| units.damage_tables().map(|tables| tables.level))
        .filter(|&rank| rank > 0).ok_or("Molten Boulder rank unavailable")?;
    Ok(source.mana.cost256(rank))
}

fn field<'a>(row: &'a BTreeMap<String, String>, key: &str) -> &'a str {
    row.get(key).map_or("", |value| value.trim().trim_matches('"'))
}

pub(super) fn load(
    read: Read,
    skill: &BTreeMap<String, String>,
    install: bool,
) -> Result<MissilePlan, String> {
    let build = || {
        let expected = [
            ("skill", NAME), ("charclass", "dru"), ("anim", "SC"),
            ("srvmissile", EMERGE), ("cltmissile", EMERGE), ("EType", "fire"), ("aurarangecalc", "par1"),
        ];
        if int(skill, "*Id") != Some(ID as i32)
            || expected.into_iter().any(|(key, value)| field(skill, key) != value)
            || ["srvdofunc", "cltdofunc", "SrcDam"].into_iter().any(|key| !matches!(field(skill, key), "" | "0"))
        {
            return Err("Molten Boulder has a different installed launch route".into());
        }
        let bytes = read(cast::MISSILES_TXT)?;
        let rows = tsv_rows(&bytes);
        let raw = |name| rows.iter().find(|row| field(row, "Missile") == name)
            .ok_or_else(|| format!("missing missile row {name}"));
        let table = Tsv::parse(&bytes);
        let missile = |name| MissileRow::find(&table, name)
            .ok_or_else(|| format!("missing missile trace {name}"));
        let (emerge, roll, fire) = (missile(EMERGE)?, missile(ROLL)?, missile(FIRE)?);
        let (emerge_row, roll_row, fire_row) = (raw(EMERGE)?, raw(ROLL)?, raw(FIRE)?);
        if (emerge.id, emerge.srv_do_func, emerge.srv_hit_func, emerge.clt_hit_func) != (453, 1, 48, 53)
            || (roll.id, roll.srv_do_func, roll.srv_hit_func, roll.srv_dmg_func, roll.clt_do_func, roll.clt_hit_func) != (452, 6, 47, 14, 47, 52)
            || (fire.id, fire.srv_do_func, fire.clt_do_func) != (455, 5, 5)
            || ["HitSubMissile1", "CltHitSubMissile1"].into_iter().any(|key| field(emerge_row, key) != ROLL)
            || ["SubMissile1", "HitSubMissile1", "CltHitSubMissile3"].into_iter().any(|key| field(roll_row, key) != FIRE)
            || field(roll_row, "CltHitSubMissile1") != EXPLOSION
            || int(roll_row, "sHitPar2") != Some(1)
            || [ &emerge, &roll, &fire ].into_iter().any(|row| row.range <= 0 || row.collide_type != 8 || row.next_hit || row.to_hit)
            || !emerge.always_explode || !roll.always_explode || emerge.stored_vel() <= 0 || roll.stored_vel() <= 0
            || fire.vel != 0 || field(fire_row, "EType") != "fire" || int(fire_row, "DamageRate") != Some(41)
        {
            return Err("unsupported Molten Boulder projectile, contact or fire rows".into());
        }
        let map = json_of(read, cast::MISSILES_JSON)?;
        let emerge_entity = cast::hd_missile(&map, EMERGE).ok_or("missing emerge HD entity")?;
        let emerge_definition = json_of(read, &format!("data/hd/missiles/{emerge_entity}.json"))?;
        if components(&emerge_definition).any(|c| !matches!(c["type"].as_str(), Some("UnitRootComponent" | "TransformDefinitionComponent")))
            || !matches!(map.get(EXPLOSION), None | Some(serde_json::Value::Null))
                && map[EXPLOSION].as_str() != Some("null")
        {
            return Err("Molten Boulder has a different emerge or impact presentation".into());
        }
        let mut plan = cast::missile_unit_plan(read, &map, roll_row, ID, NAME, Creation::Single, 0)?;
        let definition = json_of(read, &format!("data/hd/missiles/{}.json", plan.entity))?;
        let root_yw = inherited_yaw(&definition, &plan.program)?;
        let (entity, program, offset) = firewall::source_program(read, &map, FIRE, NAME)?;
        if program != FIRE_PROGRAM {
            return Err("Molten Boulder ground-fire filter selected a different program".into());
        }
        let mut fire_plan = clip_plan(ID, NAME, &program, fire.range as f32 / CLASSIC_HZ);
        fire_plan.missile = FIRE.into();
        fire_plan.range_frames = fire.range as f32;
        fire_plan.light = int(fire_row, "Light");
        fire_plan.entity = entity;
        fire_plan.offset = offset;
        plan.subs.push(unit_sub(fire_plan.clone()));
        let fragments = match raw(FRAGMENT).and_then(|raw| Fragments::load(read, &map, raw, missile(FRAGMENT)?, &roll)) {
            Ok(fragments) => {
                plan.subs.push(unit_sub(fragments.plan.clone()));
                Some(fragments)
            }
            Err(why) => {
                if install {
                    println!("906 Molten Boulder client fragments WITHHELD ({why})");
                }
                None
            }
        };

        let sizes = Tsv::parse(&read("data/global/excel/monstats2.txt")?);
        let monsters = Tsv::parse(&read("data/global/excel/monstats.txt")?);
        if !sizes.has("large") || !monsters.has("MonStatsEx") {
            return Err("Molten Boulder needs the original monstats2 size flags".into());
        }
        let large_rows: std::collections::BTreeSet<_> = sizes.rows.iter()
            .filter(|row| sizes.get(row, "large") == "1")
            .map(|row| sizes.get(row, "Id")).collect();
        let large = monsters.rows.iter()
            .filter(|row| large_rows.contains(monsters.get(row, "MonStatsEx")))
            .map(|row| monsters.get(row, "Id").to_owned()).collect();
        let params = std::array::from_fn(|i| int(skill, &format!("Param{}", i + 1)).unwrap_or(0));
        let area = srv_hit_area_radius(int(roll_row, "sHitPar1").unwrap_or(0), field(skill, "aurarangecalc"), &params, 1)?;
        let source = Source {
            emerge, roll, fire: fire_plan, fragments, mana: ManaCost::parse(skill)?,
            base: [int(skill, "MinDam").ok_or("missing boulder physical minimum")?, int(skill, "MaxDam").ok_or("missing boulder physical maximum")?],
            increments: ["MinLevDam", "MaxLevDam"].map(|name| std::array::from_fn(|i| int(skill, &format!("{name}{}", i + 1)).unwrap_or(0))),
            shift: int(skill, "HitShift").filter(|&shift| (0..=8).contains(&shift)).ok_or("invalid boulder damage shift")? as u32,
            area, large, root_yw,
            explosion_frames: int(raw(EXPLOSION)?, "Range").filter(|&frames| frames > 0).ok_or("missing boulder impact life")?,
        };
        Ok((plan, Arc::new(source)))
    };
    let result = build();
    if install {
        *SOURCE.lock().map_err(|_| "Molten Boulder source lock poisoned")? =
            result.as_ref().ok().map(|(_, source)| source.clone());
    }
    result.map(|(plan, _)| plan)
}

fn components(definition: &serde_json::Value) -> impl Iterator<Item = &serde_json::Value> {
    definition["entities"].as_array().into_iter().flatten()
        .flat_map(|entity| entity["components"].as_array().into_iter().flatten())
}

fn inherited_yaw(definition: &serde_json::Value, program: &str) -> Result<[f32; 2], String> {
    let root = components(definition).find(|c| c["type"] == "UnitRootComponent")
        .ok_or("missing boulder effect root")?;
    let q = &root["rotationOverride"];
    let yaw = [q["y"].as_f64().ok_or("missing boulder root Y")? as f32,
               q["w"].as_f64().ok_or("missing boulder root W")? as f32];
    if q["x"] != 0. || q["z"] != 0. || root["doNotInheritRotation"] != false
        || (yaw[0].hypot(yaw[1]) - 1.).abs() > 1e-5
        || !components(definition).any(|c| c["filename"] == program && c["hardKillOnDestroy"] == false)
    {
        return Err("unsupported boulder rotation or stop behavior".into());
    }
    Ok(yaw)
}

pub(super) struct Boulder;

impl CastSkill for Boulder {
    fn id(&self) -> u32 { ID }

    fn sources(&self) -> &'static [&'static str] {
        &["installed 229 and missile rows 453/452/455/456", "MissMode server Do6 / Hit47 / Hit48", "MissMode client Hit52"]
    }

    fn spawn(&self, _: &MissilePlan, cast: &CastInput) -> Option<Result<Vec<EffectUnit>, String>> {
        Some((|| {
            let source = source().ok_or("Molten Boulder source unavailable")?;
            if !cast.origin.into_iter().chain(cast.target).all(f32::is_finite) {
                return Err("invalid Molten Boulder aim".into());
            }
            let start = world_to_q16(cast.origin[0], cast.origin[2]);
            if let Some(grid) = cast.grid.as_deref()
                && !known_cell(grid, cell_of(start))
            {
                return Err("Molten Boulder needs a known launch cell".into());
            }
            if !crate::map_player_hit::server_owned_resources() {
                damage_ranges(&source).ok_or("Molten Boulder installed damage tables unavailable")?;
            }
            Ok(Vec::new())
        })())
    }

    fn ticker(&self, _: &MissilePlan, cast: &CastInput) -> Option<Box<dyn CastTicker>> {
        let source = source()?;
        let ranges = damage_ranges(&source)
            .or_else(|| crate::map_player_hit::server_owned_resources().then_some([[0; 2]; 2]))?;
        let start = world_to_q16(cast.origin[0], cast.origin[2]);
        let mut target = cell_of(world_to_q16(cast.target[0], cast.target[2]));
        if target == cell_of(start) { target = target.map(|axis| axis + 1); }
        let direction = aim_to_cell_q12(start, target);
        let tracer = MissileTracer::new(&source.emerge, start, direction, None, UnknownPolicy::Block);
        let contacts = MissileUnitState::new(&source.emerge, Some(CASTER));
        let sequence = FRAGMENT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        // The viewer supplies the parent seed. Hit52 consumes two words per attempt in order.
        let fragment_seed = D2Seed::for_unit(ID.into(), sequence);
        Some(Box::new(Flight { source, ranges, tracer, contacts, motion: None, fire_at: None, fragment_seed }))
    }
}

type Ranges = [[i32; 2]; 2];

fn damage_ranges(source: &Source) -> Option<Ranges> {
    with_units(|units| {
        let tables = units.damage_tables()?;
        let rank = tables.level;
        let skill = tables.skill(NAME)?;
        let missile = tables.missile(FIRE)?;
        let physical = std::array::from_fn(|i| (source.base[i] + level_bonus(rank, source.increments[i])) << source.shift);
        let fire = skill.elem_range256(rank);
        (rank > 0 && skill.etype == "fire" && missile.etype == "fire"
            && [physical, fire].iter().all(|&[min, max]| min > 0 && min <= max))
            .then_some([physical, fire])
    })
}

struct Flight {
    source: Arc<Source>,
    ranges: Ranges,
    tracer: MissileTracer,
    contacts: MissileUnitState,
    motion: Option<Arc<RollMotion>>,
    fire_at: Option<[i64; 2]>,
    fragment_seed: D2Seed,
}

struct Hit<'a>(&'a [u32]);

impl HitRolls for Hit<'_> {
    fn to_hit(&mut self, _: i32, _: &TargetUnit) -> bool { true }

    fn srv_hit(&mut self, func: u16, target: Option<&TargetUnit>, _: i32) -> Option<u32> {
        match func {
            48 => Some(1),
            47 => Some(if target.is_some_and(|target| !self.0.contains(&target.id)) { 2 } else { 1 }),
            _ => None,
        }
    }
}

fn known_cell(grid: &CollisionGrid, [x, z]: [i64; 2]) -> bool {
    x >= 0 && z >= 0 && x < i64::from(grid.width) && z < i64::from(grid.height)
        && grid.known.get((z * i64::from(grid.width) + x) as usize).is_some_and(|&known| known != 0)
}

fn targets(units: &UnitRegistry) -> Vec<TargetUnit> {
    units.units().iter().filter(|unit| {
        unit.targetable() && units.kind(unit.kind).corpse.hostile
    }).filter_map(|unit| {
        let id = u32::try_from(unit.id).ok()?;
        Some(TargetUnit::monster(id, cell_of(world_to_q16(unit.pos[0], unit.pos[2])), unit.size[0].min(3) as u8))
    }).collect()
}

impl Flight {
    fn step(&mut self, grid: Option<&CollisionGrid>) -> (TickOutcome, bool) {
        let rolling = self.motion.is_some();
        let row = if rolling { &self.source.roll } else { &self.source.emerge };
        let server_owned = crate::map_player_hit::server_owned_resources();
        let Some(grid) = grid.filter(|_| !server_owned && units_on(ID)) else {
            return (super::amazon::tick_guided(&mut self.tracer, grid, None), false);
        };
        with_units(|units| {
            let mut targets = targets(units);
            let large: Vec<_> = if rolling {
                targets.iter().filter(|target| units.unit(u64::from(target.id))
                    .is_some_and(|unit| self.source.large.iter().any(|name| name == &unit.monstats)))
                    .map(|target| target.id).collect()
            } else {
                Vec::new()
            };
            let mut contact = UnitContact::new(row, &mut targets, Some(CASTER), Hit(&large));
            contact.state = self.contacts.clone();
            contact.frames_left = self.tracer.frame - 1;
            let outcome = self.tracer.tick(grid, Some(&mut |query| contact.probe(query)));
            self.contacts = contact.state;
            let Some(hit) = contact.outcomes.last() else { return (outcome, false) };
            let removed = hit.removed;
            if rolling && hit.damage {
                units.damage_boulder([u64::from(hit.unit.id)], self.ranges);
            }
            (outcome, removed)
        })
    }

    fn ground(&self, cast: &CastInput, [x, z]: [f32; 2], frames: f32) -> EffectUnit {
        let plan = &self.source.fire;
        let mut flame = EffectUnit::ground(plan, cast, [x, cast.origin[1], z], 0., frames / CLASSIC_HZ);
        flame.delay_s = 0.;
        flame.missile_frames = Some((frames, CLASSIC_HZ));
        flame
    }
}

impl CastTicker for Flight {
    fn frame(&mut self, frame: u32, ctx: &TickCtx) -> TickOut {
        let release = (ctx.cast.release.time.max(0.) * CLASSIC_HZ - 1e-6).ceil() as u32;
        if frame < release {
            return TickOut::default();
        }
        let grid = ctx.cast.grid.as_deref();
        let mut units = Vec::new();
        let before = self.tracer.pos;
        if let Some(at) = self.fire_at.take() {
            units.push(self.ground(ctx.cast, q16_to_world(at), self.source.fire.range_frames));
        }
        if self.motion.is_none() && self.tracer.tick == 0 {
            sound(EMERGE, ctx.cast.origin, self.source.emerge.range);
        }
        let (outcome, removed) = self.step(grid);
        let end = match outcome {
            TickOutcome::Ended(contact) if removed || !matches!(contact.end, End::Unit(_)) => Some(contact),
            _ => None,
        };
        if let Some(motion) = &self.motion {
            motion.record(self.tracer.pos, end.is_some());
            if let Some(contact) = end {
                let [cx, cz] = cell_of(contact.pos_q16);
                if units_on(ID) && !crate::map_player_hit::server_owned_resources() {
                    with_units(|registry| {
                        let around = area_damage_targets([cx, cz], self.source.area, &targets(registry), Some(CASTER));
                        registry.damage_boulder(around.into_iter().map(|unit| u64::from(unit.id)), self.ranges);
                    });
                }
                // Hit47 supplies the same aura-radius value as an explicit child range.
                for [dx, dz] in END_FIRE_OFFSETS {
                    let cell = [cx + dx, cz + dz];
                    if grid.map_or(true, |g| known_cell(g, cell)) {
                        let at = cell.map(|axis| (axis as f32 + 0.5) * 2.);
                        units.push(self.ground(ctx.cast, at, self.source.area as f32));
                    }
                }
                let [x, z] = contact.world();
                sound(EXPLOSION, [x, ctx.cast.origin[1], z], self.source.explosion_frames);
                if let Some(fragments) = &self.source.fragments {
                    units.extend(fragments.units(ctx.cast, grid, [cx, cz], &mut self.fragment_seed));
                }
                return TickOut { units, done: true };
            }
            // Do6 uses the previous move's saved-step flag before advancing the missile.
            if cell_of(before) != cell_of(self.tracer.pos) {
                self.fire_at = Some(self.tracer.pos);
            }
        } else if let Some(contact) = end {
            let start = contact.pos_q16;
            let [x, z] = contact.world();
            let direction = self.tracer.dir_q12;
            self.tracer = MissileTracer::new(&self.source.roll, start, direction, None, UnknownPolicy::Block);
            self.contacts = MissileUnitState::new(&self.source.roll, Some(CASTER));
            let motion = Arc::new(RollMotion::new(start, &self.tracer, self.source.root_yw));
            let mut roll = EffectUnit::missile(ctx.plan, ctx.cast, [x, ctx.cast.origin[1], z], motion.direction, 0.);
            roll.delay_s = 0.;
            roll.motion = motion.clone();
            roll.running_for_life = true;
            units.push(roll);
            self.motion = Some(motion);
        }
        TickOut { units, done: false }
    }
}

fn sound(missile: &str, world: [f32; 3], frames: i32) {
    push_life(LifeEvent { skill: ID, missile: missile.into(), program: String::new(),
        after_cast_s: 0., life_s: frames as f32 / CLASSIC_HZ, world, live_end: false });
}

struct RollMotion {
    start: [f32; 2],
    direction: [f32; 3],
    rotation: [f32; 4],
    range: f32,
    samples: Mutex<RollSamples>,
}

struct RollSamples {
    points: Vec<[f32; 2]>,
    stopped: bool,
}

impl RollMotion {
    fn new(start: [i64; 2], tracer: &MissileTracer, [y, w]: [f32; 2]) -> Self {
        let [dx, dz] = tracer.dir_q12.map(|n| n as f32 / 4096.);
        let direction = [dx, 0., dz];
        let [_, hy, _, hw] = heading_quat(direction);
        let start = q16_to_world(start);
        Self { start, direction, rotation: [0., hy * w + hw * y, 0., hw * w - hy * y],
            range: tracer.frame as f32 / CLASSIC_HZ,
            samples: Mutex::new(RollSamples { points: vec![start], stopped: false }) }
    }

    fn record(&self, at: [i64; 2], end: bool) {
        let mut track = self.samples.lock().unwrap_or_else(|error| error.into_inner());
        track.points.push(q16_to_world(at));
        track.stopped = end;
    }
}

impl EffectMotion for RollMotion {
    fn path(&self, age: f32) -> ([f32; 3], [f32; 3]) {
        let track = self.samples.lock().unwrap_or_else(|error| error.into_inner());
        let last = track.points.len() - 1;
        let step = (age * CLASSIC_HZ).clamp(0., last as f32);
        let i = step as usize;
        let [x, z] = std::array::from_fn(|axis| {
            let current = track.points[i][axis];
            let next = track.points[(i + 1).min(last)][axis];
            current + (next - current) * step.fract() - self.start[axis]
        });
        ([x, 0., z], self.direction)
    }

    fn speed_at(&self, age: f32) -> f32 {
        let track = self.samples.lock().unwrap_or_else(|error| error.into_inner());
        let last = track.points.len() - 1;
        let i = ((age * CLASSIC_HZ).max(0.) as usize).min(last.saturating_sub(1));
        track.points.get(i..i + 2).map_or(0., |pair| {
            (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]) * CLASSIC_HZ
        })
    }

    fn rotation_at(&self, _: f32) -> Option<[f32; 4]> { Some(self.rotation) }

    fn live_range_s(&self) -> Option<f32> {
        let track = self.samples.lock().unwrap_or_else(|error| error.into_inner());
        Some(if track.stopped { (track.points.len() - 1) as f32 / CLASSIC_HZ } else { self.range })
    }
}
