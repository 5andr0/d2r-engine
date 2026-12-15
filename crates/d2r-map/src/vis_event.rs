//! Visual event layer of the environment blend.
//!
//! SOURCE (game data): `data/hd/env/weather/vis_event_map.json` names four events.
//! `DenOfEvil`, `DiabloAppeared` and `TaintedSun` carry one visual profile each;
//! `Desecrated` (the Terror Zone look) carries one profile per biome, keyed by the
//! biome JSON `name` (for example file `act1_catacombs.json`, name `act1_catacomb`).
//!
//! STATIC (original blend routine): after the time-of-day
//! contexts and the visual boxes, the active event's profile is pushed as a non-box
//! context with a fade weight, through the same lerp push as every other context
//! ([`crate::environment::push_context`]). At weight 1 it replaces the whole
//! day/night blend: a level under an event has no day/night cycle.
//!
//! The fade arithmetic below follows the original start, stop and per-frame code
//! (STATIC). What triggers an event in the game (level is terrorized,
//! quest state) is not ported: the host decides when to start or stop one
//! (HOST POLICY).
use crate::environment::{self as env, Biome, Context, EnvironmentData};
use serde::Serialize;
use std::collections::BTreeMap;

pub const VIS_EVENT_MAP: &str = "data/hd/env/weather/vis_event_map.json";

/// Event ids in the order the original loader registers the names (0..3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum VisEvent {
    DenOfEvil,
    DiabloAppeared,
    TaintedSun,
    Desecrated,
}
impl VisEvent {
    pub const ALL: [VisEvent; 4] = [VisEvent::DenOfEvil, VisEvent::DiabloAppeared, VisEvent::TaintedSun, VisEvent::Desecrated];
    /// Key of the event in `vis_event_map.json`.
    pub fn key(self) -> &'static str {
        match self {
            VisEvent::DenOfEvil => "DenOfEvil",
            VisEvent::DiabloAppeared => "DiabloAppeared",
            VisEvent::TaintedSun => "TaintedSun",
            VisEvent::Desecrated => "Desecrated",
        }
    }
    /// Case-insensitive name as the viewer takes it (`--vis-event desecrated`).
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.key().eq_ignore_ascii_case(s))
    }
}

/// One event definition: fade times in seconds and its profile, single or per biome name.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EventDefinition {
    pub in_seconds: f32,
    pub out_seconds: f32,
    /// `VisualDataEventDefinition.definition`.
    pub single: Option<String>,
    /// `VisualDataBiomeEventDefinition.definitions`: biome name -> profile.
    pub per_biome: BTreeMap<String, String>,
}
impl EventDefinition {
    /// The original resolver: a biome event looks the active biome's name up, any
    /// other event returns its one profile.
    pub fn profile_for(&self, biome_name: &str) -> Option<&str> {
        match &self.single {
            Some(p) => Some(p.as_str()),
            None => self.per_biome.get(biome_name).map(String::as_str),
        }
    }
}

/// Parsed `vis_event_map.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct VisEventMap {
    pub sha256: String,
    pub events: BTreeMap<VisEvent, EventDefinition>,
}
impl VisEventMap {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let v: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| format!("vis event map: {e}"))?;
        if v["type"] != "VisualDataEventMap" {
            return Err("vis event map: type is not VisualDataEventMap".into());
        }
        let mut events = BTreeMap::new();
        for e in VisEvent::ALL {
            let d = &v[e.key()];
            if d.is_null() {
                continue;
            }
            let time = |k: &str| d[k].as_f64().filter(|t| t.is_finite() && *t >= 0.).map(|t| t as f32).ok_or_else(|| format!("vis event map: {} {k}", e.key()));
            let (in_seconds, out_seconds) = (time("inTransitionTime")?, time("outTransitionTime")?);
            let def = match d["type"].as_str() {
                Some("VisualDataEventDefinition") => EventDefinition {
                    in_seconds,
                    out_seconds,
                    single: Some(d["definition"].as_str().ok_or_else(|| format!("vis event map: {} definition", e.key()))?.to_string()),
                    per_biome: BTreeMap::new(),
                },
                Some("VisualDataBiomeEventDefinition") => {
                    let mut per_biome = BTreeMap::new();
                    for (biome, b) in d["definitions"].as_object().ok_or_else(|| format!("vis event map: {} definitions", e.key()))? {
                        per_biome.insert(biome.clone(), b["definition"].as_str().ok_or_else(|| format!("vis event map: {} {biome}", e.key()))?.to_string());
                    }
                    EventDefinition { in_seconds, out_seconds, single: None, per_biome }
                }
                other => return Err(format!("vis event map: {} has unknown type {other:?}", e.key())),
            };
            events.insert(e, def);
        }
        Ok(Self { sha256: env::sha256_hex(bytes), events })
    }
    /// Profile of `event` for the biome with JSON name `biome_name`.
    pub fn profile_for(&self, event: VisEvent, biome_name: &str) -> Option<&str> {
        self.events.get(&event)?.profile_for(biome_name)
    }
}

