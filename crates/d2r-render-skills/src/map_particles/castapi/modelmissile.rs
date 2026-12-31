//! modelmissile (diablo lane, monfx part 4; root row 2026-11-22 07:55 "plain arrows are a model
//! missile"): monster missiles whose HD entity is a **static model** (arrow.json: no particle program), drawn on
//! path's missile route as one shared model with one instance per flight.
//!
//! # SOURCE
//! - missiles.txt row -> `data/hd/missiles/missiles.json` key (cast `hd_missile`) -> the HD UnitDefinition. A row
//!   is a model missile when its definition lists no particle program and one entity has a
//!   `ModelDefinitionComponent` (installed: arrow.json for the rows raven1 / arrow / cr_arrow1..6 and the keys rogue_1 / skbowarrow_1..3 /
//!   multipleshotarrow / strafearrow; x_bow_bolt.json and javelin.json are the same kind).
//! - arrow.json: `entity_vfx` ModelDefinition `data/hd/missiles/arrow/arrow.model` (installed as `arrow_lod0.model`;
//!   the `_lod0` fallback is the camp object rule), TransformDefinition position (0, 5, 0), identity orientation,
//!   scale 1.25, `inheritOnlyPosition` false; UnitRoot `rotationOverride` 45 degrees about Y with
//!   `doNotInheritRotation` false.
//!
//! # PORT / HOST POLICY / open
//! - Rotation (PORT of wiki Technical/Unit root rotation and missile heading, as diablight / blizzard): the
//!   override is used only with `doNotInheritRotation` set; otherwise the unit heading, local +Z along the flight
//!   direction (non-override local +Z aligns with the normalized travel).
//! - Place: launch origin (the monster's ground position) + the flight direction x speed x age, stopped at the flight
//!   end (path `FlightShared::end_s`); child world = entity transform x unit world (the entity is not
//!   `inheritOnlyPosition`). Height = ground + entity offset (the cast missile rule; HD missile height
//!   UNRESOLVED).
//! - The model is hidden at the flight end (HOST POLICY: the missile unit leaves at its end). `stuckarrow`
//!   (arrow_in_ground) is not created: no row names it as the end of these missiles here (UNRESOLVED).
//! - NOT ported (UNRESOLVED): `TrackReleasePointDefinitionComponent` transitionTime 0.5 (the monster release point is
//!   not known), `ModelFadeInDefinitionComponent` (blendInTimeSec 0.15, `isMirroredBladesOnly` true: by its flag only
//!   mirrored blades), lightMask / shadowMask (no missile shadow).
//! - HOST TEST `D2R_MONFX_MODELMISSILE_TEST=<missiles.txt row>`: every unit entering attack1 / attack2 flies that
//!   row from its ground position along its facing at the row's Vel / Range (level 1, no collision, no end), for
//!   proofs while no shooting unit of the row spawns. Default off.
//! - Off: `D2R_MONFX_MODELMISSILE=0`.
//!
//! New work: no approval fixture covers a model missile. Human approval: none.
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::Value;

use super::super::hitend::{push_unit_hit, UnitFlight, UnitHitEvent};
use super::super::cast::{advance_contact, hd_missile, int, json_of, tsv_rows, Read, MISSILES_JSON, MISSILES_TXT};

/// Off switch of the model missiles.
pub const OFF_ENV_MODELMISSILE: &str = "D2R_MONFX_MODELMISSILE";
/// HOST TEST switch (missiles.txt row name).
pub const TEST_ENV_MODELMISSILE: &str = "D2R_MONFX_MODELMISSILE_TEST";
/// Most flights kept (HOST bound).
const FLIGHT_CAP: usize = 256;
/// Classic missile clock (Range frames / s).
const MISSILE_HZ: f32 = 25.0;

pub const MODELMISSILE_POLICY: &str = "monfx model missile: missiles.json UnitDefinition without a particle program -> its ModelDefinitionComponent model (SOURCE), one shared model, one instance per path flight; unit heading (rotationOverride only with doNotInheritRotation, PORT); place = launch ground + dir x speed x age + entity offset, entity scale (SOURCE transform), hidden at the flight end (HOST POLICY); TrackReleasePoint / ModelFadeIn / missile shadow NOT ported (UNRESOLVED); new work, human approval none";

