//! Set D2R_HIRELING_CLIP_TRACE=1 before launch. The first 4096 successful external hireling
//! body stages in the process emit one "hireling_clip " JSON line each to stderr.
//! key is the external supplier key, decoded as (generation << 32) | id. kind is the
//! monstats identity. renderer_frame counts Cows stages, local to this renderer.
//! A staged bank can still be masked or offscreen.
//! This says nothing about queue submission, presentation, attachments, fur or shadow passes.
//!
//! requested_mode and raw_s come from the external store (possibly a held or frozen pose).
//! It carries neither the authoritative mode_token nor a Jab revision. mode, clip and t_s
//! are the body selection after fallback and wrapping/clamping, including cached poses.
//! fade.raw_s is the supplied outgoing clock and fade.elapsed_s the time since transition.
//! The store can retain these after a blend ends. blend_key gives the resolved outgoing
//! clip, sample and weight, if any. Only body_blended=true uses that key for the selected
//! body. New/replaced bindings and the separate cold/tint body use (clip, t_s).

use super::{UnitId, UnitMode};
use crate::map_external_units::{UnitFade, external_key};
use crate::world_frame::server_unit;
use serde_json::json;
use std::io::Write;
use std::sync::{
    OnceLock,
    atomic::{AtomicUsize, Ordering::Relaxed},
};

static REMAINING: AtomicUsize = AtomicUsize::new(4096);

fn hireling(kind: &str) -> bool {
    matches!(
        kind,
        "roguehire" | "act2hire" | "act3hire" | "act5hire1" | "act5hire2"
    )
}

pub(super) fn enabled(kind: &str) -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("D2R_HIRELING_CLIP_TRACE").is_some_and(|v| v == "1"))
        && REMAINING.load(Relaxed) != 0
        && hireling(kind)
}

pub(super) struct Sample {
    pub requested_mode: UnitMode,
    pub mode: UnitMode,
    pub clip: &'static str,
    pub raw: f32,
    pub t: f32,
    pub duration: f32,
    pub fade: Option<UnitFade>,
    pub from: Option<(String, f32, f32)>,
    pub binding: bool,
    pub cold: bool,
}

impl Sample {
    pub(super) fn staged(&self, frame: u64, kind: &str, id: UnitId) {
        if let Some(row) = self.row(frame, kind, id, &REMAINING) {
            let line = format!("hireling_clip {row}\n");
            let _ = std::io::stderr().write_all(line.as_bytes());
        }
    }

