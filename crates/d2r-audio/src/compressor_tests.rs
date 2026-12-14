//! Scenes, signals and parameter sets of the channel-bus compressor, shared by the
//! reference-vector tools and the WAV renders (CPU; the installed game where noted). The tools are ignored by
//! default and run with `--ignored`.
//!
//! - `compressor_ref_generate` (env `D2R_COMP_REF_OUT=<dir>`): runs the compressor of THIS build on
//!   synthetic signals and on the per-bus inputs of a busy-fight render, for every compressor parameter
//!   set of soundchannels.json, and writes the inputs, the per-frame gains and an `index.json`.
//! - `compressor_ab` (env `D2R_COMP_REF_DIR=<dir>`): compares this build with stored reference vectors
//! - `compressor_wav` (env `D2R_COMP_WAV_OUT=<dir>`, `D2R_COMP_WAV_TAG=<tag>`): renders the busy-fight
//!   and Blood Moor scenes through the offline [`Capture`] path, compressors on and bypassed.
use super::*;
use std::collections::HashMap;
use std::path::Path;

pub(super) const RATE: u32 = CAPTURE_RATE;
type Rd<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>, String>;

pub(super) fn install(test: &str) -> impl Fn(&str) -> Result<Vec<u8>, String> {
    let c = d2r_assets::casc::CascSource::locate().unwrap_or_else(|e| panic!("{test}: no installed game ({})", e.0));
    let c = std::cell::RefCell::new(c);
    move |rel: &str| c.borrow_mut().read_raw(rel).map_err(|e| e.0)
}

/// Every distinct compressor parameter set of soundchannels.json (as [`CompressorParams::from_node`] reads
/// it), with the `channel#node` positions that use it.
pub(super) fn channel_param_sets(read: Rd) -> Vec<(String, CompressorParams)> {
    let v: serde_json::Value = serde_json::from_slice(&read(crate::tables::SOUNDCHANNELS_HD).unwrap()).unwrap();
    let mut out: Vec<(String, CompressorParams)> = Vec::new();
    for ch in v["channels"].as_array().unwrap() {
        let id = ch["id"].as_str().unwrap_or("?");
        for (k, n) in ch["nodes"].as_array().into_iter().flatten().enumerate() {
            if n["type"].as_str() != Some("compressor") {
                continue;
            }
            let p = &n["parameters"];
            let (cp, _) = CompressorParams::from_node(|name| p[name].as_f64());
            match out.iter_mut().find(|(_, q)| *q == cp) {
                Some(e) => e.0.push_str(&format!(",{id}#{k}")),
                None => out.push((format!("{id}#{k}"), cp)),
            }
        }
    }
    out
}

/// The old unit-test control signal (triangles, amplitude 0.05 / 1.4 / 0.2 over frames 0..1500..2800..4000).
pub(super) fn control_signal() -> Vec<[f32; 2]> {
    (0..4000u32)
        .map(|i| {
            let amp = if i < 1500 { 0.05f32 } else if i < 2800 { 1.4 } else { 0.2 };
            let v1 = (i % 200) as f32 * (2.0f32 / 200.0) - 1.0;
            let v2 = ((i + 50) % 131) as f32 * (2.0f32 / 131.0) - 1.0;
            [amp * v1, v2 * amp * 0.8]
        })
        .collect()
}

