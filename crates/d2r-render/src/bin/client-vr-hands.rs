//! VR hand, finger and arm layer videos on the installed heroes, headless 1920x1080, one class per
//! launch (phase 2 of the VR plan; no OpenXR: the layer is driven by the synthetic test data of `d2r-xr-rig`).
//!
//! Each class stands alone on its character select act (`FrontendScene`, the realm screens' stage, lit as
//! installed), twice: bare-handed (held items removed, the `hth` FrontendNeutral clip) and with its starting loadout
//! (FIXTURE, as `frontend-stage`). The frame step is fixed (`--fps`, default 30), so the idle clip and the layer
//! advance by the same time on every dumped frame. The camera keeps the installed Camera3D eye and turns and narrows
//! its FOV onto the subject (a telephoto close-up; nothing else of the stage changes).
//!
//! Videos (raw RGB frames `<class>-<part>.rgb` plus `<class>-<part>.json` with the size, fps and labelled segments;
//! `vrhands_video.py` burns the labels in and encodes the MP4):
//! - `hands`: both hands held up in front of the chest toward the camera (arm IK), each hand sequence of
//!   `hand_sequences.json` in turn (joint-pose sequences go through the 26 OpenXR joints, `touch` through the
//!   Touch mapping); the left hand runs the same sequence mirrored;
//! - `arms`: the upper body, both arms on each path of `arm_paths.json` (reach forward, up, cross-body,
//!   unreachable = clamped), relaxed hands;
//! - `weapon`: the starting-loadout stage, close on the weapon hand: first the whole grip held by the clip (fingers
//!   input ignored), then free fingers: the fingers follow the input, the thumb stays in the grip pose.
//!
//!     client-vr-hands --root <installed root> --out <dir> --class <amazon|...|warlock> [--fps 30] [--parts hands,arms,weapon]
//!
//! Exit 0 when every part was rendered with the hero drawn, 2 otherwise.

