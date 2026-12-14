//! Siege Beast Stomp, its riding imp and its death, headless 1920x1080, one launch.
//!
//! Opens `WorldScene` as d2r-client does (Rogue Encampment, a Paladin hero) and loads the Siege Beast and the
//! Imp kinds (`install_monsters`). The stand-in server spawns two beasts beside the hero, facing each other, and an
//! imp that rides beast A (`WorldUnitCommand::Mount`, as the client sends it for the `attached` state 143).
//! Case clock (ms):
//! - [`STOMP_MS`]: beast A enters A2 with skill 301 (Siege Beast Stomp, the server's `0x4D`); the host pushes the
//!   cast as d2r-client does (`castoverlay::push_server_cast`), so the skill's `castoverlay` siege_beast_dust
//!   starts; the A2 clip plays its SpawnVFX event (`vfx_siegebeast_attack2`); the world arms the skill's camera shake
//!   (`cast_shake`, skills.txt Param1..4, on the A2 action frame); back to NU at [`STOMP_END_MS`];
//! - [`DEATH_MS`]: both beasts die (DT, then DD at [`DD_MS`]) with the imp still seated: it rides beast A's seat
//!   bone through the death clip (approval-fixes 1211: the user's retail death clip shows the Enslaved in the howdah
//!   while the beast falls, then on the ground; 1.14d `AITHINK_SpecialState16_MountedImp`, D2MOO, MIT, public legacy
//!   reconstruction: with its owner dead the mounted imp casts its Skill1, Imp Teleport, whose do function 129
//!   teleports it and detaches it, `SKILLS_DetachImpFromMonster`);
//! - [`OFF_MS`]: [`IMP_AIDEL_MS`] after the deaths (imp1 `aidel` 15 frames, Normal: the AI's next think at the
//!   latest), the seated imp starts Imp Teleport (330, S1); at [`OFF_END_MS`] (IMS1HTH: 12 frames at speed 256, the
//!   mode end; the record has no action-frame event, so the exact detach frame is UNRESOLVED and the stand-in server
//!   detaches at the mode end) it is detached on its own ground in NU.
//!
//! The Stomp's camera shake is skills.txt Param1..4 (8 px; 200 / 800 / 600 ms build-up, hold and fade) from the A2
//! action frame (320 ms): it ends at [`STOMP_MS`] + 320 + 1600 ms, and the Stomp frame window runs past it
//! (approval-fixes 1211: the earlier window stopped in the hold, so the fade was never recorded).
//!
//! Verdict: the mounted imp draws on beast A's seat bone (above its ground point; without a seat bone at its position)
//! while beast A stomps and while it dies, the Stomp shake is registered for siegebeast1 and armed by the cast, the
//! Stomp started one siege_beast_dust overlay and one attack2 clip effect, the deaths started the two death clip
//! effects (dust, dirt spray) of both beasts, the dismounted imp draws at its own ground, and it is still drawn after
//! the deaths. Frames: `stomp-<ms>.png` at [`DUMPS_MS`] and every [`CLIP_STEP_MS`] in the Stomp and death
//! windows, `index.json`.
//!
//!     client-stomp --root <installed root> --out <dir> [--level 1] [--seed N]
//!
//! Exit 0 when the verdict passed, 2 otherwise.

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    let code = match imp::run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("client-stomp: {e}");
            1
        }
    };
    d2r_render::batch_exit::finish("STOMP", code)
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    eprintln!("client-stomp needs Windows and the map-viewer feature");
    std::process::exit(1);
}

#[cfg(all(windows, feature = "map-viewer"))]
mod imp {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use d2r_render::map_external_units::with_external_units;
    use d2r_render::map_particles::castapi::castoverlay::{castoverlay_report, push_server_cast};
    use d2r_render::map_particles::castapi::monfx::clip_report;
    use d2r_render::map_units::UnitMode;
    use d2r_render::world_frame::{server_key, LocalHero, WorldFrameHost, WorldKind, WorldOpenOptions, WorldUnit, WorldUnitCommand};
    use d2r_render::world_host::client::WorldScene;