/// Synthetic inputs at [`RATE`]: level steps of a 1 kHz sine (right channel at 0.8 of the left), tone
/// bursts of 5/20/100/400 ms, white noise (stereo independent, uniform), a noise level ramp, the old control
/// signal and silence.
pub(super) fn synthetic() -> Vec<(&'static str, Vec<[f32; 2]>)> {
    let r = RATE as usize;
    let lin = |d: f32| 10f32.powf(d / 20.0);
    let sine = |i: usize| (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / RATE as f32).sin();
    let tone = |i: usize, db: f32| {
        let v = lin(db) * sine(i);
        [v, 0.8 * v]
    };
    let step = |to: f32| -> Vec<[f32; 2]> { (0..3 * r).map(|i| tone(i, if (r / 2..3 * r / 2).contains(&i) { to } else { -40.0 })).collect() };
    let bursts = |db: f32| -> Vec<[f32; 2]> {
        let on = [(0.2, 0.005), (0.6, 0.020), (1.0, 0.100), (1.6, 0.400)];
        (0..3 * r)
            .map(|i| {
                let t = i as f64 / RATE as f64;
                tone(i, if on.iter().any(|&(a, d)| t >= a && t < a + d) { db } else { -60.0 })
            })
            .collect()
    };
    let mut x = 0x1234_5678u32;
    let mut uni = move || {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (x >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
    };
    // Uniform noise in [-a, a] has RMS a / sqrt(3).
    let mut noise = |n: usize, db_at: &dyn Fn(usize) -> f32| -> Vec<[f32; 2]> {
        (0..n)
            .map(|i| {
                let a = lin(db_at(i)) * 3f32.sqrt();
                [a * uni(), a * uni()]
            })
            .collect()
    };
    let noise_m20 = noise(2 * r, &|_| -20.0);
    let noise_m6 = noise(2 * r, &|_| -6.0);
    let noise_ramp = noise(3 * r, &|i| -40.0 + 46.0 * i as f32 / (3 * r) as f32);
    vec![
        ("step_m40_m12", step(-12.0)),
        ("step_m40_0", step(0.0)),
        ("step_m40_p6", step(6.0)),
        ("bursts_0", bursts(0.0)),
        ("bursts_m12", bursts(-12.0)),
        ("noise_m20", noise_m20),
        ("noise_m6", noise_m6),
        ("noise_ramp_m40_p6", noise_ramp),
        ("control_4000", control_signal()),
        ("silence", vec![[0.0; 2]; r / 2]),
    ]
}

/// One scripted scene: (start s, sound name, stop s).
pub(super) struct Scene {
    pub name: &'static str,
    pub secs: f64,
    pub events: Vec<(f64, String, Option<f64>)>,
}

/// Busy fight (20 s, AUTHORED script): Blood Moor bed and the wilderness music from 0 s; from 1.5 s to 18.5 s
/// an event every 70..180 ms (xorshift script): Fire Bolt volleys (cast, travel, impact), melee swings with
/// impacts and gore, monster attacks, hits and deaths, and sorceress get-hit shouts. Every voice is centred.
pub(super) fn fight_scene() -> Scene {
    let mut ev: Vec<(f64, String, Option<f64>)> = vec![(0.0, "scene_wilderness_day".into(), None), (0.0, "music_wilderness".into(), None)];
    let mut x = 0x2545_f491u32;
    let mut next = move |n: u32| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x % n
    };
    let mut t = 1.5;
    while t < 18.5 {
        match next(10) {
            0 | 1 => {
                ev.push((t, "sorceress_cast_fire".into(), None));
                ev.push((t, format!("sorceress_firebolt_{}", 1 + next(3)), Some(t + 0.5)));
                ev.push((t + 0.5, format!("sorceress_firebolt_impact_{}", 1 + next(3)), None));
            }
            2 | 3 => {
                ev.push((t, format!("weapon_1hs_large_{}", 1 + next(6)), None));
                let imp = if next(2) == 0 { format!("impact_blade_swing_{}", 1 + next(5)) } else { format!("impact_blunt_{}", 1 + next(6)) };
                ev.push((t + 0.12, imp, None));
                if next(2) == 0 {
                    ev.push((t + 0.12, format!("player_impact_gore_blood_hd{}", 1 + next(12)), None));
                }
            }
            4 | 5 => {
                let s = match next(5) {
                    0 => format!("zombie_hit_{}", 1 + next(6)),
                    1 => format!("fallen_hit_{}", 1 + next(5)),
                    2 => format!("skeleton_hit_{}", 1 + next(7)),
                    3 => format!("fallen_attack_{}", 1 + next(5)),
                    _ => format!("zombie_attack_{}", 1 + next(6)),
                };
                ev.push((t, s, None));
            }
            6 | 7 => {
                let s = match next(3) {
                    0 => format!("zombie_death_{}", 1 + next(4)),
                    1 => format!("fallen_death_{}", 1 + next(7)),
                    _ => format!("skeleton_death_{}", 1 + next(5)),
                };
                ev.push((t, s, None));
            }
            8 => ev.push((t, format!("sorceress_gethit_hd_{}", 1 + next(11)), None)),
            _ => {
                ev.push((t, format!("impact_blunt_{}", 1 + next(6)), None));
                ev.push((t + 0.03, format!("fallen_hit_{}", 1 + next(5)), None));
            }
        }
        t += (70 + next(111)) as f64 / 1000.0;
    }
    ev.sort_by(|a, b| a.0.total_cmp(&b.0));
    Scene { name: "busyfight", secs: 20.0, events: ev }
}

/// The `channel_compressor_levels` scene (10 s): Blood Moor bed, a Fire Bolt cast at 4 s (travel stopped at
/// 5 s) and a bird event at 7 s.
pub(super) fn bloodmoor_scene() -> Scene {
    Scene {
        name: "bloodmoor",
        secs: 10.0,
        events: vec![
            (0.0, "scene_wilderness_day".into(), None),
            (4.0, "sorceress_cast_fire".into(), None),
            (4.0, "sorceress_firebolt_1".into(), Some(5.0)),
            (7.0, "event_wild_day_1".into(), None),
        ],
    }
}

pub(super) struct Rendered {
    pub mix: Vec<[f32; 2]>,
    /// Per bus: (channel id, compressor parameters in node order, input before the compressors).
    pub buses: Vec<(String, Vec<CompressorParams>, Vec<[f32; 2]>)>,
    pub started: usize,
    pub refused: usize,
    pub skipped: Vec<String>,
}

