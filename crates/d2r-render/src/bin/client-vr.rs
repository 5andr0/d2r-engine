//! vrphase3 1212: first-person stereo VR frames on the installed heroes, headless (phase 3 of the VR plan).
//!
//! Every listed class stands alone on its character select act (`FrontendScene`, the realm screens' stage, lit as
//! installed) bare-handed (the `hth` select pose); the classes in the held list stand there a second time with their
//! starting loadout (FIXTURE, as `frontend-stage`). One scene opens for all of them (one launch).
//!
//! Per stage the VR input stream (the AUTHORED synthetic stream of `d2r_xr::replay`, or a recorded one) is replayed on
//! the simulated runtime clock (default 90 Hz):
//! - the tracking space is anchored on the hero: the user's head on the hero's first-person eye (`first_person`
//!   eye point), the user's look direction on the hero's forward, scaled by the hero's eye height over the user's;
//! - each controller grip becomes the arm target of the hero hand on its side, the Touch input the fingers
//!   (`key_from_input`); the head is hidden (`collapse_head`);
//! - each frame renders both eyes (the second with a zero step) with the eye's view and its 16:9-fitted asymmetric
//!   projection (`fit_aspect`); every `dump_every`-th frame both eyes' own rectangles are read back side by side
//!   into a 1920 x 1080 raw RGB video (`<class>-<bare|held>-vr.rgb` + `.json`);
//! - the frames between dumps are timed (both eyes, CPU and GPU: a device wait after the second eye) against the
//!   refresh period (`PacingStats`);
//! - checks per frame from the posed bones: the head subtree collapsed, the wrists on the grip targets (or clamped
//!   by the IK), both hands and forearms inside both eyes' rectangles; the hero drawn.
//!
//! With `openxr` the live runtime is probed first (`XrSystem::open`: loader, runtime, D3D12 extension, the
//! head-mounted system). With a headset connected, the first class then runs live (`XrSession`) for the stream
//! length instead of the replay, its input recorded to `<out>/live-record.json` (replayable with `--replay`).
//!
//!     client-vr --root <installed root> --out <dir> [--classes all|amazon,...] [--held amazon,paladin,barbarian]
//!                   [--rate 90] [--seconds 8] [--dump-every 3] [--replay <stream.json>] [--openxr] [--scale 0.5]
//!
//! Exit 0 when every stage passed its checks, 2 otherwise.

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    let code = std::thread::Builder::new()
        .name("client-vr".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(imp::run)
        .map_err(|e| format!("spawn main thread: {e}"))
        .and_then(|h| h.join().map_err(|_| "main thread panicked".to_string()))
        .and_then(|r| r);
    std::process::exit(match code {
        Ok(code) => code,
        Err(e) => {
            eprintln!("client-vr: {e}");
            1
        }
    })
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    eprintln!("client-vr needs Windows and the map-viewer feature");
    std::process::exit(1);
}

#[cfg(all(windows, feature = "map-viewer"))]
pub(crate) mod imp {
    use std::cell::RefCell;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use d2r_render::world_host::frontend::FrontendScene;
    use d2r_render::world_host::frontend::specs::stage_specs_lobby_colored;
    use d2r_render::world_host::frontend::xr::{Eye, set_eye, set_fixed_dt};
    use d2r_render::xr::rig::first_person;
    use d2r_render::xr::rig::hand::Side;
    use d2r_render::xr::rig::rig::{HandRig, HeroRig};
    use d2r_render::xr::session::input::XrInputFrame;
    use d2r_render::xr::session::math::{Anchor, EyeFit, fit_aspect};
    use d2r_render::xr::session::pacing::PacingStats;
    use d2r_render::xr::session::replay::{self, ReplayRuntime, ReplayStream};
    use d2r_render::xr::session::runtime::XrRuntime;
    use d2r_render::xr::{InputDrive, XrKey, first_person_view, key_from_input, rig};
    use glam::{Mat4, Vec3};

    #[cfg(any(test, feature = "openxr"))]
    use d2r_render::xr::session::openxr_session::{Probe, XrSession, XrSystem, scene_extent};

    const CLASSES: [&str; 8] = ["amazon", "sorceress", "necromancer", "paladin", "barbarian", "druid", "assassin", "warlock"];
    const SETTLE: Duration = Duration::from_millis(1500);
    const DEADLINE: Duration = Duration::from_secs(90);
    /// The side-by-side video: two eye halves of 960 x 1080.
    const VIDEO: [u32; 2] = [1920, 1080];
    /// AUTHORED: the near plane of the first-person eye, in metres of the user (scaled to the world).
    const NEAR_M: f32 = 0.05;

    struct Args {
        root: PathBuf,
        out: PathBuf,
        classes: Vec<String>,
        held: Vec<String>,
        openxr: bool,
        rate: f32,
        seconds: f32,
        dump_every: u64,
        replay: Option<PathBuf>,
        scale: f32,
    }

