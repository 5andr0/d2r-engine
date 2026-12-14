//! 1209 order 3: ambient effects without an owner that read the camera (`view.*`), with and without
//! the host view (`D2R_AMBIENT_FX_VIEW`, `map_particles::native_particles::ambient_view`), through the connected
//! client host path (`WorldScene`, as d2r-client opens a waypoint level), headless, one launch.
//!
//!     client-ambient --root <installed root> --out <dir> --case <seed>:<level>[:<max>[:<x-z>,...]] [--case ...]
//!                        [--modes off,on] [--sweep <r1>,<r2>]
//!
//! For each case and mode the world of `<level>` opens with the switch forced off (`off`, the probe camera) or on
//! (`on`, the default), waits for residency at the plan start and dumps `start-a` and `start-b` (1.5 s apart, the
//! noise floor). In the first mode of a case it then picks up to `<max>` focus points (default 3): for each program
//! that reads the camera rotation among the started ownerless readers (`native_particles::ambient_log_rows`; with
//! `--sweep`, after visiting 8 points on each ring around the start), the instance nearest to the start, in
//! order of distance, skipping points within `COVERED` of a point already chosen. Listed `<x-z>` (plan HD) come
//! first. The other modes reuse the same points. Each focus dumps `<name>-a` and `<name>-b`. The worlds reopen in
//! the same process (`WorldScene::close`).
//!
//! Output: `<out>/<seed>-<level>-<mode>-<focus>-<a|b>.png` (1920x1080) and `<out>/index.json` (the dumps and the
//! ownerless readers per case: program, count, nearest position). Exit 0 when every case opened and every dump was
//! written; 2 otherwise.

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    std::process::exit(match imp::run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("client-ambient: {e}");
            1
        }
    })
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    eprintln!("client-ambient needs Windows and the map-viewer feature");
    std::process::exit(1);
}

#[cfg(all(windows, feature = "map-viewer"))]
mod imp {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use d2r_render::map_particles::native_particles as nat;
    use d2r_render::world_frame::{LocalHero, WorldFrameHost, WorldOpenOptions};
    use d2r_render::world_host::client::WorldScene;

    /// Residency wait per focus; a focus that stays non-resident is dumped anyway and marked.
    const FOCUS_WAIT: Duration = Duration::from_secs(30);
    /// Effects of newly resident windows start and grow before the first dump (harness timing).
    const SETTLE: Duration = Duration::from_millis(3000);
    /// Second dump of a focus, for the frame-to-frame noise floor.
    const GAP: Duration = Duration::from_millis(1500);
    /// A reader nearer than this (plan HD) to a chosen point is in that point's frame (harness choice).
    const COVERED: f32 = 140.0;
    /// Frames held at each sweep point after residency, so late-packed programs (late_fx) start (harness timing).
    const SWEEP_HOLD: Duration = Duration::from_millis(1200);

    struct Case {
        seed: u32,
        level: String,
        max: usize,
        points: Vec<[f32; 2]>,
    }

    struct Args {
        root: PathBuf,
        out: PathBuf,
        cases: Vec<Case>,
        modes: Vec<String>,
        /// Sweep radii (plan HD): in the first mode of a case, 8 points on each ring around the start are visited
        /// (residency, no dump) so their windows start their effects before the focus points are chosen.
        sweep: Vec<f32>,
    }

