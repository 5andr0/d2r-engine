//! Per-unit mesh render-layer state driven by the HD timeline visibility events of a unit's clips
//! (`animation/combined.timelines`: `SetSingleMeshLayerVisibility` and `SetMeshLayerVisibility`).
//!
//! Each model starts from its `ModelDefinitionComponent.visibleLayers`; a mesh draws while its `render_layer` overlaps
//! the model's current mask. The events of the drawn clip fire as the clip time passes them and the result stays on
//! the unit across clips (a later clip only changes what its own events change). A single-layer event with a
//! positive `duration` is a window inside its clip play: the layer returns at `timestamp + duration` of the same play,
//! or when that play ends first. Durations 0 and -1 are persistent. Layer bit 30 (the VFX shell models) is never
//! shown by an event.
//! `SwitchSubMeshMaterialSet` is not handled here.

use serde_json::Value;
use std::collections::HashMap;

/// The VFX shell layer (never shown by a timeline event here).
pub const VFX_SHELL_LAYER: u32 = 0x4000_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// `SetSingleMeshLayerVisibility` (`applyToSelf`).
    Single { bit: u32, visible: bool },
    /// `SetMeshLayerVisibility`: the whole mask of every model.
    Whole(u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub t: f32,
    pub change: Change,
    /// Positive: the layer returns at `t + window` of the same play.
    pub window: f32,
}

/// The visibility events of every clip of one timelines file (clip names lower case).
#[derive(Clone, Debug, Default)]
pub struct Timelines {
    clips: HashMap<String, Vec<Event>>,
}

impl Timelines {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        let root: Value = serde_json::from_slice(bytes).map_err(|e| format!("timelines: {e}"))?;
        let mut clips = HashMap::new();
        for (name, timeline) in root.get("timelines").and_then(Value::as_object).into_iter().flatten() {
            let mut events = vec![];
            for ev in timeline.get("animationEvents").and_then(Value::as_array).into_iter().flatten() {
                let t = ev.get("eventTimestamp").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let window = ev.get("duration").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let param = |name: &str| {
                    ev.get("eventParams").and_then(Value::as_array).into_iter().flatten()
                        .find(|p| p.get("parameterName").and_then(Value::as_str) == Some(name))
                        .and_then(|p| p.get("value"))
                };
                let change = match ev.get("type").and_then(Value::as_str) {
                    Some("SetSingleMeshLayerVisibility") => {
                        if param("applyToSelf").and_then(Value::as_bool) == Some(false) {
                            continue;
                        }
                        let bit = param("meshRenderLayer").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok());
                        let visible = param("visible").and_then(Value::as_bool);
                        let (Some(bit), Some(visible)) = (bit, visible) else { continue };
                        Change::Single { bit, visible }
                    }
                    Some("SetMeshLayerVisibility") => {
                        let Some(mask) = param("visibleLayers").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()) else { continue };
                        Change::Whole(mask)
                    }
                    _ => continue,
                };
                events.push(Event { t, change, window: if window.is_finite() { window } else { 0.0 } });
            }
            if !events.is_empty() {
                events.sort_by(|a, b| a.t.total_cmp(&b.t));
                clips.insert(name.to_ascii_lowercase(), events);
            }
        }
        Ok(Self { clips })
    }

    pub fn is_empty(&self) -> bool {
        self.clips.is_empty()
    }

    /// The events of `clip` in time order (exact name, else a `<prefix>_<clip>` name), empty when it has none.
    pub fn clip(&self, clip: &str) -> &[Event] {
        let lower = clip.to_ascii_lowercase();
        if let Some(events) = self.clips.get(&lower) {
            return events;
        }
        let end = format!("_{lower}");
        self.clips.iter().find(|(name, _)| name.ends_with(&end)).map_or(&[], |(_, events)| events.as_slice())
    }

    /// Every layer some event can show, without the VFX shell layer (the layers a loader admits).
    pub fn shown_layers(&self) -> u32 {
        let mut shown = 0;
        for event in self.clips.values().flatten() {
            match event.change {
                Change::Single { bit, visible: true } => shown |= bit,
                Change::Whole(mask) => shown |= mask,
                Change::Single { .. } => {}
            }
        }
        shown & !VFX_SHELL_LAYER
    }
}

/// A unit's layer changes over the authored masks (interning key of its hidden draws).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LayerKey {
    pub whole: Option<u32>,
    pub on: u32,
    pub off: u32,
}

impl LayerKey {
    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }

    /// The current mask of a model whose authored mask is `base`.
    pub fn effective(&self, base: u32) -> u32 {
        let start = self.whole.map_or(base, |w| (w & !VFX_SHELL_LAYER) | (base & VFX_SHELL_LAYER));
        (start | self.on) & !self.off
    }

    fn apply(&mut self, change: Change) {
        match change {
            Change::Whole(mask) => *self = Self { whole: Some(mask), on: 0, off: 0 },
            Change::Single { bit, visible: true } => {
                self.on |= bit & !VFX_SHELL_LAYER;
                self.off &= !bit;
            }
            Change::Single { bit, visible: false } => {
                self.off |= bit;
                self.on &= !bit;
            }
        }
    }
}

