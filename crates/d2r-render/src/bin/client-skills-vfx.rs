//! Skill effect frame strips through the connected client host path, headless 1920x1080, one launch.
//!
//! Opens `WorldScene` as d2r-client does, loads the stand-in corpse kinds (`install_monsters`) and runs each case
//! at a fixed 1/60 s frame step (`set_fixed_dt`), dumping frames by frame count after the cast call, so the strip
//! is independent of the dump stalls and can be laid beside a 60 fps retail capture frame by frame.
//!
//! Cases (Sorceress first, then Necromancer):
//! - `meteor`: Meteor 56 on open ground, every 3rd frame for 3.4 s (indicator cycles against the impact);
//! - `icebolt-wall`: Ice Bolt 39 toward the nearest missile barrier (collision bit 0x4) 5..60 sub-tiles away,
//!   every 2nd frame for 1.5 s; `icebolt-open`: the same on open ground, every 4th frame for 1.2 s;
//! - `glacial-wall`: Glacial Spike 55 toward the same wall, every 2nd frame for 1.5 s;
//! - `glacial-open`: Glacial Spike 55 on open ground, as `icebolt-open`;
//! - `ce-fetish` / `ce-zombie`: Corpse Explosion 74 on a dead (monmode DD) Fetish (small body) and Zombie (medium
//!   body) corpse. Before the cast one frame without and one with the corpse hover highlight
//!   (`corpse::set_external_hover`). Every frame from 0.2 s to 1.2 s, then 2, 3 and 5 s. The stand-in server
//!   (AUTHORED timing, no server) removes the corpse at [`CE_REMOVE_MS`].
//!
//!     client-skills-vfx --root <installed root> --out <dir> [--level 1] [--seed N] [--at x,z] [--cases a,b]
//!
//! Output: `<out>/<case>-f<frame>.png` and `<out>/index.json`. Exit 0 when every case was presented, 2 otherwise.

/// Also built as the `harness = false` test `client_skills_vfx` so the test build exports the exe; a test pass
/// (no `--root`) reports it ignored instead of opening a GPU world.
fn ignored_without_root() -> bool {
    let run = std::env::args().any(|a| a == "--root");
    if !run {
        println!("client-skillsvfx: ignored, GPU batch (run with --root <installed root> --out <dir> on the GPU lane)");
    }
    !run
}

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    if ignored_without_root() {
        return;
    }
    let run = std::thread::Builder::new().name("client-skills-vfx".into()).stack_size(16 * 1024 * 1024).spawn(imp::run)
        .map_err(|e| format!("spawn: {e}")).and_then(|h| h.join().map_err(|_| "the batch thread panicked".to_string())).and_then(|r| r);
    let code = match run {
        Ok(code) => code,
        Err(e) => {
            eprintln!("client-skillsvfx: {e}");
            1
        }
    };
    d2r_render::batch_exit::finish("SKILLSVFX", code)
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    if ignored_without_root() {
        return;
    }
    eprintln!("client-skillsvfx needs Windows and the map-viewer feature");
    std::process::exit(1);
}

#[cfg(all(windows, feature = "map-viewer"))]
mod imp {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use d2r_render::world_frame::{
        server_key, LocalHero, PlayerCast, WorldFrameHost, WorldKind, WorldOpenOptions, WorldUnit, WorldUnitCommand,
    };
    use d2r_render::world_host::client::WorldScene;

    const STEP: f32 = 1.0 / 60.0;
    const SORCERESS: u8 = 1;
    const NECROMANCER: u8 = 2;
    const RESET_SETTLE_MS: u64 = 400;
    /// Missile barrier bit of the collision grid (Ice Bolt and Glacial Spike: CollideType 3).
    const MISSILE_BARRIER: u16 = 0x4;
    const HD_PER_SUBTILE: f32 = 2.0;
    /// Open-ground target and corpse place, HD units from the start point.
    const OPEN_OFFSET: [f32; 2] = [10.0, 6.0];
    const CORPSE_OFFSET: [f32; 2] = [8.0, 4.0];
    /// The stand-in server removes the exploded corpse this long after the cast call (AUTHORED).
    const CE_REMOVE_MS: u64 = 300;

