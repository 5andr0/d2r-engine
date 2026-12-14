//! rain (prep, row A23 "rain not drawn", 2026-11-22): the client weather phase machine.
//!
//! Evidence (STATIC; public summary in
//! wiki/Technical/Screen-space vis effects.md, section "Rain (A23)"):
//! - gate: the player's level has `Rain` = 1 in levels.txt; otherwise the intensity is 0 and the machine does not step;
//! - one step per new value of a client game counter (HYPOTHESIS: the 25 Hz game frame);
//! - phases 0 clear, 1 ramp up, 2 full, 3 ramp down; the counters start at zero, so the first step enters the ramp up;
//! - at the end of a phase: next = (s + 1) mod 4, duration = base[next] + roll(range[next]) with the source tables
//!   [`BASE`] / [`RANGE`]; base[2] x 3 in Act III and Act V; then the remaining count goes down by one;
//! - ramp-up entry: the type selector (below), then peak = 32 + roll(224);
//! - type selector: outside Act V the lock is cleared, the type is 0 and three draws follow. In Act V three draws,
//!   then c = r mod 100: on 109..112 c < 25 gives type 0 (rain), every other outcome type 1 (snow); on 120 / 121 /
//!   137 the snow outcome also locks the full phase. A forced run (game start, the hero placed in a town after an
//!   act change, every level-change warp of the hero) always takes the snow outcome in Act V;
//! - level-change warp: the reassign message (0x15) of the hero with flag bit 0 runs the forced selector, so a warp
//!   onto 120 / 121 / 137 locks the full phase at once with the override's 256 and no step; the next refused
//!   transitions compute (d - 1) * 256 / d, so the level holds about full for as long as the lock holds;
//! - lock: the phase becomes full at once with the level override; while locked the phase setter refuses every phase
//!   but full, so the machine keeps its full phase until the selector runs again. From the ramp-up entry the step
//!   then computes the ramp-up value (about 0) and full holds it for the ramp-up duration; each later refused
//!   transition computes (d - 1) * peak / d with the ramp-up's peak, held again;
//! - full entry: the peak plus one draw when the type is 0; the level under the player overrides it:
//!   109..112 32 + r mod 56, 117 32 + r mod 112, 120 / 121 / 137 256;
//! - intensity (integer): computed from the phase the step runs (the next phase at a transition, even when the setter
//!   refused it): ramp up elapsed * peak / total, ramp down remaining * peak / total, full and clear keep the value;
//!   the program attribute is the integer / 256. Type 0 plays `rain.particles`, type 1 `snow.particles`.
//!
//! Not reproduced: the legacy drop spawner and thunder timers draw from the same generator every step, so exact
//! durations are not the game's (the seed's initial value is UNRESOLVED anyway). The weather-off switch and the
//! level exclusion list are UNRESOLVED (their producers are unknown).
//!
//! State (CPU, 2026-11-22, branch rain_b on int12): wired into the viewer scene (prep HOOK lines in
//! map-viewer/scene.rs; D2R_RAIN=0 off, D2R_RAIN_INTENSITY=0..1 forces a review value). packaging packs
//! `rain.particles` with 601 records (layer 5 renderer 0, one per particle slot) under int12's DRAW_LIMIT (4096);
//! 400..600 slots draw per frame (host test: 470..598 at intensity 0.25, 374..390 at 1.0). batch joins them back
//! into one draw per renderer as the original submits it (`map_particles::batch`, D2R_BATCH=0 = one draw each).

/// Phase base durations (steps): clear, ramp up, full, ramp down (source table).
pub const BASE: [u32; 4] = [7500, 250, 3000, 125];
/// Phase random ranges (steps), same order (source table).
pub const RANGE: [u32; 4] = [7500, 250, 3000, 50];
/// Peak intensity = [`PEAK_MIN`] + roll([`PEAK_RANGE`]) (integer, /256 for the attribute).
pub const PEAK_MIN: u32 = 32;
pub const PEAK_RANGE: u32 = 224;
/// HYPOTHESIS: the step counter is the 25 Hz game frame.
pub const STEP_HZ: f64 = 25.0;

