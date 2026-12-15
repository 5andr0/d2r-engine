//! sound mixer CPU tests: synthetic voices, and decoder checks on installed files.
use super::*;
use sha2::{Digest, Sha256};

fn ramp(rate: u32, n: usize) -> Arc<Clip> {
    let frames: Vec<[f32; 2]> = (0..n).map(|i| [i as f32 / n as f32, -(i as f32) / n as f32]).collect();
    Arc::new(Clip { path: "ramp".into(), rate, source_channels: 2, frames: frames.into_boxed_slice() })
}
fn spec(gain: f32, pitch: u32) -> VoiceSpec {
    VoiceSpec { gain, pitch_percent: pitch, fade_in_ticks: 0, fade_out_ticks: 0, looped: false, loop_start: 0, is_2d: false, bus: None }
}

#[test]
fn fold_matrix() {
    assert_eq!(fold(&[0.5]), Some([0.5, 0.5]));
    assert_eq!(fold(&[0.1, 0.2]), Some([0.1, 0.2]));
    // FL FR FC LFE BL BR SL SR: LFE dropped, centre/back/side at 1/sqrt 2.
    let [l, r] = fold(&[1.0, 0.0, 1.0, 9.0, 1.0, 0.0, 1.0, 0.0]).unwrap();
    assert!((l - (1.0 + 3.0 * SQRT_HALF)).abs() < 1e-6 && (r - SQRT_HALF).abs() < 1e-6, "{l} {r}");
    // 5.1 FL FR FC LFE SL SR: LFE dropped, centre/side at 1/sqrt 2.
    let [l, r] = fold(&[1.0, 0.0, 1.0, 9.0, 1.0, 0.0]).unwrap();
    assert!((l - (1.0 + 2.0 * SQRT_HALF)).abs() < 1e-6 && (r - SQRT_HALF).abs() < 1e-6, "{l} {r}");
    let [l, r] = fold(&[0.0, 0.0, 0.0, 0.0, 0.0, 1.0]).unwrap();
    assert!(l == 0.0 && (r - SQRT_HALF).abs() < 1e-6, "{l} {r}");
    assert_eq!(fold(&[0.0; 5]), None);
    assert_eq!(fold(&[0.0; 7]), None);
}

#[test]
fn pitch_and_rate_step_and_end() {
    let mut m = Mixer::new(48_000, [4, 40]);
    m.start(Source::Clip(ramp(24_000, 100)), spec(1.0, 100)).unwrap();
    let mut out = vec![0.0; 2 * 300];
    m.render(&mut out, 2);
    // step 0.5: output frame 10 = source position 5 -> 0.05; ends after 200 output frames.
    assert!((out[20] - 0.05).abs() < 1e-6, "{}", out[20]);
    assert!(out[2 * 198] > 0.98 && out[2 * 205] == 0.0);
    assert_eq!((m.active(), m.stats.finished), (0, 1));
    let mut m = Mixer::new(44_100, [4, 40]);
    m.start(Source::Clip(ramp(44_100, 1000)), spec(0.5, 120)).unwrap();
    let mut out = vec![0.0; 2 * 10];
    m.render(&mut out, 2);
    // pitch 120: frame 5 reads source 6.0, gain 0.5.
    assert!((out[10] - 0.5 * 6.0 / 1000.0).abs() < 1e-6 && (out[11] + 0.5 * 6.0 / 1000.0).abs() < 1e-6);
}

#[test]
fn fades_are_linear_over_counter_ticks() {
    let rate = 1000;
    let one = Arc::new(Clip { path: "dc".into(), rate, source_channels: 2, frames: vec![[1.0, 1.0]; 10_000].into_boxed_slice() });
    let mut m = Mixer::new(rate, [4, 40]);
    // Fade In 5 ticks = 0.2 s = 200 frames at 25 Hz (HYPOTHESIS clock).
    let id = m.start(Source::Clip(one), VoiceSpec { fade_in_ticks: 5, fade_out_ticks: 10, ..spec(1.0, 100) }).unwrap();
    let mut out = vec![0.0; 2 * 300];
    m.render(&mut out, 2);
    assert!((out[2 * 100] - 0.5).abs() < 0.01 && out[2 * 250] == 1.0, "{} {}", out[200], out[500]);
    m.stop(id);
    // Fade Out 10 ticks = 400 frames from full level.
    let mut out = vec![0.0; 2 * 500];
    m.render(&mut out, 2);
    assert!((out[2 * 200] - 0.5).abs() < 0.01 && out[2 * 401] == 0.0, "{} {}", out[400], out[802]);
    assert!(!m.playing(id));
}

#[test]
fn cancel_one_voice_preserves_other_voices_and_mixed_output() {
    let mut mixer = Mixer::new(1000, [4, 40]);
    let clip = ramp(1000, 1000);
    let intro = mixer.start(
        Source::Clip(clip.clone()),
        VoiceSpec { fade_out_ticks: 20, ..spec(1.0, 100) },
    ).unwrap();
    let unrelated = mixer.start(Source::Clip(clip.clone()), spec(1.0, 100)).unwrap();
    let pending = mixer.reserve(spec(1.0, 100)).unwrap();
    mixer.stop(intro);
    mixer.carry.push_back([0.1, 0.2]);

    assert!(mixer.cancel(intro));
    assert!(mixer.cancel(pending));
    assert!(!mixer.cancel(intro));
    assert!(!mixer.playing(intro));
    assert!(!mixer.fill(pending, Source::Clip(clip), 0, None));
    assert!(mixer.playing(unrelated));
    assert_eq!(mixer.carry.front(), Some(&[0.1, 0.2]));
}

#[test]
fn loop_wraps_to_loop_start_and_caps_reject() {
    let mut m = Mixer::new(100, [1, 2]);
    m.start(Source::Clip(ramp(100, 10)), VoiceSpec { looped: true, loop_start: 4, ..spec(1.0, 100) }).unwrap();
    let mut out = vec![0.0; 2 * 16];
    m.render(&mut out, 2);
    let got: Vec<f32> = out.chunks(2).map(|f| (f[0] * 10.0).round()).collect();
    assert_eq!(got, vec![0., 1., 2., 3., 4., 5., 6., 7., 8., 9., 4., 5., 6., 7., 8., 9.]);
    assert!(m.start(Source::Clip(ramp(100, 10)), spec(1.0, 100)).is_some());
    assert!(m.start(Source::Clip(ramp(100, 10)), spec(1.0, 100)).is_none(), "3D cap 2");
    assert!(m.start(Source::Clip(ramp(100, 10)), VoiceSpec { is_2d: true, ..spec(1.0, 100) }).is_some());
    assert!(m.start(Source::Clip(ramp(100, 10)), VoiceSpec { is_2d: true, ..spec(1.0, 100) }).is_none(), "2D cap 1");
    assert_eq!(m.stats.rejected, 2);
}

