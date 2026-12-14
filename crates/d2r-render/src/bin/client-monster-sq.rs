//! The monster sequence mode (SQ) drawn by the server's used
//! skill, headless 1920x1080, one launch.
//!
//! Opens `WorldScene` as d2r-client does (Rogue Encampment, a Paladin hero) and loads the Fallen Shaman and the
//! Sand Maggot kinds (`install_monsters`). The stand-in server spawns three units in NU beside the hero. After
//! [`SWITCH_MS`] each one enters SQ (monmode 14) with the used skill of a `0x4C` / `0x4D` cast (`WorldUnit::skill`):
//! - fallenshaman1 Resurrect 181: the installed (181, 0) state binds `attack2` (a hit);
//! - sandmaggot1 MagottDown 162: the (162, 0) state binds `skill2` (a hit; the former Cast / A2 / A1 chain missed it);
//! - sandmaggot1 MagottLay 163: no (163, 0) state (a miss: the unit keeps its NU state and clock).
//!
//! Verdict, read from the external store after the switch: the shaman draws `attack2` in SQ, the 162 maggot draws
//! `skill2` in SQ, the 163 maggot draws NU with no skill clip. Clip effects: each unit that draws a state clip starts
//! that clip's SpawnVFX events once each (`monfx` keys them on the drawn state clip, not on the mode's `sequence`).
//! Frames at [`DUMPS_MS`] (`sq-<ms>.png`), `index.json` with the clip effect receipt.
//!
//!     client-monster-sq --root <installed root> --out <dir> [--level 1] [--seed N]
//!
//! Exit 0 when the verdict passed, 2 otherwise.

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    let code = match imp::run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("client-sq: {e}");
            1
        }
    };
    d2r_render::batch_exit::finish("SQ", code)
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    eprintln!("client-sq needs Windows and the map-viewer feature");
    std::process::exit(1);
}

#[cfg(all(windows, feature = "map-viewer"))]
mod imp {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use d2r_render::map_external_units::{external_id, with_external_units};
    use d2r_render::map_units::UnitMode;
    use d2r_render::world_frame::{server_key, LocalHero, WorldFrameHost, WorldKind, WorldOpenOptions, WorldUnit, WorldUnitCommand};
    use d2r_render::world_host::client::WorldScene;

    /// One unit of the stand-in server: kind, used skill at the switch, expected (mode, skill clip), HD offset.
    struct Stand {
        kind: &'static str,
        skill: u16,
        expect: (UnitMode, Option<&'static str>),
        off: [f32; 2],
    }
    const UNITS: [Stand; 3] = [
        Stand { kind: "fallenshaman1", skill: 181, expect: (UnitMode::HirelingJab, Some("attack2")), off: [-5.0, 5.0] },
        Stand { kind: "sandmaggot1", skill: 162, expect: (UnitMode::HirelingJab, Some("skill2")), off: [6.0, 1.0] },
        Stand { kind: "sandmaggot1", skill: 163, expect: (UnitMode::Neutral, None), off: [1.0, -7.0] },
    ];
    const SWITCH_MS: u64 = 400;
    const CASE_MS: u64 = 1800;
    const DUMPS_MS: [u64; 8] = [300, 430, 460, 500, 550, 750, 1000, 1400];

    struct Args {
        root: PathBuf,
        out: PathBuf,
        seed: u32,
        level: String,
    }

    fn args() -> Result<Args, String> {
        let mut a = Args { root: ".".into(), out: "client-sq".into(), seed: 0x1210, level: "1".into() };
        // From the lib test binary: root and out from D2R_SQ_GPU (`<root>|<out>`), no command line options.
        if cfg!(test) {
            let v = std::env::var("D2R_SQ_GPU").map_err(|_| "D2R_SQ_GPU=<root>|<out> is not set".to_string())?;
            let (root, out) = v.split_once('|').ok_or("D2R_SQ_GPU: expected <root>|<out>")?;
            a.root = root.into();
            a.out = out.into();
            return Ok(a);
        }
        let mut it = std::env::args().skip(1);
        while let Some(k) = it.next() {
            let mut v = || it.next().ok_or(format!("{k} needs a value"));
            match k.as_str() {
                "--root" => a.root = v()?.into(),
                "--out" => a.out = v()?.into(),
                "--seed" => a.seed = v()?.parse().map_err(|e| format!("--seed: {e}"))?,
                "--level" => a.level = v()?,
                _ => return Err(format!("unknown option {k}")),
            }
        }
        Ok(a)
    }

