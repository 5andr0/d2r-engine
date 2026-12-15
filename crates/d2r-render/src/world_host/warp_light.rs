//! Hovered warp light. The HD client defines one unit per LvlWarp row, `data/hd/roomtiles/<name>.json`, where
//! `<name>` is the row's `Name` in lower case with spaces as underscores (all 88 installed files match a row one to
//! one). A definition's `VfxDefinitionComponent` entities place light-only programs
//! (`vfx_mouse_over_light*.particles`): one `GeometryLight` renderer whose `Light.Power` follows the exported bool
//! attribute `HighlightState`. The hovered warp's programs run here with `__a_HighlightState` true while hovered and
//! false after release, and their light samples join the map light grid like the object lights.
//!
//! The root is the warp unit at its server position: the warp tile * 5 + LvlWarp `OffsetX`/`OffsetY` subtiles
//! (`DRLGROOMTILE_CreateExitWarp`), as the connected client receives it, at the unit height (`doNotUseHDHeight`
//! false).
//!
//! Root rotation: every installed room-tile root stores the same 45 degree `rotationOverride` about +Y. With it the
//! authored light offsets form a camera-aligned frame (local -z = up the screen, into the back wall; +x = screen
//! right): the left/right twins of a warp (`Act 5 Baal Temple Up L` (-4, 6, -3) / `R` (4, 6, -3), Ice Caves, Harem,
//! Basement, Mephisto, Temple) then mirror each other across the subtile diagonal, which identity does not give.
//! So the room-tile unit takes the stored rotation (`D2R_WARP_LIGHT_ROT=0`: identity, the object heading-0 rule).
//!
//! HYPOTHESES: `HighlightState` true = hovered; the room-tile unit's heading is the stored rotation (file evidence
//! above; the executable side is unread); a program starts at the first hover of its warp (the original unit lives
//! with its room).
//! `D2R_WARP_LIGHT=0`: off.
use crate::map_lights::MapLightSources;
use crate::map_particle_lights::{LightRenderer, LightSample, admit, light_renderers, light_samples};
use d2r_particles::pvm::capture::LayerPlan;
use d2r_particles::pvm::{EffectInstance, EffectProgram, InstanceConfig, SeedPolicy, SlotRule};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Label prefix of the admitted points (replaced every frame).
pub const LABEL: &str = "warplight";
const HIGHLIGHT: &str = "__a_HighlightState";
/// A timed hover report (headless harnesses without per-frame clear) holds this long.
const HOLD_S: f64 = 0.1;
/// Safety expiry for live per-frame hover reports (explicitly cleared by [`clear_hover`] on mouse leave).
/// Generous so slow streaming frames never falsely drop `HighlightState` mid-hover.
const LIVE_HOLD_S: f64 = 5.0;
/// A released warp's programs run on at state 0 this long, then stop.
const RELEASE_S: f64 = 4.0;
/// Most simulation frames one call catches up per program.
const CATCH_UP: u64 = 30;
/// Maximum planar HD distance to reuse an active warp entry of the same room-tile name instead of
/// spawning a fresh simulation (prevents key jitter from resetting the highlight ramp while moving).
const MATCH_RADIUS_SQ: f32 = 4.0 * 4.0;

/// The three installed mouse-over light particle programs referenced across all 88 room-tile definitions.
pub const LIGHT_PROGRAMS: [&str; 3] = [
    "data/hd/vfx/particles/env/ui/vfx_mouse_over_light_sml.particles",
    "data/hd/vfx/particles/env/ui/vfx_mouse_over_light.particles",
    "data/hd/vfx/particles/env/ui/vfx_mouse_over_light02.particles",
];

pub fn on() -> bool {
    std::env::var("D2R_WARP_LIGHT").map_or(true, |v| v.trim() != "0")
}

/// The room-tile root takes its stored `rotationOverride` (default); `D2R_WARP_LIGHT_ROT=0`: identity.
pub fn stored_rotation_on() -> bool {
    std::env::var("D2R_WARP_LIGHT_ROT").map_or(true, |v| v.trim() != "0")
}

