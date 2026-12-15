//! sound: callback mixer for the map viewer (table-driven voices, no hashes, no versions).
//!
//! - Decoding is hash-free (the runtime never refuses a patched install); the SHA-checked
//!   [`crate::decode`] path stays for the tests, which compare both decoders sample for sample.
//! - Short one-shots are decoded once into shared immutable stereo PCM ([`Clip`], `Arc`).
//! - Long looping beds (`Stream 1` rows) are streamed: the compressed file stays in memory and
//!   about one second of decoded frames is kept ahead of the play cursor ([`Mixer::pump`]).
//! - Per voice: one linear resampler for pitch and rate together (AUTHORED: the game's FMOD
//!   resampler is not reproduced), gain, linear fades over sound-counter ticks
//!   (HYPOTHESIS: 25 ticks per second), loop region.
//! - 8-channel beds (FL FR FC LFE BL BR SL SR) are folded to stereo by the human-approved audio
//!   monitor matrix (AUTHORED); LFE is dropped. Every voice is centred (no spatial attenuation yet).
//! - Channel groups ([`Mixer::bus`]): voices mix into their soundchannels.json channel's bus; each
//!   bus runs its `compressor` nodes ([`Compressor`]: our feed-forward log-domain compressor after
//!   Giannoulis, Massberg and Reiss, JAES 2012, with the parameters of the soundchannels.json node; not
//!   derived from the FMOD Ex implementation) and feeds its parent, up to `master`. Channel volumes
//!   stay in the voice gain (the game multiplies every
//!   ancestor group's volume into the channel volume, before any group DSP). The other node types
//!   (lowpass, eq, reverb, highpass, flange, normalize) are NOT reproduced (UNRESOLVED).
//! - Output: a cpal device stream (feature `device`) or an offline WAV [`Capture`] in sim time.
use std::collections::VecDeque;
use std::io::{Cursor, Seek, SeekFrom, Write};
use std::sync::{Arc, Mutex};
use symphonia::core::{
    audio::SampleBuffer,
    codecs::{Decoder, DecoderOptions},
    errors::Error as CodecError,
    formats::{FormatOptions, FormatReader, SeekMode, SeekTo},
    io::MediaSourceStream,
    meta::MetadataOptions,
    probe::Hint,
};

/// Sound-counter rate the table `Fade In` / `Fade Out` ticks are read in. HYPOTHESIS (counter steps
/// of 40 input units; Ice Bolt `Fade Out 12` measured as about 0.48 s).
pub const COUNTER_HZ: f64 = 25.0;
/// Rate of the offline (device-free) mix: WAV capture and the in-engine recorder's fixed-step mode.
/// AUTHORED: the default output rate on the development host and the recorder's rate.
pub const CAPTURE_RATE: u32 = 48_000;
/// Decoded frames kept ahead of a streamed voice's cursor. AUTHORED buffer size.
pub const STREAM_AHEAD_S: f64 = 1.0;

/// [`Mixer::set_matrix`] ramps over one block (default on; `D2R_AUDIO_MATRIX_RAMP=0`
/// applies a new matrix as a step at the next block, as before).
fn matrix_ramp_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_AUDIO_MATRIX_RAMP").map_or(true, |v| v.trim() != "0"))
}
const MAX_FRAMES: u64 = 16 * 1024 * 1024;
const SQRT_HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// steam_mixer: frames per mixed block while Steam Audio is attached. AUTHORED (the smallest block the
/// Steam binding accepts).
pub const STEAM_BLOCK: usize = 128;

/// Fold one decoded frame to stereo. 1 -> both sides; 2 -> as is; 8 (7.1: FL FR FC LFE BL BR SL SR)
/// -> L = FL +.7071 FC +.7071 BL +.7071 SL, R = FR +.7071 FC +.7071 BR +.7071 SR (audio
/// approved monitor matrix, AUTHORED); 6 (5.1: FL FR FC LFE SL SR, e.g. the logo movie track
/// `data/hd/local/video/logoanim.flac`, logo) -> the same matrix over the channels present:
/// L = FL + .7071 FC + .7071 SL, R = FR + .7071 FC + .7071 SR, LFE dropped (AUTHORED extension).
/// Other layouts are UNRESOLVED (refused).
pub fn fold(frame: &[f32]) -> Option<[f32; 2]> {
    Some(match frame.len() {
        1 => [frame[0], frame[0]],
        2 => [frame[0], frame[1]],
        6 => [frame[0] + SQRT_HALF * (frame[2] + frame[4]), frame[1] + SQRT_HALF * (frame[2] + frame[5])],
        8 => [
            frame[0] + SQRT_HALF * (frame[2] + frame[4] + frame[6]),
            frame[1] + SQRT_HALF * (frame[2] + frame[5] + frame[7]),
        ],
        _ => return None,
    })
}

/// FLAC or WAVE by the first bytes.
fn sniff(head: &[u8]) -> Result<&'static str, String> {
    if head.starts_with(b"fLaC") {
        Ok("flac")
    } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WAVE") {
        Ok("wav")
    } else {
        Err("not a FLAC/WAVE file".into())
    }
}

/// Hash-free FLAC/WAV packet decoder over an in-memory file (or, music, a file on disk).
pub struct FileDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    pub rate: u32,
    pub channels: usize,
    pub declared_frames: Option<u64>,
}
impl FileDecoder {
    pub fn open(bytes: Arc<[u8]>) -> Result<Self, String> {
        let ext = sniff(&bytes)?;
        let mss = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
        Self::probe(mss, ext)
    }
    /// The same decoder reading the installed file from disk (no in-memory copy).
    pub fn open_file(path: &std::path::Path) -> Result<Self, String> {
        let mut f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut head = [0u8; 12];
        std::io::Read::read_exact(&mut f, &mut head).map_err(|e| format!("{}: {e}", path.display()))?;
        let ext = sniff(&head)?;
        f.seek(SeekFrom::Start(0)).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::probe(MediaSourceStream::new(Box::new(f), Default::default()), ext)
    }
    fn probe(mss: MediaSourceStream, ext: &str) -> Result<Self, String> {
        let mut hint = Hint::new();
        hint.with_extension(ext);
        let probed = symphonia::default::get_probe().format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default()).map_err(|e| e.to_string())?;
        let format = probed.format;
        let track = format.default_track().ok_or("no audio track")?;
        let (id, params) = (track.id, track.codec_params.clone());
        let rate = params.sample_rate.ok_or("no sample rate")?;
        let channels = params.channels.map(|c| c.count()).ok_or("no channel layout")?;
        if !(8000..=192_000).contains(&rate) || fold(&vec![0.0; channels]).is_none() {
            return Err(format!("unsupported stream {rate} Hz {channels} ch"));
        }
        let decoder = symphonia::default::get_codecs().make(&params, &DecoderOptions { verify: false }).map_err(|e| e.to_string())?;
        Ok(FileDecoder { format, decoder, track: id, rate, channels, declared_frames: params.n_frames })
    }
    /// Seek so the next decoded packet holds file frame `frame`.
    /// Returns the first frame of that packet (the caller drops `frame - returned` frames).
    pub fn seek_frame(&mut self, frame: u64) -> Result<u64, String> {
        let to = self.format.seek(SeekMode::Accurate, SeekTo::TimeStamp { ts: frame, track_id: self.track }).map_err(|e| e.to_string())?;
        self.decoder.reset();
        Ok(to.actual_ts.min(frame))
    }
    /// Decode the next packet and append it folded to stereo. Ok(false) at the end of the file.
    pub fn next_into(&mut self, out: &mut Vec<[f32; 2]>) -> Result<bool, String> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(CodecError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
                Err(e) => return Err(e.to_string()),
            };
            if packet.track_id() != self.track {
                continue;
            }
            let decoded = self.decoder.decode(&packet).map_err(|e| e.to_string())?;
            let spec = *decoded.spec();
            if spec.rate != self.rate || spec.channels.count() != self.channels {
                return Err("rate/channel change inside a file".into());
            }
            let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
            buf.copy_interleaved_ref(decoded);
            out.extend(buf.samples().chunks_exact(self.channels).filter_map(fold));
            if out.len() as u64 > MAX_FRAMES {
                return Err("decoded frame bound".into());
            }
            return Ok(true);
        }
    }
}

/// Fully decoded shared one-shot (stereo f32).
pub struct Clip {
    pub path: String,
    pub rate: u32,
    pub source_channels: usize,
    pub frames: Box<[[f32; 2]]>,
}
impl Clip {
    pub fn decode(path: &str, bytes: Vec<u8>) -> Result<Arc<Clip>, String> {
        let mut d = FileDecoder::open(bytes.into()).map_err(|e| format!("{path}: {e}"))?;
        let mut frames = Vec::with_capacity(d.declared_frames.unwrap_or(0).min(MAX_FRAMES) as usize);
        while d.next_into(&mut frames).map_err(|e| format!("{path}: {e}"))? {}
        if frames.is_empty() {
            return Err(format!("{path}: no frames"));
        }
        Ok(Arc::new(Clip { path: path.to_owned(), rate: d.rate, source_channels: d.channels, frames: frames.into_boxed_slice() }))
    }
    pub fn bytes(&self) -> usize {
        self.frames.len() * 8
    }
    pub fn seconds(&self) -> f64 {
        self.frames.len() as f64 / self.rate as f64
    }
}

/// Where a stream's compressed bytes are (`File`: read from disk as it plays).
enum Backing {
    Memory(Arc<[u8]>),
    File(std::path::PathBuf),
}
impl Backing {
    fn decoder(&self) -> Result<FileDecoder, String> {
        match self {
            Backing::Memory(b) => FileDecoder::open(b.clone()),
            Backing::File(p) => FileDecoder::open_file(p),
        }
    }
}

