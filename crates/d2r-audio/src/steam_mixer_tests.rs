//! The ignored mixer tests require the Steam Audio 4.8.1 Windows x64 phonon.dll.
//! Set D2R_STEAM_PHONON to its absolute path. Steam::open verifies the pinned SHA-256.
use super::*;
use crate::mix::{Clip, Mixer, Source, VoiceSpec, CAPTURE_RATE, STEAM_BLOCK};
use std::sync::Arc;

fn phonon() -> std::path::PathBuf {
    let path = std::env::var_os("D2R_STEAM_PHONON")
        .map(std::path::PathBuf::from)
        .expect("set D2R_STEAM_PHONON to the absolute path of phonon.dll");
    assert!(path.is_absolute() && path.is_file(), "D2R_STEAM_PHONON must name an existing file by absolute path");
    path
}

/// Mono 440 Hz tone (decoded as [s, s], `source_channels` 1).
fn tone(seconds: f32) -> Arc<Clip> {
    let n = (CAPTURE_RATE as f32 * seconds) as usize;
    let frames: Vec<[f32; 2]> = (0..n).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / CAPTURE_RATE as f32).sin() * 0.5).map(|s| [s, s]).collect();
    Arc::new(Clip { path: "tone".into(), rate: CAPTURE_RATE, source_channels: 1, frames: frames.into_boxed_slice() })
}

/// Mono white noise from a fixed LCG (broadband, so two HRTF paths do not interfere as a pure tone does).
fn noise(seconds: f32) -> Arc<Clip> {
    let n = (CAPTURE_RATE as f32 * seconds) as usize;
    let mut x = 12345u32;
    let frames: Vec<[f32; 2]> = (0..n)
        .map(|_| {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            let s = ((x >> 8) as f32 / 16777216.0 - 0.5) * 0.5;
            [s, s]
        })
        .collect();
    Arc::new(Clip { path: "noise".into(), rate: CAPTURE_RATE, source_channels: 1, frames: frames.into_boxed_slice() })
}

fn spec() -> VoiceSpec {
    VoiceSpec { gain: 1.0, pitch_percent: 100, fade_in_ticks: 0, fade_out_ticks: 0, looped: true, loop_start: 0, is_2d: false, bus: None }
}

fn energy(out: &[f32]) -> [f64; 2] {
    let mut e = [0.0f64; 2];
    for f in out.chunks(2) {
        e[0] += (f[0] as f64).powi(2);
        e[1] += (f[1] as f64).powi(2);
    }
    e
}

/// One point at `dir`.
fn one(dir: [f32; 3], gain: f32) -> Steer {
    Steer { dir: [dir, [0.0; 3]], points: 1, gain }
}

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
}

fn mixer(output: Output) -> Mixer {
    let p = phonon();
    let t = std::time::Instant::now();
    let s = Steam::open(&p, CAPTURE_RATE, output).expect("Steam Audio opens");
    println!("steam open {} {:.0} ms (hash check, context, {SLOTS} effects)", output.name(), t.elapsed().as_secs_f64() * 1e3);
    let mut m = Mixer::new(CAPTURE_RATE, [64, 64]);
    m.attach_steam(s);
    m
}