/// Render a scene through the soundchannels.json buses (selector seed of the viewer), in 480-frame blocks.
pub(super) fn render(read: Rd, bank: &crate::tables::Bank, scene: &Scene, bypass: bool, capture_buses: bool, wav: Option<&Path>) -> Rendered {
    let mut m = Mixer::new(RATE, [8, 64]);
    m.bypass_compressors = bypass;
    if capture_buses {
        m.bus_capture = Some((0, Vec::new()));
    }
    let tap = wav.map(|_| m.tap(64));
    let mut cap = wav.map(|p| Capture::create(p, RATE).unwrap());
    let mut sel = crate::tables::Selector::new(1141, 0);
    let mut clips: HashMap<String, Arc<Clip>> = HashMap::new();
    let total = (scene.secs * RATE as f64) as usize;
    let at = |s: f64| (s * RATE as f64) as usize;
    let (mut started, mut refused, mut skipped) = (0, 0, Vec::new());
    let mut stops: Vec<(usize, u64)> = Vec::new();
    let mut mix: Vec<[f32; 2]> = Vec::with_capacity(total);
    let mut k = 0;
    while mix.len() < total {
        let now = mix.len();
        while k < scene.events.len() && at(scene.events[k].0) <= now {
            let (_, name, stop) = &scene.events[k];
            k += 1;
            let r = (|| -> Result<Option<u64>, String> {
                let c = sel.select(bank, name)?;
                let row = &bank.rows[c.row];
                let (g, _) = bank.channel_gain(&row.channel)?;
                let path: Vec<(String, Vec<CompressorParams>)> = bank
                    .channel_path(&row.channel)?
                    .into_iter()
                    .map(|(id, nodes)| (id, nodes.iter().filter(|n| n.kind == "compressor").map(|n| CompressorParams::from_node(|k| n.param(k)).0).collect()))
                    .collect();
                let bus = m.bus(&path);
                let cands = row.paths();
                let src = if row.stream {
                    let p = cands.iter().find(|p| read(p).is_ok()).ok_or(format!("{name}: no file"))?;
                    Source::Stream(Box::new(Stream::open(p, read(p)?, row.looped)?))
                } else {
                    let clip = match cands.iter().find_map(|p| clips.get(p).cloned()) {
                        Some(c) => c,
                        None => {
                            let p = cands.iter().find(|p| read(p).is_ok()).ok_or(format!("{name}: no file"))?;
                            let c = Clip::decode(p, read(p)?)?;
                            clips.insert(p.clone(), c.clone());
                            c
                        }
                    };
                    Source::Clip(clip)
                };
                let len = if let Source::Clip(c) = &src { c.frames.len() as u64 } else { u64::MAX };
                let spec = VoiceSpec {
                    gain: (g * c.volume as f64 / 255.0) as f32,
                    pitch_percent: c.pitch_percent,
                    fade_in_ticks: row.fade_in,
                    fade_out_ticks: row.fade_out,
                    looped: row.looped,
                    loop_start: if row.block1 > 0 && (row.block1 as u64) < len { row.block1 as u64 } else { 0 },
                    is_2d: row.is_2d,
                    bus: Some(bus),
                };
                Ok(m.start(src, spec))
            })();
            match r {
                Ok(Some(id)) => {
                    started += 1;
                    if let Some(s) = stop {
                        stops.push((at(*s), id));
                    }
                }
                Ok(None) => refused += 1,
                Err(e) => skipped.push(e),
            }
        }
        stops.retain(|&(t, id)| {
            if t <= now {
                m.stop(id);
                false
            } else {
                true
            }
        });
        let n = 480.min(total - now);
        let out = m.pull(n).unwrap();
        mix.extend(out.chunks_exact(2).map(|f| [f[0], f[1]]));
        if let (Some(tap), Some(c)) = (&tap, &mut cap) {
            for b in tap.try_iter() {
                c.write(&b).unwrap();
            }
        }
    }
    let mut buses = Vec::new();
    if let Some((n, cap)) = m.bus_capture.take() {
        for (i, b) in m.buses.iter().enumerate() {
            let mut input = cap.get(i).cloned().unwrap_or_default();
            input.resize(n, [0.0; 2]);
            buses.push((b.id.clone(), b.comps.iter().map(|c| c.params).collect(), input));
        }
    }
    if let Some(c) = &cap {
        assert_eq!((c.frames, c.gap_frames), (total as u64, 0), "capture complete");
    }
    Rendered { mix, buses, started, refused, skipped }
}

pub(super) fn peak_rms(x: &[[f32; 2]]) -> (f32, f64) {
    let peak = x.iter().map(|f| f[0].abs().max(f[1].abs())).fold(0.0, f32::max);
    let rms = (x.iter().map(|f| (f[0] as f64).powi(2) + (f[1] as f64).powi(2)).sum::<f64>() / (2 * x.len().max(1)) as f64).sqrt();
    (peak, rms)
}
pub(super) fn db(v: f64) -> f64 {
    20.0 * v.max(1e-12).log10()
}
pub(super) fn fnv64(frames: &[[f32; 2]]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in frames.iter().flat_map(|f| [f[0].to_le_bytes(), f[1].to_le_bytes()]).flatten() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}
pub(super) fn write_f32(path: &Path, data: impl IntoIterator<Item = f32>) {
    let bytes: Vec<u8> = data.into_iter().flat_map(f32::to_le_bytes).collect();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}
