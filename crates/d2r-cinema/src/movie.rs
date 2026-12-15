//! Movie decoding: a WebM (Matroska) VP8 stream from the installed files, decoded by the open-source pure-Rust
//! `oximedia-codec` VP8 decoder behind the `matroska-demuxer` demuxer, presented on movie time.
//!
//! SOURCE (installed 3.3.93847, ffprobe and this module's demuxer): every installed movie is VP8 in WebM, 1920 x 1080,
//! yuv420p, without an audio track (the sound is a separate FLAC, [`crate::catalog`]); the remastered cinematics run
//! at 30 fps, the legacy ones at 24 fps, `creditsloop.webm` at 30000/1001; key frames come every 1-9 s.
//!
//! Decode (AUTHORED): one VP8 decoder runs at about 20 frames per second at 1080p on one core (release build, about
//! 51 ms per frame in the lane's probe over 300 frames, bit-exact against FFmpeg's vp8 decoder on the sampled bytes),
//! slower than the movies; the three workers decode 10 s of `d2intro.webm` in 5.8 to 7.6 s on a busy host
//! (`tests/installed.rs`). A key frame replaces every VP8 reference (RFC 6386
//! section 9.7 / 9.8: golden and altref are refreshed by a key frame), so the stream is cut at key frames into
//! segments that decode independently: a demux thread cuts them, [`WORKERS`] threads decode one segment each with
//! their own decoder, and the presenter takes the frames in segment order. Memory is bounded by [`FRAME_BUDGET`]
//! decoded frames (3.1 MB each at 1080p); the segment being presented may always decode, so the budget cannot
//! stall the playback. A late frame overtaken by a newer due frame is dropped (as the start-up movie, logo).

use crate::source::Bytes;
use oximedia_codec::traits::{DecoderConfig, VideoDecoder};
use oximedia_codec::vp8::Vp8Decoder;
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

/// Process-wide frame serial counter so switching between two movies of identical dimensions
/// never collides on serial 1 in `MoviePass`.
static NEXT_FRAME_SERIAL: AtomicU64 = AtomicU64::new(1);

/// Decoder threads per movie (AUTHORED: three decoders at about 20 frames per second each keep a 30 fps movie fed with
/// head room for a busy CPU).
pub const WORKERS: usize = 3;
/// Decoded frames held at most beyond the segment being presented (AUTHORED: about 300 MB at 1080p).
pub const FRAME_BUDGET: usize = 96;
/// Compressed segments waiting for a decoder at most (AUTHORED).
const JOBS_AHEAD: usize = WORKERS + 1;

/// One decoded picture: planar YUV 4:2:0 (Y, then U, then V, each plane tightly packed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// presentation time in ms of movie time (looped passes keep counting)
    pub pts_ms: u64,
    pub w: u32,
    pub h: u32,
    pub yuv: Vec<u8>,
}

impl Frame {
    /// Chroma plane size ((w + 1) / 2, (h + 1) / 2).
    pub fn chroma(&self) -> (u32, u32) {
        (self.w.div_ceil(2), self.h.div_ceil(2))
    }
    /// The three planes: (width, height, byte offset).
    pub fn planes(&self) -> [(u32, u32, usize); 3] {
        let (cw, ch) = self.chroma();
        let y = (self.w * self.h) as usize;
        [(self.w, self.h, 0), (cw, ch, y), (cw, ch, y + (cw * ch) as usize)]
    }
}

/// True when a VP8 frame is a key frame (RFC 6386 section 9.1: bit 0 of the frame tag is 0 for a key frame).
pub fn vp8_keyframe(packet: &[u8]) -> bool {
    packet.first().is_some_and(|b| b & 1 == 0)
}

/// What the demuxer reads from a WebM file's header.
#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    pub codec: String,
    pub w: u32,
    pub h: u32,
    /// container duration in ms (`Info/Duration`), when present
    pub duration_ms: Option<f64>,
}

