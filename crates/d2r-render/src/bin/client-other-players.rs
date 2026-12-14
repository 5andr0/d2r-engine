//! clientmove batch: the other player units of the connected world, headless, one launch.
//!
//! Opens `WorldScene` as d2r-client does, places the local Sorceress (A, the connected hero), then hands the
//! world other players through `set_other_players` as d2r-client's `play::movement::others` does (positions
//! interpolated toward the server target at the class ground speed, the mode and clip rate of the local hero rule):
//!
//! | case | B (id 2, Paladin: short sword, large shield, quilted armor, cap) | others |
//! |---|---|---|
//! | 01-stand | TownNeutral west of A | B2 (id 4, same look) and C (id 5, bare Amazon) stand |
//! | 02-walk-past | TownWalk west to east past A at the base walk (18.75 HD/s, rate 1.0) | stand |
//! | 03-run-past | Run east to west past A at the base run (28.125 HD/s, rate 1.0) | stand |
//! | 04-death | Death (plrmode DT once) | stand |
//! | 05-corpse | B stands again elsewhere; its corpse (id 3, `corpse_of` 2) lies where B died, dead (DD) | stand |
//!
//! Checks: every given player is staged each case frame after the looks load; B draws the case's clip (standing /
//! moving slot, the death action, the corpse's dead loop) at rate 1.0; B and B2 share one model set and C does not;
//! B's held items stage; the corpse takes B's facing. Dumps two frames per case (1920x1080).
//!
//!     client-other-players --root <installed root> --out <dir> [--seed N] [--level 1] [--prepare]
//!
//! `--prepare` opens no device: it loads every look on the CPU (`others::prepare`) before the GPU hold.
//! Exit 0 when every case passed, 2 otherwise.

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    std::process::exit(match imp::run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("client-others: {e}");
            1
        }
    })
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    eprintln!("client-others needs Windows and the map-viewer feature");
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
    const B: u32 = 2;
    const CORPSE: u32 = 3;
    const B2: u32 = 4;
    const C: u32 = 5;
    const PALADIN: u8 = 3;
    const AMAZON: u8 = 0;

    fn armed() -> Vec<(String, String)> {
        [("ssd", "rarm"), ("lrg", "larm"), ("qui", "tors"), ("cap", "head")].iter().map(|(c, l)| (c.to_string(), l.to_string())).collect()
    }

    struct Args {
        root: PathBuf,
        out: PathBuf,
        seed: u32,
        level: String,
        at: [f32; 2],
        prepare: bool,
    }

    fn args() -> Result<Args, String> {
        let mut a = Args { root: ".".into(), out: "client-others".into(), seed: 0x1300, level: "1".into(), at: [-24.0, 24.0], prepare: false };
        let mut it = std::env::args().skip(1);
        while let Some(k) = it.next() {
            if k == "--prepare" {
                a.prepare = true;
                continue;
            }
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
                label: Some("client-others readback"),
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
        if a.prepare {
            if let Some(g) = d2r_assets::gamefiles::init_from_env().map_err(|e| e.0)? {
                println!("OTHERS GAMEFILES mirror {}", g.mirror().display());
            }
            let looks = [(PALADIN, armed()), (AMAZON, vec![]), (1u8, vec![])];
            for line in d2r_render::world_host::others::prepare(&a.root, &looks)? {
                println!("OTHERS prepared {line}");
            }
            println!("OTHERS prepared on the CPU {:.1} s", t0.elapsed().as_secs_f32());
            return Ok(0);
        }
        std::fs::create_dir_all(&a.out).map_err(|e| e.to_string())?;
        // The looks load on the tracker's thread while the world opens (installed after the open).
        let mut early = d2r_render::world_host::others::Others::new(a.root.clone());
        early.prewarm(PALADIN, &armed());
        early.prewarm(AMAZON, &[]);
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
        let looks_at_open = early.looks_settled();
        host.install_others(early);
        println!("OTHERS open level {} {:.1} s, start HD [{:.1}, {:.1}], looks loaded at the open {looks_at_open}", a.level, t0.elapsed().as_secs_f32(), start[0], start[1]);
        let (west, east) = (off(-20., 6.), off(20., 6.));
        let standers = || vec![
            player(B2, 1, PALADIN, off(10., -8.), loco(L::TownNeutral), armed(), None),
            player(C, 1, AMAZON, off(-8., -10.), loco(L::TownNeutral), vec![], None),
        ];
        let with_b = |b: OtherPlayer| {
            let mut p = vec![b];
            p.extend(standers());
            p
        };
        let b_at = |at: [f32; 2], pose: OtherPlayerPose| player(B, 1, PALADIN, at, pose, armed(), None);
        // Residency, then every look loaded and staged (the looks load on the loader thread meanwhile).
        let deadline = Instant::now() + Duration::from_secs(240);
        let (mut resident_at, mut settled_at) = (None::<f32>, None::<f32>);
        loop {
            host.set_other_players(with_b(b_at(west, loco(L::TownNeutral))));
            frames += 1;
            host.frame(&mut present)?;
            let (settled, drawn) = host.others_state();
            let resident = host.resident();
            if resident && resident_at.is_none() {
                resident_at = Some(t0.elapsed().as_secs_f32());
                println!("OTHERS terrain resident {:.1} s (frame {frames})", t0.elapsed().as_secs_f32());
            }
            if settled && settled_at.is_none() {
                settled_at = Some(t0.elapsed().as_secs_f32());
                println!("OTHERS looks settled {:.1} s (frame {frames})", t0.elapsed().as_secs_f32());
            }
            if resident && settled && drawn[0] == 3 {
                break;
            }
            if Instant::now() > deadline {
                return Err(format!("resident {} looks settled {settled} staged {drawn:?} after 240 s", host.resident()));
            }
        }
        println!("OTHERS looks staged {:.1} s after {frames} frames", t0.elapsed().as_secs_f32());
        let device = host.device().clone();
        let mut rows = Vec::new();
        let mut failed = 0;
        let mut b_yaw_at_death = None;
        // (name, seconds, dump times)
        let cases: [(&str, f32, [f32; 2]); 5] = [
            ("01-stand", 1.0, [0.3, 0.8]),
            ("02-walk-past", 40. / WALK_HD, [0.6, 1.4]),
            ("03-run-past", 40. / RUN_HD, [0.4, 1.0]),
            ("04-death", 1.6, [0.4, 1.4]),
            ("05-corpse", 1.0, [0.3, 0.8]),
        ];
        for (name, seconds, dumps) in cases {
            let case_at = Instant::now();
            let mut next = 0;
            let mut clips = std::collections::BTreeSet::new();
            let mut corpse_clips = std::collections::BTreeSet::new();
            let mut staged_ok = true;
            let mut items_staged = 0usize;
            let mut dumped = Vec::new();
            let mut corpse_yaw = None;
            while case_at.elapsed().as_secs_f32() < seconds || next < dumps.len() {
                let t = case_at.elapsed().as_secs_f32().min(seconds);
                let players = match name {
                    "01-stand" => with_b(b_at(west, loco(L::TownNeutral))),
                    "02-walk-past" => with_b(b_at([west[0] + WALK_HD * t, west[1]], loco(L::TownWalk))),
                    "03-run-past" => with_b(b_at([east[0] - RUN_HD * t, east[1]], loco(L::Run))),
                    "04-death" => with_b(b_at(west, OtherPlayerPose::Death)),
                    _ => {
                        let mut p = vec![
                            player(B, 2, PALADIN, off(16., 14.), loco(L::TownNeutral), armed(), None),
                            player(CORPSE, 1, PALADIN, west, OtherPlayerPose::Dead, armed(), Some(B)),
                        ];
                        p.extend(standers());
                        p
                    }
                };
                let given = players.len();
                host.set_other_players(players);
                let due = dumps.get(next).is_some_and(|d| case_at.elapsed().as_secs_f32() >= *d);
                if due {
                    grab.borrow_mut().want = true;
                }
                frames += 1;
                host.frame(&mut present)?;
                let (_, drawn) = host.others_state();
                // A new generation / the corpse makes its actor on the first frame it appears (shared look).
                if drawn[0] != given && case_at.elapsed().as_secs_f32() > 0.2 {
                    staged_ok = false;
                }
                items_staged = items_staged.max(drawn[1]);
                if let Some((clip, moving, standing, rate, yaw)) = host.other_clip(B) {
                    clips.insert((clip, moving, standing, (rate * 1e4).round() as i32));
                    if name == "04-death" {
                        b_yaw_at_death = Some(yaw);
                    }
                }
                if let Some((clip, _, _, _, yaw)) = host.other_clip(CORPSE) {
                    corpse_clips.insert(clip);
                    corpse_yaw.get_or_insert(yaw);
                }
                if due {
                    let path = a.out.join(format!("{name}-{:04}.png", (dumps[next] * 1000.) as u32));
                    match save(&grab, Some(&device), &path) {
                        Ok(()) => dumped.push(path.file_name().unwrap().to_string_lossy().to_string()),
                        Err(e) => println!("OTHERS {name}: dump error {e}"),
                    }
                    next += 1;
                }
            }
            let has = |part: &str, slot: fn(&(String, String, String, i32)) -> bool| clips.iter().any(|c| c.0.contains(part) && slot(c));
            let mut notes = Vec::new();
            let mut ok = staged_ok && items_staged >= 1 && clips.iter().all(|c| c.3 == 10000);
            match name {
                "01-stand" => ok &= has("townneutral", |c| c.0 == c.2),
                "02-walk-past" => ok &= has("townwalk", |c| c.0 == c.1),
                "03-run-past" => ok &= has("run", |c| c.0 == c.1),
                "04-death" => ok &= clips.iter().any(|c| c.0.contains("death")),
                _ => {
                    ok &= corpse_clips.iter().any(|c| c.contains("dead")) && !corpse_clips.iter().any(|c| c.contains("death"));
                    let same = matches!((corpse_yaw, b_yaw_at_death), (Some(c), Some(b)) if (c - b).abs() < 1e-4);
                    notes.push(format!("corpse yaw {corpse_yaw:?} B yaw at death {b_yaw_at_death:?} same {same}"));
                    ok &= same;
                }
            }
            let shared = (host.others_share(B, B2), host.others_share(B, C));
            ok &= shared == (Some(true), Some(false));
            if !ok {
                failed += 1;
            }
            let clip_list: Vec<String> = clips.iter().map(|(d, m, s, r)| format!("{d} (moving {m}, standing {s}, rate {:.4})", *r as f32 / 1e4)).collect();
            println!("OTHERS {name}: staged all {staged_ok}, item units {items_staged}, B clips {clip_list:?}, corpse clips {corpse_clips:?}, shared (B,B2) (B,C) {shared:?} {notes:?} {}",
                if ok { "OK" } else { "FAIL" });
            rows.push(serde_json::json!({"case": name, "seconds": seconds, "staged_all": staged_ok, "item_units": items_staged, "clips": clip_list,
                "corpse_clips": corpse_clips, "shared_b_b2": shared.0, "shared_b_c": shared.1, "notes": notes, "dumps": dumped, "ok": ok}));
        }
        let index = serde_json::json!({"seed": a.seed, "level": a.level, "extent": [1920, 1080], "start_hd": start, "frames_total": frames,
            "seconds": t0.elapsed().as_secs_f32(), "terrain_resident_s": resident_at, "looks_settled_s": settled_at, "cases": rows});
        std::fs::write(a.out.join("index.json"), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
        println!("OTHERS done {:.1} s, {} cases, {failed} failed, {frames} frames", t0.elapsed().as_secs_f32(), cases.len());
        let code = if failed == 0 { 0 } else { 2 };
        // Exit diagnosis (run 1 held the GPU 62.5 s after `done`): the world drops one named part at a time; a
        // watchdog exits the process D2R_OTHERS_EXIT_WAIT seconds (default 8, HOST POLICY of this batch) after
        // `done` and names the part still dropping, so the hold stays bounded.
        let wait = std::env::var("D2R_OTHERS_EXIT_WAIT").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(8.);
        let stage = std::sync::Arc::new(std::sync::Mutex::new(String::from("start")));
        let done_at = Instant::now();
        {
            let stage = stage.clone();
            std::thread::spawn(move || {
                while done_at.elapsed().as_secs_f32() < wait {
                    std::thread::sleep(Duration::from_millis(100));
                }
                let s = stage.lock().map(|s| s.clone()).unwrap_or_default();
                println!("OTHERS exit watchdog: still in '{s}' {:.1} s after done; exiting {code}", done_at.elapsed().as_secs_f32());
                std::process::exit(code);
            });
        }
        drop(device);
        let mut mark = |what: &str| {
            println!("OTHERS teardown {what} at +{:.3} s", done_at.elapsed().as_secs_f32());
            if let Ok(mut s) = stage.lock() {
                *s = what.to_string();
            }
        };
        host.teardown(&mut mark);
        println!("OTHERS teardown done {:.3} s after done; exiting", done_at.elapsed().as_secs_f32());
        Ok(code)
    }
}