    const BEAST_A: u32 = 0x1210;
    const BEAST_B: u32 = 0x1211;
    const IMP: u32 = 0x1212;
    const A_OFF: [f32; 2] = [-10.0, 0.0];
    const B_OFF: [f32; 2] = [10.0, 0.0];
    const IMP_OFF_GROUND: [f32; 2] = [-10.0, 9.0];
    const STOMP_SKILL: u16 = 301;
    const IMP_TELEPORT: u16 = 330;
    const STOMP_MS: u64 = 800;
    const STOMP_END_MS: u64 = 1700;
    /// The end of the Stomp shake: the A2 action frame (320 ms) plus 200 + 800 + 600 ms (skills.txt Param2..4).
    const SHAKE_END_MS: u64 = STOMP_MS + 320 + 1600;
    const DEATH_MS: u64 = 3400;
    /// imp1 `aidel` (Normal) 15 frames of 40 ms: the mounted imp's next AI think after its owner died, at the latest.
    const IMP_AIDEL_MS: u64 = 15 * 40;
    const OFF_MS: u64 = DEATH_MS + IMP_AIDEL_MS;
    /// IMS1HTH: 12 frames at animdata speed 256 (one frame per 40 ms tick).
    const OFF_END_MS: u64 = OFF_MS + 12 * 40;
    const DD_MS: u64 = 5600;
    const CASE_MS: u64 = 6200;
    const CLIP_STEP_MS: u64 = 50;
    const CLIPS: [(u64, u64); 2] = [(STOMP_MS - 100, SHAKE_END_MS + 280), (DEATH_MS - 100, DD_MS + 400)];
    const DUMPS_MS: [u64; 1] = [400];
    /// Quiet point where the pending read-backs are written (the case clock pauses meanwhile): after the Stomp window,
    /// before the death window.
    const FLUSH_MS: [u64; 1] = [3150];

    struct Args {
        root: PathBuf,
        out: PathBuf,
        seed: u32,
        level: String,
    }

    fn args() -> Result<Args, String> {
        let mut a = Args { root: ".".into(), out: "client-stomp".into(), seed: 0x1210, level: "1".into() };
        if cfg!(test) {
            let v = std::env::var("D2R_STOMP_GPU").map_err(|_| "D2R_STOMP_GPU=<root>|<out> is not set".to_string())?;
            let (root, out) = v.split_once('|').ok_or("D2R_STOMP_GPU: expected <root>|<out>")?;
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
                label: Some("client-stomp readback"),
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

    fn unit(server_id: u32, kind: &str, monmode: u8, skill: Option<u16>, at: [f32; 2], facing: f32, token: u64) -> WorldUnit {
        WorldUnit {
            server_id, generation: 1, monstats: kind.into(), entity_path: d2r_render::map_cows::entity_path(kind), ground_xz: at, destination_xz: None, speed_xz: None,
            facing: Some(facing), monmode, corpse_hidden: false, mode_token: token, skill: skill, life: if monmode == 0 || monmode == 12 { 0. } else { 1. }, hit_class: None,
            ghostly_mode: None, parts: None, color_shift: None, frozen: false, shattered: false,
        }
    }

    /// (position, facing, mode, clip time) the external store holds for stand-in unit `id`.
    fn stored(id: u32) -> Option<([f32; 3], Option<f32>, UnitMode, f32)> {
        let key = server_key(1, id)?;
        with_external_units(|s| s.get(key).map(|u| (u.pos, u.facing, u.mode, u.clip_t)))
    }

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-3)
    }

    fn capture_complete(schedule: &[u64], dumps: &[serde_json::Value]) -> bool {
        !schedule.is_empty() && dumps.len() == schedule.len() && schedule.iter().zip(dumps).all(|(&ms, row)| {
            let name = format!("stomp-{ms:04}.png");
            row["due_ms"].as_u64() == Some(ms)
                && row["at_ms"].as_u64().is_some_and(|at| at >= ms)
                && row["file"].as_str() == Some(name.as_str())
                && row.get("error").is_none()
        })
    }

