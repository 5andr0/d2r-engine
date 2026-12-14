use crate::map_particles::cast::{Read, Release, MISSILES_TXT};
use crate::map_particles::castapi::diabskills::{read_animdata, ANIMDATA};
use crate::map_units::{UnitHitResult, Unit, UnitId, UnitRegistry};
use d2r_game::missile_collision::{EndKind, HitResult, MissileRow};
use d2r_game::skills::Tsv;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::RwLock;

pub(crate) const ID: u32 = 101;
const NAME: &str = "Holy Bolt";
const MISSILE: &str = "holybolt";
pub(crate) const HIT: u16 = 7;
const MAGIC: usize = 1;

struct Source {
    enemies: BTreeSet<String>,
    actions: BTreeMap<String, (String, u32)>,
    /// holybolt cadence: classic SC cycle of each installed Paladin cast stance at FCR 0.
    cycles: BTreeMap<String, (String, u32)>,
}

static SOURCE: RwLock<Option<Source>> = RwLock::new(None);

pub(super) fn install(read: Read, skill: &BTreeMap<String, String>, publish: bool) -> Result<(), String> {
    let source = read_source(read, skill);
    if publish {
        let mut live = SOURCE.write().map_err(|_| "Holy Bolt source lock poisoned")?;
        *live = None;
        return source.map(|source| *live = Some(source));
    }
    source.map(|_| ())
}

fn read_source(read: Read, skill: &BTreeMap<String, String>) -> Result<Source, String> {
    for (key, value) in [("*Id", "101"), ("skill", NAME), ("charclass", "pal"), ("anim", "SC"),
        ("srvmissile", MISSILE), ("EType", "mag")]
    {
        if skill.get(key).is_none_or(|field| field != value) {
            return Err(format!("unsupported Holy Bolt {key}"));
        }
    }
    let missiles = Tsv::parse(&read(MISSILES_TXT)?);
    let row = MissileRow::find(&missiles, MISSILE).ok_or("Holy Bolt missile missing")?;
    let fields = missiles.rows.iter().find(|r| missiles.get(r, "Missile") == MISSILE).ok_or("Holy Bolt fields missing")?;
    if !matches_row(&row) || row.skill != NAME || !row.last_collide || !row.collide_friend
        || [("sHitPar1", "1"), ("sHitPar2", "3"), ("sHitPar3", "0"), ("dParam1", "0")]
            .iter().any(|&(key, value)| missiles.get(fields, key) != value)
    {
        return Err("unsupported Holy Bolt collision rule".into());
    }
    let monstats = Tsv::parse(&read("data/global/excel/monstats.txt")?);
    let kinds = ["demon", "lUndead", "hUndead"];
    if !monstats.has("Id") || kinds.iter().any(|key| !monstats.has(key)) {
        return Err("Holy Bolt monster classification unavailable".into());
    }
    let enemies = monstats.rows.iter().filter(|r| kinds.iter().any(|key| monstats.get(r, key) == "1"))
        .map(|r| monstats.get(r, "Id").to_owned()).collect();
    let animdata = read(ANIMDATA)?;
    let actions = super::timing::paladin_sc_actions(&animdata);
    if !actions.contains_key("hth_cast") {
        return Err("Holy Bolt has no installed Paladin SC action".into());
    }
    let cycles = paladin_sc_cycles(&animdata);
    Ok(Source { enemies, actions, cycles })
}

/// Game updates of one ordinary (non-sequence) classic SC action at a faster-cast-rate stat value.
/// The pinned legacy reconstruction applies `floor(120*FCR/(120+FCR))`, caps the rate at 175, and
/// takes `floor(speed*rate/100)` as the Q8 increment. A player SC mode starts from frame bonus 0.
/// After each update the end-of-cycle predicate checks whether the next increment reaches
/// `frames*256`. Unlike the HD clip duration, this cycle ends the gameplay action.
fn sc_cycle_ticks(frames: u32, speed: u32, faster_cast_rate: u32) -> Option<u32> {
    let effective = if faster_cast_rate == 0 { 0 } else { 120 * faster_cast_rate / (faster_cast_rate + 120) };
    let increment = ((100 + effective).min(175) * speed / 100).min(i16::MAX as u32);
    let end = frames.checked_mul(256)?;
    if increment == 0 || end == 0 {
        return None;
    }
    let (mut counter, mut updates) = (0u32, 0u32);
    loop {
        updates += 1;
        counter += increment;
        if counter + increment >= end {
            return Some(updates);
        }
    }
}

/// Classic SC action cycle of each installed Paladin cast stance at FCR 0. The playable actor has no
/// faster-cast stat source.
fn paladin_sc_cycles(animdata: &[u8]) -> BTreeMap<String, (String, u32)> {
    ["hth", "1hs", "1ht", "2ht", "2hs", "stf", "bow", "xbw"].into_iter().filter_map(|stance| {
        let cof = format!("PASC{}", stance.to_ascii_uppercase());
        let record = read_animdata(animdata, &cof).ok()?;
        let ticks = sc_cycle_ticks(record.frames, record.speed, 0)?;
        Some((format!("{stance}_cast"), (cof, ticks)))
    }).collect()
}

