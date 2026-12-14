//! grassloop batch: grass and Clutter sway continuity, headless, one launch per level.
//!
//! The user's ZIP 47 report: "the grass animation does not loop smoothly: it keeps snapping back to its start". The
//! sway is the original grass placement CS / Clutter VS with CB10 row 2.w = the frame clock and CB10 rows 55/57 = the
//! wind (docs/SOURCE_GRASS_RUNTIME.md). This batch opens `WorldScene` as d2r-client does, with a fixed frame step
//! (`set_fixed_dt`, which also drives the frame clock, see `client`), lets the hero stand, then moves it along
//! `--dir` at `--speed` HD/s across window boundaries, and saves every frame. Frame-to-frame continuity is judged by a
//! script over the saved frames (an isolated frame that differs from both neighbours while they agree is a jump).
//!
//!     client-grass --root <installed root> --out <dir> [--seed N] [--level 1] [--at x,z] [--dir x,z]
//!                      [--stand 60] [--walk 300] [--speed 56] [--scale 2]
//!
//! Output: `<out>/f-<frame>.png` (1920x1080 / `--scale`, box filtered), every 60th frame also full size as
//! `<out>/full-<frame>.png`, and `<out>/index.json` (per frame: phase, hero act HD, frame clock).
//! With `D2R_GRASS_TRACE=1` the renderer logs one `grass trace` line per frame (host window, ring copies,
//! Clutter domain, the clock written).

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    let code = match imp::run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("client-grass: {e}");
            1
        }
    };
    d2r_render::batch_exit::finish("GRASS", code)
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    eprintln!("client-grass needs Windows and the map-viewer feature");
    std::process::exit(1);
}

#[cfg(all(windows, feature = "map-viewer"))]
mod imp {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use d2r_render::locomotion::{HeroMotion, Locomotion as L};
    use d2r_render::world_frame::{LocalHero, PlayerCast, WorldFrameHost, WorldOpenOptions};
    use d2r_render::world_host::client::WorldScene;

    const DT: f32 = 1. / 30.;

    struct Args {
        root: PathBuf,
        out: PathBuf,
        seed: u32,
        level: String,
        at: [f32; 2],
        dir: [f32; 2],
        stand: u32,
        walk: u32,
        speed: f32,
        scale: u32,
    }

