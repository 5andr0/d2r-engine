//! clientmap batch: Act I plan windows with no terrain stamp, before and after the Act I zero-stamp
//! build, through the connected client host path (`WorldScene`, as d2r-client opens a waypoint level),
//! headless, one launch.
//!
//!     client-map-windows --root <installed root> --out <dir> --case <seed>:<level>[:<x-z>,<x-z>...] [--case ...]
//!                        [--modes off,on]
//!
//! For each case and mode the world of `<level>` opens with `D2R_ZERO_STAMP_ACT1=0` (`off`, the former
//! refusal) or unset (`on`, the default), waits for residency at the plan start, dumps `start`, then moves the
//! focus to each listed window's centre, waits for residency and dumps it. The worlds reopen in the same process
//! (`WorldScene::close`, as `world_host::reopen_world`). The producer and stamped-window lines (WINDOW VOID,
//! clientmap, rof zero-stamp) go to stdout.
//!
//! Output: `<out>/<seed>-<level>-<mode>-<focus>.png` (1920x1080) and `<out>/index.json`. Exit 0 when every case
//! opened and every dump was written; 2 otherwise.

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    std::process::exit(match imp::run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("client-windows: {e}");
            1
        }
    })
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    eprintln!("client-windows needs Windows and the map-viewer feature");
    std::process::exit(1);
}

#[cfg(all(windows, feature = "map-viewer"))]
mod imp {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use d2r_render::world_frame::{LocalHero, WorldFrameHost, WorldOpenOptions};
    use d2r_render::world_host::client::WorldScene;

    const SWITCH: &str = "D2R_ZERO_STAMP_ACT1";
    /// Residency wait per focus; a focus that stays non-resident is dumped anyway and marked.
    const FOCUS_WAIT: Duration = Duration::from_secs(30);
    const SETTLE: Duration = Duration::from_millis(600);

    struct Case {
        seed: u32,
        level: String,
        windows: Vec<[i64; 2]>,
    }

    struct Args {
        root: PathBuf,
        out: PathBuf,
        cases: Vec<Case>,
        modes: Vec<String>,
    }