pub(super) fn read_f32(path: &Path) -> Vec<f32> {
    std::fs::read(path).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()
}
pub(super) fn stereo(v: Vec<f32>) -> Vec<[f32; 2]> {
    v.chunks_exact(2).map(|f| [f[0], f[1]]).collect()
}
pub(super) fn safe(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '.' }).collect()
}

/// Per-frame gain of a compressor unit of THIS build on `input` (one frame at a time, reading the unit's
/// state), plus the output of one whole-buffer run; asserts output == input x gain bit for bit.
pub(super) fn gain_trace(p: CompressorParams, input: &[[f32; 2]]) -> (Vec<f32>, Vec<[f32; 2]>) {
    let mut c = Compressor::new(p, RATE);
    let mut g = Vec::with_capacity(input.len());
    for f in input {
        let mut one = [*f];
        c.process(&mut one);
        g.push(unit_gain(&c));
    }
    let mut out = input.to_vec();
    let mut whole = Compressor::new(p, RATE);
    for chunk in out.chunks_mut(480) {
        whole.process(chunk);
    }
    for (i, (o, (x, gi))) in out.iter().zip(input.iter().zip(&g)).enumerate() {
        assert!(o[0].to_bits() == (x[0] * gi).to_bits() && o[1].to_bits() == (x[1] * gi).to_bits(), "frame {i}: output != input x gain");
    }
    (g, out)
}

/// The gain the unit applied to the frame it processed last.
fn unit_gain(c: &Compressor) -> f32 {
    c.gain()
}
/// Label of the compressor of this build in generated vectors.
const ALGORITHM: &str = "new: compressor feed-forward log-domain compressor (Giannoulis, Massberg, Reiss 2012)";

#[test]
#[ignore = "tool: writes compressor reference vectors to D2R_COMP_REF_OUT"]
fn compressor_ref_generate() {
    let out = std::env::var("D2R_COMP_REF_OUT").expect("D2R_COMP_REF_OUT");
    let read = install("compressor_ref_generate");
    let out = Path::new(&out);
    let bank = crate::tables::Bank::load(&read).unwrap();
    let sets = channel_param_sets(&read);
    let mut entries = Vec::new();
    let params_json = |p: &CompressorParams| serde_json::json!({"threshold_db": p.threshold_db, "attack_ms": p.attack_ms, "release_ms": p.release_ms, "makeup_db": p.makeup_db});
    let mut signals = Vec::new();
    for (name, sig) in synthetic() {
        write_f32(&out.join(format!("sig/{name}.f32")), sig.iter().flatten().copied());
        signals.push(serde_json::json!({"name": name, "frames": sig.len(), "file": format!("sig/{name}.f32")}));
        for (si, (users, p)) in sets.iter().enumerate() {
            let (g, o) = gain_trace(*p, &sig);
            let file = format!("gain/s{si:02}_{name}.f32");
            write_f32(&out.join(&file), g.iter().copied());
            let (pk, rms) = peak_rms(&o);
            let max_gr = g.iter().map(|&x| db(x as f64) - p.makeup_db as f64).fold(0.0, f64::min);
            entries.push(serde_json::json!({"kind": "synthetic", "signal": name, "set": si, "users": users, "params": params_json(p), "input": format!("sig/{name}.f32"), "gain": file, "frames": sig.len(), "out_peak": pk, "out_rms": rms, "out_fnv64": format!("{:016x}", fnv64(&o)), "max_gr_db": max_gr}));
        }
    }
    // Busy fight: every bus input before its compressors; each node's input is the previous node's old output.
    let scene = fight_scene();
    let r = render(&read, &bank, &scene, false, true, None);
    eprintln!("compressor_ref fight: {} events started, {} refused, skipped {:?}", r.started, r.refused, r.skipped);
    let (pk, rms) = peak_rms(&r.mix);
    eprintln!("compressor_ref fight mix: peak {pk:.4} ({:.1} dBFS) rms {:.1} dBFS fnv {:016x}", db(pk as f64), db(rms), fnv64(&r.mix));
    for (id, comps, input) in &r.buses {
        let mut x = input.clone();
        for (j, p) in comps.iter().enumerate() {
            let stem = format!("fight/{}_n{j}", safe(id));
            write_f32(&out.join(format!("{stem}.in.f32")), x.iter().flatten().copied());
            let (g, o) = gain_trace(*p, &x);
            write_f32(&out.join(format!("{stem}.gain.f32")), g.iter().copied());
            write_f32(&out.join(format!("{stem}.out.f32")), o.iter().flatten().copied());
            let (ipk, irms) = peak_rms(&x);
            let (pk, rms) = peak_rms(&o);
            let max_gr = g.iter().map(|&v| db(v as f64) - p.makeup_db as f64).fold(0.0, f64::min);
            eprintln!("compressor_ref fight bus {id} node {j} {p:?}: in peak {:.1} rms {:.1} dBFS -> out peak {:.1} rms {:.1} dBFS, max GR {max_gr:.2} dB", db(ipk as f64), db(irms), db(pk as f64), db(rms));
            let si = sets.iter().position(|(_, q)| q == p);
            entries.push(serde_json::json!({"kind": "fight", "signal": format!("{id}#{j}"), "bus": id, "node": j, "set": si, "params": params_json(p), "input": format!("{stem}.in.f32"), "gain": format!("{stem}.gain.f32"), "output": format!("{stem}.out.f32"), "frames": x.len(), "in_peak": ipk, "in_rms": irms, "out_peak": pk, "out_rms": rms, "out_fnv64": format!("{:016x}", fnv64(&o)), "max_gr_db": max_gr}));
            x = o;
        }
    }
    let index = serde_json::json!({
        "what": "compressor reference vectors: per-frame gains of the channel-bus compressor of this build",
        "algorithm": ALGORITHM,
        "rate": RATE,
        "format": "f32 little endian; inputs and outputs interleaved stereo [L, R]; gain mono, one per frame: out = in x gain bit for bit; gain reduction dB = 20 log10(gain) - makeup_db",
        "sets": sets.iter().map(|(u, p)| serde_json::json!({"users": u, "params": params_json(p)})).collect::<Vec<_>>(),
        "signals": signals,
        "fight": {"scene": scene.name, "secs": scene.secs, "events": scene.events.len(), "started": r.started, "refused": r.refused, "skipped": r.skipped, "mix_fnv64": format!("{:016x}", fnv64(&r.mix))},
        "entries": entries,
    });
    std::fs::write(out.join("index.json"), serde_json::to_vec_pretty(&index).unwrap()).unwrap();
    eprintln!("compressor_ref: {} entries, {} parameter sets -> {}", index["entries"].as_array().unwrap().len(), sets.len(), out.display());
}