/// The game's seed pair generator: `r = lo * 0x6ac690c5 + hi`, lo = low word, hi = high word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seed {
    pub lo: u32,
    pub hi: u32,
}
impl Seed {
    pub fn step(&mut self) -> u32 {
        let r = self.lo as u64 * 0x6ac6_90c5 + self.hi as u64;
        (self.lo, self.hi) = (r as u32, (r >> 32) as u32);
        self.lo
    }
    /// roll(range): one step, then a mask for a power of two, else the remainder of the low word; 0 for range <= 0
    /// (no step).
    pub fn roll(&mut self, range: u32) -> u32 {
        if range as i32 <= 0 {
            return 0;
        }
        let v = self.step();
        if range & (range - 1) == 0 { v & (range - 1) } else { v % range }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Clear = 0,
    RampUp = 1,
    Full = 2,
    RampDown = 3,
}
impl Phase {
    fn from_index(i: u32) -> Self {
        [Self::Clear, Self::RampUp, Self::Full, Self::RampDown][(i & 3) as usize]
    }
}

/// The machine's state (the game keeps it in process globals, zero at start).
#[derive(Clone, Debug)]
pub struct Weather {
    /// The levels.txt `Id` under the player, for the Act V type roll and full-entry override; None keeps the peak.
    pub level_id: Option<i64>,
    /// The last Act V type roll (r mod 100) and its type (0 or 1).
    pub act5_type: Option<(u32, u32)>,
    /// The weather type: 0 rain, 1 snow.
    pub weather_type: u32,
    /// The full-phase lock (120 / 121 / 137).
    pub locked: bool,
    /// The act of the last placement: None until the first known level (the forced selector run at game start).
    pub placed_act: Option<u32>,
    /// A level-change warp of the hero waits for its forced selector run ([`hero_level_warp`]).
    pub warp_pending: bool,
    pub phase: Phase,
    pub total: u32,
    pub remaining: u32,
    pub peak: u32,
    /// Integer intensity (attribute = / 256).
    pub intensity: u32,
    pub seed: Seed,
    /// Last sampled game tick and its rain-enabled act. Dry time does not age the machine.
    last_tick: Option<(u64, Option<u32>)>,
}
/// Town levels: placing the hero in one after an act change runs the forced type selector.
const TOWNS: [i64; 5] = [1, 40, 75, 103, 109];
impl Weather {
    pub fn new(seed: Seed) -> Self {
        Self {
            level_id: None,
            act5_type: None,
            weather_type: 0,
            locked: false,
            placed_act: None,
            warp_pending: false,
            phase: Phase::Clear,
            total: 0,
            remaining: 0,
            peak: 0,
            intensity: 0,
            seed,
            last_tick: None,
        }
    }
    /// Base duration of phase `i` in act `act` (0-based): the full phase x 3 in Act III (2) and Act V (4).
    pub fn base(i: usize, act: u32) -> u32 {
        if i == 2 && (act == 2 || act == 4) { BASE[2] * 3 } else { BASE[i] }
    }
    /// The type selector; `forced` takes the snow outcome in Act V.
    fn select_type(&mut self, forced: bool, act: u32) {
        if act != 4 {
            (self.locked, self.weather_type) = (false, 0);
            for _ in 0..3 {
                self.seed.step();
            }
            return;
        }
        for _ in 0..3 {
            self.seed.step();
        }
        let (threshold, lock) = match self.level_id {
            Some(109..=112) => (25, false),
            Some(120 | 121 | 137) => (0, true),
            _ => (0, false),
        };
        let c = self.seed.step() % 100;
        if c < threshold && !forced {
            (self.locked, self.weather_type) = (false, 0);
        } else {
            self.lock(lock);
            self.weather_type = 1;
        }
        self.act5_type = Some((c, self.weather_type));
    }
    fn lock(&mut self, on: bool) {
        self.locked = on;
        if on {
            self.phase = Phase::Full;
            self.full_entry();
        }
    }
    /// The full-entry level override.
    fn full_entry(&mut self) {
        let over = match self.level_id {
            Some(109..=112) => Some(32 + self.seed.step() % 56),
            Some(117) => Some(32 + self.seed.step() % 112),
            Some(120 | 121 | 137) => Some(256),
            _ => None,
        };
        if let Some(v) = over {
            (self.peak, self.intensity) = (v, v);
        } else {
            self.intensity = self.peak;
            if self.weather_type == 0 {
                self.seed.step();
            }
        }
    }
    /// The hero's placement: the forced selector at the first known level and in a town after an act change.
    fn place(&mut self, act: u32) {
        let Some(level) = self.level_id else { return };
        if self.placed_act == Some(act) {
            return;
        }
        let first = self.placed_act.is_none();
        self.placed_act = Some(act);
        if first || TOWNS.contains(&level) {
            self.select_type(true, act);
        }
    }
    /// The phase setter: refused while locked unless it is the full phase.
    fn enter(&mut self, p: Phase, act: u32) {
        if self.locked && p != Phase::Full {
            return;
        }
        self.phase = p;
        match p {
            Phase::Clear => self.intensity = 0,
            Phase::RampUp => {
                if type_port_on() {
                    self.select_type(false, act);
                } else {
                    for _ in 0..3 {
                        self.seed.step();
                    }
                    if act == 4 && act5_override_on() {
                        let c = self.seed.step() % 100;
                        let t = if matches!(self.level_id, Some(109..=112)) && c < 25 { 0 } else { 1 };
                        self.act5_type = Some((c, t));
                    }
                }
                self.peak = PEAK_MIN + self.seed.roll(PEAK_RANGE);
            }
            Phase::Full => {
                if type_port_on() {
                    self.full_entry();
                } else if act5_override_on() && matches!(self.level_id, Some(109..=112 | 117 | 120 | 121 | 137)) {
                    self.full_entry();
                } else {
                    self.intensity = self.peak;
                    if act != 4 {
                        self.seed.step();
                    }
                }
            }
            Phase::RampDown => {}
        }
    }
    /// The intensity of a step that runs phase `run`.
    fn apply(&mut self, run: Phase) {
        match run {
            Phase::RampUp if self.total > 0 => self.intensity = (self.total - self.remaining) * self.peak / self.total,
            Phase::RampDown if self.total > 0 => self.intensity = self.remaining * self.peak / self.total,
            _ => {}
        }
    }
    /// Advance to game tick `tick` and return its intensity. At a level-gate or act change,
    /// only the current tick is known to belong to the newly sampled conditions.
    pub fn update(&mut self, tick: u64, rain_level: bool, act: u32) -> f32 {
        if type_port_on() {
            self.place(act);
            if std::mem::take(&mut self.warp_pending) && warp_port_on() {
                self.select_type(true, act);
            }
        }
        if self.last_tick.is_some_and(|(last, _)| tick < last) {
            return self.value(rain_level);
        }
        let active_act = rain_level.then_some(act);
        let mut steps = match self.last_tick.replace((tick, active_act)) {
            Some((last, previous)) if last == tick || previous == active_act => tick - last,
            _ => 1,
        };
        if !rain_level || steps == 0 {
            return self.value(rain_level);
        }
        while steps > 0 {
            let mut run = self.phase;
            if self.remaining == 0 {
                let next = Phase::from_index(self.phase as u32 + 1);
                let d = Self::base(next as usize, act) + self.seed.roll(RANGE[next as usize]);
                (self.total, self.remaining) = (d, d);
                self.enter(next, act);
                run = next;
            }
            self.remaining -= 1;
            steps -= 1;
            self.apply(run);
            let advance = steps.min(u64::from(self.remaining));
            if advance > 0 {
                self.remaining -= advance as u32;
                steps -= advance;
                self.apply(self.phase);
            }
        }
        self.value(true)
    }
    pub fn value(&self, rain_level: bool) -> f32 {
        if rain_level { self.intensity as f32 * 0.00390625 } else { 0.0 }
    }
}

/// Off switch of the Act V type roll and level override (`0`: the peak in every level).
pub const ACT5_ENV: &str = "D2R_WEATHER_ACT5";
fn act5_override_on() -> bool {
    std::env::var(ACT5_ENV).map_or(true, |v| v.trim() != "0")
}
/// Off switch of the weather type outcome and the full-phase lock (`0`: Act V always snows, no lock).
pub const TYPE_ENV: &str = "D2R_WEATHER_TYPE";
fn type_port_on() -> bool {
    act5_override_on() && std::env::var(TYPE_ENV).map_or(true, |v| v.trim() != "0")
}

/// Off switch of the forced selector run at a level-change warp of the hero (`0`: no run at a warp).
pub const WARP_ENV: &str = "D2R_WEATHER_WARP";
fn warp_port_on() -> bool {
    std::env::var(WARP_ENV).map_or(true, |v| v.trim() != "0")
}

/// The hero's level-change warps reported by the client ([`hero_level_warp`]).
static WARPS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Client hook: a reassign message (0x15) of the own hero with flag bit 0 (the level-change warp). The forced type
/// selector runs at the first frame whose level under the hero is known and differs from the level at the warp,
/// else one second after the warp (a warp inside the level).
pub fn hero_level_warp() {
    WARPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// The warp watch of the scene hook: the last warp count seen, and a pending warp (level before it, streamer time).
#[derive(Default)]
struct WarpWatch {
    seen: u32,
    pending: Option<(Option<i64>, f64)>,
}
impl WarpWatch {
    /// Called once per frame with the level before this frame (`before`), the level now (`level`, None = unknown)
    /// and the streamer time; true when the forced selector should run now.
    fn frame(&mut self, count: u32, before: Option<i64>, level: Option<i64>, now: f64) -> bool {
        if count != self.seen {
            self.seen = count;
            self.pending = Some((before, now));
        }
        match self.pending {
            Some((from, at)) if level.is_some() && (level != from || now - at >= 1.0) => {
                self.pending = None;
                true
            }
            _ => false,
        }
    }
}

/// Off switch of the weather restart after a scene change ([`Rain::frame`]).
pub const RESTART_ENV: &str = "D2R_WEATHER_RESTART";
fn restart_on() -> bool {
    std::env::var(RESTART_ENV).map_or(true, |v| v.trim() != "0")
}

/// Signal of an intensity change (the dispatch rule): start when it leaves 0, stop when it reaches 0, changed otherwise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Signal {
    Start(f32),
    Changed(f32),
    Stop,
}
pub fn signal(old: f32, new: f32) -> Option<Signal> {
    if old == 0.0 && new > 0.0 {
        Some(Signal::Start(new))
    } else if new == 0.0 && old > 0.0 {
        Some(Signal::Stop)
    } else if new > 0.0 && new != old {
        Some(Signal::Changed(new))
    } else {
        None
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The rain player (viewer side). Evidence labels per item; see the module head for the machine.
// - Program: the start handler creates the weather entity of the type (STATIC). Acts I-IV always run type 0, so the
//   type-0 slot is the Acts I-IV program, `rain.particles`; type 1 is `snow.particles` (the slots themselves are
//   filled at run time).
// - Packing: packaging with the vis settings (HYPOTHESIS, as vis).
// - Anchor: the camera focus, owner pose following it (HYPOTHESIS: the rain entity's placement is UNRESOLVED; the
//   screen effect rule of vis is used).
// - Signals: start -> instance + `intensity`; changed -> `intensity`; stop -> removed at once (the HD stop handler's
//   fade or kill UNRESOLVED).
// - Clock: one machine step per 1/25 s of the streamer clock (HYPOTHESIS 25 Hz).
// - Seed: HOST POLICY, the map seed as the low word (the player unit seed's initial value UNRESOLVED).
// Switches: `D2R_RAIN=0` off; `D2R_RAIN_INTENSITY=<0..1>` holds the attribute at that value while the level
// has Rain = 1 (review only; not the game's clock).

use super::vis::focus;
use super::{inverse, translate, Catalogue, ParticleEffect, ParticleInstance, ParticleStreamer, M4};
use crate::prepared::packaging;
use d2r_assets::prepared::{self, Inputs, Outputs, Preparer};
use serde_json::{json, Value};
use std::path::Path;

/// Off switch (`0` / `off`).
pub const ENV: &str = "D2R_RAIN";
/// Review switch: a fixed attribute value in rain levels.
pub const INTENSITY_ENV: &str = "D2R_RAIN_INTENSITY";
/// Prepared cache entry of the weather programs.
pub const ENTRY: &str = "rain-weather";
/// The type-0 weather program (Acts I-IV rain).
pub const RAIN_PROGRAM: &str = "data/hd/vfx/particles/env/common/weather/rain.particles";
const RAIN_KEY: &str = "1130rain";
/// Act V snow weather program (`levels.txt` `Rain = 1`, `Act = 4`).
/// Original `snow.particles` binds with 12 layers, 0 unresolved functions, and the same `__a_intensity` float attribute.
/// Off: `D2R_SNOW=0` (falls back to rain-only as before).
pub const SNOW_ENV: &str = "D2R_SNOW";
pub const SNOW_PROGRAM: &str = "data/hd/vfx/particles/env/common/weather/snow.particles";
const SNOW_KEY: &str = "1130snow";
/// The program attribute the changed handler sets.
pub const INTENSITY_ATTR: &str = "__a_intensity";
/// Serial of the rain instances (above the vis range).
pub const RAIN_SERIAL_BASE: u64 = (1 << 39) + (1 << 32);
const NEVER_CULLED: f32 = 1.0e5;

pub fn on() -> bool {
    std::env::var(ENV).map_or(true, |v| v.trim() != "0" && v.trim() != "off")
}
pub fn snow_on() -> bool {
    std::env::var(SNOW_ENV).map_or(true, |v| v.trim() != "0" && v.trim() != "off")
}
pub fn weather_program_for_act(act: u32) -> &'static str {
    if act == 4 && snow_on() { SNOW_PROGRAM } else { RAIN_PROGRAM }
}
/// The program of the machine's weather type (type 1 snow); by act before the first placement.
pub fn weather_program(w: &Weather, act: u32) -> &'static str {
    if !type_port_on() || w.placed_act.is_none() {
        return weather_program_for_act(act);
    }
    if w.weather_type == 1 && snow_on() { SNOW_PROGRAM } else { RAIN_PROGRAM }
}
fn forced() -> Option<f32> {
    std::env::var(INTENSITY_ENV).ok().and_then(|v| v.trim().parse::<f32>().ok()).map(|v| v.clamp(0.0, 1.0))
}

/// levels.txt flags of one level: `Rain` and the 0-based `Act`.
#[derive(Clone, Debug, Default)]
pub struct Levels {
    rows: Vec<(i64, String, String, bool, u32)>,
}
impl Levels {
    pub fn parse(text: &[u8]) -> Self {
        let t = String::from_utf8_lossy(text);
        let mut lines = t.lines();
        let Some(head) = lines.next() else { return Self::default() };
        let cols: Vec<&str> = head.split('\t').collect();
        let col = |n: &str| cols.iter().position(|c| c.trim() == n);
        let (Some(name), Some(id), Some(act), Some(rain)) = (col("Name"), col("Id"), col("Act"), col("Rain")) else { return Self::default() };
        let level_name = col("LevelName");
        let rows = lines
            .filter_map(|l| {
                let f: Vec<&str> = l.split('\t').collect();
                let get = |i: usize| f.get(i).map_or("", |s| s.trim());
                let idv = get(id).parse::<i64>().ok()?;
                Some((idv, get(name).to_string(), level_name.map_or(String::new(), |i| get(i).to_string()), get(rain) == "1", get(act).parse().unwrap_or(0)))
            })
            .collect();
        Self { rows }
    }
    /// (Rain, Act) of a level given by its Name, LevelName, Id or command-line slug (`rogue-encampment`).
    pub fn flags(&self, level: &str) -> Option<(bool, u32)> {
        self.row(level).map(|r| (r.3, r.4))
    }
    /// The levels.txt `Id` of a level named as in [`Self::flags`].
    pub fn id(&self, level: &str) -> Option<i64> {
        self.row(level).map(|r| r.0)
    }
    fn row(&self, level: &str) -> Option<&(i64, String, String, bool, u32)> {
        let by_name = self.rows.iter().find(|r| r.1 == level || (!r.2.is_empty() && r.2 == level));
        let id = || level.trim().parse::<i64>().ok().or_else(|| d2r_map::generation::seed_world::level_ref(level).map(i64::from));
        by_name.or_else(|| id().and_then(|id| self.rows.iter().find(|r| r.0 == id)))
    }
}

/// The level under world (x, z) among joined plan levels (name, [offset x, offset z, size x, size z] in tiles of 10 HD
/// units, the sound rule), else `single` (a one-level run's `--level`).
pub fn level_at<'a>(levels: &'a [(String, [i64; 4])], single: Option<&'a str>, at: [f32; 3]) -> Option<&'a str> {
    let (tx, tz) = ((at[0] / 10.0).floor() as i64, (at[2] / 10.0).floor() as i64);
    if levels.is_empty() {
        return single.filter(|l| !l.contains('+'));
    }
    levels.iter().find(|(_, [ox, oz, sx, sz])| tx >= *ox && tx < ox + sx && tz >= *oz && tz < oz + sz).map(|(n, _)| n.as_str())
}

fn specs() -> Vec<packaging::EffectSpec> {
    use d2r_particles::pvm::{InstanceConfig, SeedPolicy, SlotRule};
    let mk = |key: &str, source: &str| packaging::EffectSpec {
        key: key.to_string(),
        source: source.to_string(),
        frames: 600,
        sim: InstanceConfig { seed: SeedPolicy::Reference, slot_rule: SlotRule::ReferenceAddsSlot, ..Default::default() },
        soft_ps: true,
        atlas_screen_aligned: true,
        lit: false,
        withhold_capsule_quads: false,
    };
    let mut out = vec![mk(RAIN_KEY, RAIN_PROGRAM)];
    if snow_on() {
        out.push(mk(SNOW_KEY, SNOW_PROGRAM));
    }
    out
}

/// The prepared entry of the weather programs (a refused program is listed in `rain-report.json`).
pub struct RainPrep;
impl Preparer for RainPrep {
    fn kind(&self) -> String {
        ENTRY.into()
    }
    fn params(&self) -> Vec<u8> {
        let mut tag = crate::prepared::packaging::pack_rev_tag(); // Native vector field / soft ribbon pair (empty when both are off)
        if snow_on() {
            tag.push_str(" snow");
        }
        tag.into_bytes()
    }
    fn version(&self) -> u32 {
        3 // 3: packaging DRAW_LIMIT (int12 meteor_indicator)
    }
    fn label(&self) -> String {
        "weather programs".into()
    }
    fn prepare(&self, input: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
        let s = packaging::Session::new(input, "rain")?;
        let mut report = Vec::new();
        let opts = packaging::PackOptions { soft_all_records: true, painted_meshes: true, axial_quads: true, ..Default::default() };
        for spec in specs() {
            input.stopped()?;
            match packaging::pack_with(&s, &spec, &opts, out) {
                Ok(n) => report.push(json!({"key": spec.key, "source": spec.source, "records": n})),
                Err(e) if e.0.contains(d2r_assets::stop::STOPPED) => return Err(e),
                Err(e) => report.push(json!({"key": spec.key, "source": spec.source, "refused": e.0})),
            }
        }
        s.write_textures(out)?;
        out.put("rain-report.json", serde_json::to_vec_pretty(&report).map_err(|e| d2r_assets::Error(e.to_string()))?)
    }
}

/// Bind `rain-weather` directly in memory via `direct` (eliminates
/// 3,614 loose files / ~119 MiB from `D2R_PREPARED_DIR`). Off: `D2R_RAIN_DIRECT_PVM=0`
/// (or `D2R_CAST_DIRECT_PVM=0`).
pub const DIRECT_PVM_ENV: &str = "D2R_RAIN_DIRECT_PVM";
pub fn direct_pvm_on() -> bool {
    crate::prepared::packaging::direct::direct_pvm_on()
        && std::env::var(DIRECT_PVM_ENV).map_or(true, |v| v.trim() != "0")
}

/// Adds the packed rain program to the start catalogue. Returns the console lines; a failure withholds only the rain.
pub fn extend_catalogue(cat: &mut Catalogue, repo: &Path) -> Vec<String> {
    let mut lines = Vec::new();
    if !on() {
        lines.push(format!("906 rain off ({ENV}=0)"));
        return lines;
    }
    if direct_pvm_on() {
        use crate::prepared::packaging::direct::{DirectSession, bind_direct_effect_in};
        let t0 = std::time::Instant::now();
        let legacy = repo.join(".local/extracted");
        let session = match DirectSession::shared(&legacy) {
            Ok(s) => s,
            Err(e) => return vec![format!("906 rain WITHHELD (direct session: {})", e.0)],
        };
        let opts = packaging::PackOptions { soft_all_records: true, painted_meshes: true, axial_quads: true, ..Default::default() };
        for spec in specs() {
            match bind_direct_effect_in(&session, &spec, &opts, None, "rain") {
                Ok(e) => {
                    let check = e
                        .direct_pvm
                        .as_ref()
                        .map(|d| d2r_particles::pvm::EffectInstance::new(d.program.clone(), spec.sim.clone()).map(|_| ()));
                    match check {
                        Some(Err(err)) => lines.push(format!("906 rain {} WITHHELD (direct: {})", spec.source, err.0)),
                        _ => {
                            lines.push(format!(
                                "906 rain {} loaded ({} template records, direct in {:.0} ms, 0 disk files; weather clock of the player's level, Rain = 1 levels; anchor camera focus HYPOTHESIS; {ENV}=0 off, {INTENSITY_ENV}=<0..1> review, {DIRECT_PVM_ENV}=0: prepared cache)",
                                spec.source,
                                e.records.len(),
                                t0.elapsed().as_secs_f64() * 1e3
                            ));
                            cat.effects.entry(spec.source.to_ascii_lowercase()).or_insert(e);
                        }
                    }
                }
                Err(e) => lines.push(format!("906 rain {} WITHHELD (direct: {})", spec.source, e.0)),
            }
        }
        return lines;
    }
    let entry = (|| -> Result<prepared::Entry, String> {
        let cache = prepared::Cache::from_env().map_err(|e| e.0)?.ok_or("preparation off (D2R_PREPARED=0)")?;
        let source = prepared::source_or(vec![repo.join(".local/extracted")]);
        cache.ensure(&RainPrep, source.as_ref()).map_err(|e| e.0)
    })();
    let entry = match entry {
        Ok(e) => e,
        Err(e) => return vec![format!("906 rain WITHHELD (prepared entry {ENTRY}: {e})")],
    };
    let report: Vec<Value> = match entry.read("rain-report.json").map_err(|e| e.0).and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string())) {
        Ok(r) => r,
        Err(e) => return vec![format!("906 rain WITHHELD (report: {e})")],
    };
    for r in &report {
        let (key, source) = (r["key"].as_str().unwrap_or(""), r["source"].as_str().unwrap_or(""));
        if let Some(why) = r["refused"].as_str() {
            lines.push(format!("906 rain {source} WITHHELD (pack: {why})"));
            continue;
        }
        match ParticleEffect::load(source, &entry.dir.join("bundles").join(format!("fx-{key}")), &entry.dir) {
            Ok(e) => {
                lines.push(format!("906 rain {source} loaded ({} records; weather clock of the player's level, Rain = 1 levels; anchor camera focus HYPOTHESIS; {ENV}=0 off, {INTENSITY_ENV}=<0..1> review)", e.records.len()));
                cat.effects.entry(source.to_ascii_lowercase()).or_insert(e);
            }
            Err(e) => lines.push(format!("906 rain {source} WITHHELD (bundle load: {e})")),
        }
    }
    lines
}