pub fn modelmissile_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var(OFF_ENV_MODELMISSILE).map_or(true, |v| v != "0"))
}

fn test_row() -> Option<&'static str> {
    static ROW: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    ROW.get_or_init(|| {
        std::env::var(TEST_ENV_MODELMISSILE)
            .ok()
            .map(|v| v.trim().to_ascii_lowercase())
            .filter(|v| !v.is_empty())
    })
    .as_deref()
}

/// One model missile row (SOURCE values of its HD entity).
#[derive(Clone, Debug, PartialEq)]
pub struct ModelRow {
    pub missile: String,
    pub entity: String,
    /// The model path as read (authored, else `_lod0`).
    pub model: String,
    pub position: [f32; 3],
    pub orientation: [f32; 4],
    pub scale: [f32; 3],
    pub root_override: [f32; 4],
    pub do_not_inherit_rotation: bool,
    /// missiles.txt Vel / Range (level 1), for the HOST TEST only.
    pub vel: i32,
    pub range: i32,
}

fn f3(v: &Value) -> Option<[f32; 3]> {
    Some([v["x"].as_f64()? as f32, v["y"].as_f64()? as f32, v["z"].as_f64()? as f32])
}
fn f4(v: &Value) -> Option<[f32; 4]> {
    Some([v["x"].as_f64()? as f32, v["y"].as_f64()? as f32, v["z"].as_f64()? as f32, v["w"].as_f64()? as f32])
}

/// The model part of an HD missile UnitDefinition; `Err` when it is not a model missile.
pub fn model_entity(def: &Value) -> Result<(String, [f32; 3], [f32; 4], [f32; 3], [f32; 4], bool), String> {
    let particles = def["dependencies"]["particles"].as_array().map_or(0, Vec::len);
    if particles > 0 {
        return Err(format!("{particles} particle programs (not a model missile)"));
    }
    let entities = def["entities"].as_array().ok_or("no entities")?;
    let comps = |e: &Value| e["components"].as_array().cloned().unwrap_or_default();
    let mut root = ([0.0, 0.0, 0.0, 1.0], false);
    for e in entities {
        for c in comps(e) {
            if c["type"] == "UnitRootComponent" {
                if let Some(q) = f4(&c["rotationOverride"]) {
                    root.0 = q;
                }
                root.1 = c["doNotInheritRotation"].as_bool().unwrap_or(false);
            }
        }
    }
    let mut found = None;
    for e in entities {
        let cs = comps(e);
        let Some(m) = cs.iter().find(|c| c["type"] == "ModelDefinitionComponent") else { continue };
        let file = m["filename"].as_str().filter(|s| !s.is_empty()).ok_or("ModelDefinitionComponent without filename")?;
        if found.is_some() {
            return Err("more than one model entity (UNRESOLVED)".into());
        }
        let t = cs.iter().find(|c| c["type"] == "TransformDefinitionComponent");
        let pos = t.and_then(|t| f3(&t["position"])).unwrap_or([0.0; 3]);
        let rot = t.and_then(|t| f4(&t["orientation"])).unwrap_or([0.0, 0.0, 0.0, 1.0]);
        let scale = t.and_then(|t| f3(&t["scale"])).unwrap_or([1.0; 3]);
        if t.is_some_and(|t| t["inheritOnlyPosition"].as_bool() == Some(true)) {
            return Err("inheritOnlyPosition model entity (UNRESOLVED)".into());
        }
        found = Some((file.to_string(), pos, rot, scale));
    }
    let (file, pos, rot, scale) = found.ok_or("no ModelDefinitionComponent")?;
    Ok((file, pos, rot, scale, root.0, root.1))
}