/// The one event slot of the environment (the original keeps a single pointer).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Slot {
    pub event: VisEvent,
    /// Fading in or held (true) against fading out (false).
    pub active: bool,
    /// Seconds left of the running fade.
    pub remaining: f32,
}

/// Fade state of the event layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct VisEventState {
    pub slot: Option<Slot>,
}
impl VisEventState {
    /// The event that is fading in or held.
    pub fn active_event(&self) -> Option<VisEvent> {
        self.slot.filter(|s| s.active).map(|s| s.event)
    }
    /// Original start: nothing if `event` is already the active one. Otherwise the new
    /// fade lasts the event's in time, shortened by the time the replaced slot still had
    /// left: `max(0, in - old.remaining)`; `instant` sets it to 0.
    pub fn start(&mut self, map: &VisEventMap, event: VisEvent, instant: bool) -> bool {
        if self.active_event() == Some(event) {
            return false;
        }
        let Some(def) = map.events.get(&event) else { return false };
        let mut remaining = def.in_seconds;
        if let Some(old) = self.slot {
            remaining = (def.in_seconds - old.remaining).max(0.);
        }
        self.slot = Some(Slot { event, active: true, remaining: if instant { 0. } else { remaining } });
        true
    }
    /// Original stop: only for the active event. The fade out lasts
    /// `max(0, out - remaining)`; `instant` sets it to 0.
    pub fn stop(&mut self, map: &VisEventMap, event: VisEvent, instant: bool) -> bool {
        if self.active_event() != Some(event) {
            return false;
        }
        let (Some(def), Some(slot)) = (map.events.get(&event), self.slot.as_mut()) else { return false };
        slot.active = false;
        slot.remaining = if instant { 0. } else { (def.out_seconds - slot.remaining).max(0.) };
        true
    }
    /// Original per-frame step: `remaining = max(remaining - dt, 0)`. Returns the event
    /// and its push weight: 1 when the fade is over and the event is active,
    /// `(in - remaining) / in` while fading in, `remaining / out` while fading out. A
    /// finished fade out clears the slot and returns None.
    pub fn step(&mut self, map: &VisEventMap, dt: f32) -> Option<(VisEvent, f32)> {
        let slot = self.slot.as_mut()?;
        let def = map.events.get(&slot.event)?;
        let dt = if dt.is_finite() { dt.max(0.) } else { 0. };
        slot.remaining = (slot.remaining - dt).max(0.);
        if slot.remaining <= 0. {
            if slot.active {
                return Some((slot.event, 1.));
            }
            self.slot = None;
            return None;
        }
        let w = if slot.active { (def.in_seconds - slot.remaining) / def.in_seconds } else { slot.remaining / def.out_seconds };
        Some((slot.event, w))
    }
}

/// Load the map and, for every biome in `data`, the profiles its events resolve to.
/// A missing map or profile is reported in the returned notes and leaves that event
/// unavailable for that biome; nothing else changes.
pub fn load(data: &mut EnvironmentData, map: &mut Option<VisEventMap>, read: &mut dyn FnMut(&str) -> env::Result<Vec<u8>>) -> Vec<String> {
    let mut notes = vec![];
    if map.is_none() {
        match read(VIS_EVENT_MAP).map_err(|e| format!("{e:?}")).and_then(|b| VisEventMap::parse(&b)) {
            Ok(m) => *map = Some(m),
            Err(e) => {
                notes.push(format!("vis event map not loaded ({e}); visual events are unavailable"));
                return notes;
            }
        }
    }
    let m = map.as_ref().unwrap();
    let names: Vec<String> = data.biomes.values().map(|b| b.name.clone()).collect();
    for event in VisEvent::ALL {
        for name in &names {
            let Some(p) = m.profile_for(event, name) else { continue };
            if data.profiles.contains_key(p) {
                continue;
            }
            if let Err(e) = data.load_profile(p, read) {
                notes.push(format!("vis event {} profile {p} not loaded ({e:?}); the event is unavailable in biome {name}", event.key()));
            }
        }
    }
    notes
}

/// Push the event context after the time-of-day and box contexts (non-box push).
/// Returns false when the event has no loaded profile for `biome` (nothing pushed,
/// as the original skips an unresolved definition).
pub fn push(ctx: &mut Vec<Context>, data: &EnvironmentData, map: &VisEventMap, biome: &Biome, event: VisEvent, weight: f32) -> bool {
    match map.profile_for(event, &biome.name) {
        Some(p) if data.profiles.contains_key(p) => {
            env::push_context(ctx, p, weight as f64, false);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
#[path = "vis_event_tests.rs"]
mod tests;
