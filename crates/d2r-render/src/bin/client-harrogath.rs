//! Compare Harrogath unit placement with and without the original ground ray using the gameplay camera
//! and cursor picking in one headless 1920x1080 launch.
//!
//! Opens `WorldScene` as d2r-client does (default level 109, seed 1014991838) with a Barbarian local
//! hero drawn by the other player path and an Act V hireling fed as a server unit beside it. Every case is captured
//! with the unit ray off (`unit_ray::set_batch(false)`: the previous planar draw, straight above the logical
//! point) and on. Positions are act subtiles, as the server publishes them.
//!
//!     client-harrogath --root <installed root> --out <dir> [--seed N] [--level 109] [--case name:x,y ...]
//!
//! Repeat `--case` to replace the Harrogath cases with positions in act subtiles (x, y), for example the
//! Rogue Encampment stash. Custom cases draw only the hero unless `--unit-at` supplies a unit offset.
//!
//! `--case name:box=<targetId>[+dx,dy][@ms]` places the hero at the centre of the loaded roof fade INSIDE box with
//! that targetId (`roof_boxes`), offset by (dx, dy) subtiles; the box must be loaded by an earlier case (for
//! example `start`). `@ms` (any case form) takes the unit-ray-off frame `ms` milliseconds after the hero was placed
//! instead of after the settle, for example the middle of the 0.5 s roof fade; the unit-ray-on frame follows after
//! the usual settle. Append `~N` to a case instead of `@ms` to capture N frames with the unit ray on.
//! The world clock advances by 1/60 s per frame from placement. Capture starts after the host reports readiness.
//! Sequence files use `<n>-<case>-s<i>.png`. After capture, `std::mem::forget` skips the `WorldScene` destructor
//! because dropping the world has blocked process shutdown.
//!
//! Output: `<out>/<case>-<off|on>.png` and `<out>/index.json` (per frame: the hero's logical subtile, the cursor pick
//! at the screen centre and at the hero's drawn foot, the hireling's stage result).

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    let code = match imp::run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("client-harro: {e}");
            1
        }
    };
    d2r_render::batch_exit::finish("HARRO", code)
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    eprintln!("client-harro needs Windows and the map-viewer feature");
    std::process::exit(1);
}

#[cfg(all(windows, feature = "map-viewer"))]
mod imp {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use d2r_render::world_frame::{LocalHero, WorldFrameHost, WorldKind, WorldOpenOptions, WorldUnit, WorldUnitCommand};
    use d2r_render::world_host::client::WorldScene;

    const ME: u32 = 1;
    const BARBARIAN: u8 = 4;
    /// The installed monstats row of an Act V hireling (`act5hire2`, monstats.txt).
    const HIRELING: &str = "act5hire2";
    /// Each case gives the name, hero position in act subtiles and optional hireling offset in subtiles.
    /// The waypoint case uses the waypoint arrival tile. The stash case places the hero in front of the Bank at (5124, 5057).
    const CASES: [(&str, [u16; 2], Option<[i16; 2]>); 4] = [
        ("arrival", [5098, 5023], Some([3, 1])),
        ("waypoint", [5113, 5068], None),
        ("stash", [5121, 5060], None),
        ("stair", [5104, 5030], Some([-2, 2])),
    ];
    const SETTLE_MS: u64 = 700;

    struct Args {
        root: PathBuf,
        out: PathBuf,
        seed: u32,
        level: String,
        cases: Vec<(String, [u16; 2])>,
        /// Per `--case`: the roof box target and subtile offset (`box=`) and the early grab time (`@ms`).
        case_box: Vec<(Option<(String, [i16; 2])>, Option<u64>)>,
        /// Number of frames in the fixed-clock sequence for each `--case` (`~N`).
        case_seq: Vec<Option<u32>>,
        /// Hold these overlay.txt rows on the hero from the start of the case (`--hold 66`) to reproduce
        /// server-held shrine state overlays offline (`HOLDS`).
        holds: Vec<u16>,
        /// With `--prepare`, build the cast and object-effect catalogues on the CPU and exit before opening
        /// a device. This keeps cache rebuilds out of GPU timing.
        prepare: bool,
        /// The server unit's monstats row (`--unit warriv1`, defaults to the Act V hireling).
        unit: String,
        /// For custom cases, offset the unit from the hero by this many subtiles (`--unit-at 3,2`).
        /// Cases with a unit also report cursor hits across the frame (`HARRO hover`).
        unit_at: Option<[i16; 2]>,
    }