struct Segment {
    index: u64,
    /// (pts in ms, VP8 frame)
    packets: Vec<(u64, Vec<u8>)>,
}

#[derive(Default)]
struct Out {
    frames: VecDeque<Frame>,
    done: bool,
}

#[derive(Default)]
struct State {
    jobs: VecDeque<Segment>,
    out: BTreeMap<u64, Out>,
    /// the segment the presenter takes frames from
    head: u64,
    /// segments cut so far
    cut: u64,
    /// all segments are cut (no loop): their count
    total: Option<u64>,
    buffered: usize,
    stop: bool,
    error: Option<String>,
    header: Option<Header>,
    /// the end of the movie in ms (last pts + one frame) once the demuxer reached it (per pass for a loop)
    end_ms: Option<u64>,
}

struct Shared {
    st: Mutex<State>,
    cv: Condvar,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// A playing movie: threads decode ahead, [`Movie::poll`] picks the frame due at a movie time.
pub struct Movie {
    shared: Arc<Shared>,
    shown: Option<Frame>,
    /// counts every newly shown frame (the GPU uploads when it changes)
    pub serial: u64,
    pub dropped: u64,
    pub name: String,
}

impl Drop for Movie {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.cv.notify_all();
    }
}

impl Movie {
    /// Starts decoding `rel` from the first key frame at or before `start_ms`. `locate` resolves the file on the demux
    /// thread (a GameFiles mirror miss extracts the file there, off the frame thread). `looped` repeats the movie with
    /// continuing timestamps.
    pub fn open(rel: &str, start_ms: u64, looped: bool, locate: impl FnOnce(&str) -> Result<Bytes, String> + Send + 'static) -> Movie {
        let shared = Arc::new(Shared { st: Mutex::new(State::default()), cv: Condvar::new() });
        let name = rel.to_string();
        {
            let shared = shared.clone();
            let rel = rel.to_string();
            std::thread::Builder::new()
                .name("cinema demux".into())
                .spawn(move || {
                    let r = locate(&rel).and_then(|b| demux(&shared, &b, start_ms, looped));
                    if let Err(e) = r {
                        let mut s = shared.lock();
                        s.error.get_or_insert(format!("{rel}: {e}"));
                        let cut = s.cut;
                        s.total.get_or_insert(cut);
                    }
                    shared.cv.notify_all();
                })
                .expect("cinema demux thread");
        }
        for i in 0..WORKERS {
            let shared = shared.clone();
            std::thread::Builder::new().name(format!("cinema vp8 {i}")).spawn(move || worker(&shared)).expect("cinema decode thread");
        }
        Movie { shared, shown: None, serial: 0, dropped: 0, name }
    }

    /// The header once the demuxer read it.
    pub fn header(&self) -> Option<Header> {
        self.shared.lock().header.clone()
    }

    pub fn error(&self) -> Option<String> {
        self.shared.lock().error.clone()
    }

    /// The first frame is decoded (or the movie failed / is empty).
    pub fn ready(&self) -> bool {
        let s = self.shared.lock();
        self.shown.is_some() || s.error.is_some() || s.out.get(&s.head).is_some_and(|o| !o.frames.is_empty()) || s.total.is_some_and(|t| s.head >= t)
    }