/// Rows of `names` that are model missiles (Ok) or why not (Err).
pub fn model_rows(read: Read, names: &[String]) -> Vec<(String, Result<ModelRow, String>)> {
    let txt = match read(MISSILES_TXT) {
        Ok(b) => tsv_rows(&b),
        Err(e) => return names.iter().map(|n| (n.clone(), Err(e.clone()))).collect(),
    };
    let map = match json_of(read, MISSILES_JSON) {
        Ok(m) => m,
        Err(e) => return names.iter().map(|n| (n.clone(), Err(e.clone()))).collect(),
    };
    names
        .iter()
        .map(|name| {
            let r = (|| {
                let row = txt.iter().find(|r| r.get("Missile").is_some_and(|m| m.eq_ignore_ascii_case(name))).ok_or("no missiles.txt row")?;
                let entity = hd_missile(&map, name).ok_or("no missiles.json key")?;
                let def = json_of(read, &format!("data/hd/missiles/{entity}.json"))?;
                let (file, position, orientation, scale, root_override, dnir) = model_entity(&def)?;
                let lod0 = format!("{}_lod0.model", file.trim_end_matches(".model"));
                let model = if read(&file).is_ok() {
                    file
                } else if read(&lod0).is_ok() {
                    lod0
                } else {
                    return Err(format!("{file}: model not readable (nor _lod0)"));
                };
                Ok(ModelRow { missile: name.clone(), entity, model, position, orientation, scale, root_override, do_not_inherit_rotation: dnir, vel: int(row, "Vel").unwrap_or(0), range: int(row, "Range").unwrap_or(0) })
            })();
            (name.clone(), r)
        })
        .collect()
}

static ROWS: Mutex<Option<BTreeMap<String, ModelRow>>> = Mutex::new(None);
/// The thrown weapon rows that are model missiles
/// (throwknife, javelin, ...; Double Throw's plan registers them), merged into the drawn rows by [`start_rows`].
static THROWN: Mutex<Option<BTreeMap<String, ModelRow>>> = Mutex::new(None);
static ROWS_GENERATION: AtomicU64 = AtomicU64::new(0);

/// Advances when the drawn rows may have changed, so their models need another look.
pub fn rows_generation() -> u64 {
    ROWS_GENERATION.load(Ordering::Acquire)
}

/// Thrown weapon missiles drawn as model missiles.
pub fn add_thrown_rows(rows: Vec<ModelRow>) {
    let mut t = THROWN.lock().unwrap_or_else(|e| e.into_inner());
    let t = t.get_or_insert_with(BTreeMap::new);
    let mut g = ROWS.lock().unwrap_or_else(|e| e.into_inner());
    for row in rows {
        if let Some(g) = g.as_mut() {
            g.entry(row.missile.clone()).or_insert_with(|| row.clone());
        }
        t.insert(row.missile.clone(), row);
    }
    ROWS_GENERATION.fetch_add(1, Ordering::Release);
}

/// Whether the scene can draw `missile` as a model, now or once the rows are started.
pub fn is_registered(missile: &str) -> bool {
    let key = missile.to_ascii_lowercase();
    [&THROWN, &ROWS].iter().any(|rows| rows.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|m| m.contains_key(&key)))
}

/// Registers the model row of `missile` for drawing.
pub fn register_row(read: Read, missile: &str) -> Result<(), String> {
    let key = missile.to_ascii_lowercase();
    if is_registered(&key) {
        return Ok(());
    }
    let (_, row) = model_rows(read, std::slice::from_ref(&key)).pop().ok_or("no row")?;
    add_thrown_rows(vec![row?]);
    Ok(())
}

/// One thrown weapon flight of a model missile row, born at `born` (the
/// cast clock; a later birth waits undrawn). False when the row is not a drawn model row (off, or not registered).
pub(crate) fn launch_weapon(missile: &str, origin: [f32; 3], dir: [f32; 3], speed: f32, life_s: f32, born: f64, contact: Option<Box<UnitFlight>>) -> bool {
    if !modelmissile_on() {
        return false;
    }
    let lower = missile.to_ascii_lowercase();
    let Some(row) = ROWS.lock().ok().and_then(|g| {
        let m = g.as_ref()?;
        m.get(&lower).or_else(|| {
            if lower == "arrow" || lower.starts_with("cr_arrow") || lower.starts_with("skbowarrow") || lower.starts_with("raven") {
                m.get("cr_arrow1")
            } else {
                None
            }
        }).cloned()
    }) else {
        return false;
    };
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = guard.get_or_insert_with(State::default);
    push(st, Flight { row, origin, dir, speed, life_s, born, shared: None, contact });
    true
}