/// Streamed looping/long source: compressed bytes in memory (or read from the file, music),
/// decoded window ahead of the cursor.
pub struct Stream {
    pub path: String,
    bytes: Backing,
    dec: Option<FileDecoder>,
    pub rate: u32,
    pub source_channels: usize,
    looped: bool,
    /// Virtual frame index of `buf[0]` (loops are concatenated: index keeps growing).
    start: u64,
    buf: VecDeque<[f32; 2]>,
    scratch: Vec<[f32; 2]>,
    ended: bool,
    pub loops: u32,
    /// File frame of virtual frame 0 (the stream started there).
    first: u64,
    /// Decoded frames still to drop after a seek (it lands on a packet start).
    skip: u64,
    /// Frames in the file (FLAC STREAMINFO), for the play position of a loop.
    file_frames: Option<u64>,
}
impl Stream {
    pub fn open(path: &str, bytes: Vec<u8>, looped: bool) -> Result<Self, String> {
        Self::with_backing(path, Backing::Memory(bytes.into()), looped)
    }
    /// Stream `file` from disk (the compressed file is not kept in memory; a loop
    /// reopens it). `path` names it in reports.
    pub fn open_file(path: &str, file: &std::path::Path, looped: bool) -> Result<Self, String> {
        Self::with_backing(path, Backing::File(file.to_owned()), looped)
    }
    /// [`Stream::open_file`] starting at file frame `first` (the original
    /// director starts a returning song at its stored Block offset). A seek failure is an error.
    pub fn open_file_at(path: &str, file: &std::path::Path, looped: bool, first: u64) -> Result<Self, String> {
        Self::with_backing_at(path, Backing::File(file.to_owned()), looped, first)
    }
    /// [`Stream::open`] starting at file frame `first`.
    pub fn open_at(path: &str, bytes: Vec<u8>, looped: bool, first: u64) -> Result<Self, String> {
        Self::with_backing_at(path, Backing::Memory(bytes.into()), looped, first)
    }
    fn with_backing(path: &str, bytes: Backing, looped: bool) -> Result<Self, String> {
        Self::with_backing_at(path, bytes, looped, 0)
    }
    fn with_backing_at(path: &str, bytes: Backing, looped: bool, first: u64) -> Result<Self, String> {
        let mut d = bytes.decoder().map_err(|e| format!("{path}: {e}"))?;
        let file_frames = d.declared_frames;
        let (first, skip) = match (first, file_frames) {
            (0, _) => (0, 0),
            (f, Some(n)) if f >= n => return Err(format!("{path}: start frame {f} past the end ({n} frames)")),
            (f, _) => {
                let at = d.seek_frame(f).map_err(|e| format!("{path}: seek to frame {f}: {e}"))?;
                (f, f - at)
            }
        };
        let mut s = Stream { path: path.to_owned(), rate: d.rate, source_channels: d.channels, bytes, dec: Some(d), looped, start: 0, buf: VecDeque::new(), scratch: Vec::new(), ended: false, loops: 0, first, skip, file_frames };
        s.fill(0, (STREAM_AHEAD_S * s.rate as f64) as u64)?;
        Ok(s)
    }
    /// Decode until frames up to `cursor + ahead` are present; drop frames before `cursor - 2`.
    fn fill(&mut self, cursor: u64, ahead: u64) -> Result<(), String> {
        while self.start + 2 < cursor && !self.buf.is_empty() {
            self.buf.pop_front();
            self.start += 1;
        }
        while !self.ended && self.start + (self.buf.len() as u64) < cursor + ahead {
            self.scratch.clear();
            let more = match self.dec.as_mut() {
                Some(d) => d.next_into(&mut self.scratch)?,
                None => false,
            };
            if self.skip > 0 {
                // Frames between the seek's packet start and the asked frame.
                let n = (self.skip as usize).min(self.scratch.len());
                self.scratch.drain(..n);
                self.skip -= n as u64;
            }
            self.buf.extend(self.scratch.drain(..));
            if !more {
                if self.looped {
                    self.dec = Some(self.bytes.decoder()?); // Reopen the backing
                    self.loops += 1;
                } else {
                    self.ended = true;
                }
            }
        }
        Ok(())
    }
    /// File frame at virtual frame `pos` (a loop wraps to the file start;
    /// without a declared length the unwrapped frame).
    pub fn file_frame(&self, pos: u64) -> u64 {
        match self.file_frames {
            Some(n) if n > 0 && self.looped => (self.first + pos) % n,
            _ => self.first + pos,
        }
    }
    /// Resident bytes: compressed file (0 when read from disk, music HOOK) + decoded window.
    pub fn bytes(&self) -> usize {
        let file = match &self.bytes {
            Backing::Memory(b) => b.len(),
            Backing::File(_) => 0,
        };
        file + self.buf.capacity() * 8
    }
}

pub enum Source {
    Clip(Arc<Clip>),
    Stream(Box<Stream>),
    /// A voice reserved by [`Mixer::reserve`] while its file loads off the frame thread.
    /// It stays silent at frame zero until [`Mixer::fill`] supplies its source.
    /// Stop, set_matrix and playing still apply to the reserved voice.
    Pending,
}
impl Source {
    fn rate(&self) -> u32 {
        match self {
            Source::Clip(c) => c.rate,
            Source::Stream(s) => s.rate,
            Source::Pending => 0,
        }
    }
    fn mono(&self) -> bool {
        match self {
            Source::Clip(c) => c.source_channels == 1,
            Source::Stream(s) => s.source_channels == 1,
            Source::Pending => false,
        }
    }
}

/// How one voice plays (all values from the selected sounds.txt row except where marked).
#[derive(Clone, Debug)]
pub struct VoiceSpec {
    /// volume/255 x channel chain product.
    pub gain: f32,
    pub pitch_percent: u32,
    pub fade_in_ticks: i64,
    pub fade_out_ticks: i64,
    pub looped: bool,
    /// Loop restart frame of a one-shot clip (`Block 1` when inside the file, else 0). HYPOTHESIS.
    pub loop_start: u64,
    pub is_2d: bool,
    /// Channel-group bus from [`Mixer::bus`]; None mixes straight into the output.
    pub bus: Option<usize>,
}

/// Parameters of one soundchannels.json `compressor` node (`threshold`, `attack`, `release`, `gainmakeup`).
/// Units, ranges and defaults as in the FMOD Ex API docs [4]: threshold dB [-60, 0] default 0, attack ms
/// [10, 200] default 50, release ms [20, 1000] default 50, make-up gain dB [0, 30] default 0. A value outside
/// its range keeps the default.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct CompressorParams {
    pub threshold_db: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub makeup_db: f32,
}
impl Default for CompressorParams {
    fn default() -> Self {
        CompressorParams { threshold_db: 0.0, attack_ms: 50.0, release_ms: 50.0, makeup_db: 0.0 }
    }
}
impl CompressorParams {
    /// From the node's `parameters` (`threshold`, `attack`, `release`, `gainmakeup`); also returns
    /// the values that were skipped as out of range.
    pub fn from_node(get: impl Fn(&str) -> Option<f64>) -> (Self, Vec<String>) {
        let mut p = CompressorParams::default();
        let mut skipped = Vec::new();
        for (name, slot, lo, hi) in [
            ("threshold", &mut p.threshold_db, -60.0f32, 0.0f32),
            ("attack", &mut p.attack_ms, 10.0, 200.0),
            ("release", &mut p.release_ms, 20.0, 1000.0),
            ("gainmakeup", &mut p.makeup_db, 0.0, 30.0),
        ] {
            if let Some(v) = get(name) {
                let v = v as f32;
                if !v.is_finite() || v < lo || v > hi {
                    skipped.push(format!("{name} {v}"));
                } else {
                    *slot = v;
                }
            }
        }
        (p, skipped)
    }
}

/// Ratio (dB/dB). AUTHORED: the node has no ratio and [4] describes a limiter, so infinite.
pub const COMPRESSOR_RATIO: f32 = f32::INFINITY;
/// Knee width (dB). AUTHORED: no knee parameter; hard knee.
pub const COMPRESSOR_KNEE_DB: f32 = 0.0;
/// AUTHORED: a smoothed gain reduction below this (dB) is set to 0 (no subnormal release tail).
pub const COMPRESSOR_GR_FLOOR_DB: f32 = 1e-6;

/// Static gain computer of [1]: output level (dB) for input level `x` (dB), threshold `t`, ratio `r`
/// (infinity = limiter), knee width `w` (0 = hard knee).
pub fn compressor_gain_computer_db(x: f32, t: f32, r: f32, w: f32) -> f32 {
    let slope = 1.0 - 1.0 / r; // r = infinity: 1
    let d = x - t;
    if 2.0 * d < -w {
        x
    } else if w > 0.0 && 2.0 * d.abs() <= w {
        x - slope * (d + w / 2.0) * (d + w / 2.0) / (2.0 * w)
    } else {
        x - slope * d // = t + d / r, written so that r = infinity gives t without inf * 0
    }
}

/// One-pole coefficient exp(-1 / (tau fs)) [1]: the step response reaches 1 - 1/e after `ms`.
pub fn compressor_coefficient(ms: f32, rate: u32) -> f32 {
    (-1.0 / (ms as f64 / 1000.0 * rate as f64)).exp() as f32
}