/// The HD room-tile unit definition of LvlWarp row `name`.
pub fn roomtile_path(name: &str) -> String {
    format!("data/hd/roomtiles/{}.json", name.trim().to_ascii_lowercase().replace(' ', "_"))
}

/// One `VfxDefinitionComponent` entity of a room-tile definition.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomTileVfx {
    pub entity: String,
    pub filename: String,
    /// The entity's `TransformDefinitionComponent.position` (HD units, root space).
    pub local: [f32; 3],
}

/// A room-tile unit definition (the parts this module reads).
#[derive(Clone, Debug, PartialEq)]
pub struct RoomTile {
    pub path: String,
    pub rotation_override: [f32; 4],
    pub do_not_inherit_rotation: Option<bool>,
    pub vfx: Vec<RoomTileVfx>,
}

fn xyz(v: &Value, default: f32) -> [f32; 3] {
    ["x", "y", "z"].map(|k| v[k].as_f64().map_or(default, |x| x as f32))
}

/// Parses a `UnitDefinition` room-tile file.
pub fn parse_roomtile(path: &str, def: &Value) -> RoomTile {
    let mut out = RoomTile { path: path.to_owned(), rotation_override: [0., 0., 0., 1.], do_not_inherit_rotation: None, vfx: Vec::new() };
    for e in def["entities"].as_array().into_iter().flatten() {
        let comps: Vec<&Value> = e["components"].as_array().into_iter().flatten().collect();
        let local = comps.iter().find(|c| c["type"] == "TransformDefinitionComponent").map_or([0.; 3], |c| xyz(&c["position"], 0.));
        for c in &comps {
            match c["type"].as_str() {
                Some("UnitRootComponent") => {
                    let r = &c["rotationOverride"];
                    if r.is_object() {
                        out.rotation_override = ["x", "y", "z", "w"].map(|k| r[k].as_f64().map_or(if k == "w" { 1. } else { 0. }, |x| x as f32));
                    }
                    out.do_not_inherit_rotation = c["doNotInheritRotation"].as_bool();
                }
                Some("VfxDefinitionComponent") => {
                    if let Some(f) = c["filename"].as_str().filter(|f| !f.is_empty()) {
                        out.vfx.push(RoomTileVfx { entity: e["name"].as_str().unwrap_or("").to_owned(), filename: f.replace('\\', "/").to_ascii_lowercase(), local });
                    }
                }
                _ => {}
            }
        }
    }
    out
}

fn rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let (u, s) = ([q[0], q[1], q[2]], q[3]);
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let t = cross(u, v).map(|x| 2. * x);
    let c = cross(u, t);
    [0, 1, 2].map(|i| v[i] + s * t[i] + c[i])
}

impl RoomTile {
    /// The root rotation: the stored `rotationOverride` (see the module notes), or with
    /// `D2R_WARP_LIGHT_ROT=0` the object rule at heading 0.
    pub fn root_q(&self) -> [f32; 4] {
        self.root_q_with(stored_rotation_on())
    }
    pub fn root_q_with(&self, stored: bool) -> [f32; 4] {
        if stored {
            let q = self.rotation_override;
            let n = q.iter().map(|v| v * v).sum::<f32>().sqrt();
            if n > 1e-6 { q.map(|v| v / n) } else { [0., 0., 0., 1.] }
        } else {
            crate::object_pick::applied_root_rotation_rule(&self.path, self.do_not_inherit_rotation, self.rotation_override)
        }
    }
    /// Each VFX entity's world position for the unit at plan HD `unit` (x, z) standing at height `floor`.
    pub fn placements(&self, unit: [f32; 2], floor: f32) -> Vec<[f32; 3]> {
        let q = self.root_q();
        self.vfx.iter().map(|v| {
            let o = rotate(q, v.local);
            [unit[0] + o[0], floor + o[1], unit[1] + o[2]]
        }).collect()
    }
}

/// A bound light-only program.
pub struct LightProgram {
    pub program: Arc<EffectProgram>,
    pub plans: Vec<LayerPlan>,
    pub renderers: Vec<LightRenderer>,
}