#[test]
#[ignore = "tool: renders the compressor scenes to WAV files in D2R_COMP_WAV_OUT"]
fn compressor_wav() {
    let dir = std::env::var("D2R_COMP_WAV_OUT").expect("D2R_COMP_WAV_OUT");
    let tag = std::env::var("D2R_COMP_WAV_TAG").unwrap_or_else(|_| "run".into());
    let read = install("compressor_wav");
    let bank = crate::tables::Bank::load(&read).unwrap();
    for scene in [fight_scene(), bloodmoor_scene()] {
        for bypass in [false, true] {
            let path = Path::new(&dir).join(format!("{}-{}.wav", scene.name, if bypass { "bypass".to_string() } else { tag.clone() }));
            let r = render(&read, &bank, &scene, bypass, false, Some(&path));
            let (pk, rms) = peak_rms(&r.mix);
            eprintln!(
                "compressor_wav {} {}: peak {:.2} dBFS rms {:.2} dBFS clipped {} fnv {:016x} started {} refused {} skipped {} -> {}",
                scene.name,
                if bypass { "bypass" } else { tag.as_str() },
                db(pk as f64),
                db(rms),
                r.mix.iter().flatten().filter(|s| s.abs() > 1.0).count(),
                fnv64(&r.mix),
                r.started,
                r.refused,
                r.skipped.len(),
                path.display()
            );
        }
    }
}

// ------------------------------------------------------------------------------------------- unit tests

fn dc(level: f32, n: usize) -> Vec<[f32; 2]> {
    vec![[level, level]; n]
}
fn lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

