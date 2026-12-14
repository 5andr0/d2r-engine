//! 907: DLSS Neural Rendering ("DLSS 5", NGX feature 18) on streamed-map frames.
//!
//! Placement follows the retained C++ hosts (165/179/183): NR runs on the final post-display
//! RGBA8 frame (after the original 885 display chain: LUT, bloom, tonemap, atmosphere apply),
//! before readback/presentation, with no UI in the frame. The display output itself is left
//! untouched, so it is the exact NR-off image of the same frame.
//!
//! Enabled at run time by environment (no traversal argument changes):
//!   D2R_DLSS_NR=188a|188b|165|188a-mv  settings (188a = human-preferred network 1/style 0;
//!                                188a-mv adds host depth + original-encoding motion vectors)
//!   D2R_DLSS_NR_RUNTIME=<dir>      folder with the signed official nvngx_dlssnr.dll
//!   D2R_DLSS_NR_TEMPORAL=1         DLSSNR.Reset only on the first evaluation (history kept)
//!   D2R_DLSS_NR_WINDOW=start,count consecutive-frame window: centre 960x540 crops of NR off/on
//!                                as raw RGB in nr/window/ (flicker metric input)
//! Dumped PNG frames: frames/ = NR on (what the pipeline shows), frames-nroff/ = same frame off.
use d2r_ngx_nr::{MotionInput, NrContext, NrSettings};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Instant;

type Any = Box<dyn std::error::Error>;
const OFF_RING: usize = 3;
const WIN_RING: usize = 12;
const CROP: (u32, u32) = (960, 540);

fn mul(a: &[f32; 16], b: &[f32; 16]) -> [f64; 16] {
    let mut o = [0f64; 16];
    for i in 0..4 {
        for j in 0..4 {
            o[i * 4 + j] = (0..4).map(|k| a[i * 4 + k] as f64 * b[k * 4 + j] as f64).sum();
        }
    }
    o
}

fn inverse(m: &[f64; 16]) -> Option<[f64; 16]> {
    // Gauss-Jordan with partial pivoting.
    let mut a = [[0f64; 8]; 4];
    for i in 0..4 {
        for j in 0..4 {
            a[i][j] = m[i * 4 + j];
        }
        a[i][4 + i] = 1.0;
    }
    for c in 0..4 {
        let p = (c..4).max_by(|&x, &y| a[x][c].abs().total_cmp(&a[y][c].abs()))?;
        if a[p][c].abs() < 1e-30 {
            return None;
        }
        a.swap(c, p);
        let d = a[c][c];
        for v in a[c].iter_mut() {
            *v /= d;
        }
        for r in 0..4 {
            if r != c {
                let f = a[r][c];
                let row = a[c];
                for (v, rv) in a[r].iter_mut().zip(row) {
                    *v -= f * rv;
                }
            }
        }
    }
    let mut o = [0f64; 16];
    for i in 0..4 {
        for j in 0..4 {
            o[i * 4 + j] = a[i][4 + j];
        }
    }
    Some(o)
}

fn f32s(m: &[f64; 16]) -> [f32; 16] {
    std::array::from_fn(|i| m[i] as f32)
}

/// Actual scene view-projection in the row-vector convention of the original velocity programs.
pub fn view_projection(view: &[f32; 16], projection: &[f32; 16]) -> [f32; 16] {
    f32s(&mul(view, projection))
}


