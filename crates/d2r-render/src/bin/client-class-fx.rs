//! clientsorc batch (NET.client-local-hero-class-fx): the world's own effects of the scene tick run for the
//! connected client's local hero of every class, headless 1920x1080, one launch per class group.
//!
//! Opens `WorldScene` as d2r-client does and loads the Fallen and Fallen Shaman kinds (`install_monsters`). For each
//! class in `--classes` (classic ids 0 Amazon .. 6 Assassin) the local player is reset (`reset_player`, batch
//! only: as a new world's first frame) and the hero of that class is confirmed (`set_local_hero`). The stand-in server
//! then spawns, beside the hero, a Fallen in DEATH (monmode 0) and a Fallen Shaman in attack 1 (monmode 4), both fresh
//! units. Their drawn clips cross the SpawnVFX events of the monfx clip effects (death blood spray, shaman cast
//! flash), which the scene tick starts (`Scene::set_player` -> `world_fx`). The Fallen Shaman plays attack 2
//! (monmode 5), whose clip carries the cast flash. A third unit is a cold enchanted unique Fallen (umod 18, registered
//! as the client does from `0xAC`: `enchant::set_unit_enchant`): neutral at the spawn and DEATH after
//! [`SWITCH_MS`], so `enchant` casts its cold ring.
//!
//! Verdict per class: the clip counter (`clip_report`, spawned) grew by at least 2 (spray and flash) and the
//! enchant cast counter (`enchant_report`) grew. Frames per case at [`DUMPS_MS`] (`<class>-<name>-<ms>.png`) and
//! `index.json`. With `--off`, one more case of the last class runs with `D2R_MONFX_CLIP=0` and
//! `D2R_MONFX_ENCHANT=0` (`<class>-<name>-off-<ms>.png`): the same scene without these effects, for side-by-side
//! crops. Its verdict is that neither counter grew.
//!
//!     client-class-fx --root <installed root> --out <dir> [--classes 0,1,2,3,4,5,6] [--level 1] [--seed N] [--off]
//!
//! Exit 0 when every class passed, 2 otherwise.

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    // TerminateProcess after the flushed results: no process teardown inside the GPU hold (D2R_BATCH_EXIT=exit restores it).
    let code = match imp::run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("client-classfx: {e}");
            1
        }
    };
    d2r_render::batch_exit::finish("CLASSFX", code)
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    eprintln!("client-classfx needs Windows and the map-viewer feature");
    std::process::exit(1);
}

#[cfg(all(windows, feature = "map-viewer"))]
mod imp {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use d2r_render::map_particles::castapi::enchant::enchant_report;
    use d2r_render::map_particles::castapi::monfx::clip_report;
    use d2r_render::world_frame::{LocalHero, WorldFrameHost, WorldKind, WorldOpenOptions, WorldUnit, WorldUnitCommand};
    use d2r_render::world_host::client::WorldScene;

    const CLASSES: [&str; 7] = ["amazon", "sorceress", "necromancer", "paladin", "barbarian", "druid", "assassin"];
    /// One unit of the stand-in server.
    struct Stand {
        /// monstats = HD token
        kind: &'static str,
        /// monmode at the spawn, and after [`SWITCH_MS`] (None: kept)
        mode: u8,
        then: Option<u8>,
        /// umods of a unique unit (the `0xAC` unique section)
        umods: &'static [u8],
        /// offset from the hero (HD x / z)
        off: [f32; 2],
    }
    const UNITS: [Stand; 3] = [
        Stand { kind: "fallen1", mode: 0, then: None, umods: &[], off: [8.0, 2.0] },
        Stand { kind: "fallenshaman1", mode: 5, then: None, umods: &[], off: [-6.0, 6.0] },
        Stand { kind: "fallen1", mode: 1, then: Some(0), umods: &[18], off: [3.0, -9.0] },
    ];
    /// When the switching unit changes its mode (ms after the spawn).
    const SWITCH_MS: u64 = 200;
    /// Case length after the spawn, and the frame dump times (ms).
    const CASE_MS: u64 = 1600;
    const DUMPS_MS: [u64; 4] = [350, 600, 750, 900];

    struct Args {
        root: PathBuf,
        out: PathBuf,
        seed: u32,
        level: String,
        classes: Vec<u8>,
        off: bool,
    }

