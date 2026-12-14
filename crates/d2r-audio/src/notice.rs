//! Owner-thread renderer/telemetry boundary. These events describe audio use,
//! never gameplay death, animation completion, damage, or source-cue admission.
use crate::{
    prepare::PitchPolicy,
    voice::{Event, Kind, VoiceId},
};
#[derive(Debug, Clone, serde::Serialize)]
pub struct LifecycleNotice {
    pub schema: &'static str,
    pub voice: VoiceId,
    pub event: Kind,
    pub output_cursor_frames: usize,
    pub original_frames: usize,
    pub output_frames: usize,
    pub sample_rate: u32,
    pub channels: usize,
    pub pitch_percent: u32,
    pub pitch_policy: &'static str,
    pub source_sha256: String,
}
impl LifecycleNotice {
    /// Call after owner-thread poll. The returned owned notice can be forwarded
    /// to renderer telemetry. VoiceId maps to the caller's original request;
    /// decoding or this notice never grants current-world membership.
    pub fn from_event(e: &Event) -> Self {
        Self {
            schema: "d2r-audio-lifecycle192/v1",
            voice: e.voice,
            event: e.kind,
            output_cursor_frames: e.cursor,
            original_frames: e.source.frames(),
            output_frames: e.clip.frames(),
            sample_rate: e.clip.rate(),
            channels: e.clip.channels(),
            pitch_percent: e.clip.pitch_percent(),
            pitch_policy: match e.clip.policy() {
                PitchPolicy::ExactRateOnly => "exact-rate-only",
                PitchPolicy::RetainedHostLinear => "retained-host-linear",
            },
            source_sha256: e.source.source_sha256().into(),
        }
    }
}