    fn row(
        &self,
        frame: u64,
        kind: &str,
        id: UnitId,
        remaining: &AtomicUsize,
    ) -> Option<serde_json::Value> {
        let key = external_key(id)?;
        let (server_id, generation) = server_unit(key)?;
        remaining
            .try_update(Relaxed, Relaxed, |n| n.checked_sub(1))
            .ok()?;
        Some(json!({
            "renderer_frame": frame, "staged": true, "kind": kind,
            "key": key, "id": server_id, "generation": generation, "mode_token": null,
            "requested_mode": self.requested_mode.token(), "mode": self.mode.token(),
            "clip": self.clip, "raw_s": self.raw, "t_s": self.t, "duration_s": self.duration,
            "fade": self.fade.map(|f| json!({
                "mode": f.from.token(), "raw_s": f.from_t, "elapsed_s": f.elapsed,
            })),
            "blend_key": self.from.as_ref().map(|(clip, t, weight)| json!({
                "clip": clip, "t_s": t, "weight": weight,
            })),
            "binding": self.binding, "cold": self.cold,
            "body_blended": self.from.is_some() && !self.binding && !self.cold,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_cows::{cow_clip_t_for, fade_pose};
    use crate::map_external_units::external_id;
    use crate::world_frame::server_key;
    use UnitMode as Mode;

    fn attack() -> Sample {
        Sample {
            requested_mode: Mode::Attack2,
            mode: Mode::Attack1,
            clip: "attack1",
            raw: 1.5,
            t: cow_clip_t_for(Mode::Attack2, Mode::Attack1, 1.5, 0.5),
            duration: 0.5,
            fade: None,
            from: None,
            binding: false,
            cold: false,
        }
    }

    #[test]
    fn external_hirelings_share_a_bounded_trace() {
        let remaining = AtomicUsize::new(5);
        assert!(!hireling("act5barb1") && !hireling("fallen1"));
        assert!(attack().row(0, "act2hire", 7, &remaining).is_none());
        assert!(
            attack()
                .row(0, "act2hire", 7 | (1 << 63), &remaining)
                .is_none()
        );
        for (i, kind) in [
            "roguehire",
            "act2hire",
            "act3hire",
            "act5hire1",
            "act5hire2",
        ]
        .into_iter()
        .enumerate()
        {
            assert!(hireling(kind));
            let key = server_key(i as u32, 7).unwrap();
            let id = external_id(key).unwrap();
            let row = attack().row(11, kind, id, &remaining).unwrap();
            assert_eq!(row["key"], key);
            assert_eq!(row["generation"], i);
            assert_eq!(row["id"], 7);
            assert_eq!(row["renderer_frame"], 11);
            assert_eq!(row["staged"], true);
            assert_eq!(row.get("mode_token"), Some(&serde_json::Value::Null));
            assert_eq!(row["requested_mode"], "A2");
            assert_eq!(row["mode"], "A1");
            assert_eq!(row["clip"], "attack1");
            assert_eq!(row["duration_s"], 0.5);
            assert_eq!(row["raw_s"], 1.5);
            assert_eq!(row["t_s"], json!(0.4999_f32));
            assert!(row["fade"].is_null() && row["blend_key"].is_null());
        }
        assert!(
            attack()
                .row(12, "act2hire", external_id(7).unwrap(), &remaining)
                .is_none()
        );
        assert_eq!(remaining.load(Relaxed), 0);
    }

    #[test]
    fn distinguishes_outgoing_clock_resolved_key_and_body_blend() {
        let g = crate::map_actor::StateGraph::parse(&json!({
            "states": [
                {"stateId": 1, "_name": "Walk", "animationBindings": {"hth": ["walk"]}},
                {"stateId": 2, "_name": "Attack1", "animationBindings": {"hth": ["attack1"]}}
            ],
            "transitions": [{"from": 1, "settings": [{"to": 2, "crossfadeSeconds": 0.125}]}]
        }));
        let fade = UnitFade {
            from: Mode::Walk,
            from_t: 1.25,
            elapsed: 0.0625,
            from_clip: None,
        };
        let mut sample = Sample {
            requested_mode: Mode::Attack1,
            raw: fade.elapsed,
            t: fade.elapsed,
            fade: Some(fade),
            ..attack()
        };
        let remaining = AtomicUsize::new(4);
        let row = |s: &Sample| {
            s.row(42, "act2hire", external_id(7).unwrap(), &remaining)
                .unwrap()
        };
        let cut = row(&sample);
        assert_eq!(cut["fade"]["raw_s"], 1.25);
        assert!(cut["blend_key"].is_null());
        assert_eq!(cut["body_blended"], false);
        sample.from = fade_pose(&g, &|_| Some(0.5), sample.clip, sample.t, fade)
            .unwrap()
            .from;
        let blend = row(&sample);
        assert_eq!(blend["fade"]["mode"], "WL");
        assert_eq!(blend["fade"]["elapsed_s"], 0.0625);
        assert_eq!(blend["blend_key"]["clip"], "walk");
        assert_eq!(blend["blend_key"]["t_s"], 0.25);
        assert!((blend["blend_key"]["weight"].as_f64().unwrap() - 0.5).abs() < 1e-6);
        assert_eq!(blend["body_blended"], true);
        sample.binding = true;
        assert_eq!(row(&sample)["body_blended"], false);
        sample.binding = false;
        sample.cold = true;
        assert_eq!(row(&sample)["body_blended"], false);
    }
}