    fn args() -> Result<Args, String> {
        let mut a = Args { root: ".".into(), out: "client-ambient".into(), cases: vec![], modes: vec!["off".into(), "on".into()], sweep: vec![] };
        let mut it = std::env::args().skip(1);
        while let Some(k) = it.next() {
            let mut v = || it.next().ok_or(format!("{k} needs a value"));
            match k.as_str() {
                "--root" => a.root = v()?.into(),
                "--out" => a.out = v()?.into(),
                "--modes" => a.modes = v()?.split(',').map(str::to_owned).collect(),
                "--sweep" => a.sweep = v()?.split(',').filter(|r| !r.is_empty()).map(|r| r.parse::<f32>().map_err(|e| format!("--sweep {r}: {e}"))).collect::<Result<_, _>>()?,
                "--case" => {
                    let s = v()?;
                    let mut p = s.splitn(4, ':');
                    let seed = p.next().unwrap_or_default().parse().map_err(|e| format!("--case seed: {e}"))?;
                    let level = p.next().ok_or("--case <seed>:<level>")?.to_owned();
                    let max = p.next().filter(|m| !m.is_empty()).map_or(Ok(3), str::parse).map_err(|e| format!("--case max: {e}"))?;
                    let points = p
                        .next()
                        .unwrap_or_default()
                        .split(',')
                        .filter(|w| !w.is_empty())
                        .map(|w| {
                            let (x, z) = w.split_once('_').ok_or(format!("--case point {w}: x_z"))?;
                            Ok([x.parse().map_err(|e| format!("{w}: {e}"))?, z.parse().map_err(|e| format!("{w}: {e}"))?])
                        })
                        .collect::<Result<Vec<_>, String>>()?;
                    a.cases.push(Case { seed, level, max, points });
                }
                other => return Err(format!("unknown argument {other}")),
            }
        }
        if a.cases.is_empty() {
            return Err("at least one --case <seed>:<level>[:<max>[:<x_z>,...]]".into());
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
                label: Some("client-ambient readback"),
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

    fn dump(host: &mut WorldScene, present: &mut Present<'_>, grab: &Rc<RefCell<Grab>>, path: &Path) -> Result<(), String> {
        grab.borrow_mut().want = true;
        host.frame(present)?;
        let device = host.device().clone();
        save(grab, &device, path)
    }

    fn frames_for(host: &mut WorldScene, present: &mut Present<'_>, d: Duration) -> Result<(), String> {
        let s = Instant::now();
        while s.elapsed() < d {
            host.frame(present)?;
        }
        Ok(())
    }

    /// Focus on `plan_xz` (plan HD), wait for residency (bounded), settle, dump `a`, wait `GAP`, dump `b`.
    fn look(host: &mut WorldScene, present: &mut Present<'_>, grab: &Rc<RefCell<Grab>>, plan_xz: [f32; 2], stem: &str) -> Result<(bool, f32), String> {
        let act = host.plan_to_act_hd(plan_xz);
        host.set_focus(act);
        host.set_local_hero(Some(LocalHero { player: 1, class: 1, ground_hd: act }));
        let t = Instant::now();
        host.frame(present)?;
        while !host.resident() && t.elapsed() < FOCUS_WAIT {
            host.frame(present)?;
        }
        let (resident, waited) = (host.resident(), t.elapsed().as_secs_f32());
        frames_for(host, present, SETTLE)?;
        dump(host, present, grab, &PathBuf::from(format!("{stem}-a.png")))?;
        frames_for(host, present, GAP)?;
        dump(host, present, grab, &PathBuf::from(format!("{stem}-b.png")))?;
        Ok((resident, waited))
    }

    fn program(key: &str) -> String {
        let k = key.replace('\\', "/").to_ascii_lowercase();
        k.rsplit('/').next().unwrap_or(&k).trim_end_matches(".particles").to_owned()
    }

    /// Per program: count and the instance nearest to `from` (plan HD x, y, z).
    /// Per program: count, the instance nearest to `from` (plan HD x, y, z), its distance and whether the program
    /// reads the camera rotation (`view.direction` / `view.axis*`; `view.position` alone was already correct).
    fn readers(rows: &[(String, [f32; 3], bool)], from: [f32; 2]) -> BTreeMap<String, (usize, [f32; 3], f32, bool)> {
        let mut m: BTreeMap<String, (usize, [f32; 3], f32, bool)> = BTreeMap::new();
        for (key, p, basis) in rows {
            let d = ((p[0] - from[0]).powi(2) + (p[2] - from[1]).powi(2)).sqrt();
            let e = m.entry(program(key)).or_insert((0, *p, d, *basis));
            e.0 += 1;
            if d < e.2 {
                e.1 = *p;
                e.2 = d;
            }
        }
        m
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
            let mut chosen: Option<Vec<(String, [f32; 2])>> = None;
            for mode in &a.modes {
                nat::set_ambient_view_override(Some(mode == "on"));
                nat::ambient_log(true);
                let tag = format!("{}-{}-{mode}", case.seed, case.level.replace('+', "_"));
                println!("AMBIENT open {tag} at {:.1} s", t0.elapsed().as_secs_f32());
                let opened = Instant::now();
                let mut host = match WorldScene::open(WorldOpenOptions { root: a.root.clone(), extent: [1920, 1080], backend: "dx12".into(), seed: case.seed, level: case.level.clone(), difficulty: "0".into() }) {
                    Ok(h) => h,
                    Err(e) => {
                        println!("AMBIENT {tag}: open refused: {e}");
                        failed += 1;
                        rows.push(serde_json::json!({"case": tag, "error": e}));
                        break;
                    }
                };
                let start = d2r_render::world_host::generated::plan_start().ok_or("no plan start")?;
                let mut dumps = vec![];
                let visit = |host: &mut WorldScene, present: &mut Present<'_>, name: &str, xz: [f32; 2], dumps: &mut Vec<serde_json::Value>, failed: &mut i32| {
                    let stem = a.out.join(format!("{tag}-{name}")).to_string_lossy().into_owned();
                    match look(host, present, &grab, xz, &stem) {
                        Ok((resident, waited)) => {
                            println!("AMBIENT {tag} {name} plan HD [{:.0}, {:.0}]: resident {resident} after {waited:.1} s", xz[0], xz[1]);
                            dumps.push(serde_json::json!({"focus": name, "plan_hd": xz, "resident": resident, "wait_s": waited}));
                        }
                        Err(e) => {
                            println!("AMBIENT {tag} {name}: dump failed: {e}");
                            *failed += 1;
                            dumps.push(serde_json::json!({"focus": name, "error": e}));
                        }
                    }
                };
                visit(&mut host, &mut present, "start", start, &mut dumps, &mut failed);
                if chosen.is_none() {
                    for r in &a.sweep {
                        for i in 0..8 {
                            let t = i as f32 * std::f32::consts::FRAC_PI_4;
                            let xz = [start[0] + r * t.cos(), start[1] + r * t.sin()];
                            let act = host.plan_to_act_hd(xz);
                            host.set_focus(act);
                            host.set_local_hero(Some(LocalHero { player: 1, class: 1, ground_hd: act }));
                            let w = Instant::now();
                            host.frame(&mut present)?;
                            while !host.resident() && w.elapsed() < Duration::from_secs(5) {
                                host.frame(&mut present)?;
                            }
                            frames_for(&mut host, &mut present, SWEEP_HOLD)?;
                        }
                    }
                }
                let seen = readers(&nat::ambient_log_rows(), start);
                if chosen.is_none() {
                    let mut pts: Vec<(String, [f32; 2])> = case.points.iter().enumerate().map(|(i, p)| (format!("p{i}"), *p)).collect();
                    // Only programs that read the camera rotation can differ between the modes.
                    let mut cands: Vec<(&String, &(usize, [f32; 3], f32, bool))> = seen.iter().filter(|c| c.1.3).collect();
                    cands.sort_by(|x, y| x.1.2.total_cmp(&y.1.2));
                    let mut taken: Vec<[f32; 2]> = vec![start];
                    taken.extend(pts.iter().map(|p| p.1));
                    for (prog, (_, p, _, _)) in cands {
                        if pts.len() >= case.max + case.points.len() {
                            break;
                        }
                        let xz = [p[0], p[2]];
                        if taken.iter().any(|t| ((t[0] - xz[0]).powi(2) + (t[1] - xz[1]).powi(2)).sqrt() < COVERED) {
                            continue;
                        }
                        taken.push(xz);
                        pts.push((prog.clone(), xz));
                    }
                    chosen = Some(pts);
                }
                for (name, xz) in chosen.clone().unwrap_or_default() {
                    visit(&mut host, &mut present, &name, xz, &mut dumps, &mut failed);
                }
                let all = readers(&nat::ambient_log_rows(), start);
                for (prog, (n, p, d, basis)) in &all {
                    let kind = if *basis { "rotation" } else { "position only" };
                    println!("AMBIENT {tag} reader {prog} ({kind}) x{n} nearest [{:.0}, {:.0}, {:.0}] at {d:.0} from start", p[0], p[1], p[2]);
                }
                let readers_json: Vec<_> = all.iter().map(|(prog, (n, p, d, basis))| serde_json::json!({"program": prog, "count": n, "nearest": p, "from_start": d, "reads_rotation": basis})).collect();
                rows.push(serde_json::json!({"case": tag, "seed": case.seed, "level": case.level, "mode": mode, "start": start, "open_s": opened.elapsed().as_secs_f32(), "dumps": dumps, "readers": readers_json}));
                nat::ambient_log(false);
                let tc = Instant::now();
                host.close()?;
                println!("AMBIENT closed {tag} in {:.1} s", tc.elapsed().as_secs_f32());
                let index = serde_json::json!({"extent": [1920, 1080], "seconds": t0.elapsed().as_secs_f32(), "cases": rows, "complete": false});
                let _ = std::fs::write(a.out.join("progress.json"), serde_json::to_vec_pretty(&index).unwrap());
            }
        }
        nat::set_ambient_view_override(None);
        let index = serde_json::json!({"extent": [1920, 1080], "seconds": t0.elapsed().as_secs_f32(), "cases": rows, "complete": true});
        std::fs::write(a.out.join("index.json"), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
        println!("AMBIENT done {:.1} s, {failed} failed", t0.elapsed().as_secs_f32());
        Ok(if failed == 0 { 0 } else { 2 })
    }
}
