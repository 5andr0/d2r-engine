//! A movie's sound: the installed FLAC streamed from its cache file into a mix mixer on the default device
//! ([`crate::audio::Out`]).
//!
//! SOURCE: the sound files (`data/hd/local/video/<base>.flac`, 44.1 kHz 5.1 for the remastered movies; the legacy
//! ones under `data/local/video/`). The voice is one 2D voice on the [`crate::audio::MOVIE_CHANNEL`] bus at that
//! channel's gain, under the Sound slider (see `audio.rs`), 5.1 folded to stereo by `d2r_audio::mix` (the
//! approved audio fold without the rear pair), started with the first picture, refilled every frame
//! ([`MovieSound::pump`]) and stopped when the movie is skipped. `D2R_AUDIO=0` keeps movies silent.

use crate::{audio, source};
use std::sync::mpsc::{Receiver, channel};

/// The opened sound, once the loader thread is done.
pub enum Loaded {
    #[cfg(feature = "device")]
    Ready(Box<d2r_audio::mix::Stream>),
    Failed(String),
}

pub struct MovieSound {
    rx: Option<Receiver<Loaded>>,
    loaded: Option<Loaded>,
    #[cfg(feature = "device")]
    out: Option<(audio::Out, u64)>,
}

pub fn enabled() -> bool {
    audio::enabled()
}

impl MovieSound {
    /// Starts reading `rel` on a thread (the first use of a build extracts the file there).
    pub fn load(rel: &str) -> Self {
        if !enabled() {
            return Self::none("silent (D2R_AUDIO=0 or no audio device support)");
        }
        let (tx, rx) = channel();
        let rel = rel.to_string();
        std::thread::Builder::new()
            .name("cinema sound".into())
            .spawn(move || {
                let r = source::locate(&rel).and_then(|b| open(&rel, b));
                let _ = tx.send(r.unwrap_or_else(Loaded::Failed));
            })
            .expect("cinema sound thread");
        Self { rx: Some(rx), loaded: None, #[cfg(feature = "device")] out: None }
    }

    pub fn none(why: &str) -> Self {
        Self { rx: None, loaded: Some(Loaded::Failed(why.into())), #[cfg(feature = "device")] out: None }
    }

    /// The loader finished (opened or failed).
    pub fn settled(&mut self) -> bool {
        if self.loaded.is_none() {
            if let Some(l) = self.rx.as_ref().and_then(|r| r.try_recv().ok()) {
                self.loaded = Some(l);
            }
        }
        self.loaded.is_some()
    }

    /// Plays the opened sound now; Err with the reason when it is silent.
    pub fn start(&mut self) -> Result<(), String> {
        match self.loaded.take() {
            #[cfg(feature = "device")]
            Some(Loaded::Ready(stream)) => {
                let out = audio::Out::open()?;
                let id = out.start(d2r_audio::mix::Source::Stream(stream), audio::MOVIE_CHANNEL, 1.0, 0)?;
                self.out = Some((out, id));
                Ok(())
            }
            Some(Loaded::Failed(e)) => Err(e),
            None => Err("the sound is still loading".into()),
        }
    }

    /// Elapsed audio playback position in milliseconds while the sound stream is active.
    pub fn position_ms(&self) -> Option<f64> {
        #[cfg(feature = "device")]
        {
            self.out.as_ref().and_then(|(out, id)| out.position_ms(*id))
        }
        #[cfg(not(feature = "device"))]
        {
            None
        }
    }

    /// Every frame while playing: the options volumes and the stream refill.
    pub fn pump(&mut self) {
        #[cfg(feature = "device")]
        if let Some((out, id)) = &self.out {
            out.pump(*id);
        }
    }

    /// Stops the sound immediately and discards any pending async load (skip, close).
    pub fn stop(&mut self) {
        self.rx = None;
        self.loaded = None;
        #[cfg(feature = "device")]
        if let Some((out, id)) = self.out.take() {
            out.stop_immediate(id);
        }
    }
}

impl Drop for MovieSound {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(feature = "device")]
fn open(rel: &str, b: source::Bytes) -> Result<Loaded, String> {
    let s = match b {
        source::Bytes::File(p) => d2r_audio::mix::Stream::open_file(rel, &p, false)?,
        source::Bytes::Memory(m) => d2r_audio::mix::Stream::open(rel, m.to_vec(), false)?,
    };
    Ok(Loaded::Ready(Box::new(s)))
}

#[cfg(not(feature = "device"))]
fn open(_rel: &str, _b: source::Bytes) -> Result<Loaded, String> {
    Err("built without the audio device".into())
}
