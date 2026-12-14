//! Server monsters' cast overlays and detached SpawnVFX positions, headless 1920x1080, one launch.
//!
//! Opens `WorldScene` as d2r-client does (Rogue Encampment, a Paladin hero), loads the Fallen Shaman, Fallen and
//! Nihlathak kinds (`install_monsters`) and spawns four stand-in server units in NU beside the hero. After
//! [`SWITCH_MS`]:
//! - two Fallen Shamans enter SQ (monmode 14) with Resurrect 181 (the installed (181, 0) state draws `attack2`); the
//!   host pushes the first one's `0x4C` (`castoverlay::push_server_cast`), the second gets none (the path
//!   before the server cast overlays). Verdict: exactly one `healing` overlay starts on a server unit;
//! - fallen1 enters S1 (monmode 8): `vfx_fallen_skill1` on spine_03_bind_jnt, detached, at 0.01 s;
//! - nihlathakboss enters DT (monmode 0): `vfx_nihlathakboss_death_blood` on chest, detached, at 0.333 s, and three
//!   root events at 0.
//!
//! Every frame after the switch the harness records the event bone's drawn world and the unit origin of the two
//! detached cases and projects both to output pixels; a detached event spawns at the unit origin (the decoded spawn
//! transform), so the effect must appear at the origin mark, not the bone mark. Frames at [`DUMPS_MS`]
//! (`castoverlay-<ms>.png`), `index.json` with the marks and the overlay / clip effect receipts.
//!
//!     client-cast-overlay --root <installed root> --out <dir> [--level 1] [--seed N]
//!
//! or the d2r-render lib test binary: `D2R_CO_GPU=<root>|<out> <test exe>
//! castoverlay_gpu_harness::imp::castoverlay_gpu_harness --ignored --exact --nocapture`.
//!
//! Exit 0 when the overlay verdict passed and both detached marks were measured, 2 otherwise.

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    let code = match imp::run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("client-castoverlay: {e}");
            1
        }
    };
    d2r_render::batch_exit::finish("CO", code)
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    eprintln!("client-castoverlay needs Windows and the map-viewer feature");
    std::process::exit(1);
}

#[cfg(all(windows, feature = "map-viewer"))]
mod imp {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use d2r_render::map_external_units::{external_id, with_external_units};
    use d2r_render::map_particles::castapi::castoverlay::{castoverlay_report, push_server_cast};
    use d2r_render::world_frame::{server_key, LocalHero, WorldFrameHost, WorldKind, WorldOpenOptions, WorldUnit, WorldUnitCommand};
    use d2r_render::world_host::client::WorldScene;

    /// One stand-in server unit: kind, monmode and used skill at the switch, whether the host pushes the cast, the
    /// detached event bone to measure, HD offset from the hero.
    struct Stand {
        kind: &'static str,
        monmode: u8,
        skill: Option<u16>,
        push: bool,
        bone: Option<&'static str>,
        off: [f32; 2],
    }
    const UNITS: [Stand; 4] = [
        Stand { kind: "fallenshaman1", monmode: 14, skill: Some(181), push: true, bone: None, off: [-6.0, 4.0] },
        Stand { kind: "fallenshaman1", monmode: 14, skill: Some(181), push: false, bone: None, off: [-1.0, 7.0] },
        Stand { kind: "fallen1", monmode: 8, skill: None, push: false, bone: Some("spine_03_bind_jnt"), off: [6.0, 3.0] },
        Stand { kind: "nihlathakboss", monmode: 0, skill: None, push: false, bone: Some("chest"), off: [1.0, -6.0] },
    ];
    const SERVER0: u32 = 0x00c0_1210;
    const SWITCH_MS: u64 = 400;
    const CASE_MS: u64 = 2600;
    const DUMPS_MS: [u64; 8] = [300, 430, 520, 650, 760, 900, 1200, 1700];

    struct Args {
        root: PathBuf,
        out: PathBuf,
        seed: u32,
        level: String,
    }