/// The channel-bus compressor. Our implementation of the feed-forward design described in [1]; parameters as
/// named in the game's soundchannels.json; not derived from the FMOD Ex implementation.
///
/// Per stereo frame: peak level `x_G` (dB) -> gain reduction `x_L = x_G - y_G` from the static gain computer
/// -> smooth branching peak detector on `x_L` (attack coefficient while `x_L` rises above the smoothed `y_L`,
/// release coefficient otherwise) -> gain `10^((makeup - y_L) / 20)` on both channels. A new unit starts with
/// no gain reduction.
///
/// [1] D. Giannoulis, M. Massberg, J. D. Reiss, "Digital Dynamic Range Compressor Design — A Tutorial and
///     Analysis", J. Audio Eng. Soc. 60(6), 2012. <https://www.aes.org/e-lib/browse.cfm?elib=16354>
/// [2] U. Zölzer (ed.), "DAFX: Digital Audio Effects", 2nd ed., Wiley, 2011, ISBN 978-0-470-66599-2.
///     <https://www.wiley.com/en-us/DAFX%3A+Digital+Audio+Effects%2C+2nd+Edition-p-9780470665992>
/// [3] J. D. Reiss, A. P. McPherson, "Audio Effects: Theory, Implementation and Application", CRC Press, 2014,
///     ISBN 978-1-4665-6028-4. <https://www.routledge.com/Audio-Effects-Theory-Implementation-and-Application/Reiss-McPherson/p/book/9781466560284>
/// [4] FMOD Ex API, `fmod_dsp.h`, `FMOD_DSP_COMPRESSOR` (parameter meaning only).
///     <https://docs.rs/fmod/0.9.22/rfmod/enum.DspCompressor.html>
#[derive(Clone, Debug)]
pub struct Compressor {
    pub params: CompressorParams,
    attack: f32,
    release: f32,
    /// Detector peak at or below which `x_L` is 0 (threshold minus half the knee, linear): skips the logarithm.
    quiet: f32,
    makeup_lin: f32,
    /// Smoothed gain reduction `y_L` (dB, >= 0).
    gr_db: f32,
    /// Detector input of the last frame (linear).
    peak: f32,
}
impl Compressor {
    pub fn new(params: CompressorParams, rate: u32) -> Self {
        let lin = |db: f32| 10f64.powf(db as f64 / 20.0) as f32;
        Compressor {
            params,
            attack: compressor_coefficient(params.attack_ms, rate),
            release: compressor_coefficient(params.release_ms, rate),
            quiet: lin(params.threshold_db - COMPRESSOR_KNEE_DB / 2.0),
            makeup_lin: lin(params.makeup_db),
            gr_db: 0.0,
            peak: 0.0,
        }
    }
    /// Process stereo frames in place.
    pub fn process(&mut self, buf: &mut [[f32; 2]]) {
        let t = self.params.threshold_db;
        for f in buf {
            // AUTHORED: linked stereo (larger channel magnitude), instantaneous peak detector; a NaN pair reads
            // as silence, +-inf as the largest finite level.
            let p = f[0].abs().max(f[1].abs());
            let p = if p > f32::MAX { f32::MAX } else if p >= 0.0 { p } else { 0.0 };
            self.peak = p;
            let x_l = if p > self.quiet {
                let x_g = 20.0 * p.log10();
                (x_g - compressor_gain_computer_db(x_g, t, COMPRESSOR_RATIO, COMPRESSOR_KNEE_DB)).max(0.0)
            } else {
                0.0
            };
            let a = if x_l > self.gr_db { self.attack } else { self.release };
            self.gr_db = a * self.gr_db + (1.0 - a) * x_l;
            if self.gr_db < COMPRESSOR_GR_FLOOR_DB {
                self.gr_db = 0.0;
            }
            let g = self.gain();
            f[0] *= g;
            f[1] *= g;
        }
    }
    /// The linear gain applied to the last processed frame (make-up included).
    pub fn gain(&self) -> f32 {
        if self.gr_db == 0.0 { self.makeup_lin } else { self.makeup_lin * (-self.gr_db * (std::f32::consts::LN_10 / 20.0)).exp() }
    }
    /// (smoothed gain reduction dB, last detector peak dBFS).
    pub fn state(&self) -> (f32, f32) {
        (self.gr_db, 20.0 * self.peak.max(1e-12).log10())
    }
}

/// One channel group: its compressors (in node order) and its parent bus.
struct Bus {
    id: String,
    /// The volume class of the bus (from its channel path).
    class: Class,
    parent: Option<usize>,
    depth: usize,
    comps: Vec<Compressor>,
    buf: Vec<[f32; 2]>,
    /// gains: The options sliders set the channel's target volume multiplier. The mixer ramps
    /// from the previous block's multiplier to that target over one block.
    mul: f32,
    mul_target: f32,
}

/// Playback lifetime, independent of the row's channel and volume class.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VoiceScope {
    Unscoped,
    Gameplay,
    Menu,
    Bestiary,
    Cinematic,
}

struct Voice {
    id: u64,
    scope: VoiceScope,
    src: Source,
    spec: VoiceSpec,
    pos: f64,
    step: f64,
    env: f32,
    env_step: f32,
    done: bool,
    /// Sounds.txt `Priority` of the voice (higher = kept; voices started without one: 255).
    /// +[`LOCAL_PLAYER_PRIORITY_BONUS`] when the sound belongs to the local player's unit.
    priority: i64,
    /// Squared listener distance of the sound (0: centred / no unit); the steal rule releases
    /// the farther of two equal-priority voices first (see [`Mixer::reserve_prio`]).
    dist2: f32,
    /// 3D voice gains (audio `spatial::Profile::matrix` layout: input channel i
    /// -> [2i] left, [2i+1] right; attenuation included). None: centred (the source frame as is).
    matrix: Option<[f32; 4]>,
    /// The matrix the last block ended on when [`Mixer::set_matrix`] replaced it
    /// since; the next block ramps linearly from it to `matrix` (no step). None: no change pending.
    ramp: Option<[f32; 4]>,
    /// The source has one channel (decoded as [s, s]): only input channel 0 is routed.
    mono: bool,
    /// steam_mixer: point directions and game falloff gain for Steam Audio (None: the matrix above). Used only
    /// while Steam Audio is attached; a voice without free Steam slots for all its points keeps `matrix`.
    steer: Option<Steer>,
    /// duration: sounds.txt `Duration` as output frames left to play (None: no limit). Counted from the fill
    /// (a held voice does not count down). At 0 the voice ends through the row's `Fade Out` (see
    /// [`Mixer::set_duration`]).
    life: Option<u64>,
}
impl Voice {
    /// Frame `i` of the source, or None past a non-looping end.
    fn frame(&self, i: u64) -> Option<[f32; 2]> {
        match &self.src {
            Source::Clip(c) => {
                let n = c.frames.len() as u64;
                if i < n {
                    Some(c.frames[i as usize])
                } else if self.spec.looped {
                    let ls = if self.spec.loop_start < n { self.spec.loop_start } else { 0 };
                    Some(c.frames[(ls + (i - n) % (n - ls)) as usize])
                } else {
                    None
                }
            }
            Source::Pending => Some([0.0; 2]),
            Source::Stream(s) => {
                if i < s.start {
                    Some([0.0; 2])
                } else {
                    let k = (i - s.start) as usize;
                    match s.buf.get(k) {
                        Some(f) => Some(*f),
                        None if s.ended => None,
                        None => Some([0.0; 2]), // underrun: silence (counted by the mixer)
                    }
                }
            }
        }
    }
}

/// steam_mixer: one positioned voice's Steam Audio input: one point per channel of the game's pan law, each a
/// direction from the listener in Steam Audio's listener space (x right, y up, -z ahead; phonon.h), and the
/// game's distance gain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Steer {
    /// Point directions; `points` of them are used.
    pub dir: [[f32; 3]; 2],
    /// 1: a mono voice without spread (one point). 2: a stereo voice (one point per source channel), or a
    /// mono voice with spread (the source in both points at half level, as the game's matrix averages its
    /// two virtual channels).
    pub points: usize,
    pub gain: f32,
}

/// The game's listener-relative vector `rel` (tables `voice_matrix_hd`: x and y on the game's sound
/// plane, the listener `listener_y` above it on y) as Steam points, for a row's `Spread` (degrees) and the
/// source's channel count.
/// - SOURCE (spatial `mode2_matrix`, the game's pan law): direction `[x / d, (listener_y - y) / d]`; a
///   source has `channels` virtual channels, 2 for a mono source with spread; virtual channel i of n is
///   turned by `((2i / (n - 1)) - 1) * -0.5 * spread` (none without spread) and pans by its first axis.
/// - Here the whole turned vector is kept (the game keeps only its side component) and becomes a Steam
///   direction: first axis = x (right). HYPOTHESIS: the second axis, the one the spread rotation turns
///   into, is the listener's ahead axis (-z). The game's vector has no height, so the elevation is 0.
/// - None for a zero or non-finite distance, or a channel count other than 1 or 2.
pub fn steer_from_rel(rel: [f32; 3], listener_y: f32, gain: f32, spread: i64, channels: usize) -> Option<Steer> {
    let x = rel[0];
    let ahead = listener_y - rel[1];
    let d = (x * x + ahead * ahead + rel[2] * rel[2]).sqrt();
    if !d.is_finite() || d <= 0.0 || !gain.is_finite() || !(1..=2).contains(&channels) {
        return None;
    }
    let (side, ahead) = (x / d, ahead / d);
    let spread = spread.clamp(0, 360) as f32;
    let n = if channels == 1 && spread != 0.0 { 2 } else { channels };
    let radians = spread * std::f32::consts::PI / 180.0;
    let mut dir = [[0.0f32; 3]; 2];
    for (i, out) in dir.iter_mut().enumerate().take(n) {
        let angle = if spread != 0.0 && n != 1 { (((2.0 * i as f32 / (n - 1) as f32) - 1.0) * -0.5) * radians } else { 0.0 };
        let (sin, cos) = ((angle as f64).sin() as f32, (angle as f64).cos() as f32);
        // Same rotation as the game's side term (cos * side - sin * ahead), completed by its second row.
        let s2 = cos * side - sin * ahead;
        let a2 = sin * side + cos * ahead;
        *out = [s2, 0.0, -a2];
    }
    Some(Steer { dir, points: n, gain })
}

/// Counters for the report.
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct MixStats {
    pub started: u64,
    pub rejected: u64,
    pub finished: u64,
    pub clipped_samples: u64,
    pub underrun_frames: u64,
    pub rendered_frames: u64,
    /// Tap blocks dropped because a consumer queue was full (the mixer never waits on a tap).
    pub tap_dropped: u64,
    /// Voices released for a higher-priority start at a full cap.
    pub stolen: u64,
    /// steam_mixer: point blocks rendered by Steam Audio, and positioned voice blocks that found no free
    /// Steam slot (rendered by the matrix).
    pub steam_blocks: u64,
    pub steam_no_slot: u64,
}

/// One mixed block as it leaves the mixer (exactly what the device or the offline sink gets).
#[derive(Debug)]
pub struct TapBlock {
    /// Sample-clock index (frames since the mixer started) of the block's first frame.
    pub first_frame: u64,
    pub rate: u32,
    pub channels: u16,
    /// Interleaved f32, clamped to [-1, 1].
    pub samples: Vec<f32>,
}

