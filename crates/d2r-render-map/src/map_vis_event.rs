//! Visual event layer of the streamed map environment.
//!
//! Holds the parsed `vis_event_map.json`, the one event slot and its fade, and pushes
//! the event's profile after the time-of-day and box contexts of
//! [`crate::map_environment::MapEnvironment`] and of the atmosphere blend. See
//! `d2r_map::vis_event` for the sources and the arithmetic.
//!
//! HOST POLICY: the game starts `Desecrated` for a terrorized level and the other three
//! events from quest state. Neither trigger is ported; the viewer starts and stops an
//! event from `--vis-event <name>` and a key. `D2R_NIGHT=0` turns the layer off
//! (no event can start; the environment equals the build before the layer).
use d2r_map::environment::{self as env, Biome, Context, EnvironmentData};
use d2r_map::vis_event::{self as ve, VisEvent, VisEventMap, VisEventState};
use std::path::Path;

pub const OFF_SWITCH: &str = "D2R_NIGHT";

pub struct VisEventLayer {
    pub map: Option<VisEventMap>,
    pub state: VisEventState,
    /// Event and push weight of the last [`Self::step`].
    weight: Option<(VisEvent, f32)>,
    /// Load notes (missing map or profile), printed once by the host.
    pub notes: Vec<String>,
    disabled: bool,
}
impl Default for VisEventLayer {
    fn default() -> Self {
        Self { map: None, state: VisEventState::default(), weight: None, notes: vec![], disabled: std::env::var(OFF_SWITCH).is_ok_and(|v| v == "0") }
    }
}
impl VisEventLayer {
    pub fn disabled(&self) -> bool {
        self.disabled
    }
    /// Load the map (once) and the event profiles of every biome in `data`. Called after
    /// each biome load of the environment; a missing file only makes that event unavailable.
    pub fn load(&mut self, root: &Path, data: &mut EnvironmentData) {
        if self.disabled {
            return;
        }
        let mut read = env::file_reader(root.join(crate::map_environment::EXTRACTED_DATA));
        for n in ve::load(data, &mut self.map, &mut read) {
            if !self.notes.contains(&n) {
                eprintln!("night: {n}");
                self.notes.push(n);
            }
        }
    }
    /// Start `event` (original start arithmetic). False when the layer is off, the map is
    /// missing or the event is already active.
    pub fn start(&mut self, event: VisEvent, instant: bool) -> bool {
        match (&self.map, self.disabled) {
            (Some(m), false) => self.state.start(m, event, instant),
            _ => false,
        }
    }
    pub fn stop(&mut self, event: VisEvent, instant: bool) -> bool {
        match &self.map {
            Some(m) => self.state.stop(m, event, instant),
            None => false,
        }
    }
    /// Start `event` when it is not the active one, else stop it. Returns the new active state.
    pub fn toggle(&mut self, event: VisEvent) -> bool {
        if self.state.active_event() == Some(event) {
            self.stop(event, false);
            false
        } else {
            self.start(event, false)
        }
    }
    /// Advance the fade by `dt` seconds (once per environment update).
    pub fn step(&mut self, dt: f64) {
        self.weight = match &self.map {
            Some(m) => self.state.step(m, dt as f32),
            None => None,
        };
    }
    /// Push the event context of the last step after the other contexts of `biome`.
    pub fn push(&self, ctx: &mut Vec<Context>, data: &EnvironmentData, biome: &Biome) -> bool {
        match (&self.map, self.weight) {
            (Some(m), Some((event, w))) => ve::push(ctx, data, m, biome, event, w),
            _ => false,
        }
    }
    /// Event, push weight and "active" (fading in or held) of the last step.
    pub fn status(&self) -> Option<(VisEvent, f32, bool)> {
        let (event, w) = self.weight?;
        Some((event, w, self.state.active_event() == Some(event)))
    }
    /// One HUD line while an event is in the blend.
    pub fn hud_line(&self) -> Option<String> {
        let (event, w, active) = self.status()?;
        Some(format!("vis event {} {:.0} % ({})", event.key(), w * 100., if active { "on: no day/night cycle" } else { "fading out" }))
    }
    pub fn receipt(&self) -> serde_json::Value {
        serde_json::json!({
            "off_switch": OFF_SWITCH, "disabled": self.disabled,
            "map_sha256": self.map.as_ref().map(|m| m.sha256.clone()),
            "events": self.map.as_ref().map(|m| m.events.iter().map(|(e, d)| serde_json::json!({"event": e, "in_seconds": d.in_seconds, "out_seconds": d.out_seconds, "single": d.single, "biomes": d.per_biome.len()})).collect::<Vec<_>>()),
            "state": self.state, "notes": self.notes,
            "trigger": "HOST POLICY: --vis-event and a key; the game-side triggers are not ported",
        })
    }
}