#[test]
fn steer_maps_the_game_vector() {
    // Listener 280 above on y: a source at the listener's x and y = 0 is straight ahead (-z).
    let s = steer_from_rel([0.0, 0.0, 0.0], 280.0, 1.0, 0, 1).unwrap();
    assert_eq!((s.dir[0], s.points), ([0.0, 0.0, -1.0], 1));
    let s = steer_from_rel([280.0, 280.0, 0.0], 280.0, 0.5, 0, 1).unwrap();
    assert_eq!((s.dir[0], s.gain), ([1.0, 0.0, 0.0], 0.5));
    let s = steer_from_rel([0.0, 560.0, 0.0], 280.0, 1.0, 0, 1).unwrap();
    assert_eq!(s.dir[0], [0.0, 0.0, 1.0]);
    assert!(steer_from_rel([0.0, 280.0, 0.0], 280.0, 1.0, 0, 1).is_none());
    // Spread 90 turns the two channels by +45 and -45 degrees: channel 0 to the left, channel 1 to the right
    // (the game's matrix pans its virtual channel 0 left the same way).
    let h = std::f32::consts::FRAC_1_SQRT_2;
    for channels in [1, 2] {
        let s = steer_from_rel([0.0, 0.0, 0.0], 280.0, 1.0, 90, channels).unwrap();
        assert_eq!(s.points, 2);
        assert!(near(s.dir[0], [-h, 0.0, -h]) && near(s.dir[1], [h, 0.0, -h]), "{s:?}");
    }
    let m = crate::spatial::mode2_matrix([0.0, 1.0], 90.0, 2).unwrap();
    assert!(m[0] > m[1] && m[3] > m[2], "matrix: channel 0 left, channel 1 right");
    // A stereo voice without spread: two points at one direction.
    let s = steer_from_rel([280.0, 280.0, 0.0], 280.0, 1.0, 0, 2).unwrap();
    assert_eq!((s.points, s.dir[0], s.dir[1]), (2, [1.0, 0.0, 0.0], [1.0, 0.0, 0.0]));
    assert!(steer_from_rel([1.0, 0.0, 0.0], 280.0, 1.0, 0, 6).is_none());
    assert_eq!(Output::parse(" Speakers"), Some(Output::Speakers));
    assert_eq!(Output::parse("headphones"), Some(Output::Headphones));
    assert_eq!(Output::parse("auto"), None);
    assert_eq!(BLOCK, STEAM_BLOCK);
}

/// A voice on the right is louder on the right, on the left louder on the left, for both outputs; the
/// game's falloff gain scales the energy by its square.
#[test]
#[ignore = "requires D2R_STEAM_PHONON pointing to the absolute path of Steam Audio 4.8.1 Windows x64 phonon.dll"]
fn steam_voice_follows_direction_and_falloff() {
    for output in [Output::Headphones, Output::Speakers] {
        let mut m = mixer(output);
        let id = m.start(Source::Clip(tone(2.0)), spec()).unwrap();
        let mut run = |m: &mut Mixer, dir: [f32; 3], gain: f32| {
            assert!(m.set_steer(id, Some(one(dir, gain))));
            let _settle = m.pull(4800).unwrap();
            energy(&m.pull(9600).unwrap())
        };
        let right = run(&mut m, [1.0, 0.0, 0.0], 1.0);
        let left = run(&mut m, [-1.0, 0.0, 0.0], 1.0);
        let ahead = run(&mut m, [0.0, 0.0, -1.0], 1.0);
        let half = run(&mut m, [0.0, 0.0, -1.0], 0.5);
        println!("steam {} energy L/R: right {:.1}/{:.1} left {:.1}/{:.1} ahead {:.1}/{:.1} ahead at gain 0.5 {:.1}/{:.1}", output.name(), right[0], right[1], left[0], left[1], ahead[0], ahead[1], half[0], half[1]);
        // HRTF at 440 Hz gives about 3:1 between the ears (little level difference at low frequency).
        assert!(right[1] > right[0] * 2.0, "{output:?} right");
        assert!(left[0] > left[1] * 2.0, "{output:?} left");
        assert!((ahead[0] / ahead[1] - 1.0).abs() < 0.2, "{output:?} ahead is balanced");
        let r = (half[0] + half[1]) / (ahead[0] + ahead[1]);
        assert!((r - 0.25).abs() < 0.02, "{output:?} gain 0.5 gives a quarter of the energy ({r})");
        assert!(m.stats.steam_blocks > 0 && m.steam_failed.is_none());
        // For the report: the pan matrix level of the same tone at the centre (0.7071 per side).
        let mut c = Mixer::new(CAPTURE_RATE, [64, 64]);
        let v = c.start_at(Source::Clip(tone(2.0)), spec(), Some([std::f32::consts::FRAC_1_SQRT_2, std::f32::consts::FRAC_1_SQRT_2, 0.0, 0.0])).unwrap();
        let _ = v;
        let _settle = c.pull(4800).unwrap();
        let e = energy(&c.pull(9600).unwrap());
        println!("steam {} centre level vs the game pan matrix: Steam {:.1}/{:.1}, matrix {:.1}/{:.1} (ratio {:.2})", output.name(), ahead[0], ahead[1], e[0], e[1], (ahead[0] + ahead[1]) / (e[0] + e[1]));
    }
}