/// Binds a light-only program from its installed bytes (an error names the step).
pub fn bind_light_program(bytes: &[u8]) -> Result<LightProgram, String> {
    let program = Arc::new(EffectProgram::bind(bytes).map_err(|e| format!("bind: {e:?}"))?);
    let plans = d2r_particles::pvm::capture::plan(&program).map_err(|e| format!("capture plan: {e:?}"))?;
    let renderers = light_renderers(&program, &plans)?;
    if renderers.is_empty() {
        return Err("no GeometryLight renderer".into());
    }
    Ok(LightProgram { program, plans, renderers })
}

fn set_highlight(inst: &mut EffectInstance, state: i32) -> Result<(), String> {
    let set = match inst.host_attribute_type(HIGHLIGHT) {
        None => Ok(()),
        Some(1) => inst.set_host_bool(HIGHLIGHT, state != 0),
        Some(25) => inst.set_host_int(HIGHLIGHT, state),
        Some(31) => inst.set_host_float(HIGHLIGHT, state as f32),
        Some(t) => Err(d2r_particles::pvm::runtime::RuntimeError(format!("native type {t} not supported"))),
    };
    set.map_err(|e| format!("{HIGHLIGHT}: {}", e.0))
}

/// One running program of a warp's definition.
pub struct WarpLightSim {
    pub inst: EffectInstance,
    pub born: f64,
    pub world: [f32; 16],
    primed: u64,
}

impl WarpLightSim {
    pub fn new(p: &LightProgram, q: [f32; 4], at: [f32; 3], seed: u32, born: f64) -> Result<Self, String> {
        let cfg = InstanceConfig {
            seed: SeedPolicy::Native { root_word: seed },
            slot_rule: SlotRule::ReferenceAddsSlot,
            owner_q: Some(q),
            native_axes: true,
            ..Default::default()
        };
        let mut inst = EffectInstance::new(p.program.clone(), cfg).map_err(|e| format!("instance: {}", e.0))?;
        // Prime one idle tick with HighlightState false so the light particle already exists
        // (matching the original room-tile unit that lives with its room) and begins ramping on the first hover frame.
        set_highlight(&mut inst, 0)?;
        inst.tick_frame(1.0 / 60.0).map_err(|e| format!("prime: {}", e.0))?;
        Ok(Self { inst, born, world: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., at[0], at[1], at[2], 1.], primed: 1 })
    }
    /// Updates the instance's world position (plan HD x, y, z) without resetting particle state.
    pub fn set_position(&mut self, at: [f32; 3]) {
        self.world[12] = at[0];
        self.world[13] = at[1];
        self.world[14] = at[2];
    }
    /// Steps to `now` (60 Hz, at most [`CATCH_UP`] frames per call) at `HighlightState` `state` (0 or 1),
    /// written in the attribute's declared type (bool in the installed programs).
    pub fn step(&mut self, now: f64, state: i32) -> Result<(), String> {
        set_highlight(&mut self.inst, state)?;
        let target = crate::map_particles::placement_frame(now, self.born) as u64 + 1 + self.primed;
        let mut n = 0;
        while self.inst.frame < target && n < CATCH_UP {
            self.inst.tick_frame(1.0 / 60.0).map_err(|e| format!("tick: {}", e.0))?;
            n += 1;
        }
        Ok(())
    }
    pub fn samples(&self, p: &LightProgram) -> Vec<LightSample> {
        light_samples(&self.inst, &p.plans, &p.renderers, &self.world)
    }
}

#[derive(Clone)]
struct HoverReport {
    rel_hd: [f32; 2],
    act_hd: Option<[f32; 2]>,
    name: String,
    at: f64,
    live: bool,
}

/// The last hover report: player-relative plan HD offset (and optional fixed act HD position),
/// LvlWarp `Name`, report time, and whether the caller explicitly clears hover on mouse leave.
static HOVER: Mutex<Option<HoverReport>> = Mutex::new(None);