/// The model rows of path's missiles (and the HOST TEST row).
pub fn start_rows(read: Read) {
    if !modelmissile_on() {
        println!("906 monfx model missiles off ({OFF_ENV_MODELMISSILE}=0)");
        return;
    }
    let mut names: Vec<String> = crate::map_monster_missile::MISSILES.iter().map(|s| s.to_string()).collect();
    for extra in ["blowgun"] {
        if !names.iter().any(|n| n.eq_ignore_ascii_case(extra)) {
            names.push(extra.to_string());
        }
    }
    if let Some(t) = test_row() {
        if !names.iter().any(|n| n == t) {
            names.push(t.to_string());
        }
    }
    let mut good = BTreeMap::new();
    for (name, r) in model_rows(read, &names) {
        match r {
            Ok(row) => {
                println!("906 monfx model missile {name} -> data/hd/missiles/{}.json -> {} offset {:?} scale {:?} rotationOverride {:?} doNotInheritRotation {} (SOURCE)", row.entity, row.model, row.position, row.scale, row.root_override, row.do_not_inherit_rotation);
                good.insert(name, row);
            }
            Err(e) if e.contains("not a model missile") => {}
            Err(e) => println!("906 monfx model missile {name} WITHHELD ({e})"),
        }
    }
    // Double Throw's thrown weapon model rows (registered by its plan, before this start)
    if let Some(thrown) = THROWN.lock().ok().and_then(|t| t.clone()) {
        for (name, row) in thrown {
            good.entry(name).or_insert(row);
        }
    }
    if let Ok(mut g) = ROWS.lock() {
        *g = Some(good);
        ROWS_GENERATION.fetch_add(1, Ordering::Release);
    }
}

/// The distinct model paths (the scene loads them once, shared by every flight).
pub fn model_paths() -> Vec<String> {
    let g = ROWS.lock().ok();
    let mut v: Vec<String> = g.as_ref().and_then(|g| g.as_ref()).map(|m| m.values().map(|r| r.model.clone()).collect()).unwrap_or_default();
    v.sort();
    v.dedup();
    v
}

struct Flight {
    row: ModelRow,
    origin: [f32; 3],
    dir: [f32; 3],
    speed: f32,
    life_s: f32,
    born: f64,
    shared: Option<Arc<crate::map_monster_missile::FlightShared>>,
    contact: Option<Box<UnitFlight>>,
}

#[derive(Default)]
struct State {
    flights: Vec<Flight>,
    clips: BTreeMap<u64, String>,
    counts: BTreeMap<String, u64>,
    printed: Vec<String>,
    dropped: u64,
    worlds: Vec<(String, [f32; 16])>,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);

fn push(st: &mut State, f: Flight) {
    if st.flights.len() >= FLIGHT_CAP {
        st.flights.remove(0);
        st.dropped += 1;
    }
    *st.counts.entry(f.row.missile.clone()).or_default() += 1;
    if !st.printed.contains(&f.row.missile) {
        st.printed.push(f.row.missile.clone());
        println!("906 monfx model missile {} flight at {:?} dir {:?} {:.1} world/s life {:.2} s; {MODELMISSILE_POLICY}", f.row.missile, f.origin, f.dir, f.speed, f.life_s);
    }
    st.flights.push(f);
}

/// True when the launch is a model missile (taken here, not by the particle route).
pub fn launch(l: &crate::map_monster_missile::Launch, now: f64) -> bool {
    if !modelmissile_on() {
        return false;
    }
    let Some(row) = ROWS.lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&l.missile.to_ascii_lowercase()).cloned())) else { return false };
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = guard.get_or_insert_with(State::default);
    push(st, Flight { row, origin: l.origin, dir: l.dir, speed: l.speed_world_per_s, life_s: l.life_s, born: now, shared: Some(l.shared.clone()), contact: None });
    true
}