#[test]
fn compressor_static_curve() {
    let gc = compressor_gain_computer_db;
    // Limiter (the node's ratio, hard knee): below the threshold the level passes, above it is held at it.
    for t in [-60.0f32, -20.0, -6.0, 0.0] {
        for x in [-90.0f32, -40.0, -20.5, -6.0, 0.0, 6.0, 20.0] {
            let want = if x <= t { x } else { t };
            assert!((gc(x, t, COMPRESSOR_RATIO, COMPRESSOR_KNEE_DB) - want).abs() < 1e-4, "t {t} x {x}");
        }
    }
    // Finite ratio, hard knee: t + (x - t) / r above.
    assert!((gc(-10.0, -20.0, 4.0, 0.0) - -17.5).abs() < 1e-5);
    assert!((gc(-30.0, -20.0, 4.0, 0.0) - -30.0).abs() < 1e-6);
    // Soft knee (W = 6 dB, R = 4): quadratic between t - 3 and t + 3, continuous at both ends.
    assert!((gc(-23.0, -20.0, 4.0, 6.0) - -23.0).abs() < 1e-5);
    assert!((gc(-20.0, -20.0, 4.0, 6.0) - (-20.0 - 0.75 * 9.0 / 12.0)).abs() < 1e-5);
    assert!((gc(-17.0, -20.0, 4.0, 6.0) - (-20.0 + 3.0 / 4.0)).abs() < 1e-5);
    for (edge, r) in [(-23.0f32, 4.0f32), (-17.0, 4.0), (-23.0, f32::INFINITY), (-17.0, f32::INFINITY)] {
        let (a, b) = (gc(edge - 1e-3, -20.0, r, 6.0), gc(edge + 1e-3, -20.0, r, 6.0));
        assert!((a - b).abs() < 3e-3, "continuity at {edge} r {r}: {a} {b}");
    }
    // Steady state of the unit on DC above the threshold: output = threshold + make-up.
    for (t, m, x) in [(-20.0f32, 0.0f32, -6.0f32), (-6.0, 3.0, 0.0), (0.0, 21.0, 6.0), (-12.0, 7.5, -11.0)] {
        let p = CompressorParams { threshold_db: t, attack_ms: 10.0, release_ms: 20.0, makeup_db: m };
        let mut c = Compressor::new(p, RATE);
        let mut buf = dc(lin(x), RATE as usize);
        c.process(&mut buf);
        let out_db = 20.0 * buf.last().unwrap()[0].log10();
        assert!((out_db - (t + m)).abs() < 0.01, "t {t} m {m} x {x}: {out_db}");
        assert!((c.state().0 - (x - t)).abs() < 0.01 && (c.state().1 - x).abs() < 1e-3, "{:?}", c.state());
    }
}

#[test]
fn compressor_attack_release_time_constants() {
    // A 10 dB step over the threshold: the gain reduction reaches 1 - 1/e of 10 dB after the attack time and
    // falls to 1/e of it after the release time, for every node attack/release range end and in between.
    for rate in [44_100u32, 48_000] {
        for (attack, release) in [(10.0f32, 20.0f32), (50.0, 300.0), (200.0, 1000.0), (150.0, 20.0)] {
            let p = CompressorParams { threshold_db: -20.0, attack_ms: attack, release_ms: release, makeup_db: 0.0 };
            let mut c = Compressor::new(p, rate);
            let na = (attack / 1000.0 * rate as f32).round() as usize;
            c.process(&mut dc(lin(-10.0), na));
            let ga = c.state().0;
            let want_a = 10.0 * (1.0 - (-(na as f64) / (attack as f64 / 1000.0 * rate as f64)).exp()) as f32;
            assert!((ga - want_a).abs() < 0.01 && (ga - 6.3212).abs() < 0.02, "{rate} attack {attack}: {ga} (want {want_a})");
            // Settle at 10 dB, then silence.
            c.process(&mut dc(lin(-10.0), na * 30));
            assert!((c.state().0 - 10.0).abs() < 0.01, "{}", c.state().0);
            let nr = (release / 1000.0 * rate as f32).round() as usize;
            c.process(&mut dc(0.0, nr));
            let gr = c.state().0;
            assert!((gr - 3.6788).abs() < 0.02, "{rate} release {release}: {gr}");
        }
    }
}

#[test]
fn compressor_makeup_gain_below_threshold() {
    for m in [0.0f32, 2.0, 3.0, 7.5, 21.0, 30.0] {
        let p = CompressorParams { threshold_db: -6.0, attack_ms: 50.0, release_ms: 50.0, makeup_db: m };
        let mut c = Compressor::new(p, RATE);
        let input: Vec<[f32; 2]> = (0..4800).map(|i| [0.25 * ((i % 97) as f32 / 48.5 - 1.0), -0.1]).collect();
        let mut out = input.clone();
        c.process(&mut out);
        let g = lin(m);
        for (o, x) in out.iter().zip(&input) {
            assert!((o[0] - x[0] * g).abs() <= 1e-6 * g && (o[1] - x[1] * g).abs() <= 1e-6 * g, "makeup {m}");
        }
        assert_eq!(c.state().0, 0.0);
    }
}

#[test]
fn compressor_bypass_passes_the_bus_unchanged() {
    let p = CompressorParams { threshold_db: -20.0, attack_ms: 10.0, release_ms: 20.0, makeup_db: 6.0 };
    let one = Arc::new(Clip { path: "loud".into(), rate: 1000, source_channels: 2, frames: vec![[0.5, -0.5]; 400].into_boxed_slice() });
    let mut outs = Vec::new();
    for bypass in [true, false] {
        let mut m = Mixer::new(1000, [4, 4]);
        m.bypass_compressors = bypass;
        let b = m.bus(&[("root".into(), vec![p])]);
        m.start(Source::Clip(one.clone()), VoiceSpec { gain: 1.0, pitch_percent: 100, fade_in_ticks: 0, fade_out_ticks: 0, looped: false, loop_start: 0, is_2d: true, bus: Some(b) }).unwrap();
        let mut out = vec![0.0f32; 600];
        m.render(&mut out, 2);
        outs.push(out);
    }
    assert!(outs[0].chunks(2).skip(10).take(280).all(|f| (f[0] - 0.5).abs() < 1e-6 && (f[1] + 0.5).abs() < 1e-6), "bypassed: unchanged {:?}", &outs[0][..8]);
    assert!(outs[1].chunks(2).last().unwrap()[0] < 0.5 * 0.9, "on: limited toward -20 dB + 6 dB");
}