/// Warp LvlWarp row `name` is hovered; its unit sits at
/// player-relative plan HD offset `rel_hd` (`(warp_subtile - player_subtile) * 2`). Call every frame while hovered.
pub fn hover(rel_hd: [f32; 2], name: &str, now: f64) {
    if !on() {
        return;
    }
    if let Ok(mut g) = HOVER.lock() {
        *g = Some(HoverReport { rel_hd, act_hd: None, name: name.to_owned(), at: now, live: false });
    }
}

/// Live per-frame warp hover from the connected client: carries the warp's fixed act HD position
/// (resolving directly against the active plan origin so player motion never shifts or resets the light)
/// and stays active across slow streaming frames until [`clear_hover`] is called on mouse leave.
pub fn hover_live(rel_hd: [f32; 2], act_hd: Option<[f32; 2]>, name: &str, now: f64) {
    if !on() {
        return;
    }
    if let Ok(mut g) = HOVER.lock() {
        *g = Some(HoverReport { rel_hd, act_hd, name: name.to_owned(), at: now, live: true });
    }
}

/// Clears the active warp hover immediately when the pointer leaves the warp.
pub fn clear_hover() {
    if let Ok(mut g) = HOVER.lock() {
        *g = None;
    }
}

/// Clears active hover and running warp light simulations on act/level teardown so no stale
/// previous-act warp lights persist into the newly loaded world.
pub fn clear_state() {
    clear_hover();
    if let Ok(mut g) = STATE.lock() {
        if let Some(st) = g.as_mut() {
            st.warps.clear();
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct WarpKey {
    name: String,
    at: [i32; 2],
}

struct Warp {
    def: Arc<RoomTile>,
    sims: Vec<Option<WarpLightSim>>,
    unit: [f32; 2],
    floor_known: bool,
    hovered_at: f64,
}

#[derive(Default)]
struct State {
    defs: BTreeMap<String, Option<Arc<RoomTile>>>,
    programs: BTreeMap<String, Option<Arc<LightProgram>>>,
    loading_defs: BTreeSet<String>,
    warps: BTreeMap<WarpKey, Warp>,
    said: BTreeSet<String>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static PRELOAD_STARTED: AtomicBool = AtomicBool::new(false);

fn read_installed(path: &str) -> Result<Vec<u8>, String> {
    d2r_assets::gamefiles::active().ok_or("no installed game files")?.read(path).map_err(|e| e.0)
}

/// Preloads and binds all three installed mouse-over light programs on a background thread so the
/// first hover of any warp pays zero CASC read or bytecode bind cost on the render thread.
pub fn preload_async() {
    if !on() || PRELOAD_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new().name("warp-light-preload".into()).spawn(|| {
        for prog_path in LIGHT_PROGRAMS {
            let already = STATE
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|st| st.programs.contains_key(prog_path)))
                .unwrap_or(false);
            if already {
                continue;
            }
            let Ok(bytes) = read_installed(prog_path) else { continue };
            let Ok(bound) = bind_light_program(&bytes) else { continue };
            if let Ok(mut g) = STATE.lock() {
                let st = g.get_or_insert_with(State::default);
                st.programs.entry(prog_path.to_owned()).or_insert_with(|| Some(Arc::new(bound)));
            }
        }
    });
}

/// Preloads a room-tile definition (and any missing particle program it references) off the render thread
/// when the server assigns a warp, so hovering it never stalls on first read.
pub fn preload_roomtile(name: &str) {
    if !on() || name.trim().is_empty() {
        return;
    }
    let path = roomtile_path(name);
    {
        let Ok(mut g) = STATE.lock() else { return };
        let st = g.get_or_insert_with(State::default);
        if st.defs.contains_key(&path) || !st.loading_defs.insert(path.clone()) {
            return;
        }
    }
    let _ = std::thread::Builder::new().name("warp-roomtile-preload".into()).spawn(move || {
        let parsed = read_installed(&path)
            .and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| e.to_string()))
            .map(|v| Arc::new(parse_roomtile(&path, &v)));
        let mut bound_progs = Vec::new();
        if let Ok(ref def) = parsed {
            for v in &def.vfx {
                let already = STATE
                    .lock()
                    .ok()
                    .and_then(|g| g.as_ref().map(|st| st.programs.contains_key(&v.filename)))
                    .unwrap_or(false);
                if already {
                    continue;
                }
                if let Ok(bytes) = read_installed(&v.filename)
                    && let Ok(p) = bind_light_program(&bytes)
                {
                    bound_progs.push((v.filename.clone(), Arc::new(p)));
                }
            }
        }
        if let Ok(mut g) = STATE.lock() {
            let st = g.get_or_insert_with(State::default);
            st.loading_defs.remove(&path);
            if let Ok(def) = parsed {
                st.defs.entry(path).or_insert(Some(def));
            }
            for (k, p) in bound_progs {
                st.programs.entry(k).or_insert(Some(p));
            }
        }
    });
}