/// Device-sized renders hand out exactly the asked frames: the clock, the tap and the stats count frames
/// handed out, never the blocks mixed ahead.
#[test]
#[ignore = "requires D2R_STEAM_PHONON pointing to the absolute path of Steam Audio 4.8.1 Windows x64 phonon.dll"]
fn steam_renders_any_size() {
    let mut m = mixer(Output::Headphones);
    let tap = m.tap(64);
    let id = m.start(Source::Clip(tone(1.0)), spec()).unwrap();
    m.set_steer(id, Some(one([0.6, 0.0, -0.8], 1.0)));
    let mut total = 0;
    for n in [480usize, 100, 1, 127, 128, 129, 1024] {
        let mut out = vec![0.0f32; n * 2];
        m.render(&mut out, 2);
        total += n;
        assert_eq!(m.clock, total as u64);
        let b = tap.try_recv().unwrap();
        assert_eq!(b.samples.len(), n * 2);
    }
    assert_eq!(m.stats.rendered_frames, total as u64);
    // 6-channel device: stereo in the first two channels, the rest zero.
    let mut out = vec![1.0f32; 300 * 6];
    m.render(&mut out, 6);
    assert!(out.chunks(6).all(|f| f[2..].iter().all(|x| *x == 0.0)));
    assert!(out.chunks(6).any(|f| f[1] != 0.0));
}

/// More positioned voices than slots: the extra voices keep the matrix; ended voices free their slots;
/// centred and stereo voices never take one.
#[test]
#[ignore = "requires D2R_STEAM_PHONON pointing to the absolute path of Steam Audio 4.8.1 Windows x64 phonon.dll"]
fn steam_slots_and_routes() {
    let mut m = mixer(Output::Headphones);
    let mut ids = Vec::new();
    for _ in 0..SLOTS + 3 {
        let id = m.start_at(Source::Clip(tone(0.2)), VoiceSpec { looped: false, ..spec() }, Some([0.7, 0.7, 0.0, 0.0])).unwrap();
        m.set_steer(id, Some(one([0.0, 0.0, -1.0], 1.0)));
        ids.push(id);
    }
    let centred = m.start(Source::Clip(tone(1.0)), spec()).unwrap();
    let stereo = Arc::new(Clip { path: "st".into(), rate: CAPTURE_RATE, source_channels: 2, frames: vec![[0.1, 0.1]; 48_000].into_boxed_slice() });
    let st = m.start_at(Source::Clip(stereo), spec(), Some([0.7, 0.7, 0.0, 0.0])).unwrap();
    m.set_steer(st, Some(one([1.0, 0.0, 0.0], 1.0)));
    let _ = m.pull(1280).unwrap();
    assert_eq!(m.steam_busy(), SLOTS);
    assert_eq!(m.stats.steam_no_slot, 3 * 10, "3 voices x 10 blocks");
    let _ = m.pull(48_000 / 5 + 1280).unwrap();
    assert!(!m.playing(ids[0]));
    assert_eq!(m.steam_busy(), 0, "ended voices free their slots; a stereo voice with one point takes none");
    assert!(m.playing(centred) && m.playing(st));
    // The stereo voice with its two points (one per channel) takes two slots.
    let h = std::f32::consts::FRAC_1_SQRT_2;
    m.set_steer(st, Some(Steer { dir: [[-h, 0.0, -h], [h, 0.0, -h]], points: 2, gain: 1.0 }));
    let _ = m.pull(1280).unwrap();
    assert_eq!(m.steam_busy(), 2);
}

/// A mono voice with spread: two points at half level. Ahead with spread 90 broadband noise stays balanced
/// (a pure tone does not: the two HRTF paths interfere).
#[test]
#[ignore = "requires D2R_STEAM_PHONON pointing to the absolute path of Steam Audio 4.8.1 Windows x64 phonon.dll"]
fn steam_mono_spread_two_points() {
    let mut m = mixer(Output::Headphones);
    let id = m.start(Source::Clip(noise(2.0)), spec()).unwrap();
    let h = std::f32::consts::FRAC_1_SQRT_2;
    m.set_steer(id, Some(one([0.0, 0.0, -1.0], 1.0)));
    let _ = m.pull(4800).unwrap();
    let e1 = energy(&m.pull(9600).unwrap());
    m.set_steer(id, Some(Steer { dir: [[-h, 0.0, -h], [h, 0.0, -h]], points: 2, gain: 1.0 }));
    let _ = m.pull(4800).unwrap();
    assert_eq!(m.steam_busy(), 2);
    let e2 = energy(&m.pull(9600).unwrap());
    println!("steam mono spread 90 ahead: one point L/R {:.1}/{:.1}, two half points {:.1}/{:.1}", e1[0], e1[1], e2[0], e2[1]);
    assert!((e2[0] / e2[1] - 1.0).abs() < 0.25, "balanced");
}