/// One unit's layer state and the clip play it last advanced through.
#[derive(Clone, Debug, Default)]
pub struct UnitLayers {
    key: LayerKey,
    clip: Option<String>,
    raw: f32,
    t: f32,
    /// Open windows of the current play: (end time, layer, visible after).
    windows: Vec<(f32, u32, bool)>,
}

impl UnitLayers {
    pub fn key(&self) -> LayerKey {
        self.key
    }

    /// Advances the unit to clip time `t` of `clip` (`raw`: the unclamped time since the mode began, which restarts with
    /// a new play; `d`: the clip duration). A new play fires its events in `[0, t]`, a continuation those in
    /// `(last t, t]`, and a wrapped loop those to the clip end, then from the start.
    pub fn advance(&mut self, timelines: &Timelines, clip: &str, raw: f32, t: f32, d: f32) {
        let events = timelines.clip(clip);
        let new_play = self.clip.as_deref() != Some(clip) || raw + 1e-6 < self.raw;
        if new_play {
            self.end_play();
            if self.clip.as_deref() != Some(clip) {
                self.clip = Some(clip.to_owned());
            }
            self.fire(events, None, t);
        } else if t + 1e-6 >= self.t {
            self.fire(events, Some(self.t), t);
        } else {
            self.fire(events, Some(self.t), d.max(self.t));
            self.end_play();
            self.fire(events, None, t);
        }
        self.raw = raw;
        self.t = t;
    }

    fn end_play(&mut self) {
        self.windows.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, bit, visible) in std::mem::take(&mut self.windows) {
            self.key.apply(Change::Single { bit, visible });
        }
    }

    fn flush(&mut self, until: f32) {
        self.windows.sort_by(|a, b| a.0.total_cmp(&b.0));
        while let Some(&(end, bit, visible)) = self.windows.first() {
            if end > until {
                break;
            }
            self.windows.remove(0);
            self.key.apply(Change::Single { bit, visible });
        }
    }

    /// Applies the events with `after < time <= until` (`after` None: from 0 inclusive) with the windows that close
    /// in between, in time order.
    fn fire(&mut self, events: &[Event], after: Option<f32>, until: f32) {
        for event in events {
            let inside = match after { Some(a) => event.t > a, None => true } && event.t <= until;
            if !inside {
                continue;
            }
            self.flush(event.t);
            self.key.apply(event.change);
            if let Change::Single { bit, visible } = event.change {
                self.windows.retain(|w| w.1 != bit);
                if event.window > 0.0 {
                    self.windows.push((event.t + event.window, bit, !visible));
                }
            }
        }
        self.flush(until);
    }
}

/// The layer tables of one kind's set: the timeline events and each drawn mesh's (render layer, authored mask).
#[derive(Clone, Debug, Default)]
pub struct KindLayers {
    pub timelines: Timelines,
    pub meshes: Vec<(u32, u32)>,
}

