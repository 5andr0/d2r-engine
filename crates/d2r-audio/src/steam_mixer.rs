//! steam_mixer: Steam Audio cut 1 for the sound mixer. HOST POLICY:
//! this is new work. The game's own audio path does not use Steam Audio.
//!
//! - Positioned voices go through Steam Audio as one point per channel of the game's pan law
//!   ([`steer_from_rel`]): a mono voice without spread is one point; a stereo voice, or a mono voice with
//!   spread, is two points turned by the row's `Spread` as the game turns its channels. Each point takes a
//!   slot: a binaural (HRTF) effect on headphones, or a stereo panning effect on speakers. Up to
//!   [`SLOTS`] points at once; a voice whose points do not all find a slot keeps the game's pan matrix.
//! - The game's distance falloff stays: the voice input is multiplied by the game's attenuation
//!   (`tables::voice_matrix_hd`, SOURCE). Steam Audio only gives the direction.
//! - Not used: reverb, occlusion, air absorption, Steam distance attenuation.
//! - The mixer renders in fixed [`BLOCK`]-frame blocks while Steam Audio is attached (the effects
//!   need a fixed frame count). This adds up to one block of output latency.
//! - The library is bound through the public `phonon.h` only. [`NATIVE_ABI_WIN64`] is the struct
//!   layout the steam06 header oracle printed for SDK 4.8.1 on Windows x64 (a C program compiled
//!   against phonon.h). [`crate::steam::Dsp::open`] compares it with the Rust layout before it loads
//!   the library. The library file must match [`PHONON_SHA256`].
pub use crate::mix::{steer_from_rel, Steer};
use crate::steam::{Dsp, DspConfig, Layout, OutputMode};
use std::path::Path;

/// Frames per Steam Audio block. AUTHORED (smallest block the binding accepts).
pub const BLOCK: usize = crate::mix::STEAM_BLOCK;
/// Points rendered by Steam Audio at once. AUTHORED: the binding's limit for binaural effects (32).
pub const SLOTS: usize = 32;
/// SHA-256 of `phonon.dll`, Steam Audio 4.8.1 Windows x64 from the official `steamaudio_4.8.1.zip`.
pub const PHONON_SHA256: &str = "ca3dbc01dbc24492717011e80f6a51404ca143ae344ca660971d2c983f1e058d";
/// Header-oracle output for SDK 4.8.1, Windows x64. Provenance: steam06 implementation01 run01
/// `native-abi.json`, SHA-256 b3934513456bf3ece2def2689a2437cf121a1c0058d1df6cad292faccf65f4d6.
pub const NATIVE_ABI_WIN64: &str = r#"{"pointer":8,"version":264193,"ContextSettings":{"size":40,"align":8,"offsets":[0,8,16,24,32,36]},"Vector":{"size":12,"align":4,"offsets":[0,4,8]},"AudioSettings":{"size":8,"align":4,"offsets":[0,4]},"Buffer":{"size":16,"align":8,"offsets":[0,4,8]},"SpeakerLayout":{"size":16,"align":8,"offsets":[0,4,8]},"PanningSettings":{"size":16,"align":8,"offsets":[0]},"PanningParams":{"size":12,"align":4,"offsets":[0]},"HrtfSettings":{"size":40,"align":8,"offsets":[0,8,16,24,28,32]},"BinauralSettings":{"size":8,"align":8,"offsets":[0]},"BinauralParams":{"size":40,"align":8,"offsets":[0,12,16,24,32]},"VirtualSettings":{"size":24,"align":8,"offsets":[0,16]},"VirtualParams":{"size":8,"align":8,"offsets":[0]},"enums":{"stereo":1,"surround51":3,"surround71":4,"hrtfDefault":0,"normNone":0,"bilinear":1,"tailRemaining":0,"tailComplete":1}}"#;

/// The listening device. Never guessed from the audio device: the user sets it
/// (`D2R_AUDIO_STEAM_OUTPUT`, options window).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Output {
    /// Binaural rendering with Steam Audio's default HRTF.
    Headphones,
    /// Steam Audio stereo panning.
    Speakers,
}
impl Output {
    /// `headphones` / `speakers` (any case); None for anything else.
    pub fn parse(s: &str) -> Option<Output> {
        match s.trim().to_ascii_lowercase().as_str() {
            "headphones" | "headphone" | "hrtf" => Some(Output::Headphones),
            "speakers" | "speaker" | "stereo" => Some(Output::Speakers),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Output::Headphones => "headphones",
            Output::Speakers => "speakers",
        }
    }
}