    fn args() -> Result<Args, String> {
        let mut a = Args { root: ".".into(), out: "client-windows".into(), cases: vec![], modes: vec!["off".into(), "on".into()] };
        let mut it = std::env::args().skip(1);
        while let Some(k) = it.next() {
            let mut v = || it.next().ok_or(format!("{k} needs a value"));
            match k.as_str() {
                "--root" => a.root = v()?.into(),
                "--out" => a.out = v()?.into(),
                "--modes" => a.modes = v()?.split(',').map(str::to_owned).collect(),
                "--case" => {
                    let s = v()?;
                    let mut p = s.splitn(3, ':');
                    let seed = p.next().unwrap_or_default().parse().map_err(|e| format!("--case seed: {e}"))?;
                    let level = p.next().ok_or("--case <seed>:<level>")?.to_owned();
                    let windows = p
                        .next()
                        .unwrap_or_default()
                        .split(',')
                        .filter(|w| !w.is_empty())
                        .map(|w| {
                            let (x, z) = w.split_once('-').ok_or(format!("--case window {w}: x-z"))?;
                            Ok([x.parse().map_err(|e| format!("{w}: {e}"))?, z.parse().map_err(|e| format!("{w}: {e}"))?])
                        })
                        .collect::<Result<Vec<_>, String>>()?;
                    a.cases.push(Case { seed, level, windows });
                }
                other => return Err(format!("unknown argument {other}")),
            }
        }
        if a.cases.is_empty() {
            return Err("at least one --case <seed>:<level>[:<x-z>,...]".into());
        }
        if a.modes.iter().any(|m| m != "off" && m != "on") {
            return Err("--modes: off,on".into());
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
                label: Some("client-windows readback"),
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

    fn save(grab: &RefCell<Grab>, device: &wgpu::Device, path: &Path) -> Result<(), String> {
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

    /// Focus on `plan_xz` (plan HD), wait for residency (bounded), settle and dump. Returns (resident, wait s).
    fn look(host: &mut WorldScene, present: &mut Present<'_>, grab: &Rc<RefCell<Grab>>, plan_xz: [f32; 2], path: &Path) -> Result<(bool, f32), String> {
        let act = host.plan_to_act_hd(plan_xz);
        host.set_focus(act);
        host.set_local_hero(Some(LocalHero { player: 1, class: 1, ground_hd: act }));
        let t = Instant::now();
        // One frame first: residency is a property of a completed frame at this focus.
        host.frame(present)?;
        while !host.resident() && t.elapsed() < FOCUS_WAIT {
            host.frame(present)?;
        }
        let (resident, waited) = (host.resident(), t.elapsed().as_secs_f32());
        let s = Instant::now();
        while s.elapsed() < SETTLE {
            host.frame(present)?;
        }
        grab.borrow_mut().want = true;
        host.frame(present)?;
        let device = host.device().clone();
        save(grab, &device, path)?;
        Ok((resident, waited))
    }

    pub fn run() -> Result<i32, String> {
        let a = args()?;
        std::fs::create_dir_all(&a.out).map_err(|e| e.to_string())?;
        let t0 = Instant::now();
        let grab = Rc::new(RefCell::new(Grab::default()));
        let mut present = present_into(grab.clone());
        let mut rows = vec![];
        let mut failed = 0;
        for case in &a.cases {
            for mode in &a.modes {
                // The producer reads the switch per window (window_producer `zero_stamp_gate`); set before the open.
                // SAFETY: single-threaded here; the producer threads of the previous world are closed.
                unsafe {
                    if mode == "off" { std::env::set_var(SWITCH, "0") } else { std::env::remove_var(SWITCH) }
                }
                let tag = format!("{}-{}-{mode}", case.seed, case.level.replace('+', "_"));
                println!("WINDOWS open {tag} at {:.1} s ({SWITCH}={})", t0.elapsed().as_secs_f32(), if mode == "off" { "0" } else { "unset" });
                let opened = Instant::now();
                let mut host = match WorldScene::open(WorldOpenOptions {
                    root: a.root.clone(),
                    extent: [1920, 1080],
                    backend: "dx12".into(),
                    seed: case.seed,
                    level: case.level.clone(),
                    difficulty: "0".into(),
                }) {
                    Ok(h) => h,
                    Err(e) => {
                        println!("WINDOWS {tag}: open refused: {e}");
                        failed += 1;
                        rows.push(serde_json::json!({"case": tag, "error": e}));
                        continue;
                    }
                };
                let start = d2r_render::world_host::generated::plan_start().ok_or("no plan start")?;
                let mut focuses = vec![("start".to_string(), start)];
                for w in &case.windows {
                    focuses.push((format!("w{}-{}", w[0], w[1]), [(w[0] as f32 + 8.) * 10., (w[1] as f32 + 8.) * 10.]));
                }
                let mut dumps = vec![];
                for (name, xz) in focuses {
                    let path = a.out.join(format!("{tag}-{name}.png"));
                    match look(&mut host, &mut present, &grab, xz, &path) {
                        Ok((resident, waited)) => {
                            println!("WINDOWS {tag} {name} plan HD [{:.0}, {:.0}]: resident {resident} after {waited:.1} s -> {}", xz[0], xz[1], path.display());
                            dumps.push(serde_json::json!({"focus": name, "plan_hd": xz, "resident": resident, "wait_s": waited, "file": path.file_name().unwrap().to_string_lossy()}));
                        }
                        Err(e) => {
                            println!("WINDOWS {tag} {name}: dump failed: {e}");
                            failed += 1;
                            dumps.push(serde_json::json!({"focus": name, "error": e}));
                        }
                    }
                }
                rows.push(serde_json::json!({"case": tag, "seed": case.seed, "level": case.level, "mode": mode, "open_s": opened.elapsed().as_secs_f32(), "dumps": dumps}));
                let tc = Instant::now();
                host.close()?;
                println!("WINDOWS closed {tag} in {:.1} s", tc.elapsed().as_secs_f32());
            }
        }
        let index = serde_json::json!({"extent": [1920, 1080], "seconds": t0.elapsed().as_secs_f32(), "cases": rows});
        std::fs::write(a.out.join("index.json"), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
        println!("WINDOWS done {:.1} s, {failed} failed", t0.elapsed().as_secs_f32());
        Ok(if failed == 0 { 0 } else { 2 })
    }
}