pub struct Mixer {
    pub rate: u32,
    voices: Vec<Voice>,
    next_id: u64,
    /// `2D voice count` / `3D voice count` (soundsettings.json); beyond them a start is refused
    /// (HYPOTHESIS: the game's admission rule is not recovered).
    pub caps: [usize; 2],
    pub stats: MixStats,
    /// Frames rendered so far (the sample clock of [`TapBlock::first_frame`]).
    pub clock: u64,
    taps: Vec<std::sync::mpsc::SyncSender<Arc<TapBlock>>>,
    /// Offline mode with a device open: the device render outputs zeros and advances nothing;
    /// only [`Mixer::pull`] advances the mix (the recorder's fixed frame step).
    pub held: bool,
    buses: Vec<Bus>,
    /// Bus indices deepest first (children before parents).
    order: Vec<usize>,
    /// Output scratch (stereo), reused across renders.
    direct: Vec<[f32; 2]>,
    /// Per-class gain (Sound, Music, Ui) now and its target (ramped over one block).
    class_gain: [f32; 3],
    class_target: [f32; 3],
    // Bestiary Effects and Ambience multiply the existing channel and class gains.
    bestiary_gain: [f32; 2],
    bestiary_target: [f32; 2],
    /// Bestiary ducking is independent of user gains. Position is the number of
    /// sample frames toward silence on a half-second linear ramp.
    music_ducked: bool,
    music_duck_position: u32,
    /// Pause holds Sound-class voices outside the menu and Bestiary; their buses still apply normally.
    pub hold_sound: bool,
    /// live (options row Sound On off): the output is silent, every voice plays on unheard (taps and the
    /// recorder get the silence too). HOST POLICY: a hard switch at the next block, no fade.
    pub mute: bool,
    /// live (options row Sound Compressor off): the channel compressors pass the signal unchanged; their
    /// state is kept for when they come back.
    pub bypass_compressors: bool,
    /// When set, every bus's input before its compressor nodes is appended per mixed
    /// block (frames mixed so far, per bus index; a bus built later is zero-padded to the common clock).
    bus_capture: Option<(usize, Vec<Vec<[f32; 2]>>)>,
    /// gains: runtime volume multipliers by channel id (also for channels whose bus is not built yet).
    chan_mul: std::collections::HashMap<String, f32>,
    /// gains: per bus (chain product at the last block, chain product target), reused each block.
    chain: Vec<(f32, f32)>,
    /// At a full cap a start releases the lowest-priority voice of its class when that voice's
    /// sounds.txt `Priority` is below its own (else the start is refused). False: refuse only (the old rule).
    pub steal: bool,
    /// (released voice, its priority) of the last start that stole one (the caller logs it).
    pub last_stolen: Option<(u64, i64)>,
    /// steam_mixer: Steam Audio for positioned voices (None: the matrix path for every voice).
    #[cfg(feature = "steam-audio")]
    steam: Option<Box<crate::steam_mixer::Steam>>,
    /// steam_mixer: mixed frames not yet handed out (Steam Audio mixes whole blocks).
    carry: VecDeque<[f32; 2]>,
    /// steam_mixer: why Steam Audio was detached during a render (the owner prints it once and clears it).
    pub steam_failed: Option<String>,
    /// Device-only cues (the recording start / stop cue), mixed by [`Mixer::render_device`] after
    /// [`Mixer::render`] has sent the block to the taps. They never reach a tap, [`Mixer::pull`] or a WAV capture.
    monitor: Vec<MonitorCue>,
}

/// One playing device-only cue.
struct MonitorCue {
    clip: Arc<Clip>,
    pos: f64,
    step: f64,
    gain: f32,
    bus: Option<usize>,
}

/// At most this many device-only cues play at once (rapid start / stop drops the oldest).
pub const MONITOR_CUES_MAX: usize = 4;

/// Priority of a voice started without one (loading screen, music): never below a table row.
pub const PRIORITY_UNSET: i64 = 255;
/// pool: priority of a map emitter voice. Map emitters have their own 12-slot pool, chosen by the caller;
/// such a voice is not counted against, refused by or released for the 2D / 3D voice caps.
pub const PRIORITY_EMITTER_POOL: i64 = i64::MIN;
/// Added to a sound's sounds.txt `Priority` when it plays on the local player's own unit.
/// SOURCE: 1.14d `SOUND_PlaySound` (redivivus Source/D2Client/Sound/SoundInst.cpp, MIT).
/// When the unit is the player unit, the priority calculation is
/// `nPriorityByte = Priority + 0x50`.
pub const LOCAL_PLAYER_PRIORITY_BONUS: i64 = 0x50;
pub type Shared = Arc<Mutex<Mixer>>;

/// Volume class of a voice, by its bus's soundchannels.json path. HYPOTHESIS (until
/// the user's check): the options `Music` slider scales the `music` group, `Sound` every other voice
/// (UI clicks included); a voice without a bus is Sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Class {
    Sound = 0,
    Music = 1,
    /// `cursor-ui*` channels: scaled by Sound, but not held by the pause.
    Ui = 2,
}
impl Class {
    /// Class of a group given its parent's: under `music` -> Music; a `cursor-ui` id -> Ui.
    fn of(parent: Class, id: &str) -> Class {
        if parent != Class::Sound {
            parent
        } else if id == "music" {
            Class::Music
        } else if id.contains("cursor-ui") {
            Class::Ui
        } else {
            Class::Sound
        }
    }
}