#[test]
fn compressor_silence_nan_inf_and_denormals() {
    let p = CompressorParams { threshold_db: -19.0, attack_ms: 10.0, release_ms: 20.0, makeup_db: 3.0 };
    let normal_or_zero = |v: f32| v == 0.0 || v.is_normal();
    // Silence: stays silent, no reduction.
    let mut c = Compressor::new(p, RATE);
    let mut buf = dc(0.0, 48_000);
    c.process(&mut buf);
    assert!(buf.iter().flatten().all(|&s| s == 0.0) && c.state().0 == 0.0 && (c.gain() / lin(3.0) - 1.0).abs() < 1e-6);
    // Loud, then silence: the release tail ends at exactly zero, never subnormal on the way.
    let mut c = Compressor::new(p, RATE);
    c.process(&mut dc(4.0, 4800));
    let mut zero_at = None;
    for i in 0..48_000 {
        c.process(&mut [[0.0, 0.0]]);
        let (gr, _) = c.state();
        assert!(normal_or_zero(gr) && gr >= 0.0 && c.gain().is_normal(), "frame {i}: gr {gr}");
        if gr == 0.0 && zero_at.is_none() {
            zero_at = Some(i);
        }
    }
    assert!(zero_at.is_some_and(|i| i < 24_000), "release tail ends: {zero_at:?}");
    // Subnormal, NaN and infinite input: the state stays finite and normal; finite frames come out finite.
    let mut c = Compressor::new(p, RATE);
    let mut buf = vec![[f32::MIN_POSITIVE / 4.0, -f32::MIN_POSITIVE / 8.0], [f32::NAN, 0.5], [f32::NAN, f32::NAN], [f32::INFINITY, 0.0], [f32::NEG_INFINITY, f32::MAX], [1e30, -1e30], [0.3, 0.3], [0.0, 0.0]];
    c.process(&mut buf);
    let (gr, peak) = c.state();
    assert!(gr.is_finite() && peak.is_finite() && c.gain().is_finite(), "{gr} {peak}");
    assert!(buf[6][0].is_finite() && buf[7] == [0.0, 0.0] && buf[1][1].is_finite());
    let mut more = dc(0.2, 4800);
    c.process(&mut more);
    assert!(more.iter().flatten().all(|s| s.is_finite()));
    // Noise and impulses at every node parameter set range end: gains always normal and finite.
    for p in [
        CompressorParams { threshold_db: -60.0, attack_ms: 10.0, release_ms: 20.0, makeup_db: 30.0 },
        CompressorParams { threshold_db: 0.0, attack_ms: 200.0, release_ms: 1000.0, makeup_db: 0.0 },
    ] {
        let mut c = Compressor::new(p, RATE);
        for (name, sig) in synthetic() {
            for f in &sig {
                c.process(&mut [*f]);
                assert!(c.gain().is_normal() && normal_or_zero(c.state().0), "{name} {p:?}");
            }
        }
    }
}

#[test]
fn compressor_linked_stereo_and_block_size_independent() {
    let p = CompressorParams { threshold_db: -12.0, attack_ms: 10.0, release_ms: 50.0, makeup_db: 0.0 };
    // One loud channel reduces both by the same gain.
    let mut c = Compressor::new(p, RATE);
    let mut buf = vec![[0.9f32, 0.01]; 9600];
    c.process(&mut buf);
    let last = buf.last().unwrap();
    assert!((last[0] / 0.9 - last[1] / 0.01).abs() < 1e-5 && last[1] < 0.01 * 0.5);
    // Block size does not change the output (the state carries over).
    let input = synthetic().into_iter().find(|(n, _)| *n == "noise_ramp_m40_p6").unwrap().1;
    let mut whole = input.clone();
    Compressor::new(p, RATE).process(&mut whole);
    let mut pieces = input.clone();
    let mut c = Compressor::new(p, RATE);
    let mut at = 0;
    for (k, n) in [1usize, 7, 480, 1234, 128].iter().cycle().enumerate() {
        if at >= pieces.len() || k > 1_000_000 {
            break;
        }
        let end = (at + n).min(pieces.len());
        c.process(&mut pieces[at..end]);
        at = end;
    }
    assert!(whole.iter().zip(&pieces).all(|(a, b)| a[0].to_bits() == b[0].to_bits() && a[1].to_bits() == b[1].to_bits()));
}

// ------------------------------------------------------------------------------ A/B against stored vectors