    fn args() -> Result<Args, String> {
        let mut a = Args { root: ".".into(), out: "client-classfx".into(), seed: 0x1300, level: "1".into(), classes: (0..7).collect(), off: false };
        let mut it = std::env::args().skip(1);
        while let Some(k) = it.next() {
            let mut v = || it.next().ok_or(format!("{k} needs a value"));
            match k.as_str() {
                "--root" => a.root = v()?.into(),
                "--out" => a.out = v()?.into(),
                "--seed" => a.seed = v()?.parse().map_err(|e| format!("--seed: {e}"))?,
                "--level" => a.level = v()?,
                "--off" => a.off = true,
                "--classes" => a.classes = v()?.split(',').map(|s| s.trim().parse::<u8>().map_err(|e| e.to_string())).collect::<Result<_, _>>()?,
                _ => return Err(format!("unknown option {k}")),
            }
        }
        if let Some(c) = a.classes.iter().find(|c| **c > 6) {
            return Err(format!("--classes: {c} is no classic class (0..6)"));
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
                label: Some("client-classfx readback"),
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

    fn spawned() -> u64 {
        clip_report()["spawned"].as_u64().unwrap_or(0)
    }

    fn enchant_casts() -> u64 {
        enchant_report()["casts"].as_object().map_or(0, |m| m.values().filter_map(|v| v.as_u64()).sum())
    }

    fn unit(server_id: u32, generation: u32, kind: &str, monmode: u8, at: [f32; 2], token: u64) -> WorldUnit {
        WorldUnit {
            server_id, generation, monstats: kind.into(), entity_path: d2r_render::map_cows::entity_path(kind), ground_xz: at, destination_xz: None, speed_xz: None,
            facing: Some(std::f32::consts::FRAC_PI_2), monmode, corpse_hidden: false, mode_token: token, skill: None, life: if monmode == 0 { 0. } else { 1. }, hit_class: None, ghostly_mode: None, parts: None,
            color_shift: None, frozen: false, shattered: false,
        }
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
        // The Rogue Encampment start is under a tent: stand beside it (as client-casts).
        let start = host.plan_to_act_hd([plan[0] - 24.0, plan[1] + 24.0]);
        host.set_focus(start);
        let mut kinds: Vec<WorldKind> = Vec::new();
        for u in &UNITS {
            if !kinds.iter().any(|k| k.monstats == u.kind) {
                kinds.push(WorldKind { monstats: u.kind.into(), hd_token: u.kind.into() });
            }
        }
        let install = host.install_monsters(&kinds, 16)?;
        println!("CLASSFX open level {} {:.1} s, start HD [{:.1}, {:.1}]; kinds loaded {:?} withheld {:?}", a.level, t0.elapsed().as_secs_f32(), start[0], start[1], install.loaded, install.withheld);
        let deadline = Instant::now() + Duration::from_secs(240);
        while !host.resident() {
            step(&mut host, &mut present, &frames)?;
            if Instant::now() > deadline {
                return Err("the world did not become resident in 240 s".into());
            }
        }
        println!("CLASSFX resident {:.1} s after {} frames", t0.elapsed().as_secs_f32(), frames.get());
        let at_hero = |off: [f32; 2]| [start[0] + off[0], start[1] + off[1]];
        // Warm-up: every unit drawn once (standing probes) before the cases, so each case's units are seen from their
        // mode start (the clip effects' first-sight window is 0.1 s).
        let probes: Vec<WorldUnitCommand> =
            UNITS.iter().enumerate().map(|(i, u)| WorldUnitCommand::Spawn(unit(0x5100 + i as u32, 0, u.kind, 1, at_hero(u.off), 0))).collect();
        host.feed_units(probes);
        let deadline = Instant::now() + Duration::from_secs(60);
        while host.unit_stage().drawn < UNITS.len() {
            step(&mut host, &mut present, &frames)?;
            if Instant::now() > deadline {
                return Err(format!("the stand-in kinds were not drawn in 60 s: {:?}", host.unit_stage()));
            }
        }
        println!("CLASSFX kinds drawn {:.1} s", t0.elapsed().as_secs_f32());
        let device = host.device().clone();
        let mut rows = Vec::new();
        let mut failed = 0;
        let mut generation = 0u32;
        let mut cases: Vec<(u8, bool)> = a.classes.iter().map(|&c| (c, false)).collect();
        if let (true, Some(&last)) = (a.off, a.classes.last()) {
            cases.push((last, true));
        }
        for (class, off) in cases {
            let name = if off { format!("{}-off", CLASSES[class as usize]) } else { CLASSES[class as usize].to_string() };
            if off {
                // SAFETY: the engine reads these switches on the frame thread, which is this one; no other thread
                // touches the environment here.
                unsafe {
                    std::env::set_var("D2R_MONFX_CLIP", "0");
                    std::env::set_var("D2R_MONFX_ENCHANT", "0");
                }
            }
            // A new world's first frame for this class, then its confirmed hero (0x59).
            host.reset_player();
            host.set_local_hero(Some(LocalHero { player: 1, class, ground_hd: start }));
            step(&mut host, &mut present, &frames)?;
            // The stand-in server: fresh units beside the hero; earlier ones leave. The unique's umods go in first, as
            // the client hands them over before its spawn command (`world_feed::host_enchants`).
            generation += 1;
            let mut commands: Vec<WorldUnitCommand> =
                (0..UNITS.len() as u32).map(|i| WorldUnitCommand::Remove { server_id: 0x5100 + i, generation: generation - 1 }).collect();
            for (i, u) in UNITS.iter().enumerate() {
                if !u.umods.is_empty() {
                    d2r_render::world_host::client::enchant::set_unit_enchant(0x5100 + i as u32, generation, u.umods, true);
                }
                commands.push(WorldUnitCommand::Spawn(unit(0x5100 + i as u32, generation, u.kind, u.mode, at_hero(u.off), u64::from(generation) << 8)));
            }
            let (clips0, enchants0) = (spawned(), enchant_casts());
            let feed = host.feed_units(commands);
            let at = Instant::now();
            let mut switched = false;
            let mut dumps: Vec<serde_json::Value> = Vec::new();
            let mut shots: Vec<(u64, u64, Result<Shot, String>)> = Vec::new();
            let mut next_dump = 0;
            let mut drawn_max = 0;
            while at.elapsed() < Duration::from_millis(CASE_MS) {
                if !switched && at.elapsed() >= Duration::from_millis(SWITCH_MS) {
                    switched = true;
                    let updates: Vec<WorldUnitCommand> = UNITS
                        .iter()
                        .enumerate()
                        .filter_map(|(i, u)| {
                            let mode = u.then?;
                            Some(WorldUnitCommand::Update(unit(0x5100 + i as u32, generation, u.kind, mode, at_hero(u.off), (u64::from(generation) << 8) | 1)))
                        })
                        .collect();
                    host.feed_units(updates);
                }
                let due = DUMPS_MS.get(next_dump).copied().filter(|ms| at.elapsed() >= Duration::from_millis(*ms));
                if due.is_some() {
                    grab.borrow_mut().want = true;
                }
                step(&mut host, &mut present, &frames)?;
                drawn_max = drawn_max.max(host.unit_stage().drawn);
                if let Some(ms) = due {
                    next_dump += 1;
                    shots.push((ms, at.elapsed().as_millis() as u64, take(&grab)));
                }
            }
            for (ms, t, shot) in shots {
                let path = a.out.join(format!("{class}-{name}-{ms:04}.png"));
                dumps.push(match shot.and_then(|s| save(s, Some(&device), &path)) {
                    Ok(()) => serde_json::json!({"due_ms": ms, "at_ms": t, "file": path.file_name().unwrap().to_string_lossy()}),
                    Err(e) => serde_json::json!({"due_ms": ms, "at_ms": t, "error": e}),
                });
            }
            let (clips, enchants) = (spawned() - clips0, enchant_casts() - enchants0);
            let pass = if off { clips == 0 && enchants == 0 } else { clips >= 2 && enchants >= 1 };
            if !pass {
                failed += 1;
            }
            println!(
                "CLASSFX class {class} {name}: {} (clip effects started {clips}, enchant casts {enchants}, units drawn {drawn_max}, spawned {} refused {:?}, avatar resident {}) frames {}",
                if pass { "PASS" } else { "FAIL" },
                feed.spawned,
                feed.refused,
                host.avatar_resident(),
                dumps.len()
            );
            rows.push(serde_json::json!({"class": class, "name": name, "off": off, "pass": pass, "clip_effects_started": clips, "enchant_casts": enchants,
                "units_drawn": drawn_max, "avatar_resident": host.avatar_resident(), "frames": dumps}));
        }
        let index = serde_json::json!({"seed": a.seed, "level": a.level, "extent": [1920, 1080], "start_hd": start, "frames_total": frames.get(),
            "seconds": t0.elapsed().as_secs_f32(), "clip_report": clip_report(), "enchant_report": enchant_report(), "cases": rows});
        std::fs::write(a.out.join("index.json"), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
        println!("CLASSFX done {:.1} s, {} cases, {failed} failed, {} frames", t0.elapsed().as_secs_f32(), rows.len(), frames.get());
        // End here: the scene's teardown would only lengthen the GPU hold.
        d2r_render::batch_exit::finish("CLASSFX", if failed == 0 { 0 } else { 2 });
    }
}