    #[test]
    fn stomp_rejects_missing_or_failed_captures() {
        use serde_json::json;
        let due = [400, 700];
        let first = json!({"due_ms":400, "at_ms":405, "file":"stomp-0400.png"});
        let second = json!({"due_ms":700, "at_ms":713, "file":"stomp-0700.png"});
        assert!(capture_complete(&due, &[first.clone(), second]));
        assert!(!capture_complete(&due, std::slice::from_ref(&first)));
        assert!(!capture_complete(&due, &[first.clone(), first.clone()]));
        assert!(!capture_complete(&due, &[first, json!({"due_ms":700, "at_ms":713, "error":"readback"})]));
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
        let kinds: Vec<WorldKind> = ["siegebeast1", "imp1"].iter().map(|k| WorldKind { monstats: (*k).into(), hd_token: (*k).into() }).collect();
        let install = host.install_monsters(&kinds, 16)?;
        println!("STOMP open level {} {:.1} s; kinds loaded {:?} withheld {:?}", a.level, t0.elapsed().as_secs_f32(), install.loaded, install.withheld);
        let deadline = Instant::now() + Duration::from_secs(240);
        while !host.resident() {
            step(&mut host, &mut present, &frames)?;
            if Instant::now() > deadline {
                return Err("the world did not become resident in 240 s".into());
            }
        }
        host.set_local_hero(Some(LocalHero { player: 1, class: 3, ground_hd: start }));
        d2r_render::camera::shake::viewer::world_shown();
        let at_hero = |off: [f32; 2]| [start[0] + off[0], start[1] + off[1]];
        // The second libtest arm keeps the actor, camera and timeline fixed.
        let reverse = cfg!(test) && std::env::var("D2R_STOMP_REVERSE").as_deref() == Ok("1");
        let (face_a, face_b) = if reverse { (std::f32::consts::PI, 0.0f32) } else { (0.0f32, std::f32::consts::PI) };
        let mut attack_facing = None;
        host.feed_units(vec![
            WorldUnitCommand::Spawn(unit(BEAST_A, "siegebeast1", 1, None, at_hero(A_OFF), face_a, 1)),
            WorldUnitCommand::Spawn(unit(BEAST_B, "siegebeast1", 1, None, at_hero(B_OFF), face_b, 1)),
            WorldUnitCommand::Spawn(unit(IMP, "imp1", 1, None, at_hero(A_OFF), face_a, 1)),
            WorldUnitCommand::Mount { server_id: IMP, generation: 1, mount: Some((BEAST_A, 1)) },
        ]);
        let deadline = Instant::now() + Duration::from_secs(90);
        while host.unit_stage().drawn < 3 {
            step(&mut host, &mut present, &frames)?;
            if Instant::now() > deadline {
                return Err(format!("the stand-in kinds were not drawn in 90 s: {:?}", host.unit_stage()));
            }
        }
        let shake = d2r_render::cast_shake::shake_of("siegebeast1", STOMP_SKILL);
        println!("STOMP units drawn {:.1} s; stomp shake {shake:?}; rider bone {:?}", t0.elapsed().as_secs_f32(), d2r_render::world_frame::rider_bone("siegebeast1"));
        let settle = Instant::now();
        while settle.elapsed() < Duration::from_millis(500) {
            step(&mut host, &mut present, &frames)?;
        }
        let device = host.device().clone();
        let at = Instant::now();
        let mut paused = Duration::ZERO;
        let case = |paused: Duration| at.elapsed().saturating_sub(paused).as_millis() as u64;
        let mut fired = [false; 6];
        let mut pushed = false;
        let before = (castoverlay_report(), clip_report());
        let mut flushed = [false; FLUSH_MS.len()];
        let mut shots: Vec<(u64, u64, Result<Shot, String>)> = Vec::new();
        let mut dumps = Vec::new();
        let mut next_dump: Vec<u64> = DUMPS_MS.to_vec();
        for (from, to) in CLIPS {
            next_dump.extend((from..=to).step_by(CLIP_STEP_MS as usize));
        }
        next_dump.sort_unstable();
        next_dump.dedup();
        let schedule = next_dump.clone();
        next_dump.reverse();
        let mut rides = (0u32, 0u32);
        let mut rides_dying = (0u32, 0u32);
        let mut off_ground = (0u32, 0u32);
        let mut survives = (0u32, 0u32);
        let mut trace = Vec::new();
        let mut next_trace = 0u64;
        let save_all = |shots: &mut Vec<(u64, u64, Result<Shot, String>)>, dumps: &mut Vec<serde_json::Value>| {
            for (ms, t, shot) in shots.drain(..) {
                let path = a.out.join(format!("stomp-{ms:04}.png"));
                dumps.push(match shot.and_then(|s| save(s, Some(&device), &path)) {
                    Ok(()) => serde_json::json!({"due_ms": ms, "at_ms": t, "file": path.file_name().unwrap().to_string_lossy()}),
                    Err(e) => serde_json::json!({"due_ms": ms, "at_ms": t, "error": e}),
                });
            }
        };
        while case(paused) < CASE_MS {
            let now = case(paused);
            let mut cmds = Vec::new();
            let events: [(u64, &dyn Fn() -> Vec<WorldUnitCommand>); 6] = [
                (STOMP_MS, &|| vec![WorldUnitCommand::Update(unit(BEAST_A, "siegebeast1", 5, Some(STOMP_SKILL), at_hero(A_OFF), face_a, 2))]),
                (STOMP_END_MS, &|| vec![WorldUnitCommand::Update(unit(BEAST_A, "siegebeast1", 1, None, at_hero(A_OFF), face_a, 3))]),
                (DEATH_MS, &|| vec![
                    WorldUnitCommand::Update(unit(BEAST_A, "siegebeast1", 0, None, at_hero(A_OFF), face_a, 4)),
                    WorldUnitCommand::Update(unit(BEAST_B, "siegebeast1", 0, None, at_hero(B_OFF), face_b, 2)),
                ]),
                // The seated imp casts Imp Teleport (still attached: no Mount change yet).
                (OFF_MS, &|| vec![WorldUnitCommand::Update(unit(IMP, "imp1", 8, Some(IMP_TELEPORT), at_hero(A_OFF), face_a, 2))]),
                // Do function 129: teleported to its own ground and detached (143 and the owner link cleared).
                (OFF_END_MS, &|| vec![
                    WorldUnitCommand::Mount { server_id: IMP, generation: 1, mount: None },
                    WorldUnitCommand::Update(unit(IMP, "imp1", 1, None, at_hero(IMP_OFF_GROUND), face_a, 3)),
                ]),
                (DD_MS, &|| vec![
                    WorldUnitCommand::Update(unit(BEAST_A, "siegebeast1", 12, None, at_hero(A_OFF), face_a, 5)),
                    WorldUnitCommand::Update(unit(BEAST_B, "siegebeast1", 12, None, at_hero(B_OFF), face_b, 3)),
                ]),
            ];
            for (i, (ms, f)) in events.iter().enumerate() {
                if !fired[i] && now >= *ms {
                    fired[i] = true;
                    cmds.extend(f());
                    trace.push(serde_json::json!({"event_ms": ms, "at_ms": now}));
                }
            }
            if !cmds.is_empty() {
                host.feed_units(cmds);
            }
            if fired[0] && !pushed {
                pushed = true;
                push_server_cast(BEAST_A, i32::from(STOMP_SKILL));
            }
            let due = next_dump.last().copied().filter(|ms| now >= *ms);
            if due.is_some() {
                grab.borrow_mut().want = true;
            }
            step(&mut host, &mut present, &frames)?;
            let (beast, imp) = (stored(BEAST_A), stored(IMP));
            if (STOMP_MS..STOMP_END_MS).contains(&now)
                && let Some((_, Some(facing), UnitMode::Attack2, _)) = beast
            {
                attack_facing = Some(facing);
            }
            if now >= next_trace {
                next_trace = now + 100;
                println!("STOMP t {now} beast {:?} imp {:?}", beast.map(|b| (b.0, b.2)), imp.map(|i| (i.0, i.2)));
            }
            if let (Some(b), Some(i)) = (beast, imp) {
                let seated = match d2r_render::world_frame::rider_bone("siegebeast1") {
                    // On the seat bone: above the beast's ground point, within its footprint.
                    Some(_) => i.0[1] > b.0[1] + 2.0 && (i.0[0] - b.0[0]).hypot(i.0[2] - b.0[2]) < 6.0,
                    None => near(b.0, i.0),
                };
                if now < DEATH_MS {
                    rides.1 += 1;
                    if seated {
                        rides.0 += 1;
                    }
                } else if now > DEATH_MS + 50 && now < OFF_END_MS {
                    // Seated on the dying beast: on its seat bone, which falls with the death clip (no height
                    // condition; the seat is within the beast's footprint and not on the imp's own ground). The
                    // collapsing howdah carries the seat up to about 9 world units sideways (GPU run 1211, t 4141 ms
                    // onwards), so the footprint bound is 12, not the standing seat's 6.
                    rides_dying.1 += 1;
                    let own = [b.0[0] + IMP_OFF_GROUND[0] - A_OFF[0], b.0[2] + IMP_OFF_GROUND[1] - A_OFF[1]];
                    let on_seat = match d2r_render::world_frame::rider_bone("siegebeast1") {
                        Some(_) => (i.0[0] - b.0[0]).hypot(i.0[2] - b.0[2]) < 12.0 && i.0[1] > b.0[1] + 1.0 && (i.0[0] - own[0]).hypot(i.0[2] - own[1]) > 1.0,
                        None => near(b.0, i.0),
                    };
                    if on_seat {
                        rides_dying.0 += 1;
                    }
                } else if now > OFF_END_MS + 100 {
                    off_ground.1 += 1;
                    // Relative to the stored beast: the store holds whole server coordinates, the hero start is not whole.
                    let own = [b.0[0] + IMP_OFF_GROUND[0] - A_OFF[0], b.0[2] + IMP_OFF_GROUND[1] - A_OFF[1]];
                    if !near(b.0, i.0) && (i.0[0] - own[0]).hypot(i.0[2] - own[1]) < 1.0 {
                        off_ground.0 += 1;
                    }
                }
            }
            if now > OFF_END_MS + 200 {
                survives.1 += 1;
                if imp.is_some_and(|i| i.2 == UnitMode::Neutral) {
                    survives.0 += 1;
                }
            }
            if let Some(ms) = due {
                while next_dump.last().is_some_and(|m| *m <= ms) {
                    next_dump.pop();
                }
                shots.push((ms, now, take(&grab)));
            }
            for (k, f) in FLUSH_MS.iter().enumerate() {
                if !flushed[k] && now >= *f {
                    flushed[k] = true;
                    let p = Instant::now();
                    save_all(&mut shots, &mut dumps);
                    paused += p.elapsed();
                }
            }
        }
        save_all(&mut shots, &mut dumps);
        let (overlays, clipfx) = (castoverlay_report(), clip_report());
        let count = |v: &serde_json::Value, key: &str| -> u64 {
            v.as_object().map_or(0, |m| m.iter().filter(|(k, _)| k.to_ascii_lowercase().ends_with(key)).filter_map(|(_, n)| n.as_u64()).sum())
        };
        let dust = count(&overlays["server"]["started"], "siege_beast_dust").saturating_sub(count(&before.0["server"]["started"], "siege_beast_dust"));
        let by_clip = |key: &str| count(&clipfx["spawnedByClip"], key).saturating_sub(count(&before.1["spawnedByClip"], key));
        let (attack2, death) = (by_clip("siegebeast1 attack2"), by_clip("siegebeast1 death"));
        println!("STOMP server overlays {} clip effects {}", overlays["server"], clipfx["spawnedByClip"]);
        let checks = [
            ("stomp shake registered", shake.is_some()),
            ("stomp siege_beast_dust overlay started once", dust == 1),
            ("stomp attack2 clip effect started once", attack2 == 1),
            ("both beasts start their two death clip effects", death >= 4),
            ("imp rides beast A", rides.1 > 0 && rides.0 == rides.1),
            ("imp rides beast A while it dies", rides_dying.1 > 0 && rides_dying.0 == rides_dying.1),
            ("imp on its own ground after the jump", off_ground.1 > 0 && off_ground.0 == off_ground.1),
            ("imp survives the beasts", survives.1 > 0 && survives.0 == survives.1),
        ];
        for (name, ok) in checks {
            println!("STOMP {name}: {}", if ok { "PASS" } else { "FAIL" });
        }
        if let (Some(b), Some(i)) = (stored(BEAST_A), stored(IMP)) {
            println!("STOMP final beast pos {:?} imp pos {:?}", b.0, i.0);
        }
        println!("STOMP rides {rides:?} rides_dying {rides_dying:?} off_ground {off_ground:?} survives {survives:?} last beast {:?} imp {:?}", stored(BEAST_A), stored(IMP));
        let complete = capture_complete(&schedule, &dumps);
        let facing_ok = attack_facing.is_some_and(|f| (f - face_a).cos() > 0.9999);
        println!("STOMP complete={complete} attack facing={attack_facing:?} expected={face_a}");
        let failed = checks.iter().filter(|(_, ok)| !ok).count()
            + usize::from(!complete) + usize::from(!facing_ok);
        let index = serde_json::json!({"seed": a.seed, "level": a.level, "extent": [1920, 1080], "start_hd": start, "shake": format!("{shake:?}").replacen("CastShake {", "CastShake {", 1),
            "castoverlay": overlays, "clipfx": clipfx, "counts": {"dust": dust, "attack2": attack2, "death": death},
            "capture_complete": complete, "attack_facing": attack_facing, "expected_facing": face_a, "facing_ok": facing_ok,
            "events": trace, "checks": checks.iter().map(|(n, ok)| serde_json::json!({"check": n, "pass": ok})).collect::<Vec<_>>(),
            "frames_total": frames.get(), "seconds": t0.elapsed().as_secs_f32(), "frames": dumps});
        std::fs::write(a.out.join("index.json"), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
        println!("STOMP done {:.1} s, {failed} failed, {} frames", t0.elapsed().as_secs_f32(), frames.get());
        d2r_render::batch_exit::finish("STOMP", if failed == 0 { 0 } else { 2 });
    }

    #[test]
    #[ignore = "GPU: run under gpu_run with D2R_STOMP_GPU"]
    fn stomp_gpu_harness() {
        match run() {
            Ok(code) => d2r_render::batch_exit::finish("STOMP", code),
            Err(e) => panic!("client-stomp: {e}"),
        }
    }
}
