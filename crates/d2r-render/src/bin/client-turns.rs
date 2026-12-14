//! clientmove sheet: the classic turn law (`heading64::Turn`) on a drawn hero, headless, one launch.
//!
//! Opens `WorldScene` as d2r-client does, hands the world one other player (Necromancer, bare, hth) and steps
//! the frames at a fixed 1/60 s (the user capture's frame rate):
//!
//! | case | run | then |
//! |---|---|---|
//! | 01-turn8 | east (heading 56) 1 s | 8 steps (45 degrees) to heading 0: the law steps +1 per 25 Hz frame, 0.32 s |
//! | 02-turn32 | east 1 s | west (heading 24, a reversal): the law steps -8 per frame, 0.16 s |
//!
//! Records the drawn yaw of every frame and dumps 1920x1080 frames at fixed frame offsets after the turn. The
//! 180-degree turn clips stay as configured (`D2R_LOCO_TURN`, off by default). Exit 0 when both turns end in time
//! with the law's intermediate steps, 2 otherwise.
//!
//!     client-turns --root <installed root> --out <dir> [--seed N] [--level 1]

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    std::process::exit(match imp::run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("client-turns: {e}");
            1
        }
    })
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    eprintln!("client-turns needs Windows and the map-viewer feature");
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

    /// Run ground speed (HD/s; WalkVelocity 6, run at percent 150, `client-walk` note).
    const RUN_HD: f32 = 28.125;
    /// playerclass.txt row of the Necromancer (the user capture's hero class).
    const CLASS: u8 = 2;
    /// The capture's frame time.
    const DT: f32 = 1. / 60.;

    struct Args {
        root: PathBuf,
        out: PathBuf,
        seed: u32,
        level: String,
        at: [f32; 2],
    }

    fn args() -> Result<Args, String> {
        let mut a = Args { root: ".".into(), out: "client-turns".into(), seed: 0x1300, level: "1".into(), at: [-24.0, 24.0] };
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
                label: Some("client-turns readback"),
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

    fn me(at: [f32; 2], mode: L) -> Vec<OtherPlayer> {
        vec![OtherPlayer { id: 10, generation: 1, class: CLASS, ground_hd: at, pose: OtherPlayerPose::Loco(HeroMotion { mode, rate: 1. }), worn: vec![], corpse_of: None }]
    }

    pub fn run() -> Result<i32, String> {
        let a = args()?;
        let t0 = Instant::now();
        std::fs::create_dir_all(&a.out).map_err(|e| e.to_string())?;
        let mut early = d2r_render::world_host::others::Others::new(a.root.clone());
        early.prewarm(CLASS, &[]);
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
        host.set_focus(start);
        host.set_local_hero(Some(LocalHero { player: 1, class: 1, ground_hd: [start[0], start[1] - 12.] }));
        host.install_others(early);
        println!("TURNS open level {} {:.1} s, start HD [{:.1}, {:.1}], law {}", a.level, t0.elapsed().as_secs_f32(), start[0], start[1], d2r_render::heading64::turn_on());
        let begin = [start[0] - 16., start[1]];
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            host.set_other_players(me(begin, L::Neutral));
            frames += 1;
            host.frame(&mut present)?;
            let (settled, drawn) = host.others_state();
            if host.resident() && settled && drawn[0] == 1 {
                break;
            }
            if Instant::now() > deadline {
                return Err(format!("resident {} looks settled {settled} staged {drawn:?} after 120 s", host.resident()));
            }
        }
        println!("TURNS looks staged {:.1} s after {frames} frames", t0.elapsed().as_secs_f32());
        let device = host.device().clone();
        host.set_fixed_dt(Some(DT));
        let diag = d2r_render::map_actor::heading_direction(0.);
        let len = diag[0].hypot(diag[2]);
        // (name, travel after the turn, dump frames after the turn, the turn must end by (s), law steps drawn)
        let cases: [(&str, [f32; 2], &[u32], f32, usize); 2] = [
            ("01-turn8", [diag[0] / len, diag[2] / len], &[0, 3, 6, 9, 12, 15, 18, 21, 24], 0.32 + 0.04 + DT, 8),
            ("02-turn32", [-1., 0.], &[0, 2, 4, 6, 8, 10, 12], 0.16 + 0.04 + DT, 4),
        ];
        let mut rows = Vec::new();
        let mut failed = 0;
        for (name, travel, dumps, limit, steps) in cases {
            let mut pos = begin;
            for _ in 0..60 {
                pos[0] += RUN_HD * DT;
                host.set_other_players(me(pos, L::Run));
                frames += 1;
                host.frame(&mut present)?;
            }
            let before = host.other_clip(10).map(|c| c.4);
            let mut yaws = Vec::new();
            let mut clips = Vec::new();
            let mut dumped = Vec::new();
            for f in 0..=40u32 {
                pos = [pos[0] + travel[0] * RUN_HD * DT, pos[1] + travel[1] * RUN_HD * DT];
                let due = dumps.contains(&f);
                if due {
                    grab.borrow_mut().want = true;
                }
                host.set_other_players(me(pos, L::Run));
                frames += 1;
                host.frame(&mut present)?;
                let c = host.other_clip(10);
                yaws.push(c.as_ref().map(|c| c.4));
                clips.push(c.map(|c| c.0).unwrap_or_default());
                if due {
                    let path = a.out.join(format!("{name}-f{f:02}.png"));
                    match save(&grab, Some(&device), &path) {
                        Ok(()) => dumped.push(path.file_name().unwrap().to_string_lossy().to_string()),
                        Err(e) => println!("TURNS {name}: dump error {e}"),
                    }
                }
            }
            let ys: Vec<f32> = yaws.iter().map(|y| y.unwrap_or(f32::NAN)).collect();
            let last = *ys.last().unwrap();
            let end = ys.iter().position(|y| (y - last).abs() < 1e-4).map(|i| i + 1);
            let mut changes = 0;
            let mut prev = before.unwrap_or(f32::NAN);
            for y in &ys[..end.unwrap_or(0)] {
                if (y - prev).abs() > 1e-4 {
                    changes += 1;
                }
                prev = *y;
            }
            let end_s = end.map(|e| e as f32 * DT);
            let ok = before.is_some() && end_s.is_some_and(|s| s <= limit) && changes >= steps;
            if !ok {
                failed += 1;
            }
            let deg: Vec<f32> = ys.iter().map(|y| y.to_degrees()).collect();
            println!("TURNS {name}: yaw before {:?} deg, ends after {:?} s ({changes} steps drawn), limit {limit:.3} s: {}", before.map(f32::to_degrees), end_s, if ok { "OK" } else { "FAIL" });
            println!("TURNS {name}: yaw per frame {deg:?}");
            rows.push(serde_json::json!({"case": name, "yaw_before_deg": before.map(f32::to_degrees), "yaw_deg": deg, "clips": clips, "end_s": end_s,
                "steps_drawn": changes, "limit_s": limit, "dumps": dumped, "ok": ok}));
            // stand still before the next case (the law ends; the jump back to the start is one frame)
            for _ in 0..20 {
                host.set_other_players(me(pos, L::Neutral));
                frames += 1;
                host.frame(&mut present)?;
            }
        }
        host.set_fixed_dt(None);
        let index = serde_json::json!({"seed": a.seed, "level": a.level, "extent": [1920, 1080], "start_hd": start, "frames_total": frames, "dt": DT,
            "law": d2r_render::heading64::turn_on(), "seconds": t0.elapsed().as_secs_f32(), "cases": rows});
        std::fs::write(a.out.join("index.json"), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
        println!("TURNS done {:.1} s, {} cases, {failed} failed, {frames} frames", t0.elapsed().as_secs_f32(), cases.len());
        let code = if failed == 0 { 0 } else { 2 };
        // Bounded exit (as client-stops): exit D2R_OTHERS_EXIT_WAIT s (default 8) after `done`.
        let wait = std::env::var("D2R_OTHERS_EXIT_WAIT").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(8.);
        let done_at = Instant::now();
        std::thread::spawn(move || {
            while done_at.elapsed().as_secs_f32() < wait {
                std::thread::sleep(Duration::from_millis(100));
            }
            println!("TURNS exit watchdog {:.1} s after done; exiting {code}", done_at.elapsed().as_secs_f32());
            std::process::exit(code);
        });
        drop(device);
        host.teardown(&mut |what: &str| println!("TURNS teardown {what} at +{:.3} s", done_at.elapsed().as_secs_f32()));
        Ok(code)
    }
}