    fn pair(v: &str, k: &str) -> Result<[f32; 2], String> {
        let v: Vec<f32> = v.split(',').map(|s| s.trim().parse::<f32>().map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
        Ok([*v.first().ok_or(format!("{k} x,z"))?, *v.get(1).ok_or(format!("{k} x,z"))?])
    }

    fn args() -> Result<Args, String> {
        let mut a = Args { root: ".".into(), out: "client-grass".into(), seed: 1_014_991_838, level: "1".into(), at: [-24.0, 24.0], dir: [1.0, 0.0], stand: 60, walk: 300, speed: 56., scale: 2 };
        let mut it = std::env::args().skip(1);
        while let Some(k) = it.next() {
            let mut v = || it.next().ok_or(format!("{k} needs a value"));
            match k.as_str() {
                "--root" => a.root = v()?.into(),
                "--out" => a.out = v()?.into(),
                "--seed" => a.seed = v()?.parse().map_err(|e| format!("--seed: {e}"))?,
                "--level" => a.level = v()?,
                "--at" => a.at = pair(&v()?, "--at")?,
                "--dir" => a.dir = pair(&v()?, "--dir")?,
                "--stand" => a.stand = v()?.parse().map_err(|e| format!("--stand: {e}"))?,
                "--walk" => a.walk = v()?.parse().map_err(|e| format!("--walk: {e}"))?,
                "--speed" => a.speed = v()?.parse().map_err(|e| format!("--speed: {e}"))?,
                "--scale" => a.scale = v()?.parse::<u32>().map_err(|e| format!("--scale: {e}"))?.max(1),
                _ => return Err(format!("unknown option {k}")),
            }
        }
        Ok(a)
    }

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
                label: Some("client-grass readback"),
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

    /// Reads back the last presented frame as RGB (width, height, bytes).
    fn read(grab: &RefCell<Grab>, device: &wgpu::Device) -> Result<(u32, u32, Vec<u8>), String> {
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
            let _ = device.poll(wgpu::PollType::Poll);
            match rx.try_recv() {
                Ok(r) => {
                    r.map_err(|e| e.to_string())?;
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(1)),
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
        Ok((w, h, rgb))
    }

    fn write_png(path: &Path, w: u32, h: u32, rgb: &[u8]) -> Result<(), String> {
        let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        enc.write_header().and_then(|mut wr| wr.write_image_data(rgb)).map_err(|e| e.to_string())
    }

    /// Box filter by `s` (no resampling phase, so frame differences stay comparable).
    fn shrink(w: u32, h: u32, rgb: &[u8], s: u32) -> (u32, u32, Vec<u8>) {
        if s <= 1 {
            return (w, h, rgb.to_vec());
        }
        let (ow, oh) = (w / s, h / s);
        let mut out = vec![0u8; (ow * oh * 3) as usize];
        for y in 0..oh {
            for x in 0..ow {
                for c in 0..3 {
                    let mut sum = 0u32;
                    for dy in 0..s {
                        for dx in 0..s {
                            sum += u32::from(rgb[(((y * s + dy) * w + x * s + dx) * 3 + c) as usize]);
                        }
                    }
                    out[((y * ow + x) * 3 + c) as usize] = (sum / (s * s)) as u8;
                }
            }
        }
        (ow, oh, out)
    }

    pub fn run() -> Result<i32, String> {
        let a = args()?;
        std::fs::create_dir_all(&a.out).map_err(|e| e.to_string())?;
        let t0 = Instant::now();
        let grab = Rc::new(RefCell::new(Grab::default()));
        let mut present = present_into(grab.clone());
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
        let place = |host: &mut WorldScene, at: [f32; 2]| {
            host.set_focus(at);
            host.set_local_hero(Some(LocalHero { player: 1, class: 1, ground_hd: at }));
        };
        place(&mut host, start);
        println!("GRASS open level {} {:.1} s, start HD [{:.1}, {:.1}]", a.level, t0.elapsed().as_secs_f32(), start[0], start[1]);
        let deadline = Instant::now() + Duration::from_secs(240);
        while !host.resident() {
            host.frame(&mut present)?;
            if Instant::now() > deadline {
                return Err("the world did not become resident in 240 s".into());
            }
        }
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            host.frame(&mut present)?;
            match host.player_cast(PlayerCast { skill: u32::MAX, target_xz: start }) {
                Ok(()) => break,
                Err(e) if e.contains("loading") && Instant::now() < deadline => {}
                Err(e) => return Err(format!("avatar: {e}")),
            }
        }
        // settle: the start windows' grass and Clutter bind over a few frames
        for _ in 0..90 {
            place(&mut host, start);
            host.frame(&mut present)?;
        }
        println!("GRASS ready {:.1} s", t0.elapsed().as_secs_f32());
        let device = host.device().clone();
        let len = a.dir[0].hypot(a.dir[1]).max(1e-6);
        let dir = [a.dir[0] / len, a.dir[1] / len];
        host.set_fixed_dt(Some(DT));
        let mut rows = Vec::new();
        let mut at = start;
        for i in 0..a.stand + a.walk {
            let walking = i >= a.stand;
            if walking {
                at = [at[0] + dir[0] * a.speed * DT, at[1] + dir[1] * a.speed * DT];
            }
            place(&mut host, at);
            host.set_local_motion(Some(HeroMotion { mode: if walking { L::Run } else { L::TownNeutral }, rate: 1. }));
            grab.borrow_mut().want = true;
            host.frame(&mut present)?;
            let (w, h, rgb) = read(&grab, &device)?;
            if i % 60 == 0 {
                write_png(&a.out.join(format!("full-{i:04}.png")), w, h, &rgb)?;
            }
            let (sw, sh, small) = shrink(w, h, &rgb, a.scale);
            write_png(&a.out.join(format!("f-{i:04}.png")), sw, sh, &small)?;
            rows.push(serde_json::json!({"frame": i, "phase": if walking { "walk" } else { "stand" }, "hero_act_hd": at, "clock_s": (i + 1) as f32 * DT}));
        }
        host.set_fixed_dt(None);
        let index = serde_json::json!({"seed": a.seed, "level": a.level, "extent": [1920, 1080], "scale": a.scale, "start_hd": start, "dir": dir,
            "speed_hd_per_s": a.speed, "frame_dt": DT, "stand": a.stand, "walk": a.walk, "seconds": t0.elapsed().as_secs_f32(), "frames": rows});
        std::fs::write(a.out.join("index.json"), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
        println!("GRASS done {:.1} s, {} frames", t0.elapsed().as_secs_f32(), a.stand + a.walk);
        std::mem::forget(host);
        Ok(0)
    }
}