    /// The frame due at movie time `t_ms`: the newest decoded frame whose time has come (older due frames are dropped).
    /// With `wait`, blocks until the decoder is past `t_ms` (headless checks: the result does not depend on speed).
    pub fn poll(&mut self, t_ms: u64, wait: bool) -> Option<&Frame> {
        let mut s = self.shared.lock();
        loop {
            let head = s.head;
            let mut advanced = false;
            let mut taken = false;
            if let Some(o) = s.out.get_mut(&head) {
                while o.frames.front().is_some_and(|f| f.pts_ms <= t_ms) {
                    let f = o.frames.pop_front().expect("front");
                    if self.shown.is_some() && taken {
                        self.dropped += 1;
                    }
                    self.shown = Some(f);
                    taken = true;
                }
                if taken {
                    self.serial = NEXT_FRAME_SERIAL.fetch_add(1, Ordering::Relaxed);
                }
                if o.done && o.frames.is_empty() {
                    s.out.remove(&head);
                    s.head += 1;
                    advanced = true;
                }
            }
            s.buffered = s.out.iter().filter(|(k, _)| **k != s.head).map(|(_, o)| o.frames.len()).sum();
            if advanced || taken {
                self.shared.cv.notify_all();
            }
            if advanced {
                continue;
            }
            let past = s.out.get(&s.head).and_then(|o| o.frames.front()).is_some_and(|f| f.pts_ms > t_ms);
            let over = s.error.is_some() || s.stop || s.total.is_some_and(|t| s.head >= t);
            if !wait || past || over {
                break;
            }
            s = self.shared.cv.wait(s).unwrap_or_else(|p| p.into_inner());
        }
        drop(s);
        self.shown.as_ref()
    }

    /// The frame shown last.
    pub fn shown(&self) -> Option<&Frame> {
        self.shown.as_ref()
    }

    /// Every frame was presented and movie time passed the end.
    pub fn finished(&self, t_ms: u64) -> bool {
        let s = self.shared.lock();
        let all = s.total.is_some_and(|t| s.head >= t);
        all && (s.error.is_some() || s.end_ms.is_none_or(|e| t_ms >= e))
    }

    /// Decoded frames waiting beyond the presented segment (tests and logs).
    pub fn buffered(&self) -> usize {
        self.shared.lock().buffered
    }
}

fn demux(shared: &Shared, bytes: &Bytes, start_ms: u64, looped: bool) -> Result<(), String> {
    let mut offset = 0u64;
    let mut pending: Vec<(u64, Vec<u8>)> = Vec::new();
    let push = |packets: Vec<(u64, Vec<u8>)>| -> bool {
        let mut s = shared.lock();
        while !s.stop && (s.jobs.len() >= JOBS_AHEAD || s.cut >= s.head + (WORKERS as u64 + 1)) {
            s = shared.cv.wait(s).unwrap_or_else(|p| p.into_inner());
        }
        if s.stop {
            return false;
        }
        let index = s.cut;
        s.cut += 1;
        s.out.insert(index, Out::default());
        s.jobs.push_back(Segment { index, packets });
        drop(s);
        shared.cv.notify_all();
        true
    };
    loop {
        let mut mkv = matroska_demuxer::MatroskaFile::open(bytes.reader()?).map_err(|e| format!("WebM: {e}"))?;
        let scale = mkv.info().timestamp_scale().get() as f64 / 1e6;
        let track = mkv.tracks().iter().find(|t| t.track_type() == matroska_demuxer::TrackType::Video).ok_or("no video track")?;
        let (number, codec) = (track.track_number().get(), track.codec_id().to_string());
        let (w, h) = track.video().map_or((0, 0), |v| (v.pixel_width().get() as u32, v.pixel_height().get() as u32));
        if codec != "V_VP8" {
            return Err(format!("codec {codec} (only VP8 is decoded)"));
        }
        let duration_ms = mkv.info().duration().map(|d| d * scale);
        shared.lock().header = Some(Header { codec, w, h, duration_ms });
        let mut frame = matroska_demuxer::Frame::default();
        let (mut last, mut step) = (0u64, 33u64);
        while mkv.next_frame(&mut frame).map_err(|e| format!("WebM: {e}"))? {
            if frame.track != number {
                continue;
            }
            let pts = offset + (frame.timestamp as f64 * scale).round() as u64;
            if pts > last && last > 0 {
                step = pts - last;
            }
            last = pts;
            if vp8_keyframe(&frame.data) && !pending.is_empty() {
                // a segment wholly before the start is skipped (the next key frame is at or before the start)
                if pts <= start_ms {
                    pending.clear();
                } else if !push(std::mem::take(&mut pending)) {
                    return Ok(());
                }
            }
            pending.push((pts, std::mem::take(&mut frame.data)));
        }
        let end = duration_ms.map_or(last + step, |d| offset + d.round() as u64).max(last + 1);
        shared.lock().end_ms = Some(end);
        if !looped {
            break;
        }
        // a loop pass continues with the next key frame; the first frame of a file is a key frame
        offset = end;
        if shared.lock().stop {
            return Ok(());
        }
    }
    if !pending.is_empty() && !push(pending) {
        return Ok(());
    }
    let mut s = shared.lock();
    s.total = Some(s.cut);
    Ok(())
}

