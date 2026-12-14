//! clientmove batch: the connected local hero's walk / run / neutral clips and their foot slide, headless, one
//! launch.
//!
//! Opens `WorldScene` as d2r-client does, sends the Sorceress class, waits for the avatar, then plays each case
//! through `set_local_motion` (the mode and clip rate d2r-client's `play::movement::locomotion` hands the world
//! frame) while moving the hero along +x / -x at the case's ground speed, as the window's predicted path does. Each
//! frame records the avatar's ground-contact joint world positions (`locomotion::contact_joints`); a planted foot (the lower 15% of its height range in the
//! case) keeps its ground position only when the clip's stride matches the ground speed. Dumps three frames per case.
//!
//!     client-walk --root <installed root> --out <dir> [--seed N] [--level 1] [--seconds 2.4]
//!
//! Speeds (d2r-client `locomotion` module note; D2MOO Units.cpp, public legacy-code reconstruction):
//! path velocity = velocity percent x (WalkVelocity << 8) / 100, ground = path / 4096 x 25 subtiles/s
//! x 2 HD per subtile, rate = path / 256 / (RN ? RunVelocity : WalkVelocity). Sorceress Walk 6, Run 9.
//!
//! `--sequence`: the capture comparison (NET.client-walk-run-anim) instead of the cases below. A fixed 30 Hz frame
//! step (the user capture's rate), the hero moving screen-left (`--dir`, plan HD), and every frame of each sequence
//! case saved as a crop around the screen centre (`seq-<case>-<frame>.png`, `--crop`), plus one full 1920x1080 frame
//! per case. Cases: TownWalk and Run at the source rate (1.0) and at the 25 Hz sample hypothesis (x 25 / 30).
//!
//! Output: `<out>/<case>-<ms>.png` (1920x1080), `<out>/index.json` (per case: mode, rate, ground HD/s, the drawn
//! clips, the planted-foot world speed). Exit 0 when every case drew its mode's clip at the case's rate and every moving
//! case measured planted-foot pairs; 2 otherwise. The slide is reported, not judged (the source rate rule fixes it).

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    std::process::exit(match imp::run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("client-walk: {e}");
            1
        }
    })
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    eprintln!("client-walk needs Windows and the map-viewer feature");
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

    const WALK: i32 = 6;
    const RUN: i32 = 9;

    /// One case: name, mode, velocity percent (stat 67 + FRW').
    /// - run toggle off: TownWalk in town / Walk in the field at 100 (base walk);
    /// - run toggle on: Run at 150 (100 x Run / Walk; `UNITS_CharacterStartRunningOrKnockback`);
    /// - FRW 20 (FRW' 17): Walk 117 and Run 167, the rate and the ground speed scale together.
    const CASES: [(&str, L, i32); 8] = [
        ("01-townneutral", L::TownNeutral, 100),
        ("02-townwalk-runoff", L::TownWalk, 100),
        ("03-run-runon", L::Run, 150),
        ("04-neutral", L::Neutral, 100),
        ("05-walk-runoff", L::Walk, 100),
        ("06-walk-frw20", L::Walk, 117),
        ("07-run-frw20", L::Run, 167),
        ("08-townneutral-end", L::TownNeutral, 100),
    ];

    struct Args {
        root: PathBuf,
        out: PathBuf,
        seed: u32,
        level: String,
        seconds: f32,
        at: [f32; 2],
        sequence: bool,
        dir: [f32; 2],
        crop: u32,
    }

    fn args() -> Result<Args, String> {
        let mut a = Args { root: ".".into(), out: "client-walk".into(), seed: 0x1300, level: "1".into(), seconds: 2.4, at: [-24.0, 24.0], sequence: false, dir: [-1.0, 1.0], crop: 480 };
        let mut it = std::env::args().skip(1);
        while let Some(k) = it.next() {
            let mut v = || it.next().ok_or(format!("{k} needs a value"));
            match k.as_str() {
                "--root" => a.root = v()?.into(),
                "--out" => a.out = v()?.into(),
                "--seed" => a.seed = v()?.parse().map_err(|e| format!("--seed: {e}"))?,
                "--level" => a.level = v()?,
                "--seconds" => a.seconds = v()?.parse().map_err(|e| format!("--seconds: {e}"))?,
                "--at" => {
                    let v: Vec<f32> = v()?.split(',').map(|s| s.trim().parse::<f32>().map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
                    a.at = [*v.first().ok_or("--at x,z")?, *v.get(1).ok_or("--at x,z")?];
                }
                "--sequence" => a.sequence = true,
                "--crop" => a.crop = v()?.parse().map_err(|e| format!("--crop: {e}"))?,
                "--dir" => {
                    let v: Vec<f32> = v()?.split(',').map(|s| s.trim().parse::<f32>().map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
                    a.dir = [*v.first().ok_or("--dir x,z")?, *v.get(1).ok_or("--dir x,z")?];
                }
                _ => return Err(format!("unknown option {k}")),
            }
        }
        Ok(a)
    }

    /// (path velocity, ground HD/s, clip rate) of a mode at a velocity percent.
    fn motion(mode: L, percent: i32) -> (i32, f32, f32) {
        if !mode.moving() {
            return (0, 0., 1.);
        }
        let path = percent.max(25) * (WALK << 8) / 100;
        let ground = path as f32 / 4096. * 25. * 2.;
        let divisor = if mode == L::Run { RUN } else { WALK };
        (path, ground, path as f32 / 256. / divisor as f32)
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
                label: Some("client-walk readback"),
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
        save_crop(grab, device, path, None)
    }

    /// [`save`] of a centred `crop` x `crop` square only (None: the whole frame).
    fn save_crop(grab: &RefCell<Grab>, device: Option<&wgpu::Device>, path: &Path, crop: Option<u32>) -> Result<(), String> {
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
        let (rgb, w, h) = match crop {
            Some(c) if c < w && c < h => {
                let (x0, y0) = ((w - c) / 2, (h - c) / 2);
                let mut out = Vec::with_capacity((c * c * 3) as usize);
                for y in y0..y0 + c {
                    out.extend_from_slice(&rgb[((y * w + x0) * 3) as usize..][..(c * 3) as usize]);
                }
                (out, c, c)
            }
            _ => (rgb, w, h),
        };
        let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().and_then(|mut wr| wr.write_image_data(&rgb)).map_err(|e| e.to_string())
    }

    type Present<'a> = dyn FnMut(&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder, &wgpu::Texture) + 'a;

    fn median(mut v: Vec<f32>) -> Option<f32> {
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied()
    }

    /// Expected run-stop deceleration clip when settling from `Run` into a standing mode.
    fn expected_stop_clip(prev_mode: Option<L>, mode: L, standing: &str) -> Option<String> {
        if prev_mode != Some(L::Run) {
            return None;
        }
        let prefix = standing.split('_').next()?;
        match mode {
            L::Neutral => Some(format!("{prefix}_stop_run")),
            L::TownNeutral => Some(format!("{prefix}_stop_run_town")),
            _ => None,
        }
    }

    /// Highest adopted static floor-fixture point inside the first plan level (e.g. Rogue Encampment
    /// for joined Act I plans), sampled on a 2 HD grid. Falls back to the global highest point when no
    /// plan level bounds are present.
    fn bridge_deck_point(host: &mut WorldScene) -> Option<[f32; 3]> {
        let level_bounds = d2r_render::world_host::generated::plan_levels().first().map(|(_, [ox, oz, w, h])| {
            [
                *ox as f32 * 10.,
                *oz as f32 * 10.,
                (*ox + *w) as f32 * 10.,
                (*oz + *h) as f32 * 10.,
            ]
        });
        if let (Some(lb), Some((_, source, _))) = (level_bounds, host.stage_parts()) {
            let mut best: Option<[f32; 3]> = None;
            let mut has_fields = false;
            for field in d2r_render::world_host::floor_physics::fields(&source.floor) {
                has_fields = true;
                let x0 = field.bounds[0].max(lb[0]);
                let z0 = field.bounds[1].max(lb[1]);
                let x1 = field.bounds[2].min(lb[2]);
                let z1 = field.bounds[3].min(lb[3]);
                if x0 > x1 || z0 > z1 {
                    continue;
                }
                let mut x = x0;
                while x <= x1 {
                    let mut z = z0;
                    while z <= z1 {
                        if let Some(y) = field.sample(x, z)
                            && best.is_none_or(|b| y > b[1])
                        {
                            best = Some([x, y, z]);
                        }
                        z += 2.;
                    }
                    x += 2.;
                }
            }
            if has_fields {
                return best;
            }
        }
        d2r_render::world_host::floor_physics::highest_point()
    }

    pub fn run() -> Result<i32, String> {
        let a = args()?;
        std::fs::create_dir_all(&a.out).map_err(|e| e.to_string())?;
        let t0 = Instant::now();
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
        let place = |host: &mut WorldScene, at: [f32; 2]| {
            host.set_focus(at);
            host.set_local_hero(Some(LocalHero { player: 1, class: 1, ground_hd: at }));
        };
        place(&mut host, start);
        println!("WALK open level {} {:.1} s, start HD [{:.1}, {:.1}]", a.level, t0.elapsed().as_secs_f32(), start[0], start[1]);
        let deadline = Instant::now() + Duration::from_secs(240);
        while !host.resident() {
            frames += 1;
            host.frame(&mut present)?;
            if Instant::now() > deadline {
                return Err("the world did not become resident in 240 s".into());
            }
        }
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            frames += 1;
            host.frame(&mut present)?;
            match host.player_cast(PlayerCast { skill: u32::MAX, target_xz: start }) {
                Ok(()) => break,
                Err(e) if e.contains("loading") && Instant::now() < deadline => {}
                Err(e) => return Err(format!("avatar: {e}")),
            }
        }
        println!("WALK avatar ready {:.1} s after {frames} frames", t0.elapsed().as_secs_f32());
        let device = host.device().clone();
        if a.sequence {
            return sequence(&a, &mut host, &grab, &mut present, &device, start, t0, frames);
        }
        let mut rows = Vec::new();
        let mut failed = 0;
        let mut at = start;
        let mut dir = 1f32;
        let mut prev_mode: Option<L> = None;
        for (name, mode, percent) in CASES {
            let (path, ground, rate) = motion(mode, percent);
            let m = HeroMotion { mode, rate };
            let case_at = Instant::now();
            let from = at;
            let mut samples: Vec<(f32, Vec<(String, [f32; 3])>)> = Vec::new();
            let mut clips = std::collections::BTreeSet::new();
            let mut last_clip: Option<(String, String)> = None;
            let mut dumped = Vec::new();
            let dumps = [0.6f32, 1.4, 2.2].map(|f| f * a.seconds / 2.4);
            let mut next = 0;
            while case_at.elapsed().as_secs_f32() < a.seconds || next < dumps.len() {
                let t = case_at.elapsed().as_secs_f32();
                at = [from[0] + dir * ground * t, from[1]];
                place(&mut host, at);
                host.set_local_motion(Some(m));
                let due = dumps.get(next).is_some_and(|d| t >= *d);
                if due {
                    grab.borrow_mut().want = true;
                }
                frames += 1;
                host.frame(&mut present)?;
                if let Some((feet, moving, standing, r)) = host.hero_feet() {
                    samples.push((case_at.elapsed().as_secs_f32(), feet));
                    let drawn = host.hero_clip().unwrap_or_default();
                    last_clip = Some((drawn.clone(), standing.clone()));
                    clips.insert((drawn, moving, standing, (r * 1e4).round() as i32));
                }
                if due {
                    let path = a.out.join(format!("{name}-{:04}.png", (dumps[next] * 1000.) as u32));
                    match save(&grab, Some(&device), &path) {
                        Ok(()) => dumped.push(path.file_name().unwrap().to_string_lossy().to_string()),
                        Err(e) => println!("WALK {name}: dump error {e}"),
                    }
                    next += 1;
                }
            }
            // Planted foot: per bone, the frame pairs in the lower 15% of its height range; its world speed there.
            let mut planted = Vec::new();
            let bones = samples.first().map_or(0, |s| s.1.len());
            for b in 0..bones {
                let ys: Vec<f32> = samples.iter().filter_map(|s| s.1.get(b).map(|f| f.1[1])).collect();
                let (lo, hi) = ys.iter().fold((f32::MAX, f32::MIN), |(l, h), y| (l.min(*y), h.max(*y)));
                let cut = lo + 0.15 * (hi - lo);
                for w in samples.windows(2) {
                    let (Some(p), Some(q)) = (w[0].1.get(b), w[1].1.get(b)) else { continue };
                    let dt = w[1].0 - w[0].0;
                    if p.1[1] <= cut && q.1[1] <= cut && dt > 0. {
                        planted.push((q.1[0] - p.1[0]).hypot(q.1[2] - p.1[2]) / dt);
                    }
                }
            }
            let n_planted = planted.len();
            let slide = median(planted);
            let fraction = slide.map(|s| if ground > 0. { s / ground } else { 0. });
            // The drawn loop is the mode's slot: the moving clip while moving, or the standing clip otherwise
            // (after `Run`, the matching run-stop transition clip may play before settling into `standing`).
            // The rate on the actor's loop clock is the case's source rate. The foot slide is measured, not judged: the
            // source rule plays base walk and run at 1.0 whatever the clip's own stride.
            let want = ((if mode.moving() { rate } else { 1. }) * 1e4).round() as i32;
            let draws_mode = !clips.is_empty()
                && clips.iter().all(|(drawn, moving, standing, r)| {
                    *r == want
                        && if mode.moving() {
                            drawn == moving
                        } else {
                            drawn == standing || expected_stop_clip(prev_mode, mode, standing).as_deref() == Some(drawn.as_str())
                        }
                })
                && (mode.moving()
                    || (clips.iter().any(|(drawn, _, standing, _)| drawn == standing)
                        && last_clip.as_ref().is_some_and(|(drawn, standing)| drawn == standing)));
            let ok = draws_mode && (!mode.moving() || n_planted > 0);
            if !ok {
                failed += 1;
            }
            let clip_list: Vec<String> = clips.iter().map(|(d, m, s, r)| format!("{d} (moving {m}, standing {s}, rate {:.4})", *r as f32 / 1e4)).collect();
            println!(
                "WALK {name} {mode:?} percent {percent} path {path} ground {ground:.3} HD/s rate {rate:.4}: planted foot median {} HD/s ({n_planted} pairs, {} of ground), {} frames, clips {clip_list:?} {}",
                slide.map_or("-".into(), |s| format!("{s:.3}")),
                fraction.map_or("-".into(), |f| format!("{:.1}%", f * 100.)),
                samples.len(),
                if ok { "OK" } else { "FAIL" }
            );
            rows.push(serde_json::json!({"case": name, "mode": format!("{mode:?}"), "velocity_percent": percent, "path_velocity": path, "ground_hd_per_s": ground, "rate": rate,
                "planted_foot_median_hd_per_s": slide, "planted_pairs": n_planted, "slide_fraction_of_ground": fraction, "frames": samples.len(), "clips": clip_list, "dumps": dumped, "ok": ok}));
            dir = -dir;
            prev_mode = Some(mode);
        }
        // Bridge case: the hero stands at the highest static floor fixture point within the requested
        // first level (`floor_physics`, e.g. the Rogue Encampment bridge deck rather than outer-level
        // terrain in a joined Act I plan); its lowest contact joint must be within 1 HD of that floor.
        // Skipped with D2R_FLOOR_PHYSICS=0 (no field adopted).
        let mut bridge = serde_json::Value::Null;
        if let Some(top) = bridge_deck_point(&mut host) {
            let act = host.plan_to_act_hd([top[0], top[2]]);
            let case_at = Instant::now();
            let mut feet_y = None::<f32>;
            let mut dumped = None;
            let mut asked = false;
            // NET.client-movement.bridge-floor: the jump to the deck point leaves the drawn windows behind (r3 showed
            // no terrain and no deck around the hero after 1.2 s), so the dump waits for residency, at most 8 s.
            let mut resident_at_dump = None::<bool>;
            while case_at.elapsed().as_secs_f32() < 2.0 || !asked || dumped.is_none() {
                place(&mut host, act);
                host.set_local_motion(Some(HeroMotion { mode: L::Neutral, rate: 1. }));
                let waited = case_at.elapsed().as_secs_f32();
                let due = !asked && waited >= 1.2 && (host.resident() || waited >= 8.0);
                if due {
                    grab.borrow_mut().want = true;
                    asked = true;
                    resident_at_dump = Some(host.resident());
                }
                frames += 1;
                host.frame(&mut present)?;
                if let Some((feet, ..)) = host.hero_feet() {
                    feet_y = feet.iter().map(|f| f.1[1]).reduce(f32::min);
                }
                if due {
                    let path = a.out.join("09-bridge-1200.png");
                    dumped = Some(match save(&grab, Some(&device), &path) {
                        Ok(()) => path.file_name().unwrap().to_string_lossy().to_string(),
                        Err(e) => format!("dump error {e}"),
                    });
                }
                if case_at.elapsed().as_secs_f32() > 12. {
                    break;
                }
            }
            let ok = feet_y.is_some_and(|y| (y - top[1]).abs() < 1.);
            if !ok {
                failed += 1;
            }
            println!("WALK 09 bridge: deck point plan {top:?} act {act:?}, lowest contact joint y {feet_y:?}, resident at dump {resident_at_dump:?}, dump {dumped:?} {}", if ok { "OK" } else { "FAIL" });
            bridge = serde_json::json!({"deck_plan_hd": top, "act_hd": act, "lowest_contact_y": feet_y, "resident_at_dump": resident_at_dump, "dump": dumped, "ok": ok});
        } else {
            println!("WALK 09 bridge: no floor fixture field adopted (D2R_FLOOR_PHYSICS=0 or none resident)");
        }
        let index = serde_json::json!({"seed": a.seed, "level": a.level, "extent": [1920, 1080], "start_hd": start, "seconds_per_case": a.seconds,
            "frames_total": frames, "seconds": t0.elapsed().as_secs_f32(), "cases": rows, "bridge": bridge});
        std::fs::write(a.out.join("index.json"), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
        println!("WALK done {:.1} s, {} cases, {failed} failed, {frames} frames", t0.elapsed().as_secs_f32(), CASES.len());
        Ok(if failed == 0 { 0 } else { 2 })
    }

    /// `--sequence` (module note): each case moves the hero from `start` along `dir` at the case's ground speed with a
    /// fixed 1/30 s frame, and saves every frame's centre crop. The case time is the frame count x 1/30 s.
    #[allow(clippy::too_many_arguments)]
    fn sequence(a: &Args, host: &mut WorldScene, grab: &Rc<RefCell<Grab>>, present: &mut Present<'_>, device: &wgpu::Device, start: [f32; 2], t0: Instant, mut frames: u64) -> Result<i32, String> {
        const DT: f32 = 1. / 30.;
        const H25: f32 = 25. / 30.;
        let cases: [(&str, L, i32, f32); 4] =
            [("townwalk-src", L::TownWalk, 100, 1.), ("townwalk-h25", L::TownWalk, 100, H25), ("run-src", L::Run, 150, 1.), ("run-h25", L::Run, 150, H25)];
        let len = a.dir[0].hypot(a.dir[1]).max(1e-6);
        let dir = [a.dir[0] / len, a.dir[1] / len];
        let n = (a.seconds / DT).round() as u32;
        let mut rows = Vec::new();
        host.set_fixed_dt(Some(DT));
        for (name, mode, percent, scale) in cases {
            let (path, ground, rate) = motion(mode, percent);
            let m = HeroMotion { mode, rate: rate * scale };
            // a standing lead-in, so every case starts its loop in the same place
            for _ in 0..6 {
                host.set_local_motion(Some(HeroMotion { mode: L::TownNeutral, rate: 1. }));
                host.set_focus(start);
                host.set_local_hero(Some(LocalHero { player: 1, class: 1, ground_hd: start }));
                frames += 1;
                host.frame(present)?;
            }
            let mut clips = std::collections::BTreeSet::new();
            for i in 0..n {
                let t = (i + 1) as f32 * DT;
                let at = [start[0] + dir[0] * ground * t, start[1] + dir[1] * ground * t];
                host.set_focus(at);
                host.set_local_hero(Some(LocalHero { player: 1, class: 1, ground_hd: at }));
                host.set_local_motion(Some(m));
                grab.borrow_mut().want = true;
                frames += 1;
                host.frame(present)?;
                clips.insert(host.hero_clip().unwrap_or_default());
                let crop = if i == n / 2 { None } else { Some(a.crop) };
                let file = if crop.is_none() { format!("seq-{name}-full-{i:03}.png") } else { format!("seq-{name}-{i:03}.png") };
                save_crop(grab, Some(device), &a.out.join(&file), crop)?;
            }
            println!("WALK seq {name} {mode:?} percent {percent} path {path} ground {ground:.3} HD/s rate {:.4}: {n} frames, clips {clips:?}", m.rate);
            rows.push(serde_json::json!({"case": name, "mode": format!("{mode:?}"), "velocity_percent": percent, "path_velocity": path, "ground_hd_per_s": ground,
                "rate": m.rate, "frames": n, "frame_dt": DT, "clips": clips.iter().collect::<Vec<_>>()}));
        }
        host.set_fixed_dt(None);
        let index = serde_json::json!({"seed": a.seed, "level": a.level, "extent": [1920, 1080], "start_hd": start, "dir": dir, "crop": a.crop,
            "frames_total": frames, "seconds": t0.elapsed().as_secs_f32(), "sequence": rows});
        std::fs::write(a.out.join("index.json"), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
        println!("WALK sequence done {:.1} s, {frames} frames", t0.elapsed().as_secs_f32());
        Ok(0)
    }
}