struct Window {
    start: u64,
    count: u64,
    bufs: Vec<wgpu::Buffer>,
    free: mpsc::Receiver<usize>,
    tx: Option<mpsc::Sender<(usize, u64, &'static str)>>,
    writer: Option<std::thread::JoinHandle<Result<usize, String>>>,
    dropped: u64,
}

pub struct MapNr {
    nr: NrContext,
    settings: NrSettings,
    size: wgpu::Extent3d,
    off_bufs: Vec<wgpu::Buffer>,
    off_free: mpsc::Receiver<usize>,
    off_tx: Option<mpsc::Sender<(usize, u64)>>,
    off_writer: Option<std::thread::JoinHandle<Result<usize, String>>>,
    window: Option<Window>,
    prev_vp: Option<[f32; 16]>,
    last_frame: Option<u64>,
    out: PathBuf,
    cpu_ms: Vec<f64>,
    submit_ms: Vec<f64>,
    off_dropped: u64,
    /// 911: readbacks recorded by `record`, mapped after `submit_frame` submitted them.
    pending_off: Option<(usize, u64)>,
    pending_win: Vec<(usize, u64, &'static str)>,
    /// 911: traversal frame of each evaluation (row key of nr/frames.csv).
    eval_frames: Vec<u64>,
}

fn readback(device: &wgpu::Device, label: &str, bytes: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: bytes, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false })
}

/// 911 HOOK helper: device extensions NGX feature 18 needs on this Vulkan adapter when NR is
/// requested (D2R_DLSS_NR set), for the host's Vulkan device creation; empty otherwise.
pub fn vulkan_device_extensions(adapter: &wgpu::Adapter) -> Result<Vec<&'static std::ffi::CStr>, Any> {
    if std::env::var("D2R_DLSS_NR").is_err() {
        return Ok(Vec::new());
    }
    let runtime = PathBuf::from(std::env::var("D2R_DLSS_NR_RUNTIME").map_err(|_| "D2R_DLSS_NR_RUNTIME required")?);
    let (_instance, device) = d2r_ngx_nr::vulkan_required_extensions(adapter, &runtime)?;
    Ok(device.into_iter().map(|e| &*Box::leak(std::ffi::CString::new(e).expect("extension name").into_boxed_c_str())).collect())
}

impl MapNr {
    pub fn from_env(device: &wgpu::Device, queue: &wgpu::Queue, width: u32, height: u32, reversed_depth: bool, out: &Path) -> Result<Option<Self>, Any> {
        let Ok(name) = std::env::var("D2R_DLSS_NR") else { return Ok(None) };
        let runtime = PathBuf::from(std::env::var("D2R_DLSS_NR_RUNTIME").map_err(|_| "D2R_DLSS_NR_RUNTIME required")?);
        Self::open(device, queue, width, height, reversed_depth, out, &name, &runtime).map(Some)
    }

    /// As [`Self::from_env`] with the preset name and runtime folder given (the
    /// viewer's candidate fallback opens one runtime after another without touching the
    /// environment). A failed NGX call comes back as `d2r_ngx_nr::NrError` inside the error.
    #[allow(clippy::too_many_arguments)]
    pub fn open(device: &wgpu::Device, queue: &wgpu::Queue, width: u32, height: u32, reversed_depth: bool, out: &Path, name: &str, runtime: &Path) -> Result<Self, Any> {
        let mut settings = NrSettings::by_name(name, reversed_depth).ok_or("D2R_DLSS_NR must be 188a, 188b, 165 or 188a-mv")?;
        if std::env::var("D2R_DLSS_NR_TEMPORAL").as_deref() == Ok("1") {
            settings.reset_every_frame = false;
        }
        Self::open_settings(device, queue, width, height, out, settings, runtime)
    }

    /// As [`Self::open`] with the settings given (the viewer's run-time preset /
    /// style keys recreate the owner with one field changed; DLSSNR.Hint.Render.Preset is a
    /// CreateFeature parameter).
    #[allow(clippy::too_many_arguments)]
    pub fn open_settings(device: &wgpu::Device, queue: &wgpu::Queue, width: u32, height: u32, out: &Path, settings: NrSettings, runtime: &Path) -> Result<Self, Any> {
        Self::open_target(device, queue, [width, height], out, settings, runtime, true)
    }

    /// The Bestiary's capture comes from its final composed frame. Its NR owner has no
    /// gameplay-only diagnostic crop, which assumes a larger, aligned display target.
    pub fn open_preview(device: &wgpu::Device, queue: &wgpu::Queue, extent: [u32; 2], out: &Path, settings: NrSettings, runtime: &Path) -> Result<Self, Any> {
        Self::open_target(device, queue, extent, out, settings, runtime, false)
    }

