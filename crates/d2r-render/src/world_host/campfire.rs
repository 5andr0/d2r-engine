//! campfire: object modes the client changes without the player: the EnvEffect handler (period of day)
//! and the object client-function table keyed by objects.txt `ClientFn`. The Rogue Encampment bonfire
//! (ClientFn 14) is the first ported entry.
//!
//! SOURCE (STATIC, campfire):
//! * EnvEffect handler (generic, no per-class branch): an object with objects.txt `EnvEffect` 1 takes its mode
//!   from ONE input, the period of day of the client act environment (0 day, 1 dusk, 2 night, 3 dawn): period 0
//!   gives mode 0 (from mode 1 or 2 only), periods 1..3 give mode 1 (from mode 0 only); then the light takes
//!   `Lit[mode]` and the objects.txt colour. Weather is not an input (the handler reads no other value; the
//!   weather module writes no environment field, bounded scan of night).
//! * The handler runs for every object (a) when it appears, (b) at once when the environment tick changes the
//!   period (the all-objects re-check after the tick), (c) on each environment packet; and (d) the client
//!   function table entry 14 also calls it every 500 ticks of a 64-bit tick counter (milliseconds: HYPOTHESIS,
//!   strengthened by sibling client functions on the same counter using 1000 / 3000 / 10000 steps). No other
//!   entry in the 19-slot table calls the handler.
//! * EnvEffect 1 rows of objects.txt: RogueBonfire (ClientFn 14), AmbientSound (ClientFn 1, empty entry),
//!   ForestNight1/2 (ClientFn 0, no table entry). Only the bonfire has an HD program the viewer draws; the other
//!   three have no preset in objpreset.txt.
//! * The client writes the unit mode into the HD variable ObjectState. The installed `rogue_bonfire.particles`
//!   reacts itself (CPU, `bonfire_state` example): at state 0 the Operating flame layers 23..33 stop and die
//!   out (about 5 s), the flame light (layer 7, intensity about 5292 at height 3) goes to 0 and the program's own
//!   Neutral layers take over: the ember light (layer 12, intensity about 481 at height 1.5, same colour) and the
//!   quad layer 10 (alpha 0.2, size about 4); the decal layer 4 loses its size. Nothing is added here.
//! * Torso: the Neutral timeline shows render layer 1, the mesh the viewer already draws in both modes
//!   ; the material emissive gives the glowing coals.
//! * Sound: the only bonfire sound is the HD `AudioEmitterComponent` `object_bonfire_embers_loop_hd` on the VFX
//!   entity; no state carries an audioId, so the data does not switch it with the mode (sound told by file).
//! * Camp torches (RogueTorch1/2, EnvEffect 0, Lit0 19) burn in every period: the handler returns at once.
//!
//! `D2R_BONFIRE=off|on|rule` (default `rule`): force the bonfire to mode 0, mode 1, or follow the clock.
use d2r_map::environment::{GameClock, TimeOfDay};

/// Effect key (lower-case program path) of the RogueBonfire VFX entity.
pub const BONFIRE_PROGRAM: &str = "data/hd/vfx/particles/objects/env_wood/rogue_bonfire/rogue_bonfire.particles";
/// Period of day per day cycle in the viewer's slot order (dawn1, dawn2, day, dusk1, dusk2, night): field +4 of
/// the D2R classic cycle table (equal to D2MOO gNormalEnvironmentCycle).
pub const PERIOD_OF_CYCLE: [i32; 6] = [3, 3, 0, 1, 1, 2];