/// Mix cost of a full set of Steam voices, for the report (not a pass condition beyond real time).
#[test]
#[ignore = "requires D2R_STEAM_PHONON pointing to the absolute path of Steam Audio 4.8.1 Windows x64 phonon.dll"]
fn steam_cost_of_full_slots() {
    let mut m = mixer(Output::Headphones);
    for k in 0..SLOTS {
        let id = m.start(Source::Clip(tone(2.0)), spec()).unwrap();
        let a = k as f32 / SLOTS as f32 * std::f32::consts::TAU;
        m.set_steer(id, Some(one([a.sin(), 0.0, -a.cos()], 0.2)));
    }
    let _ = m.pull(4800).unwrap();
    let t = std::time::Instant::now();
    let _ = m.pull(48_000).unwrap();
    let s = t.elapsed().as_secs_f64();
    println!("steam cost: {SLOTS} HRTF voices, 1 s of audio mixed in {:.1} ms ({:.1} % of one core)", s * 1e3, s * 100.0);
    assert!(s < 1.0, "real time");
}

/// Probe for the report: broadband noise at the Fire Bolt test geometry (game rel 4800 / 2400, Spread 90,
/// stereo), one point at +x, and the two points alone.
#[test]
#[ignore = "requires D2R_STEAM_PHONON pointing to the absolute path of Steam Audio 4.8.1 Windows x64 phonon.dll"]
fn steam_probe_side_noise() {
    let mut m = mixer(Output::Headphones);
    let id = m.start(Source::Clip(noise(2.0)), spec()).unwrap();
    let fb = steer_from_rel([4800.0, 2400.0, 0.0], 280.0, 1.0, 90, 1).unwrap();
    let cases = [
        ("noise one point +x", one([1.0, 0.0, 0.0], 1.0)),
        ("noise one point fire bolt direction", { let s = steer_from_rel([4800.0, 2400.0, 0.0], 280.0, 1.0, 0, 1).unwrap(); s }),
        ("noise two points fire bolt spread 90", fb),
        ("noise point 0 alone", one(fb.dir[0], 1.0)),
        ("noise point 1 alone", one(fb.dir[1], 1.0)),
    ];
    for (name, s) in cases {
        m.set_steer(id, Some(s));
        let _ = m.pull(4800).unwrap();
        let e = energy(&m.pull(9600).unwrap());
        println!("steam probe {name} {:?}: L/R {:.1}/{:.1} ({:.1} dB right)", s.dir, e[0], e[1], 10.0 * (e[1] / e[0]).log10());
    }
}

/// Probe 2: stereo noise (independent channels) at the viewer's Fire Bolt gain and geometry, into a bus.
#[test]
#[ignore = "requires D2R_STEAM_PHONON pointing to the absolute path of Steam Audio 4.8.1 Windows x64 phonon.dll"]
fn steam_probe_stereo_small_gain() {
    let mut m = mixer(Output::Headphones);
    let mut x = 777u32;
    let mut r = || {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        ((x >> 8) as f32 / 16777216.0 - 0.5) * 0.5
    };
    let frames: Vec<[f32; 2]> = (0..96_000).map(|_| [r(), r()]).collect();
    let clip = Arc::new(Clip { path: "st-noise".into(), rate: CAPTURE_RATE, source_channels: 2, frames: frames.into_boxed_slice() });
    let bus = m.bus(&[("leaf".to_string(), vec![]), ("master".to_string(), vec![])]);
    let id = m.start(Source::Clip(clip), VoiceSpec { gain: 0.1787, bus: Some(bus), ..spec() }).unwrap();
    let fb = steer_from_rel([4800.0, 2400.0, 0.0], 280.0, 0.0115894, 90, 2).unwrap();
    m.set_steer(id, Some(fb));
    let _ = m.pull(4800).unwrap();
    let e = energy(&m.pull(9600).unwrap());
    println!("steam probe2 stereo noise small gain into a bus: L/R {:.3e}/{:.3e} ({:.1} dB right), {} slots", e[0], e[1], 10.0 * (e[1] / e[0]).log10(), m.steam_busy());
}