/// Resets active hover state and live warp-light instances at a session boundary while preserving
/// immutable parsed room-tile definitions and bound light programs. Idempotent.
pub fn reset_session() {
    clear_hover();
    if let Ok(mut g) = STATE.lock()
        && let Some(st) = g.as_mut()
    {
        st.warps.clear();
        st.said.clear();
    }
}

/// Scene HOOK, once per frame after the object lights: runs the hovered (and recently released) warps' light
/// programs and admits their samples. `focus`: the player's plan HD point; `floor`: unit floor height at plan HD
/// x, z; `now`: seconds on the hover clock (`door_anim::now`). Returns the admitted point count.
pub fn lights(sources: &mut MapLightSources, focus: [f32; 3], floor: &dyn Fn(f32, f32) -> Option<f32>, now: f64) -> usize {
    sources.points.retain(|l| !l.label.starts_with(LABEL));
    if !on() {
        return 0;
    }
    let hover = HOVER.lock().ok().and_then(|g| g.clone()).filter(|h| {
        let hold = if h.live { LIVE_HOLD_S } else { HOLD_S };
        now >= h.at && now - h.at <= hold
    });
    let plan_origin = super::generated::with_plan(|p| p.origin_tiles);
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = g.get_or_insert_with(State::default);
    let mut lines = Vec::new();
    let hovered_unit = hover.as_ref().map(|h| {
        let unit = match (h.act_hd, plan_origin) {
            (Some(act), Some(origin)) => crate::object_pick::actors::act_to_plan_hd(act, origin),
            _ => [focus[0] + h.rel_hd[0], focus[2] + h.rel_hd[1]],
        };
        (h.name.clone(), unit)
    });
    let mut hovered_key: Option<WarpKey> = None;
    if let Some((name, unit)) = hovered_unit {
        // Reuse an active warp of the same room-tile name within MATCH_RADIUS_SQ so minor coordinate jitter
        // or 1-frame player motion never spawns a duplicate key and resets the fade-in ramp from frame 0.
        let existing = st
            .warps
            .iter()
            .filter(|(k, w)| {
                k.name == name && {
                    let dx = w.unit[0] - unit[0];
                    let dz = w.unit[1] - unit[1];
                    dx * dx + dz * dz <= MATCH_RADIUS_SQ
                }
            })
            .min_by(|(_, a), (_, b)| {
                let da = (a.unit[0] - unit[0]).powi(2) + (a.unit[1] - unit[1]).powi(2);
                let db = (b.unit[0] - unit[0]).powi(2) + (b.unit[1] - unit[1]).powi(2);
                da.total_cmp(&db)
            })
            .map(|(k, _)| k.clone());
        let key = existing.unwrap_or_else(|| WarpKey { name: name.clone(), at: unit.map(|v| v.round() as i32) });
        if let Some(w) = st.warps.get_mut(&key) {
            w.hovered_at = now;
            let moved = (w.unit[0] - unit[0]).hypot(w.unit[1] - unit[1]) > 0.25;
            if !w.floor_known || moved {
                let hit = floor(unit[0], unit[1]);
                if hit.is_some() || moved {
                    let y = hit.unwrap_or(focus[1]);
                    let at = w.def.placements(unit, y);
                    for (i, slot) in w.sims.iter_mut().enumerate() {
                        if let (Some(sim), Some(&pos)) = (slot.as_mut(), at.get(i)) {
                            sim.set_position(pos);
                        }
                    }
                    w.unit = unit;
                    w.floor_known = hit.is_some();
                }
            }
            hovered_key = Some(key);
        } else {
            let path = roomtile_path(&key.name);
            let def = st
                .defs
                .entry(path.clone())
                .or_insert_with(|| {
                    let r = read_installed(&path).and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| e.to_string()));
                    match r {
                        Ok(v) => Some(Arc::new(parse_roomtile(&path, &v))),
                        Err(e) => {
                            lines.push(format!("warplight {path}: no definition ({e}); no light"));
                            None
                        }
                    }
                })
                .clone();
            if let Some(def) = def {
                let floor_hit = floor(unit[0], unit[1]);
                let y = floor_hit.unwrap_or(focus[1]);
                let at = def.placements(unit, y);
                let mut sims = Vec::new();
                for (i, v) in def.vfx.iter().enumerate() {
                    let prog = st
                        .programs
                        .entry(v.filename.clone())
                        .or_insert_with(|| match read_installed(&v.filename).and_then(|b| bind_light_program(&b)) {
                            Ok(p) => Some(Arc::new(p)),
                            Err(e) => {
                                lines.push(format!("warplight program {} WITHHELD ({e})", v.filename));
                                None
                            }
                        })
                        .clone();
                    let sim = prog.and_then(|p| match WarpLightSim::new(&p, def.root_q(), at[i], i as u32, now) {
                        Ok(s) => Some(s),
                        Err(e) => {
                            lines.push(format!("warplight program {} WITHHELD ({e})", v.filename));
                            None
                        }
                    });
                    sims.push(sim);
                }
                lines.push(format!(
                    "warplight warp {:?} at plan HD [{:.1}, {:.1}] floor {y:.2} root q {:?}: {} light program(s) {:?} at {:?} (D2R_WARP_LIGHT=0 off, D2R_WARP_LIGHT_ROT=0 identity)",
                    key.name,
                    unit[0],
                    unit[1],
                    def.root_q(),
                    sims.iter().filter(|s| s.is_some()).count(),
                    def.vfx.iter().map(|v| v.filename.rsplit('/').next().unwrap_or(&v.filename)).collect::<Vec<_>>(),
                    at
                ));
                st.warps.insert(key.clone(), Warp { def, sims, unit, floor_known: floor_hit.is_some(), hovered_at: now });
                hovered_key = Some(key);
            }
        }
    }
    st.warps.retain(|_, w| now >= w.hovered_at && now - w.hovered_at <= RELEASE_S);
    let mut admitted = 0;
    let State { programs, warps, said, .. } = st;
    for (key, w) in warps.iter_mut() {
        let state = i32::from(hovered_key.as_ref() == Some(key));
        for (i, slot) in w.sims.iter_mut().enumerate() {
            let Some(sim) = slot.as_mut() else { continue };
            let Some(Some(p)) = programs.get(&w.def.vfx[i].filename) else { continue };
            if let Err(e) = sim.step(now, state) {
                lines.push(format!("warplight program {} WITHHELD ({e})", w.def.vfx[i].filename));
                *slot = None;
                continue;
            }
            let samples = sim.samples(p);
            let (lit, over, _) = admit(sources, &format!("{LABEL} {} {i}", key.name), &samples);
            if lit > 0 && said.insert(format!("lit {}", key.name)) {
                let s = &samples[0];
                lines.push(format!(
                    "warplight warp {:?}: first admitted {lit} point light(s) ({over} over the cap), colour {:?} power {:.3} range {:.2} at {:?}",
                    key.name, s.color, s.power, s.range, s.position
                ));
            }
            admitted += lit;
        }
    }
    drop(g);
    for l in lines {
        println!("{l}");
    }
    admitted
}

#[cfg(test)]
#[path = "warp_light_tests.rs"]
mod tests;