impl Mixer {
    pub fn new(rate: u32, caps: [usize; 2]) -> Self {
        Mixer {
            rate,
            voices: Vec::new(),
            next_id: 1,
            caps,
            stats: MixStats::default(),
            clock: 0,
            taps: Vec::new(),
            held: false,
            buses: Vec::new(),
            order: Vec::new(),
            direct: Vec::new(),
            class_gain: [1.0; 3],
            class_target: [1.0; 3],
            bestiary_gain: [1.0; 2],
            bestiary_target: [1.0; 2],
            music_ducked: false,
            music_duck_position: 0,
            hold_sound: false,
            mute: false,
            bypass_compressors: false,
            bus_capture: None,
            chan_mul: std::collections::HashMap::new(),
            chain: Vec::new(),
            steal: true,
            last_stolen: None,
            #[cfg(feature = "steam-audio")]
            steam: None,
            carry: VecDeque::new(),
            steam_failed: None,
            monitor: Vec::new(),
        }
    }
    /// The options sliders as gains (Sound, Music); Ui follows Sound. Applied as a
    /// linear ramp over the next rendered block (no click), live for playing voices.
    pub fn set_class_gains(&mut self, sound: f32, music: f32) {
        let clean = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        let sound = clean(sound);
        let music = clean(music);
        self.class_target = [sound, music, sound];
    }
    /// Update the two Bestiary voice scopes. Live voices ramp over the next mix
    /// block, while a scope without a playing voice starts at its saved level.
    pub fn set_bestiary_volumes(&mut self, effects_pct: u8, ambience_pct: u8) {
        self.bestiary_target = [effects_pct, ambience_pct].map(|pct| f32::from(pct.min(100)) / 100.0);
        for (i, scope) in [VoiceScope::Bestiary, VoiceScope::Cinematic].into_iter().enumerate() {
            if !self.voices.iter().any(|v| v.scope == scope && !v.done && !matches!(v.src, Source::Pending)) {
                self.bestiary_gain[i] = self.bestiary_target[i];
            }
        }
    }
    /// Duck the music bus for Bestiary without changing the options gains or
    /// stopping its voices. An interrupted fade reverses from its current sample.
    pub fn set_music_ducked(&mut self, ducked: bool) {
        self.music_ducked = ducked;
    }
    /// gains: set a channel's runtime volume multiplier (an options slider value / 100): the group volume
    /// becomes json `volume` x multiplier, so it scales every sound of that channel and of its child channels,
    /// before the channel DSP. Clamped to [0, 1]. Ramped linearly over the next block; live for
    /// playing voices. Kept for a channel whose bus is built later. Returns whether the channel has a bus now.
    pub fn set_channel_multiplier(&mut self, id: &str, value: f32) -> bool {
        let m = if value.is_finite() { value.clamp(0.0, 1.0) } else { 1.0 };
        self.chan_mul.insert(id.to_owned(), m);
        match self.buses.iter_mut().find(|b| b.id == id) {
            Some(b) => {
                b.mul_target = m;
                true
            }
            None => false,
        }
    }
    /// gains: a channel's runtime volume multiplier target (1.0 when never set).
    pub fn channel_multiplier(&self, id: &str) -> f32 {
        self.chan_mul.get(id).copied().unwrap_or(1.0)
    }
    /// Class of a voice's bus (None: Sound).
    pub fn class_of(&self, bus: Option<usize>) -> Class {
        bus.and_then(|i| self.buses.get(i)).map_or(Class::Sound, |b| b.class)
    }
    /// Whether `bus` sits on `sfx/ambient` or any child bus under it
    /// (`sfx/ambient/scene-2d_hd`, `sfx/ambient/event-3d_hd`, `sfx/ambient/environment-objects_hd`, etc.).
    pub fn is_ambient_bus(&self, bus: Option<usize>) -> bool {
        let mut at = bus;
        while let Some(i) = at {
            let Some(b) = self.buses.get(i) else { break };
            if b.id == "sfx/ambient" || b.id.starts_with("sfx/ambient/") {
                return true;
            }
            at = b.parent;
        }
        false
    }
    /// The bus of a channel path (leaf first, root last; each with its compressor nodes in node
    /// order), created on first use. Returns the leaf's index.
    pub fn bus(&mut self, path: &[(String, Vec<CompressorParams>)]) -> usize {
        let mut parent = None;
        let mut class = Class::Sound;
        for (depth, (id, comps)) in path.iter().rev().enumerate() {
            class = Class::of(class, id);
            let at = match self.buses.iter().position(|b| &b.id == id) {
                Some(i) => i,
                None => {
                    let comps = comps.iter().map(|p| Compressor::new(*p, self.rate)).collect();
                    let mul = self.chan_mul.get(id).copied().unwrap_or(1.0);
                    self.buses.push(Bus { id: id.clone(), class, parent, depth, comps, buf: Vec::new(), mul, mul_target: mul });
                    let buses = &self.buses;
                    let mut order: Vec<usize> = (0..buses.len()).collect();
                    order.sort_by_key(|&i| std::cmp::Reverse(buses[i].depth));
                    self.order = order;
                    self.buses.len() - 1
                }
            };
            parent = Some(at);
        }
        parent.expect("bus path is not empty")
    }
    /// (channel id, [(compressor params, smoothed gain reduction dB, last detector peak dBFS)]) of every bus,
    /// for the report.
    pub fn bus_states(&self) -> Vec<(String, Vec<(CompressorParams, f32, f32)>)> {
        self.buses.iter().map(|b| (b.id.clone(), b.comps.iter().map(|c| { let (gr, peak) = c.state(); (c.params, gr, peak) }).collect())).collect()
    }
    /// New consumer of every mixed block (bounded to `capacity` blocks; when full, blocks are
    /// dropped and counted in `stats.tap_dropped`, never waited for). A dropped receiver is removed.
    pub fn tap(&mut self, capacity: usize) -> std::sync::mpsc::Receiver<Arc<TapBlock>> {
        let (tx, rx) = std::sync::mpsc::sync_channel(capacity.max(1));
        self.taps.push(tx);
        rx
    }
    /// The device callback's render: zeros while held, else [`Mixer::render`]. Then the device-only cues
    /// are added: [`Mixer::render`] has already sent this block to the taps, so the recorder never
    /// receives them.
    pub fn render_device(&mut self, out: &mut [f32], channels: usize) {
        if self.held {
            out.fill(0.0);
        } else {
            self.render(out, channels);
        }
        self.mix_monitor(out, channels);
    }
    /// Play `clip` on the playback device only (never in a tap block, [`Mixer::pull`] output or WAV
    /// capture). `gain` is the row and channel gain. The volume class of `bus` (cursor-ui: Ui, scaled by Sound
    /// and not held by the pause) and the runtime channel multipliers of its chain apply as for a voice. The
    /// bus DSP nodes are not applied. Sound On off (`mute`) silences and drops the cues.
    pub fn monitor_cue(&mut self, clip: Arc<Clip>, gain: f32, pitch_percent: u32, bus: Option<usize>) {
        let step = clip.rate as f64 / self.rate.max(1) as f64 * pitch_percent.max(1) as f64 / 100.0;
        let gain = if gain.is_finite() { gain.max(0.0) } else { 0.0 };
        if self.monitor.len() >= MONITOR_CUES_MAX {
            self.monitor.remove(0);
        }
        self.monitor.push(MonitorCue { clip, pos: 0.0, step, gain, bus });
    }
    /// Device-only cues still playing.
    pub fn monitor_cues(&self) -> usize {
        self.monitor.len()
    }
    fn mix_monitor(&mut self, out: &mut [f32], channels: usize) {
        if self.monitor.is_empty() {
            return;
        }
        if self.mute {
            self.monitor.clear(); // live: Sound On off
            return;
        }
        let channels = channels.max(1);
        let frames = out.len() / channels;
        let mut cues = std::mem::take(&mut self.monitor);
        for c in &mut cues {
            let class = c.bus.and_then(|i| self.buses.get(i)).map_or(Class::Sound, |b| b.class) as usize;
            let (mut chain, mut at) = (1.0f32, c.bus);
            while let Some(k) = at {
                let Some(b) = self.buses.get(k) else { break };
                chain *= b.mul_target;
                at = b.parent;
            }
            let g = c.gain * self.class_target[class] * chain;
            for f in 0..frames {
                let i = c.pos as usize;
                let Some(a) = c.clip.frames.get(i).copied() else { break };
                let b = c.clip.frames.get(i + 1).copied().unwrap_or([0.0; 2]);
                let t = (c.pos - i as f64) as f32;
                let s = [(a[0] + (b[0] - a[0]) * t) * g, (a[1] + (b[1] - a[1]) * t) * g];
                let s = [
                    if s[0].is_finite() { s[0] } else { 0.0 },
                    if s[1].is_finite() { s[1] } else { 0.0 },
                ];
                if channels >= 2 {
                    out[f * channels] = (out[f * channels] + s[0]).clamp(-1.0, 1.0);
                    out[f * channels + 1] = (out[f * channels + 1] + s[1]).clamp(-1.0, 1.0);
                } else {
                    out[f] = (out[f] + (s[0] + s[1]) * 0.5).clamp(-1.0, 1.0);
                }
                c.pos += c.step;
            }
        }
        cues.retain(|c| (c.pos as usize) < c.clip.frames.len());
        self.monitor = cues;
    }
    /// Device-free pull: pump streams, render `frames` stereo frames now (sent to the taps too).
    pub fn pull(&mut self, frames: usize) -> Result<Vec<f32>, String> {
        self.pump()?;
        let mut out = vec![0.0; frames * 2];
        self.render(&mut out, 2);
        Ok(out)
    }
    pub fn active(&self) -> usize {
        self.voices.len()
    }
    pub fn start(&mut self, src: Source, spec: VoiceSpec) -> Option<u64> {
        self.start_at(src, spec, None)
    }
    /// [`Mixer::start`] with 3D voice gains from the first sample (see [`Mixer::set_matrix`]).
    pub fn start_at(&mut self, src: Source, spec: VoiceSpec, matrix: Option<[f32; 4]>) -> Option<u64> {
        self.start_at_prio(src, spec, matrix, PRIORITY_UNSET)
    }
    /// [`Mixer::start_at`] with the row's sounds.txt `Priority` (see [`Mixer::reserve_prio`]).
    pub fn start_at_prio(&mut self, src: Source, spec: VoiceSpec, matrix: Option<[f32; 4]>, priority: i64) -> Option<u64> {
        let loop_start = spec.loop_start;
        let id = self.reserve_prio(spec, priority)?;
        self.fill(id, src, loop_start, matrix);
        Some(id)
    }
    /// load: a voice slot for a file still loading (caps as [`Mixer::start_at`]; the voice holds its
    /// place and id). None: refused by the voice cap.
    pub fn reserve(&mut self, spec: VoiceSpec) -> Option<u64> {
        self.reserve_prio(spec, PRIORITY_UNSET)
    }
    /// [`Mixer::reserve`] with the row's sounds.txt `Priority` (plus
    /// [`LOCAL_PLAYER_PRIORITY_BONUS`] for the local player's own sounds). At a full cap of its class
    /// (2D / 3D; music, map emitters and looping ambient beds are outside the caps) the start takes the place
    /// of the weakest voice (lowest priority, then farthest, then oldest; the 1.14d order) when that one's
    /// priority is strictly below its own; else it is refused (ties: HYPOTHESIS, see [`Mixer::reserve_scoped`]).
    /// The release is immediate (no fade; 1.14d saves and later resumes a stolen loop: not ported).
    pub fn reserve_prio(&mut self, spec: VoiceSpec, priority: i64) -> Option<u64> {
        self.reserve_scoped(spec, priority, VoiceScope::Unscoped)
    }

    /// Reserve with a playback lifetime while keeping the row's bus, priority and voice caps.
    pub fn reserve_scoped(&mut self, spec: VoiceSpec, priority: i64, scope: VoiceScope) -> Option<u64> {
        let class = if spec.is_2d { 0 } else { 1 };
        // Level music is not counted against or refused by the voice caps
        // (HYPOTHESIS: the game streams music on its own path; a cross-fade holds two songs).
        // pool: map emitter voices are outside the caps too (their own pool).
        // Looping 2D ambient beds (`sfx/ambient/*`, e.g. scene-2d wind/rain beds, `prio=100`)
        // are exempt from the 4-slot 2D transient voice cap so rapid UI scroll/click bursts
        // (`sfx/cursor-ui_hd`, `prio=255`) can never steal or silence ambient beds.
        // 3D ambient/object loops remain bounded by the 3D voice cap (`soundsettings.json`).
        let exempt_bus = |bus: Option<usize>, is_2d: bool, looped: bool, prio: i64| {
            self.class_of(bus) == Class::Music
                || prio == PRIORITY_EMITTER_POOL
                || (is_2d && looped && self.is_ambient_bus(bus))
        };
        let exempt = exempt_bus(spec.bus, spec.is_2d, spec.looped, priority);
        let new_is_ui = self.class_of(spec.bus) == Class::Ui;
        let counted = |v: &&Voice| !v.done && v.spec.is_2d == spec.is_2d && !exempt_bus(v.spec.bus, v.spec.is_2d, v.spec.looped, v.priority);
        if !exempt && self.voices.iter().filter(counted).count() >= self.caps[class] {
            // events (SOURCE: 1.14d `SOUND_FindAvailableChannel` / `SOUND_IsChannelAvailable`, redivivus
            // Source/D2Client/Sound/SoundInst.cpp, MIT): the candidate is the weakest playing voice of the class:
            // lowest priority, then the farthest from the listener, then the oldest. The start takes its place
            // only when its own priority is strictly higher. A tie compares pool slot addresses in 1.14d (the
            // 200-slot order is not modelled here): refused, HYPOTHESIS. The D2R order of its general voices is
            // not read; D2R parity of this order is a HYPOTHESIS (pool covers the map emitters only).
            let victim = if self.steal {
                let fading = |v: &Voice| v.env_step < 0.0;
                self.voices
                    .iter()
                    .filter(counted)
                    // audio-voice-stealing HOST POLICY: a UI start never takes a looping non-UI voice.
                    .filter(|v| !(new_is_ui && v.spec.looped && self.class_of(v.spec.bus) != Class::Ui))
                    // Prefer already fading-out tails before stealing live active voices, then lowest
                    // priority, farthest distance, and oldest voice.
                    .min_by(|a, b| {
                        (!fading(a))
                            .cmp(&!fading(b))
                            .then(a.priority.cmp(&b.priority))
                            .then(b.dist2.total_cmp(&a.dist2))
                            .then(a.id.cmp(&b.id))
                    })
                    .filter(|v| v.priority < priority || (fading(v) && v.priority <= priority))
                    .map(|v| (v.id, v.priority))
            } else {
                None
            };
            let Some((vid, vp)) = victim else {
                self.stats.rejected += 1;
                return None;
            };
            if let Some(v) = self.voices.iter_mut().find(|v| v.id == vid) {
                v.done = true;
            }
            self.stats.stolen += 1;
            self.last_stolen = Some((vid, vp));
        }
        let id = self.next_id;
        self.next_id += 1;
        self.voices.push(Voice { id, scope, src: Source::Pending, spec, pos: 0.0, step: 0.0, env: 0.0, env_step: 0.0, done: false, priority, dist2: 0.0, matrix: None, ramp: None, mono: false, steer: None, life: None });
        Some(id)
    }
    /// load: give a reserved voice its source; it starts at its first frame now (the fade-in starts
    /// here). `loop_start` replaces the spec's (known once the file is decoded). False: the voice was
    /// stopped while it loaded (or is not a reserved voice); `src` is dropped.
    pub fn fill(&mut self, id: u64, src: Source, loop_start: u64, matrix: Option<[f32; 4]>) -> bool {
        let rate = self.rate as f64;
        let Some(v) = self.voices.iter_mut().find(|v| v.id == id && !v.done && matches!(v.src, Source::Pending)) else { return false };
        v.spec.gain = if v.spec.gain.is_finite() { v.spec.gain.max(0.0) } else { 0.0 };
        v.step = src.rate() as f64 / rate.max(1.0) * v.spec.pitch_percent.max(1) as f64 / 100.0;
        let fade_frames = v.spec.fade_in_ticks as f64 / COUNTER_HZ * rate;
        (v.env, v.env_step) = if fade_frames >= 1.0 { (0.0, (1.0 / fade_frames) as f32) } else { (1.0, 0.0) };
        v.spec.loop_start = loop_start;
        v.mono = src.mono();
        v.matrix = matrix;
        v.src = src;
        self.stats.started += 1;
        true
    }
    /// load: the voice is reserved and still waits for its file.
    pub fn pending(&self, id: u64) -> bool {
        self.voices.iter().any(|v| v.id == id && !v.done && matches!(v.src, Source::Pending))
    }
    /// Cancel a scope at a UI boundary, including pending file loads and voices already fading out.
    pub fn cancel_scope(&mut self, scope: VoiceScope) {
        let before = self.voices.len();
        self.voices.retain(|v| v.scope != scope);
        self.stats.finished += (before - self.voices.len()) as u64;
        // Steam's carry contains already-mixed samples, so it cannot be filtered by voice.
        self.carry.clear();
    }