    /// The presented output of one frame, read back when asked.
    #[derive(Default)]
    struct Grab {
        want: bool,
        pending: Option<(wgpu::Buffer, u32, u32, u32, wgpu::TextureFormat)>,
        error: Option<String>,
    }

    fn present_into(grab: Rc<RefCell<Grab>>) -> impl FnMut(&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder, &wgpu::Texture) {
        move |device, _queue, encoder, texture| {
            let mut g = grab.borrow_mut();
            if !g.want {
                return;
            }
            g.want = false;
            if !texture.usage().contains(wgpu::TextureUsages::COPY_SRC) {
                g.error = Some(format!("output texture has no COPY_SRC ({:?})", texture.usage()));
                return;
            }
            let (w, h) = (texture.width(), texture.height());
            let row = (w * 4).div_ceil(256) * 256;
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("client-sq readback"),
                size: u64::from(row) * u64::from(h),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            encoder.copy_texture_to_buffer(
                texture.as_image_copy(),
                wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            g.pending = Some((buffer, w, h, row, texture.format()));
        }
    }

    /// A read-back copy of one presented frame, written after the case (a PNG takes ~0.7 s, which would delay the
    /// next dumps of the case).
    type Shot = (wgpu::Buffer, u32, u32, u32, wgpu::TextureFormat);

    /// Takes the read-back copy of the last presented frame.
    fn take(grab: &RefCell<Grab>) -> Result<Shot, String> {
        let mut g = grab.borrow_mut();
        if let Some(e) = g.error.take() {
            return Err(e);
        }
        g.pending.take().ok_or_else(|| "no frame was presented".to_string())
    }

    /// Maps a read-back copy and writes it as RGB PNG.
    fn save((buffer, w, h, row, format): Shot, device: Option<&wgpu::Device>, path: &Path) -> Result<(), String> {
        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(d) = device {
                let _ = d.poll(wgpu::PollType::Poll);
            }
            match rx.try_recv() {
                Ok(r) => {
                    r.map_err(|e| e.to_string())?;
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(2)),
                Err(e) => return Err(format!("readback map: {e:?}")),
            }
        }
        let data = slice.get_mapped_range().map_err(|e| format!("read-back range: {e:?}"))?;
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            let line = &data[(y * row) as usize..][..(w * 4) as usize];
            for px in line.chunks_exact(4) {
                let p = [px[0], px[1], px[2], px[3]];
                match format {
                    wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => rgb.extend([p[0], p[1], p[2]]),
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => rgb.extend([p[2], p[1], p[0]]),
                    wgpu::TextureFormat::Rgb10a2Unorm => {
                        let v = u32::from_le_bytes(p);
                        rgb.extend([(v & 1023) >> 2, ((v >> 10) & 1023) >> 2, ((v >> 20) & 1023) >> 2].map(|c| c as u8));
                    }
                    f => return Err(format!("output format {f:?} not supported by the dump")),
                }
            }
        }
        drop(data);
        buffer.unmap();
        let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().and_then(|mut wr| wr.write_image_data(&rgb)).map_err(|e| e.to_string())
    }

    type Present<'a> = dyn FnMut(&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder, &wgpu::Texture) + 'a;

    fn step(host: &mut WorldScene, present: &mut Present<'_>, frames: &std::cell::Cell<u64>) -> Result<bool, String> {
        frames.set(frames.get() + 1);
        Ok(host.frame(present)?.presented)
    }

    fn unit(server_id: u32, kind: &str, monmode: u8, skill: Option<u16>, at: [f32; 2], token: u64) -> WorldUnit {
        WorldUnit {
            server_id, generation: 1, monstats: kind.into(), entity_path: d2r_render::map_cows::entity_path(kind), ground_xz: at, destination_xz: None, speed_xz: None,
            facing: Some(std::f32::consts::FRAC_PI_2), monmode, corpse_hidden: false, mode_token: token, skill: skill, life: 1., hit_class: None, ghostly_mode: None, parts: None,
            color_shift: None, frozen: false, shattered: false,
        }
    }

