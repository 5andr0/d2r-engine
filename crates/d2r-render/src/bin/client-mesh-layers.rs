//! Monster mesh layers from the HD timeline visibility events, headless 1920x1080, one launch.
//!
//! Opens `WorldScene` as d2r-client does (level 1 by default, a Paladin hero) and loads kinds whose death clips
//! switch mesh layers (`install_monsters`). The stand-in server spawns them beside the hero in NU (one corpse already
//! dead); after [`SWITCH_MS`] the dying units enter DT and after [`DEAD_MS`] DD; one Sand Maggot enters SQ with
//! MagottLay 163 (no state of its own: it keeps NU and its body).
//!
//! Verdict (with `D2R_MESH_LAYERS_TRACE=1`): each unit's drawn render layers read from the renderer before the
//! switch and at the end. With `D2R_MESH_LAYERS=0` the layer checks are not run (the frames show the former draw).
//! Frames at [`DUMPS_MS`] (`layers-<ms>.png`), `index.json`.
//!
//!     client-mesh-layers --root <installed root> --out <dir> [--level 1] [--seed N]
//!
//! As a test: `D2R_LAYERS_GPU=<root>|<out>[|<level>]`.
//!
//! Exit 0 when the verdict passed, 2 otherwise.

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    let code = match imp::run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("client-meshlayers: {e}");
            1
        }
    };
    d2r_render::batch_exit::finish("LAYERS", code)
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    eprintln!("client-meshlayers needs Windows and the map-viewer feature");
    std::process::exit(1);
}

#[cfg(all(windows, feature = "map-viewer"))]
mod imp {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use d2r_render::map_cows::appearance::{layers_trace, mesh_layers_on, trace_on};
    use d2r_render::map_external_units::{external_id, with_external_units};
    use d2r_render::map_units::UnitMode;
    use d2r_render::world_frame::{server_key, LocalHero, WorldFrameHost, WorldKind, WorldOpenOptions, WorldUnit, WorldUnitCommand};
    use d2r_render::world_host::client::WorldScene;

    /// One unit of the stand-in server.
    struct Stand {
        kind: &'static str,
        /// Spawn monmode (1 NU, 12 DD).
        spawn: u8,
        /// Monmode and used skill at the switch (None: no switch).
        switch: Option<(u8, Option<u16>)>,
        /// DD after the death clip.
        dies: bool,
        /// Render layers drawn before the switch / at the end, and those not drawn. The living suicide minion draws
        /// its head and body layer 2 with torso layer 8 hidden (layer 4 is on in its key, no mesh of the default body).
        before: (u32, u32),
        after: (u32, u32),
        off: [f32; 2],
    }
    const UNITS: [Stand; 6] = [
        Stand { kind: "sandmaggot1", spawn: 1, switch: Some((0, None)), dies: true, before: (8, 16), after: (16, 8), off: [-7.0, 3.0] },
        Stand { kind: "sandmaggot1", spawn: 1, switch: Some((14, Some(163))), dies: false, before: (8, 16), after: (8, 16), off: [6.0, 1.0] },
        Stand { kind: "suicideminion1", spawn: 1, switch: Some((0, None)), dies: true, before: (2, 8 | 16), after: (16, 2 | 4 | 8), off: [1.0, -7.0] },
        Stand { kind: "zombie1", spawn: 1, switch: Some((0, None)), dies: true, before: (8, 16), after: (16, 8), off: [-4.0, -5.0] },
        Stand { kind: "succubuswitch1", spawn: 12, switch: None, dies: false, before: (16, 8), after: (16, 8), off: [4.0, 7.0] },
        Stand { kind: "sandmaggot1", spawn: 12, switch: None, dies: false, before: (16, 8), after: (16, 8), off: [-2.0, 7.0] },
    ];
    const SWITCH_MS: u64 = 400;
    const DEAD_MS: u64 = 2700;
    const CASE_MS: u64 = 3400;
    const DUMPS_MS: [u64; 6] = [300, 550, 800, 1200, 2200, 3200];

    struct Args {
        root: PathBuf,
        out: PathBuf,
        seed: u32,
        level: String,
    }