    #[derive(Clone, Copy, PartialEq)]
    enum Aim {
        Open,
        Wall,
        Corpse(&'static str),
    }

    struct Case {
        name: &'static str,
        class: u8,
        skill: u32,
        aim: Aim,
        /// Dumped frames after the cast call (60 Hz frame count).
        frames: fn() -> Vec<u32>,
    }

    fn every(step: u32, from: u32, to: u32) -> Vec<u32> {
        (from..=to).step_by(step as usize).collect()
    }

    const CASES: [Case; 7] = [
        Case { name: "meteor", class: SORCERESS, skill: 56, aim: Aim::Open, frames: meteor_frames },
        Case { name: "icebolt-wall", class: SORCERESS, skill: 39, aim: Aim::Wall, frames: wall_frames },
        Case { name: "icebolt-open", class: SORCERESS, skill: 39, aim: Aim::Open, frames: open_frames },
        Case { name: "glacial-wall", class: SORCERESS, skill: 55, aim: Aim::Wall, frames: wall_frames },
        Case { name: "glacial-open", class: SORCERESS, skill: 55, aim: Aim::Open, frames: open_frames },
        Case { name: "ce-fetish", class: NECROMANCER, skill: 74, aim: Aim::Corpse("fetish2"), frames: ce_frames },
        Case { name: "ce-zombie", class: NECROMANCER, skill: 74, aim: Aim::Corpse("zombie1"), frames: ce_frames },
    ];

    fn meteor_frames() -> Vec<u32> {
        every(3, 0, 204)
    }

    fn wall_frames() -> Vec<u32> {
        every(2, 0, 90)
    }

    fn open_frames() -> Vec<u32> {
        every(4, 0, 72)
    }

    fn ce_frames() -> Vec<u32> {
        let mut f = every(1, 12, 72);
        f.extend([120, 180, 300]);
        f
    }

    struct Args {
        root: PathBuf,
        out: PathBuf,
        seed: u32,
        level: String,
        at: [f32; 2],
        cases: Vec<&'static str>,
    }