#[cfg(all(windows, feature = "map-viewer"))]
fn main() {
    let code = std::thread::Builder::new()
        .name("client-vr-hands".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(imp::run)
        .map_err(|e| format!("spawn main thread: {e}"))
        .and_then(|h| h.join().map_err(|_| "main thread panicked".to_string()))
        .and_then(|r| r);
    std::process::exit(match code {
        Ok(code) => code,
        Err(e) => {
            eprintln!("client-vrhands: {e}");
            1
        }
    })
}

#[cfg(not(all(windows, feature = "map-viewer")))]
fn main() {
    eprintln!("client-vrhands needs Windows and the map-viewer feature");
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
    use d2r_render::world_host::frontend::xr::set_fixed_dt;
    use d2r_render::xr::rig::data;
    use d2r_render::xr::rig::hand::{HandArticulation, HandSequence, Side, named};
    use d2r_render::xr::rig::rig::HeroRig;
    use d2r_render::xr::{XrKey, XrSide, rig};
    use glam::{Mat4, Quat, Vec3};

    const CLASSES: [&str; 8] = ["amazon", "sorceress", "necromancer", "paladin", "barbarian", "druid", "assassin", "warlock"];
    const SETTLE: Duration = Duration::from_millis(1500);
    const DEADLINE: Duration = Duration::from_secs(90);

    struct Args {
        root: PathBuf,
        out: PathBuf,
        class: String,
        fps: f32,
        parts: Vec<String>,
    }

    fn args() -> Result<Args, String> {
        let mut a = Args { root: ".".into(), out: "client-vrhands".into(), class: "amazon".into(), fps: 30., parts: vec!["hands".into(), "arms".into(), "weapon".into()] };
        // From the lib test binary: D2R_VRHANDS_GPU=<root>|<out>|<class>[|<parts>].
        if cfg!(test) {
            let v = std::env::var("D2R_VRHANDS_GPU").map_err(|_| "D2R_VRHANDS_GPU=<root>|<out>|<class>[|<parts>] is not set".to_string())?;
            let f: Vec<&str> = v.split('|').collect();
            if f.len() < 3 {
                return Err("D2R_VRHANDS_GPU: expected <root>|<out>|<class>[|<parts>]".into());
            }
            (a.root, a.out, a.class) = (f[0].into(), f[1].into(), f[2].to_ascii_lowercase());
            if let Some(p) = f.get(3) {
                a.parts = p.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            }
            if let Ok(fps) = std::env::var("D2R_VRHANDS_FPS") {
                a.fps = fps.parse().map_err(|e| format!("D2R_VRHANDS_FPS: {e}"))?;
            }
        } else {
        let mut it = std::env::args().skip(1);
        while let Some(k) = it.next() {
            let mut v = || it.next().ok_or(format!("{k} needs a value"));
            match k.as_str() {
                "--root" => a.root = v()?.into(),
                "--out" => a.out = v()?.into(),
                "--class" => a.class = v()?.to_ascii_lowercase(),
                "--fps" => a.fps = v()?.parse().map_err(|e| format!("--fps: {e}"))?,
                "--parts" => a.parts = v()?.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
                _ => return Err(format!("unknown option {k}")),
            }
        }
        }
        if !CLASSES.contains(&a.class.as_str()) {
            return Err(format!("--class: {} is no hero class", a.class));
        }
        Ok(a)
    }

    type Readback = (wgpu::Buffer, u32, u32, u32, wgpu::TextureFormat);
    #[derive(Default)]
    struct Grab {
        want: bool,
        pending: Option<Readback>,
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
                label: Some("client-vrhands readback"),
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
    fn rgb(grab: &RefCell<Grab>, device: &wgpu::Device) -> Result<(u32, u32, Vec<u8>), String> {
        let (buffer, w, h, row, format) = {
            let mut g = grab.borrow_mut();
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

    /// The hero's body frame in world coordinates (from the posed bones): right, forward, up (unit), the shoulder
    /// (upper-arm joint) positions and the arm length (upper arm + forearm) in world units, per side (left, right).
    #[derive(Clone, Copy, Debug)]
    struct WorldBody {
        right: Vec3,
        forward: Vec3,
        up: Vec3,
        shoulder: [Vec3; 2],
        len: [f32; 2],
    }
    fn world_body(skeleton: &d2r_animation::Skeleton, rig: &HeroRig, w: &[Mat4]) -> Result<WorldBody, String> {
        let p = |i: usize| w[i].w_axis.truncate();
        let (l, r) = (rig.hand(Side::Left).ok_or("no left arm")?, rig.hand(Side::Right).ok_or("no right arm")?);
        let up = Vec3::Y;
        let right = p(r.arm.upper) - p(l.arm.upper);
        let right = (right - up * right.dot(up)).normalize();
        // The hero's forward: up x right, turned around when the toes point the other way (posed world, as the
        // rig's own facing sign does in the bind pose).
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
        let len = |h: &d2r_render::xr::rig::rig::HandRig| (p(h.arm.fore) - p(h.arm.upper)).length() + (p(h.arm.wrist) - p(h.arm.fore)).length();
        Ok(WorldBody { right, forward, up, shoulder: [p(l.arm.upper), p(r.arm.upper)], len: [len(l), len(r)] })
    }
    impl WorldBody {
        /// A world vector in the arm-path convention of `side` (x mirrored for the left arm).
        fn to_path(&self, side: Side, v: Vec3) -> [f32; 3] {
            [v.dot(self.right) * side.sign(), v.dot(self.forward), v.dot(self.up)]
        }
    }

    fn look(eye: Vec3, at: Vec3) -> (f32, f32, f32) {
        let d = at - eye;
        let dist = d.length();
        let d = d / dist;
        (d.x.atan2(d.z).to_degrees(), (-d.y).asin().to_degrees(), dist)
    }

    fn frame(host: &mut FrontendScene, present: &mut dyn FnMut(&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder, &wgpu::Texture), frames: &mut u64) -> Result<d2r_render::world_host::frontend::Frame, String> {
        *frames += 1;
        host.frame(present)
    }

    /// The hand presentation targets: both hands up in front of the chest toward the camera eye `eye`, palms turned
    /// `turn` degrees from facing the camera toward each other, fingers up. With `grip` the hands are held as on a
    /// controller instead: fingers toward the camera, tilted about 30 degrees inward, palms facing each other, thumbs
    /// on top (the forearm at mid-pronation), so a thumbs-up points up.
    fn present_hands(b: &WorldBody, eye: Vec3, side: Side, reach: f32, turn: f32, grip: bool) -> ([f32; 3], [f32; 3], [f32; 3]) {
        let i = side.index();
        let mid = (b.shoulder[0] + b.shoulder[1]) * 0.5;
        let to_cam = {
            let d = eye - mid;
            (d - b.up * d.dot(b.up)).normalize()
        };
        let across = b.up.cross(to_cam).normalize(); // toward the hero's left when the camera is in front
        let out = if (b.shoulder[i] - mid).dot(across) > 0. { across } else { -across };
        let spread = if grip { 0.24 } else { 0.16 };
        let p = mid + to_cam * (reach * b.len[i]) - b.up * (0.32 * b.len[i]) + out * (spread * b.len[i]);
        let at = p - b.shoulder[i];
        let at = Vec3::from_array(b.to_path(side, at)) / b.len[i];
        if grip {
            let fingers = (to_cam * 0.8 - out * 0.45).normalize();
            let palm = -out - fingers * (-out).dot(fingers);
            return (at.to_array(), b.to_path(side, fingers), b.to_path(side, palm.normalize()));
        }
        // Turned toward the other hand (the comfortable side; turned outward the palm is at the end of pronation).
        let palm = Quat::from_axis_angle(b.up, (turn * if out == across { -1. } else { 1. }).to_radians()) * to_cam;
        (at.to_array(), b.to_path(side, b.up + to_cam * 0.25), b.to_path(side, palm))
    }

    fn hand_input(seq: &HandSequence, side: Side, t: f32) -> Result<HandArticulation, String> {
        let input = seq.input(side, t).map_err(|e| e.to_string())?;
        input.articulation(side).map_err(|e| e.to_string())
    }

    #[allow(clippy::too_many_arguments)]
    fn render_part(
        host: &mut FrontendScene,
        grab: &Rc<RefCell<Grab>>,
        present: &mut dyn FnMut(&wgpu::Device, &wgpu::Queue, &mut wgpu::CommandEncoder, &wgpu::Texture),
        frames: &mut u64,
        video: &mut Video,
        stage: usize,
        n: u64,
        mut key_at: impl FnMut(u64) -> Result<XrKey, String>,
    ) -> Result<(usize, usize), String> {
        let (mut drawn_min, mut drawn_items) = (usize::MAX, 0);
        for i in 0..n {
            host.set_xr(stage, 0, Some(key_at(i)?))?;
            grab.borrow_mut().want = true;
            let r = frame(host, present, frames)?;
            drawn_min = drawn_min.min(r.drawn[0]);
            drawn_items = drawn_items.max(r.drawn[1]);
            video.push(rgb(grab, host.device())?)?;
        }
        Ok((drawn_min, drawn_items))
    }

    pub fn run() -> Result<i32, String> {
        let a = args()?;
        std::fs::create_dir_all(&a.out).map_err(|e| e.to_string())?;
        let t0 = Instant::now();
        if d2r_assets::gamefiles::init_from_env().map_err(|e| e.0)?.is_none() {
            return Err("GameFiles inactive (D2R_GAME_FILES / D2R_CASCLIB)".into());
        }
        let (all, shots) = stage_specs_lobby_colored(&a.root, true, false, false, None)?;
        let (_, si, hi) = shots.iter().find(|(n, _, _)| n.eq_ignore_ascii_case(&format!("select-{}", a.class))).ok_or_else(|| format!("no select shot for {} in {:?}", a.class, shots.iter().map(|s| &s.0).collect::<Vec<_>>()))?;
        // The class alone on its select act (the stage lists every class of the act at the same spot).
        let mut held = all[*si].clone();
        let hero = held.heroes[hi.unwrap_or(0)].clone();
        held.heroes = vec![hero];
        held.name = format!("{}-{}1212", held.name, a.class);
        let mut bare = held.clone();
        bare.name = format!("{}-bare", bare.name);
        for h in &mut bare.heroes {
            h.hero.items.clear();
            let (state, clip, loops) = d2r_render::frontend_hero::pose_clip(&h.hero.states, &d2r_render::frontend_hero::Pose::Select { family: "hth".into() })?;
            h.hero.state = state;
            h.hero.clip = clip;
            h.hero.loop_count = loops;
            h.hero.family = "hth".into();
        }
        let weapon_items: Vec<String> = held.heroes.iter().flat_map(|h| h.hero.items.iter().map(|i| format!("{} ({})", i.unit, i.socket))).collect();
        let stages = vec![bare, held];
        println!("VRHANDS {}: stages resolved {:.1} s; held items {weapon_items:?}", a.class, t0.elapsed().as_secs_f32());
        let mut host = FrontendScene::open(a.root.clone(), "dx12", [1920, 1080], &stages)?;
        let grab = Rc::new(RefCell::new(Grab::default()));
        let mut present = present_into(grab.clone());
        let mut frames = 0u64;
        let seqs = data::hand_sequences().map_err(|e| e.to_string())?;
        let paths = data::arm_paths().map_err(|e| e.to_string())?;
        let class_label = {
            let mut c = a.class.clone();
            c[..1].make_ascii_uppercase();
            c
        };
        let mut rows = vec![];
        let mut failed = 0;
        let dt = 1. / a.fps;
        for stage in 0..2 {
            let wants: Vec<&str> = a.parts.iter().map(String::as_str).filter(|p| if stage == 0 { *p != "weapon" } else { *p == "weapon" }).collect();
            if wants.is_empty() {
                continue;
            }
            set_fixed_dt(None);
            host.select(stage, Some(0))?;
            let begin = Instant::now();
            let mut resident_at = None;
            loop {
                let r = frame(&mut host, &mut present, &mut frames)?;
                let tint = host.tint_ready();
                if r.resident && tint && resident_at.is_none() {
                    resident_at = Some(Instant::now());
                }
                if resident_at.is_some_and(|t| t.elapsed() >= SETTLE) {
                    break;
                }
                // As frontend-stage and the client's warm cap: a stage not resident by the deadline is shown as
                // it is (the frames are checked; the hero must be drawn, see `bodies_min`).
                if begin.elapsed() > DEADLINE {
                    println!("VRHANDS {} stage {stage}: NOT settled after {DEADLINE:?} (stage resident {}, tint ready {tint}); continuing", a.class, r.resident);
                    break;
                }
            }
            set_fixed_dt(Some(dt));
            let skeleton = host.hero_skeleton(stage, 0)?;
            let rig = rig(&skeleton).map_err(|e| e.to_string())?;
            println!("VRHANDS {} stage {stage} resident {:.1} s; rig {} bones, notes {:?}", a.class, t0.elapsed().as_secs_f32(), rig.bones, rig.notes);
            host.set_xr(stage, 0, None)?;
            let w0 = host.hero_world(stage, 0)?;
            let body = world_body(&skeleton, &rig, &w0)?;
            println!("VRHANDS body frame (world): right {:?} forward {:?}; rig facing sign {}", body.right.to_array(), body.forward.to_array(), rig.forward_sign);
            let (eye0, yaw0, pitch0, fov0, near0) = host.camera(stage)?;
            let eye = Vec3::from_array(eye0);
            println!("VRHANDS camera as installed: eye {eye0:?} yaw {yaw0} pitch {pitch0} fov {fov0} near {near0}; arm length {:?}", body.len);
            // A key with both arms on their presentation targets and both hands from `art`.
            let presented = |art: [Option<HandArticulation>; 2], held: [bool; 2], free: bool, reach: f32, turn: f32, grip: bool| -> XrKey {
                let mut k = XrKey { free_fingers: free, ..Default::default() };
                for side in Side::BOTH {
                    let (at, fi, pa) = present_hands(&body, eye, side, reach, turn, grip);
                    k.sides[side.index()] = Some(XrSide { hand: art[side.index()].map(|a| (a, 1.)), arm: Some((at, fi, pa, 1.)), held: held[side.index()], grip: None });
                }
                k
            };
            // Aim the camera at the hands (or the chest) of a key; `height` = view height in arm lengths.
            let aim = |host: &mut FrontendScene, key: XrKey, focus: &str, height: f32| -> Result<(), String> {
                host.set_xr(stage, 0, Some(key))?;
                let w = host.hero_world(stage, 0)?;
                let p = |i: usize| w[i].w_axis.truncate();
                let (l, r) = (rig.hand(Side::Left).unwrap(), rig.hand(Side::Right).unwrap());
                let mid_hand = |h: &d2r_render::xr::rig::rig::HandRig| {
                    let knuckle = h.fingers.iter().find(|f| f.finger == d2r_render::xr::rig::hand::Finger::Middle).map_or(p(h.arm.wrist), |f| p(f.joints[0]));
                    (p(h.arm.wrist) + knuckle) * 0.5
                };
                let at = match focus {
                    "hands" => (mid_hand(l) + mid_hand(r)) * 0.5,
                    "right" => mid_hand(r),
                    _ => (p(l.arm.upper) + p(r.arm.upper)) * 0.5 - body.up * (0.15 * body.len[1]),
                };
                let (yaw, pitch, dist) = look(eye, at);
                let fov = 2. * ((0.5 * height * body.len[1]) / dist).atan().to_degrees();
                println!("VRHANDS aim {focus}: at {:?} dist {dist:.2} fov {fov:.2}", at.to_array());
                host.set_camera(stage, eye0, yaw, pitch, fov, near0)
            };
            for part in wants {
                let name = format!("{}-{part}", a.class);
                let mut video = Video::open(&a.out, &name)?;
                // The fade-in lead and the layer-off holds: long enough to read the clip pose before the layer acts.
                let lead = (1.0 * a.fps) as u64;
                let hold = (2.5 * a.fps) as u64;
                let mut drawn = (usize::MAX, 0usize);
                let mut note = |d: (usize, usize)| {
                    drawn = (drawn.0.min(d.0), drawn.1.max(d.1));
                };
                match part {
                    "hands" => {
                        let open = named("open").unwrap();
                        aim(&mut host, presented([Some(open), Some(open)], [false; 2], false, 0.55, 35., false), "hands", 0.95)?;
                        // Lead-in: the layer fades in from the idle clip (150 ms smoothstep, the runcast fade).
                        video.segment(&format!("{class_label} - VR layer fades in over the idle pose (150 ms)"), "both arms to the presentation pose by IK; fingers open");
                        let mut fade = d2r_render::xr::rig::layer::Fade::default();
                        note(render_part(&mut host, &grab, &mut present, &mut frames, &mut video, stage, lead, |_| {
                            let w = fade.step(true, dt);
                            let mut k = presented([Some(open), Some(open)], [false; 2], false, 0.55, 35., false);
                            for s in k.sides.iter_mut().flatten() {
                                s.hand = s.hand.map(|(a, _)| (a, w));
                                s.arm = s.arm.map(|(a, b, c, _)| (a, b, c, w));
                            }
                            Ok(k)
                        })?);
                        for seq in &seqs {
                            let n = (seq.duration() * a.fps).ceil() as u64 + (0.4 * a.fps) as u64;
                            let form = match seq.form.as_str() {
                                "joints" => "input: 26 OpenXR hand joints (XR_EXT_hand_tracking)",
                                "touch" => "input: Quest Touch (trigger, grip, thumb touch)",
                                _ => "input: articulation angles",
                            };
                            // Thumbs-up and the controller poses read as held on a controller (thumbs on top).
                            let grip = matches!(seq.name.as_str(), "thumbs_up" | "touch");
                            let sub = if grip { format!("{form}; hands held as on a controller: fingers toward the camera, palms inward") } else { form.to_string() };
                            video.segment(&format!("{class_label} - {}", seq.label), &sub);
                            note(render_part(&mut host, &grab, &mut present, &mut frames, &mut video, stage, n, |i| {
                                let t = i as f32 / a.fps;
                                Ok(presented([Some(hand_input(seq, Side::Left, t)?), Some(hand_input(seq, Side::Right, t)?)], [false; 2], false, 0.55, 35., grip))
                            })?);
                        }
                    }
                    "arms" => {
                        let relaxed = named("relaxed").unwrap();
                        let base = XrKey::default();
                        aim(&mut host, base, "chest", 2.9)?;
                        video.segment(&format!("{class_label} - arm IK: idle pose (layer off)"), "");
                        note(render_part(&mut host, &grab, &mut present, &mut frames, &mut video, stage, hold, |_| Ok(XrKey::default()))?);
                        for p in &paths {
                            let n = (p.duration() * a.fps).ceil() as u64 + (0.4 * a.fps) as u64;
                            // Cross-body with both arms would pass one arm through the other: the right arm alone.
                            let only_right = p.name == "cross_body";
                            let who = if only_right { "right arm (the left keeps the idle clip)" } else { "both arms" };
                            video.segment(&format!("{class_label} - arm IK: {}", p.label), &format!("{who}, two-bone IK; elbow pole from the hand orientation"));
                            note(render_part(&mut host, &grab, &mut present, &mut frames, &mut video, stage, n, |i| {
                                let (at, fi, pa) = p.at(i as f32 / a.fps);
                                let mut k = XrKey::default();
                                for side in Side::BOTH {
                                    if only_right && side == Side::Left {
                                        continue;
                                    }
                                    k.sides[side.index()] = Some(XrSide { hand: Some((relaxed, 1.)), arm: Some((at.to_array(), fi.to_array(), pa.to_array(), 1.)), held: false, grip: None });
                                }
                                Ok(k)
                            })?);
                        }
                    }
                    _ => {
                        // Weapon: the right hand holds the starting weapon; the left hand is free (or holds a shield).
                        let held_sides = {
                            let mut h = [false, false];
                            for it in stages[1].heroes.iter().flat_map(|x| x.hero.items.iter()) {
                                match it.socket {
                                    "R_weapon_attach" => h[1] = true,
                                    "L_weapon_attach" | "shield_attach" => h[0] = true,
                                    _ => {}
                                }
                            }
                            h
                        };
                        let seq = seqs.iter().find(|s| s.name == "open_fist").ok_or("no open_fist sequence")?;
                        let open = named("open").unwrap();
                        // The clip pose first, framed on its own hands (they hang lower than the presentation pose).
                        aim(&mut host, XrKey::default(), "hands", 1.7)?;
                        video.segment(&format!("{class_label} - weapon grip: clip pose (layer off)"), &format!("held: {}", weapon_items.join(", ")));
                        note(render_part(&mut host, &grab, &mut present, &mut frames, &mut video, stage, hold, |_| Ok(XrKey::default()))?);
                        // Only the weapon (right) hand is driven: a shield or off-hand item stays with the clip, so it
                        // neither covers the weapon hand nor shows the open fingers through the shield.
                        let weapon_key = |art: HandArticulation, free: bool| {
                            let mut k = presented([Some(art), Some(art)], held_sides, free, 0.55, 20., false);
                            k.sides[0] = None;
                            k
                        };
                        aim(&mut host, weapon_key(open, false), "right", 0.8)?;
                        for free in [false, true] {
                            let n = (seq.duration() * a.fps).ceil() as u64 + (0.4 * a.fps) as u64;
                            let label = if free {
                                "weapon grip, free fingers ON: the fingers follow open-fist-open, the THUMB stays in the grip pose"
                            } else {
                                "weapon grip, free fingers OFF: the clip's grip holds the weapon (thumb and fingers) while the arm follows the target"
                            };
                            video.segment(&format!("{class_label} - {label}"), &format!("right hand driven (weapon held: {}); the left arm keeps the clip", held_sides[1]));
                            note(render_part(&mut host, &grab, &mut present, &mut frames, &mut video, stage, n, |i| {
                                let t = i as f32 / a.fps;
                                Ok(weapon_key(hand_input(seq, Side::Right, t)?, free))
                            })?);
                        }
                    }
                }
                let ok = drawn.0 >= 1;
                if !ok {
                    failed += 1;
                }
                let doc = video.close(&a.out, a.fps, serde_json::json!({"class": a.class, "part": part, "bodies_min": drawn.0, "items_max": drawn.1, "held": weapon_items}))?;
                println!("VRHANDS {name}: {} frames, bodies min {} items max {} {}", doc["frames"], drawn.0, drawn.1, if ok { "PASS" } else { "FAIL (hero not drawn)" });
                rows.push(doc);
            }
            host.set_xr(stage, 0, None)?;
        }
        set_fixed_dt(None);
        let index = serde_json::json!({"class": a.class, "fps": a.fps, "frames_total": frames, "seconds": t0.elapsed().as_secs_f32(), "videos": rows});
        std::fs::write(a.out.join(format!("{}-index.json", a.class)), serde_json::to_vec_pretty(&index).unwrap()).map_err(|e| e.to_string())?;
        println!("VRHANDS done {} {:.1} s, {failed} failed, {frames} frames", a.class, t0.elapsed().as_secs_f32());
        host.close()?;
        Ok(if failed == 0 { 0 } else { 2 })
    }

    /// The lib test binary entry (the VPS builder ships test binaries, not engine bins):
    /// `D2R_VRHANDS_GPU=<installed root>|<out dir>|<class>[|<parts>] <test exe> vrhands_gpu_harness --ignored --exact --nocapture`.
    #[test]
    #[ignore = "GPU: run under gpu_run with D2R_VRHANDS_GPU=<root>|<out>|<class>[|parts]"]
    fn vrhands_gpu_harness() {
        match run() {
            Ok(0) => {}
            Ok(c) => panic!("client-vrhands: exit {c}"),
            Err(e) => panic!("client-vrhands: {e}"),
        }
    }
}