    /// Remove one reserved or playing voice before the next mix. Already mixed output stays queued.
    pub fn cancel(&mut self, id: u64) -> bool {
        let Some(index) = self.voices.iter().position(|v| v.id == id && !v.done) else {
            return false;
        };
        self.voices.remove(index);
        self.stats.finished += 1;
        true
    }

    /// Stop a voice: linear fade from its present level to 0 over its `Fade Out` ticks, else at once.
    /// A voice already fading out keeps its fade (a second stop does not stretch the tail).
    pub fn stop(&mut self, id: u64) {
        let rate = self.rate as f64;
        if let Some(v) = self.voices.iter_mut().find(|v| v.id == id && v.env_step >= 0.0) {
            if matches!(v.src, Source::Pending) {
                v.done = true; // load: stopped before its file arrived: nothing to fade
                return;
            }
            let frames = v.spec.fade_out_ticks as f64 / COUNTER_HZ * rate;
            if frames >= 1.0 {
                v.env_step = -(v.env.max(1e-6) / frames as f32);
            } else {
                v.done = true;
            }
        }
    }
    /// duration: limit a reserved or playing voice to the row's sounds.txt `Duration` (`ticks` of the
    /// [`COUNTER_HZ`] audio counter, the unit of `Delay`, `Fade In` and `Fade Out`; 0 or less: no limit).
    /// SOURCE: 1.14d `UpdateAllChannels` (redivivus Source/D2Client/Sound/SoundInst.cpp, MIT) keeps a playing
    /// channel only while `!Duration || now - start <= Duration`, else stops it; a `Loop` row is re-armed only
    /// when its `Duration` is 0. So a looping row with a `Duration` (Act II town crickets
    /// `event_town_2_day_hd_1`, Act I night `event_wild_night_hd_1`, Act III frogs) plays for `Duration` ticks,
    /// not forever. HOST POLICY: the end uses the row's `Fade Out` (1.14d stops without a fade; a hard cut of a
    /// looping clip clicks); D2R parity of the stop is a HYPOTHESIS. Counted in this mixer's output frames
    /// from the fill (1.14d counts from the scheduled start, after `Delay`). False: no such voice.
    pub fn set_duration(&mut self, id: u64, ticks: i64) -> bool {
        let frames = (ticks > 0).then(|| (ticks as f64 / COUNTER_HZ * self.rate as f64).round().max(1.0) as u64);
        match self.voices.iter_mut().find(|v| v.id == id && !v.done) {
            Some(v) => {
                v.life = frames;
                true
            }
            None => false,
        }
    }
    /// duration: output frames the voice may still play before its `Duration` ends it (None: no limit or
    /// no such voice).
    pub fn duration_left(&self, id: u64) -> Option<u64> {
        self.voices.iter().find(|v| v.id == id && !v.done).and_then(|v| v.life)
    }
    /// Replace a voice's 3D gains (the listener or a tracked unit moved). False: no such voice.
    pub fn set_matrix(&mut self, id: u64, matrix: Option<[f32; 4]>) -> bool {
        match self.voices.iter_mut().find(|v| v.id == id) {
            Some(v) => {
                // Ramp 3D gains over the next mixed block, like class and channel gains, to avoid abrupt
                // level changes while walking past a source such as a Town Portal (HOST POLICY).
                // The original gain interpolation is UNRESOLVED. Multiple updates before a block still
                // ramp from the first saved matrix. Disable with D2R_AUDIO_MATRIX_RAMP=0.
                if matrix_ramp_on() && v.ramp.is_none() && matrix.is_some() {
                    v.ramp = v.matrix;
                }
                v.matrix = matrix;
                true
            }
            None => false,
        }
    }
    /// The voice's squared listener distance (any unit; only the order matters), used by the
    /// steal rule to release the farther of two equal-priority voices. False: no such voice.
    pub fn set_distance(&mut self, id: u64, dist2: f32) -> bool {
        match self.voices.iter_mut().find(|v| v.id == id) {
            Some(v) => {
                v.dist2 = if dist2.is_finite() { dist2.max(0.0) } else { 0.0 };
                true
            }
            None => false,
        }
    }
    /// A voice's gain (`VoiceSpec::gain`: volume/255 x channel chain). None: no such voice.
    pub fn gain(&self, id: u64) -> Option<f32> {
        self.voices.iter().find(|v| v.id == id).map(|v| v.spec.gain)
    }
    /// Replace a voice's gain (the retail quake loop moves its voice volume by at most 6/255 per 40 ms).
    /// False: no such voice.
    pub fn set_gain(&mut self, id: u64, gain: f32) -> bool {
        match self.voices.iter_mut().find(|v| v.id == id) {
            Some(v) => {
                v.spec.gain = if gain.is_finite() { gain.max(0.0) } else { 0.0 };
                true
            }
            None => false,
        }
    }
    /// steam_mixer: replace a voice's Steam Audio input (None: the voice uses its matrix). False: no such voice.
    pub fn set_steer(&mut self, id: u64, steer: Option<Steer>) -> bool {
        match self.voices.iter_mut().find(|v| v.id == id) {
            Some(v) => {
                v.steer = steer;
                true
            }
            None => false,
        }
    }
    /// A voice's pan matrix (None: no such voice; Some(None): centred).
    pub fn matrix_of(&self, id: u64) -> Option<Option<[f32; 4]>> {
        self.voices.iter().find(|v| v.id == id).map(|v| v.matrix)
    }
    /// steam_mixer: a voice's Steam Audio input (None: no such voice, or the voice uses its matrix).
    pub fn steer_of(&self, id: u64) -> Option<Steer> {
        self.voices.iter().find(|v| v.id == id).and_then(|v| v.steer)
    }
    /// steam_mixer: render positioned voices through Steam Audio from the next block on.
    #[cfg(feature = "steam-audio")]
    pub fn attach_steam(&mut self, steam: crate::steam_mixer::Steam) {
        self.steam = Some(Box::new(steam));
    }
    /// steam_mixer: Steam Audio is attached (its output kind).
    pub fn steam_output(&self) -> Option<&'static str> {
        #[cfg(feature = "steam-audio")]
        {
            self.steam.as_ref().map(|s| s.output.name())
        }
        #[cfg(not(feature = "steam-audio"))]
        {
            None
        }
    }
    /// steam_mixer: voices holding a Steam Audio slot now.
    pub fn steam_busy(&self) -> usize {
        #[cfg(feature = "steam-audio")]
        {
            self.steam.as_ref().map_or(0, |s| s.busy())
        }
        #[cfg(not(feature = "steam-audio"))]
        {
            0
        }
    }
    pub fn playing(&self, id: u64) -> bool {
        self.voices.iter().any(|v| v.id == id && !v.done)
    }
    /// compound: the voice plays and is not fading out after a stop (a new unit may join it).
    pub fn joinable(&self, id: u64) -> bool {
        self.voices.iter().any(|v| v.id == id && !v.done && v.env_step >= 0.0)
    }
    /// Play position of a streamed voice in source file frames (the
    /// original director reads its music voice's position every 125 ticks). None: no such voice, not
    /// a stream, or still loading.
    pub fn file_position(&self, id: u64) -> Option<u64> {
        self.voices.iter().find(|v| v.id == id && !v.done).and_then(|v| match &v.src {
            Source::Stream(s) => Some(s.file_frame(v.pos as u64)),
            _ => None,
        })
    }
    /// Elapsed playback time of a streamed voice in milliseconds (source clock). None when absent,
    /// not a stream, or still loading.
    pub fn stream_time_ms(&self, id: u64) -> Option<f64> {
        self.voices.iter().find(|v| v.id == id && !v.done).and_then(|v| match &v.src {
            Source::Stream(s) if s.rate > 0 => Some(s.file_frame(v.pos as u64) as f64 * 1000.0 / s.rate as f64),
            _ => None,
        })
    }
    /// oneshot: the voice's row loops (None: no such voice, or it ended).
    pub fn looped(&self, id: u64) -> Option<bool> {
        self.voices.iter().find(|v| v.id == id && !v.done).map(|v| v.spec.looped)
    }
    /// Keep every streamed voice `STREAM_AHEAD_S` ahead (call from the owner thread each frame).
    pub fn pump(&mut self) -> Result<(), String> {
        let rate = self.rate as f64;
        for v in &mut self.voices {
            if let Source::Stream(s) = &mut v.src {
                let ahead = (STREAM_AHEAD_S * s.rate as f64).max(v.step * rate * STREAM_AHEAD_S) as u64;
                s.fill(v.pos as u64, ahead)?;
            }
        }
        Ok(())
    }
    /// steam_mixer: Steam Audio is attached (the mix runs in whole [`STEAM_BLOCK`] blocks).
    fn steam_attached(&self) -> bool {
        #[cfg(feature = "steam-audio")]
        {
            self.steam.is_some()
        }
        #[cfg(not(feature = "steam-audio"))]
        {
            false
        }
    }
    /// Mix into interleaved `out` with `channels` per frame (stereo into the first two, rest zero).
    pub fn render(&mut self, out: &mut [f32], channels: usize) {
        out.fill(0.0);
        let frames = out.len() / channels.max(1);
        let put = |out: &mut [f32], f: usize, d: [f32; 2]| {
            if channels >= 2 {
                out[f * channels] = d[0];
                out[f * channels + 1] = d[1];
            } else {
                out[f] = (d[0] + d[1]) * 0.5;
            }
        };
        if self.steam_attached() || !self.carry.is_empty() {
            // steam_mixer: Steam Audio mixes whole blocks; mixed frames beyond `frames` wait in `carry`. A
            // detached Steam leaves its carry to drain first, then the mix runs at the asked size again.
            while self.carry.len() < frames {
                let n = if self.steam_attached() { STEAM_BLOCK } else { frames - self.carry.len() };
                self.mix(n);
                self.carry.extend(self.direct.iter().copied());
            }
            for f in 0..frames {
                let d = self.carry.pop_front().unwrap_or([0.0; 2]);
                put(out, f, d);
            }
        } else {
            self.mix(frames);
            for (f, d) in self.direct.iter().enumerate() {
                put(out, f, *d);
            }
        }
        for s in out.iter_mut() {
            if !s.is_finite() {
                self.stats.clipped_samples += 1;
                *s = 0.0;
            } else if s.abs() > 1.0 {
                self.stats.clipped_samples += 1;
                *s = s.clamp(-1.0, 1.0);
            }
        }
        if self.mute {
            out.fill(0.0); // live: Sound On off
        }
        self.stats.rendered_frames += frames as u64;
        if !self.taps.is_empty() && frames > 0 {
            let block = Arc::new(TapBlock { first_frame: self.clock, rate: self.rate, channels: channels as u16, samples: out.to_vec() });
            let mut dropped = 0;
            self.taps.retain(|tx| match tx.try_send(block.clone()) {
                Ok(()) => true,
                Err(std::sync::mpsc::TrySendError::Full(_)) => {
                    dropped += 1;
                    true
                }
                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => false,
            });
            self.stats.tap_dropped += dropped;
        }
        self.clock += frames as u64;
    }
    /// Mix `frames` stereo frames of every voice and bus into `self.direct`.
    fn mix(&mut self, frames: usize) {
        let mut direct = std::mem::take(&mut self.direct);
        direct.clear();
        direct.resize(frames, [0.0; 2]);
        for b in &mut self.buses {
            b.buf.clear();
            b.buf.resize(frames, [0.0; 2]);
        }
        // Class gains ramp linearly from the last block's to the target; held
        // Sound-class voices neither sound nor advance.
        let (cg0, cg1) = (self.class_gain, self.class_target);
        let (bg0, bg1) = (self.bestiary_gain, self.bestiary_target);
        let inv = if frames > 0 { 1.0 / frames as f32 } else { 0.0 };
        // gains: each bus's chain product of runtime multipliers (its own and every ancestor's), last block
        // and target; a voice's gain ramps with it like the class gain.
        let mut chain = std::mem::take(&mut self.chain);
        chain.clear();
        for i in 0..self.buses.len() {
            let (mut m0, mut m1, mut at) = (1.0f32, 1.0f32, Some(i));
            while let Some(k) = at {
                let b = &self.buses[k];
                m0 *= b.mul;
                m1 *= b.mul_target;
                at = b.parent;
            }
            chain.push((m0, m1));
        }
        #[cfg(feature = "steam-audio")]
        if let Some(st) = self.steam.as_mut() {
            st.begin_block();
        }
        #[cfg(feature = "steam-audio")]
        let mut detach = false;
        for v in &mut self.voices {
            let class = v.spec.bus.and_then(|i| self.buses.get(i)).map_or(Class::Sound, |b| b.class) as usize;
            let held = self.hold_sound && class == Class::Sound as usize && matches!(v.scope, VoiceScope::Unscoped | VoiceScope::Gameplay);
            if held || matches!(v.src, Source::Pending) {
                continue; // load: a reserved voice neither sounds nor advances until filled
            }
            let (m0, m1) = v.spec.bus.and_then(|i| chain.get(i)).copied().unwrap_or((1.0, 1.0));
            let (b0, b1) = match v.scope {
                VoiceScope::Bestiary => (bg0[0], bg1[0]),
                VoiceScope::Cinematic => (bg0[1], bg1[1]),
                _ => (1.0, 1.0),
            };
            let c0 = cg0[class] * m0 * b0;
            let dc = (cg1[class] * m1 * b1 - c0) * inv;
            let dst: &mut Vec<[f32; 2]> = match v.spec.bus {
                Some(i) if i < self.buses.len() => &mut self.buses[i].buf,
                _ => &mut direct,
            };
            // steam_mixer: a positioned voice with free slots for all its points renders through Steam Audio (the mix
            // runs in STEAM_BLOCK frames then); each point's input is its source channel (a mono source with
            // The source at half level in both) x gain x fade x class gain x the game's falloff.
            let points = v.steer.map_or(0, |s| if v.mono || s.points == 2 { s.points } else { 0 });
            #[cfg(feature = "steam-audio")]
            let slot = match self.steam.as_mut() {
                Some(st) if points > 0 && frames <= STEAM_BLOCK => {
                    let slot = st.claim(v.id, points);
                    if slot.is_none() {
                        self.stats.steam_no_slot += 1;
                    }
                    slot
                }
                _ => None,
            };
            #[cfg(not(feature = "steam-audio"))]
            let slot: Option<[usize; 2]> = None;
            let steer_gain = v.steer.map_or(0.0, |s| s.gain);
            let split = if v.mono && points == 2 { 0.5 } else { 1.0 };
            let mut steam_in = [[0.0f32; STEAM_BLOCK]; 2];
            for f in 0..frames {
                if v.done {
                    break;
                }
                // duration: the row's `Duration` ran out: start its `Fade Out` (once), else end now.
                if let Some(left) = v.life {
                    if left == 0 {
                        v.life = None;
                        if v.env_step >= 0.0 {
                            let fade = v.spec.fade_out_ticks as f64 / COUNTER_HZ * self.rate as f64;
                            if fade >= 1.0 {
                                v.env_step = -(v.env.max(1e-6) / fade as f32);
                            } else {
                                v.done = true;
                                break;
                            }
                        }
                    } else {
                        v.life = Some(left - 1);
                    }
                }
                let i = v.pos as u64;
                let t = (v.pos - i as f64) as f32;
                let (Some(a), b) = (v.frame(i), v.frame(i + 1)) else {
                    v.done = true;
                    break;
                };
                if let Source::Stream(s) = &v.src {
                    if i >= s.start + s.buf.len() as u64 && !s.ended {
                        self.stats.underrun_frames += 1;
                    }
                }
                let b = b.unwrap_or([0.0; 2]);
                let g = v.spec.gain * v.env * (c0 + dc * f as f32); // Class gain
                let s = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                let ramp = (f + 1) as f32 * inv;
                match v.matrix.map(|m| v.ramp.map_or(m, |a| std::array::from_fn(|k| a[k] + (m[k] - a[k]) * ramp))) {
                    _ if slot.is_some() => {
                        let k = g * steer_gain * split;
                        steam_in[0][f] = s[0] * k;
                        steam_in[1][f] = if v.mono { s[0] } else { s[1] } * k;
                    }
                    None => {
                        dst[f][0] += s[0] * g;
                        dst[f][1] += s[1] * g;
                    }
                    Some(m) if v.mono => {
                        dst[f][0] += m[0] * s[0] * g;
                        dst[f][1] += m[1] * s[0] * g;
                    }
                    Some(m) => {
                        dst[f][0] += (m[0] * s[0] + m[2] * s[1]) * g;
                        dst[f][1] += (m[1] * s[0] + m[3] * s[1]) * g;
                    }
                }
                v.pos += v.step;
                if v.env_step != 0.0 {
                    v.env += v.env_step;
                    if v.env >= 1.0 {
                        v.env = 1.0;
                        v.env_step = 0.0;
                    } else if v.env <= 0.0 {
                        v.env = 0.0;
                        v.done = true;
                    }
                }
            }
            if frames > 0 {
                v.ramp = None; // The block reached the new matrix
            }
            #[cfg(feature = "steam-audio")]
            if let (Some(slots), Some(st), Some(steer)) = (slot, self.steam.as_mut(), v.steer) {
                for (k, input) in steam_in.iter_mut().enumerate().take(points) {
                    match st.render(slots[k], input, steer.dir[k]) {
                        Ok(o) => {
                            for (f, d) in dst.iter_mut().enumerate().take(frames) {
                                d[0] += o[f * 2];
                                d[1] += o[f * 2 + 1];
                            }
                            self.stats.steam_blocks += 1;
                        }
                        Err(e) => {
                            self.steam_failed = Some(e);
                            detach = true;
                            break;
                        }
                    }
                }
            }
            #[cfg(not(feature = "steam-audio"))]
            let _ = (slot, &mut steam_in);
        }
        #[cfg(feature = "steam-audio")]
        if detach {
            self.steam = None;
        } else if let Some(st) = self.steam.as_mut() {
            st.end_block();
        }
        if frames > 0 {
            // The ramp reached its target.
            self.class_gain = cg1;
            self.bestiary_gain = bg1;
            for b in &mut self.buses {
                b.mul = b.mul_target; // gains
            }
        }
        self.chain = chain; // gains: scratch kept for the next block
        let before = self.voices.len();
        self.voices.retain(|v| !v.done);
        self.stats.finished += (before - self.voices.len()) as u64;
        let duck_duration = self.rate.div_ceil(2).max(1);
        let duck_position = self.music_duck_position;
        let ducked = self.music_ducked;
        let duck_at = |frame: usize| {
            let elapsed = frame.min(duck_duration as usize) as u32;
            if ducked {
                duck_position.saturating_add(elapsed).min(duck_duration)
            } else {
                duck_position.saturating_sub(elapsed)
            }
        };
        self.music_duck_position = duck_at(frames);
        for k in 0..self.order.len() {
            let i = self.order[k];
            let mut buf = std::mem::take(&mut self.buses[i].buf);
            if let Some((n, cap)) = &mut self.bus_capture {
                if cap.len() < self.buses.len() {
                    cap.resize_with(self.buses.len(), Vec::new);
                }
                cap[i].resize(*n, [0.0; 2]);
                cap[i].extend_from_slice(&buf);
            }
            if !self.bypass_compressors {
                for c in &mut self.buses[i].comps {
                    c.process(&mut buf);
                }
            }
            // Apply the envelope once after mixing the music subtree and before
            // it joins ambience, preview voices, and UI at the common parent.
            if self.buses[i].id == "music" && (ducked || duck_position != 0) {
                if ducked && duck_position == duck_duration {
                    buf.fill([0.0; 2]);
                } else {
                    for (frame, sample) in buf.iter_mut().enumerate() {
                        let gain = (duck_duration - duck_at(frame)) as f32 / duck_duration as f32;
                        sample[0] *= gain;
                        sample[1] *= gain;
                    }
                }
            }
            let dst = match self.buses[i].parent {
                Some(p) => &mut self.buses[p].buf,
                None => &mut direct,
            };
            for (d, s) in dst.iter_mut().zip(&buf) {
                d[0] += s[0];
                d[1] += s[1];
            }
            self.buses[i].buf = buf;
        }
        if let Some((n, _)) = &mut self.bus_capture {
            *n += frames;
        }
        self.direct = direct;
    }
    /// Resident bytes of the voices' sources (shared clips counted once per voice).
    pub fn resident_bytes(&self) -> usize {
        self.voices.iter().map(|v| if let Source::Stream(s) = &v.src { s.bytes() } else { 0 }).sum()
    }
}