#[test]
fn offline_pull_feeds_taps_and_capture() {
    let dir = std::env::temp_dir().join(format!("sound-test-{}", std::process::id()));
    let path = dir.join("cap.wav");
    let mut c = Capture::create(&path, CAPTURE_RATE).unwrap();
    let mut m = Mixer::new(CAPTURE_RATE, [4, 40]);
    let wav = m.tap(4);
    let recorder = m.tap(1); // never drained after the first block: must not stall the mixer
    m.start(Source::Clip(Arc::new(Clip { path: "dc".into(), rate: CAPTURE_RATE, source_channels: 2, frames: vec![[0.5, 0.5]; 48_000].into_boxed_slice() })), spec(1.0, 100)).unwrap();
    let mut clock = OfflineClock::default();
    let mut pulled = 0;
    for _ in 0..90 {
        let n = clock.frames_for(1.0 / 60.0, CAPTURE_RATE);
        pulled += n;
        m.pull(n).unwrap();
        for b in wav.try_iter() {
            c.write(&b).unwrap();
        }
    }
    assert_eq!(pulled, 72_000);
    assert_eq!((c.frames, c.gap_frames, m.clock), (72_000, 0, 72_000));
    let first = recorder.try_recv().unwrap();
    assert_eq!((first.first_frame, first.rate, first.channels, first.samples.len()), (0, CAPTURE_RATE, 2, 1600));
    assert_eq!(m.stats.tap_dropped, 89);
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()) as u64, c.frames * 4);
    assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), CAPTURE_RATE);
    assert_eq!(bytes.len() as u64, 44 + c.frames * 4);
    assert_eq!(c.seconds.len(), 1);
    assert!((c.seconds[0].0 - 0.5).abs() < 1e-6 && (c.seconds[0].1 - 0.5).abs() < 1e-6);
    drop(recorder);
    m.pull(10).unwrap();
    assert_eq!(m.stats.tap_dropped, 89, "a dropped receiver is removed, not counted");
    // Held (offline mode with a device open): the device render outputs zeros and advances nothing.
    m.held = true;
    let mut out = vec![1.0f32; 64];
    let before = m.clock;
    m.render_device(&mut out, 2);
    assert!(out.iter().all(|s| *s == 0.0) && m.clock == before);
    let _ = std::fs::remove_dir_all(dir);
}