/// axes (root 05:26, open difference 2: the default HRTF about 2 dB louder on the right for a source ahead):
/// our listener frame against phonon.h (`IPLCoordinateSpace3`: right = local +x, up = +y, ahead = local -z; the
/// binaural `direction` is a unit vector from the listener to the source in that frame; `Vector` passes x, y, z in
/// that order). Broadband noise at +x, -x, ahead, behind, up, down and +-30 degrees, both outputs.
/// - handedness: +x louder right, -x louder left (an x sign slip or swapped output channels would invert both);
/// - ahead / behind: the z sign (ahead keeps more of the high band than behind: the pinna shadow; first-difference
///   energy as the high-band measure);
/// - mirror pairs: a left-right symmetric renderer gives dB(+a) = -dB(-a); half their sum is a constant bias;
/// - the speaker panning output (analytic, no measured head) must give 0 dB on the median plane.
#[test]
#[ignore = "requires D2R_STEAM_PHONON pointing to the absolute path of Steam Audio 4.8.1 Windows x64 phonon.dll"]
fn axes_listener_frame_matches_phonon_h() {
    let hp = |out: &[f32]| {
        let mut e = [0.0f64; 2];
        for w in out.chunks(2).collect::<Vec<_>>().windows(2) {
            e[0] += ((w[1][0] - w[0][0]) as f64).powi(2);
            e[1] += ((w[1][1] - w[0][1]) as f64).powi(2);
        }
        e
    };
    let db = |e: [f64; 2]| 10.0 * (e[1] / e[0]).log10();
    let (s30, c30) = (0.5f32, 0.866_025_4f32);
    for output in [Output::Headphones, Output::Speakers] {
        let mut m = mixer(output);
        let id = m.start(Source::Clip(noise(2.0)), spec()).unwrap();
        let mut run = |dir: [f32; 3]| {
            assert!(m.set_steer(id, Some(one(dir, 1.0))));
            let _settle = m.pull(4800).unwrap();
            let o = m.pull(19200).unwrap();
            (energy(&o), hp(&o))
        };
        let cases: [(&str, [f32; 3]); 8] = [
            ("+x (right)", [1.0, 0.0, 0.0]),
            ("-x (left)", [-1.0, 0.0, 0.0]),
            ("-z (ahead)", [0.0, 0.0, -1.0]),
            ("+z (behind)", [0.0, 0.0, 1.0]),
            ("+y (up)", [0.0, 1.0, 0.0]),
            ("-y (down)", [0.0, -1.0, 0.0]),
            ("ahead 30 right", [s30, 0.0, -c30]),
            ("ahead 30 left", [-s30, 0.0, -c30]),
        ];
        let mut r = Vec::new();
        for (name, d) in cases {
            let (e, h) = run(d);
            println!(
                "axes {} {name} {d:?}: L/R {:.1}/{:.1} ({:+.2} dB right), high band L/R {:.2}/{:.2} ({:+.2} dB right), high/total {:.4}",
                output.name(),
                e[0],
                e[1],
                db(e),
                h[0],
                h[1],
                db(h),
                (h[0] + h[1]) / (e[0] + e[1])
            );
            r.push((e, h));
        }
        let bias_side = (db(r[0].0) + db(r[1].0)) / 2.0;
        let bias_30 = (db(r[6].0) + db(r[7].0)) / 2.0;
        let front_back = 10.0 * (((r[2].1[0] + r[2].1[1]) / (r[2].0[0] + r[2].0[1])) / ((r[3].1[0] + r[3].1[1]) / (r[3].0[0] + r[3].0[1]))).log10();
        println!(
            "axes {} mirror bias: sides {bias_side:+.2} dB, 30 degrees {bias_30:+.2} dB; median plane ahead {:+.2} behind {:+.2} up {:+.2} down {:+.2} dB right; high-band share ahead vs behind {front_back:+.2} dB",
            output.name(),
            db(r[2].0),
            db(r[3].0),
            db(r[4].0),
            db(r[5].0)
        );
        assert!(db(r[0].0) > 3.0 && db(r[1].0) < -3.0, "{output:?}: +x right, -x left (handedness)");
        assert!(db(r[6].0) > 0.0 && db(r[7].0) < 0.0, "{output:?}: 30 degrees right / left");
        if output == Output::Speakers {
            for k in 2..6 {
                assert!(db(r[k].0).abs() < 0.1, "{output:?}: panning is balanced on the median plane ({})", cases[k].0);
            }
        }
    }
}