/// The world matrix of one flight at age `t` (None once it has ended).
pub fn flight_world(row: &ModelRow, origin: [f32; 3], dir: [f32; 3], speed: f32, stop_s: f32, t: f32) -> Option<[f32; 16]> {
    if t < 0.0 || t > stop_s {
        return None;
    }
    let pos = std::array::from_fn(|j| origin[j] + dir[j] * speed * t);
    let unit = if row.do_not_inherit_rotation {
        crate::map_actor::actor_world(row.root_override, 0.0, pos).ok()?
    } else {
        crate::map_actor::actor_world([0.0, 0.0, 0.0, 1.0], dir[0].atan2(dir[2]), pos).ok()?
    };
    let s = row.scale;
    let child = d2r_animation::compose(&d2r_animation::Transform { flags: 7, translation: row.position, rotation: row.orientation, scale: [s[0], 0., 0., 0., s[1], 0., 0., 0., s[2]] }).ok()?;
    Some(d2r_animation::multiply(&child, &unit))
}

fn entered_attack(prev: Option<&String>, clip: &str) -> bool {
    (clip == "attack1" || clip == "attack2") && prev.map_or(false, |p| p != clip)
}

/// cast select HOOK, every frame: HOST TEST launches, ended flights out, this frame's instance worlds.
pub fn tick(now: f64) {
    if !modelmissile_on() {
        return;
    }
    let test = test_row();
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() && test.is_none() {
        return;
    }
    let st = guard.get_or_insert_with(State::default);
    if let Some(test) = test {
        let row = ROWS.lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(test).cloned()));
        if let Some(row) = row {
            let units = crate::map_units::unit_clips();
            let present: std::collections::BTreeSet<u64> = units.iter().map(|u| u.id).collect();
            st.clips.retain(|u, _| present.contains(u));
            for uc in &units {
                let prev = st.clips.insert(uc.id, uc.clip.clone());
                if !entered_attack(prev.as_ref(), &uc.clip) {
                    continue;
                }
                let Some(u) = crate::map_units::unit(uc.id) else { continue };
                let speed = crate::map_monster_missile::speed_world_per_s(row.vel);
                let life_s = row.range as f32 / MISSILE_HZ;
                let dir = [u.facing.cos(), 0.0, u.facing.sin()];
                push(st, Flight { row: row.clone(), origin: u.pos, dir, speed, life_s, born: now, shared: None, contact: None });
            }
        }
    }
    if st.flights.is_empty() && st.worlds.is_empty() {
        return;
    }
    let mut worlds = Vec::with_capacity(st.flights.len());
    st.flights.retain_mut(|f| {
        let t = (now - f.born) as f32;
        if let Some(contact) = f.contact.as_mut().filter(|_| t >= 0.0) {
            let at = |age: f32| std::array::from_fn(|j| f.origin[j] + f.dir[j] * f.speed * age.min(f.life_s));
            for strike in advance_contact(contact, t.min(f.life_s), f.born, &at) {
                if strike.removed {
                    f.life_s = f.life_s.min(strike.age_s);
                }
                push_unit_hit(UnitHitEvent { skill_id: contact.skill_id, skill: contact.skill.clone(), missile: contact.row.name.clone(), strike, dir: f.dir });
            }
        }
        let stop = f.shared.as_ref().and_then(|s| s.end_s()).unwrap_or(f.life_s).min(f.life_s);
        match flight_world(&f.row, f.origin, f.dir, f.speed, stop, t) {
            Some(w) => {
                worlds.push((f.row.model.clone(), w));
                true
            }
            None => t < 0.0,
        }
    });
    st.worlds = worlds;
}

/// Whether [`tick`] still has work: a flight waiting or under way, or the last drawn worlds of ended ones.
pub(crate) fn pending() -> bool {
    STATE.lock().is_ok_and(|g| g.as_ref().is_some_and(|s| !s.flights.is_empty() || !s.worlds.is_empty()))
}