impl KindLayers {
    /// Whether mesh `index` draws under `key`.
    pub fn mesh_shown(&self, index: usize, key: &LayerKey) -> bool {
        self.meshes.get(index).is_none_or(|&(layer, base)| layer & key.effective(base) != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn single(t: f64, layer: u32, visible: bool, duration: f64) -> Value {
        json!({"type": "SetSingleMeshLayerVisibility", "eventTimestamp": t, "duration": duration, "eventParams": [
            {"parameterName": "meshRenderLayer", "value": layer}, {"parameterName": "visible", "value": visible},
            {"parameterName": "applyToSelf", "value": true}, {"parameterName": "applyToAttachments", "value": false}]})
    }

    fn timelines(clips: Value) -> Timelines {
        Timelines::parse(&serde_json::to_vec(&json!({"timelines": clips})).unwrap()).unwrap()
    }

    #[test]
    fn death_hides_the_body_and_the_state_stays_into_dead() {
        let tl = timelines(json!({
            "death": {"duration": 2.0, "animationEvents": [single(0.3, 16, true, 0.0), single(0.0, 8, false, -1.0)]},
            "dead": {"duration": 0.033, "animationEvents": []},
            "neutral": {"duration": 1.0, "animationEvents": []}}));
        assert_eq!(tl.shown_layers(), 16);
        let mut u = UnitLayers::default();
        u.advance(&tl, "neutral", 0.5, 0.5, 1.0);
        assert!(u.key().is_identity());
        u.advance(&tl, "death", 0.0, 0.0, 2.0);
        assert_eq!((u.key().effective(9), u.key().effective(1)), (1, 1), "layer 8 off at 0");
        u.advance(&tl, "death", 0.2, 0.2, 2.0);
        assert_eq!(u.key().effective(9) & 16, 0);
        u.advance(&tl, "death", 0.31, 0.31, 2.0);
        assert_eq!(u.key().effective(9), 17, "layer 16 on at 0.3");
        u.advance(&tl, "dead", 0.0, 0.0, 0.033);
        assert_eq!(u.key().effective(9), 17, "the dead clip keeps the state");
    }

    #[test]
    fn a_skipped_frame_fires_every_event_it_passed_and_a_new_play_starts_at_zero() {
        let tl = timelines(json!({"death": {"duration": 2.0, "animationEvents": [single(0.3, 16, true, 0.0), single(0.0, 8, false, 0.0)]}}));
        let mut u = UnitLayers::default();
        u.advance(&tl, "death", 1.5, 1.5, 2.0);
        assert_eq!(u.key().effective(9), 17);
    }

    #[test]
    fn a_window_returns_in_its_play_or_when_the_play_ends() {
        let tl = timelines(json!({
            "attack2": {"duration": 1.0, "animationEvents": [single(0.094, 512, true, 0.6)]},
            "neutral": {"duration": 1.0, "animationEvents": []}}));
        let mut u = UnitLayers::default();
        u.advance(&tl, "attack2", 0.1, 0.1, 1.0);
        assert_eq!(u.key().effective(1), 513);
        u.advance(&tl, "attack2", 0.7, 0.7, 1.0);
        assert_eq!(u.key().effective(1), 1, "closed at 0.694");
        u.advance(&tl, "attack2", 0.0, 0.0, 1.0);
        u.advance(&tl, "attack2", 0.2, 0.2, 1.0);
        assert_eq!(u.key().effective(1), 513);
        u.advance(&tl, "neutral", 0.0, 0.0, 1.0);
        assert_eq!(u.key().effective(1), 1, "an interrupted play closes its windows");
    }

    #[test]
    fn a_window_past_a_one_pose_clip_stays_open() {
        let tl = timelines(json!({"dead": {"duration": 0.033, "animationEvents": [single(0.0, 16, true, 0.504), single(0.008, 8, false, 0.304)]}}));
        let mut u = UnitLayers::default();
        for raw in [0.0, 0.016, 0.5, 3.0] {
            u.advance(&tl, "dead", raw, raw.min(0.033), 0.033);
        }
        assert_eq!(u.key().effective(9), 17);
    }

    #[test]
    fn a_loop_wrap_refires_its_events() {
        let tl = timelines(json!({"neutral": {"duration": 1.0, "animationEvents": [single(0.033, 16, true, 0.0), single(0.5, 16, false, 0.0)]}}));
        let mut u = UnitLayers::default();
        u.advance(&tl, "neutral", 0.02, 0.02, 1.0);
        assert_eq!(u.key().effective(9) & 16, 0);
        u.advance(&tl, "neutral", 0.4, 0.4, 1.0);
        assert_eq!(u.key().effective(9) & 16, 16);
        u.advance(&tl, "neutral", 0.6, 0.6, 1.0);
        assert_eq!(u.key().effective(9) & 16, 0);
        u.advance(&tl, "neutral", 1.05, 0.05, 1.0);
        assert_eq!(u.key().effective(9) & 16, 16, "wrapped through 0.033");
    }

    #[test]
    fn the_whole_mask_replaces_every_model_and_never_shows_the_vfx_shell() {
        let whole = |t: f64, m: u32| json!({"type": "SetMeshLayerVisibility", "eventTimestamp": t, "duration": 0.0,
            "eventParams": [{"parameterName": "visibleLayers", "value": m}]});
        let tl = timelines(json!({"skill1": {"duration": 1.6, "animationEvents": [whole(0.0, 0), whole(0.033, 9)]},
            "death": {"duration": 1.0, "animationEvents": [whole(0.0, 0x4000_0001)]}}));
        assert_eq!(tl.shown_layers(), 9);
        let mut u = UnitLayers::default();
        u.advance(&tl, "skill1", 0.0, 0.0, 1.6);
        assert_eq!(u.key().effective(9), 0);
        u.advance(&tl, "skill1", 0.1, 0.1, 1.6);
        assert_eq!(u.key().effective(9), 9);
        u.advance(&tl, "death", 0.0, 0.0, 1.0);
        assert_eq!(u.key().effective(9), 1);
        assert_eq!(u.key().effective(0x4000_0001), 0x4000_0001, "an authored shell layer stays as authored");
    }

    #[test]
    fn apply_to_self_false_and_other_events_are_ignored() {
        let tl = timelines(json!({"neutral": {"duration": 1.0, "animationEvents": [
            {"type": "SetSingleMeshLayerVisibility", "eventTimestamp": 0.0, "eventParams": [
                {"parameterName": "meshRenderLayer", "value": 16}, {"parameterName": "visible", "value": true},
                {"parameterName": "applyToSelf", "value": false}]},
            {"type": "SwitchSubMeshMaterialSet", "eventTimestamp": 0.0, "eventParams": []}]}}));
        assert!(tl.is_empty());
    }
}