pub(crate) fn installed() -> bool {
    SOURCE.read().is_ok_and(|source| source.is_some())
}

pub(crate) fn release(clip: &str, duration: f32) -> Option<(Release, String)> {
    let source = SOURCE.read().ok()?;
    super::timing::paladin_sc_release(&source.as_ref()?.actions, clip, duration)
}

/// Off switch for the classic recast gate (`0` restores the HD clip length as the only gate).
pub const RECAST_ENV: &str = "D2R_HOLY_BOLT_RECAST";

/// Classic end of the Paladin SC action for `clip` at FCR 0: (seconds, source line). Holy Bolt may
/// start again from this time while the previous HD clip is still playing.
pub(crate) fn recast_cycle(clip: &str) -> Option<(f32, String)> {
    if std::env::var(RECAST_ENV).is_ok_and(|value| value == "0") {
        return None;
    }
    let source = SOURCE.read().ok()?;
    let (cof, ticks) = source.as_ref()?.cycles.get(clip)?;
    let seconds = *ticks as f32 / crate::map_particles::diablo::CLASSIC_HZ;
    Some((seconds, format!("installed {cof} SC cycle {ticks} updates ({seconds:.3} s) at FCR 0")))
}

pub(crate) fn matches_row(row: &MissileRow) -> bool {
    row.id == 55 && row.name == MISSILE && (row.srv_hit_func, row.srv_dmg_func) == (HIT, 15)
}

/// The Holy Bolt contact rule applies to this skill's flight of `row` (Holy Bolt 101, Fist of the Heavens bolts).
pub(crate) fn bolt_flight(skill: u32, row: &MissileRow) -> bool {
    (skill == ID && matches_row(row)) || super::fist_of_heavens::is_bolt(skill, row)
}

/// Unit contacts have already passed the hostile demon/undead flight filter. Friendly units
/// take the separate healing route in the original handler.
pub(crate) fn hostile_impact(hit: &HitResult) -> bool {
    hit.kind == EndKind::Unit && hit.client_hit_func == Some(9) && hit.client_hit_par == [1, 3, 0]
}

pub(crate) fn eligible(reg: &UnitRegistry, unit: &Unit) -> bool {
    reg.companion_enemy(unit) && SOURCE.read().is_ok_and(|source| {
        source.as_ref().is_some_and(|source| source.enemies.contains(&unit.monstats))
    })
}