    fn args() -> Result<Args, String> {
        let mut a = Args { root: ".".into(), out: "client-meshlayers".into(), seed: 0x1211, level: "1".into() };
        if cfg!(test) {
            let v = std::env::var("D2R_LAYERS_GPU").map_err(|_| "D2R_LAYERS_GPU=<root>|<out>[|<level>] is not set".to_string())?;
            let mut parts = v.split('|');
            let (Some(root), Some(out)) = (parts.next(), parts.next()) else { return Err("D2R_LAYERS_GPU: expected <root>|<out>[|<level>]".into()) };
            a.root = root.into();
            a.out = out.into();
            if let Some(level) = parts.next() {
                a.level = level.into();
            }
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
                label: Some("client-meshlayers readback"),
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
            facing: Some(std::f32::consts::FRAC_PI_2), monmode, corpse_hidden: false, mode_token: token, skill: skill, life: if matches!(monmode, 0 | 12) { 0. } else { 1. }, hit_class: None, ghostly_mode: None, parts: None,
            color_shift: None, frozen: false, shattered: false,
        }
    }

    /// (mode, skill clip, layer state, drawn layers) of stand-in unit `i`.
    fn stored(i: usize) -> Option<(UnitMode, Option<&'static str>, Option<String>, Option<u32>)> {
        let key = server_key(1, 0x1211 + i as u32)?;
        let id = external_id(key)?;
        let (mode, clip) = with_external_units(|s| {
            let u = s.get(key)?;
            Some((u.mode, s.clips().get(&id).copied()))
        })?;
        let trace = layers_trace(id);
        Some((mode, clip, trace.map(|(k, _)| format!("{k:?}").replacen("LayerKey {", "LayerKey {", 1)), trace.map(|(_, d)| d)))
    }

    fn layers_ok(drawn: Option<u32>, (on, off): (u32, u32)) -> bool {
        drawn.is_some_and(|d| d & on == on && d & off == 0)
    }