    /// (mode, skill clip, clip time) the external store holds for stand-in unit `i`.
    fn stored(i: usize) -> Option<(UnitMode, Option<&'static str>, f32)> {
        let key = server_key(1, 0x1210 + i as u32)?;
        let id = external_id(key)?;
        with_external_units(|s| {
            let u = s.get(key)?;
            Some((u.mode, s.clips().get(&id).copied(), u.clip_t))
        })
    }

    pub fn run() -> Result<i32, String> {
        let a = args()?;
        std::fs::create_dir_all(&a.out).map_err(|e| e.to_string())?;
        let t0 = Instant::now();
        let grab = Rc::new(RefCell::new(Grab::default()));
        let mut present = present_into(grab.clone());
        let frames = std::cell::Cell::new(0u64);
        let mut host = WorldScene::open(WorldOpenOptions {
            root: a.root.clone(),
            extent: [1920, 1080],
            backend: "dx12".into(),
            seed: a.seed,
            level: a.level.clone(),
            difficulty: "0".into(),
        })?;
        let plan = d2r_render::world_host::generated::plan_start().ok_or("no plan start")?;
        let start = host.plan_to_act_hd([plan[0] - 24.0, plan[1] + 24.0]);
        host.set_focus(start);
        let mut kinds: Vec<WorldKind> = Vec::new();
        for u in &UNITS {
            if !kinds.iter().any(|k| k.monstats == u.kind) {
                kinds.push(WorldKind { monstats: u.kind.into(), hd_token: u.kind.into() });
            }
        }
        let install = host.install_monsters(&kinds, 16)?;
        println!("SQ open level {} {:.1} s; kinds loaded {:?} withheld {:?}", a.level, t0.elapsed().as_secs_f32(), install.loaded, install.withheld);
        for k in &kinds {
            println!("SQ registered skill clips {}: {:?}", k.monstats, d2r_render::sq_state::skill_clips(&k.monstats));
        }
        let deadline = Instant::now() + Duration::from_secs(240);
        while !host.resident() {
            step(&mut host, &mut present, &frames)?;
            if Instant::now() > deadline {
                return Err("the world did not become resident in 240 s".into());
            }
        }
        host.set_local_hero(Some(LocalHero { player: 1, class: 3, ground_hd: start }));
        let at_hero = |off: [f32; 2]| [start[0] + off[0], start[1] + off[1]];
        let spawns: Vec<WorldUnitCommand> =
            UNITS.iter().enumerate().map(|(i, u)| WorldUnitCommand::Spawn(unit(0x1210 + i as u32, u.kind, 1, None, at_hero(u.off), 1))).collect();
        host.feed_units(spawns);
        let deadline = Instant::now() + Duration::from_secs(60);
        while host.unit_stage().drawn < UNITS.len() {
            step(&mut host, &mut present, &frames)?;
            if Instant::now() > deadline {
                return Err(format!("the stand-in kinds were not drawn in 60 s: {:?}", host.unit_stage()));
            }
        }
        // Settle in NU for a moment, then the case clock starts.
        let settle = Instant::now();
        while settle.elapsed() < Duration::from_millis(500) {
            step(&mut host, &mut present, &frames)?;
        }
        println!("SQ units drawn {:.1} s", t0.elapsed().as_secs_f32());
        let device = host.device().clone();
        let at = Instant::now();
        let mut switched = false;
        let mut shots: Vec<(u64, u64, Result<Shot, String>)> = Vec::new();
        let mut next_dump = 0;
        let mut seen: Vec<Vec<serde_json::Value>> = vec![Vec::new(); UNITS.len()];
        let mut verdict = vec![false; UNITS.len()];
        while at.elapsed() < Duration::from_millis(CASE_MS) {
            if !switched && at.elapsed() >= Duration::from_millis(SWITCH_MS) {
                switched = true;
                let updates: Vec<WorldUnitCommand> = UNITS
                    .iter()
                    .enumerate()
                    .map(|(i, u)| WorldUnitCommand::Update(unit(0x1210 + i as u32, u.kind, 14, Some(u.skill), at_hero(u.off), 2)))
                    .collect();
                host.feed_units(updates);
            }
            let due = DUMPS_MS.get(next_dump).copied().filter(|ms| at.elapsed() >= Duration::from_millis(*ms));
            if due.is_some() {
                grab.borrow_mut().want = true;
            }
            step(&mut host, &mut present, &frames)?;
            if switched {
                for (i, u) in UNITS.iter().enumerate() {
                    if let Some((mode, clip, t)) = stored(i) {
                        if seen[i].len() < 4 || due.is_some() {
                            seen[i].push(serde_json::json!({"at_ms": at.elapsed().as_millis() as u64, "mode": format!("{mode:?}"), "clip": clip, "clip_t": t}));
                        }
                        verdict[i] = (mode, clip) == u.expect;
                    }
                }
            }
            if let Some(ms) = due {
                next_dump += 1;
                shots.push((ms, at.elapsed().as_millis() as u64, take(&grab)));
            }
        }
        let mut dumps = Vec::new();
        for (ms, t, shot) in shots {
            let path = a.out.join(format!("sq-{ms:04}.png"));
            dumps.push(match shot.and_then(|s| save(s, Some(&device), &path)) {
                Ok(()) => serde_json::json!({"due_ms": ms, "at_ms": t, "file": path.file_name().unwrap().to_string_lossy()}),
                Err(e) => serde_json::json!({"due_ms": ms, "at_ms": t, "error": e}),
            });
        }
        // Clip effects: expected events per (kind key, state clip) over the units that draw it, against the receipt.
        let clipfx = d2r_render::map_particles::castapi::monfx::clip_report();
        let mut fx_rows = Vec::new();
        let mut fx_failed = 0;
        let mut expect_fx: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for u in &UNITS {
            if let (_, Some(clip)) = u.expect {
                if let Some((key, n)) = d2r_render::map_particles::castapi::monfx::played_events(u.kind, clip) {
                    *expect_fx.entry(format!("{key} {clip}")).or_default() += n;
                }
            }
        }
        for (key, want) in &expect_fx {
            let got = clipfx["spawnedByClip"][key].as_u64().unwrap_or(0);
            let pass = got == *want as u64;
            fx_failed += usize::from(!pass);
            println!("SQ clip effects {key}: started {got} (expected {want}): {}", if pass { "PASS" } else { "FAIL" });
            fx_rows.push(serde_json::json!({"clip": key, "expected": want, "started": got, "pass": pass}));
        }
        let mut rows = Vec::new();
        for (i, u) in UNITS.iter().enumerate() {
            println!("SQ {} skill {}: {} (expected {:?}, last {:?})", u.kind, u.skill, if verdict[i] { "PASS" } else { "FAIL" }, u.expect, stored(i));
            rows.push(serde_json::json!({"kind": u.kind, "skill": u.skill, "expect": format!("{:?}", u.expect), "pass": verdict[i], "seen": seen[i], "off": u.off}));
        }
        let failed = verdict.iter().filter(|v| !**v).count() + fx_failed;
        let index = serde_json::json!({"seed": a.seed, "level": a.level, "extent": [1920, 1080], "start_hd": start, "switch_ms": SWITCH_MS,
            "frames_total": frames.get(), "seconds": t0.elapsed().as_secs_f32(), "units": rows, "clip_effects": fx_rows, "clipfx": clipfx, "frames": dumps});
        std::fs::write(a.out.join("index.json"), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
        println!("SQ done {:.1} s, {failed} failed, {} frames", t0.elapsed().as_secs_f32(), frames.get());
        d2r_render::batch_exit::finish("SQ", if failed == 0 { 0 } else { 2 });
    }

    #[test]
    #[ignore = "GPU: run under gpu_run with D2R_SQ_GPU"]
    fn sq_gpu_harness() {
        match run() {
            Ok(code) => d2r_render_exit(code),
            Err(e) => panic!("client-sq: {e}"),
        }
    }

    #[cfg(test)]
    fn d2r_render_exit(code: i32) {
        d2r_render::batch_exit::finish("SQ", code);
    }
}
