//! Camp grass parity stills, headless, one launch for every view and variant.
//!
//! The user's top priority: the Rogue Encampment grass on seed 518106277 must match retail at the same spot. This
//! batch opens `WorldScene` as d2r-client does (no realm join; the client generates the same seed), places the
//! hero at each view's subtile position (the client HUD `POS`), lets the windows bind, and saves one full frame per
//! view and variant. Variants are run-time switches of `d2r_render::grass_probe` (diagnostics, OFF by default),
//! so every variant shares the build and the preload.
//!
//!     client-camp --root <installed root> --out <dir> [--seed 518106277] [--level 1] [--class 1]
//!                     [--views label:sx,sz;label:sx,sz] [--variants base;a+b] [--settle 120] [--extent 1920x1080]
//!                     [--zoom]   (one Zoom tap before the first view; use a settle of at least 30 frames)
//!                     [--time-frames N]   (after the shots: N frames at the first view, each waited to GPU completion; mean, median, p95)
//!                     [--seq label:frames]   (frame sequence at the first view and the first variant, every frame)
//!                     [--units id:@dx,dz:facing;...]   (pf: monsters / NPCs fed as server units, subtile offsets
//!                                                       from the first view)
//!                     [--others class:@dx,dz[:slot=code,..];...] (pf: other players standing; pf: worn items)
//!                     [--worn slot=code,...]            (pf: the local hero's worn items)
//!     A view at subtile `-1,-1` is the level's plan start; `label:p@px,pz` is a plan HD point (the drawn world x / z
//!     of the generated scene, e.g. a decal translation from the `D2R_DECAL_TRACE` trace); `label:%dense:k` /
//!     `label:%high:k` is the k-th densest cluster of resident preset decals (`%high`: decals more than 3 units above
//!     plan height 0, e.g. on walls; leaves excluded), resolved once the world is resident (diagnostics).
//!
//! fade: a view `label:@dx,dz` is relative to the plan start (subtiles), for seeded levels whose spots move with
//! the seed (e.g. Catacombs level 4 near its entry).
//!
//! `--class` other than 1 (Sorceress) draws the local hero through the other player path, as d2r-client does.
//!
//! Output: `<out>/<label>-<variant>.png` and `<out>/index.json`.

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    let code = match imp::run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("client-camp: {e}");
            1
        }
    };
    d2r_render::batch_exit::finish("CAMP", code)
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    eprintln!("client-camp needs Windows and the map-viewer feature");
    std::process::exit(1);
}

#[cfg(all(windows, feature = "map-viewer"))]
mod imp {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use d2r_render::locomotion::{HeroMotion, Locomotion as L};
    use d2r_render::world_frame::{
        LocalHero, OtherPlayer, OtherPlayerPose, PlayerCast, WorldFrameHost, WorldKind, WorldOpenOptions, WorldUnit, WorldUnitCommand,
    };
    use d2r_render::world_host::client::WorldScene;

    const DT: f32 = 1. / 30.;
    /// `%wp:L` views: subtile x tag (z = level id).
    const WAYPOINT_TAG: f32 = -3.0e6;
    const HD_PER_SUBTILE: f32 = 2.0; // d2r_game::units::HD_UNITS_PER_SUBTILE (client `world_feed::ground_hd`)

    struct Args {
        root: PathBuf,
        out: PathBuf,
        seed: u32,
        level: String,
        class: u8,
        views: Vec<(String, [f32; 2])>,
        /// Per view, the position is an offset from the plan start subtile (`label:@dx,dz`).
        rel: Vec<bool>,
        variants: Vec<String>,
        settle: u32,
        extent: [u32; 2],
        seq: Option<(String, u32)>,
        /// (monstats id, subtile offset from the first view, facing radians, pf state: "" | dead | ghost).
        units: Vec<(String, [f32; 2], f32, String)>,
        /// (class, subtile offset from the first view).
        others: Vec<(u8, [f32; 2], Vec<(String, String)>)>, // Worn (item code, slot) as the client feed
        worn: Option<Vec<(String, String)>>, // The local hero's worn (item code, slot)
        /// One Zoom tap before the first view (the camera eases to full zoom during the settle frames).
        zoom: bool,
        /// After the shots: frames timed at the first view (0 = none).
        time_frames: u32,
    }