fn worker(shared: &Shared) {
    loop {
        let seg = {
            let mut s = shared.lock();
            loop {
                if s.stop || (s.total.is_some_and(|t| s.cut >= t) && s.jobs.is_empty()) || (s.error.is_some() && s.jobs.is_empty()) {
                    return;
                }
                if let Some(j) = s.jobs.pop_front() {
                    break j;
                }
                s = shared.cv.wait(s).unwrap_or_else(|p| p.into_inner());
            }
        };
        shared.cv.notify_all();
        let index = seg.index;
        let result = decode_segment(shared, seg);
        let mut s = shared.lock();
        if let Err(e) = result {
            s.error.get_or_insert(e);
        }
        if let Some(o) = s.out.get_mut(&index) {
            o.done = true;
        }
        drop(s);
        shared.cv.notify_all();
    }
}

fn decode_segment(shared: &Shared, seg: Segment) -> Result<(), String> {
    let mut dec = Vp8Decoder::new(DecoderConfig::default()).map_err(|e| format!("VP8: {e}"))?;
    for (pts, data) in seg.packets {
        {
            // the budget: frames beyond the presented segment wait; the presented segment always decodes
            let mut s = shared.lock();
            while !s.stop && seg.index != s.head && s.buffered >= FRAME_BUDGET {
                s = shared.cv.wait(s).unwrap_or_else(|p| p.into_inner());
            }
            if s.stop {
                return Ok(());
            }
        }
        dec.send_packet(&data, pts as i64).map_err(|e| format!("VP8 frame at {pts} ms: {e}"))?;
        while let Some(v) = dec.receive_frame().map_err(|e| format!("VP8 frame at {pts} ms: {e}"))? {
            let mut yuv = Vec::with_capacity((v.width * v.height * 3 / 2) as usize + 4);
            for p in &v.planes {
                for row in 0..p.height as usize {
                    yuv.extend_from_slice(&p.data[row * p.stride..row * p.stride + p.width as usize]);
                }
            }
            let f = Frame { pts_ms: pts, w: v.width, h: v.height, yuv };
            let mut s = shared.lock();
            if s.stop {
                return Ok(());
            }
            if let Some(o) = s.out.get_mut(&seg.index) {
                o.frames.push_back(f);
            }
            if seg.index != s.head {
                s.buffered += 1;
            }
            drop(s);
            shared.cv.notify_all();
        }
    }
    Ok(())
}

/// Destination rect of a `w` x `h` movie in a `tw` x `th` target: the whole frame scaled uniformly to fit, centred,
/// black bars (AUTHORED, the start-up movie's approved `contain` placement, logo: "the whole 16:9 frame fitted to
/// the window"). Pixels [x, y, w, h].
pub fn fit(w: u32, h: u32, tw: u32, th: u32) -> [f32; 4] {
    if tw == 0 || th == 0 {
        return [0., 0., 0., 0.];
    }
    if w == 0 || h == 0 {
        return [0., 0., tw as f32, th as f32];
    }
    let s = (tw as f32 / w as f32).min(th as f32 / h as f32);
    let dw = (w as f32 * s).min(tw as f32);
    let dh = (h as f32 * s).min(th as f32);
    [((tw as f32 - dw) * 0.5).max(0.), ((th as f32 - dh) * 0.5).max(0.), dw, dh]
}

