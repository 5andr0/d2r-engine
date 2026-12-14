//! The town NPC hover name anchor in ONE headless 1920x1080 launch
//! (NET.npc-pick-interaction.hover-label.position).
//!
//! Opens `WorldScene` as d2r-client does (Rogue Encampment, level 1) with a Barbarian local hero drawn by the
//! other player path and town NPCs fed as server units around it. Per case it writes the frame and, per NPC, the
//! classic name anchor (`WorldFrameHost::external_name_anchors`), the pick cube box the label used before
//! (`external_bounds`) and the projected pivot, so the label placement can be drawn over the frame and measured
//! against the retail reference.
//!
//!     client-npc-label --root <installed root> --out <dir> [--seed N] [--at x,y]
//!
//! Output: `<out>/<case>.png` and `<out>/index.json`.

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    let code = match imp::run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("client-npclabel: {e}");
            1
        }
    };
    d2r_render::batch_exit::finish("NPCLABEL", code)
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    eprintln!("client-npclabel needs Windows and the map-viewer feature");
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
    /// (monstats id, subtile offset from the hero, facing in radians). AUTHORED placements around the hero.
    const NPCS: [(&str, [i16; 2], f32); 3] = [("kashya", [0, 5], 2.4), ("akara", [5, 0], 0.8), ("rogue1", [-4, 4], 1.6)];
    const SETTLE_MS: u64 = 900;

    struct Args {
        root: PathBuf,
        out: PathBuf,
        seed: u32,
        at: [u16; 2],
    }

    fn args() -> Result<Args, String> {
        // The user's field screenshot: Act I, area 1, position 6147,5202.
        let mut a = Args { root: ".".into(), out: "client-npclabel".into(), seed: 1_014_991_838, at: [6147, 5202] };
        let mut it = std::env::args().skip(1);
        while let Some(k) = it.next() {
            let mut v = || it.next().ok_or(format!("{k} needs a value"));
            match k.as_str() {
                "--root" => a.root = v()?.into(),
                "--out" => a.out = v()?.into(),
                "--seed" => a.seed = v()?.parse().map_err(|e| format!("--seed: {e}"))?,
                "--at" => {
                    let s = v()?;
                    let (x, y) = s.split_once(',').ok_or("--at x,y")?;
                    a.at = [x.parse().map_err(|e| format!("--at x: {e}"))?, y.parse().map_err(|e| format!("--at y: {e}"))?];
                }
                _ => return Err(format!("unknown option {k}")),
            }
        }
        Ok(a)
    }

    fn worn() -> Vec<(String, String)> {
        ["cap:head", "qui:tors", "axe:rarm", "axe:larm"].iter().map(|s| {
            let (c, l) = s.split_once(':').unwrap();
            (c.to_string(), l.to_string())
        }).collect()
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
                label: Some("client-npclabel readback"),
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

    fn kind(id: &str) -> Result<(String, String), String> {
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
            level: "1".into(),
            difficulty: "0".into(),
        })?;
        let mut kinds = Vec::new();
        let mut paths = Vec::new();
        for (id, off, facing) in NPCS {
            match kind(id) {
                Ok((token, path)) => {
                    kinds.push(WorldKind { monstats: id.into(), hd_token: token });
                    paths.push((id, off, facing, path));
                }
                Err(e) => println!("NPCLABEL {id} WITHHELD: {e}"),
            }
        }
        let install = host.install_monsters(&kinds, 64)?;
        println!("NPCLABEL kinds loaded {:?} withheld {:?}", install.loaded, install.withheld);
        let device = host.device().clone();
        let result = (|| -> Result<i32, String> {
            let start = [f32::from(a.at[0]) * 2., f32::from(a.at[1]) * 2.];
            host.set_focus(start);
            host.set_local_hero(Some(LocalHero { player: ME, class: BARBARIAN, ground_hd: start }));
            host.install_others(std::mem::replace(&mut early, d2r_render::world_host::others::Others::new(a.root.clone())));
            host.player_class(BARBARIAN);
            host.set_local_worn(Some(look.clone()));
            let mut commands = vec![WorldUnitCommand::Reset];
            for (n, (id, off, facing, path)) in paths.iter().enumerate() {
                let sub = [i32::from(a.at[0]) + i32::from(off[0]), i32::from(a.at[1]) + i32::from(off[1])];
                commands.push(WorldUnitCommand::Spawn(WorldUnit {
                    server_id: 200 + n as u32, generation: 1, monstats: (*id).into(), entity_path: path.clone(),
                    ground_xz: [sub[0] as f32 * 2., sub[1] as f32 * 2.], destination_xz: None, speed_xz: None,
                    facing: Some(*facing), monmode: 1, corpse_hidden: false, mode_token: 0, skill: None, life: 1.,
                    hit_class: None, ghostly_mode: None, parts: None,
                    color_shift: None, frozen: false, shattered: false,
                }));
            }
            let feed = host.feed_units(commands);
            let deadline = Instant::now() + Duration::from_secs(240);
            loop {
                frames += 1;
                host.frame(&mut *present)?;
                if host.resident() && host.player_ready() && host.other_clip(ME).is_some() {
                    break;
                }
                if Instant::now() > deadline {
                    return Err(format!("resident {} ready {} clip {:?}", host.resident(), host.player_ready(), host.other_clip(ME)));
                }
            }
            println!("NPCLABEL ready {:.1} s after {frames} frames (spawned {})", t0.elapsed().as_secs_f32(), feed.spawned);
            let settle = Instant::now();
            while settle.elapsed() < Duration::from_millis(SETTLE_MS)
                || host.unit_stage().drawn < paths.len() && settle.elapsed() < Duration::from_secs(20)
            {
                frames += 1;
                host.frame(&mut *present)?;
            }
            grab.borrow_mut().want = true;
            frames += 1;
            host.frame(&mut *present)?;
            let file = "rogue-camp.png".to_string();
            let saved = save(&grab, Some(&device), &a.out.join(&file));
            let vp = host.view_projection();
            let anchors = host.external_name_anchors();
            let bounds = host.external_bounds();
            let stage = host.unit_stage();
            let mut npcs = Vec::new();
            for (n, (id, off, _, _)) in paths.iter().enumerate() {
                let key = (1u64 << 32) | u64::from(200 + n as u32);
                let sub = [i32::from(a.at[0]) + i32::from(off[0]), i32::from(a.at[1]) + i32::from(off[1])];
                let anchor = anchors.iter().find(|(k, _)| *k == key).map(|(_, p)| *p);
                let cube = bounds.iter().find(|(k, _)| *k == key).map(|(_, r)| *r);
                let flat_pivot = project(&vp, [sub[0] as f32 * 2., 0., sub[1] as f32 * 2.]);
                println!("NPCLABEL {id} subtile {sub:?}: anchor {anchor:?} cube {cube:?} flat pivot {flat_pivot:?}");
                npcs.push(serde_json::json!({"monstats": id, "key": key, "subtile": sub, "anchor": anchor, "cube": cube, "flat_pivot_px": flat_pivot}));
            }
            println!("NPCLABEL units drawn {} held {:?} {}", stage.drawn, stage.held, saved.as_ref().err().map_or(String::new(), |e| format!("SAVE {e}")));
            let index = serde_json::json!({"seed": a.seed, "level": "1", "hero_subtile": a.at, "extent": [1920, 1080], "file": file, "saved": saved.is_ok(),
                "units_drawn": stage.drawn, "frames_total": frames, "seconds": t0.elapsed().as_secs_f32(), "npcs": npcs});
            std::fs::write(a.out.join("index.json"), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
            println!("NPCLABEL done {:.1} s, {frames} frames", t0.elapsed().as_secs_f32());
            Ok(0)
        })();
        // Dropping the world hung at exit (client-harrogath run 2); the process ends in `finish` right after.
        std::mem::forget(host);
        result
    }
}