    pub fn run() -> Result<i32, String> {
        let a = args()?;
        std::fs::create_dir_all(&a.out).map_err(|e| e.to_string())?;
        let layers = mesh_layers_on();
        if layers && !trace_on() {
            return Err("set D2R_MESH_LAYERS_TRACE=1 for the verdict".into());
        }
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
        println!("LAYERS open level {} {:.1} s; layers {layers}; kinds loaded {:?} withheld {:?}", a.level, t0.elapsed().as_secs_f32(), install.loaded, install.withheld);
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
            UNITS.iter().enumerate().map(|(i, u)| WorldUnitCommand::Spawn(unit(0x1211 + i as u32, u.kind, u.spawn, None, at_hero(u.off), 1))).collect();
        host.feed_units(spawns);
        let deadline = Instant::now() + Duration::from_secs(60);
        while host.unit_stage().drawn < UNITS.len() {
            step(&mut host, &mut present, &frames)?;
            if Instant::now() > deadline {
                return Err(format!("the stand-in kinds were not drawn in 60 s: {:?}", host.unit_stage()));
            }
        }
        let settle = Instant::now();
        while settle.elapsed() < Duration::from_millis(500) {
            step(&mut host, &mut present, &frames)?;
        }
        println!("LAYERS units drawn {:.1} s", t0.elapsed().as_secs_f32());
        let device = host.device().clone();
        let at = Instant::now();
        let (mut switched, mut dead) = (false, false);
        let mut shots: Vec<(u64, u64, Result<Shot, String>)> = Vec::new();
        let mut next_dump = 0;
        let mut seen: Vec<Vec<serde_json::Value>> = vec![Vec::new(); UNITS.len()];
        let mut before = vec![None; UNITS.len()];
        while at.elapsed() < Duration::from_millis(CASE_MS) {
            if !switched && at.elapsed() >= Duration::from_millis(SWITCH_MS) {
                switched = true;
                for (i, slot) in before.iter_mut().enumerate() {
                    *slot = stored(i).and_then(|s| s.3);
                }
                let updates: Vec<WorldUnitCommand> = UNITS.iter().enumerate().filter_map(|(i, u)| {
                    let (mode, skill) = u.switch?;
                    Some(WorldUnitCommand::Update(unit(0x1211 + i as u32, u.kind, mode, skill, at_hero(u.off), 2)))
                }).collect();
                host.feed_units(updates);
            }
            if !dead && at.elapsed() >= Duration::from_millis(DEAD_MS) {
                dead = true;
                let updates: Vec<WorldUnitCommand> = UNITS.iter().enumerate().filter(|(_, u)| u.dies)
                    .map(|(i, u)| WorldUnitCommand::Update(unit(0x1211 + i as u32, u.kind, 12, None, at_hero(u.off), 3)))
                    .collect();
                host.feed_units(updates);
            }
            let due = DUMPS_MS.get(next_dump).copied().filter(|ms| at.elapsed() >= Duration::from_millis(*ms));
            if due.is_some() {
                grab.borrow_mut().want = true;
            }
            step(&mut host, &mut present, &frames)?;
            for i in 0..UNITS.len() {
                if let Some((mode, clip, key, drawn)) = stored(i) {
                    let row = serde_json::json!({"at_ms": at.elapsed().as_millis() as u64, "mode": format!("{mode:?}"), "clip": clip, "layers": key, "drawn": drawn});
                    if due.is_some() || seen[i].last().is_none_or(|last| last["mode"] != row["mode"] || last["drawn"] != row["drawn"] || last["layers"] != row["layers"]) {
                        seen[i].push(row);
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
            let path = a.out.join(format!("layers-{ms:04}.png"));
            dumps.push(match shot.and_then(|s| save(s, Some(&device), &path)) {
                Ok(()) => serde_json::json!({"due_ms": ms, "at_ms": t, "file": path.file_name().unwrap().to_string_lossy()}),
                Err(e) => serde_json::json!({"due_ms": ms, "at_ms": t, "error": e}),
            });
        }
        let mut rows = Vec::new();
        let mut failed = 0;
        for (i, u) in UNITS.iter().enumerate() {
            let last = stored(i);
            let sq_ok = u.switch.is_none_or(|(mode, _)| mode != 14) || last.as_ref().is_some_and(|l| l.0 == UnitMode::Neutral && l.1.is_none());
            let (b, e) = (layers_ok(before[i], u.before), layers_ok(last.as_ref().and_then(|l| l.3), u.after));
            let pass = sq_ok && (!layers || (b && e));
            failed += usize::from(!pass);
            println!("LAYERS {} #{i}: {} (sq {sq_ok}, layers before {b} {:?}, end {e} {:?}; last {:?})", u.kind, if pass { "PASS" } else { "FAIL" }, before[i], last.as_ref().and_then(|l| l.3), last);
            rows.push(serde_json::json!({"kind": u.kind, "spawn": u.spawn, "switch": u.switch, "dies": u.dies, "off": u.off, "pass": pass, "sq": sq_ok,
                "before": {"want_on": u.before.0, "want_off": u.before.1, "drawn": before[i], "ok": b},
                "end": {"want_on": u.after.0, "want_off": u.after.1, "drawn": last.as_ref().and_then(|l| l.3), "ok": e}, "seen": seen[i]}));
        }
        let index = serde_json::json!({"seed": a.seed, "level": a.level, "extent": [1920, 1080], "start_hd": start, "layers_on": layers,
            "switch_ms": SWITCH_MS, "dead_ms": DEAD_MS, "frames_total": frames.get(), "seconds": t0.elapsed().as_secs_f32(), "units": rows, "frames": dumps});
        std::fs::write(a.out.join("index.json"), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
        println!("LAYERS done {:.1} s, {failed} failed, {} frames", t0.elapsed().as_secs_f32(), frames.get());
        d2r_render::batch_exit::finish("LAYERS", if failed == 0 { 0 } else { 2 });
    }

    #[test]
    #[ignore = "GPU: run under gpu_run with D2R_LAYERS_GPU"]
    fn layers_gpu_harness() {
        match run() {
            Ok(code) => d2r_render::batch_exit::finish("LAYERS", code),
            Err(e) => panic!("client-meshlayers: {e}"),
        }
    }
}