/// Offline frame clock: frames owed for `dt` seconds at `rate` (fractions carried over), so a
/// fixed step of 1/fps pulls rate/fps frames per frame on average.
#[derive(Clone, Copy, Debug, Default)]
pub struct OfflineClock {
    owed: f64,
}
impl OfflineClock {
    /// Sample frames owed for a step of `dt` seconds. A fixed recorder step arrives as `1/fps` in
    /// f32 (1/60 -> 800.00004 frames at 48 kHz, about 9 frames per hour of drift against the
    /// video's k/fps clock): a step within f32 rounding of 1/n for an integer n is read as exactly
    /// 1/n, and the running total snaps to the integer it rounds to, so k steps give
    /// floor(k * rate / fps) frames with no drift.
    pub fn frames_for(&mut self, dt: f64, rate: u32) -> usize {
        let dt = dt.max(0.0);
        let fps = (1.0 / dt).round();
        let dt = if dt > 0.0 && fps >= 1.0 && (dt * fps - 1.0).abs() < 1e-6 { 1.0 / fps } else { dt };
        let owed = self.owed + dt * rate as f64;
        let near = owed.round();
        let owed = if (owed - near).abs() < 1e-6 { near } else { owed };
        let n = owed.floor();
        self.owed = owed - n;
        n as usize
    }
}