/// Steam Audio state owned by the mixer: the effects, a voice id per slot, the block buffers.
pub struct Steam {
    dsp: Dsp,
    pub output: Output,
    /// (voice id, point) holding each slot.
    slots: [Option<(u64, usize)>; SLOTS],
    /// Slots used during the block now being mixed.
    used: [bool; SLOTS],
    out: Vec<f32>,
}

// SAFETY: `Dsp` is !Send only to keep its handles on one owner at a time. The mixer is the only owner;
// every call to it runs under the mixer's mutex (device callback, recorder pull or owner thread), so no
// two calls are ever concurrent. phonon.h states no thread affinity for effects. HOST POLICY.
unsafe impl Send for Steam {}

impl Steam {
    /// Load `phonon.dll` at `path` (absolute; SHA-256 checked), create the context and one effect per slot.
    pub fn open(path: &Path, rate: u32, output: Output) -> Result<Steam, String> {
        let abi: serde_json::Value = serde_json::from_str(NATIVE_ABI_WIN64).map_err(|e| e.to_string())?;
        let mode = match output {
            Output::Headphones => OutputMode::Headphones { bed: Layout::Stereo, precise_channels: SLOTS },
            Output::Speakers => OutputMode::Speakers(Layout::Stereo),
        };
        let config = DspConfig { rate, block_frames: BLOCK, logical_capacity: SLOTS, mode };
        let dsp = Dsp::open(path, PHONON_SHA256, &abi, config).map_err(|e| e.to_string())?;
        Ok(Steam { dsp, output, slots: [None; SLOTS], used: [false; SLOTS], out: vec![0.0; BLOCK * 2] })
    }
    /// Start of a mixed block.
    pub(crate) fn begin_block(&mut self) {
        self.used = [false; SLOTS];
    }
    /// The slots of `voice`'s `points` (1 or 2): the ones it holds, else free ones (their effects reset).
    /// None: not enough free slots for all its points (the voice then holds none).
    pub(crate) fn claim(&mut self, voice: u64, points: usize) -> Option<[usize; 2]> {
        let mut out = [usize::MAX; 2];
        let need = (0..points).filter(|k| !self.slots.contains(&Some((voice, *k)))).count();
        if need > self.slots.iter().filter(|s| s.is_none()).count() {
            for s in self.slots.iter_mut().filter(|s| matches!(s, Some((v, _)) if *v == voice)) {
                *s = None;
            }
            return None;
        }
        for (k, o) in out.iter_mut().enumerate().take(points) {
            let i = match self.slots.iter().position(|s| *s == Some((voice, k))) {
                Some(i) => i,
                None => {
                    let i = self.slots.iter().position(|s| s.is_none()).expect("counted free");
                    self.slots[i] = Some((voice, k));
                    match self.output {
                        Output::Headphones => self.dsp.reset_precise(i),
                        Output::Speakers => self.dsp.reset_channel(i),
                    }
                    i
                }
            };
            self.used[i] = true;
            *o = i;
        }
        Some(out)
    }
    /// End of a mixed block: a slot no voice used this block is free again.
    pub(crate) fn end_block(&mut self) {
        for (s, u) in self.slots.iter_mut().zip(self.used) {
            if !u {
                *s = None;
            }
        }
    }
    /// Slots held (points).
    pub fn busy(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }
    /// Render one voice's mono block (`input`, [`BLOCK`] frames, gains applied) from `dir`. Returns the
    /// interleaved stereo block.
    pub(crate) fn render(&mut self, slot: usize, input: &mut [f32], dir: [f32; 3]) -> Result<&[f32], String> {
        self.dsp.begin();
        let precise = match self.output {
            Output::Headphones => Some(slot),
            Output::Speakers => None,
        };
        self.dsp.point(slot, precise, input, dir).map_err(|e| e.to_string())?;
        self.dsp.finish(&mut self.out).map_err(|e| e.to_string())?;
        Ok(&self.out)
    }
}

#[cfg(test)]
#[path = "steam_mixer_tests.rs"]
mod tests;