struct PlayingRain {
    serial: u64,
    program: &'static str,
    anchor: [f32; 3],
    eye: [f32; 3],
    now: f64,
    /// The streamer time of the last live line ([`LIVE_LOG_ENV`]).
    live_logged: f64,
}

/// A console line every 2 s while a weather instance plays: live particles per layer and the owner offset. Off: `0`.
pub const LIVE_LOG_ENV: &str = "D2R_WEATHER_LIVE_LOG";

/// The weather machine plus the one rain instance.
pub struct Rain {
    pub weather: Weather,
    value: f32,
    playing: Option<PlayingRain>,
    next: u64,
    refused: bool,
    pub started: u64,
    /// The phase of the last console line (one line per weather change, root 10:32).
    logged: Option<Phase>,
}
impl Rain {
    pub fn new(seed: Seed) -> Self {
        Self { weather: Weather::new(seed), value: 0.0, playing: None, next: 0, refused: false, started: 0, logged: None }
    }
    /// Once per frame before `ParticleStreamer::select`: `level` = (Rain, Act) of the player's level (None = unknown: no
    /// rain), `view` = this frame's view, `now` = the streamer clock (s). Returns console lines.
    pub fn frame(&mut self, s: &mut ParticleStreamer, level: Option<(bool, u32)>, view: &M4, now: f64) -> Vec<String> {
        let mut lines = Vec::new();
        let Ok(iv) = inverse(view) else { return lines };
        let focus = focus(&iv);
        let (rain, act) = level.unwrap_or((false, 0));
        let mut v = self.weather.update((now * STEP_HZ).floor() as u64, rain, act);
        if let Some(f) = forced() {
            v = if rain { f } else { 0.0 };
        }
        if self.playing.as_ref().is_some_and(|p| !s.instances.contains_key(&p.serial)) {
            self.playing = None;
            // An act load brings a new streamer without the instance; start the weather again on the next frame.
            if restart_on() {
                (self.value, self.logged, self.refused) = (0.0, None, false);
            }
        }
        let want_program = {
            let p = weather_program(&self.weather, act);
            if s.catalogue.effects.contains_key(p) { p } else { RAIN_PROGRAM }
        };
        // Switch weather program when transitioning between Act I-IV rain and Act V snow.
        if self.playing.as_ref().is_some_and(|p| p.program != want_program) {
            if let Some(p) = self.playing.take() {
                s.instances.remove(&p.serial);
                if let Some(n) = s.native.as_mut() {
                    n.stop(p.serial);
                }
            }
            self.value = 0.0;
            self.logged = None;
            self.refused = false;
        }
        match signal(self.value, v) {
            Some(Signal::Start(x)) if !self.refused => match self.start(s, want_program, focus, now, x) {
                Ok(()) => {
                    self.logged = Some(self.weather.phase);
                    let kind = if want_program == SNOW_PROGRAM { "snow" } else { "rain" };
                    lines.push(format!(
                        "906 rain: start ({kind}), intensity {x:.3} (phase {:?}, {} of {} steps left, level {:?}, type {}, Act V type roll {:?}, full-phase lock {}) at the camera focus ({:.1}, {:.1}, {:.1})",
                        self.weather.phase, self.weather.remaining, self.weather.total, self.weather.level_id, self.weather.weather_type, self.weather.act5_type, self.weather.locked, focus[0], focus[1], focus[2]
                    ))
                }
                Err(e) => {
                    self.refused = true;
                    lines.push(format!("906 rain WITHHELD ({e})"));
                }
            },
            Some(Signal::Changed(x)) => {
                self.set_intensity(s, x);
                // One line per phase change (the intensity changes every step of a ramp).
                if self.playing.is_some() && self.logged != Some(self.weather.phase) {
                    self.logged = Some(self.weather.phase);
                    lines.push(format!("906 rain: changed, intensity {x:.3} (phase {:?}, {} steps)", self.weather.phase, self.weather.total));
                }
            }
            Some(Signal::Stop) => {
                if let Some(p) = self.playing.take() {
                    s.instances.remove(&p.serial);
                    if let Some(n) = s.native.as_mut() {
                        n.stop(p.serial);
                    }
                    self.logged = None;
                    lines.push(format!("906 rain: stop, intensity 0 (phase {:?}; removed at once, fade or kill UNRESOLVED)", self.weather.phase));
                }
            }
            _ => {}
        }
        self.value = v;
        if let Some(p) = &mut self.playing {
            let dt = now - p.now;
            let velocity: [f32; 3] = if dt > 0.0 { std::array::from_fn(|j| ((focus[j] - p.eye[j]) as f64 / dt) as f32) } else { [0.0; 3] };
            if let Some(sim) = s.native.as_mut().and_then(|n| n.sims.get_mut(&p.serial)) {
                sim.inst.set_owner_pose(std::array::from_fn(|j| focus[j] - p.anchor[j]), [0.0, 0.0, 0.0, 1.0]);
                sim.inst.set_owner_velocity(velocity);
                if let Some(i) = s.instances.get_mut(&p.serial) {
                    i.world_bounds = never_culled(focus);
                }
                (p.eye, p.now) = (focus, now);
                if now - p.live_logged >= 2.0 && std::env::var(LIVE_LOG_ENV).map_or(true, |v| v.trim() != "0") {
                    p.live_logged = now;
                    let alive: Vec<usize> = (0..sim.inst.layer_count()).map(|l| sim.inst.alive(l)).collect();
                    let x = v;
                    lines.push(format!(
                        "906 rain live: {} alive per layer {alive:?} (total {}), intensity {x:.3}, owner offset ({:.0}, {:.0}, {:.0}), owner velocity ({:.0}, {:.0}, {:.0})",
                        p.program.rsplit('/').next().unwrap_or(p.program), alive.iter().sum::<usize>(),
                        focus[0] - p.anchor[0], focus[1] - p.anchor[1], focus[2] - p.anchor[2], velocity[0], velocity[1], velocity[2]
                    ));
                }
            }
        }
        lines
    }
    fn start(&mut self, s: &mut ParticleStreamer, key: &'static str, focus: [f32; 3], now: f64, x: f32) -> Result<(), String> {
        if !s.catalogue.effects.contains_key(key) {
            return Err(format!("{key} is not in the particle catalogue"));
        }
        let native = s.native.as_mut().ok_or("no native particle simulation attached")?;
        let serial = RAIN_SERIAL_BASE + self.next;
        self.next += 1;
        let source = if key == SNOW_PROGRAM { "rain weather type 1 (snow)" } else { "rain weather type 0" };
        let inst = ParticleInstance { serial, window: (i32::MIN, i32::MIN), key: key.to_string(), world: translate(focus), spawned: now, entity_id: serial, source: source.into(), owner: None, world_bounds: never_culled(focus) };
        native.start(&inst);
        let sim = native.sims.get_mut(&serial).ok_or("the native simulation refused it (see the native report)")?;
        sim.inst.set_host_float(INTENSITY_ATTR, x).map_err(|e| e.0)?;
        s.instances.insert(serial, inst);
        self.playing = Some(PlayingRain { serial, program: key, anchor: focus, eye: focus, now, live_logged: now });
        self.started += 1;
        Ok(())
    }
    fn set_intensity(&mut self, s: &mut ParticleStreamer, x: f32) {
        if let Some(p) = &self.playing {
            if let Some(sim) = s.native.as_mut().and_then(|n| n.sims.get_mut(&p.serial)) {
                let _ = sim.inst.set_host_float(INTENSITY_ATTR, x);
            }
        }
    }
    pub fn playing(&self) -> Option<u64> {
        self.playing.as_ref().map(|p| p.serial)
    }
}