    fn list(v: &str) -> Vec<String> {
        if v.trim().eq_ignore_ascii_case("all") {
            return CLASSES.iter().map(|c| c.to_string()).collect();
        }
        v.split(',').map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()).collect()
    }

    fn args() -> Result<Args, String> {
        let mut a = Args {
            root: ".".into(),
            out: "client-vr".into(),
            classes: list("all"),
            held: list("amazon,paladin,barbarian"),
            openxr: false,
            rate: 90.,
            seconds: 8.,
            dump_every: 3,
            replay: None,
            scale: 0.5,
        };
        if cfg!(test) {
            // From the lib test binary: D2R_VR_GPU=<root>|<out>|<classes>[|<held>[|openxr]], the rest by env.
            let v = std::env::var("D2R_VR_GPU").map_err(|_| "D2R_VR_GPU=<root>|<out>|<classes>[|<held>[|openxr]] is not set".to_string())?;
            let f: Vec<&str> = v.split('|').collect();
            if f.len() < 3 {
                return Err("D2R_VR_GPU: expected <root>|<out>|<classes>[|<held>[|openxr]]".into());
            }
            (a.root, a.out, a.classes) = (f[0].into(), f[1].into(), list(f[2]));
            if let Some(h) = f.get(3) {
                a.held = list(h);
            }
            a.openxr = f.get(4).is_some_and(|m| m.trim().eq_ignore_ascii_case("openxr"));
            let num = |k: &str| std::env::var(k).ok().map(|v| v.trim().parse::<f32>().map_err(|e| format!("{k}: {e}"))).transpose();
            if let Some(v) = num("D2R_VR_RATE")? {
                a.rate = v;
            }
            if let Some(v) = num("D2R_VR_SECONDS")? {
                a.seconds = v;
            }
            if let Some(v) = num("D2R_VR_DUMP_EVERY")? {
                a.dump_every = v as u64;
            }
            if let Some(v) = num("D2R_VR_SCALE")? {
                a.scale = v;
            }
            a.replay = std::env::var_os("D2R_VR_REPLAY").map(PathBuf::from);
        } else {
            let mut it = std::env::args().skip(1);
            while let Some(k) = it.next() {
                let mut v = || it.next().ok_or(format!("{k} needs a value"));
                match k.as_str() {
                    "--root" => a.root = v()?.into(),
                    "--out" => a.out = v()?.into(),
                    "--classes" => a.classes = list(&v()?),
                    "--held" => a.held = list(&v()?),
                    "--rate" => a.rate = v()?.parse().map_err(|e| format!("--rate: {e}"))?,
                    "--seconds" => a.seconds = v()?.parse().map_err(|e| format!("--seconds: {e}"))?,
                    "--dump-every" => a.dump_every = v()?.parse().map_err(|e| format!("--dump-every: {e}"))?,
                    "--replay" => a.replay = Some(v()?.into()),
                    "--scale" => a.scale = v()?.parse().map_err(|e| format!("--scale: {e}"))?,
                    "--openxr" => a.openxr = true,
                    _ => return Err(format!("unknown option {k}")),
                }
            }
        }
        for c in a.classes.iter().chain(&a.held) {
            if !CLASSES.contains(&c.as_str()) {
                return Err(format!("{c} is no hero class"));
            }
        }
        if a.classes.is_empty() || !(a.rate > 1.) || !(a.seconds > 0.) {
            return Err("no class, or a bad rate or length".into());
        }
        a.dump_every = a.dump_every.max(1);
        Ok(a)
    }

    type Readback = (wgpu::Buffer, u32, u32, u32, wgpu::TextureFormat);
    #[derive(Default)]
    struct Present {
        want: bool,
        pending: Option<Readback>,
        error: Option<String>,
        /// The eye the next frame renders (the live session copies it into that eye's image).
        eye: usize,
        #[cfg(any(test, feature = "openxr"))]
        live: Option<XrSession>,
    }
    fn present_into(st: Rc<RefCell<Present>>) -> impl FnMut(&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder, &wgpu::Texture) {
        move |device, _queue, encoder, texture| {
            let mut g = st.borrow_mut();
            #[cfg(any(test, feature = "openxr"))]
            {
                let eye = g.eye;
                if let Some(Err(e)) = g.live.as_ref().map(|x| x.encode_eye(encoder, texture, eye)) {
                    g.error = Some(format!("live eye {eye}: {e}"));
                }
            }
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
                label: Some("client-vr readback"),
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
    /// The read-back frame as packed RGB.
    fn rgb(st: &RefCell<Present>, device: &wgpu::Device) -> Result<(u32, u32, Vec<u8>), String> {
        let (buffer, w, h, row, format) = {
            let mut g = st.borrow_mut();
            if let Some(e) = g.error.take() {
                return Err(e);
            }
            g.pending.take().ok_or("no frame was presented")?
        };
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
                Err(std::sync::mpsc::TryRecvError::Empty) if Instant::now() < deadline => std::thread::sleep(Duration::from_micros(200)),
                Err(e) => return Err(format!("readback map: {e:?}")),
            }
        }
        let data = slice.get_mapped_range().map_err(|e| format!("read-back range: {e:?}"))?;
        let mut out = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            let line = &data[(y * row) as usize..][..(w * 4) as usize];
            for px in line.chunks_exact(4) {
                match format {
                    wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => out.extend([px[0], px[1], px[2]]),
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => out.extend([px[2], px[1], px[0]]),
                    wgpu::TextureFormat::Rgb10a2Unorm => {
                        let v = u32::from_le_bytes([px[0], px[1], px[2], px[3]]);
                        out.extend([(v & 1023) >> 2, ((v >> 10) & 1023) >> 2, ((v >> 20) & 1023) >> 2].map(|c| c as u8));
                    }
                    f => return Err(format!("output format {f:?} not supported by the dump")),
                }
            }
        }
        drop(data);
        buffer.unmap();
        Ok((w, h, out))
    }

    /// Both eyes' own rectangles side by side, each centred in its half of the video frame (black around).
    fn side_by_side(eyes: &[((u32, u32, Vec<u8>), EyeFit)]) -> (u32, u32, Vec<u8>) {
        let [vw, vh] = VIDEO;
        let half = vw / 2;
        let mut out = vec![0u8; (vw * vh * 3) as usize];
        for (k, ((w, h, px), fit)) in eyes.iter().enumerate().take(2) {
            let [rx, ry, rw, rh] = fit.rect;
            let cw = rw.min(half);
            let ch = rh.min(vh);
            let sx = rx + (rw - cw) / 2;
            let sy = ry + (rh - ch) / 2;
            let dx = k as u32 * half + (half - cw) / 2;
            let dy = (vh - ch) / 2;
            for y in 0..ch {
                let (srow, drow) = (sy + y, dy + y);
                if srow >= *h {
                    break;
                }
                let s = ((srow * w + sx) * 3) as usize;
                let d = ((drow * vw + dx) * 3) as usize;
                let n = (cw.min(w.saturating_sub(sx)) * 3) as usize;
                out[d..d + n].copy_from_slice(&px[s..s + n]);
            }
        }
        (vw, vh, out)
    }

    /// One raw video being written.
    struct Video {
        name: String,
        file: std::io::BufWriter<std::fs::File>,
        frames: u64,
        size: [u32; 2],
        segments: Vec<serde_json::Value>,
    }
    impl Video {
        fn open(out: &Path, name: &str) -> Result<Self, String> {
            let path = out.join(format!("{name}.rgb"));
            let f = std::fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(Self { name: name.into(), file: std::io::BufWriter::with_capacity(16 << 20, f), frames: 0, size: [0, 0], segments: vec![] })
        }
        fn segment(&mut self, label: &str, note: &str) {
            self.segments.push(serde_json::json!({"from": self.frames, "label": label, "note": note}));
        }
        fn push(&mut self, (w, h, px): (u32, u32, Vec<u8>)) -> Result<(), String> {
            self.size = [w, h];
            self.file.write_all(&px).map_err(|e| e.to_string())?;
            self.frames += 1;
            Ok(())
        }
        fn close(mut self, out: &Path, fps: f32, extra: serde_json::Value) -> Result<serde_json::Value, String> {
            self.file.flush().map_err(|e| e.to_string())?;
            let doc = serde_json::json!({"name": self.name, "size": self.size, "fps": fps, "frames": self.frames, "segments": self.segments, "info": extra});
            std::fs::write(out.join(format!("{}.json", self.name)), serde_json::to_vec_pretty(&doc).unwrap()).map_err(|e| e.to_string())?;
            Ok(doc)
        }
    }

    /// The hero's body frame in world coordinates (from the posed bones; client-vr-hands's): right, forward, up,
    /// and the arm length (upper arm + forearm) per side in world units.
    #[derive(Clone, Copy, Debug)]
    struct WorldBody {
        right: Vec3,
        forward: Vec3,
        up: Vec3,
        len: [f32; 2],
    }
    fn world_body(skeleton: &d2r_animation::Skeleton, rig: &HeroRig, w: &[Mat4]) -> Result<WorldBody, String> {
        let p = |i: usize| w[i].w_axis.truncate();
        let (l, r) = (rig.hand(Side::Left).ok_or("no left arm")?, rig.hand(Side::Right).ok_or("no right arm")?);
        let up = Vec3::Y;
        let right = p(r.arm.upper) - p(l.arm.upper);
        let right = (right - up * right.dot(up)).normalize();
        // up x right, turned around when the toes point the other way.
        let mut forward = up.cross(right).normalize();
        let toes: f32 = skeleton
            .bones
            .iter()
            .enumerate()
            .filter(|(_, b)| b.parent >= 0 && rig::rig::tokens(&b.name).iter().any(|t| matches!(t.as_str(), "toe" | "toes" | "ball")))
            .map(|(i, b)| {
                let d = p(i) - p(b.parent as usize);
                (d - up * d.dot(up)).normalize_or_zero().dot(forward)
            })
            .sum();
        if toes < 0. {
            forward = -forward;
        }
        let len = |h: &HandRig| (p(h.arm.fore) - p(h.arm.upper)).length() + (p(h.arm.wrist) - p(h.arm.fore)).length();
        Ok(WorldBody { right, forward, up, len: [len(l), len(r)] })
    }

    /// Settles a stage (resident, tint ready, 1.5 s more) with the stage camera.
    fn settle(host: &mut FrontendScene, present: &mut dyn FnMut(&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder, &wgpu::Texture), stage: usize, label: &str) -> Result<bool, String> {
        set_eye(None);
        set_fixed_dt(None);
        host.select(stage, Some(0))?;
        let begin = Instant::now();
        let mut resident_at = None;
        loop {
            let r = host.frame(present)?;
            let tint = host.tint_ready();
            if r.resident && tint && resident_at.is_none() {
                resident_at = Some(Instant::now());
            }
            if resident_at.is_some_and(|t| t.elapsed() >= SETTLE) {
                return Ok(true);
            }
            if begin.elapsed() > DEADLINE {
                println!("VR {label}: NOT settled after {DEADLINE:?} (stage resident {}, tint ready {tint}); continuing", r.resident);
                return Ok(false);
            }
        }
    }

    /// Per-frame checks of one stage.
    #[derive(Default, Debug)]
    struct Checks {
        frames: u64,
        drawn_min: usize,
        head_open: u64,
        head_spread_max: f32,
        grip_frames: u64,
        reached: u64,
        miss_max: f32,
        miss_sum: f32,
        hands_visible: u64,
        forearms_visible: u64,
    }

    /// Where a world point lands in an eye's rectangle (true: in front and inside).
    fn in_rect(clip_from_world: &Mat4, fit: &EyeFit, extent: [u32; 2], p: Vec3) -> bool {
        let c = *clip_from_world * p.extend(1.);
        if c.w <= 1e-6 {
            return false;
        }
        let (x, y) = ((c.x / c.w * 0.5 + 0.5) * extent[0] as f32, (0.5 - 0.5 * c.y / c.w) * extent[1] as f32);
        let [rx, ry, rw, rh] = fit.rect.map(|v| v as f32);
        x >= rx && x <= rx + rw && y >= ry && y <= ry + rh
    }

    /// The first-person facts of a settled stage: the world anchor of a stream and the world-to-skeleton map.
    struct Setup {
        skeleton: d2r_animation::Skeleton,
        rig: std::sync::Arc<HeroRig>,
        head: usize,
        subtree: Vec<usize>,
        actor: Mat4,
        skel_from_world: Mat4,
        anchor: Anchor,
        near: f32,
        len: f32,
        info: serde_json::Value,
    }
    fn setup(host: &mut FrontendScene, stage: usize, first: &XrInputFrame, label: &str) -> Result<Setup, String> {
        let skeleton = host.hero_skeleton(stage, 0)?;
        let rig = rig(&skeleton).map_err(|e| e.to_string())?;
        let head = first_person::head_joint(&skeleton, &rig).ok_or_else(|| format!("{label}: no head joint"))?;
        let subtree = first_person::head_subtree(&skeleton, head);
        host.set_xr(stage, 0, None)?;
        let w0 = host.hero_world(stage, 0)?;
        let actor = host.hero_actor_world(stage, 0)?;
        let skel_from_world = actor.inverse();
        let body = world_body(&skeleton, &rig, &w0)?;
        let len = 0.5 * (body.len[0] + body.len[1]);
        let eye = w0[head].w_axis.truncate() + body.up * (first_person::EYE_UP * len) + body.forward * (first_person::EYE_FORWARD * len);
        // The CPU path (skeleton space, the rig's facing sign) for comparison.
        let skel_world: Vec<Mat4> = w0.iter().map(|m| skel_from_world * *m).collect();
        let fp = first_person_view(&skeleton, &rig, &skel_world).map_err(|e| e.to_string())?;
        let eye_cpu = actor.transform_point3(fp.eye);
        let floor = w0.iter().map(|m| m.w_axis.y).fold(f32::INFINITY, f32::min);
        let head_m = first.head();
        let user_eye = if first.floor_level && head_m.position[1] > 0.5 { head_m.position[1] } else { replay::authored::EYE_HEIGHT };
        let scale = (eye.y - floor) / user_eye;
        let anchor = Anchor::recentre(&head_m, eye, body.forward, scale);
        let (_, _, _, _, near0) = host.camera(stage)?;
        let near = (NEAR_M * scale).min(near0);
        let names = |v: &[usize]| v.iter().map(|&i| skeleton.bones[i].name.clone()).collect::<Vec<_>>();
        println!(
            "VR {label}: head joint {} ({} below it: {:?}); eye height {:.3} world over {user_eye:.2} m = {scale:.4} world/m; arm {len:.3}; near {near:.4} (stage {near0}); eye {:?} vs skeleton-path eye {:?} ({:.4} apart); actor det {:.3}",
            skeleton.bones[head].name,
            subtree.len(),
            names(&subtree).iter().take(12).collect::<Vec<_>>(),
            eye.y - floor,
            eye.to_array(),
            eye_cpu.to_array(),
            (eye - eye_cpu).length(),
            actor.determinant()
        );
        let info = serde_json::json!({
            "head_joint": skeleton.bones[head].name, "head_subtree": names(&subtree), "eye_world": eye.to_array(), "eye_skeleton_path": eye_cpu.to_array(),
            "hero_eye_height": eye.y - floor, "user_eye_height_m": user_eye, "world_per_metre": scale, "arm_len_world": len, "near": near, "stage_near": near0,
            "forward": body.forward.to_array(), "rig_forward_sign": rig.forward_sign, "actor_det": actor.determinant(),
        });
        Ok(Setup { skeleton, rig, head, subtree, actor, skel_from_world, anchor, near, len, info })
    }

    /// The checks of the posed hero after a key.
    fn check(host: &mut FrontendScene, stage: usize, s: &Setup, key: &XrKey, eyes: &[(Mat4, EyeFit)], extent: [u32; 2], c: &mut Checks) -> Result<(), String> {
        let w = host.hero_world(stage, 0)?;
        let p = |i: usize| w[i].w_axis.truncate();
        let spread = s.subtree.iter().map(|&i| (p(i) - p(s.head)).length()).fold(0f32, f32::max) / s.len;
        c.head_spread_max = c.head_spread_max.max(spread);
        if spread > 0.01 {
            c.head_open += 1;
        }
        let (mut hands, mut fores) = (true, true);
        for side in Side::BOTH {
            let Some(h) = s.rig.hand(side) else { continue };
            if let Some((at, fi, pa, _)) = key.sides[side.index()].as_ref().and_then(|x| x.grip) {
                let t = first_person::grip_target_axes(&s.skeleton, h, Vec3::from_array(at), Vec3::from_array(fi), Vec3::from_array(pa));
                let miss = (s.actor.transform_point3(t.position) - p(h.arm.wrist)).length() / s.len;
                c.grip_frames += 1;
                c.miss_sum += miss;
                c.miss_max = c.miss_max.max(miss);
                if miss < 0.01 {
                    c.reached += 1;
                }
            }
            for (m, f) in eyes {
                hands &= in_rect(m, f, extent, p(h.arm.wrist));
                fores &= in_rect(m, f, extent, p(h.arm.fore));
            }
        }
        c.hands_visible += hands as u64;
        c.forearms_visible += fores as u64;
        Ok(())
    }

    /// The items in the hero's hands of a stage (left, right).
    fn held_sides(spec: &d2r_render::world_host::frontend::StageSpec) -> [bool; 2] {
        let mut h = [false, false];
        for it in spec.heroes.iter().flat_map(|x| x.hero.items.iter()) {
            match it.socket {
                "R_weapon_attach" => h[1] = true,
                "L_weapon_attach" | "shield_attach" => h[0] = true,
                _ => {}
            }
        }
        h
    }

    #[allow(clippy::too_many_arguments)]
    fn replay_stage(
        host: &mut FrontendScene,
        st: &Rc<RefCell<Present>>,
        present: &mut dyn FnMut(&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder, &wgpu::Texture),
        a: &Args,
        stream: &ReplayStream,
        stage: usize,
        name: &str,
        title: &str,
        held: [bool; 2],
        extent: [u32; 2],
    ) -> Result<(serde_json::Value, bool), String> {
        let s = setup(host, stage, &stream.frames[0], name)?;
        let mut rt = ReplayRuntime::new(stream.clone(), a.rate);
        let drive = InputDrive { held, ..Default::default() };
        let mut video = Video::open(&a.out, name)?;
        video.segment(title, &format!("first person, both eyes side by side (left | right), {} Hz simulated, {}", a.rate, stream.note));
        let mut c = Checks { drawn_min: usize::MAX, ..Default::default() };
        let mut costs = Vec::new();
        let mut prev: Option<i64> = None;
        while let Some(fs) = rt.begin_frame().map_err(|e| e.to_string())? {
            let t = fs.timing;
            let dt = prev.map_or(1. / a.rate, |p| (t.display_time_ns - p) as f32 * 1e-9);
            prev = Some(t.display_time_ns);
            let key = key_from_input(&fs.input, &s.anchor, s.skel_from_world, &drive);
            host.set_xr(stage, 0, Some(key))?;
            let dump = t.index % a.dump_every == 0;
            let started = Instant::now();
            let mut shots = Vec::new();
            let mut eyes = Vec::new();
            for eye in 0..2 {
                let v = &fs.input.views[eye];
                let fit = fit_aspect(&v.fov, extent);
                let e = s.anchor.eye(&v.pose, &fit.render, s.near);
                set_eye(Some(Eye { view: e.view, projection: e.projection, seconds: Some(fs.input.time as f32) }));
                set_fixed_dt(Some(if eye == 0 { dt } else { 0. }));
                {
                    let mut g = st.borrow_mut();
                    g.want = dump;
                    g.eye = eye;
                }
                let r = host.frame(present)?;
                c.drawn_min = c.drawn_min.min(r.drawn[0]);
                if dump {
                    shots.push((rgb(st, host.device())?, fit));
                }
                eyes.push((e.projection * e.view, fit));
            }
            if dump {
                video.push(side_by_side(&shots))?;
            } else {
                host.device().poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(Duration::from_secs(10)) }).map_err(|e| format!("device wait: {e:?}"))?;
                costs.push(started.elapsed().as_secs_f32() * 1e3);
            }
            // The video runs in real time: the replay clock is paced at the period (the measured costs are reported).
            rt.end_frame(t.period_ns).map_err(|e| e.to_string())?;
            check(host, stage, &s, &key, &eyes, extent, &mut c)?;
            c.frames += 1;
        }
        let stats = PacingStats::of(&costs, a.rate);
        let n = c.frames.max(1);
        let ok = c.drawn_min >= 1 && c.head_open == 0 && c.frames > 0;
        let line = format!(
            "{} frames: drawn min {}; head subtree spread max {:.5} arm ({} open); grips {} reached {} (miss mean {:.4} max {:.3} arm); both hands in both eyes {}/{n}, forearms {}/{n}; cost both eyes p50 {:.1} p99 {:.1} max {:.1} ms vs {:.2} ms budget ({} over, effective {:.1} Hz)",
            c.frames,
            c.drawn_min,
            c.head_spread_max,
            c.head_open,
            c.grip_frames,
            c.reached,
            c.miss_sum / c.grip_frames.max(1) as f32,
            c.miss_max,
            c.hands_visible,
            c.forearms_visible,
            stats.p50_ms,
            stats.p99_ms,
            stats.max_ms,
            stats.budget_ms,
            stats.over_budget,
            stats.effective_hz
        );
        println!("VR {name}: {line} {}", if ok { "PASS" } else { "FAIL" });
        let doc = video.close(
            &a.out,
            a.rate / a.dump_every as f32,
            serde_json::json!({
                "setup": s.info, "held": held, "checks": format!("{c:?}"), "summary": line, "pacing": stats, "pass": ok,
                "hands_visible": c.hands_visible, "forearms_visible": c.forearms_visible, "frames": c.frames,
                "reached": c.reached, "grip_frames": c.grip_frames, "miss_max": c.miss_max, "head_open": c.head_open,
            }),
        )?;
        host.set_xr(stage, 0, None)?;
        set_eye(None);
        set_fixed_dt(None);
        Ok((doc, ok))
    }

    /// The live session on stage `stage` for `seconds` (headset needed), its input recorded.
    #[cfg(any(test, feature = "openxr"))]
    #[allow(clippy::too_many_arguments)]
    fn live_stage(
        host: &mut FrontendScene,
        st: &Rc<RefCell<Present>>,
        present: &mut dyn FnMut(&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder, &wgpu::Texture),
        a: &Args,
        sys: XrSystem,
        stage: usize,
        extent: [u32; 2],
    ) -> Result<serde_json::Value, String> {
        let session = XrSession::new(sys, host.device(), host.queue(), extent).map_err(|e| e.to_string())?;
        println!("VR live: {} at {extent:?}", session.name());
        st.borrow_mut().live = Some(session);
        let mut recorder = replay::Recorder::new(a.out.join("live-record.json"), "recorded by client-vr --openxr", a.rate, extent);
        let mut s: Option<Setup> = None;
        let mut costs = Vec::new();
        let mut prev: Option<i64> = None;
        let t0 = Instant::now();
        loop {
            let fs = { st.borrow_mut().live.as_mut().unwrap().begin_frame().map_err(|e| e.to_string())? };
            let Some(fs) = fs else { break };
            recorder.push(&fs.input);
            if s.is_none() {
                s = Some(setup(host, stage, &fs.input, "live")?);
            }
            let su = s.as_ref().unwrap();
            let dt = prev.map_or(1. / a.rate, |p| (fs.timing.display_time_ns - p) as f32 * 1e-9);
            prev = Some(fs.timing.display_time_ns);
            let key = key_from_input(&fs.input, &su.anchor, su.skel_from_world, &InputDrive::default());
            host.set_xr(stage, 0, Some(key))?;
            let started = Instant::now();
            if fs.timing.should_render {
                for eye in 0..2 {
                    let v = &fs.input.views[eye];
                    let fit = fit_aspect(&v.fov, extent);
                    let e = su.anchor.eye(&v.pose, &fit.render, su.near);
                    {
                        let mut g = st.borrow_mut();
                        let x = g.live.as_mut().unwrap();
                        x.acquire_eye(eye).map_err(|e| e.to_string())?;
                        x.set_eye_fit(eye, fit);
                        g.eye = eye;
                        g.want = false;
                    }
                    set_eye(Some(Eye { view: e.view, projection: e.projection, seconds: Some(fs.input.time as f32) }));
                    set_fixed_dt(Some(if eye == 0 { dt } else { 0. }));
                    host.frame(present)?;
                    let mut g = st.borrow_mut();
                    if let Some(e) = g.error.take() {
                        return Err(e);
                    }
                    g.live.as_mut().unwrap().release_eye(eye).map_err(|e| e.to_string())?;
                }
            }
            let cost = started.elapsed();
            costs.push(cost.as_secs_f32() * 1e3);
            st.borrow_mut().live.as_mut().unwrap().end_frame(cost.as_nanos() as i64).map_err(|e| e.to_string())?;
            if t0.elapsed().as_secs_f32() > a.seconds {
                let _ = st.borrow().live.as_ref().unwrap().request_exit();
            }
        }
        let rate = st.borrow().live.as_ref().map_or(a.rate, |x| x.rate_hz());
        let log = st.borrow_mut().live.take().map(|x| x.log.clone()).unwrap_or_default();
        recorder.finish().map_err(|e| e.to_string())?;
        set_eye(None);
        set_fixed_dt(None);
        host.set_xr(stage, 0, None)?;
        let stats = PacingStats::of(&costs, rate);
        println!("VR live: {} frames, CPU submit both eyes p50 {:.1} p99 {:.1} ms vs {:.2} ms; session log {log:?}", costs.len(), stats.p50_ms, stats.p99_ms, stats.budget_ms);
        Ok(serde_json::json!({"frames": costs.len(), "pacing": stats, "session_log": log, "setup": s.map(|s| s.info)}))
    }

    pub fn run() -> Result<i32, String> {
        let a = args()?;
        std::fs::create_dir_all(&a.out).map_err(|e| e.to_string())?;
        let t0 = Instant::now();
        if d2r_assets::gamefiles::init_from_env().map_err(|e| e.0)?.is_none() {
            return Err("GameFiles inactive (D2R_GAME_FILES / D2R_CASCLIB)".into());
        }
        // The VR runtime: the live system when asked for and present, else the replay.
        let mut openxr = serde_json::json!({"asked": a.openxr});
        #[cfg(any(test, feature = "openxr"))]
        let live_sys = if a.openxr {
            let mut probe = Probe::default();
            let r = XrSystem::open("d2r-client-vr", &mut probe);
            println!("VR OpenXR probe: {probe:?}");
            openxr = serde_json::json!({"asked": true, "loader": probe.loader, "runtime": probe.runtime, "d3d12_extension": probe.d3d12_extension, "system": probe.system, "error": probe.error});
            match r {
                Ok(sys) => {
                    println!("VR OpenXR system {} on {}: recommended eye {:?}, adapter LUID {:?}", sys.system_name, sys.runtime, sys.eye_extent, sys.adapter_luid);
                    openxr["recommended_eye"] = serde_json::json!(sys.eye_extent);
                    Some(sys)
                }
                Err(_) => None,
            }
        } else {
            None
        };
        #[cfg(not(any(test, feature = "openxr")))]
        if a.openxr {
            openxr["error"] = serde_json::json!("built without the openxr feature");
            println!("VR OpenXR: built without the openxr feature");
        }
        #[cfg(any(test, feature = "openxr"))]
        let extent = live_sys.as_ref().map_or(VIDEO, |s| scene_extent(s.eye_extent, a.scale));
        #[cfg(not(any(test, feature = "openxr")))]
        let extent = VIDEO;
        let stream = match &a.replay {
            Some(p) => ReplayStream::load(p).map_err(|e| e.to_string())?,
            None => replay::synthetic(a.rate, a.seconds),
        };
        println!("VR input: {} ({} frames, {:.2} s at {} Hz); scene extent {extent:?}", stream.source, stream.frames.len(), stream.duration(), stream.rate_hz);
        let (all, shots) = stage_specs_lobby_colored(&a.root, true, false, false, None)?;
        let mut stages = Vec::new();
        let mut plan = Vec::new(); // (stage index, class, held)
        for (pass, classes) in [(false, &a.classes), (true, &a.held)] {
            for class in classes {
                let (_, si, hi) = shots
                    .iter()
                    .find(|(n, _, _)| n.eq_ignore_ascii_case(&format!("select-{class}")))
                    .ok_or_else(|| format!("no select shot for {class} in {:?}", shots.iter().map(|s| &s.0).collect::<Vec<_>>()))?;
                let mut spec = all[*si].clone();
                let hero = spec.heroes[hi.unwrap_or(0)].clone();
                spec.heroes = vec![hero];
                spec.name = format!("{}-{class}-{}1212", spec.name, if pass { "held" } else { "bare" });
                if !pass {
                    for h in &mut spec.heroes {
                        h.hero.items.clear();
                        let (state, clip, loops) = d2r_render::frontend_hero::pose_clip(&h.hero.states, &d2r_render::frontend_hero::Pose::Select { family: "hth".into() })?;
                        h.hero.state = state;
                        h.hero.clip = clip;
                        h.hero.loop_count = loops;
                        h.hero.family = "hth".into();
                    }
                }
                plan.push((stages.len(), class.clone(), pass));
                stages.push(spec);
            }
        }
        println!("VR {} stages resolved {:.1} s", stages.len(), t0.elapsed().as_secs_f32());
        let mut host = FrontendScene::open(a.root.clone(), "dx12", extent, &stages)?;
        // Temporal SMAA (T2x) keeps one history for the alternating eyes; VR runs the original SMAA 1x setting.
        d2r_render::map_smaa::set_live_aa(Some(2)).map_err(|e| e.to_string())?;
        let st = Rc::new(RefCell::new(Present::default()));
        let mut present = present_into(st.clone());
        let mut rows = vec![];
        let mut failed = 0;
        #[cfg(any(test, feature = "openxr"))]
        if let Some(sys) = live_sys {
            let (stage, class, _) = plan[0].clone();
            settle(&mut host, &mut present, stage, &class)?;
            openxr["live"] = live_stage(&mut host, &st, &mut present, &a, sys, stage, extent)?;
            plan.clear();
        }
        for (stage, class, held) in &plan {
            let label = format!("{class}-{}", if *held { "held" } else { "bare" });
            let settled = settle(&mut host, &mut present, *stage, &label)?;
            let title = {
                let mut c = class.clone();
                c[..1].make_ascii_uppercase();
                format!("{c} - first person VR, {}", if *held { "starting weapon held (thumb keeps the grip, free fingers)" } else { "bare hands" })
            };
            let hs = if *held { held_sides(&stages[*stage]) } else { [false; 2] };
            let (mut doc, ok) = replay_stage(&mut host, &st, &mut present, &a, &stream, *stage, &format!("{label}-vr"), &title, hs, extent)?;
            doc["settled"] = serde_json::json!(settled);
            if !ok {
                failed += 1;
            }
            rows.push(doc);
        }
        d2r_render::map_smaa::set_live_aa(None).map_err(|e| e.to_string())?;
        let index = serde_json::json!({
            "rate_hz": a.rate, "seconds": a.seconds, "dump_every": a.dump_every, "extent": extent, "input": {"source": stream.source, "note": stream.note, "frames": stream.frames.len()},
            "openxr": openxr, "stages": rows, "failed": failed, "wall_seconds": t0.elapsed().as_secs_f32(),
        });
        std::fs::write(a.out.join("vr-index.json"), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
        println!("VR done {:.1} s, {} stages, {failed} failed", t0.elapsed().as_secs_f32(), index["stages"].as_array().map_or(0, |v| v.len()));
        host.close()?;
        Ok(if failed == 0 { 0 } else { 2 })
    }

    /// The lib test binary entry (the VPS builder ships test binaries, not engine bins):
    /// `D2R_VR_GPU=<installed root>|<out dir>|<classes>[|<held>[|openxr]] <test exe> vr_gpu_harness --ignored --exact --nocapture`.
    #[test]
    #[ignore = "GPU: run under gpu_run with D2R_VR_GPU=<root>|<out>|<classes>[|<held>[|openxr]]"]
    fn vr_gpu_harness() {
        match run() {
            Ok(0) => {}
            Ok(c) => panic!("client-vr: exit {c}"),
            Err(e) => panic!("client-vr: {e}"),
        }
    }
}