    fn pair(v: &str, k: &str) -> Result<[f32; 2], String> {
        let v: Vec<f32> = v.split(',').map(|s| s.trim().parse::<f32>().map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
        Ok([*v.first().ok_or(format!("{k} x,z"))?, *v.get(1).ok_or(format!("{k} x,z"))?])
    }

    fn args() -> Result<Args, String> {
        let mut a = Args {
            root: ".".into(),
            out: "client-camp".into(),
            seed: 518_106_277,
            level: "1".into(),
            class: 1,
            views: vec![("start".into(), [4843.0, 5665.0])],
            rel: vec![false],
            variants: vec!["base".into()],
            settle: 120,
            extent: [1920, 1080],
            seq: None,
            units: vec![],
            others: vec![],
            worn: None,
            zoom: false,
            time_frames: 0,
        };
        let mut it = std::env::args().skip(1);
        while let Some(k) = it.next() {
            let mut v = || it.next().ok_or(format!("{k} needs a value"));
            match k.as_str() {
                "--root" => a.root = v()?.into(),
                "--out" => a.out = v()?.into(),
                "--seed" => a.seed = v()?.parse().map_err(|e| format!("--seed: {e}"))?,
                "--level" => a.level = v()?,
                "--class" => a.class = v()?.parse().map_err(|e| format!("--class: {e}"))?,
                "--views" => {
                    let items: Vec<(String, [f32; 2], bool)> = v()?
                        .split(';')
                        .filter(|s| !s.trim().is_empty())
                        .map(|s| {
                            let (l, p) = s.split_once(':').ok_or(format!("--views item {s:?}: label:sx,sz, label:@dx,dz, label:p@px,pz or label:%dense:k"))?;
                            let p = p.trim();
                            // receives_decals: `%dense:k` / `%high:k` = auto cluster, tagged as subtile x = -1e6 - mode, z = k.
                            if let Some(q) = p.strip_prefix('%') {
                                let (mode, k) = q.split_once(':').unwrap_or((q, "0"));
                                // `%wp:L` = the waypoint of level L (levels.txt id) in the plan, tagged as subtile x = -3e6.
                                if mode == "wp" {
                                    let level: f32 = k.trim().parse().map_err(|_| format!("--views item {s:?}: %wp:<level id>"))?;
                                    return Ok((l.trim().to_string(), [WAYPOINT_TAG, level], false));
                                }
                                let mode = match mode {
                                    "dense" => 0.0,
                                    "high" => 1.0,
                                    _ => return Err(format!("--views item {s:?}: %dense:k or %high:k")),
                                };
                                let k: f32 = k.trim().parse().map_err(|_| format!("--views item {s:?}: cluster index"))?;
                                return Ok((l.trim().to_string(), [-1.0e6 - mode, k], false));
                            }
                            // receives_decals (integrated as `p@`, pf owns `@`): `p@px,pz` = plan HD,
                            // tagged as subtile x <= -2 (resolved after open).
                            if let Some(q) = p.strip_prefix("p@") {
                                let v = pair(q, "--views")?;
                                return Ok((l.trim().to_string(), [-2.0 - v[0], v[1]], false));
                            }
                            let (rel, p) = p.strip_prefix('@').map_or((false, p), |r| (true, r));
                            Ok((l.trim().to_string(), pair(p, "--views")?, rel))
                        })
                        .collect::<Result<_, String>>()?;
                    a.rel = items.iter().map(|i| i.2).collect();
                    a.views = items.into_iter().map(|(l, p, _)| (l, p)).collect();
                }
                "--variants" => a.variants = v()?.split(';').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
                "--zoom" => a.zoom = true,
                "--time-frames" => a.time_frames = v()?.parse().map_err(|e| format!("--time-frames: {e}"))?,
                "--settle" => a.settle = v()?.parse().map_err(|e| format!("--settle: {e}"))?,
                "--extent" => {
                    let s = v()?;
                    let (w, h) = s.split_once('x').ok_or("--extent WxH")?;
                    a.extent = [w.parse().map_err(|e| format!("--extent: {e}"))?, h.parse().map_err(|e| format!("--extent: {e}"))?];
                }
                "--seq" => {
                    let s = v()?;
                    let (l, n) = s.split_once(':').ok_or("--seq label:frames")?;
                    a.seq = Some((l.to_string(), n.parse().map_err(|e| format!("--seq: {e}"))?));
                }
                "--units" => {
                    for item in v()?.split(';').filter(|s| !s.trim().is_empty()) {
                        // An `npc:` prefix names a town NPC; it is not a field separator.
                        let (npc, rest) = match item.trim().strip_prefix("npc:") { Some(r) => ("npc:", r), None => ("", item.trim()) };
                        let f: Vec<&str> = rest.split(':').collect();
                        let (id, off) = (f.first().ok_or("--units id:@dx,dz:facing")?, f.get(1).ok_or("--units id:@dx,dz:facing")?);
                        let facing = f.get(2).map(|v| v.trim().parse::<f32>().map_err(|e| format!("--units facing: {e}"))).transpose()?.unwrap_or(0.);
                        // An optional fourth field `dead` (monmode 12, a corpse), `ghost` (Ghostly, draw mode 1) or
                        // `invis` (the server state invis: external state flag EXT_STATE_INVIS, as the client forwards it).
                        let state = f.get(3).map(|v| v.trim().to_string()).unwrap_or_default();
                        if !["", "live", "dead", "ghost", "invis", "freeze", "cold", "poison", "demon"].contains(&state.split('+').next().unwrap_or("")) {
                            return Err(format!("--units state {state}: live, dead, ghost, invis, freeze, cold, poison or demon (bind_demon colour shift 130) (+pI=C part choices)"));
                        }
                        a.units.push((format!("{npc}{}", id.trim()), pair(off.trim().trim_start_matches('@'), "--units")?, facing, state));
                    }
                }
                "--worn" => {
                    a.worn = Some(v()?.split(',').filter(|w| !w.trim().is_empty()).map(|w| w.split_once('=').map(|(s, c)| (c.trim().to_string(), s.trim().to_string())).ok_or(format!("--worn {w}: slot=code"))).collect::<Result<Vec<_>, _>>()?);
                }
                "--others" => {
                    for item in v()?.split(';').filter(|s| !s.trim().is_empty()) {
                        let (c, rest) = item.split_once(':').ok_or("--others class:@dx,dz[:slot=code,...]")?;
                        let (off, worn) = rest.split_once(':').unwrap_or((rest, ""));
                        let worn = worn.split(',').filter(|w| !w.trim().is_empty()).map(|w| w.split_once('=').map(|(s, c)| (c.trim().to_string(), s.trim().to_string())).ok_or(format!("--others worn {w}: slot=code"))).collect::<Result<Vec<_>, _>>()?;
                        a.others.push((c.trim().parse().map_err(|e| format!("--others class: {e}"))?, pair(off.trim().trim_start_matches('@'), "--others")?, worn));
                    }
                }
                _ => return Err(format!("unknown option {k}")),
            }
        }
        if a.views.is_empty() || a.variants.is_empty() {
            return Err("no views or no variants".into());
        }
        for v in &a.variants {
            d2r_render::grass_probe::set(v)?;
        }
        d2r_render::grass_probe::set("base")?;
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
                label: Some("client-camp readback"),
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

    /// receives_decals (diagnostics): the k-th densest cluster of preset decal translations (count within
    /// +-30 plan HD, clusters at least 60 apart; `high`: y > 3; leaves excluded). (count, plan HD x / z).
    /// The plan HD position of the waypoint object of level `level` (preset objects whose objects.txt name or class
    /// names a waypoint, inside the level's plan rectangle).
    fn waypoint_plan_hd(level: i32) -> Option<[f32; 2]> {
        use d2r_map::generation::seed_world::level_ref;
        use d2r_render::world_host::generated as g;
        // Plan level names are display names ("Cold Plains"); level_ref takes the slug ("cold-plains").
        let slug = |n: &str| n.trim().to_ascii_lowercase().replace(' ', "-");
        let rect = g::plan_levels().iter().find(|(n, _)| level_ref(&slug(n)) == Some(level)).map(|(_, r)| *r);
        let inside = |s: [i64; 2]| {
            rect.is_some_and(|r| {
                let t = [s[0].div_euclid(5), s[1].div_euclid(5)];
                t[0] >= r[0] && t[1] >= r[1] && t[0] < r[0] + r[2] && t[1] < r[1] + r[3]
            })
        };
        let wp = |v: &str| v.to_ascii_lowercase().contains("waypoint");
        // Wilderness units resolve through objpreset.txt and objects.txt (DS1 version > 5 rule).
        let files = d2r_assets::gamefiles::active();
        let tables = files.and_then(|f| {
            let objects = d2r_game::objcol::ObjectCollisionTable::parse(&f.read("data/global/excel/objects.txt").ok()?).ok()?;
            let presets = d2r_game::objcol::ObjPresetMap::parse(&f.read("data/global/excel/objpreset.txt").ok()?, &objects).ok()?;
            Some((objects, presets))
        });
        g::with_plan(|p| {
            let mut found: Vec<(String, [i64; 2], [f32; 2])> = Vec::new();
            for u in p.preset_units.iter().filter(|u| u.unit_type == 2) {
                let s = [i64::from(u.subtile[0]), i64::from(u.subtile[1])];
                let name = format!("{:?}/{:?}", u.name, u.class);
                if (u.name.as_deref().is_some_and(wp) || u.class.as_deref().is_some_and(wp)) && inside(s) {
                    found.push((name, s, [u.hd[0] as f32, u.hd[1] as f32]));
                }
            }
            if let Some((objects, presets)) = &tables {
                let o = d2r_map::generation::world::ORIGIN_TILE;
                for u in p.wild.units.iter().filter(|u| u.unit_type == 2) {
                    let s = [(i64::from(u.room[0]) - o[0]) * 5 + i64::from(u.subtile[0]), (i64::from(u.room[1]) - o[1]) * 5 + i64::from(u.subtile[1])];
                    let Some(rec) = d2r_game::objcol::ds1_object_record(8, u32::from(p.act), u.id, presets) else { continue };
                    let Some(row) = objects.row(rec) else { continue };
                    if (wp(&row.name) || wp(&row.class)) && inside(s) {
                        found.push((format!("wild id {} record {rec} {}/{}", u.id, row.name, row.class), s, [s[0] as f32 * 2., s[1] as f32 * 2.]));
                    }
                }
            }
            println!("CAMP waypoint of level {level}: level rect {rect:?}, objects tables {}", tables.is_some());
            for (n, s, hd) in &found {
                println!("CAMP waypoint of level {level}: {n} at plan subtile {s:?}, plan HD {hd:?}");
            }
            found.first().map(|f| f.2)
        })
        .flatten()
    }

    fn decal_cluster(points: &[(String, [f32; 3])], high: bool, k: usize) -> Option<(usize, [f32; 2])> {
        let pts: Vec<&[f32; 3]> = points.iter().filter(|(e, p)| !e.starts_with("leaves") && (!high || p[1] > 3.0)).map(|(_, p)| p).collect();
        let mut best: Vec<(usize, [f32; 2])> = pts
            .iter()
            .map(|p| (pts.iter().filter(|q| (q[0] - p[0]).abs() < 30.0 && (q[2] - p[2]).abs() < 30.0).count(), [p[0], p[2]]))
            .collect();
        best.sort_by(|a, b| b.0.cmp(&a.0).then(a.1[0].total_cmp(&b.1[0])).then(a.1[1].total_cmp(&b.1[1])));
        let mut seen: Vec<(usize, [f32; 2])> = Vec::new();
        for c in best {
            if seen.iter().all(|s| (s.1[0] - c.1[0]).abs() >= 60.0 || (s.1[1] - c.1[1]).abs() >= 60.0) {
                seen.push(c);
            }
        }
        seen.get(k).copied()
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
        let mut host = WorldScene::open_with_avatar(
            WorldOpenOptions { root: a.root.clone(), extent: a.extent, backend: "dx12".into(), seed: a.seed, level: a.level.clone(), difficulty: "0".into() },
            Some(a.class),
        )?;
        let plan = d2r_render::world_host::generated::plan_start().ok_or("no plan start")?;
        let plan_start_hd = host.plan_to_act_hd(plan);
        println!(
            "CAMP open seed {} level {} {:.1} s, plan start act HD [{:.1}, {:.1}] = subtile [{:.1}, {:.1}]",
            a.seed,
            a.level,
            t0.elapsed().as_secs_f32(),
            plan_start_hd[0],
            plan_start_hd[1],
            plan_start_hd[0] / HD_PER_SUBTILE,
            plan_start_hd[1] / HD_PER_SUBTILE
        );
        // Views given as `@dx,dz` are offsets from the plan start subtile.
        let start_sub = [plan_start_hd[0] / HD_PER_SUBTILE, plan_start_hd[1] / HD_PER_SUBTILE];
        let views: Vec<(String, [f32; 2])> = a
            .views
            .iter()
            .zip(a.rel.iter().copied().chain(std::iter::repeat(false)))
            .map(|((l, p), rel)| (l.clone(), if rel { [(start_sub[0] + p[0]).round(), (start_sub[1] + p[1]).round()] } else { *p }))
            .collect();
        let class = a.class;
        let place = |host: &mut WorldScene, at: [f32; 2]| {
            host.set_focus(at);
            host.set_local_hero(Some(LocalHero { player: 1, class, ground_hd: at }));
        };
        // receives_decals: a view at subtile -1,-1 is the level's plan start.
        // `p@px,pz` views arrive as subtile x = -2 - px (plan HD, see `--views`).
        let origin_hd = host.plan_to_act_hd([0.0, 0.0]);
        let plan_hd = |p: [f32; 2]| [p[0] + origin_hd[0], p[1] + origin_hd[1]];
        let auto = |s: [f32; 2]| s[0] <= -1.0e6 && s[0] > -2.0e6;
        let hd = |s: [f32; 2]| {
            if s[0] == WAYPOINT_TAG {
                match waypoint_plan_hd(s[1] as i32) {
                    Some(p) => plan_hd(p),
                    None => {
                        println!("CAMP no waypoint of level {} in the plan; plan start", s[1]);
                        plan_start_hd
                    }
                }
            } else if s == [-1., -1.] || s[0] <= -1.0e6 {
                plan_start_hd
            } else if s[0] <= -2.0 {
                plan_hd([-2.0 - s[0], s[1]])
            } else {
                [s[0] * HD_PER_SUBTILE, s[1] * HD_PER_SUBTILE]
            }
        };
        println!("CAMP plan start plan HD [{:.1}, {:.1}]", plan[0], plan[1]);
        let first = hd(views[0].1);
        place(&mut host, first);
        let deadline = Instant::now() + Duration::from_secs(300);
        while !host.resident() {
            host.frame(&mut present)?;
            if Instant::now() > deadline {
                return Err("the world did not become resident in 300 s".into());
            }
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            host.frame(&mut present)?;
            match host.player_cast(PlayerCast { skill: u32::MAX, target_xz: first }) {
                Ok(()) => break,
                Err(e) if (e.contains("loading") || e.contains("no player avatar")) && Instant::now() < deadline => {}
                Err(e) => {
                    // the grass comparison does not need the hero model: report and continue
                    println!("CAMP avatar not ready ({e}); continuing without it");
                    break;
                }
            }
        }
        // The local hero of another class (other player path), monsters / NPCs and other players.
        if class != 1 {
            host.player_class(class);
            host.set_local_worn(Some(a.worn.clone().unwrap_or_default()));
        } else if let Some(w) = &a.worn {
            host.set_local_worn(Some(w.clone())); // The Sorceress hero's held items
        }
        // The first view resolved through hd() (plain subtile, `-1,-1` plan start or `p@` plan HD point).
        let base = [first[0] / HD_PER_SUBTILE, first[1] / HD_PER_SUBTILE];
        let mut spawned = 0usize;
        if !a.units.is_empty() {
            let files = d2r_assets::gamefiles::active().ok_or("no installed game files")?;
            let catalog = d2r_assets::monster_catalog::MonsterCatalog::load(files, "enUS");
            let mut kinds = Vec::new();
            let mut commands = vec![WorldUnitCommand::Reset];
            for (n, (id, off, facing, state)) in a.units.iter().enumerate() {
                // `state+pI=C+...` sets the unit's model part choice C of component I (the server's `0xAC`
                // components through the class lists, `PartSelection::resolve`; Act I tables), e.g. `live+p5=2+p7=2`.
                let mut tokens = state.split('+');
                let state = tokens.next().unwrap_or("");
                let picks: Vec<(usize, u8)> = tokens.filter_map(|t| { let (i, c) = t.strip_prefix('p')?.split_once('=')?; Some((i.parse().ok()?, c.parse().ok()?)) }).collect();
                // `npc:<id>`: a town NPC, its entity under `character/npc` (as d2r-client's NPC field).
                let (npc, id) = match id.strip_prefix("npc:") { Some(i) => (true, i.to_string()), None => (false, id.clone()) };
                let id = &id;
                let entry = catalog.by_id(id).ok_or(format!("{id}: no monstats row"))?;
                let token = entry.hd_token.clone().ok_or(format!("{id}: no HD token"))?;
                let entity_path = if npc {
                    d2r_assets::monster_catalog::entity_path(d2r_assets::monster_catalog::EntityFolder::Npc, &token)
                } else {
                    catalog.entity(entry.class).map_err(|e| e.to_string())?.path
                };
                // NPC kinds are not installed: the renderer loads an unlisted class on demand from the unit's entity path.
                if !npc && !kinds.iter().any(|k: &WorldKind| k.monstats == *id) {
                    kinds.push(WorldKind { monstats: id.clone(), hd_token: token });
                }
                let sub = [(base[0] + off[0]).round(), (base[1] + off[1]).round()];
                let parts = if picks.is_empty() { None } else {
                    let codes = entry.component_codes.as_ref().ok_or(format!("{id}: no monstats2 component lists"))?;
                    let mut choices = [0u8; 16];
                    for &(i, c) in &picks { if i < 16 { choices[i] = c; } }
                    let sel = d2r_assets::monster_catalog::parts::PartSelection::resolve(codes, &choices, &entry.base_id, Some(0));
                    println!("CAMP pf unit {n} {id} parts {:?}", sel.variants());
                    Some(std::sync::Arc::new(sel))
                };
                commands.push(WorldUnitCommand::Spawn(WorldUnit {
                    server_id: 200 + n as u32, generation: 1, monstats: id.clone(), entity_path: entity_path.clone(),
                    ground_xz: hd(sub), destination_xz: None, speed_xz: None,
                    facing: Some(*facing), monmode: if state == "dead" { 12 } else { 1 }, corpse_hidden: false, mode_token: 0, skill: None,
                    life: if state == "dead" { 0. } else { 1. },
                    hit_class: None, ghostly_mode: (state == "ghost").then_some(1), parts,
                    // The body colour shift the client picks for the state (wire state_cues: the highest
                    // states.txt colorpri; freeze and cold 108, poison 104), with the frozen pose for freeze.
                    color_shift: match state { "freeze" | "cold" => Some(108), "poison" => Some(104), "demon" => Some(130), _ => None }, frozen: state == "freeze", shattered: false,
                }));
                // The server state flags as the client forwards them (wire::fold_state_flags).
                {
                    use d2r_render::map_external_units as ext;
                    let flags = match state { "invis" => ext::EXT_STATE_INVIS, "freeze" => ext::EXT_STATE_FROZEN, "cold" => ext::EXT_STATE_COLD, "poison" => ext::EXT_STATE_POISON, _ => 0 };
                    if flags != 0 {
                        commands.push(WorldUnitCommand::StateFlags { server_id: 200 + n as u32, generation: 1, flags });
                    }
                }
            }
            let install = host.install_monsters(&kinds, 64)?;
            println!("CAMP pf unit kinds loaded {:?} withheld {:?}", install.loaded, install.withheld);
            let fed = host.feed_units(commands).spawned;
            // Units of withheld kinds are not drawn: wait for the loaded ones only.
            spawned = a.units.iter().filter(|(id, ..)| id.starts_with("npc:") || install.loaded.iter().any(|l| l == id)).count().min(fed);
        }
        if !a.others.is_empty() {
            let players = a.others.iter().enumerate().map(|(n, (c, off, worn))| OtherPlayer {
                id: 10 + n as u32, generation: 1, class: *c,
                ground_hd: hd([(base[0] + off[0]).round(), (base[1] + off[1]).round()]),
                pose: OtherPlayerPose::Loco(HeroMotion { mode: L::TownNeutral, rate: 1. }), worn: worn.clone(), corpse_of: None,
            }).collect();
            host.set_other_players(players);
        }
        if class != 1 || !a.units.is_empty() || !a.others.is_empty() {
            let deadline = Instant::now() + Duration::from_secs(60);
            loop {
                place(&mut host, first);
                host.set_local_motion(Some(HeroMotion { mode: L::TownNeutral, rate: 1. }));
                host.frame(&mut present)?;
                let hero = class == 1 || host.other_clip(1).is_some();
                let units = host.unit_stage().drawn >= spawned;
                let others = host.other_players_drawn()[0] >= a.others.len() + usize::from(class != 1);
                if (hero && units && others) || Instant::now() > deadline {
                    println!("CAMP pf hero {hero} units drawn {} of {spawned} others drawn {:?}", host.unit_stage().drawn, host.other_players_drawn());
                    break;
                }
            }
        }
        println!("CAMP ready {:.1} s", t0.elapsed().as_secs_f32());
        // receives_decals: resolve `%dense:k` / `%high:k` views from the resident preset decals.
        let points = host.preset_decal_points();
        // From the start-resolved `views` (pf `@dx,dz`), not the raw `a.views`.
        let resolved: Vec<[f32; 2]> = views
            .iter()
            .map(|(label, s)| {
                if !auto(*s) {
                    return hd(*s);
                }
                let high = s[0] <= -1.0e6 - 1.0;
                let at = decal_cluster(&points, high, s[1] as usize);
                match at {
                    Some((c, p)) => {
                        println!("CAMP view {label}: {} cluster {} = {c} decals at plan HD [{:.1}, {:.1}]", if high { "high" } else { "dense" }, s[1], p[0], p[1]);
                        plan_hd(p)
                    }
                    None => {
                        println!("CAMP view {label}: no {} cluster {} ({} resident decals); plan start", if high { "high" } else { "dense" }, s[1], points.len());
                        plan_start_hd
                    }
                }
            })
            .collect();
        let device = host.device().clone();
        host.set_fixed_dt(Some(DT));
        if a.zoom {
            d2r_render::camera::zoom::viewer::press_at(0.0);
            let on = d2r_render::camera::zoom::viewer::release_at(0.1);
            println!("CAMP zoom tap: toggled {on}");
        }
        let mut rows = Vec::new();
        for ((label, sub), &at) in views.iter().zip(&resolved) {
            for variant in &a.variants {
                d2r_render::grass_probe::set(variant)?;
                let deadline = Instant::now() + Duration::from_secs(120);
                let mut n = 0;
                loop {
                    place(&mut host, at);
                    host.set_local_motion(Some(HeroMotion { mode: L::TownNeutral, rate: 1. }));
                    host.frame(&mut present)?;
                    n += 1;
                    if n >= a.settle && (host.resident() || Instant::now() > deadline) {
                        break;
                    }
                }
                place(&mut host, at);
                grab.borrow_mut().want = true;
                host.frame(&mut present)?;
                let (w, h, rgb) = read(&grab, &device)?;
                let name = format!("{label}-{}.png", variant.replace('+', "_"));
                write_png(&a.out.join(&name), w, h, &rgb)?;
                println!("CAMP shot {name} at subtile [{:.1}, {:.1}] act HD [{:.1}, {:.1}] resident {} {:.1} s", sub[0], sub[1], at[0], at[1], host.resident(), t0.elapsed().as_secs_f32());
                let unit_casts = d2r_render::map_actor_shadow::unit_casters::last_draws();
                let refused = d2r_render::map_actor_shadow::unit_casters::last_refused();
                let held = d2r_render::map_actor_shadow::unit_casters::last_held();
                let mheld = d2r_render::map_actor_shadow::unit_casters::last_monster_held();
                println!("CAMP pf {name}: units drawn {} others drawn {:?} unit slice-1 caster draws {unit_casts} refused {refused:?} (no Shadow flag, corpse, invisible, fading, keep-shadow) others held slice-0 draws {held} monster held slice-0 draws {mheld}", host.unit_stage().drawn, host.other_players_drawn());
                rows.push(serde_json::json!({"file": name, "label": label, "variant": variant, "subtile": sub, "act_hd": at, "resident": host.resident(),
                    "units_drawn": host.unit_stage().drawn, "others_drawn": host.other_players_drawn(), "unit_slice1_draws": unit_casts, "unit_refused": refused, "others_held_slice0": held, "monster_held_slice0": mheld, "view_projection_rows": host.view_projection().to_vec()}));
            }
        }
        if let Some((label, frames)) = &a.seq {
            d2r_render::grass_probe::set(&a.variants[0])?;
            let at = resolved[0];
            for i in 0..*frames {
                place(&mut host, at);
                host.set_local_motion(Some(HeroMotion { mode: L::TownNeutral, rate: 1. }));
                grab.borrow_mut().want = true;
                host.frame(&mut present)?;
                let (w, h, rgb) = read(&grab, &device)?;
                let (sw, sh, small) = shrink(w, h, &rgb, 2);
                write_png(&a.out.join(format!("{label}-{i:04}.png")), sw, sh, &small)?;
            }
        }
        let (rings, ring_bytes, rings_dropped) = d2r_render::terrain_cache_compute::resident_rings();
        let ring_n = d2r_map::generation::terrain_cache::ring_texels();
        println!("CAMP terrain ring {ring_n}x{ring_n}: {rings} resident rings, {:.1} MB device (t35 + t36, mips 0 and 1), {rings_dropped} dropped", ring_bytes as f64 / 1e6);
        let mut timing = serde_json::Value::Null;
        if a.time_frames > 0 {
            d2r_render::grass_probe::set(&a.variants[0])?;
            let at = resolved[0];
            let mut ms = Vec::with_capacity(a.time_frames as usize);
            for _ in 0..a.time_frames {
                let t = Instant::now();
                place(&mut host, at);
                host.set_local_motion(Some(HeroMotion { mode: L::TownNeutral, rate: 1. }));
                host.frame(&mut present)?;
                let _ = device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(Duration::from_secs(10)) });
                ms.push(t.elapsed().as_secs_f64() * 1e3);
            }
            let mut s = ms.clone();
            s.sort_by(|x, y| x.total_cmp(y));
            let mean = ms.iter().sum::<f64>() / ms.len() as f64;
            let (median, p95) = (s[s.len() / 2], s[((s.len() as f64 * 0.95) as usize).min(s.len() - 1)]);
            println!("CAMP frame time over {} frames at {:?}: mean {mean:.2} ms, median {median:.2} ms, p95 {p95:.2} ms (frame call + GPU wait)", ms.len(), views[0].0);
            timing = serde_json::json!({"frames": ms.len(), "mean_ms": mean, "median_ms": median, "p95_ms": p95});
        }
        host.set_fixed_dt(None);
        let index = serde_json::json!({"seed": a.seed, "level": a.level, "class": a.class, "extent": a.extent, "plan_start_act_hd": plan_start_hd,
            "seconds": t0.elapsed().as_secs_f32(), "shots": rows, "ring_texels": ring_n, "resident_rings": rings, "resident_ring_bytes": ring_bytes, "frame_time": timing});
        std::fs::write(a.out.join("index.json"), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
        println!("CAMP done {:.1} s", t0.elapsed().as_secs_f32());
        std::mem::forget(host);
        Ok(0)
    }
}