    fn args() -> Result<Args, String> {
        let mut a = Args { root: ".".into(), out: "client-skillsvfx".into(), seed: 0x1300, level: "1".into(), at: [-24.0, 24.0], cases: CASES.iter().map(|c| c.name).collect() };
        let mut it = std::env::args().skip(1);
        while let Some(k) = it.next() {
            let mut v = || it.next().ok_or(format!("{k} needs a value"));
            match k.as_str() {
                "--root" => a.root = v()?.into(),
                "--out" => a.out = v()?.into(),
                "--seed" => a.seed = v()?.parse().map_err(|e| format!("--seed: {e}"))?,
                "--level" => a.level = v()?,
                "--at" => {
                    let v: Vec<f32> = v()?.split(',').map(|s| s.trim().parse::<f32>().map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
                    a.at = [*v.first().ok_or("--at x,z")?, *v.get(1).ok_or("--at x,z")?];
                }
                "--cases" => {
                    let want: Vec<String> = v()?.split(',').map(|s| s.trim().to_owned()).collect();
                    a.cases = CASES.iter().map(|c| c.name).filter(|n| want.iter().any(|w| w == n)).collect();
                }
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
                label: Some("client-skillsvfx readback"),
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

    fn step(host: &mut WorldScene, present: &mut Present<'_>, frames: &std::cell::Cell<u64>) -> Result<bool, String> {
        frames.set(frames.get() + 1);
        Ok(host.frame(present)?.presented)
    }

    fn settle(host: &mut WorldScene, present: &mut Present<'_>, frames: &std::cell::Cell<u64>, ms: u64) -> Result<(), String> {
        let at = Instant::now();
        while at.elapsed() < Duration::from_millis(ms) {
            step(host, present, frames)?;
        }
        Ok(())
    }

    fn dump(host: &mut WorldScene, present: &mut Present<'_>, frames: &std::cell::Cell<u64>, grab: &Rc<RefCell<Grab>>, path: &Path) -> Result<(), String> {
        grab.borrow_mut().want = true;
        step(host, present, frames)?;
        let device = host.device().clone();
        save(grab, &device, path)
    }

    /// The local hero of `class` (a new world's first frame, then the confirmed 0x59 class), ready to cast.
    fn hero(host: &mut WorldScene, class: u8, start: [f32; 2], present: &mut Present<'_>, frames: &std::cell::Cell<u64>) -> Result<(), String> {
        host.reset_player();
        host.set_local_hero(Some(LocalHero { player: 1, class, ground_hd: start }));
        host.player_class(class);
        if class != SORCERESS {
            // A hero of another class draws dressed, through the other player path (as d2r-client with worn items).
            host.set_local_worn(Some(Vec::new()));
        }
        let probe = PlayerCast { skill: u32::MAX, target_xz: start };
        // The other classes draw through the other-player path, whose readiness the probe cast reports.
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            step(host, present, frames)?;
            match host.player_cast(probe) {
                Ok(()) => break,
                Err(e) if e.contains("loading") || e.contains("no player avatar") => {
                    if Instant::now() > deadline {
                        return Err(format!("class {class} avatar not ready in 120 s: {e}"));
                    }
                }
                // The probe is no skill: any other refusal comes from a hero that is drawn.
                Err(e) => {
                    println!("SKILLSVFX class {class} probe: {e}");
                    break;
                }
            }
        }
        settle(host, present, frames, if class == SORCERESS { 1500 } else { 3000 })
    }

    /// The nearest missile barrier from `start` (act HD) along 32 directions, 5..60 sub-tiles away: (act HD point,
    /// sub-tiles, cell bits).
    fn wall(host: &WorldScene, start: [f32; 2]) -> Option<([f32; 2], f32, u16)> {
        // The plan collision loads on the first route query (as the client's first walk click).
        let sub = [(start[0] / HD_PER_SUBTILE) as u16, (start[1] / HD_PER_SUBTILE) as u16];
        let _ = host.walk_route(sub, sub);
        let Some(planner) = host.walk_planner() else {
            println!("SKILLSVFX wall search: no plan collision grid");
            return None;
        };
        let cell = |p: [f32; 2]| [(p[0] / HD_PER_SUBTILE).floor() as i64 - planner.origin[0], (p[1] / HD_PER_SUBTILE).floor() as i64 - planner.origin[1]];
        let mut best: Option<([f32; 2], f32, u16)> = None;
        for k in 0..32 {
            let a = k as f32 * std::f32::consts::TAU / 32.0;
            let dir = [a.cos(), a.sin()];
            for s in 1..=120 {
                let d = s as f32 * 0.5;
                let p = [start[0] + dir[0] * d * HD_PER_SUBTILE, start[1] + dir[1] * d * HD_PER_SUBTILE];
                let [x, z] = cell(p);
                let Some(bits) = planner.grid.bits(x, z) else { break };
                if bits & MISSILE_BARRIER != 0 {
                    if d >= 5.0 && best.is_none_or(|b| d < b.1) {
                        best = Some((p, d, bits));
                    }
                    break;
                }
            }
        }
        if best.is_none() {
            // Which collision bits the grid holds around the start (the search found no missile barrier).
            let [cx, cz] = cell(start);
            let mut count = [0u32; 16];
            let mut cells = 0u32;
            for z in cz - 60..=cz + 60 {
                for x in cx - 60..=cx + 60 {
                    if let Some(bits) = planner.grid.bits(x, z) {
                        cells += 1;
                        for (b, n) in count.iter_mut().enumerate() {
                            *n += u32::from(bits >> b & 1);
                        }
                    }
                }
            }
            println!("SKILLSVFX wall search: start cell {cx},{cz}, {cells} grid cells within 60, cells per bit 0..15 {count:?}");
        }
        best
    }

    fn corpse(server_id: u32, generation: u32, kind: &str, hd: &str, at: [f32; 2], token: u64) -> WorldUnit {
        WorldUnit {
            server_id, generation, monstats: kind.into(), entity_path: d2r_render::map_cows::entity_path(hd), ground_xz: at, destination_xz: None, speed_xz: None,
            facing: Some(std::f32::consts::FRAC_PI_2), monmode: 12, corpse_hidden: false, mode_token: token, skill: None, life: 0., hit_class: None, ghostly_mode: None, parts: None,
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
        let start = host.plan_to_act_hd([plan[0] + a.at[0], plan[1] + a.at[1]]);
        host.set_focus(start);
        // The HD entity token of each corpse kind from the installed monster catalog, as d2r-client resolves it.
        let files = d2r_assets::gamefiles::active().ok_or("no installed game files")?;
        let catalog = d2r_assets::monster_catalog::MonsterCatalog::load(files, "enUS");
        let kinds: Vec<WorldKind> = ["fetish2", "zombie1"]
            .iter()
            .map(|k| {
                let token = catalog.by_id(k).and_then(|e| e.hd_token.clone()).ok_or(format!("{k}: no monstats row or HD token"))?;
                Ok(WorldKind { monstats: (*k).into(), hd_token: token })
            })
            .collect::<Result<_, String>>()?;
        let install = host.install_monsters(&kinds, 16)?;
        println!("SKILLSVFX open level {} {:.1} s, start HD [{:.1}, {:.1}]; kinds loaded {:?} withheld {:?}", a.level, t0.elapsed().as_secs_f32(), start[0], start[1], install.loaded, install.withheld);
        let deadline = Instant::now() + Duration::from_secs(240);
        while !host.resident() {
            step(&mut host, &mut present, &frames)?;
            if Instant::now() > deadline {
                return Err("the world did not become resident in 240 s".into());
            }
        }
        let wall = wall(&host, start);
        println!("SKILLSVFX resident {:.1} s; wall {wall:?}", t0.elapsed().as_secs_f32());
        let open = [start[0] + OPEN_OFFSET[0], start[1] + OPEN_OFFSET[1]];
        let corpse_at = [start[0] + CORPSE_OFFSET[0], start[1] + CORPSE_OFFSET[1]];
        let mut rows = Vec::new();
        let mut refused = 0;
        let mut class = None;
        let mut generation = 0u32;
        for case in CASES.iter().filter(|c| a.cases.contains(&c.name)) {
            if class != Some(case.class) {
                hero(&mut host, case.class, start, &mut present, &frames)?;
                dump(&mut host, &mut present, &frames, &grab, &a.out.join(format!("class{}-idle.png", case.class)))?;
                class = Some(case.class);
            }
            println!("SKILLSVFX reset before {}: {}", case.name, host.reset_casts());
            settle(&mut host, &mut present, &frames, RESET_SETTLE_MS)?;
            let mut extra = serde_json::Map::new();
            let mut unit_key = None;
            let target = match case.aim {
                Aim::Open => open,
                Aim::Wall => match wall {
                    Some((p, _, _)) => p,
                    None => {
                        println!("SKILLSVFX {}: no missile barrier in reach, skipped", case.name);
                        rows.push(serde_json::json!({"case": case.name, "skipped": "no missile barrier 5..60 sub-tiles from the start"}));
                        continue;
                    }
                },
                Aim::Corpse(kind) => {
                    generation += 1;
                    let id = 0x5200 + generation;
                    let feed = host.feed_units(vec![WorldUnitCommand::Spawn(corpse(id, generation, kind, kinds.iter().find(|k| k.monstats == kind).map_or(kind, |k| k.hd_token.as_str()), corpse_at, u64::from(generation) << 8))]);
                    let deadline = Instant::now() + Duration::from_secs(60);
                    while host.unit_stage().drawn == 0 && Instant::now() < deadline {
                        step(&mut host, &mut present, &frames)?;
                    }
                    settle(&mut host, &mut present, &frames, 800)?;
                    let key = server_key(generation, id).ok_or("corpse key")?;
                    d2r_render::corpse::set_external_hover(None);
                    dump(&mut host, &mut present, &frames, &grab, &a.out.join(format!("{}-nohover.png", case.name)))?;
                    d2r_render::corpse::set_external_hover(Some(key));
                    dump(&mut host, &mut present, &frames, &grab, &a.out.join(format!("{}-hover.png", case.name)))?;
                    extra.insert("corpse".into(), serde_json::json!({"kind": kind, "spawned": feed.spawned, "refused": format!("{:?}", feed.refused), "drawn": host.unit_stage().drawn}));
                    unit_key = Some((id, generation));
                    corpse_at
                }
            };
            let dumps = (case.frames)();
            let last = *dumps.last().unwrap_or(&0);
            host.set_fixed_dt(Some(STEP));
            let result = host.player_cast(PlayerCast { skill: case.skill, target_xz: target });
            let mut dumped = Vec::new();
            let mut errors = Vec::new();
            let mut busy_seen = false;
            let mut removed = false;
            let device = host.device().clone();
            for frame in 0..=last {
                if let Some((id, generation)) = unit_key
                    && !removed
                    && u64::from(frame) * 1000 >= CE_REMOVE_MS * 60
                {
                    host.feed_units(vec![WorldUnitCommand::Remove { server_id: id, generation }]);
                    d2r_render::corpse::set_external_hover(None);
                    removed = true;
                }
                let due = dumps.contains(&frame);
                if due {
                    grab.borrow_mut().want = true;
                }
                step(&mut host, &mut present, &frames)?;
                busy_seen |= host.player_busy();
                if due {
                    let path = a.out.join(format!("{}-f{frame:03}.png", case.name));
                    match save(&grab, &device, &path) {
                        Ok(()) => dumped.push(serde_json::json!({"file": path.file_name().unwrap().to_string_lossy(), "frame": frame, "ms": (frame as f32 * STEP * 1000.).round()})),
                        Err(e) => errors.push(e),
                    }
                }
            }
            host.set_fixed_dt(None);
            if let Some((id, generation)) = unit_key.filter(|_| !removed) {
                host.feed_units(vec![WorldUnitCommand::Remove { server_id: id, generation }]);
                d2r_render::corpse::set_external_hover(None);
            }
            if result.is_err() {
                refused += 1;
            }
            println!("SKILLSVFX {} skill {}: {} busy={busy_seen} frames={} {}", case.name, case.skill, match &result { Ok(()) => "presented".to_string(), Err(e) => format!("REFUSED {e}") },
                dumped.len(), errors.first().map_or(String::new(), |e| format!("dump error: {e}")));
            let mut row = serde_json::json!({"case": case.name, "class": case.class, "skill": case.skill, "target_hd": target, "refused": result.as_ref().err(),
                "busy": busy_seen, "frames": dumped, "errors": errors});
            row.as_object_mut().unwrap().extend(extra);
            rows.push(row);
        }
        let index = serde_json::json!({"seed": a.seed, "level": a.level, "extent": [1920, 1080], "step_s": STEP, "start_hd": start,
            "wall": wall.map(|(p, d, bits)| serde_json::json!({"hd": p, "subtiles": d, "bits": bits})), "kinds_loaded": install.loaded,
            "kinds_withheld": format!("{:?}", install.withheld), "frames_total": frames.get(), "seconds": t0.elapsed().as_secs_f32(), "cases": rows});
        std::fs::write(a.out.join("index.json"), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
        println!("SKILLSVFX done {:.1} s, {} cases, {refused} refused, {} frames", t0.elapsed().as_secs_f32(), rows.len(), frames.get());
        Ok(if refused == 0 { 0 } else { 2 })
    }
}
