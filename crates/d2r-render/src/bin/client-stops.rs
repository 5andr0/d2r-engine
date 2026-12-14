//! clientmove batch: the run / walk stop of every installed hero class, headless, one launch.
//!
//! Opens `WorldScene` as d2r-client does and hands the world one other player per class (bare, hth), in rows,
//! all moving east together through `set_other_players` (the shared hero locomotion of the client avatar and
//! the viewers, `locomotion::StopTable`):
//!
//! | case | moving | then |
//! |---|---|---|
//! | 01-run-stop | Run 0.9 s | Neutral: the class's field run stop, then Neutral |
//! | 02-run-stop-town | Run 0.9 s | TownNeutral: the town run stop (Druid: field stop, HYPOTHESIS), then TownNeutral |
//! | 03-walk-stop | Walk 1.2 s | Neutral: no stop clip (none in the data), the Walk -> Neutral crossfade |
//! | 04-interrupt | Run 0.9 s | Neutral 0.15 s, then Run again: the stop ends, Run plays |
//!
//! Checks per class the clips drawn after the move ends. Dumps three frames per case (1920x1080).
//!
//!     client-stops --root <installed root> --out <dir> [--seed N] [--level 1]
//!
//! Exit 0 when every case passed, 2 otherwise.

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    std::process::exit(match imp::run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("client-stops: {e}");
            1
        }
    })
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    eprintln!("client-stops needs Windows and the map-viewer feature");
    std::process::exit(1);
}

#[cfg(all(windows, feature = "map-viewer"))]
mod imp {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use d2r_render::locomotion::{HeroMotion, Locomotion as L};
    use d2r_render::world_frame::{LocalHero, OtherPlayer, OtherPlayerPose, WorldFrameHost, WorldOpenOptions};
    use d2r_render::world_host::client::WorldScene;

    /// Base walk and run ground speeds (HD/s; WalkVelocity 6, run at percent 150, `client-walk` note).
    const WALK_HD: f32 = 18.75;
    const RUN_HD: f32 = 28.125;
    /// playerclass.txt rows with a code (Amazon .. Warlock); the Druid row has no town stop.
    const CLASSES: u8 = 8;
    const DRUID: usize = 5;

    struct Args {
        root: PathBuf,
        out: PathBuf,
        seed: u32,
        level: String,
        at: [f32; 2],
    }