fn never_culled(c: [f32; 3]) -> [f32; 6] {
    [c[0] - NEVER_CULLED, c[1] - NEVER_CULLED, c[2] - NEVER_CULLED, c[0] + NEVER_CULLED, c[1] + NEVER_CULLED, c[2] + NEVER_CULLED]
}

fn arg_value(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    let mut found = None;
    for (i, a) in args.iter().enumerate() {
        if a == name {
            found = args.get(i + 1).cloned();
        } else if let Some(v) = a.strip_prefix(&format!("{name}=")) {
            found = Some(v.to_owned());
        }
    }
    found
}

/// The open world's map seed ([`set_map_seed`]); without it the generator would start at (0, 0), a fixed point of
/// `lo * 0x6ac690c5 + hi`. `u64::MAX` = none.
static MAP_SEED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);
/// Off switch of [`MAP_SEED`] (`0`: the `--seed` argument only).
pub const MAP_SEED_ENV: &str = "D2R_WEATHER_MAP_SEED";

/// Called when the world host opens: the map seed the server reported seeds the weather generator.
pub fn set_map_seed(seed: u32) {
    MAP_SEED.store(u64::from(seed), std::sync::atomic::Ordering::Relaxed);
}
fn map_seed() -> Option<u32> {
    let on = std::env::var(MAP_SEED_ENV).map_or(true, |v| v.trim() != "0");
    let s = MAP_SEED.load(std::sync::atomic::Ordering::Relaxed);
    (on && s != u64::MAX).then_some(s as u32)
}