/// BT.601 limited-range YUV -> RGB (the matrix FFmpeg applies to the untagged installed movies; the game's
/// `ps_ui_video` constant buffer was not read: UNRESOLVED, as for logo).
pub const YUV_601: [[f32; 3]; 3] = [[1.164_383, 0.0, 1.596_027], [1.164_383, -0.391_762, -0.812_968], [1.164_383, 2.017_232, 0.0]];

pub fn yuv_to_rgb(y: u8, u: u8, v: u8) -> [u8; 3] {
    let (y, u, v) = (y as f32 / 255. - 16. / 255., u as f32 / 255. - 128. / 255., v as f32 / 255. - 128. / 255.);
    YUV_601.map(|m| ((m[0] * y + m[1] * u + m[2] * v).clamp(0., 1.) * 255. + 0.5) as u8)
}

/// CPU reference of the GPU pass: paints `f` into the RGBA `target` (`tw` x `th`) inside `dst` (nearest sample; the
/// GPU pass samples bilinearly).
pub fn paint_rgba(f: &Frame, target: &mut [u8], tw: u32, th: u32, dst: [f32; 4]) {
    let [(_, _, _), (cw, _, uo), (_, _, vo)] = f.planes();
    let x0 = dst[0].max(0.) as u32;
    let y0 = dst[1].max(0.) as u32;
    let x1 = ((dst[0] + dst[2]).ceil() as u32).min(tw);
    let y1 = ((dst[1] + dst[3]).ceil() as u32).min(th);
    for ty in y0..y1 {
        let sy = (((ty as f32 + 0.5 - dst[1]) / dst[3] * f.h as f32) as u32).min(f.h - 1);
        for tx in x0..x1 {
            let sx = (((tx as f32 + 0.5 - dst[0]) / dst[2] * f.w as f32) as u32).min(f.w - 1);
            let c = (sy / 2 * cw + sx / 2) as usize;
            let rgb = yuv_to_rgb(f.yuv[(sy * f.w + sx) as usize], f.yuv[uo + c], f.yuv[vo + c]);
            let o = ((ty * tw + tx) * 4) as usize;
            target[o..o + 3].copy_from_slice(&rgb);
            target[o + 3] = 255;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyframe_bit_and_fit() {
        assert!(vp8_keyframe(&[0x10, 0, 0]) && !vp8_keyframe(&[0x11, 0, 0]) && !vp8_keyframe(&[]));
        assert_eq!(fit(1920, 1080, 1920, 1080), [0., 0., 1920., 1080.]);
        assert_eq!(fit(1920, 1080, 2560, 1080), [320., 0., 1920., 1080.]);
        assert_eq!(fit(1920, 1080, 1440, 1080), [0., 135., 1440., 810.]);
        assert_eq!(fit(1920, 1080, 0, 0), [0., 0., 0., 0.]);
        for (tw, th) in [(1366u32, 768u32), (1001, 700), (400, 1000), (3440, 1440), (1, 1)] {
            let [x, y, w, h] = fit(1920, 1080, tw, th);
            assert!(x >= 0. && y >= 0. && x + w <= tw as f32 + 1e-4 && y + h <= th as f32 + 1e-4, "{tw}x{th}: {x},{y},{w},{h}");
        }
    }

    #[test]
    fn bt601_limited_range() {
        assert_eq!(yuv_to_rgb(16, 128, 128), [0, 0, 0]);
        assert_eq!(yuv_to_rgb(235, 128, 128), [255, 255, 255]);
        let r = yuv_to_rgb(81, 90, 240);
        assert!(r[0] > 250 && r[1] < 5 && r[2] < 5, "{r:?}");
    }

    #[test]
    fn planes_of_a_frame() {
        let f = Frame { pts_ms: 0, w: 5, h: 3, yuv: vec![0; 15 + 6 + 6] };
        assert_eq!(f.planes(), [(5, 3, 0), (3, 2, 15), (3, 2, 21)]);
    }
}