/// A/B of this build against reference vectors written by `compressor_ref_generate` of another build
/// (`D2R_COMP_REF_DIR`, required). Per entry: the
/// max and RMS difference of the gain reduction (dB, over all frames and over the frames where either side
/// reduces by more than 0.1 dB), and output peak and RMS differences (dB). Writes `ab.tsv` next to the
/// vectors, or to `D2R_COMP_AB_OUT` when set.
#[test]
#[ignore = "tool: compares this build with reference vectors outside git (D2R_COMP_REF_DIR)"]
fn compressor_ab() {
    let dir = std::env::var("D2R_COMP_REF_DIR").expect("D2R_COMP_REF_DIR");
    let dir = Path::new(&dir);
    let index: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("index.json")).unwrap()).unwrap();
    assert_eq!(index["rate"].as_u64(), Some(RATE as u64), "vectors at the capture rate");
    eprintln!("compressor_ab: reference {} vs {}", index["algorithm"], ALGORITHM);
    let mut rows = vec!["kind\tsignal\tset\tthreshold_db\tattack_ms\trelease_ms\tmakeup_db\tframes\tgr_max_abs_diff_db\tgr_rms_diff_db\tgr_rms_diff_active_db\tactive_frames\told_max_gr_db\tnew_max_gr_db\tout_peak_old_dbfs\tout_peak_new_dbfs\tout_peak_diff_db\tout_rms_old_dbfs\tout_rms_new_dbfs\tout_rms_diff_db".to_string()];
    let mut inputs: HashMap<String, Vec<[f32; 2]>> = HashMap::new();
    let mut worst = (0.0f64, String::new());
    for e in index["entries"].as_array().unwrap() {
        let f = |k: &str| e["params"][k].as_f64().unwrap() as f32;
        let p = CompressorParams { threshold_db: f("threshold_db"), attack_ms: f("attack_ms"), release_ms: f("release_ms"), makeup_db: f("makeup_db") };
        let in_file = e["input"].as_str().unwrap().to_string();
        let input = inputs.entry(in_file.clone()).or_insert_with(|| stereo(read_f32(&dir.join(&in_file)))).clone();
        let g_old = read_f32(&dir.join(e["gain"].as_str().unwrap()));
        assert_eq!(g_old.len(), input.len(), "{in_file}");
        let (g_new, out_new) = gain_trace(p, &input);
        let out_old: Vec<[f32; 2]> = input.iter().zip(&g_old).map(|(x, g)| [x[0] * g, x[1] * g]).collect();
        if let Some(h) = e["out_fnv64"].as_str() {
            assert_eq!(format!("{:016x}", fnv64(&out_old)), h, "reference output rebuilt bit for bit: {}", e["signal"]);
        }
        let m = p.makeup_db as f64;
        let gr = |g: f32| db(g as f64) - m;
        let (mut max_abs, mut sum2, mut sum2a, mut na, mut old_max, mut new_max) = (0.0f64, 0.0f64, 0.0f64, 0usize, 0.0f64, 0.0f64);
        for (&a, &b) in g_old.iter().zip(&g_new) {
            let (ga, gb) = (gr(a), gr(b));
            assert!(gb.is_finite(), "new gain finite");
            let d = gb - ga;
            max_abs = max_abs.max(d.abs());
            sum2 += d * d;
            if ga < -0.1 || gb < -0.1 {
                sum2a += d * d;
                na += 1;
            }
            old_max = old_max.min(ga);
            new_max = new_max.min(gb);
        }
        let n = input.len().max(1) as f64;
        let (po, ro) = peak_rms(&out_old);
        let (pn, rn) = peak_rms(&out_new);
        let label = format!("{} {} set {}", e["kind"].as_str().unwrap(), e["signal"].as_str().unwrap(), e["set"]);
        if max_abs > worst.0 {
            worst = (max_abs, label.clone());
        }
        let rms_a = if na > 0 { (sum2a / na as f64).sqrt() } else { 0.0 };
        rows.push(format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.3}\t{:.3}\t{:.3}\t{}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.3}\t{:.2}\t{:.2}\t{:.3}",
            e["kind"].as_str().unwrap(),
            e["signal"].as_str().unwrap(),
            e["set"],
            p.threshold_db,
            p.attack_ms,
            p.release_ms,
            p.makeup_db,
            input.len(),
            max_abs,
            (sum2 / n).sqrt(),
            rms_a,
            na,
            old_max,
            new_max,
            db(po as f64),
            db(pn as f64),
            db(pn as f64) - db(po as f64),
            db(ro),
            db(rn),
            db(rn) - db(ro)
        ));
    }
    let out = std::env::var("D2R_COMP_AB_OUT").map(std::path::PathBuf::from).unwrap_or_else(|_| dir.join("ab.tsv"));
    std::fs::write(&out, rows.join("\n") + "\n").unwrap();
    for r in &rows {
        eprintln!("compressor_ab {r}");
    }
    eprintln!("compressor_ab: {} entries, worst max |dGR| {:.3} dB at {}; table {}", rows.len() - 1, worst.0, worst.1, out.display());
}