    fn open_target(device: &wgpu::Device, queue: &wgpu::Queue, [width, height]: [u32; 2], out: &Path, settings: NrSettings, runtime: &Path, window_capture: bool) -> Result<Self, Any> {
        let runtime = runtime.to_path_buf();
        let nr_dir = out.join("nr");
        let nr = NrContext::new(device, queue, width, height, settings.clone(), &runtime, &nr_dir)?;
        let frame_bytes = (width * height * 4) as u64;
        let (off_free_tx, off_free) = mpsc::channel();
        let mut off_bufs = Vec::new();
        for k in 0..OFF_RING {
            off_bufs.push(readback(device, "907 NR-off readback", frame_bytes));
            off_free_tx.send(k)?;
        }
        let off_dir = out.join("frames-nroff");
        std::fs::create_dir_all(&off_dir)?;
        let (off_tx, off_rx) = mpsc::channel::<(usize, u64)>();
        let bufs = off_bufs.clone();
        let off_writer = std::thread::spawn(move || -> Result<usize, String> {
            let mut n = 0;
            while let Ok((k, frame)) = off_rx.recv() {
                let rgb: Vec<u8> = {
                    let view = bufs[k].slice(..).get_mapped_range().map_err(|e| format!("{e:?}"))?;
                    view.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect()
                };
                bufs[k].unmap();
                let _ = off_free_tx.send(k);
                let f = std::fs::File::create(off_dir.join(format!("frame{frame:05}.png"))).map_err(|e| e.to_string())?;
                let mut enc = png::Encoder::new(std::io::BufWriter::new(f), width, height);
                enc.set_color(png::ColorType::Rgb);
                enc.set_depth(png::BitDepth::Eight);
                enc.write_header().and_then(|mut w| w.write_image_data(&rgb)).map_err(|e| e.to_string())?;
                n += 1;
            }
            Ok(n)
        });
        let window = match window_capture.then(|| std::env::var("D2R_DLSS_NR_WINDOW").ok()).flatten() {
            Some(v) => {
                let (s, c) = v.split_once(',').ok_or("D2R_DLSS_NR_WINDOW=start,count")?;
                let (start, count): (u64, u64) = (s.parse()?, c.parse()?);
                let dir = nr_dir.join("window");
                std::fs::create_dir_all(&dir)?;
                let (free_tx, free) = mpsc::channel();
                let bufs: Vec<wgpu::Buffer> = (0..WIN_RING).map(|_| readback(device, "907 window readback", frame_bytes)).collect();
                for k in 0..WIN_RING {
                    free_tx.send(k)?;
                }
                let (tx, rx) = mpsc::channel::<(usize, u64, &'static str)>();
                let wb = bufs.clone();
                let writer = std::thread::spawn(move || -> Result<usize, String> {
                    let (cw, ch) = CROP;
                    let (x0, y0) = ((width - cw) / 2, (height - ch) / 2);
                    let mut n = 0;
                    while let Ok((k, frame, kind)) = rx.recv() {
                        let mut rgb = Vec::with_capacity((cw * ch * 3) as usize);
                        {
                            let view = wb[k].slice(..).get_mapped_range().map_err(|e| format!("{e:?}"))?;
                            for y in y0..y0 + ch {
                                let row = &view[((y * width + x0) * 4) as usize..((y * width + x0 + cw) * 4) as usize];
                                rgb.extend(row.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]));
                            }
                        }
                        wb[k].unmap();
                        let _ = free_tx.send(k);
                        std::fs::write(dir.join(format!("{kind}_{frame:05}.rgb")), &rgb).map_err(|e| e.to_string())?;
                        n += 1;
                    }
                    Ok(n)
                });
                Some(Window { start, count, bufs, free, tx: Some(tx), writer: Some(writer), dropped: 0 })
            }
            None => None,
        };
        Ok(Self {
            nr,
            settings,
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            off_bufs,
            off_free,
            off_tx: Some(off_tx),
            off_writer: Some(off_writer),
            window,
            prev_vp: None,
            last_frame: None,
            out: out.to_path_buf(),
            cpu_ms: Vec::new(),
            submit_ms: Vec::new(),
            off_dropped: 0,
            pending_off: None,
            pending_win: Vec::new(),
            eval_frames: Vec::new(),
        })
    }

    /// The settings this owner was created with.
    pub fn settings(&self) -> &NrSettings {
        &self.settings
    }

    pub fn motion_attachment(&self) -> Option<&wgpu::TextureView> {
        self.nr.motion_attachment()
    }

    /// NR is shown again after frames without it (key N): the next motion vectors
    /// start from this frame's camera (no previous view-projection from before the pause).
    pub fn restart_motion(&mut self) {
        self.prev_vp = None;
    }

    pub fn reset_history(&mut self) {
        self.restart_motion();
        self.nr.reset_history();
    }

    /// Starts re-creating the NGX feature with `s` on the NR
    /// recorder thread (NGX stays initialised) and returns at once; D3D12 only.
    pub fn begin_switch(&mut self, s: NrSettings) -> Result<(), Any> {
        Ok(self.nr.begin_recreate(s)?)
    }
    /// The recorder's answer once the re-creation finished (non-blocking); the
    /// owner's settings follow the feature, motion history restarts.
    pub fn poll_switch(&mut self) -> Option<d2r_ngx_nr::Recreated> {
        let r = self.nr.poll_recreate()?;
        self.settings = self.nr.settings().clone();
        self.prev_vp = None;
        Some(r)
    }
    /// A re-creation is in progress (no evaluation; `output` = last NR frame).
    pub fn switching(&self) -> bool {
        self.nr.recreating()
    }
    /// The NR output texture (the last evaluated frame while switching).
    pub fn output(&self) -> &wgpu::Texture {
        self.nr.output()
    }

    fn copy_out(&self, encoder: &mut wgpu::CommandEncoder, tex: &wgpu::Texture, buf: &wgpu::Buffer) {
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(self.size.width * 4), rows_per_image: Some(self.size.height) };
        encoder.copy_texture_to_buffer(tex.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: buf, layout }, self.size);
    }

    /// 911 hook after the display chain (no submit): records the NR inputs (and the NR-off /
    /// window readbacks) into `encoder`, the frame segment that ends with `display_out`. The host
    /// then closes that segment and records readers of the returned NR output into the next
    /// encoder; `submit_frame` runs the NGX evaluation between the two. `view`/`projection` are
    /// the frame's row-vector camera matrices (motion vectors).
    #[allow(clippy::too_many_arguments)]
    pub fn record(&mut self, encoder: &mut wgpu::CommandEncoder, display_out: &wgpu::Texture, depth: &wgpu::TextureView, view: &[f32; 16], projection: &[f32; 16], frame: u64, dump_png: bool) -> Result<&wgpu::Texture, Any> {
        let t0 = Instant::now();
        let vp = mul(view, projection);
        let motion = inverse(&vp).map(|inv| MotionInput { inv_view_proj: f32s(&inv), prev_view_proj: self.prev_vp.unwrap_or_else(|| f32s(&vp)) });
        self.prev_vp = Some(f32s(&vp));
        if let (Some(w), Some(m)) = (self.window.as_ref(), motion) {
            if frame == w.start + 1 {
                // CPU cross-check of the MV pass maths at the screen centre on the y=0 ground plane:
                // expected (cur - prev) pixels; compare with the image shift of the window frames.
                let row = |v: [f64; 4], m: &[f32; 16]| -> [f64; 4] { std::array::from_fn(|c| (0..4).map(|k| v[k] * m[k * 4 + c] as f64).sum()) };
                let a = row([0., 0., 1., 1.], &m.inv_view_proj);
                let b = row([0., 0., 1e-3, 1.], &m.inv_view_proj);
                let (a, b) = ([a[0] / a[3], a[1] / a[3], a[2] / a[3]], [b[0] / b[3], b[1] / b[3], b[2] / b[3]]);
                let t = a[1] / (a[1] - b[1]);
                let g = [a[0] + t * (b[0] - a[0]), 0.0, a[2] + t * (b[2] - a[2]), 1.0];
                let c = row(g, &m.prev_view_proj);
                let prev_px = ((c[0] / c[3] * 0.5 + 0.5) * self.size.width as f64, (0.5 - c[1] / c[3] * 0.5) * self.size.height as f64);
                let mv = (self.size.width as f64 * 0.5 - prev_px.0, self.size.height as f64 * 0.5 - prev_px.1);
                let _ = std::fs::write(self.out.join("nr").join("mv-check.txt"), format!("frame {frame}: centre ground (cur - prev) = ({:.3}, {:.3}) px (x right, y down)
", mv.0, mv.1));
            }
        }
        // Window: NR-on of the previous frame is still in the NR output until this evaluation.
        let mut win: Vec<(usize, u64, &'static str)> = Vec::new();
        if let Some(w) = self.window.as_mut() {
            let (ws, wc) = (w.start, w.count);
            let inside = move |f: u64| f >= ws && f < ws + wc;
            let take = |w: &mut Window| match w.free.try_recv() {
                Ok(k) => Some(k),
                Err(_) => {
                    w.dropped += 1;
                    None
                }
            };
            if let Some(prev) = self.last_frame.filter(|&f| inside(f)) {
                if let Some(k) = take(w) {
                    win.push((k, prev, "on"));
                }
            }
            if inside(frame) {
                if let Some(k) = take(w) {
                    win.push((k, frame, "off"));
                }
            }
        }
        for &(k, _, kind) in &win {
            let buf = self.window.as_ref().unwrap().bufs[k].clone();
            if kind == "on" {
                self.copy_out(encoder, self.nr.output(), &buf);
            } else {
                self.copy_out(encoder, display_out, &buf);
            }
        }
        self.nr.encode_inputs(encoder, display_out, Some(depth), motion);
        if dump_png {
            match self.off_free.try_recv() {
                Ok(k) => {
                    self.copy_out(encoder, display_out, &self.off_bufs[k].clone());
                    self.pending_off = Some((k, frame));
                }
                Err(_) => self.off_dropped += 1,
            }
        }
        self.pending_win = win;
        self.eval_frames.push(frame);
        self.last_frame = Some(frame);
        self.cpu_ms.push(t0.elapsed().as_secs_f64() * 1e3);
        Ok(self.nr.output())
    }

    /// 911 frame submit: `before` = the frame's command buffers up to and including the segment
    /// `record` wrote into, `after` = the rest of the frame (readback of the NR output). NGX runs
    /// between them in queue order; the NR-off / window readbacks are mapped afterwards.
    pub fn submit_frame<I: IntoIterator<Item = wgpu::CommandBuffer>>(&mut self, queue: &wgpu::Queue, before: I, after: wgpu::CommandBuffer) -> Result<(), Any> {
        let t0 = Instant::now();
        let r = self.nr.submit_frame(queue, before, Some(after));
        if let (Some((k, frame)), Some(tx)) = (self.pending_off.take(), self.off_tx.clone()) {
            self.off_bufs[k].slice(..).map_async(wgpu::MapMode::Read, move |r| {
                if r.is_ok() {
                    let _ = tx.send((k, frame));
                }
            });
        }
        if let Some(w) = self.window.as_ref() {
            for (k, f, kind) in std::mem::take(&mut self.pending_win) {
                if let Some(tx) = w.tx.clone() {
                    w.bufs[k].slice(..).map_async(wgpu::MapMode::Read, move |r| {
                        if r.is_ok() {
                            let _ = tx.send((k, f, kind));
                        }
                    });
                }
            }
        }
        self.submit_ms.push(t0.elapsed().as_secs_f64() * 1e3);
        r?;
        Ok(())
    }

    /// Call after the frame loop with the device idle. Writes nr/NR.json.
    pub fn finish(mut self) -> Result<Value, Any> {
        drop(self.off_tx.take());
        let written = self.off_writer.take().map(|h| h.join().map_err(|_| "907 off writer panic")).transpose()?.transpose()?.unwrap_or(0);
        let (mut win_written, mut win_dropped) = (0, 0);
        if let Some(mut w) = self.window.take() {
            drop(w.tx.take());
            win_written = w.writer.take().map(|h| h.join().map_err(|_| "907 window writer panic")).transpose()?.transpose()?.unwrap_or(0);
            win_dropped = w.dropped;
        }
        let stats = |v: &[f64]| {
            let mut v = v.to_vec();
            v.sort_by(|a, b| a.total_cmp(b));
            let pct = |p: f64| v.get(((v.len() as f64 - 1.0) * p).round() as usize).copied().unwrap_or(0.0);
            json!({"n": v.len(), "p50": pct(0.5), "p95": pct(0.95), "p99": pct(0.99), "max": pct(1.0), "mean": if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 }})
        };
        let t = self.nr.timings();
        // 911: per-evaluation frame-thread timings, keyed by traversal frame (hitch attribution).
        let mut csv = String::from("frame,record_ms,wait_ms,submit_frame_ms,submit_before_ms,ngx_execute_ms,submit_after_ms,recorder_record_ms,frame_gpu_ms
");
        let span: std::collections::HashMap<u64, f64> = t.frame_gpu_ms.iter().copied().collect();
        for (k, f) in self.eval_frames.iter().enumerate() {
            let g = |v: &[f64]| v.get(k).copied().unwrap_or(f64::NAN);
            let p = t.submit_parts_ms.get(k).copied().unwrap_or([f64::NAN; 3]);
            let gpu = span.get(&(k as u64)).copied().unwrap_or(f64::NAN);
            csv += &format!("{f},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{gpu:.4}
", g(&self.cpu_ms), g(&t.wait_ms), g(&self.submit_ms), p[0], p[1], p[2], g(&t.record_ms));
        }
        std::fs::write(self.out.join("nr").join("frames.csv"), csv)?;
        let col = |i: usize| t.submit_parts_ms.iter().map(|p| p[i]).collect::<Vec<f64>>();
        let report = json!({
            "feature": "DLSS Neural Rendering, NGX feature 18 (no SR/FG)",
            "settings": self.settings.describe(),
            "placement": "after original 885 display chain (post-tonemap RGBA8), before readback; display output kept as same-frame NR-off reference; 911: NGX recorded ahead on its own thread, run between the input and readback segments",
            "evaluations": self.nr.evaluations(),
            "backend": self.nr.backend(),
            "record_cpu_ms": stats(&self.cpu_ms),
            "submit_frame_ms": stats(&self.submit_ms),
            "nr_timings_911": {
                "encode_inputs_ms": stats(&t.encode_ms),
                "recorder_thread_record_ms": stats(&t.record_ms),
                "frame_thread_wait_for_recorder_ms": stats(&t.wait_ms),
                "nr_submit_frame_ms": stats(&t.submit_ms),
                "submit_before_ms": stats(&col(0)),
                "ngx_execute_ms": stats(&col(1)),
                "submit_after_or_whole_ms": stats(&col(2)),
            },
            "ngx_evaluate_gpu_ms": stats(&self.nr.gpu_ms()),
            "frame_gpu_span_ms_911b": stats(&t.frame_gpu_ms.iter().map(|x| x.1).collect::<Vec<f64>>()),
            "frame_gpu_span_note": "911b: queue timestamps (end of an empty compute pass) before the frame's first command buffer and right after the NGX evaluation; every evaluation incl. initial load; per traversal frame in frames.csv",
            "gpu_note": "queue timestamps (D3D12 EndQuery / vkCmdWriteTimestamp bottom-of-pipe) immediately before the NGX EvaluateFeature commands and after the following barrier",
            "nroff_pngs": written,
            "nroff_dropped": self.off_dropped,
            "window_raw_written": win_written,
            "window_dropped": win_dropped,
            "ngx": self.nr.report(),
        });
        std::fs::write(self.out.join("nr").join("NR.json"), serde_json::to_vec_pretty(&report)?)?;
        Ok(report)
    }
}