    fn args() -> Result<Args, String> {
        let mut a = Args { root: ".".into(), out: "client-stops".into(), seed: 0x1300, level: "1".into(), at: [-24.0, 24.0] };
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
                label: Some("client-stops readback"),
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

    /// Maps the read-back buffer of the last presented frame and writes it as RGB PNG.
    fn save(grab: &RefCell<Grab>, device: Option<&wgpu::Device>, path: &Path) -> Result<(), String> {
        let mut g = grab.borrow_mut();
        if let Some(e) = g.error.take() {
            return Err(e);
        }
        let (buffer, w, h, row, format) = g.pending.take().ok_or("no frame was presented")?;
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

    fn player(id: u32, generation: u32, class: u8, at: [f32; 2], pose: OtherPlayerPose, worn: Vec<(String, String)>, corpse_of: Option<u32>) -> OtherPlayer {
        OtherPlayer { id, generation, class, ground_hd: at, pose, worn, corpse_of }
    }

    fn loco(mode: L) -> OtherPlayerPose {
        OtherPlayerPose::Loco(HeroMotion { mode, rate: 1. })
    }

    pub fn run() -> Result<i32, String> {
        let a = args()?;
        let t0 = Instant::now();
        std::fs::create_dir_all(&a.out).map_err(|e| e.to_string())?;
        let mut early = d2r_render::world_host::others::Others::new(a.root.clone());
        for c in 0..CLASSES {
            early.prewarm(c, &[]);
        }
        let grab = Rc::new(RefCell::new(Grab::default()));
        let mut present = present_into(grab.clone());
        let mut frames = 0u64;
        let mut host = WorldScene::open(WorldOpenOptions {
            root: a.root.clone(),
            extent: [1920, 1080],
            backend: "dx12".into(),
            seed: a.seed,
            level: a.level.clone(),
            difficulty: "0".into(),
        })?;
        let plan = d2r_render::world_host::generated::plan_start().ok_or("no plan start")?;
        let start = host.plan_to_act_hd([plan[0] + a.at[0], plan[1] + a.at[1]]);
        let off = |dx: f32, dz: f32| [start[0] + dx, start[1] + dz];
        host.set_focus(start);
        host.set_local_hero(Some(LocalHero { player: 1, class: 1, ground_hd: start }));
        host.install_others(early);
        println!("STOPS open level {} {:.1} s, start HD [{:.1}, {:.1}]", a.level, t0.elapsed().as_secs_f32(), start[0], start[1]);
        // One row per class (ids 10..), 3.5 HD apart, all moving east together.
        let row_z = |c: u8| -12.25 + 3.5 * f32::from(c);
        let all = |x: f32, mode: L| (0..CLASSES).map(|c| player(10 + u32::from(c), 1, c, off(x, row_z(c)), loco(mode), vec![], None)).collect::<Vec<_>>();
        let deadline = Instant::now() + Duration::from_secs(240);
        loop {
            host.set_other_players(all(-16., L::Neutral));
            frames += 1;
            host.frame(&mut present)?;
            let (settled, drawn) = host.others_state();
            if host.resident() && settled && drawn[0] == usize::from(CLASSES) {
                break;
            }
            if Instant::now() > deadline {
                return Err(format!("resident {} looks settled {settled} staged {drawn:?} after 240 s", host.resident()));
            }
        }
        println!("STOPS looks staged {:.1} s after {frames} frames", t0.elapsed().as_secs_f32());
        let device = host.device().clone();
        let mut rows = Vec::new();
        let mut failed = 0;
        // (name, moving mode, moving seconds, standing mode, standing seconds, re-move after (s), dump times after the stop)
        let cases: [(&str, L, f32, L, f32, Option<f32>, [f32; 3]); 4] = [
            ("01-run-stop", L::Run, 0.9, L::Neutral, 1.1, None, [0.05, 0.25, 0.5]),
            ("02-run-stop-town", L::Run, 0.9, L::TownNeutral, 1.1, None, [0.05, 0.25, 0.5]),
            ("03-walk-stop", L::Walk, 1.2, L::Neutral, 0.8, None, [0.05, 0.15, 0.4]),
            ("04-interrupt", L::Run, 0.9, L::Neutral, 0.15, Some(0.6), [0.05, 0.2, 0.4]),
        ];
        let speed = |m: L| if m == L::Walk { WALK_HD } else { RUN_HD };
        for (name, moving, run_s, standing, stand_s, again, dumps) in cases {
            let case_at = Instant::now();
            let mut next = 0;
            let mut seen: Vec<std::collections::BTreeSet<String>> = vec![Default::default(); usize::from(CLASSES)];
            let mut after: Vec<String> = vec![String::new(); usize::from(CLASSES)];
            let mut dumped = Vec::new();
            let end = run_s + stand_s + again.unwrap_or(0.);
            let mut x = -16.;
            let mut last = case_at.elapsed().as_secs_f32();
            while case_at.elapsed().as_secs_f32() < end || next < dumps.len() {
                let t = case_at.elapsed().as_secs_f32();
                let dt = t - last;
                last = t;
                let mode = if t < run_s { moving } else if t < run_s + stand_s || again.is_none() { standing } else { moving };
                if mode.moving() {
                    x += speed(mode) * dt;
                }
                host.set_other_players(all(x, mode));
                let due = dumps.get(next).is_some_and(|d| t >= run_s + d);
                if due {
                    grab.borrow_mut().want = true;
                }
                frames += 1;
                host.frame(&mut present)?;
                for c in 0..CLASSES {
                    if let Some((clip, ..)) = host.other_clip(10 + u32::from(c)) {
                        if t >= run_s {
                            seen[usize::from(c)].insert(clip.clone());
                        }
                        after[usize::from(c)] = clip;
                    }
                }
                if due {
                    let path = a.out.join(format!("{name}-{:04}.png", (dumps[next] * 1000.) as u32));
                    match save(&grab, Some(&device), &path) {
                        Ok(()) => dumped.push(path.file_name().unwrap().to_string_lossy().to_string()),
                        Err(e) => println!("STOPS {name}: dump error {e}"),
                    }
                    next += 1;
                }
            }
            let mut ok = true;
            let mut per = Vec::new();
            for c in 0..usize::from(CLASSES) {
                let stops: Vec<&String> = seen[c].iter().filter(|s| s.contains("stop_run")).collect();
                let town = stops.iter().any(|s| s.contains("_town"));
                let good = match name {
                    "01-run-stop" => !stops.is_empty() && !town && after[c].contains("neutral"),
                    // The Druid has no town stop: its field stop plays in town (HYPOTHESIS).
                    "02-run-stop-town" => !stops.is_empty() && (town || c == DRUID) && after[c].contains("townneutral"),
                    "03-walk-stop" => stops.is_empty() && after[c].contains("neutral"),
                    _ => !stops.is_empty() && after[c].contains("run") && !after[c].contains("stop"),
                };
                ok &= good;
                println!("STOPS {name} class {c}: after-stop clips {:?}, last {} {}", seen[c], after[c], if good { "OK" } else { "FAIL" });
                per.push(serde_json::json!({"class": c, "clips": seen[c], "last": after[c], "ok": good}));
            }
            if !ok {
                failed += 1;
            }
            println!("STOPS {name}: {}", if ok { "OK" } else { "FAIL" });
            rows.push(serde_json::json!({"case": name, "classes": per, "dumps": dumped, "ok": ok}));
        }
        let index = serde_json::json!({"seed": a.seed, "level": a.level, "extent": [1920, 1080], "start_hd": start, "frames_total": frames,
            "seconds": t0.elapsed().as_secs_f32(), "cases": rows});
        std::fs::write(a.out.join("index.json"), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
        println!("STOPS done {:.1} s, {} cases, {failed} failed, {frames} frames", t0.elapsed().as_secs_f32(), cases.len());
        let code = if failed == 0 { 0 } else { 2 };
        // Bounded exit (as client-other-players): exit D2R_OTHERS_EXIT_WAIT s (default 8) after `done`.
        let wait = std::env::var("D2R_OTHERS_EXIT_WAIT").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(8.);
        let done_at = Instant::now();
        std::thread::spawn(move || {
            while done_at.elapsed().as_secs_f32() < wait {
                std::thread::sleep(Duration::from_millis(100));
            }
            println!("STOPS exit watchdog {:.1} s after done; exiting {code}", done_at.elapsed().as_secs_f32());
            std::process::exit(code);
        });
        drop(device);
        host.teardown(&mut |what: &str| println!("STOPS teardown {what} at +{:.3} s", done_at.elapsed().as_secs_f32()));
        Ok(code)
    }
}