/// Mixed-output WAV (16-bit stereo PCM) written from tap blocks. The header is rewritten after
/// every block, so the file is valid whenever the process stops.
pub struct Capture {
    file: std::fs::File,
    pub path: std::path::PathBuf,
    pub rate: u32,
    pub frames: u64,
    sec: (f32, f64, u64),
    /// Per second of output: (peak, RMS) of both channels.
    pub seconds: Vec<(f32, f32)>,
    /// Sample-clock gaps seen between blocks (a dropped tap block), in frames.
    pub gap_frames: u64,
    next: Option<u64>,
}
impl Capture {
    pub fn create(path: &std::path::Path, rate: u32) -> std::io::Result<Self> {
        if let Some(p) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(p)?;
        }
        let mut c = Capture { file: std::fs::File::create(path)?, path: path.to_owned(), rate, frames: 0, sec: (0.0, 0.0, 0), seconds: Vec::new(), gap_frames: 0, next: None };
        c.header()?;
        Ok(c)
    }
    fn header(&mut self) -> std::io::Result<()> {
        let data = (self.frames * 4).min(u32::MAX as u64 - 36) as u32;
        let mut h = Vec::with_capacity(44);
        h.extend_from_slice(b"RIFF");
        h.extend_from_slice(&(36 + data).to_le_bytes());
        h.extend_from_slice(b"WAVEfmt ");
        h.extend_from_slice(&16u32.to_le_bytes());
        h.extend_from_slice(&1u16.to_le_bytes());
        h.extend_from_slice(&2u16.to_le_bytes());
        h.extend_from_slice(&self.rate.to_le_bytes());
        h.extend_from_slice(&(self.rate * 4).to_le_bytes());
        h.extend_from_slice(&4u16.to_le_bytes());
        h.extend_from_slice(&16u16.to_le_bytes());
        h.extend_from_slice(b"data");
        h.extend_from_slice(&data.to_le_bytes());
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&h)?;
        self.file.seek(SeekFrom::End(0))?;
        Ok(())
    }
    /// Append one tap block (first two channels).
    pub fn write(&mut self, b: &TapBlock) -> Result<(), String> {
        if b.rate != self.rate || b.channels == 0 {
            return Err(format!("capture block {} Hz x{} (capture {} Hz)", b.rate, b.channels, self.rate));
        }
        if let Some(n) = self.next {
            self.gap_frames += b.first_frame.saturating_sub(n);
        }
        let ch = b.channels as usize;
        self.next = Some(b.first_frame + (b.samples.len() / ch) as u64);
        let mut pcm = Vec::with_capacity(b.samples.len() / ch * 4);
        for fr in b.samples.chunks_exact(ch) {
            let lr = [fr[0], if ch > 1 { fr[1] } else { fr[0] }];
            for s in lr {
                pcm.extend_from_slice(&((s * 32767.0).round() as i16).to_le_bytes());
                self.sec.0 = self.sec.0.max(s.abs());
                self.sec.1 += (s as f64) * (s as f64);
            }
            self.sec.2 += 1;
            if self.sec.2 == self.rate as u64 {
                self.seconds.push((self.sec.0, (self.sec.1 / (2.0 * self.rate as f64)).sqrt() as f32));
                self.sec = (0.0, 0.0, 0);
            }
            self.frames += 1;
        }
        self.file.write_all(&pcm).map_err(|e| e.to_string())?;
        self.header().map_err(|e| e.to_string())
    }
    /// The partial last second, if any: (peak, RMS, frames).
    pub fn tail(&self) -> Option<(f32, f32, u64)> {
        (self.sec.2 > 0).then(|| (self.sec.0, (self.sec.1 / (2.0 * self.sec.2 as f64)).sqrt() as f32, self.sec.2))
    }
}

/// Real output device (WASAPI/CoreAudio through cpal): the default device at its own rate, f32.
#[cfg(feature = "device")]
pub struct Output {
    stream: Option<cpal::Stream>,
    pub rate: u32,
    pub channels: u16,
    pub name: String,
    pub callbacks: Arc<std::sync::atomic::AtomicU64>,
    pub errors: Arc<std::sync::atomic::AtomicU64>,
}
#[cfg(feature = "device")]
impl Output {
    /// Query the default output's own config (rate, channels; f32 only).
    pub fn probe() -> Result<(cpal::Device, cpal::StreamConfig, String), String> {
        use cpal::traits::{DeviceTrait, HostTrait};
        #[cfg(target_os = "windows")]
        let host = cpal::host_from_id(cpal::HostId::Wasapi).map_err(|e| format!("WASAPI: {e}"))?;
        #[cfg(not(target_os = "windows"))]
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or("no default output device")?;
        let cfg = device.default_output_config().map_err(|e| e.to_string())?;
        if cfg.sample_format() != cpal::SampleFormat::F32 || cfg.channels() < 1 {
            return Err(format!("default output format {:?} x{} not f32", cfg.sample_format(), cfg.channels()));
        }
        let name = device.description().map(|d| d.name().to_owned()).unwrap_or_else(|_| "?".into());
        Ok((device, cfg.config(), name))
    }
    /// Open the default output and render `mixer` into it (mixer rate must equal the device rate).
    pub fn open(device: cpal::Device, config: cpal::StreamConfig, name: String, mixer: Shared) -> Result<Self, String> {
        use cpal::traits::{DeviceTrait, StreamTrait};
        use std::sync::atomic::{AtomicU64, Ordering};
        let channels = config.channels;
        let rate = mixer.lock().map_err(|_| "mixer poisoned")?.rate;
        let (callbacks, errors) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let (cb, er) = (callbacks.clone(), errors.clone());
        let stream = device
            .build_output_stream(
                config,
                move |out: &mut [f32], _| {
                    cb.fetch_add(1, Ordering::Relaxed);
                    match mixer.lock() {
                        Ok(mut m) => m.render_device(out, channels as usize),
                        Err(_) => out.fill(0.0),
                    }
                },
                move |_| {
                    er.fetch_add(1, Ordering::Relaxed);
                },
                Some(std::time::Duration::from_secs(3)),
            )
            .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Output { stream: Some(stream), rate, channels, name, callbacks, errors })
    }
    pub fn close(&mut self) {
        self.stream.take();
    }
}

#[cfg(test)]
#[path = "mix_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "compressor_tests.rs"]
mod compressor_tests;