    fn args() -> Result<Args, String> {
        let mut a = Args { root: ".".into(), out: "client-harro".into(), seed: 1_014_991_838, level: "109".into(), cases: Vec::new(), case_box: Vec::new(), case_seq: Vec::new(), holds: Vec::new(), prepare: false, unit: HIRELING.into(), unit_at: None };
        let mut it = std::env::args().skip(1);
        while let Some(k) = it.next() {
            let mut v = || it.next().ok_or(format!("{k} needs a value"));
            match k.as_str() {
                "--root" => a.root = v()?.into(),
                "--out" => a.out = v()?.into(),
                "--seed" => a.seed = v()?.parse().map_err(|e| format!("--seed: {e}"))?,
                "--level" => a.level = v()?,
                "--prepare" => a.prepare = true,
                "--unit" => a.unit = v()?,
                "--unit-at" => {
                    let s = v()?;
                    let (x, y) = s.split_once(',').ok_or("--unit-at dx,dy")?;
                    a.unit_at = Some([x.parse().map_err(|e| format!("--unit-at x: {e}"))?, y.parse().map_err(|e| format!("--unit-at y: {e}"))?]);
                }
                "--hold" => a.holds.push(v()?.parse().map_err(|e| format!("--hold: {e}"))?),
                "--case" => {
                    let s = v()?;
                    let (name, at) = s.split_once(':').ok_or("--case name:x,y")?;
                    let (at, seq) = match at.split_once('~') {
                        Some((at, n)) => (at, Some(n.parse::<u32>().map_err(|e| format!("--case ~N: {e}"))?)),
                        None => (at, None),
                    };
                    a.case_seq.push(seq);
                    let (at, early) = match at.split_once('@') {
                        Some((at, ms)) => (at, Some(ms.parse::<u64>().map_err(|e| format!("--case @ms: {e}"))?)),
                        None => (at, None),
                    };
                    if let Some(b) = at.strip_prefix("box=") {
                        let (id, off) = b.split_once('+').unwrap_or((b, "0,0"));
                        let (x, y) = off.split_once(',').ok_or("--case name:box=<targetId>+dx,dy")?;
                        let off = [x.parse().map_err(|e| format!("--case box dx: {e}"))?, y.parse().map_err(|e| format!("--case box dy: {e}"))?];
                        a.cases.push((name.into(), [0, 0]));
                        a.case_box.push((Some((id.into(), off)), early));
                        continue;
                    }
                    a.case_box.push((None, early));
                    // `name:start` = the generated level's plan start (a level without a known subtile,
                    // for example Arreat Summit 120, which has no waypoint).
                    if at == "start" {
                        a.cases.push((name.into(), [0, 0]));
                        continue;
                    }
                    let (x, y) = at.split_once(',').ok_or("--case name:x,y")?;
                    a.cases.push((name.into(), [x.parse().map_err(|e| format!("--case x: {e}"))?, y.parse().map_err(|e| format!("--case y: {e}"))?]));
                }
                _ => return Err(format!("unknown option {k}")),
            }
        }
        Ok(a)
    }

    /// One frame; with `--hold` rows, each row starts on the local hero once its program is ready and follows the
    /// hero's pose (the server state hold of a used shrine).
    fn held_frame(host: &mut WorldScene, present: &mut Present<'_>, holds: &[u16], serials: &mut Vec<Option<u64>>) -> Result<(), String> {
        use d2r_render::world_frame::unit_overlay::{StagedOverlays, StagedOverlayOwner};
        if holds.is_empty() {
            host.frame(present)?;
            return Ok(());
        }
        serials.resize(holds.len(), None);
        let mut update = |s: &mut dyn StagedOverlays| {
            let Some(pose) = s.overlay_pose(StagedOverlayOwner::Local(ME)) else { return };
            for (row, serial) in holds.iter().zip(serials.iter_mut()) {
                match *serial {
                    Some(id) if s.overlay_playing(id) => s.follow_overlay(id, pose),
                    _ if s.overlay_ready(*row) => *serial = s.start_overlay(*row, pose),
                    _ => {}
                }
            }
        };
        host.frame_with_unit_overlays(present, Some(&mut update))?;
        Ok(())
    }

    fn worn() -> Vec<(String, String)> {
        ["cap:head", "qui:tors", "axe:rarm", "axe:larm"].iter().map(|s| {
            let (c, l) = s.split_once(':').unwrap();
            (c.to_string(), l.to_string())
        }).collect()
    }