fn install() -> impl Fn(&str) -> Result<Vec<u8>, String> {
    let c = d2r_assets::casc::CascSource::locate().unwrap_or_else(|e| panic!("the installed game: {}", e.0));
    let c = std::cell::RefCell::new(c);
    move |rel: &str| c.borrow_mut().read_raw(rel).map_err(|e| e.0)
}
fn pcm_hash(frames: &[[f32; 2]]) -> String {
    let mut h = Sha256::new();
    for f in frames {
        h.update(f[0].to_le_bytes());
        h.update(f[1].to_le_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn hash_free_decode_equals_checked_decode() {
    let read = install();
    for rel in ["data/hd/global/sfx/skill/sorceress/sorceress_cast_fire_1_hd.flac", "data/hd/global/sfx/skill/sorceress/sorceress_firebolt_1_hd.flac"] {
        let bytes = read(rel).unwrap_or_else(|e| panic!("{rel}: {e}"));
        let sha = crate::decode::hash(&bytes);
        let checked = crate::decode::decode(bytes.clone(), &sha).unwrap();
        let free = Clip::decode(rel, bytes).unwrap();
        assert_eq!((free.rate as u32, free.source_channels), (checked.rate(), checked.channels()));
        let samples: Vec<f32> = free.frames.iter().flat_map(|f| [f[0], f[1]]).collect();
        assert!(samples == checked.samples(), "{rel}: decoders differ");
        eprintln!("decode {rel}: file sha256 {sha} frames {} rate {} pcm sha256 {}", free.frames.len(), free.rate, pcm_hash(&free.frames));
    }
}

#[test]
fn eight_channel_bed_streams_and_loops() {
    let read = install();
    let rel = "data/hd/global/sfx/ambient/scene/wilderness_day_2_hd.flac";
    let bytes = read(rel).unwrap();
    let clip = Clip::decode(rel, bytes.clone()).unwrap();
    assert_eq!((clip.source_channels, clip.rate), (8, 44_100));
    let d = FileDecoder::open(bytes.clone().into()).unwrap();
    assert_eq!(d.declared_frames, Some(clip.frames.len() as u64));
    eprintln!("decode {rel}: file sha256 {} frames {} pcm(folded) sha256 {}", crate::decode::hash(&bytes), clip.frames.len(), pcm_hash(&clip.frames));
    // Streamed looping voice reproduces the decoded file twice in a row.
    let n = clip.frames.len();
    let mut m = Mixer::new(44_100, [4, 40]);
    m.start(Source::Stream(Box::new(Stream::open(rel, bytes, true).unwrap())), VoiceSpec { is_2d: true, looped: true, ..spec(1.0, 100) }).unwrap();
    let mut got = Vec::with_capacity(2 * n + 1000);
    let mut out = vec![0.0f32; 2 * 4410];
    while got.len() < 2 * (n + 44_100) {
        m.pump().unwrap();
        m.render(&mut out, 2);
        got.extend(out.chunks(2).map(|f| [f[0], f[1]]));
    }
    assert_eq!(m.stats.underrun_frames, 0);
    let clamp = |f: [f32; 2]| [f[0].clamp(-1.0, 1.0), f[1].clamp(-1.0, 1.0)];
    assert!((0..n).all(|i| got[i] == clamp(clip.frames[i])), "first pass");
    assert!((0..44_100).all(|i| got[n + i] == clamp(clip.frames[i])), "loop seam");
    assert!(m.resident_bytes() < 8 * 1024 * 1024, "streamed resident {}", m.resident_bytes());
}

// The channel compressor's own CPU tests and the A/B comparison with the reference vectors of the
// previous implementation are in compressor_tests.rs.

fn node_of<'a>(pairs: &'a [(&'a str, f64)]) -> impl Fn(&str) -> Option<f64> + 'a {
    move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| *v)
}

#[test]
fn compressor_params_keep_default_when_out_of_range() {
    // sfx/ambient: threshold 0, attack 0, release 0, gainmakeup 3 -> attack/release stay 50 ms.
    let (p, skipped) = CompressorParams::from_node(node_of(&[("threshold", 0.0), ("attack", 0.0), ("release", 0.0), ("gainmakeup", 3.0)]));
    assert_eq!(p, CompressorParams { threshold_db: 0.0, attack_ms: 50.0, release_ms: 50.0, makeup_db: 3.0 });
    assert_eq!(skipped, ["attack 0", "release 0"]);
    let (p, skipped) = CompressorParams::from_node(node_of(&[("threshold", -19.0), ("attack", 200.0), ("release", 1000.0), ("gainmakeup", 0.0)]));
    assert_eq!((p, skipped.len()), (CompressorParams { threshold_db: -19.0, attack_ms: 200.0, release_ms: 1000.0, makeup_db: 0.0 }, 0));
    let (p, skipped) = CompressorParams::from_node(node_of(&[("threshold", 3.0), ("gainmakeup", 31.0)]));
    assert_eq!((p, skipped.len()), (CompressorParams::default(), 2));
}

#[test]
fn buses_feed_parents_and_apply_each_compressor_once() {
    let mut m = Mixer::new(1000, [4, 4]);
    let mk = |db: f32| CompressorParams { makeup_db: db, ..CompressorParams::default() };
    // leaf (+6.02 dB = x2) -> mid (none) -> root (+6.02 dB); a sibling leaf without nodes.
    let x2 = 20.0 * 2f32.log10();
    let a = m.bus(&[("root/mid/a".into(), vec![mk(x2)]), ("root/mid".into(), vec![]), ("root".into(), vec![mk(x2)])]);
    let b = m.bus(&[("root/b".into(), vec![]), ("root".into(), vec![mk(x2)])]);
    assert_eq!(m.bus(&[("root/mid/a".into(), vec![]), ("root/mid".into(), vec![]), ("root".into(), vec![])]), a, "bus reused by id");
    let one = Arc::new(Clip { path: "one".into(), rate: 1000, source_channels: 2, frames: vec![[0.01, -0.01]; 100].into_boxed_slice() });
    m.start(Source::Clip(one.clone()), VoiceSpec { bus: Some(a), ..spec(1.0, 100) }).unwrap();
    m.start(Source::Clip(one.clone()), VoiceSpec { bus: Some(b), ..spec(1.0, 100) }).unwrap();
    m.start(Source::Clip(one), VoiceSpec { bus: None, ..spec(1.0, 100) }).unwrap();
    let mut out = vec![0.0f32; 20];
    m.render(&mut out, 2);
    // 0.01 x 4 (leaf and root) + 0.01 x 2 (root) + 0.01 (direct) = 0.07
    assert!((out[2] - 0.07).abs() < 1e-6 && (out[3] + 0.07).abs() < 1e-6, "{out:?}");
    assert_eq!(m.bus_states().len(), 4);
}

/// Bed, cast and event levels through the soundchannels.json chain with the compressor stage off
/// and on (installed game; prints the table for the report).
#[test]
fn channel_compressor_levels() {
    let read = install();
    let bank = crate::tables::Bank::load(&read).unwrap();
    let rate = CAPTURE_RATE;
    // Blood Moor (environment 2): bed from 0 s, a Fire Bolt cast (stsound + travel) at 4 s, the
    // travel stopped at 5 s (stands in for the missile range), a bird event at 7 s. Same selector
    // seed as the viewer.
    let evs: [(f64, &str); 4] = [(0.0, "scene_wilderness_day"), (4.0, "sorceress_cast_fire"), (4.0, "sorceress_firebolt_1"), (7.0, "event_wild_day_1")];
    let total = (10.0 * rate as f64) as usize;
    let run = |comp: bool, only: Option<&str>| -> (Vec<[f32; 2]>, Vec<String>) {
        let mut m = Mixer::new(rate, [4, 40]);
        let mut sel = crate::tables::Selector::new(1141, 0);
        let mut starts: Vec<(usize, &str, Source, VoiceSpec)> = Vec::new();
        let mut info = Vec::new();
        for &(at_s, name) in &evs {
            let c = sel.select(&bank, name).unwrap();
            if only.is_some_and(|o| o != name) {
                continue;
            }
            let row = &bank.rows[c.row];
            let (g, _) = bank.channel_gain(&row.channel).unwrap();
            let path: Vec<(String, Vec<CompressorParams>)> = bank
                .channel_path(&row.channel)
                .unwrap()
                .into_iter()
                .map(|(id, nodes)| {
                    let comps = if comp { nodes.iter().filter(|n| n.kind == "compressor").map(|n| CompressorParams::from_node(|k| n.param(k)).0).collect() } else { vec![] };
                    (id, comps)
                })
                .collect();
            let bus = m.bus(&path);
            let p = row.paths().into_iter().find(|p| read(p).is_ok()).unwrap();
            let bytes = read(&p).unwrap();
            let src = if row.stream { Source::Stream(Box::new(Stream::open(&p, bytes, row.looped).unwrap())) } else { Source::Clip(Clip::decode(&p, bytes).unwrap()) };
            let gain = g * c.volume as f64 / 255.0;
            info.push(format!("{name} -> {} channel {} vol {} pitch {} gain {gain:.4}", row.sound, row.channel, c.volume, c.pitch_percent));
            let len = if let Source::Clip(c) = &src { c.frames.len() as u64 } else { u64::MAX };
            let spec = VoiceSpec {
                gain: gain as f32,
                pitch_percent: c.pitch_percent,
                fade_in_ticks: row.fade_in,
                fade_out_ticks: row.fade_out,
                looped: row.looped,
                loop_start: if row.block1 > 0 && (row.block1 as u64) < len { row.block1 as u64 } else { 0 },
                is_2d: row.is_2d,
                bus: Some(bus),
            };
            starts.push(((at_s * rate as f64) as usize, name, src, spec));
        }
        let mut got = Vec::with_capacity(total);
        let mut out = vec![0.0f32; 480 * 2];
        let mut pending = starts.into_iter().peekable();
        let mut travel = None;
        while got.len() < total {
            while pending.peek().is_some_and(|(at, ..)| *at <= got.len()) {
                let (_, name, src, spec) = pending.next().unwrap();
                let id = m.start(src, spec);
                if name == "sorceress_firebolt_1" {
                    travel = id;
                }
            }
            if got.len() == (5.0 * rate as f64) as usize {
                if let Some(id) = travel.take() {
                    m.stop(id);
                }
            }
            m.pump().unwrap();
            m.render(&mut out, 2);
            got.extend(out.chunks(2).map(|f| [f[0], f[1]]));
        }
        (got, info)
    };
    let stats = |x: &[[f32; 2]], a: f64, b: f64| -> (f32, f64) {
        let w = &x[(a * rate as f64) as usize..(b * rate as f64) as usize];
        let peak = w.iter().map(|f| f[0].abs().max(f[1].abs())).fold(0.0, f32::max);
        let rms = (w.iter().map(|f| (f[0] as f64).powi(2) + (f[1] as f64).powi(2)).sum::<f64>() / (2 * w.len()) as f64).sqrt();
        (peak, rms)
    };
    let db = |v: f64| 20.0 * v.max(1e-12).log10();
    for comp in [false, true] {
        let (mix, info) = run(comp, None);
        let (bed, _) = run(comp, Some("scene_wilderness_day"));
        let (cast, _) = run(comp, Some("sorceress_cast_fire"));
        if !comp {
            for l in &info {
                eprintln!("level {l}");
            }
        }
        for (label, x, a, b) in [("bed alone 1-4 s", &bed, 1.0, 4.0), ("cast stsound alone 4-5 s", &cast, 4.0, 5.0), ("mix 1-4 s (bed)", &mix, 1.0, 4.0), ("mix 4-5 s (cast + travel + bed)", &mix, 4.0, 5.0), ("mix 7-9 s (event + bed)", &mix, 7.0, 9.0)] {
            let (p, r) = stats(x, a, b);
            eprintln!("level compressor {} | {label} | peak {p:.5} ({:.1} dBFS) | rms {r:.5} ({:.1} dBFS)", if comp { "on " } else { "off" }, db(p as f64), db(r));
        }
    }
}

/// Recorder hand-over in OFFLINE mode (zip -12): the viewer steps 60 s of frames with the
/// recorder's fixed dt (1/fps as f32), pulls `frames_for(dt)` per frame and pushes every tap block.
/// Video frame k is at k/fps; the audio must hold floor(k * rate / fps) frames at every k (no
/// drift), and the pushed blocks must be contiguous in the sample clock (no gap, no overlap).
#[test]
fn offline_recorder_handover_has_no_drift() {
    for rate in [48_000u32, 44_100] {
        for fps in [24u32, 25, 30, 50, 60, 120, 144, 165, 240] {
            let mut m = Mixer::new(rate, [4, 40]);
            let tap = m.tap(256);
            let mut clock = OfflineClock::default();
            let dt = 1.0f32 / fps as f32;
            let (mut next, mut pushed) = (0u64, 0u64);
            let frames = 60 * fps as u64;
            for k in 1..=frames {
                let n = clock.frames_for(dt as f64, rate);
                m.pull(n).unwrap();
                for b in tap.try_iter() {
                    assert_eq!((b.first_frame, b.rate, b.channels), (next, rate, 2), "rate {rate} fps {fps} frame {k}: block not contiguous");
                    let len = b.samples.len() as u64 / 2;
                    next += len;
                    pushed += len;
                }
                assert_eq!(pushed, k * rate as u64 / fps as u64, "rate {rate} fps {fps}: drift at frame {k}");
            }
            assert_eq!((pushed, m.clock, m.stats.tap_dropped), (60 * rate as u64, 60 * rate as u64, 0), "rate {rate} fps {fps}");
        }
    }
    // The old f32 step drifted: 1/60 as f32 is 800.00004 frames at 48 kHz.
    let raw = (0..216_000u64).fold((0.0f64, 0u64), |(owed, sum), _| {
        let o = owed + (1.0f32 / 60.0) as f64 * 48_000.0;
        (o - o.floor(), sum + o.floor() as u64)
    });
    assert!(raw.1 > 216_000 * 800, "the uncorrected step gains frames over an hour ({})", raw.1);
}


/// 3D voice gains. Mono routes input 0 by [0] left / [1] right; stereo by the full
/// audio matrix layout (input i -> [2i] left, [2i+1] right); set_matrix moves a playing voice.
#[test]
fn voice_matrix_routes_mono_and_stereo() {
    let rate = 48_000;
    let mono = Arc::new(Clip { path: "m".into(), rate, source_channels: 1, frames: vec![[0.5, 0.5]; 1000].into_boxed_slice() });
    let st = Arc::new(Clip { path: "s".into(), rate, source_channels: 2, frames: vec![[1.0, 0.25]; 1000].into_boxed_slice() });
    let mut m = Mixer::new(rate, [4, 40]);
    let a = m.start_at(Source::Clip(mono), spec(1.0, 100), Some([0.2, 0.8, 9.0, 9.0])).unwrap();
    let mut out = vec![0.0; 2 * 4];
    m.render(&mut out, 2);
    assert!((out[0] - 0.1).abs() < 1e-6 && (out[1] - 0.4).abs() < 1e-6, "{out:?}");
    assert!(m.set_matrix(a, None));
    m.render(&mut out, 2);
    assert!((out[0] - 0.5).abs() < 1e-6 && (out[1] - 0.5).abs() < 1e-6, "{out:?}");
    m.stop(a);
    m.render(&mut out, 2);
    m.start_at(Source::Clip(st), spec(0.5, 100), Some([0.6, 0.4, 0.1, 0.9])).unwrap();
    m.render(&mut out, 2);
    // L = (0.6*1 + 0.1*0.25)*0.5, R = (0.4*1 + 0.9*0.25)*0.5
    assert!((out[0] - 0.3125).abs() < 1e-6 && (out[1] - 0.3125).abs() < 1e-6, "{out:?}");
    assert!(!m.set_matrix(999, None));
}

/// A moved voice's new 3D gains ramp linearly over the next mixed block (no step);
/// later blocks hold the new gains; two updates before one block ramp from the gains that block started with.
#[test]
fn set_matrix_ramps_over_the_next_block() {
    let rate = 48_000;
    let mono = Arc::new(Clip { path: "m".into(), rate, source_channels: 1, frames: vec![[0.5, 0.5]; 1000].into_boxed_slice() });
    let mut m = Mixer::new(rate, [4, 40]);
    let a = m.start_at(Source::Clip(mono), spec(1.0, 100), Some([0.2, 0.2, 0.0, 0.0])).unwrap();
    let mut out = vec![0.0; 2 * 4];
    m.render(&mut out, 2);
    assert!(out.iter().all(|v| (v - 0.1).abs() < 1e-6), "{out:?}");
    assert!(m.set_matrix(a, Some([0.6, 0.6, 0.0, 0.0])));
    assert!(m.set_matrix(a, Some([1.0, 1.0, 0.0, 0.0])));
    m.render(&mut out, 2);
    let left: Vec<f32> = out.chunks(2).map(|f| f[0]).collect();
    for (got, want) in left.iter().zip([0.2, 0.3, 0.4, 0.5]) {
        assert!((got - want).abs() < 1e-6, "{left:?}");
    }
    m.render(&mut out, 2);
    assert!(out.iter().all(|v| (v - 0.5).abs() < 1e-6), "{out:?}");
}

/// load: a reserved voice is silent and does not advance until filled; it then plays from its
/// first frame with its fade-in; a stop while it loads removes it (fill refused); it counts against
/// the voice cap while it waits.
#[test]
fn load_reserved_voice_waits_silently_then_plays_from_frame_zero() {
    let mut m = Mixer::new(100, [1, 2]);
    let id = m.reserve(VoiceSpec { looped: true, ..spec(1.0, 100) }).unwrap();
    assert!(m.pending(id) && m.playing(id));
    let mut out = vec![0.0; 2 * 8];
    m.render(&mut out, 2);
    assert!(out.iter().all(|s| *s == 0.0), "a reserved voice sounds");
    assert!(m.reserve(spec(1.0, 100)).is_some());
    assert!(m.reserve(spec(1.0, 100)).is_none(), "the waiting voices count against the 3D cap of 2");
    assert!(m.fill(id, Source::Clip(ramp(100, 10)), 4, None));
    assert!(!m.pending(id) && m.stats.started == 1);
    let mut out = vec![0.0; 2 * 12];
    m.render(&mut out, 2);
    let got: Vec<f32> = out.chunks(2).map(|f| (f[0] * 10.0).round()).collect();
    assert_eq!(got, vec![0., 1., 2., 3., 4., 5., 6., 7., 8., 9., 4., 5.], "frame 0 first, loop_start from fill");
    let late = m.reserve(VoiceSpec { is_2d: true, fade_out_ticks: 10, ..spec(1.0, 100) }).unwrap();
    m.stop(late);
    assert!(!m.playing(late));
    assert!(!m.fill(late, Source::Clip(ramp(100, 10)), 0, None), "stopped while loading: refused");
    m.render(&mut out, 2);
    assert!(!m.voices.iter().any(|v| v.id == late));
}

/// A full 3D cap releases the weakest voice for a strictly higher-priority start (1.14d
/// order: lowest priority, then farthest, then oldest); an equal or lower priority start is refused; `steal = false`
/// refuses all.
#[test]
fn steal_full_cap_releases_the_lowest_priority_voice() {
    let mut m = Mixer::new(48_000, [1, 3]);
    let a = m.start_at_prio(Source::Clip(ramp(100, 10)), spec(0.5, 100), None, 0).unwrap();
    let b = m.start_at_prio(Source::Clip(ramp(100, 10)), spec(0.2, 100), None, 0).unwrap();
    let c = m.start_at_prio(Source::Clip(ramp(100, 10)), spec(1.0, 100), None, 80).unwrap();
    assert!(m.start_at_prio(Source::Clip(ramp(100, 10)), spec(1.0, 100), None, 0).is_none(), "equal priority: refused");
    let d = m.start_at_prio(Source::Clip(ramp(100, 10)), spec(1.0, 100), None, 100).unwrap();
    assert_eq!(m.last_stolen, Some((a, 0)), "both priority 0 and centred: the older one (level plays no part)");
    assert!(!m.playing(a) && m.playing(b) && m.playing(c) && m.playing(d));
    let e = m.start_at_prio(Source::Clip(ramp(100, 10)), spec(1.0, 100), None, 100).unwrap();
    assert_eq!(m.last_stolen, Some((b, 0)));
    assert!(m.start_at_prio(Source::Clip(ramp(100, 10)), spec(1.0, 100), None, 80).is_none(), "80 vs 80 and 100s: refused");
    assert!(m.playing(c) && m.playing(d) && m.playing(e));
    // Equal priorities: the farther voice goes before the older one.
    assert!(m.set_distance(e, 400.0 * 400.0) && m.set_distance(d, 100.0 * 100.0));
    let f = m.start_at_prio(Source::Clip(ramp(100, 10)), spec(1.0, 100), None, 90).unwrap();
    assert_eq!(m.last_stolen, Some((c, 80)), "priority first");
    let g = m.start_at_prio(Source::Clip(ramp(100, 10)), spec(1.0, 100), None, 200).unwrap();
    assert_eq!(m.last_stolen, Some((f, 90)));
    let h = m.start_at_prio(Source::Clip(ramp(100, 10)), spec(1.0, 100), None, 200).unwrap();
    assert_eq!(m.last_stolen, Some((e, 100)), "of the two priority-100 voices the farther, though younger");
    assert!(m.playing(d) && m.playing(g) && m.playing(h));
    assert_eq!((m.stats.stolen, m.stats.rejected), (5, 2));
    m.steal = false;
    assert!(m.start_at_prio(Source::Clip(ramp(100, 10)), spec(1.0, 100), None, 255).is_none(), "steal off: refused");
    // 2D voices are their own class.
    assert!(m.start_at_prio(Source::Clip(ramp(100, 10)), VoiceSpec { is_2d: true, ..spec(1.0, 100) }, None, 0).is_some());
}

/// gains: a channel's runtime multiplier scales every voice of that channel and of its child channels (the
/// options sliders, SOURCE: group volume = json volume x multiplier), clamped to [0, 1], ramped over one block,
/// kept for a bus built after it was set; a sibling channel is untouched.
#[test]
fn gains_channel_multiplier_scales_its_subtree() {
    let dc = || Arc::new(Clip { path: "dc".into(), rate: 48_000, source_channels: 2, frames: vec![[0.5f32, 0.5]; 48_000].into_boxed_slice() });
    let mut m = Mixer::new(48_000, [4, 40]);
    assert!(!m.set_channel_multiplier("sfx/monster_hd", 0.25), "no bus yet: kept for later");
    let mon = m.bus(&[("sfx/monster_hd".into(), vec![]), ("sfx".into(), vec![]), ("master".into(), vec![])]);
    let vo = m.bus(&[("vo".into(), vec![]), ("master".into(), vec![])]);
    let a = m.start(Source::Clip(dc()), VoiceSpec { bus: Some(mon), looped: true, ..spec(1.0, 100) }).unwrap();
    let _ = a;
    let mut out = vec![0.0f32; 2 * 480];
    m.render(&mut out, 2);
    assert!((out[2 * 479] - 0.125).abs() < 1e-5, "leaf set before its bus: 0.5 x 0.25 = {}", out[2 * 479]);
    // The parent channel halves its whole subtree; the first block ramps from the old product to the new one.
    assert!(m.set_channel_multiplier("sfx", 0.5));
    m.render(&mut out, 2);
    assert!((out[0] - 0.125).abs() < 1e-3 && (out[2 * 479] - 0.0625).abs() < 2e-4, "ramp {} -> {}", out[0], out[2 * 479]);
    m.render(&mut out, 2);
    assert!(out.iter().step_by(2).all(|x| (x - 0.0625).abs() < 1e-5), "steady 0.5 x 0.25 x 0.5");
    // Clamp to [0, 1] as the game's setter does.
    assert!(m.set_channel_multiplier("sfx/monster_hd", 7.0));
    assert_eq!(m.channel_multiplier("sfx/monster_hd"), 1.0);
    m.render(&mut out, 2);
    m.render(&mut out, 2);
    assert!((out[2 * 479] - 0.25).abs() < 1e-5, "leaf 1.0 x sfx 0.5: {}", out[2 * 479]);
    // A sibling subtree (vo) keeps its level; master scales both.
    let b = m.start(Source::Clip(dc()), VoiceSpec { bus: Some(vo), looped: true, ..spec(1.0, 100) }).unwrap();
    m.stop(a);
    m.render(&mut out, 2);
    assert!((out[2 * 479] - 0.5).abs() < 1e-5, "vo untouched by sfx: {}", out[2 * 479]);
    m.set_channel_multiplier("master", 0.0);
    m.render(&mut out, 2);
    m.render(&mut out, 2);
    assert!(out.iter().all(|x| *x == 0.0), "master 0 silences everything");
    let _ = b;
}

#[test]
fn bestiary_scope_volumes_scale_ongoing_samples_independently() {
    let mut mixer = Mixer::new(48_000, [8, 0]);
    mixer.set_class_gains(0.8, 0.6);
    mixer.set_channel_multiplier("master", 0.5);
    let bus = mixer.bus(&[("master".into(), vec![])]);
    let mix = |mixer: &mut Mixer| {
        let mut samples = [0.0; 64];
        mixer.render(&mut samples, 2);
        samples
    };
    mix(&mut mixer); // settle global gain, independently of any local slider
    mixer.set_bestiary_volumes(0, 35);
    let mut start = |scope, value| {
        let voice = mixer.reserve_scoped(VoiceSpec { bus: Some(bus), looped: true, is_2d: true, ..spec(1.0, 100) }, PRIORITY_UNSET, scope).unwrap();
        let clip = Arc::new(Clip { path: "scope-level".into(), rate: 48_000, source_channels: 2, frames: vec![value; 100].into_boxed_slice() });
        assert!(mixer.fill(voice, Source::Clip(clip), 0, None));
        voice
    };
    let effects = start(VoiceScope::Bestiary, [0.5, 0.0]);
    let scene = start(VoiceScope::Cinematic, [0.0, 0.25]);
    let game = start(VoiceScope::Gameplay, [0.05, 0.1]);
    let menu = start(VoiceScope::Menu, [0.025, 0.05]);
    let expect = |frame: &[f32], effects: f32, ambience: f32| {
        let baseline = [0.05 + 0.025, 0.1 + 0.05];
        assert!((frame[0] - (baseline[0] + 0.5 * effects) * 0.4).abs() < 1e-6, "left {}", frame[0]);
        assert!((frame[1] - (baseline[1] + 0.25 * ambience) * 0.4).abs() < 1e-6, "right {}", frame[1]);
    };
    expect(&mix(&mut mixer)[..2], 0.0, 0.35); // no entry burst
    for (from, to, fixed) in [(0_u8, 50, 35), (50, 100, 35), (100, 0, 35)] {
        mixer.set_bestiary_volumes(to, fixed);
        let ramp = mix(&mut mixer);
        expect(&ramp[..2], f32::from(from) / 100.0, 0.35);
        expect(&ramp[32..34], f32::from(u16::from(from) + u16::from(to)) / 200.0, 0.35);
        expect(&mix(&mut mixer)[..2], f32::from(to) / 100.0, 0.35);
    }
    for ambience in [0, 50, 100] {
        mixer.set_bestiary_volumes(0, ambience);
        mix(&mut mixer);
        expect(&mix(&mut mixer)[..2], 0.0, f32::from(ambience) / 100.0);
    }
    assert!(mixer.playing(effects) && mixer.playing(scene));
    assert_eq!(mixer.channel_multiplier("master"), 0.5);
    mixer.mute = true;
    assert!(mix(&mut mixer).iter().all(|&sample| sample == 0.0));
    mixer.mute = false;
    mixer.cancel_scope(VoiceScope::Bestiary);
    mixer.cancel_scope(VoiceScope::Cinematic);
    expect(&mix(&mut mixer)[..2], 0.0, 0.0);
    assert!(mixer.playing(game) && mixer.playing(menu));
}

/// A device-only cue is heard on the device render and never reaches a tap block or the offline pull,
/// also across rapid repeats and a new tap (a successive recording). Sound On off drops it.
#[test]
fn reccue_device_only_cue_never_in_taps() {
    let mut m = Mixer::new(48_000, [4, 40]);
    let clip = Arc::new(Clip { path: "cue".into(), rate: 48_000, source_channels: 2, frames: vec![[0.5, -0.5]; 300].into_boxed_slice() });
    let tap = m.tap(64);
    for _ in 0..6 {
        m.monitor_cue(clip.clone(), 1.0, 100, None);
    }
    assert_eq!(m.monitor_cues(), MONITOR_CUES_MAX, "rapid repeats keep at most the cap");
    let mut out = vec![0.0f32; 256];
    m.render_device(&mut out, 2);
    assert!(out.iter().any(|s| *s != 0.0), "the device hears the cue");
    let block = tap.try_recv().expect("one tap block");
    assert!(block.samples.iter().all(|s| *s == 0.0), "the tap block has no cue");
    // the offline pull (recorder fixed step) neither contains nor advances the cue
    let pulled = m.pull(64).unwrap();
    assert!(pulled.iter().all(|s| *s == 0.0));
    assert!(tap.try_recv().unwrap().samples.iter().all(|s| *s == 0.0));
    assert_eq!(m.monitor_cues(), MONITOR_CUES_MAX);
    // a successive recording: a new tap, a new cue while held (offline mode with a device open)
    drop(tap);
    let tap2 = m.tap(64);
    m.held = true;
    m.monitor_cue(clip.clone(), 1.0, 100, None);
    let mut out = vec![0.0f32; 256];
    m.render_device(&mut out, 2);
    assert!(out.iter().any(|s| *s != 0.0), "held device output still carries the cue");
    assert!(tap2.try_recv().is_err(), "a held device render sends no tap block");
    m.held = false;
    for _ in 0..4 {
        let mut out = vec![0.0f32; 256];
        m.render_device(&mut out, 2);
    }
    assert_eq!(m.monitor_cues(), 0, "the cues end with their clip");
    while let Ok(b) = tap2.try_recv() {
        assert!(b.samples.iter().all(|s| *s == 0.0), "no tap block of the second session has the cue");
    }
    m.monitor_cue(clip, 1.0, 100, None);
    m.mute = true;
    let mut out = vec![0.0f32; 256];
    m.render_device(&mut out, 2);
    assert!(out.iter().all(|s| *s == 0.0) && m.monitor_cues() == 0, "Sound On off: silent and dropped");
}

/// Rapid prio-255 `sfx/cursor-ui_hd` 2D clicks (e.g. scrolling Key Bindings on the Act I
/// character select screen) must never steal or silence looping `sfx/ambient/*` beds (`act1_scene_front_end` /
/// `event_fe_act_1_windloop_hd`, `prio=100`) under the installed 4-slot 2D voice cap.
#[test]
fn ui_scroll_burst_never_steals_ambient_loop() {
    let mut m = Mixer::new(48_000, [4, 24]);
    let amb_bus = m.bus(&[
        ("sfx/ambient/scene-2d_hd".into(), vec![]),
        ("sfx/ambient".into(), vec![]),
        ("sfx/eax".into(), vec![]),
        ("sfx".into(), vec![]),
        ("master".into(), vec![]),
    ]);
    let ui_bus = m.bus(&[
        ("sfx/cursor-ui_hd".into(), vec![]),
        ("sfx".into(), vec![]),
        ("master".into(), vec![]),
    ]);
    let clip = Arc::new(Clip { path: "loop".into(), rate: 48_000, source_channels: 2, frames: vec![[0.5, 0.5]; 256].into() });
    let bed = m.start_at_prio(
        Source::Clip(clip.clone()),
        VoiceSpec { looped: true, is_2d: true, bus: Some(amb_bus), ..spec(0.5, 100) },
        None,
        100,
    ).expect("ambient bed starts");
    let wind = m.start_at_prio(
        Source::Clip(clip.clone()),
        VoiceSpec { looped: true, is_2d: true, bus: Some(amb_bus), ..spec(0.5, 100) },
        None,
        100,
    ).expect("ambient wind loop starts");
    // Fire 20 rapid prio-255 UI scroll clicks into the 4-slot 2D cap.
    for _ in 0..20 {
        let _ = m.start_at_prio(
            Source::Clip(clip.clone()),
            VoiceSpec { looped: false, is_2d: true, bus: Some(ui_bus), ..spec(0.5, 100) },
            None,
            255,
        );
    }
    assert!(m.playing(bed), "ambient scene bed must survive UI click bursts");
    assert!(m.playing(wind), "Act I wind howling loop must survive UI click bursts");
}

#[test]
fn ambient_3d_loops_respect_3d_voice_cap() {
    let mut m = Mixer::new(48_000, [4, 2]);
    let obj_bus = m.bus(&[
        ("sfx/ambient/environment-objects_hd".into(), vec![]),
        ("sfx/ambient".into(), vec![]),
        ("sfx/eax".into(), vec![]),
        ("sfx".into(), vec![]),
        ("master".into(), vec![]),
    ]);
    let clip = Arc::new(Clip { path: "fire".into(), rate: 48_000, source_channels: 2, frames: vec![[0.25, 0.25]; 256].into() });
    let s = || VoiceSpec { looped: true, is_2d: false, bus: Some(obj_bus), ..spec(0.5, 100) };
    let v1 = m.start_at_prio(Source::Clip(clip.clone()), s(), None, 100).expect("first 3D ambient loop fits");
    let v2 = m.start_at_prio(Source::Clip(clip.clone()), s(), None, 100).expect("second 3D ambient loop fits");
    assert!(
        m.start_at_prio(Source::Clip(clip), s(), None, 100).is_none(),
        "third equal-priority 3D ambient loop must be refused by the 3D voice cap"
    );
    assert!(m.playing(v1) && m.playing(v2));
}

/// A 3D cap full of same-row monster weapon swings (sounds.txt
/// `Priority` 80, all on `sfx/combat/weapon_hd`) admits the local hero's own swing, because the local player's
/// sounds play at `Priority + 0x50` (1.14d `SOUND_PlaySound`); the monsters' further swings (80) can neither
/// take the hero's voice nor each other's (ties refused). A monster swing of a higher row priority than the
/// weakest monster voice still steals, whatever its bus: no bus rule.
#[test]
fn events_local_hero_swing_beats_a_full_cap_of_monster_swings() {
    let mut m = Mixer::new(48_000, [4, 40]);
    let weapon_bus = m.bus(&[
        ("sfx/combat/weapon_hd".into(), vec![]),
        ("sfx/combat".into(), vec![]),
        ("sfx".into(), vec![]),
        ("master".into(), vec![]),
    ]);
    let monster_bus = m.bus(&[("sfx/monster_hd".into(), vec![]), ("sfx".into(), vec![]), ("master".into(), vec![])]);
    let clip = Arc::new(Clip { path: "events".into(), rate: 48_000, source_channels: 2, frames: vec![[0.4, 0.4]; 512].into() });
    let mut monsters = Vec::new();
    for i in 0..40 {
        let id = m
            .start_at_prio(Source::Clip(clip.clone()), VoiceSpec { bus: Some(weapon_bus), ..spec(0.5, 100) }, None, 80)
            .expect("monster swing fills a 3D slot");
        m.set_distance(id, (100.0 + i as f32 * 10.0).powi(2));
        monsters.push(id);
    }
    assert!(
        m.start_at_prio(Source::Clip(clip.clone()), VoiceSpec { bus: Some(weapon_bus), ..spec(0.5, 100) }, None, 80).is_none(),
        "another monster swing at 80: a tie, refused"
    );
    let hero = m
        .start_at_prio(Source::Clip(clip.clone()), VoiceSpec { bus: Some(weapon_bus), ..spec(1.0, 100) }, None, 80 + LOCAL_PLAYER_PRIORITY_BONUS)
        .expect("the hero's own swing (80 + 0x50) is admitted");
    assert_eq!(m.last_stolen, Some((monsters[39], 80)), "the farthest monster swing gave way");
    for _ in 0..20 {
        let _ = m.start_at_prio(Source::Clip(clip.clone()), VoiceSpec { bus: Some(weapon_bus), ..spec(0.9, 100) }, None, 80);
    }
    assert!(m.playing(hero), "monster swings never take the hero's voice");
    let roar = m
        .start_at_prio(Source::Clip(clip.clone()), VoiceSpec { bus: Some(monster_bus), ..spec(0.9, 100) }, None, 100)
        .expect("a priority-100 monster voice takes a priority-80 one");
    assert!(m.playing(hero) && m.playing(roar));
}

/// duration ( Act II crickets): a looping row with a sounds.txt `Duration` (Act II town crickets
/// `event_town_2_day_hd_1`: `Loop` 1, `Duration` 50, `Fade Out` 6) plays `Duration` counter ticks and then ends
/// through its `Fade Out` (1.14d `UpdateAllChannels` stops it; a `Loop` row is re-armed only with `Duration` 0).
/// Before, the loop never ended, so every scheduled event that picked it stacked one more cricket loop, and looping
/// `sfx/ambient` voices are outside the voice caps. A row without a `Duration` keeps looping; a held voice (pause)
/// does not count down.
#[test]
fn duration_looped_row_ends_after_its_duration_through_fade_out() {
    let rate = 48_000u32;
    let mut m = Mixer::new(rate, [4, 40]);
    let clip = Arc::new(Clip { path: "duration".into(), rate, source_channels: 2, frames: vec![[0.5, 0.5]; 4_800].into() });
    let cricket = VoiceSpec { looped: true, fade_out_ticks: 6, ..spec(1.0, 100) };
    let a = m.start(Source::Clip(clip.clone()), cricket.clone()).expect("cricket loop starts");
    assert!(m.set_duration(a, 50), "a live voice takes the row's Duration");
    let b = m.start(Source::Clip(clip.clone()), cricket).expect("an unlimited loop starts");
    assert!(m.set_duration(b, 0), "Duration 0: no limit");
    assert_eq!(m.duration_left(b), None);
    assert!(!m.set_duration(9_999, 50), "no such voice");
    let life = 50 * rate as u64 / 25; // 2 s
    assert_eq!(m.duration_left(a), Some(life));
    // A held Sound-class voice neither sounds nor counts down.
    m.hold_sound = true;
    m.pull(4_800).unwrap();
    assert_eq!(m.duration_left(a), Some(life), "the pause holds the Duration");
    m.hold_sound = false;
    m.pull((life - 480) as usize).unwrap();
    assert!(m.playing(a) && m.joinable(a), "still inside its Duration");
    m.pull(960).unwrap();
    assert!(m.playing(a) && !m.joinable(a), "past its Duration: fading out over the row's Fade Out");
    let fade = 6 * rate as usize / 25;
    m.pull(fade + 480).unwrap();
    assert!(!m.playing(a), "the cricket loop ended after Duration + Fade Out");
    assert!(m.playing(b), "a looping row without a Duration keeps playing");
    // Without a Fade Out the voice ends at once.
    let c = m.start(Source::Clip(clip), VoiceSpec { looped: true, ..spec(1.0, 100) }).unwrap();
    m.set_duration(c, 1);
    m.pull(rate as usize / 25 + 2).unwrap();
    assert!(!m.playing(c), "Duration without Fade Out: ended at once");
}

#[test]
fn nonfinite_samples_gains_and_zero_pitch_are_sanitized() {
    // NaN compressor params keep defaults rather than poisoning the bus.
    let (p, skipped) = CompressorParams::from_node(node_of(&[("threshold", f64::NAN), ("attack", f64::INFINITY)]));
    assert_eq!(p, CompressorParams::default());
    assert_eq!(skipped.len(), 2);

    let mut m = Mixer::new(48_000, [4, 4]);
    let poison = Arc::new(Clip {
        path: "poison".into(),
        rate: 48_000,
        source_channels: 2,
        frames: vec![[f32::NAN, f32::INFINITY], [f32::NEG_INFINITY, 2.5], [0.25, -0.25]].into_boxed_slice(),
    });
    let id = m.start(Source::Clip(poison), spec(1.0, 0)).expect("pitch 0 clamped to 1%");
    let mut out = vec![0.0f32; 2 * 400];
    m.render(&mut out, 2);
    assert!(out.iter().all(|s| s.is_finite() && (-1.0..=1.0).contains(s)), "output must stay finite and bounded");
    assert!(m.stats.clipped_samples > 0);
    // Voice advances despite pitch_percent == 0 and completes cleanly instead of starving a slot.
    assert!(!m.playing(id));

    // Non-finite class and voice gains clamp cleanly to 0 instead of propagating NaN/inf.
    m.set_class_gains(f32::NAN, f32::INFINITY);
    let clean = Arc::new(Clip { path: "dc".into(), rate: 48_000, source_channels: 2, frames: vec![[0.5, 0.5]; 64].into_boxed_slice() });
    let v = m.start(Source::Clip(clean), spec(f32::NAN, 100)).unwrap();
    assert!(m.set_gain(v, f32::INFINITY));
    let mut out = vec![0.0f32; 64];
    m.render(&mut out, 2);
    assert!(out.iter().all(|&s| s == 0.0));
}

#[test]
fn steal_prefers_fading_out_tails_before_live_voices() {
    let mut m = Mixer::new(48_000, [1, 2]);
    let clip = Arc::new(Clip { path: "hit".into(), rate: 48_000, source_channels: 2, frames: vec![[0.3, 0.3]; 48_000].into_boxed_slice() });
    let s = || VoiceSpec { fade_out_ticks: 25, ..spec(0.5, 100) };
    let live_low = m.start_at_prio(Source::Clip(clip.clone()), s(), None, 80).unwrap();
    let fading_high = m.start_at_prio(Source::Clip(clip.clone()), s(), None, 90).unwrap();
    // Stop the priority-90 voice so it enters its 1 s fade-out tail.
    m.stop(fading_high);
    assert!(m.playing(fading_high) && !m.joinable(fading_high));
    // A new equal-priority-90 voice steals the fading-out tail rather than starving or stealing the live voice.
    let newcomer = m.start_at_prio(Source::Clip(clip.clone()), s(), None, 90).expect("fading tail yields to equal priority");
    assert_eq!(m.last_stolen, Some((fading_high, 90)));
    assert!(m.playing(live_low) && m.playing(newcomer) && !m.playing(fading_high));
    // With two live voices (80, 90), a live tie at 80 is still refused.
    assert!(m.start_at_prio(Source::Clip(clip), s(), None, 80).is_none());
}

#[test]
fn stream_time_ms_reports_streamed_voice_clock() {
    let n = 48_000u32;
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + n * 2).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&48_000u32.to_le_bytes());
    wav.extend_from_slice(&96_000u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(n * 2).to_le_bytes());
    wav.resize(44 + (n * 2) as usize, 0);
    let stream = Stream::open("clock.wav", wav, false).unwrap();
    let mut m = Mixer::new(48_000, [2, 2]);
    let id = m.start(Source::Stream(Box::new(stream)), VoiceSpec { is_2d: true, ..spec(1.0, 100) }).unwrap();
    assert_eq!(m.stream_time_ms(id), Some(0.0));
    m.pull(24_000).unwrap();
    let ms = m.stream_time_ms(id).unwrap();
    assert!((ms - 500.0).abs() < 1e-3, "expected 500 ms, got {ms}");
}