/// What the viewer does for one slot of the client function table (objects.txt `ClientFn`, 19 slots).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ClientFn {
    /// Slot 0 / empty entries: nothing runs.
    Empty,
    /// Calls the EnvEffect handler every `seconds` (entry 14).
    EnvPoll { seconds: f64 },
    /// Only the calls and timer interval were examined. The behavior remains unported.
    Unported(&'static str),
}
/// The client function table in slot order (SOURCE: 19 slots; entries 1 and 11 are one empty function).
pub const CLIENT_FNS: [ClientFn; 19] = [
    ClientFn::Empty,
    ClientFn::Empty,
    ClientFn::Unported("Ripple1-4: animation restart"),
    ClientFn::Unported("no objects.txt row"),
    ClientFn::Unported("BarPatronDrinker: frame/graphics update"),
    ClientFn::Unported("BarPatronGesturer: 10000-tick timer, frame/graphics update"),
    ClientFn::Unported("BarPatronTurner: 10000-tick timer, frame/graphics update"),
    ClientFn::Unported("SkeletonSpawnHell: 10000 / 3000-tick timers, frame/graphics update"),
    ClientFn::Unported("SevenTombsReceptacle"),
    ClientFn::Unported("ClientSmoke1: 1000-tick timer"),
    ClientFn::Unported("Bubbles2: 3000-tick timer, frame/graphics update"),
    ClientFn::Empty,
    ClientFn::Unported("AncientsAltar / ColossalAltar"),
    ClientFn::Unported("InvisibleAncient"),
    ClientFn::EnvPoll { seconds: 0.5 },
    ClientFn::Unported("AnyaYetAgain"),
    ClientFn::Unported("FinalPortal: graphics update and animation restart"),
    ClientFn::Unported("control / placement objects"),
    ClientFn::Unported("Keeper: 1000-tick timer"),
];
/// objects.txt rows with EnvEffect 1 that the viewer draws: (class, ClientFn, effect key of the HD program).
pub const ENV_EFFECT_OBJECTS: [(&str, usize, &str); 1] = [("RogueBonfire", 14, BONFIRE_PROGRAM)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Force {
    Rule,
    Off,
    On,
}
impl Force {
    pub fn parse(v: Option<&str>) -> Result<Self, String> {
        match v.map(str::trim) {
            None | Some("") | Some("rule") => Ok(Self::Rule),
            Some("off") | Some("0") => Ok(Self::Off),
            Some("on") | Some("1") => Ok(Self::On),
            Some(o) => Err(format!("D2R_BONFIRE={o}: expected off, on or rule")),
        }
    }
    pub fn from_env() -> Self {
        match Self::parse(std::env::var("D2R_BONFIRE").ok().as_deref()) {
            Ok(f) => f,
            Err(e) => {
                println!("906 campfire {e}; using rule");
                Self::Rule
            }
        }
    }
    /// The force applies to the bonfire only (the switch is named after it).
    fn for_class(self, class: &str) -> Self {
        if class == "RogueBonfire" { self } else { Self::Rule }
    }
}

/// The period of day of `clock` (environment field +4).
pub fn period(clock: &GameClock) -> i32 {
    PERIOD_OF_CYCLE[clock.cycle().0]
}
/// EnvEffect handler: period 1..3 -> mode 1 (Operating), period 0 -> mode 0 (Neutral).
pub fn mode_of_period(v: i32) -> u32 {
    u32::from((1..=3).contains(&v))
}
/// Mode of an EnvEffect object for `clock` under `force`.
pub fn mode(force: Force, clock: &GameClock) -> u32 {
    match force {
        Force::Rule => mode_of_period(period(clock)),
        Force::Off => 0,
        Force::On => 1,
    }
}
/// The environment clock the viewer starts with (`--clock-start`, else the allocated Act I start: day, tick 0).
pub fn start_clock(clock_start: Option<(TimeOfDay, f64)>) -> GameClock {
    clock_start.map_or_else(GameClock::allocated, |(t, f)| GameClock::at(t, f))
}
/// Mode of each drawn EnvEffect object when it appears (handler at spawn): (program, mode, console line).
pub fn initial(clock_start: Option<(TimeOfDay, f64)>) -> Vec<(&'static str, u32, String)> {
    let force = Force::from_env();
    let clock = start_clock(clock_start);
    ENV_EFFECT_OBJECTS
        .iter()
        .map(|(class, _, program)| {
            let f = force.for_class(class);
            let m = mode(f, &clock);
            (*program, m, describe(class, f, &clock, m))
        })
        .collect()
}
fn describe(class: &str, force: Force, clock: &GameClock, m: u32) -> String {
    let look = if m == 0 { "Neutral: out, embers and the ember light of the program's state-0 layers" } else { "Operating: burning" };
    match force {
        Force::Rule => format!("{class} SOURCE EnvEffect handler: period of day {} in cycle {} -> mode {m} ({look})", period(clock), TimeOfDay::ALL[clock.cycle().0].suffix()),
        Force::Off | Force::On => format!("{class} forced by D2R_BONFIRE -> mode {m} ({look})"),
    }
}

/// One drawn EnvEffect object's live state.
struct EnvObject {
    class: &'static str,
    program: &'static str,
    poll: Option<f64>,
    force: Force,
    mode: u32,
    since_poll: f64,
}
/// A mode change to apply: the object's program now takes `mode`.
pub struct Switch {
    pub class: &'static str,
    pub program: &'static str,
    pub mode: u32,
    pub line: String,
}

/// Live re-check state (one per scene): the all-objects re-check on a period change plus the client function
/// table timers.
pub struct EnvObjects {
    objects: Vec<EnvObject>,
    period: i32,
    pub switches: u64,
    pub last_line: String,
}
impl EnvObjects {
    pub fn new(clock_start: Option<(TimeOfDay, f64)>) -> Self {
        let force = Force::from_env();
        let clock = start_clock(clock_start);
        let objects: Vec<EnvObject> = ENV_EFFECT_OBJECTS
            .iter()
            .map(|(class, cf, program)| {
                let poll = match CLIENT_FNS[*cf] {
                    ClientFn::EnvPoll { seconds } => Some(seconds),
                    _ => None,
                };
                let f = force.for_class(class);
                EnvObject { class, program, poll, force: f, mode: mode(f, &clock), since_poll: 0.0 }
            })
            .collect();
        let mut last_line = String::new();
        for o in &objects {
            last_line = describe(o.class, o.force, &clock, o.mode);
            let poll = o.poll.map_or("no timer".to_string(), |s| format!("ClientFn timer every {s} s"));
            println!("906 campfire at appearance: {last_line}; re-check at each period change, {poll} (D2R_BONFIRE=off|on|rule, default rule)");
        }
        Self { objects, period: period(&clock), switches: 0, last_line }
    }
    /// One viewer frame of `dt` seconds after the environment clock advanced. Returns the objects whose mode
    /// changed: all at once on a period change (all-objects re-check after the tick), else at their own
    /// client-function timer.
    pub fn step(&mut self, clock: &GameClock, dt: f64) -> Vec<Switch> {
        let v = period(clock);
        let changed = v != self.period;
        self.period = v;
        let mut out = Vec::new();
        for o in &mut self.objects {
            let mut due = changed;
            if let Some(s) = o.poll {
                o.since_poll += dt;
                if o.since_poll >= s {
                    o.since_poll %= s;
                    due = true;
                }
            }
            if !due {
                continue;
            }
            let m = mode(o.force, clock);
            if m == o.mode {
                continue;
            }
            o.mode = m;
            self.switches += 1;
            self.last_line = describe(o.class, o.force, clock, m);
            out.push(Switch { class: o.class, program: o.program, mode: m, line: self.last_line.clone() });
        }
        out
    }
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn mode(&self, class: &str) -> Option<u32> {
        self.objects.iter().find(|o| o.class == class).map(|o| o.mode)
    }
    /// Console line after a switch was applied to `sims` running simulations.
    pub fn applied(&self, s: &Switch, sims: usize) {
        println!("906 campfire switch #{}: {} ({sims} running simulations; the program fades its own layers)", self.switches, s.line);
    }
    pub fn receipt(&self) -> serde_json::Value {
        let objects: Vec<_> = self.objects.iter().map(|o| serde_json::json!({"class": o.class, "force": format!("{:?}", o.force), "mode": o.mode})).collect();
        serde_json::json!({"objects": objects, "period": self.period, "switches": self.switches, "last": self.last_line})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TimeOfDay as T;
    fn scene(force: Force, clock: &GameClock) -> EnvObjects {
        let objects = vec![EnvObject { class: "RogueBonfire", program: BONFIRE_PROGRAM, poll: Some(0.5), force, mode: mode(force, clock), since_poll: 0.0 }];
        EnvObjects { objects, period: period(clock), switches: 0, last_line: String::new() }
    }
    #[test]
    fn mode_follows_the_period_of_day_only() {
        assert_eq!(PERIOD_OF_CYCLE.map(mode_of_period), [1, 1, 0, 1, 1, 1]);
        // Allocated Act I start: day slot, tick 0 -> out.
        assert_eq!(mode(Force::Rule, &GameClock::allocated()), 0);
        for (t, want) in T::ALL.iter().zip([1, 1, 0, 1, 1, 1]) {
            assert_eq!(mode(Force::Rule, &GameClock::at(*t, 0.5)), want, "{t:?}");
            assert_eq!(mode(Force::Off, &GameClock::at(*t, 0.5)), 0);
            assert_eq!(mode(Force::On, &GameClock::at(*t, 0.5)), 1);
        }
    }
    #[test]
    fn table_has_the_bonfire_as_entry_14_only() {
        assert_eq!(CLIENT_FNS[14], ClientFn::EnvPoll { seconds: 0.5 });
        assert_eq!(CLIENT_FNS.iter().filter(|c| matches!(c, ClientFn::EnvPoll { .. })).count(), 1);
        assert_eq!(ENV_EFFECT_OBJECTS[0].1, 14);
        assert_eq!(Force::On.for_class("AmbientSound"), Force::Rule);
    }
    #[test]
    fn env_values() {
        assert_eq!(Force::parse(None), Ok(Force::Rule));
        assert_eq!(Force::parse(Some("rule")), Ok(Force::Rule));
        assert_eq!(Force::parse(Some("off")), Ok(Force::Off));
        assert_eq!(Force::parse(Some("on")), Ok(Force::On));
        assert!(Force::parse(Some("night")).is_err());
    }
    #[test]
    fn lit_and_out_durations_of_the_source_clock() {
        // Source clock: 25 ticks/s, 128 ticks/degree, night x2. Lit 716.8 s, out 819.2 s (the user's 702 s
        // measurement: measurement error on the user's side, human statement 2026-11-21 22:50).
        let mut clock = GameClock::at(T::Dusk1, 0.0);
        let mut b = scene(Force::Rule, &clock);
        let mut t = 0.0;
        let dt = 1. / 60.;
        let mut times = Vec::new();
        while times.len() < 2 && t < 4000.0 {
            clock.advance(dt);
            t += dt;
            for s in b.step(&clock, dt) {
                times.push((t, s.mode));
            }
        }
        assert_eq!(times.iter().map(|x| x.1).collect::<Vec<_>>(), [0, 1]);
        assert!((times[0].0 - 716.8).abs() < 0.1, "lit {}", times[0].0);
        assert!((times[1].0 - times[0].0 - 819.2).abs() < 0.1, "out {}", times[1].0 - times[0].0);
    }
    #[test]
    fn switch_at_the_crossings_and_forced_never() {
        let mut clock = GameClock::at(T::Dawn2, 0.999);
        let mut b = scene(Force::Rule, &clock);
        assert_eq!(b.mode("RogueBonfire"), Some(1));
        let mut got = None;
        for _ in 0..20_000 {
            clock.advance(1. / 60.);
            if let Some(s) = b.step(&clock, 1. / 60.).pop() {
                got = Some((s.mode, clock.cycle().0));
                break;
            }
        }
        assert_eq!(got, Some((0, T::Day as usize)));
        let mut b = scene(Force::Off, &GameClock::at(T::Day, 0.5));
        assert!(b.step(&GameClock::at(T::Night, 0.5), 1.0).is_empty());
    }
    /// CPU probe (D2R_GAME_FILES + prepared cache): the bonfire records of layers 5 (flame card), 6 (lit smoke) and
    /// 10 (off smoke) run natively at ObjectState 0 and 1 under several camera positions: packaged alpha, scale,
    /// plane5 axes, lit flag, and whether the exporter draws the quad or skips it as zero-area.
    #[test]
    #[ignore = "CPU probe: reads the installed program and prepares the camp entry"]
    fn probe_bonfire_smoke_records() {
        use d2r_particles::pvm::{EffectInstance, InstanceConfig, SeedPolicy, SlotRule};
        use crate::map_particles::{ParticleEffect, native_particles::NativeEffect};
        d2r_assets::gamefiles::require();
        let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let cache = d2r_assets::prepared::Cache::from_env().unwrap().expect("D2R_PREPARED on");
        let lit = std::env::var("CAMPFIRE_PROBE_LIT").map_or(true, |v| v != "0");
        let entry = cache.ensure(&crate::world_host::camp::fx::CampFire(lit), d2r_assets::prepared::source_or(vec![repo.join(".local/extracted")]).as_ref()).unwrap();
        let bundle = entry.dir.join("bundles").join("fx-1137bonfire");
        let e = ParticleEffect::load(BONFIRE_PROGRAM, &bundle, &entry.dir).unwrap();
        let ne = NativeEffect::load(&d2r_assets::gamefiles::root_or(repo.join(".local/extracted")), e.clone()).unwrap();
        let f32s = |b: &[u8], o: usize, n: usize| (0..n).map(|i| f32::from_le_bytes(b[o + i * 4..o + i * 4 + 4].try_into().unwrap())).collect::<Vec<_>>();
        let id: [f32; 16] = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];
        for camera in [[3.0f32, 2.0, -8.0], [-14.0, 12.0, -14.0], [14.0, 12.0, 14.0]] {
            for state in [0, 1] {
                let cfg = InstanceConfig { seed: SeedPolicy::Native { root_word: 0 }, slot_rule: SlotRule::Native, owner_q: Some([0.0, 0.3826834, 0.0, 0.9238795]), object_state: Some(state), camera_position: camera, ..Default::default() };
                let mut inst = EffectInstance::new(ne.program.clone(), cfg).unwrap();
                for _ in 0..240 {
                    inst.tick_frame(1.0 / 60.0).unwrap();
                }
                let frames = ne.frames(&inst).unwrap();
                for (i, (c, fr)) in ne.configs.iter().zip(&frames).enumerate() {
                    if ![5, 6, 10].contains(&c.layer) {
                        continue;
                    }
                    let rec = &e.records[i];
                    let s = &fr.sample[..];
                    let drawn = match crate::map_particles::export_frame_at(rec, fr, &id, &id, &id, [1920, 1080]) {
                        Ok(_) => "drawn".to_string(),
                        Err(err) => format!("{err}"),
                    };
                    println!(
                        "camera {camera:?} state {state} record {i} part {} layer {} renderer {} particle {} lit {} additive {} alive-flag {:?} pos {:?} scale {:?} colour {:?} plane5 {:?} side {:?} -> {drawn}",
                        rec.part, c.layer, c.renderer, c.particle, rec.files.contains_key("source-lit.d12"), rec.additive, &s[304..308], f32s(s, 0, 3), f32s(s, 16, 3), f32s(s, 48 + 64, 4),
                        fr.side.get("source-plane5.d12").map(|b| f32s(b, 0, 7)), fr.side.keys().collect::<Vec<_>>()
                    );
                }
            }
        }
    }
}