pub(crate) fn damage(reg: &mut UnitRegistry, id: UnitId) -> bool {
    if !reg.unit(id).is_some_and(|unit| eligible(reg, unit)) {
        return false;
    }
    let Some(tables) = reg.damage_tables() else { return false };
    let Some(skill) = tables.skill(NAME) else { return false };
    let range = skill.elem_range256(tables.level);
    if tables.level <= 0 || skill.etype != "mag" || range[0] <= 0 || range[0] > range[1] {
        return false;
    }
    reg.damage_element_table(id, NAME, Some(MISSILE), MAGIC, range) != UnitHitResult::NoUnit
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_monsters as monster;
    use crate::map_particles::hitend::UnitFlight;
    use crate::map_units::{D2Seed, UnitKind};
    use d2r_game::{path::mask, walkability::CollisionGrid};
    use std::sync::Arc;

    /// The legacy arithmetic reproduces the public Paladin (16-frame SC) and Sorceress (14-frame SC)
    /// breakpoint tables. Each public table row gives frames per cast at its threshold.
    #[test]
    fn sc_cycle_reproduces_public_cast_breakpoints() {
        let paladin = [(0, 15), (9, 14), (18, 13), (30, 12), (48, 11), (75, 10), (125, 9)];
        for (fcr, ticks) in paladin {
            assert_eq!(sc_cycle_ticks(16, 256, fcr), Some(ticks), "Paladin FCR {fcr}");
            if fcr > 0 {
                assert_eq!(sc_cycle_ticks(16, 256, fcr - 1), Some(ticks + 1), "Paladin below FCR {fcr}");
            }
        }
        for (fcr, ticks) in [(0, 13), (9, 12), (20, 11), (37, 10), (63, 9), (105, 8), (200, 7)] {
            assert_eq!(sc_cycle_ticks(14, 256, fcr), Some(ticks), "Sorceress FCR {fcr}");
        }
        assert_eq!(sc_cycle_ticks(16, 0, 0), None);
    }

    #[test]
    #[ignore = "requires the installed Holy Bolt and monster data"]
    fn installed_holy_bolt_traces_pierce_and_magic_receivers() {
        let files = d2r_assets::gamefiles::require();
        let read = |path: &str| files.read(path).map_err(|error| error.to_string());
        let table = |name| String::from_utf8_lossy(&read(&format!("data/global/excel/{name}.txt")).unwrap()).into_owned();
        let (skills, missiles, monstats, ext) = (table("skills"), table("missiles"), table("monstats"), table("monstats2"));
        let row = super::super::tsv_rows(skills.as_bytes()).into_iter().find(|row| row.get("skill").is_some_and(|s| s == NAME)).unwrap();
        install(&read, &row, true).unwrap();
        let plan = crate::map_particles::cast::plan(&read, ID).unwrap();
        assert_eq!((&*plan.missile, plan.range_frames, plan.track_transition), (MISSILE, 50., None));
        let impact = plan.subs.iter().find(|sub| sub.plan.missile == "teethexplode").expect("installed contact child");
        assert_eq!(impact.plan.program, "data/hd/vfx/particles/missiles/teethexplode/vfx_teeth_explode.particles");
        assert_eq!(impact.plan.range_frames, 13.0);
        assert_eq!(impact.plan.offset, [0.0, 4.75, 1.0]);
        let timelines = serde_json::from_slice(&read("data/hd/character/player/paladin/animation/combined.timelines").unwrap()).unwrap();
        for (clip, cof) in [("hth_cast", "PASCHTH"), ("1hs_cast", "PASC1HS")] {
            assert!(crate::map_particles::cast::clip_release(&timelines, clip).unwrap_err().ends_with(": no AnimationReleasePoint"));
            let (action, source) = release(clip, 0.64).unwrap();
            assert_eq!(action.time, 9. / 25.);
            assert!(source.contains(cof));
            assert!(release(clip, 0.32).is_none());
            let (cycle, source) = recast_cycle(clip).unwrap();
            assert_eq!(cycle, 15. / 25.);
            assert!(source.contains(cof));
        }
        let missile = Arc::new(MissileRow::find(&Tsv::parse(missiles.as_bytes()), MISSILE).unwrap());
        let tables = monster::damage_tables(&skills, &missiles, None, 4).unwrap();
        assert_eq!(tables.skill(NAME).unwrap().elem_range256(4), [32 * 256, 40 * 256]);
        let mut reg = UnitRegistry::new();
        reg.set_damage_tables(Some(tables), D2Seed::for_unit(101, 0));
        let mut spawn = |name, cell, resistance| {
            let (kind, _) = monster::kind_from_tables(UnitKind::blank(name, name), &monstats, &ext);
            let kind = reg.add_kind(kind);
            let id = reg.spawn(kind, [2. * cell as f32 + 1., 0., 21.], 0.);
            let unit = reg.unit_mut(id).unwrap();
            unit.hp = 100;
            unit.hp_max = 100;
            unit.hp256 = 100 * 256;
            unit.resist_add[MAGIC] = resistance;
            id
        };
        let animal = spawn("hellbovine", 13, 0);
        let undead = spawn("skeleton1", 17, 0);
        let demon = spawn("fallen1", 21, 50);
        let immune = spawn("fallen1", 25, 100);
        let ally = spawn("fallen1", 15, 0);
        let handle = crate::corpse::LivingHandle::from(reg.unit(ally).unwrap());
        assert!(reg.convert(handle, 100, 4, 4));
        let mut grid = CollisionGrid { width: 96, height: 32, flags: vec![0; 3072], known: vec![1; 3072], sha256: String::new() };
        let origin = [21., 0., 21.];
        let fire = |reg: &mut UnitRegistry, grid: &CollisionGrid| {
            let mut flight = UnitFlight::straight(missile.clone(), Arc::new(grid.clone()), origin, [1., 0., 0.], NAME, ID);
            let strikes = flight.advance(2., 0, reg, &|_| origin);
            assert!(flight.done);
            strikes
        };
        let strikes = fire(&mut reg, &grid);
        assert_eq!(strikes.iter().map(|strike| strike.unit as u64).collect::<Vec<_>>(), [undead, demon, immune]);
        assert!(strikes.iter().all(|strike| !strike.removed && strike.hit.hit_sound.as_deref() == Some("paladin_holybolt_impact_1")));
        assert!(strikes.iter().all(|strike| hostile_impact(&strike.hit)
            && strike.hit.client_hit_sub_missiles.iter().map(|sub| sub.name.as_str()).eq(["teethexplode"])));
        for kind in [EndKind::Barrier, EndKind::RangeEnd] {
            assert!(!hostile_impact(&d2r_game::missile_collision::hit_result(&missile, kind)));
        }
        assert_eq!(reg.unit(animal).unwrap().hp256, 100 * 256);
        assert_eq!(reg.unit(ally).unwrap().hp256, 100 * 256);
        assert!((60 * 256..=68 * 256).contains(&reg.unit(undead).unwrap().hp256));
        assert!((80 * 256..=84 * 256).contains(&reg.unit(demon).unwrap().hp256));
        assert_eq!(reg.unit(immune).unwrap().hp256, 100 * 256);
        println!("Holy Bolt rank 4 remaining life (Q8) {:?}", [animal, undead, demon, immune].map(|id| reg.unit(id).unwrap().hp256));
        grid.flags[10 * 96 + 12] = mask::MISSILE_BARRIER;
        assert!(fire(&mut reg, &grid).is_empty());
    }
}