    /// d2r-client `world_feed::ground_hd`: act subtiles to act HD.
    fn hd([x, y]: [u16; 2]) -> [f32; 2] {
        [f32::from(x) * 2., f32::from(y) * 2.]
    }

    /// The screen pixel of a world point under the host's view projection (column-major).
    fn project(vp: &[f32; 16], p: [f32; 3]) -> Option<[f32; 2]> {
        let c: [f32; 4] = std::array::from_fn(|r| vp[r] * p[0] + vp[4 + r] * p[1] + vp[8 + r] * p[2] + vp[12 + r]);
        (c[3] > 0.).then(|| [(c[0] / c[3] * 0.5 + 0.5) * 1920., (0.5 - c[1] / c[3] * 0.5) * 1080.])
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
                label: Some("client-harro readback"),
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

    fn hireling_kind(id: &str) -> Result<(String, String), String> {
        let files = d2r_assets::gamefiles::active().ok_or("no installed game files")?;
        let catalog = d2r_assets::monster_catalog::MonsterCatalog::load(files, "enUS");
        let entry = catalog.by_id(id).ok_or(format!("{id}: no monstats row"))?;
        let token = entry.hd_token.clone().ok_or(format!("{id}: no HD token"))?;
        let entity = catalog.entity(entry.class).map_err(|e| e.to_string())?;
        Ok((token, entity.path))
    }

    pub fn run() -> Result<i32, String> {
        let a = args()?;
        let t0 = Instant::now();
        let look = worn();
        std::fs::create_dir_all(&a.out).map_err(|e| e.to_string())?;
        d2r_assets::gamefiles::init_from_env().map_err(|e| e.0)?;
        if a.prepare {
            // Under the world host's scope: the cast entry key then carries the world-only tag and matches the hold's.
            let (cast, cat, notes) = d2r_render::world_host::client::prepare_as_world(|| {
                let mut cat = d2r_render::map_particles::Catalogue { effects: Default::default() };
                d2r_render::map_particles::cast::extend_catalogue(&mut cat, &a.root);
                let cast = cat.effects.len();
                let notes = d2r_render::world_host::object_fx::extend_catalogue(&mut cat, &a.root, true);
                (cast, cat, notes)
            })?;
            println!("HARRO prepared on the CPU {:.1} s: {cast} cast effects, {} with object effects ({} notes)", t0.elapsed().as_secs_f32(), cat.effects.len(), notes.len());
            return Ok(0);
        }
        let mut early = d2r_render::world_host::others::Others::new(a.root.clone());
        early.prewarm(BARBARIAN, &look);
        let grab = Rc::new(RefCell::new(Grab::default()));
        let mut present = present_into(grab.clone());
        let present: &mut Present<'_> = &mut present;
        let mut frames = 0u64;
        let mut host = WorldScene::open(WorldOpenOptions {
            root: a.root.clone(),
            extent: [1920, 1080],
            backend: "dx12".into(),
            seed: a.seed,
            level: a.level.clone(),
            difficulty: "0".into(),
        })?;
        let unit_id = a.unit.clone();
        let hireling = hireling_kind(&unit_id);
        // The install list takes the hireling (an enemy-folder token); another fed unit (an NPC such as `warriv1`, whose
        // entity is under data/hd/character/npc) loads on demand from its catalogue entity, as in the connected client.
        if let Ok((token, _)) = hireling_kind(HIRELING) {
            let install = host.install_monsters(&[WorldKind { monstats: HIRELING.into(), hd_token: token.clone() }], 64)?;
            println!("HARRO hireling kind {HIRELING} token {token}: loaded {:?} withheld {:?}; fed unit {unit_id} {:?}", install.loaded, install.withheld, hireling.as_ref().map(|h| &h.1));
        } else {
            println!("HARRO hireling WITHHELD: {:?}", hireling.as_ref().err());
        }
        let device = host.device().clone();
        type CaseBox = (Option<(String, [i16; 2])>, Option<u64>);
        let cases: Vec<(String, [u16; 2], Option<[i16; 2]>, CaseBox)> = if a.cases.is_empty() {
            CASES.iter().map(|(n, at, m)| (n.to_string(), *at, *m, (None, None))).collect()
        } else {
            a.cases.iter().zip(&a.case_box).map(|((n, at), b)| (n.clone(), *at, a.unit_at, b.clone())).collect()
        };
        let result = (|| -> Result<i32, String> {
        let mut rows = Vec::new();
        for (n, (name, at, merc, (roof_box, grab_ms))) in cases.iter().enumerate() {
            let name = name.as_str();
            let boxed = match roof_box {
                Some((id, off)) => {
                    let mut found = None;
                    let deadline = Instant::now() + Duration::from_secs(20);
                    while found.is_none() {
                        let boxes = host.roof_boxes();
                        found = boxes.iter().find(|(t, _, _)| t == id).map(|(_, c, _)| *c);
                        if found.is_none() {
                            if Instant::now() > deadline {
                                return Err(format!("{name}: roof box {id} not loaded; loaded {boxes:?}"));
                            }
                            frames += 1;
                            host.frame(&mut *present)?;
                        }
                    }
                    let c = found.unwrap_or_default();
                    let s = [(i32::from(c[0]) + i32::from(off[0])) as u16, (i32::from(c[1]) + i32::from(off[1])) as u16];
                    println!("HARRO {name} roof box {id} centre {c:?} offset {off:?} hero {s:?} (loaded {:?})", host.roof_boxes());
                    Some(s)
                }
                None => None,
            };
            let at = &boxed.unwrap_or(*at);
            let start = if *at == [0, 0] {
                let plan = d2r_render::world_host::generated::plan_start().ok_or("no plan start")?;
                host.plan_to_act_hd(plan)
            } else {
                hd(*at)
            };
            let seq = a.case_seq.get(n).copied().flatten();
            if seq.is_some() {
                host.set_fixed_dt(Some(1.0 / 60.0));
            }
            host.set_focus(start);
            host.set_local_hero(Some(LocalHero { player: ME, class: BARBARIAN, ground_hd: start }));
            let placed = Instant::now();
            let frames_placed = frames;
            if n == 0 {
                host.install_others(std::mem::replace(&mut early, d2r_render::world_host::others::Others::new(a.root.clone())));
                host.player_class(BARBARIAN);
                host.set_local_worn(Some(look.clone()));
            }
            let mut commands = vec![WorldUnitCommand::Reset];
            if let (Some(off), Ok((_, path))) = (merc, &hireling) {
                let sub = [at[0] as i32 + i32::from(off[0]), at[1] as i32 + i32::from(off[1])];
                commands.push(WorldUnitCommand::Spawn(WorldUnit {
                    server_id: 100 + n as u32, generation: 1, monstats: unit_id.clone(), entity_path: path.clone(),
                    ground_xz: [sub[0] as f32 * 2., sub[1] as f32 * 2.], destination_xz: None, speed_xz: None,
                    facing: Some(std::f32::consts::FRAC_PI_4), monmode: 1, corpse_hidden: false, mode_token: 0, skill: None, life: 1.,
                    hit_class: None, ghostly_mode: None, parts: None,
                    color_shift: None, frozen: false, shattered: false,
                }));
            }
            let feed = host.feed_units(commands);
            let deadline = Instant::now() + Duration::from_secs(if n == 0 { 240 } else { 30 });
            loop {
                frames += 1;
                host.frame(&mut *present)?;
                if host.resident() && host.player_ready() && host.other_clip(ME).is_some() {
                    break;
                }
                if Instant::now() > deadline {
                    return Err(format!("{name}: resident {} ready {} clip {:?}", host.resident(), host.player_ready(), host.other_clip(ME)));
                }
            }
            println!("HARRO {name} ready {:.1} s after {frames} frames (spawned {})", t0.elapsed().as_secs_f32(), feed.spawned);
            let mut serials: Vec<Option<u64>> = Vec::new();
            if let Some(count) = seq {
                d2r_render::unit_ray::set_batch(true);
                for i in 0..count {
                    let k = frames - frames_placed;
                    grab.borrow_mut().want = true;
                    frames += 1;
                    held_frame(&mut host, &mut *present, &a.holds, &mut serials)?;
                    let file = format!("{n}-{name}-s{i:03}.png");
                    let saved = save(&grab, Some(&device), &a.out.join(&file));
                    if let Err(e) = &saved {
                        println!("HARRO {name} seq {i} SAVE {e}");
                    }
                    rows.push(serde_json::json!({"case": name, "seq": i, "frame_after_placed": k, "world_ms": (k as f64 * 1000.0 / 60.0), "file": file, "saved": saved.is_ok(), "hero_subtile": at}));
                }
                println!("HARRO {name} sequence {count} frames at 1/60 s from frame {} after the placement", frames - frames_placed - u64::from(count));
                host.set_fixed_dt(None);
                continue;
            }
            for on in [false, true] {
                d2r_render::unit_ray::set_batch(on);
                let settle = Instant::now();
                match grab_ms.filter(|_| !on) {
                    Some(ms) => {
                        while placed.elapsed() < Duration::from_millis(ms) {
                            frames += 1;
                            held_frame(&mut host, &mut *present, &a.holds, &mut serials)?;
                        }
                    }
                    None => {
                        while settle.elapsed() < Duration::from_millis(SETTLE_MS) || host.unit_stage().drawn == 0 && merc.is_some() && settle.elapsed() < Duration::from_secs(8) {
                            frames += 1;
                            held_frame(&mut host, &mut *present, &a.holds, &mut serials)?;
                        }
                    }
                }
                println!("HARRO {name} grab {} ms after the hero was placed (inside {:?})", placed.elapsed().as_millis(), host.roof_boxes().iter().filter(|b| b.2).map(|b| b.0.clone()).collect::<Vec<_>>());
                grab.borrow_mut().want = true;
                frames += 1;
                held_frame(&mut host, &mut *present, &a.holds, &mut serials)?;
                println!("HARRO {name} holds {:?} serials {serials:?}", a.holds);
                let tag = if on { "on" } else { "off" };
                let file = format!("{n}-{name}-{tag}.png");
                let saved = save(&grab, Some(&device), &a.out.join(&file));
                let vp = host.view_projection();
                let foot = host.other_foot(ME);
                let foot_px = foot.and_then(|p| project(&vp, p));
                let centre = host.ground_target([960., 540.], [1920, 1080]);
                let at_foot = foot_px.and_then(|px| host.ground_target(px, [1920, 1080]));
                let stage = host.unit_stage();
                println!("HARRO {name} {tag}: hero {at:?} foot {foot:?} px {foot_px:?} pick(centre) {centre:?} pick(foot) {at_foot:?} units drawn {} held {:?} {}", stage.drawn, stage.held, saved.as_ref().err().map_or(String::new(), |e| format!("SAVE {e}")));
                // Compare cursor hits on a 4 px grid with the unit's drawn bounds when the ground ray is enabled.
                // Set `D2R_HOVER_BOX=0` to test only the posed mesh.
                let hover = merc.filter(|_| on).map(|_| {
                    let (mut r, mut n) = ([f32::MAX, f32::MAX, f32::MIN, f32::MIN], 0u32);
                    for y in (0..1080).step_by(4) {
                        for x in (0..1920).step_by(4) {
                            let p = [x as f32 + 0.5, y as f32 + 0.5];
                            if host.external_cursor_hits(p, [1920, 1080]).is_some_and(|h| !h.is_empty()) {
                                r = [r[0].min(p[0]), r[1].min(p[1]), r[2].max(p[0]), r[3].max(p[1])];
                                n += 1;
                            }
                        }
                    }
                    let bounds = host.external_bounds();
                    println!("HARRO hover {name} {unit_id}: hit rect {:?} ({n} grid px of 4x4, D2R_HOVER_BOX={:?}) drawn bounds {bounds:?}",
                        (n > 0).then_some(r), std::env::var("D2R_HOVER_BOX").ok());
                    serde_json::json!({"hit_rect": (n > 0).then_some(r), "hit_cells": n, "drawn_bounds": bounds})
                });
                rows.push(serde_json::json!({"case": name, "unit_ray": on, "hover": hover, "file": file, "saved": saved.is_ok(), "hero_subtile": at, "grab_ms": placed.elapsed().as_millis() as u64, "hero_foot": foot, "hero_foot_px": foot_px,
                    "pick_centre": centre, "pick_foot": at_foot, "units_drawn": stage.drawn, "units_held": format!("{:?}", stage.held), "hireling_offset": merc}));
            }
        }
        d2r_render::unit_ray::set_batch(true);
        let index = serde_json::json!({"seed": a.seed, "level": a.level, "extent": [1920, 1080], "worn": look, "hireling": hireling.as_ref().map(|h| h.1.clone()).map_err(|e| e.clone()),
            "frames_total": frames, "seconds": t0.elapsed().as_secs_f32(), "frames": rows});
        std::fs::write(a.out.join("index.json"), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
        println!("HARRO done {:.1} s, {frames} frames", t0.elapsed().as_secs_f32());
        Ok(0)
        })();
        // Skip the destructor that has hung at shutdown. The process exits via `finish` immediately afterward.
        std::mem::forget(host);
        result
    }
}