/// This frame's (model path, world) instances.
pub fn worlds() -> Vec<(String, [f32; 16])> {
    STATE.lock().ok().and_then(|g| g.as_ref().map(|s| s.worlds.clone())).unwrap_or_default()
}

/// Play report receipt.
pub fn modelmissile_report() -> serde_json::Value {
    let g = STATE.lock().ok();
    let s = g.as_ref().and_then(|g| g.as_ref());
    serde_json::json!({
        "on": modelmissile_on(),
        "offSwitch": OFF_ENV_MODELMISSILE,
        "testSwitch": TEST_ENV_MODELMISSILE,
        "rows": model_paths(),
        "flights": s.map(|s| s.counts.clone()).unwrap_or_default(),
        "dropped": s.map_or(0, |s| s.dropped),
        "policy": MODELMISSILE_POLICY,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arrow_def() -> Value {
        serde_json::json!({"dependencies":{"particles":[],"models":[{"path":"data/hd/missiles/arrow/arrow.model"}]},"type":"UnitDefinition","name":"arrow","entities":[
            {"type":"Entity","name":"entity_root","components":[{"type":"UnitRootComponent","doNotInheritRotation":false,"rotationOverride":{"x":0.0,"y":0.3826834,"z":0.0,"w":0.9238795}},{"type":"ModelFadeInDefinitionComponent","blendInTimeSec":0.15,"isMirroredBladesOnly":true}]},
            {"type":"Entity","name":"entity_vfx","components":[{"type":"ModelDefinitionComponent","filename":"data/hd/missiles/arrow/arrow.model"},{"type":"TransformDefinitionComponent","position":{"x":0.0,"y":5.0,"z":0.0},"orientation":{"x":0.0,"y":0.0,"z":0.0,"w":1.0},"scale":{"x":1.25,"y":1.25,"z":1.25},"inheritOnlyPosition":false}]}]})
    }

    fn row() -> ModelRow {
        let (model, position, orientation, scale, root_override, dnir) = model_entity(&arrow_def()).unwrap();
        ModelRow { missile: "raven1".into(), entity: "arrow".into(), model, position, orientation, scale, root_override, do_not_inherit_rotation: dnir, vel: 0, range: 0 }
    }

    /// A normal bow shot spawns no cast effect, so its arrow wakes an idle streamer by itself, moves on every frame
    /// and leaves the streamer idle again.
    #[test]
    fn a_lone_arrow_flies_without_any_other_effect() {
        use crate::classfx::double_throw::{model_launches_pending, push_model_launch};
        use crate::map_particles::{Catalogue, ParticleFrameStats, ParticleStreamer};
        let _clock = super::super::druid_state::TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let name = "loneflighttest";
        let test_row = ModelRow { missile: name.into(), model: name.into(), ..row() };
        ROWS.lock().unwrap().get_or_insert_with(BTreeMap::new).insert(name.into(), test_row);
        let mut s = ParticleStreamer::new(Arc::new(Catalogue { effects: BTreeMap::new() }), BTreeMap::new()).unwrap();
        let id = glam::Mat4::IDENTITY.to_cols_array();
        let mut frame = || {
            s.select(0.0, &id, &id, &mut ParticleFrameStats::default());
            assert!(s.casts.is_empty(), "no cast effect is alive");
            worlds().iter().find(|(model, _)| model == name).map(|(_, w)| w[12])
        };
        // The cast clock is shared, so the flight is aged instead.
        let age = |by: f64| {
            for f in STATE.lock().unwrap().as_mut().unwrap().flights.iter_mut().filter(|f| f.row.missile == name) {
                f.born -= by;
            }
        };
        assert_eq!(frame(), None);
        for _ in 0..3 {
            assert!(push_model_launch(name, [0.0; 3], [1.0, 0.0, 0.0], 10.0, 60.0, 0.0));
            let start = frame().expect("drawn on the frame of its launch");
            assert!(!model_launches_pending(), "the queue is drained");
            age(5.0);
            let later = frame().expect("still flying");
            assert!(later - start > 45.0, "10 world/s for 5 s: {start} -> {later}");
            age(100.0);
            assert_eq!(frame(), None, "ended, not frozen in the air");
            assert!(!pending(), "the streamer may idle again");
        }
    }

    #[test]
    fn arrow_entity_is_a_model_missile() {
        let r = row();
        assert_eq!(r.model, "data/hd/missiles/arrow/arrow.model");
        assert_eq!((r.position, r.scale), ([0.0, 5.0, 0.0], [1.25; 3]));
        assert!(!r.do_not_inherit_rotation);
        let mut p = arrow_def();
        p["dependencies"]["particles"] = serde_json::json!([{"path":"x.particles"}]);
        assert!(model_entity(&p).is_err());
    }

    /// Unit heading: local +Z along the flight, offset (0, 5, 0) above the path point, scale 1.25; the 45 degree
    /// override is not applied (doNotInheritRotation false); no world after the stop.
    #[test]
    fn flight_world_heading_offset_and_end() {
        let r = row();
        let dir = [0.6, 0.0, 0.8];
        let w = flight_world(&r, [10.0, 0.0, 20.0], dir, 5.0, 1.0, 0.5).unwrap();
        // translation: origin + dir * 2.5 + (0, 5, 0)
        let t = [w[12], w[13], w[14]];
        for (a, b) in t.iter().zip([11.5, 5.0, 22.0]) {
            assert!((a - b).abs() < 1e-4, "{t:?}");
        }
        // local +Z row (row-vector convention) = 1.25 * dir
        for (a, b) in [w[8], w[9], w[10]].iter().zip(dir.map(|c| c * 1.25)) {
            assert!((a - b).abs() < 1e-4, "{:?}", &w[8..11]);
        }
        assert!(flight_world(&r, [0.0; 3], dir, 5.0, 1.0, 1.01).is_none());
        let mut o = r.clone();
        o.do_not_inherit_rotation = true;
        let w2 = flight_world(&o, [0.0; 3], dir, 5.0, 1.0, 0.0).unwrap();
        assert!((w2[0] - 1.25 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4, "override branch: {:?}", &w2[0..3]);
    }

    fn read(rel: &str) -> std::result::Result<Vec<u8>, String> {
        let root = std::env::var("D2R_ROOT").map(std::path::PathBuf::from).unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        d2r_assets::gamefiles::require().read_io(rel).map_err(|e| format!("{rel}: {e}"))
    }

    /// Installed tables: raven1 / arrow / cr_arrow1 are arrow.json model missiles (arrow_lod0.model); raven2 /
    /// spike1 / shafire1 are particle missiles (not taken).
    #[test]
    #[ignore = "reads the installed tables (D2R_GAME_FILES, D2R_ROOT)"]
    fn installed_model_rows() {
        let _ = d2r_assets::gamefiles::init_from_env();
        let names: Vec<String> = ["raven1", "arrow", "cr_arrow1", "raven2", "spike1", "shafire1"].iter().map(|s| s.to_string()).collect();
        let rows = model_rows(&read, &names);
        for (n, r) in &rows {
            println!("{n}: {r:?}");
        }
        for n in ["raven1", "arrow", "cr_arrow1"] {
            let r = rows.iter().find(|(k, _)| k == n).unwrap().1.as_ref().unwrap_or_else(|e| panic!("{n}: {e}"));
            assert_eq!(r.entity, "arrow");
            assert_eq!(r.model, "data/hd/missiles/arrow/arrow_lod0.model");
            assert_eq!((r.position, r.scale, r.do_not_inherit_rotation), ([0.0, 5.0, 0.0], [1.25; 3], false));
            assert!(r.vel > 0 && r.range > 0, "{n}: Vel {} Range {}", r.vel, r.range);
        }
        for n in ["raven2", "spike1", "shafire1"] {
            let e = rows.iter().find(|(k, _)| k == n).unwrap().1.as_ref().unwrap_err();
            assert!(e.contains("not a model missile"), "{n}: {e}");
        }
    }
}
