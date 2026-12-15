//! The cinema screens' sound output: one mix mixer on the default device per playing sound owner, its voices on
//! the installed channel buses, the options volumes applied every frame.
//!
//! - Channel gains, compressors and the volume class come from the installed sound bank
//!   (`data/global/excel/sounds.txt`, `data/hd/global/excel/soundchannels.json`, `d2r_audio::tables::Bank`).
//! - Movie sound: channel [`MOVIE_CHANNEL`] (SOURCE: the HD channel file has `cinematics` under `master`, volume 1.0,
//!   no nodes; the SD file's `sfx/cinematics` notes that cinematic sounds are not loaded through sounds.txt). That
//!   the movie player routes its sound to this channel is a HYPOTHESIS (from its name).
//! - Volume: the installed Sound page (`soundoptionspanelhd.json`, 3.3.93847) has no Cinematics slider (the string
//!   `SoundOptionsMenuCinematicsTooltip`, "Adjusts the volume of cinematics.", exists but no widget uses it), so a
//!   movie follows the Sound slider (master: "Controls the volume of all sounds in the game.") and the jukebox the
//!   Music slider under it: `d2r_audio::music::class_gains` of the process-wide options seam
//!   (`music::set_sound_volume` / `set_music_volume`, which the host's options glue sets every frame).
//! - Streams are refilled from the frame thread ([`Out::pump`], every frame).

use crate::source;
use d2r_audio::tables::Bank;
use std::sync::OnceLock;

/// The soundchannels.json channel of a movie's sound (see the module notes).
pub const MOVIE_CHANNEL: &str = "cinematics";

/// The installed sound bank (loaded once).
pub fn bank() -> Result<&'static Bank, String> {
    static B: OnceLock<Result<Bank, String>> = OnceLock::new();
    B.get_or_init(|| Bank::load(&|p: &str| source::read(p))).as_ref().map_err(|e| e.clone())
}

/// Gain of `channel` (the product of its and its ancestors' `volume`).
pub fn channel_gain(channel: &str) -> Result<f32, String> {
    Ok(bank()?.channel_gain(channel)?.0 as f32)
}

/// Sound off: `D2R_AUDIO=0`, or built without the device feature.
pub fn enabled() -> bool {
    cfg!(feature = "device") && std::env::var("D2R_AUDIO").map_or(true, |v| v != "0")
}

/// Options class gains (Sound, Music) now.
pub fn class_gains() -> (f32, f32) {
    use d2r_audio::music as mu;
    mu::class_gains(mu::sound_volume(), mu::music_volume())
}

#[cfg(feature = "device")]
pub use device::Out;

#[cfg(feature = "device")]
mod device {
    use super::*;
    use d2r_audio::mix::{CompressorParams, Mixer, Output, Shared, Source, VoiceSpec};
    use std::sync::{Arc, Mutex};

    /// A device output with its mixer.
    pub struct Out {
        _out: Output,
        pub mixer: Shared,
    }

    impl Out {
        pub fn open() -> Result<Self, String> {
            let (device, config, name) = Output::probe()?;
            let mixer: Shared = Arc::new(Mutex::new(Mixer::new(config.sample_rate, [4, 4])));
            {
                let mut m = mixer.lock().map_err(|_| "mixer lock")?;
                let (s, g) = class_gains();
                m.set_class_gains(s, g);
                m.mute = d2r_audio::music::effectively_muted();
            }
            let out = Output::open(device, config, name, mixer.clone())?;
            Ok(Self { _out: out, mixer })
        }

        /// Starts `src` on `channel`'s bus (its compressors) at `gain` x the channel gain.
        pub fn start(&self, src: Source, channel: &str, gain: f32, fade_out_ticks: i64) -> Result<u64, String> {
            let bank = bank()?;
            let path: Vec<(String, Vec<CompressorParams>)> = bank
                .channel_path(channel)?
                .iter()
                .map(|(id, nodes)| (id.clone(), nodes.iter().filter(|n| n.kind == "compressor").map(|n| CompressorParams::from_node(|k| n.param(k)).0).collect()))
                .collect();
            let gain = gain * channel_gain(channel)?;
            let mut m = self.mixer.lock().map_err(|_| "mixer lock")?;
            let bus = Some(m.bus(&path));
            let spec = VoiceSpec { gain, pitch_percent: 100, fade_in_ticks: 0, fade_out_ticks, looped: false, loop_start: 0, is_2d: true, bus };
            m.start(src, spec).ok_or_else(|| "no free voice".to_string())
        }

        /// Every frame: the options volumes, background mute, and the streams refilled. False once `id` stopped playing.
        pub fn pump(&self, id: u64) -> bool {
            let Ok(mut m) = self.mixer.lock() else { return false };
            let (s, g) = class_gains();
            m.set_class_gains(s, g);
            m.mute = d2r_audio::music::effectively_muted();
            let _ = m.pump();
            m.playing(id)
        }

        /// Elapsed audio position of streamed voice `id` in milliseconds (for A/V sync).
        pub fn position_ms(&self, id: u64) -> Option<f64> {
            self.mixer.lock().ok()?.stream_time_ms(id)
        }

        pub fn stop(&self, id: u64) {
            if let Ok(mut m) = self.mixer.lock() {
                m.stop(id);
            }
        }

        /// Immediately silence and cancel `id` so skipping a movie never leaks trailing audio frames.
        pub fn stop_immediate(&self, id: u64) {
            if let Ok(mut m) = self.mixer.lock() {
                m.cancel(id);
                m.mute = true;
            }
        }
    }
}