/// The scene hook: the level under the player (`player`, else the camera focus) among the joined plan levels, else
/// the one `--level` of the run; the seed is the run's `--seed`, else the open world's map seed
/// ([`set_map_seed`]), else 0.
pub fn frame_hook_at(s: &mut ParticleStreamer, player: Option<[f32; 3]>, plan_levels: &[(String, [i64; 4])], view: &M4, now: f64, repo: &Path) {
    if !on() {
        return;
    }
    let at = player.or_else(|| inverse(view).ok().map(|iv| focus(&iv))).unwrap_or([0.0; 3]);
    let single = arg_value("--level");
    let seed = arg_value("--seed").and_then(|v| v.trim().parse::<u32>().ok()).or_else(map_seed).unwrap_or(0);
    let level = level_at(plan_levels, single.as_deref(), at).map(str::to_string);
    frame_hook(s, level.as_deref(), seed, view, now, repo);
}

/// The viewer's per-frame hook (before `ParticleStreamer::select`): `level` = the player's level (Id, Name or LevelName),
/// `seed` = the map seed (HOST POLICY seed). Off with `D2R_RAIN=0`.
pub fn frame_hook(s: &mut ParticleStreamer, level: Option<&str>, seed: u32, view: &M4, now: f64, repo: &Path) {
    static STATE: std::sync::Mutex<Option<(Rain, Levels, Option<String>, WarpWatch)>> = std::sync::Mutex::new(None);
    if !on() {
        return;
    }
    let Ok(mut g) = STATE.lock() else { return };
    let (rain, levels, last, warps) = g.get_or_insert_with(|| {
        let text = d2r_assets::gamefiles::read_under(&repo.join(".local/extracted"), "data/global/excel/levels.txt").unwrap_or_default();
        println!("906 rain weather generator seed ({seed:#010x}, 0) (HOST POLICY: --seed, else the open world's map seed; {MAP_SEED_ENV}=0: --seed only)");
        let warps = WarpWatch { seen: WARPS.load(std::sync::atomic::Ordering::Relaxed), pending: None };
        (Rain::new(Seed { lo: seed, hi: 0 }), Levels::parse(&text), None, warps)
    });
    let flags = level.and_then(|l| levels.flags(l));
    let before = rain.weather.level_id;
    rain.weather.level_id = level.and_then(|l| levels.id(l));
    let known = flags.and(rain.weather.level_id);
    if warps.frame(WARPS.load(std::sync::atomic::Ordering::Relaxed), before, known, now) {
        rain.weather.warp_pending = true;
        println!("906 rain hero level-change warp: forced type selector on level {:?} ({WARP_ENV}=0 off)", rain.weather.level_id);
    }
    if level.map(str::to_string) != *last {
        let (r, a) = flags.map_or(("?".to_string(), "?".to_string()), |f| ((f.0 as u8).to_string(), f.1.to_string()));
        println!("906 rain player level {} -> levels.txt Rain {r} Act {a}", level.unwrap_or("none"));
        *last = level.map(str::to_string);
    }
    for l in rain.frame(s, flags, view, now) {
        println!("{l}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_step_enters_the_ramp_up_and_cycles_with_source_ranges() {
        let mut w = Weather::new(Seed { lo: 0x1234_5678, hi: 0x9abc });
        let mut sig = Vec::new();
        let mut old = 0.0;
        let mut spans: Vec<(Phase, u32)> = Vec::new();
        for t in 0..200_000u64 {
            let v = w.update(t, true, 0);
            if t == 0 {
                assert_eq!(w.phase, Phase::RampUp, "first step in a rain level enters the ramp up");
                assert!((32..256).contains(&w.peak));
            }
            if spans.last().map(|s| s.0) != Some(w.phase) {
                spans.push((w.phase, w.total));
            }
            if let Some(s) = signal(old, v) {
                sig.push((t, s));
            }
            old = v;
        }
        for (p, total) in &spans {
            let i = *p as usize;
            assert!((BASE[i]..BASE[i] + RANGE[i]).contains(total), "{p:?} {total}");
        }
        let order: Vec<u32> = spans.iter().map(|s| s.0 as u32).collect();
        assert!(order.windows(2).all(|w| w[1] == (w[0] + 1) % 4));
        // the first start comes inside the first ramp up (the first steps can still round to 0)
        assert!(matches!(sig[0], (t, Signal::Start(_)) if t < spans[0].1 as u64));
        assert!(sig.iter().any(|s| s.1 == Signal::Stop));
        println!("rain spans (phase, steps): {:?}", &spans[..spans.len().min(9)]);
    }

    #[test]
    fn intensity_ramps_linearly_and_holds_the_peak() {
        let mut w = Weather::new(Seed { lo: 7, hi: 11 });
        w.update(0, true, 0);
        let (total, peak) = (w.total, w.peak);
        assert_eq!(w.intensity, peak / total);
        for t in 1..total as u64 {
            w.update(t, true, 0);
        }
        assert_eq!(w.phase, Phase::RampUp);
        assert_eq!(w.intensity, peak);
        w.update(total as u64, true, 0);
        assert_eq!(w.phase, Phase::Full);
        assert_eq!(w.intensity, peak);
        assert_eq!(w.value(true), peak as f32 / 256.0);
    }

    #[test]
    fn no_step_outside_rain_levels_and_repeated_ticks() {
        let mut w = Weather::new(Seed { lo: 1, hi: 2 });
        assert_eq!(w.update(0, false, 0), 0.0);
        assert_eq!(w.phase, Phase::Clear);
        assert_eq!(w.remaining, 0);
        w.update(1, true, 0);
        let r = w.remaining;
        w.update(1, true, 0);
        w.update(0, true, 0);
        assert_eq!(w.remaining, r, "a tick not above the last one does not step");
        assert_eq!(w.update(2, false, 0), 0.0);
        assert_eq!(w.remaining, r, "the clock stops outside rain levels");
    }

    fn weather_state(weather: &Weather) -> (Phase, u32, u32, u32, u32, Seed) {
        (weather.phase, weather.total, weather.remaining, weather.peak, weather.intensity, weather.seed)
    }

    #[test]
    fn equal_elapsed_weather_at_15_30_60_and_150_fps() {
        let seed = Seed { lo: 7, hi: 11 };
        let mut reference = Weather::new(seed);
        for tick in 0..=100 {
            reference.update(tick, true, 0);
        }
        assert_eq!((reference.remaining, reference.intensity), (163, 28));
        for fps in [15, 30, 60, 150] {
            let mut w = Weather::new(seed);
            for frame in 0..=4 * fps {
                let seconds = f64::from(frame) / f64::from(fps);
                w.update((seconds * STEP_HZ).floor() as u64, true, 0);
            }
            assert_eq!(weather_state(&w), weather_state(&reference), "{fps} FPS");
            let held = w.value(true);
            for _ in 0..150 {
                assert_eq!(signal(held, w.update(100, true, 0)), None);
            }
            assert_eq!(weather_state(&w), weather_state(&reference), "paused redraw");
        }
    }

    #[test]
    fn dry_time_does_not_accrue_on_reentry() {
        let mut w = Weather::new(Seed { lo: 7, hi: 11 });
        w.update(0, true, 0);
        let wet = w.update(100, true, 0);
        let mut expected = w.clone();
        assert_eq!(signal(wet, w.update(100, false, 0)), Some(Signal::Stop));
        assert_eq!(w.update(900, false, 0), 0.);
        assert_eq!(weather_state(&w), weather_state(&expected));
        let resumed = w.update(1500, true, 0);
        assert_eq!(resumed, expected.update(101, true, 0));
        assert_eq!(signal(0., resumed), Some(Signal::Start(resumed)));
        assert_eq!(weather_state(&w), weather_state(&expected));
        assert_eq!(w.update(1505, true, 0), expected.update(106, true, 0));
        assert_eq!(weather_state(&w), weather_state(&expected));
    }

    #[test]
    fn skipped_phase_boundaries_preserve_the_sequential_seed_and_intensity() {
        let seed = Seed { lo: 7, hi: 11 };
        let mut skipped = Weather::new(seed);
        let mut reference = Weather::new(seed);
        // First observation can occur well after the map clock started.
        skipped.update(500, true, 2);
        reference.update(500, true, 2);
        let boundary = 500 + u64::from(skipped.total);
        let mut previous = 500;
        for target in [boundary - 1, boundary + 7, boundary + 35_000] {
            let before = reference.value(true);
            for tick in previous + 1..=target {
                reference.update(tick, true, 2);
            }
            let observed = skipped.update(target, true, 2);
            assert_eq!(signal(before, observed), signal(before, reference.value(true)));
            assert_eq!(weather_state(&skipped), weather_state(&reference));
            previous = target;
        }
    }

    #[test]
    fn levels_flags_by_id_and_names_and_plan_rects() {
        let txt = b"Name\tId\tPal\tAct\tRain\tLevelName\nAct 1 - Town\t1\t0\t0\t1\tRogue Encampment\nAct 1 - Cave 1\t8\t0\t0\t0\tDen of Evil\nAct 3 - Town\t75\t2\t2\t1\tKurast Docktown\n";
        let l = Levels::parse(txt);
        assert_eq!(l.flags("1"), Some((true, 0)));
        assert_eq!(l.flags("Act 1 - Town"), Some((true, 0)));
        assert_eq!(l.flags("Den of Evil"), Some((false, 0)));
        assert_eq!(l.flags("75"), Some((true, 2)));
        assert_eq!(l.flags("nope"), None);
        assert_eq!(l.flags("rogue-encampment"), Some((true, 0)));
        assert_eq!(l.flags("den-of-evil"), Some((false, 0)));
        let plan = vec![("Act 1 - Town".to_string(), [0, 0, 10, 10]), ("Act 1 - Wilderness 1".to_string(), [10, 0, 10, 10])];
        assert_eq!(level_at(&plan, None, [55.0, 0.0, 5.0]), Some("Act 1 - Town"));
        assert_eq!(level_at(&plan, None, [105.0, 0.0, 5.0]), Some("Act 1 - Wilderness 1"));
        assert_eq!(level_at(&plan, None, [500.0, 0.0, 5.0]), None);
        assert_eq!(level_at(&[], Some("1"), [0.0; 3]), Some("1"));
        assert_eq!(level_at(&[], Some("1+2"), [0.0; 3]), None);
    }

    /// Host test (D2R_GAME_FILES, D2R_VIS_CACHE as the vis host tests): packaging packs `rain.particles`, the
    /// catalogue loads it, and an instance started at intensity 0.25 and at 1.0 draws; prints the draws per frame and
    /// the native report (what the attribute changes is read from the counts).
    #[test]
    #[ignore = "installed game files (D2R_GAME_FILES, D2R_VIS_CACHE)"]
    fn rain_packs_starts_and_draws_by_intensity() {
        use super::super::{Catalogue, ParticleFrameStats, ParticleStreamer, M4};
        use d2r_assets::prepared;
        use std::collections::{BTreeMap, BTreeSet};
        d2r_assets::gamefiles::require();
        let dir = std::path::PathBuf::from(std::env::var("D2R_VIS_CACHE").expect("D2R_VIS_CACHE"));
        let cache = prepared::Cache::open(&dir, prepared::Mode::On).unwrap();
        let repo = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let t = std::time::Instant::now();
        let entry = cache.ensure(&RainPrep, prepared::source_or(vec![repo.join(".local/extracted")]).as_ref()).unwrap();
        eprintln!("rain entry in {:.1} s: {}", t.elapsed().as_secs_f64(), String::from_utf8_lossy(&entry.read("rain-report.json").unwrap()));
        // SAFETY: an ignored test run alone (`--test-threads 1`).
        unsafe { std::env::set_var("D2R_PREPARED_DIR", &dir) };
        let (n, fz, ys) = (1.0f32, 5000.0f32, 1.0 / (0.4f32).tan());
        let projection: M4 = [ys * 9. / 16., 0., 0., 0., 0., ys, 0., 0., 0., 0., fz / (fz - n), 1., 0., 0., -n * fz / (fz - n), 0.];
        let view = crate::map_viewer::look_to_original([0.0, 400.0, -300.0], [0.0, -std::f32::consts::FRAC_1_SQRT_2, std::f32::consts::FRAC_1_SQRT_2]);
        for x in [0.25f32, 1.0] {
            let mut cat = Catalogue { effects: BTreeMap::new() };
            for l in extend_catalogue(&mut cat, &repo) {
                eprintln!("{l}");
            }
            assert!(cat.effects.contains_key(RAIN_PROGRAM), "rain.particles is in the catalogue");
            let mut s = ParticleStreamer::new(std::sync::Arc::new(cat), BTreeMap::new()).unwrap();
            s.attach_native(super::super::native_particles::NativeConfig::new(&repo)).unwrap();
            let mut rain = Rain::new(Seed { lo: 1, hi: 0 });
            rain.start(&mut s, RAIN_PROGRAM, [0.0, 0.0, 100.0], 0.0, x).expect("start");
            let serial = rain.playing().unwrap();
            if let Some(sim) = s.native.as_ref().and_then(|n| n.sims.get(&serial)) {
                eprintln!("rain {INTENSITY_ATTR} native type {:?}", sim.inst.host_attribute_type(INTENSITY_ATTR));
            }
            let mut st = ParticleFrameStats::default();
            let mut per = Vec::new();
            for f in 0..600u32 {
                let now = f as f64 / 60.0;
                s.sync(&BTreeSet::new(), now, &mut st);
                let draws = s.select(now, &view, &projection, &mut st);
                per.push(draws.iter().filter(|d| d.instance == serial).count());
            }
            let total: usize = per.iter().sum();
            eprintln!("rain intensity {x}: draws per frame at 1/2/5/10 s {:?}, total {total}; native report {:?}", [per[59], per[119], per[299], per[599]], s.native_report().errors);
            assert!(total > 0, "the rain draws at intensity {x}");
        }
    }

    #[test]
    fn full_phase_tripled_in_act_iii_and_v() {
        assert_eq!(Weather::base(2, 0), 3000);
        assert_eq!(Weather::base(2, 2), 9000);
        assert_eq!(Weather::base(2, 4), 9000);
        assert_eq!(Weather::base(1, 2), 250);
    }

    #[test]
    fn seed_roll_mask_and_modulo() {
        let mut s = Seed { lo: 0xffff_ffff, hi: 0xffff_ffff };
        let r = 0xffff_ffffu64 * 0x6ac6_90c5 + 0xffff_ffff;
        assert_eq!(s.roll(256), (r as u32) & 255);
        assert_eq!(s.hi, (r >> 32) as u32);
        let mut t = Seed { lo: 5, hi: 0 };
        assert_eq!(t.roll(224), (5u64 * 0x6ac6_90c5) as u32 % 224);
        assert_eq!(Seed { lo: 5, hi: 0 }.roll(0), 0);
    }

    /// The seed (0, 0) is a fixed point (every roll 0, every peak 32); the map seed replaces it.
    #[test]
    fn zero_seed_is_a_fixed_point_and_the_map_seed_is_used() {
        let mut z = Seed { lo: 0, hi: 0 };
        assert!((0..100).all(|_| z.step() == 0));
        let mut w = Weather::new(Seed { lo: 0, hi: 0 });
        w.update(0, true, 4);
        assert_eq!((w.peak, w.total), (PEAK_MIN, BASE[1]));
        set_map_seed(343_523_175);
        if std::env::var(MAP_SEED_ENV).map_or(true, |v| v.trim() != "0") {
            assert_eq!(map_seed(), Some(343_523_175));
        }
        let mut w = Weather::new(Seed { lo: 343_523_175, hi: 0 });
        w.update(0, true, 4);
        assert_ne!(w.seed, Seed { lo: 0, hi: 0 });
    }

    /// Drives `w` in act 4 until the next update enters `p`; returns the tick of that update.
    fn until_entry(w: &mut Weather, p: Phase, mut t: u64) -> u64 {
        loop {
            w.update(t, true, 4);
            t += 1;
            if w.remaining == 0 && Phase::from_index(w.phase as u32 + 1) == p {
                return t;
            }
        }
    }

    /// The Act V ramp-up draws (three, the type roll, the peak) and the full-entry level override, replayed draw by
    /// draw on a copy of the seed.
    #[test]
    fn act5_type_roll_and_full_entry_level_override() {
        if !act5_override_on() {
            return;
        }
        for (level, range, fixed) in [(Some(111), Some(56), None), (Some(109), Some(56), None), (Some(117), Some(112), None), (Some(136), None, None), (None, None, None)] {
            let mut w = Weather::new(Seed { lo: 0x1234_5678, hi: 0x9abc });
            (w.level_id, w.placed_act) = (level, Some(4));
            // the first update enters the ramp up: duration roll, 3 legacy draws, the type roll, the peak
            let mut s = w.seed;
            let d = BASE[1] + s.roll(RANGE[1]);
            for _ in 0..3 {
                s.step();
            }
            let c = s.step() % 100;
            let peak = PEAK_MIN + s.roll(PEAK_RANGE);
            w.update(0, true, 4);
            assert_eq!((w.phase, w.total, w.peak, w.seed), (Phase::RampUp, d, peak, s), "level {level:?}");
            let t = if matches!(level, Some(109..=112)) && c < 25 { 0 } else { 1 };
            assert_eq!(w.act5_type, Some((c, t)));
            if type_port_on() {
                assert_eq!(w.weather_type, t, "level {level:?}");
            }
            // the full entry: duration roll, then the override
            let t1 = until_entry(&mut w, Phase::Full, 1);
            let mut s = w.seed;
            let d = Weather::base(2, 4) + s.roll(RANGE[2]);
            let want = match (range, fixed) {
                (Some(m), _) => PEAK_MIN + s.step() % m,
                (_, Some(v)) => v,
                _ => w.peak,
            };
            w.update(t1, true, 4);
            assert_eq!((w.phase, w.total, w.intensity, w.peak, w.seed), (Phase::Full, d, want, want, s), "level {level:?}");
            assert_eq!(w.value(true), want as f32 / 256.0);
        }
        // Acts I-IV are unchanged: three draws, the peak, and one draw at the full entry (rain)
        let mut w = Weather::new(Seed { lo: 7, hi: 11 });
        (w.level_id, w.placed_act) = (Some(111), Some(0));
        let mut s = w.seed;
        s.roll(RANGE[1]);
        for _ in 0..3 {
            s.step();
        }
        let peak = PEAK_MIN + s.roll(PEAK_RANGE);
        w.update(0, true, 0);
        assert_eq!((w.peak, w.seed, w.act5_type), (peak, s, None));
    }

    /// The ramp-up roll on 109..112 picks rain below 25 of 100 and snow otherwise; 117 and the other Act V levels
    /// always snow; Acts I-IV always rain.
    #[test]
    fn act5_type_outcome_selects_rain_or_snow() {
        if !type_port_on() || !snow_on() {
            return;
        }
        let mut seen = [0u32; 2];
        for lo in 1..400u32 {
            for (level, act) in [(111, 4), (117, 4), (2, 0)] {
                let mut w = Weather::new(Seed { lo: lo.wrapping_mul(0x9e37_79b9), hi: lo });
                (w.level_id, w.placed_act) = (Some(level), Some(act));
                w.update(0, true, act);
                let want = match (level, w.act5_type) {
                    (111, Some((c, _))) if c < 25 => 0,
                    (_, _) if act == 4 => 1,
                    _ => 0,
                };
                assert_eq!(w.weather_type, want, "level {level} seed {lo}");
                assert_eq!(weather_program(&w, act), if want == 1 { SNOW_PROGRAM } else { RAIN_PROGRAM });
                if level == 111 {
                    seen[want as usize] += 1;
                }
            }
        }
        assert!(seen[0] > 0 && seen[1] > seen[0], "both outcomes on 111, rain the rarer: {seen:?}");
    }

    /// The forced selector runs at the first known level and when an act change places the hero in a town, not at
    /// a level change inside the act or an act change into a non-town level.
    #[test]
    fn placement_runs_the_forced_selector() {
        if !type_port_on() {
            return;
        }
        let mut w = Weather::new(Seed { lo: 0x1234_5678, hi: 0x9abc });
        let mut s = w.seed;
        for _ in 0..4 {
            s.step();
        }
        w.level_id = Some(109);
        w.update(0, false, 4);
        assert_eq!((w.placed_act, w.weather_type, w.locked, w.seed), (Some(4), 1, false, s), "game start in Harrogath: snow");
        w.level_id = Some(111);
        w.update(1, false, 4);
        assert_eq!(w.seed, s, "a level change inside the act does not run it");
        for _ in 0..3 {
            s.step();
        }
        w.level_id = Some(1);
        w.update(2, false, 0);
        assert_eq!((w.placed_act, w.weather_type, w.seed), (Some(0), 0, s), "act change into the Rogue Encampment: rain");
        w.level_id = Some(110);
        w.update(3, false, 4);
        assert_eq!((w.placed_act, w.weather_type, w.seed), (Some(4), 0, s), "act change into a non-town level: unchanged");
        w.level_id = Some(109);
        w.update(4, false, 4);
        assert_eq!((w.weather_type, w.seed), (0, s), "the same act: no selector");
        assert_eq!(weather_program(&w, 4), RAIN_PROGRAM, "type 0 rains in Act V until the next selector run");
    }

    /// 120 / 121 / 137: the ramp-up entry locks the full phase. The same step still computes the ramp-up value (the
    /// phase it runs, about 0), full holds it; every later transition is refused, but its step computes the ramp-down
    /// value (d - 1) * peak / d, which full then holds. An act change into a town clears the lock.
    #[test]
    fn forced_full_lock_on_arreat_summit() {
        if !type_port_on() {
            return;
        }
        for level in [120, 121, 137] {
            let mut w = Weather::new(Seed { lo: 0x1234_5678, hi: 0x9abc });
            w.level_id = Some(109);
            w.update(0, true, 4);
            let t = until_entry(&mut w, Phase::Clear, 1);
            let t = until_entry(&mut w, Phase::RampUp, t);
            w.level_id = Some(level);
            let mut s = w.seed;
            let d = BASE[1] + s.roll(RANGE[1]);
            for _ in 0..3 {
                s.step();
            }
            let c = s.step() % 100;
            let peak = PEAK_MIN + s.roll(PEAK_RANGE);
            w.update(t, true, 4);
            assert_eq!((w.phase, w.locked, w.weather_type, w.act5_type), (Phase::Full, true, 1, Some((c, 1))), "{level}");
            assert_eq!((w.total, w.remaining, w.peak, w.intensity, w.seed), (d, d - 1, peak, peak / d, s), "{level}");
            let held = w.intensity;
            let mut t = t + 1;
            for _ in 1..d {
                w.update(t, true, 4);
                t += 1;
            }
            assert_eq!((w.phase, w.remaining, w.intensity), (Phase::Full, 0, held), "{level}: the full phase holds the value");
            for period in 0..3 {
                let mut s = w.seed;
                let d = BASE[3] + s.roll(RANGE[3]);
                w.update(t, true, 4);
                t += 1;
                assert_eq!((w.phase, w.total, w.intensity, w.seed), (Phase::Full, d, (d - 1) * peak / d, s), "{level} period {period}");
                for _ in 1..d {
                    w.update(t, true, 4);
                    t += 1;
                }
                assert_eq!((w.phase, w.remaining, w.intensity), (Phase::Full, 0, (d - 1) * peak / d), "{level} period {period} holds");
            }
            // a waypoint inside the act keeps the lock
            w.level_id = Some(109);
            w.update(t, true, 4);
            t += 1;
            assert!(w.locked && w.phase == Phase::Full);
            // an act change into a town clears it; the next transition is accepted
            w.level_id = Some(1);
            w.update(t, true, 0);
            t += 1;
            assert_eq!((w.locked, w.weather_type), (false, 0));
            while w.phase == Phase::Full {
                w.update(t, true, 0);
                t += 1;
            }
            assert_eq!(w.phase, Phase::RampDown);
        }
    }

    /// A level-change warp onto 120 / 121 / 137 runs the forced selector: the full phase is locked at once with the
    /// override's 256 from any phase, held for the phase's rest, then about (d - 1) * 256 / d at each refused
    /// transition. A warp onto another Act V level forces snow without the lock; outside Act V it clears both.
    #[test]
    fn level_warp_locks_the_summit_at_full_at_once() {
        if !type_port_on() || !warp_port_on() {
            return;
        }
        for level in [120, 121, 137] {
            for from in [Phase::Clear, Phase::RampUp, Phase::Full, Phase::RampDown] {
                let mut w = Weather::new(Seed { lo: 0x1234_5678, hi: 0x9abc });
                w.level_id = Some(117);
                w.update(0, true, 4);
                let mut t = until_entry(&mut w, from, 1);
                // two steps into the phase, then the warp (the arrival frame of the hero on the summit)
                for _ in 0..2 {
                    w.update(t, true, 4);
                    t += 1;
                }
                let left = w.remaining;
                assert!(left > 0, "{level} {from:?}");
                let mut s = w.seed;
                for _ in 0..3 {
                    s.step();
                }
                let c = s.step() % 100;
                w.level_id = Some(level);
                w.warp_pending = true;
                let v = w.update(t, true, 4);
                t += 1;
                assert!(!w.warp_pending);
                assert_eq!((w.phase, w.locked, w.weather_type, w.act5_type), (Phase::Full, true, 1, Some((c, 1))), "{level} {from:?}");
                assert_eq!((w.peak, w.intensity, w.remaining, w.seed), (256, 256, left - 1, s), "{level} {from:?}: no step draw");
                assert_eq!(v, 1.0, "{level} {from:?}: full at once");
                while w.remaining > 0 {
                    assert_eq!(w.update(t, true, 4), 1.0, "{level} {from:?}: held");
                    t += 1;
                }
                for period in 0..3 {
                    let mut s = w.seed;
                    let d = BASE[3] + s.roll(RANGE[3]);
                    w.update(t, true, 4);
                    t += 1;
                    assert_eq!((w.phase, w.total, w.intensity, w.seed), (Phase::Full, d, (d - 1) * 256 / d, s), "{level} {from:?} period {period}");
                    for _ in 1..d {
                        w.update(t, true, 4);
                        t += 1;
                    }
                    assert!(w.value(true) >= 253. / 256., "{level} {from:?} period {period}: about full");
                }
            }
        }
        // another Act V level: snow without the lock; Act I: rain, no lock
        let mut w = Weather::new(Seed { lo: 0x1234_5678, hi: 0x9abc });
        w.level_id = Some(110);
        w.update(0, true, 4);
        let mut t = until_entry(&mut w, Phase::Full, 1);
        for _ in 0..4 {
            w.level_id = Some(110);
            w.warp_pending = true;
            w.update(t, true, 4);
            t += 1;
            assert_eq!((w.locked, w.weather_type), (false, 1), "a forced run on 110 always snows");
        }
        w.level_id = Some(2);
        w.warp_pending = true;
        w.update(t, true, 0);
        assert_eq!((w.locked, w.weather_type), (false, 0));
    }

    /// The warp watch runs the forced selector once the level under the hero is known and differs from the level at
    /// the warp, or one second after a warp inside the level; an unknown level waits.
    #[test]
    fn warp_watch_waits_for_the_new_level() {
        let mut w = WarpWatch::default();
        assert!(!w.frame(0, Some(118), Some(118), 0.0), "no warp");
        assert!(!w.frame(1, Some(118), Some(118), 0.1), "the old level under the hero");
        assert!(!w.frame(1, Some(118), None, 0.2), "unknown level");
        assert!(w.frame(1, None, Some(120), 0.3), "the summit");
        assert!(!w.frame(1, Some(120), Some(120), 0.4), "once");
        assert!(!w.frame(2, Some(120), Some(120), 0.5));
        assert!(!w.frame(2, Some(120), Some(120), 1.4));
        assert!(w.frame(2, Some(120), Some(120), 1.5), "a warp inside the level: one second later");
    }

    #[test]
    fn act5_selects_snow_weather_program() {
        for act in 0..=3 {
            assert_eq!(weather_program_for_act(act), RAIN_PROGRAM, "act {act} must use rain");
        }
        assert_eq!(weather_program_for_act(4), SNOW_PROGRAM, "act 4 (Act V) must use snow");
    }

    /// Act V snow through the scene path at intensities 0.125, 0.34 and 1.0 (live particles, frames, draws selected),
    /// then an act load's new streamer: the weather starts again.
    #[test]
    #[ignore = "installed game files (D2R_GAME_FILES); CPU only"]
    fn snow_draws_through_the_scene_path_and_restarts_after_a_scene_change() {
        use super::super::{Catalogue, ParticleFrameStats, ParticleStreamer, M4};
        use std::collections::{BTreeMap, BTreeSet};
        d2r_assets::gamefiles::require();
        let repo = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let (n, fz, ys) = (1.0f32, 5000.0f32, 1.0 / (0.4f32).tan());
        let projection: M4 = [ys * 9. / 16., 0., 0., 0., 0., ys, 0., 0., 0., 0., fz / (fz - n), 1., 0., 0., -n * fz / (fz - n), 0.];
        let view = crate::map_viewer::look_to_original([2196.0, 400.0, 1196.0], [0.0, -std::f32::consts::FRAC_1_SQRT_2, std::f32::consts::FRAC_1_SQRT_2]);
        let streamer = || {
            let mut cat = Catalogue { effects: BTreeMap::new() };
            for l in extend_catalogue(&mut cat, &repo) {
                eprintln!("{l}");
            }
            let mut s = ParticleStreamer::new(std::sync::Arc::new(cat), BTreeMap::new()).unwrap();
            s.attach_native(super::super::native_particles::NativeConfig::new(&repo)).unwrap();
            s
        };
        for x in ["0.125", "0.34", "1.0"] {
            // SAFETY: an ignored test run alone (`--test-threads 1`).
            unsafe { std::env::set_var(INTENSITY_ENV, x) };
            let mut s = streamer();
            let mut rain = Rain::new(Seed { lo: 343_523_175, hi: 0 });
            let mut st = ParticleFrameStats::default();
            for f in 0..600u32 {
                let now = f as f64 / 60.0;
                for l in rain.frame(&mut s, Some((true, 4)), &view, now) {
                    if !l.contains(" live: ") {
                        eprintln!("{l}");
                    }
                }
                s.sync(&BTreeSet::new(), now, &mut st);
                let draws = s.select(now, &view, &projection, &mut st);
                if f % 120 != 119 {
                    continue;
                }
                let serial = rain.playing().expect("the snow plays");
                let nset = s.native.as_ref().unwrap();
                let (sim, eff) = (&nset.sims[&serial], &nset.effects[SNOW_PROGRAM]);
                let alive: Vec<usize> = (0..sim.inst.layer_count()).map(|l| sim.inst.alive(l)).collect();
                let frames = if eff.direct_pvm { eff.frames_indexed_with(&sim.inst, false).map(|v| v.len()).unwrap_or(0) } else { 0 };
                let mine = draws.iter().filter(|d| d.instance == serial).count();
                eprintln!(
                    "snow scene intensity {x} t {:.1} s: alive per layer {alive:?} (total {}), {frames} frames, {mine} draws selected (all {}), records {}",
                    now,
                    alive.iter().sum::<usize>(),
                    draws.len(),
                    eff.effect.records.len()
                );
                if f == 599 {
                    assert!(alive.iter().sum::<usize>() > 0, "intensity {x}: live snow particles");
                }
            }
        }
        // the act load: a new streamer without the instance
        unsafe { std::env::set_var(INTENSITY_ENV, "0.125") };
        let mut rain = Rain::new(Seed { lo: 343_523_175, hi: 0 });
        let mut a = streamer();
        let _ = rain.frame(&mut a, Some((true, 0)), &view, 0.0);
        let first = rain.playing().expect("the rain plays in the first scene");
        let mut b = streamer();
        let lines = rain.frame(&mut b, Some((true, 0)), &view, 1.0);
        let again = rain.playing();
        eprintln!("snow scene change: first {first:#x}, after {again:?}: {lines:?}");
        if restart_on() {
            assert!(again.is_some_and(|s| s != first && b.instances.contains_key(&s)), "the weather starts again in the new scene");
        }
    }

    /// Root 10:32 "why lower intensity draws more" (host, CPU): the rain program alone in the Rust PVM (probe camera, 60 Hz
    /// ticks), the live particles of each layer at 2 / 5 / 10 s for several held `intensity` values.
    #[test]
    #[ignore = "installed game files (D2R_ROOT/.local/extracted rain.particles); CPU only"]
    fn rain_alive_by_intensity() {
        use d2r_particles::pvm::{EffectInstance, EffectProgram, InstanceConfig};
        let root = std::path::PathBuf::from(std::env::var("D2R_ROOT").unwrap_or_else(|_| ".".into()));
        let bytes = std::fs::read(root.join(".local/extracted/data/hd/vfx/particles/env/common/weather/rain.particles")).expect("rain.particles");
        let program = std::sync::Arc::new(EffectProgram::bind(&bytes).expect("bind"));
        for x in [0.0625f32, 0.125, 0.25, 0.5, 0.75, 1.0] {
            let mut inst = EffectInstance::new(program.clone(), InstanceConfig { allow_reference_stubs: true, ..Default::default() }).expect("instance");
            inst.set_host_float(INTENSITY_ATTR, x).expect("intensity attribute");
            let mut rows = Vec::new();
            let (mut spawned5, mut alive_sum) = (Vec::new(), vec![0usize; 8]);
            for f in 1..=600 {
                inst.set_host_float(INTENSITY_ATTR, x).expect("intensity attribute");
                inst.tick_frame(1.0 / 60.0).expect("tick");
                if [120, 300, 600].contains(&f) {
                    rows.push((0..inst.layer_count()).map(|l| inst.alive(l)).collect::<Vec<_>>());
                }
                if f == 300 || f == 600 {
                    spawned5.push(inst.spawned_totals.clone());
                }
                if f > 300 {
                    for (l, a) in alive_sum.iter_mut().enumerate().take(inst.layer_count()) {
                        *a += inst.alive(l);
                    }
                }
            }
            eprintln!("rain alive by layer at intensity {x}: 2 s {:?}, 5 s {:?}, 10 s {:?}", rows[0], rows[1], rows[2]);
            // Little's law over 5..10 s: mean lifetime = mean alive / spawn rate.
            let rate: Vec<f64> = spawned5[1].iter().zip(&spawned5[0]).map(|(b, a)| (b - a) as f64 / 5.0).collect();
            let life: Vec<String> = rate.iter().zip(&alive_sum).map(|(r, a)| if *r > 0.0 { format!("{:.3}", *a as f64 / 300.0 / r) } else { "-".into() }).collect();
            let pool: Vec<usize> = inst.pools.iter().map(|p| p.particles.len()).collect();
            eprintln!("rain spawn/s by layer at intensity {x}: {rate:?}; mean life s {life:?}; pool slots {pool:?}");
        }
    }
}