    fn args() -> Result<Args, String> {
        let mut a = Args { root: ".".into(), out: "client-castoverlay".into(), seed: 0x1210, level: "1".into() };
        // From the bin's test binary: root and out from D2R_CO_GPU (`<root>|<out>`), no command line options.
        if cfg!(test) {
            let v = std::env::var("D2R_CO_GPU").map_err(|_| "D2R_CO_GPU=<root>|<out> is not set".to_string())?;
            let (root, out) = v.split_once('|').ok_or("D2R_CO_GPU: expected <root>|<out>")?;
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
                label: Some("client-castoverlay readback"),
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

    /// Renderer id and (mode, skill clip, clip time) of stand-in unit `i`.
    fn stored(i: usize) -> Option<(u64, String, Option<&'static str>, f32)> {
        let key = server_key(1, SERVER0 + i as u32)?;
        let id = external_id(key)?;
        with_external_units(|s| {
            let u = s.get(key)?;
            Some((id, format!("{:?}", u.mode), s.clips().get(&id).copied(), u.clip_t))
        })
    }

    /// Output pixel of world point `p` under `vp` (row vectors; NDC y up, pixel y down).
    fn pixel(vp: &[f32; 16], p: [f32; 3]) -> Option<[f32; 2]> {
        let c = glam::Mat4::from_cols_array(vp) * glam::Vec4::new(p[0], p[1], p[2], 1.0);
        (c.w > 1e-6).then(|| [(c.x / c.w * 0.5 + 0.5) * 1920.0, (0.5 - c.y / c.w * 0.5) * 1080.0])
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
        println!("CO open level {} {:.1} s; kinds loaded {:?} withheld {:?}", a.level, t0.elapsed().as_secs_f32(), install.loaded, install.withheld);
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
            UNITS.iter().enumerate().map(|(i, u)| WorldUnitCommand::Spawn(unit(SERVER0 + i as u32, u.kind, 1, None, at_hero(u.off), 1))).collect();
        host.feed_units(spawns);
        let deadline = Instant::now() + Duration::from_secs(90);
        while host.unit_stage().drawn < UNITS.len() {
            step(&mut host, &mut present, &frames)?;
            if Instant::now() > deadline {
                return Err(format!("the stand-in kinds were not drawn in 90 s: {:?}", host.unit_stage()));
            }
        }
        let settle = Instant::now();
        while settle.elapsed() < Duration::from_millis(500) {
            step(&mut host, &mut present, &frames)?;
        }
        println!("CO units drawn {:.1} s; overlays before the case {}", t0.elapsed().as_secs_f32(), castoverlay_report());
        let device = host.device().clone();
        let at = Instant::now();
        let mut switched = false;
        let mut shots: Vec<(u64, u64, Result<Shot, String>)> = Vec::new();
        let mut next_dump = 0;
        let mut seen: Vec<Vec<serde_json::Value>> = vec![Vec::new(); UNITS.len()];
        // Detached cases: the samples (clip t, bone world point, unit origin, their pixels) around the event.
        let mut marks: Vec<Vec<serde_json::Value>> = vec![Vec::new(); UNITS.len()];
        // `D2R_CO_VIDEO_MS=<step>` dumps a frame every step ms (for a review video) in place of
        // DUMPS_MS; `D2R_CO_CASE_MS=<ms>` runs the case longer than CASE_MS.
        let env_ms = |k: &str| std::env::var(k).ok().and_then(|v| v.trim().parse::<u64>().ok()).filter(|&v| v > 0);
        let case_ms = env_ms("D2R_CO_CASE_MS").unwrap_or(CASE_MS);
        // In video mode the case runs at the fixed 1/60 s frame step (`set_fixed_dt`) on the frame clock, so the
        // frames are evenly spaced whatever the dump stalls.
        let video = env_ms("D2R_CO_VIDEO_MS");
        if video.is_some() {
            host.set_fixed_dt(Some(1.0 / 60.0));
        }
        let mut case_frames = 0u64;
        let clock = |n: u64| if video.is_some() { Duration::from_micros(n * 1_000_000 / 60) } else { at.elapsed() };
        let dumps_ms: Vec<u64> = match video {
            Some(step) => (0..case_ms).step_by(step as usize).collect(),
            None => DUMPS_MS.to_vec(),
        };
        while clock(case_frames) < Duration::from_millis(case_ms) {
            if !switched && clock(case_frames) >= Duration::from_millis(SWITCH_MS) {
                switched = true;
                let updates: Vec<WorldUnitCommand> = UNITS
                    .iter()
                    .enumerate()
                    .map(|(i, u)| WorldUnitCommand::Update(unit(SERVER0 + i as u32, u.kind, u.monmode, u.skill, at_hero(u.off), 2)))
                    .collect();
                host.feed_units(updates);
                for (i, u) in UNITS.iter().enumerate() {
                    if let (true, Some(skill)) = (u.push, u.skill) {
                        push_server_cast(SERVER0 + i as u32, i32::from(skill));
                    }
                }
            }
            // A late frame takes the latest due dump (the skipped ones are not shot).
            while dumps_ms.get(next_dump + 1).is_some_and(|ms| clock(case_frames) >= Duration::from_millis(*ms)) {
                next_dump += 1;
            }
            let due = dumps_ms.get(next_dump).copied().filter(|ms| clock(case_frames) >= Duration::from_millis(*ms));
            if due.is_some() {
                grab.borrow_mut().want = true;
            }
            step(&mut host, &mut present, &frames)?;
            case_frames += 1;
            if switched {
                let vp = host.view_projection();
                for (i, u) in UNITS.iter().enumerate() {
                    let Some((id, mode, clip, t)) = stored(i) else { continue };
                    if seen[i].len() < 4 || due.is_some() {
                        seen[i].push(serde_json::json!({"at_ms": clock(case_frames).as_millis() as u64, "mode": mode, "clip": clip, "clip_t": t}));
                    }
                    let Some(bone) = u.bone else { continue };
                    if marks[i].len() >= 40 {
                        continue;
                    }
                    let bw = d2r_render::map_monfx_bones::bone_world(id, bone);
                    let uw = d2r_render::map_monfx_bones::unit_world(id);
                    if let (Some(bw), Some(uw)) = (bw, uw) {
                        let b = [bw[12], bw[13], bw[14]];
                        let o = [uw[12], uw[13], uw[14]];
                        marks[i].push(serde_json::json!({"at_ms": clock(case_frames).as_millis() as u64, "clip_t": t, "bone": b, "origin": o,
                            "bone_px": pixel(&vp, b), "origin_px": pixel(&vp, o)}));
                    }
                }
            }
            if let Some(ms) = due {
                next_dump += 1;
                shots.push((ms, clock(case_frames).as_millis() as u64, take(&grab)));
            }
        }
        host.set_fixed_dt(None);
        let mut dumps = Vec::new();
        for (ms, t, shot) in shots {
            let path = a.out.join(format!("castoverlay-{ms:04}.png"));
            dumps.push(match shot.and_then(|s| save(s, Some(&device), &path)) {
                Ok(()) => serde_json::json!({"due_ms": ms, "at_ms": t, "file": path.file_name().unwrap().to_string_lossy()}),
                Err(e) => serde_json::json!({"due_ms": ms, "at_ms": t, "error": e}),
            });
        }
        let report = castoverlay_report();
        let healing = report["server"]["started"]["healing"].as_u64().unwrap_or(0);
        let overlay_pass = healing == 1;
        let measured = UNITS.iter().enumerate().filter(|(_, u)| u.bone.is_some()).all(|(i, _)| !marks[i].is_empty());
        let mut rows = Vec::new();
        for (i, u) in UNITS.iter().enumerate() {
            rows.push(serde_json::json!({"server_id": SERVER0 + i as u32, "kind": u.kind, "monmode": u.monmode, "skill": u.skill, "push": u.push, "bone": u.bone,
                "off": u.off, "seen": seen[i], "marks": marks[i]}));
            if let Some(m) = marks[i].first() {
                println!("CO {} {} first mark {m}", u.kind, u.bone.unwrap_or(""));
            }
        }
        println!("CO server healing overlays started {healing} (expected 1: pushed shaman only): {}", if overlay_pass { "PASS" } else { "FAIL" });
        println!("CO detached marks measured: {}", if measured { "PASS" } else { "FAIL" });
        let index = serde_json::json!({"seed": a.seed, "level": a.level, "extent": [1920, 1080], "start_hd": start, "switch_ms": SWITCH_MS,
            "frames_total": frames.get(), "seconds": t0.elapsed().as_secs_f32(), "units": rows, "frames": dumps,
            "castoverlay": report, "clipfx": d2r_render::map_particles::castapi::monfx::clip_report(),
            "verdict": {"server_overlay": overlay_pass, "detached_measured": measured}});
        std::fs::write(a.out.join("index.json"), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
        let ok = overlay_pass && measured;
        println!("CO done {:.1} s, {} , {} frames", t0.elapsed().as_secs_f32(), if ok { "PASS" } else { "FAIL" }, frames.get());
        Ok(if ok { 0 } else { 2 })
    }

    #[test]
    #[ignore = "GPU: run under gpu_run with D2R_CO_GPU"]
    fn castoverlay_gpu_harness() {
        match run() {
            Ok(code) => d2r_render::batch_exit::finish("CO", code),
            Err(e) => panic!("client-castoverlay: {e}"),
        }
    }
}
