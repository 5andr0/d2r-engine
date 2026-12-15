//! The slice-1 character-shadow casters of the units drawn by the monster
//! renderer (`map_cows::Cows`: monsters, town NPCs, companions and external units), on the player's RF6
//! slice-1 path (`secondary_shadow`).
//!
//! Source (see the wiki page "Pandemonium Fortress lighting and character shadow pf"):
//! - unit instance init writes shadowMask 4 for the player and replaces the model mask with shadowMask 8 for
//!   category-1 units (monsters and NPCs, `data/hd/character/enemy` and `npc`); the slice-1 view mask is 0xC, so
//!   both cast into slice 1 (the character shadow) and neither into slice 0 (the key light, 0x1);
//! - the slice-1 casters use `ActorDepthVertex4` + `ps_models_shadows_dither_p` (ALPHA_THRESHOLD 0) for the body and
//!   `ps_hair_shadows_dither_p` for StandardHair (t10 = the part's AlbedoTexture, s0 = the original sampler table
//!   s0), the fragment CB2 = the 320-byte item bank (opacity at b2[19].z), the VS cb0 = the unit's object rows (bank
//!   root 0), CB2 = the mesh palette (current pose, previous pose at entry 256), cb3 rows 5 / 21 / 29 = the slice-1
//!   fit's view and clip. One fit per frame (one slice-1 texture): the player's RF6 frame fit, or the same six-ray
//!   fit of the same focus when no player RF6 frame exists (`secondary_shadow::unit_fit`).
//!
//! Host scheduling (AUTHORED, no source values): the programs, pipelines, sampler, item bank, draw word and cb3 are
//! made once per device on a worker thread ([`Shared`]); each kind keeps one copy of its caster geometry
//! ([`Kind`]); each unit keeps its own cb0 and palettes ([`Unit`]) written from the bank and the pose the
//! body is staged with. A palette or cb0 whose bytes did not change since the last write is not written again.
//!
//! UNRESOLVED (labelled in the receipt): a fading unit's per-part Component44 (opacity 1 here, as the player's fresh
//! item); whether retail admits corpses, ghostly-material units and invisible-state units (this caster follows the
//! body: a unit whose body draws casts); the held items of monsters (their attachments do not cast here).
//!
//! Off: `D2R_UNIT_CASTERS=0` (or `D2R_UNIT_SLICE1=0`, which also restores the old player policy).
use super::CasterMesh;
use super::secondary_shadow as secondary_shadows;
use crate::map_hair::{HAIR_MAPS, HairMesh, PREVIOUS_ENTRY, RAW28};
use crate::map_shadows as sh;
use crate::precise_stage as ps;
use crate::{Result, need};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

fn bad(s: impl ToString) -> crate::Error {
    super::bad(s)
}

/// Unit slice-1 casters on (default) unless `D2R_UNIT_CASTERS=0` or `D2R_UNIT_SLICE1=0`.
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_UNIT_CASTERS").map_or(true, |v| v.trim() != "0")) && secondary_shadows::unit_slice1_on()
}

/// The device part every unit caster shares.
pub struct Shared {
    bvs: ps::StagePayload,
    hvs: ps::StagePayload,
    hps: ps::StagePayload,
    bo: ps::PreciseLayoutObjects,
    ho: ps::PreciseLayoutObjects,
    pipelines: [wgpu::RenderPipeline; 3],
    sampler: wgpu::Sampler,
    _item_bank: wgpu::Buffer,
    body_ps: wgpu::BindGroup,
    draw_word: wgpu::Buffer,
    cb3: wgpu::Buffer,
    last_cb3: Mutex<Option<[u8; 1536]>>,
    pub receipt: Value,
}

impl Shared {
    fn new(owner: &ps::PreciseOwner, root: &Path) -> Result<Self> {
        use wgpu::util::DeviceExt;
        let device = owner.device();
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let programs = secondary_shadows::programs_cached(owner)?;
        let pair = |p: &d2r_shader_iridia::PreparedGraphics| -> Result<(ps::StagePayload, ps::StagePayload)> {
            Ok((ps::StagePayload::from_shader_payload(p.vertex.payload())?, ps::StagePayload::from_shader_payload(p.fragment.payload())?))
        };
        let (bvs, bps) = pair(&programs.body)?;
        let (hvs, hps) = pair(&programs.hair)?;
        let bm = ps::create_pair(owner, &bvs, &bps)?;
        let hm = ps::create_pair(owner, &hvs, &hps)?;
        let bo = bm.layout.create(device, "1208 unit slice-1 caster body");
        let ho = hm.layout.create(device, "1208 unit slice-1 caster hair");
        let formats = [
            wgpu::VertexFormat::Snorm16x4,
            wgpu::VertexFormat::Unorm8x4,
            wgpu::VertexFormat::Uint8x4,
            wgpu::VertexFormat::Snorm8x4,
            wgpu::VertexFormat::Snorm8x4,
            wgpu::VertexFormat::Float16x2,
        ];
        let attrs: Vec<_> = RAW28
            .iter()
            .zip(formats)
            .enumerate()
            .map(|(i, ((offset, ..), format))| wgpu::VertexAttribute { format, offset: *offset as u64, shader_location: i as u32 })
            .collect();
        let depth = sh::depth_policy();
        let create = |label: &str, mods: &ps::PrecisePipelineModules, layout: &wgpu::PipelineLayout, cull: sh::CasterCull| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &mods.vertex.module,
                    entry_point: Some(&mods.vertex.entry),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout { array_stride: 28, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs })],
                },
                primitive: sh::caster_primitive(cull),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: sh::SHADOW_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(depth.compare),
                    stencil: Default::default(),
                    bias: depth.bias,
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState { module: &mods.fragment.module, entry_point: Some(&mods.fragment.entry), compilation_options: Default::default(), targets: &[] }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipelines = [
            create("1208 unit slice-1 ActorDepthVertex4 + ps_models_shadows_dither_p (cull back)", &bm, &bo.pipeline_layout, sh::CasterCull::Back),
            create("1208 unit slice-1 ActorDepthVertex4 + ps_models_shadows_dither_p (cull none, IsDoubleSided)", &bm, &bo.pipeline_layout, sh::CasterCull::None),
            create("1208 unit slice-1 ActorDepthVertex4 + ps_hair_shadows_dither_p (cull none)", &hm, &ho.pipeline_layout, sh::CasterCull::None),
        ];
        let table = crate::map_environment::original_sampler_table(root)?;
        let (sampler, s0) = crate::map_hair::table_sampler(device, table.first().ok_or_else(|| bad("unit caster s0"))?, false)?;
        let bank = secondary_shadows::unit_item_bank(true)?.ok_or_else(|| bad("unit caster item admitted"))?;
        let uniform = |label: &str, bytes: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: bytes, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST })
        };
        let item_bank = uniform("1208 unit caster item bank (shadowMask 8, opacity 1)", &bank);
        let draw_word = uniform("1208 unit caster draw base 0", &d2r_shader::draw::uniform_bytes(0));
        let cb3 = uniform("1208 unit caster VS CB3 (slice-1 view row 5, clip rows 21 and 29)", &[0u8; 1536]);
        let mut entries = vec![];
        for b in bps.bindings() {
            need(b.group == 1, "unit caster body PS group 1")?;
            match b.binding {
                2 => entries.push(wgpu::BindGroupEntry { binding: 2, resource: item_bank.as_entire_binding() }),
                n => return Err(bad(format!("unbound unit caster body PS binding {n}"))),
            }
        }
        let body_ps = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("1208 unit caster body PS (item bank)"), layout: &bo.bind_group_layouts[1], entries: &entries });
        if let Some(e) = crate::map_terrain::pollster_block(scope.pop()) {
            return Err(bad(format!("unit caster pipeline validation: {e}")));
        }
        let receipt = json!({
            "programs": programs.receipt,
            "slice": "1 (character shadow): category-1 unit shadowMask 8 & 0xC",
            "s0": s0,
            "depth": format!("{depth:?}"),
            "item": "shadowMask 8, Component44 (1, 1), descriptor 0: opacity 1 at b2[19].z",
            "cb3": "rows 5 (fit view), 21 and 29 (slice-1 clip) of the player's slice-1 frame",
            "unresolved": [
                "a fading unit's per-part Component44 (opacity 1 here)",
                "retail admission of corpses, ghostly-material and invisible-state units (casts whenever the body draws)",
                "monster held items (attachments) do not cast"
            ],
        });
        Ok(Self { bvs, hvs, hps, bo, ho, pipelines, sampler, _item_bank: item_bank, body_ps, draw_word, cb3, last_cb3: Mutex::new(None), receipt })
    }

    /// Writes the frame's cb3 rows (once per changed value).
    fn write_frame(&self, queue: &wgpu::Queue, fit: &secondary_shadows::Fit) {
        let mut cb = [0u8; 1536];
        for (row, matrix) in [(5usize, &fit.view), (21, &fit.slice.clip), (29, &fit.slice.clip)] {
            for (i, v) in matrix.iter().enumerate() {
                cb[row * 16 + i * 4..row * 16 + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        let mut last = self.last_cb3.lock().unwrap_or_else(|e| e.into_inner());
        if last.as_ref() != Some(&cb) {
            queue.write_buffer(&self.cb3, 0, &cb);
            *last = Some(cb);
        }
    }
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Making(std::thread::JoinHandle<Result<Shared>>, std::time::Instant),
    Ready(Arc<Shared>),
    Failed(String),
}
#[derive(Default)]
struct Store(Mutex<State>);

/// Starts building the shared slice-1 unit-caster pipelines on a worker thread ahead of the first
/// staged NPC or monster so units cast shadows without a cold-start delay.
pub fn prewarm(owner: &ps::PreciseOwner, root: &Path) {
    if on() {
        let _ = shared(owner, root);
    }
}

/// The device part, made on a worker thread at the first call. `Ok(None)` while it is being made.
fn shared(owner: &ps::PreciseOwner, root: &Path) -> std::result::Result<Option<Arc<Shared>>, String> {
    let store = owner.caches().get::<Store>();
    let mut st = store.0.lock().unwrap_or_else(|e| e.into_inner());
    match std::mem::take(&mut *st) {
        State::Idle => {
            let (o, r) = (owner.clone(), root.to_path_buf());
            match std::thread::Builder::new().name("1208 unit casters".into()).spawn(move || Shared::new(&o, &r)) {
                Ok(h) => *st = State::Making(h, std::time::Instant::now()),
                Err(e) => *st = State::Failed(format!("worker not started: {e}")),
            }
            Ok(None)
        }
        State::Making(h, t) if h.is_finished() => match h.join() {
            Ok(Ok(s)) => {
                println!("906 unit casters pf: slice-1 programs, pipelines and shared buffers made in {:.1} ms on the worker", t.elapsed().as_secs_f64() * 1e3);
                let a = Arc::new(s);
                *st = State::Ready(a.clone());
                Ok(Some(a))
            }
            Ok(Err(e)) => {
                let e = format!("{e}");
                *st = State::Failed(e.clone());
                Err(e)
            }
            Err(_) => {
                *st = State::Failed("worker panicked".into());
                Err("worker panicked".into())
            }
        },
        State::Making(h, t) => {
            *st = State::Making(h, t);
            Ok(None)
        }
        State::Ready(a) => {
            *st = State::Ready(a.clone());
            Ok(Some(a))
        }
        State::Failed(e) => {
            *st = State::Failed(e.clone());
            Err(e)
        }
    }
}

struct Draw {
    first: u32,
    count: u32,
    pipeline: usize,
    ps: Option<wgpu::BindGroup>,
}
struct Mesh {
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
    bones: Vec<u32>,
    hair: bool,
    draws: Vec<Draw>,
}
struct KindGpu {
    /// `casters` meshes, then `hair` meshes (the player caster's order).
    meshes: Vec<Mesh>,
    body_meshes: usize,
}

/// One kind's caster geometry (one copy for every unit of the kind) and its state.
#[derive(Default)]
pub struct Kind {
    shared: Option<Arc<Shared>>,
    gpu: Option<KindGpu>,
    /// Why this kind casts nothing (told once); empty = casting.
    note: String,
    rows: Vec<u8>,
    pub drawn_last: usize,
    pub units_last: usize,
    /// The kind's admission inputs and the last stage's refusals.
    admit: KindAdmit,
}

/// One unit's caster inputs: its object rows and its mesh palettes.
pub struct Unit {
    cb0: wgpu::Buffer,
    palettes: Vec<wgpu::Buffer>,
    vs: Vec<wgpu::BindGroup>,
    last_cb0: Box<[u8; 1536]>,
    /// The pose of the last palette write and whether that write had previous == current.
    last_skin: Option<Vec<[f32; 16]>>,
    settled: bool,
    staged: u64,
}

impl Kind {
    fn withhold(&mut self, label: &str, why: String) {
        self.note = why;
        println!("906 unit casters pf {label}: slice-1 caster WITHHELD ({}); the body still draws", self.note);
    }

    fn bind_kind(shared: &Shared, device: &wgpu::Device, casters: &[CasterMesh], hair: &[HairMesh], views: &[(String, wgpu::TextureView)]) -> Result<KindGpu> {
        use wgpu::util::DeviceExt;
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let geometry = |raw28: &[u8], indices: &[u32]| {
            let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("1208 unit caster raw28"), contents: raw28, usage: wgpu::BufferUsages::VERTEX });
            let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("1208 unit caster indices"),
                contents: &indices.iter().flat_map(|i| i.to_le_bytes()).collect::<Vec<u8>>(),
                usage: wgpu::BufferUsages::INDEX,
            });
            (vb, ib)
        };
        let mut meshes = vec![];
        for m in casters {
            need(m.palette.len() <= PREVIOUS_ENTRY, "unit caster palette fits 256 entries")?;
            let (vb, ib) = geometry(&m.raw28, &m.indices);
            let draws = m.groups.iter().map(|(first, count, double)| Draw { first: *first, count: *count, pipeline: if *double { 1 } else { 0 }, ps: None }).collect();
            meshes.push(Mesh { vb, ib, bones: m.palette.clone(), hair: false, draws });
        }
        let albedo = HAIR_MAPS.iter().find(|(s, _)| *s == 10).map(|(_, n)| *n).ok_or_else(|| bad("hair t10 map name"))?;
        for m in hair {
            need(m.palette.len() <= PREVIOUS_ENTRY, "unit caster hair palette fits 256 entries")?;
            let (vb, ib) = geometry(&m.raw28, &m.indices);
            let mut draws = vec![];
            for g in &m.groups {
                let path = g.maps.get(albedo).ok_or_else(|| bad(format!("{}: hair {albedo}", m.name)))?;
                let view = views.iter().find(|(p, _)| p == path).map(|(_, v)| v).ok_or_else(|| bad(format!("uploaded {path}")))?;
                let mut entries = vec![];
                for b in shared.hps.bindings() {
                    need(b.group == 1, "unit caster hair PS group 1")?;
                    let resource = match b.binding {
                        2 => shared._item_bank.as_entire_binding(),
                        42 => wgpu::BindingResource::TextureView(view),
                        128 => wgpu::BindingResource::Sampler(&shared.sampler),
                        n => return Err(bad(format!("unbound unit caster hair PS binding {n}"))),
                    };
                    entries.push(wgpu::BindGroupEntry { binding: b.binding, resource });
                }
                let ps = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("1208 unit caster hair PS"), layout: &shared.ho.bind_group_layouts[1], entries: &entries });
                draws.push(Draw { first: g.first_index, count: g.index_count, pipeline: 2, ps: Some(ps) });
            }
            meshes.push(Mesh { vb, ib, bones: m.palette.clone(), hair: true, draws });
        }
        if let Some(e) = crate::map_terrain::pollster_block(scope.pop()) {
            return Err(bad(format!("unit caster geometry validation: {e}")));
        }
        Ok(KindGpu { meshes, body_meshes: casters.len() })
    }

    fn bind_unit(shared: &Shared, gpu: &KindGpu, device: &wgpu::Device) -> Result<Unit> {
        use wgpu::util::DeviceExt;
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let uniform = |label: &str, bytes: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: bytes, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST })
        };
        let cb0 = uniform("1208 unit caster VS CB0 (unit object rows)", &[0u8; 1536]);
        let mut palettes = vec![];
        let mut vs = vec![];
        for m in &gpu.meshes {
            let palette = uniform("1208 unit caster CB2 palette", &vec![0u8; crate::map_hair::PALETTE_BYTES]);
            let (layouts, payload) = if m.hair { (&shared.ho.bind_group_layouts, &shared.hvs) } else { (&shared.bo.bind_group_layouts, &shared.bvs) };
            let mut entries = vec![];
            for b in payload.bindings() {
                need(b.group == 0, "unit caster VS group 0")?;
                let resource = match b.binding {
                    0 => cb0.as_entire_binding(),
                    2 => palette.as_entire_binding(),
                    3 => shared.cb3.as_entire_binding(),
                    127 => shared.draw_word.as_entire_binding(),
                    n => return Err(bad(format!("unbound unit caster VS binding {n}"))),
                };
                entries.push(wgpu::BindGroupEntry { binding: b.binding, resource });
            }
            vs.push(device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("1208 unit caster VS"), layout: &layouts[0], entries: &entries }));
            palettes.push(palette);
        }
        if let Some(e) = crate::map_terrain::pollster_block(scope.pop()) {
            return Err(bad(format!("unit caster bind validation: {e}")));
        }
        Ok(Unit { cb0, palettes, vs, last_cb0: Box::new([0u8; 1536]), last_skin: None, settled: false, staged: 0 })
    }

    /// Stages one unit's caster from the bank root 0 and the pose its body is staged with (`frame` = the renderer's
    /// stage number, compared at record). Not ready (device part still being made, no textures): nothing staged.
    #[allow(clippy::too_many_arguments)]
    pub fn stage_unit(
        &mut self,
        owner: &ps::PreciseOwner,
        root: &Path,
        label: &str,
        casters: &[CasterMesh],
        hair: &[HairMesh],
        views: Option<&[(String, wgpu::TextureView)]>,
        unit: &mut Option<Unit>,
        root0: &[u8],
        skin: &[[f32; 16]],
        up: &mut dyn crate::upload::Write,
        frame: u64,
    ) {
        if !self.note.is_empty() {
            return;
        }
        if self.shared.is_none() {
            match shared(owner, root) {
                Ok(Some(s)) => self.shared = Some(s),
                Ok(None) => return,
                Err(e) => return self.withhold(label, format!("device part: {e}")),
            }
        }
        let Some(shared) = self.shared.clone() else { return };
        if self.gpu.is_none() {
            let Some(views) = views else { return };
            if casters.is_empty() && hair.is_empty() {
                return self.withhold(label, "the set has no caster meshes".into());
            }
            match Self::bind_kind(&shared, owner.device(), casters, hair, views) {
                Ok(g) => self.gpu = Some(g),
                Err(e) => return self.withhold(label, format!("kind bind: {e}")),
            }
        }
        if unit.is_none() {
            let Some(gpu) = self.gpu.as_ref() else { return };
            match Self::bind_unit(&shared, gpu, owner.device()) {
                Ok(u) => *unit = Some(u),
                Err(e) => return self.withhold(label, format!("unit bind: {e}")),
            }
        }
        let (Some(gpu), Some(u)) = (self.gpu.as_ref(), unit.as_mut()) else { return };
        if let Err(e) = write_unit(gpu, u, &mut self.rows, root0, skin, up) {
            return self.withhold(label, format!("stage: {e}"));
        }
        u.staged = frame;
    }

    /// Records one staged unit into the open slice-1 pass. `hidden(mesh)`: the unit's body does not show that caster
    /// mesh (selectable bodies). Writes the frame's cb3 (once per changed fit).
    pub fn record_unit(&mut self, queue: &wgpu::Queue, pass: &mut wgpu::RenderPass<'_>, fit: &secondary_shadows::Fit, unit: &Unit, hidden: &dyn Fn(usize) -> bool, last_pipe: &mut usize) -> usize {
        let (Some(shared), Some(gpu)) = (self.shared.as_ref(), self.gpu.as_ref()) else { return 0 };
        shared.write_frame(queue, fit);
        let mut n = 0;
        for (mi, m) in gpu.meshes.iter().enumerate() {
            if hidden(mi) {
                continue;
            }
            pass.set_bind_group(0, &unit.vs[mi], &[]);
            pass.set_vertex_buffer(0, m.vb.slice(..));
            pass.set_index_buffer(m.ib.slice(..), wgpu::IndexFormat::Uint32);
            for d in &m.draws {
                if d.pipeline != *last_pipe {
                    pass.set_pipeline(&shared.pipelines[d.pipeline]);
                    *last_pipe = d.pipeline;
                }
                pass.set_bind_group(1, d.ps.as_ref().unwrap_or(&shared.body_ps), &[]);
                pass.draw_indexed(d.first..d.first + d.count, 0, 0..1);
                n += 1;
            }
        }
        self.drawn_last += n;
        self.units_last += 1;
        n
    }

    /// Body caster meshes of the kind (the hair meshes follow them); None before the kind is bound.
    pub fn body_meshes(&self) -> Option<usize> {
        self.gpu.as_ref().map(|g| g.body_meshes)
    }

    pub fn begin_record(&mut self) {
        self.drawn_last = 0;
        self.units_last = 0;
    }

    /// The kind's table inputs of the admission rules ([`admit`]): the monstats2 `Shadow` cell (None: no
    /// row or no column) and the model's keep-shadow bit (`ghostShadows` of its ModelDefinitionComponents).
    pub fn set_admission(&mut self, shadow_flag: Option<bool>, keep_shadow: bool) {
        self.admit.shadow_flag = shadow_flag;
        self.admit.keep_shadow = keep_shadow;
    }

    /// Whether this unit's slice-1 caster is staged this frame. `corpse`: the unit is a corpse (classic dead
    /// mode); `opacity`: the unit's instance visibility (the minimum of its fade channels, 1 = opaque). A refusal is
    /// counted for the stage `frame` and told once per kind and reason. `D2R_UNIT_ADMIT=0`: always admitted.
    pub fn admit_unit(&mut self, label: &str, frame: u64, corpse: bool, opacity: f32) -> bool {
        if !admit_on() {
            return true;
        }
        let a = &mut self.admit;
        if a.frame != frame {
            a.frame = frame;
            a.refused = [0; REFUSALS];
        }
        let inputs = Admit { shadow_flag: a.shadow_flag, corpse, opacity, keep_shadow: a.keep_shadow };
        match admit(inputs, corpse_rule_on()) {
            Ok(()) => true,
            Err(r) => {
                a.refused[r as usize] += 1;
                STAGE_REFUSED[r as usize].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if a.told & (1 << r as u8) == 0 {
                    a.told |= 1 << r as u8;
                    println!("906 unit casters pf {label}: slice-1 caster not staged: {} ({})", r.why(), r.source());
                }
                false
            }
        }
    }

    /// Refusals of the last stage, by [`Refusal`] order.
    pub fn refused(&self, frame: u64) -> [usize; REFUSALS] {
        if self.admit.frame == frame { self.admit.refused } else { [0; REFUSALS] }
    }

    pub fn receipt(&self) -> Value {
        json!({
            "admission": {"on": admit_on(), "corpse_rule": corpse_rule_on(), "shadow_flag": self.admit.shadow_flag,
                "keep_shadow": self.admit.keep_shadow, "refused_last_stage": self.admit.refused},
            "note": self.note,
            "shared": self.shared.as_ref().map(|s| s.receipt.clone()),
            "meshes": self.gpu.as_ref().map(|g| g.meshes.iter().map(|m| json!({"hair": m.hair, "draws": m.draws.len(), "bones": m.bones.len()})).collect::<Vec<_>>()),
            "units_last": self.units_last,
            "draws_last": self.drawn_last,
        })
    }
}

/// The unit's cb0 (bank root 0) and palettes (current pose, previous pose at entry 256), skipping writes whose
/// bytes did not change: cb0 equal to the last written rows; palettes when the pose equals the last written pose
/// and that write already had previous == current.
fn write_unit(gpu: &KindGpu, u: &mut Unit, rows: &mut Vec<u8>, root0: &[u8], skin: &[[f32; 16]], up: &mut dyn crate::upload::Write) -> Result<()> {
    need(root0.len() >= 1536, "bank root 0 of 1536 bytes")?;
    if u.staged == 0 || u.last_cb0[..] != root0[..1536] {
        up.write(&u.cb0, 0, &root0[..1536]);
        u.last_cb0.copy_from_slice(&root0[..1536]);
    }
    let same = u.last_skin.as_deref() == Some(skin);
    if same && u.settled {
        return Ok(());
    }
    let previous = u.last_skin.take().unwrap_or_else(|| skin.to_vec());
    for (m, palette) in gpu.meshes.iter().zip(&u.palettes) {
        if m.bones.is_empty() {
            continue;
        }
        crate::map_hair::palette_rows(skin, &m.bones, rows)?;
        up.write(palette, 0, rows);
        crate::map_hair::palette_rows(&previous, &m.bones, rows)?;
        up.write(palette, (PREVIOUS_ENTRY * 48) as u64, rows);
    }
    u.settled = previous[..] == skin[..];
    let mut last = previous;
    last.clear();
    last.extend_from_slice(skin);
    u.last_skin = Some(last);
    Ok(())
}

impl Unit {
    /// The renderer stage number of the last stage of this unit's caster.
    pub fn staged(&self) -> u64 {
        self.staged
    }
}

static LAST_DRAWS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static PRINTED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// The host's count of unit slice-1 caster draws of the frame (monsters, NPCs, companions, other players): kept for
/// [`last_draws`]; a console line at the first nonzero frame and then every 600 frames with draws.
pub fn note_frame(draws: usize) {
    use std::sync::atomic::Ordering;
    LAST_DRAWS.store(draws, Ordering::Relaxed);
    // The refusals of this frame's stage (the stage runs before the shadow pass).
    for (last, stage) in LAST_REFUSED.iter().zip(&STAGE_REFUSED) {
        last.store(stage.swap(0, Ordering::Relaxed), Ordering::Relaxed);
    }
    if draws > 0 {
        let k = PRINTED.fetch_add(1, Ordering::Relaxed);
        if k % 600 == 0 {
            println!("906 unit casters pf: {draws} slice-1 unit caster draws this frame (frame #{k} with draws)");
        }
    }
}
#[allow(clippy::declare_interior_mutable_const)]
const ZERO: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static STAGE_REFUSED: [std::sync::atomic::AtomicUsize; REFUSALS] = [ZERO; REFUSALS];
static LAST_REFUSED: [std::sync::atomic::AtomicUsize; REFUSALS] = [ZERO; REFUSALS];
/// The last frame's slice-1 caster refusals by [`Refusal`] order (no Shadow flag, corpse, invisible,
/// fading, keep-shadow dither).
pub fn last_refused() -> [usize; REFUSALS] {
    std::array::from_fn(|i| LAST_REFUSED[i].load(std::sync::atomic::Ordering::Relaxed))
}
static LAST_HELD: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// The other players' held item slice-0 caster draws of the frame (receipt only).
pub fn note_held(draws: usize) {
    LAST_HELD.store(draws, std::sync::atomic::Ordering::Relaxed);
}
/// The last frame's other-player held item slice-0 caster draws.
pub fn last_held() -> usize {
    LAST_HELD.load(std::sync::atomic::Ordering::Relaxed)
}
static LAST_MONSTER_HELD: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Records the last frame's monster-held item slice-0 caster draws.
pub fn note_monster_held(draws: usize) {
    LAST_MONSTER_HELD.store(draws, std::sync::atomic::Ordering::Relaxed);
}
/// The last frame's monster-held item slice-0 caster draws.
pub fn last_monster_held() -> usize {
    LAST_MONSTER_HELD.load(std::sync::atomic::Ordering::Relaxed)
}
/// The last frame's unit slice-1 caster draw count.
pub fn last_draws() -> usize {
    LAST_DRAWS.load(std::sync::atomic::Ordering::Relaxed)
}

// ---------------------------------------------------------------------------------------------------------------
// Which units cast a slice-1 shadow.
//
// - Fading (SOURCE, STATIC): a fading instance (opacity below 1) keeps its shadow passes only with its keep-shadow
//   bit (loaded from the model's `ghostShadows`); without it every shadow pass is removed while
//   it fades. With it the slice-1 dither caster (`ps_models_shadows_dither_p`) rejects by the opacity. Every installed
//   character model has `ghostShadows` false (724 of 724 entries), so a fading unit (a Ghostly champion at visibility
//   0.5, a see-through Fade unit) casts nothing. The source admission threshold (opacity >= 2^-23) refuses an
//   invisible unit.
// - No Shadow flag (PUBLIC legacy code reconstruction, redivivus c0c26ad `D2Client/Unit/Monster.cpp` init and
//   revive, `D2Client/Engine/Gfx.cpp` `DrawUnitShadows` / `GFX_DrawUnitShadow`; D2MOO `MONSTATS2FLAG_SHADOW`): a
//   monster whose monstats2 `Shadow` is 0 gets unit flag 0x20 and draws no shadow. Installed: wraith1..5,
//   willowisp1..4, invisopet, catapultspotter1..4 and others (22 rows). D2R parity: HYPOTHESIS.
// - Corpse (same reconstruction, `Monster.cpp` message 9 and the death-cycle end): the monster becomes a corpse
//   (dead mode) at the end of its death cycle and gets flag 0x20, so a corpse draws no shadow; the dying unit still
//   does. D2R parity: HYPOTHESIS (`D2R_UNIT_ADMIT_CORPSE=0` keeps corpses casting).
// - Invisible state (same reconstruction, `Gfx.cpp` STATE_invis, `Wall2.cpp` cull): an invisible unit draws neither
//   its body nor its shadow. The renderer feed carries no state list; this caster follows the body (a unit whose body
//   is not staged casts nothing).

/// The admission rules on (default) unless `D2R_UNIT_ADMIT=0`.
pub fn admit_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_UNIT_ADMIT").map_or(true, |v| v.trim() != "0"))
}

/// The corpse rule on (default) unless `D2R_UNIT_ADMIT_CORPSE=0`.
pub fn corpse_rule_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_UNIT_ADMIT_CORPSE").map_or(true, |v| v.trim() != "0"))
}

pub const REFUSALS: usize = 5;

/// Why a unit's slice-1 caster is not staged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NoShadowFlag = 0,
    Corpse = 1,
    Invisible = 2,
    Fading = 3,
    /// A fading unit whose model keeps its shadow: the per-unit dither opacity is not built (no installed character
    /// model sets `ghostShadows`).
    KeepShadowDither = 4,
}
impl Refusal {
    pub fn why(self) -> &'static str {
        match self {
            Self::NoShadowFlag => "monstats2 Shadow is 0",
            Self::Corpse => "a corpse",
            Self::Invisible => "opacity below 2^-23 (or the server state invis)",
            Self::Fading => "fading without keep-shadow (ghostShadows false)",
            Self::KeepShadowDither => "fading with keep-shadow: per-unit dither opacity not built",
        }
    }
    pub fn source(self) -> &'static str {
        match self {
            Self::NoShadowFlag | Self::Corpse => "PUBLIC classic reconstruction, D2R parity HYPOTHESIS",
            Self::Invisible => "SOURCE, STATIC (threshold); the invis state: PUBLIC classic reconstruction, D2R parity HYPOTHESIS",
            Self::Fading => "SOURCE, STATIC",
            Self::KeepShadowDither => "UNRESOLVED, not reached by installed data",
        }
    }
}

/// One unit's admission inputs.
#[derive(Clone, Copy, Debug)]
pub struct Admit {
    pub shadow_flag: Option<bool>,
    pub corpse: bool,
    pub opacity: f32,
    pub keep_shadow: bool,
}

#[derive(Default)]
struct KindAdmit {
    shadow_flag: Option<bool>,
    keep_shadow: bool,
    frame: u64,
    refused: [usize; REFUSALS],
    told: u8,
}

/// The admission of one unit (module notes). `corpse_rule`: the corpse rule is applied.
pub fn admit(a: Admit, corpse_rule: bool) -> std::result::Result<(), Refusal> {
    if a.shadow_flag == Some(false) {
        return Err(Refusal::NoShadowFlag);
    }
    if corpse_rule && a.corpse {
        return Err(Refusal::Corpse);
    }
    if !(a.opacity >= f32::from_bits(0x34000000)) {
        return Err(Refusal::Invisible);
    }
    if a.opacity < 1. {
        return Err(if a.keep_shadow { Refusal::KeepShadowDither } else { Refusal::Fading });
    }
    Ok(())
}

/// The monstats2 row of a monstats id: the row named by its monstats `MonStatsEx` (as the classic loader
/// links them), else the id itself.
pub fn monstats2_row(monstats_txt: &str, id: &str) -> String {
    let mut lines = monstats_txt.lines();
    let Some(head) = lines.next() else { return id.to_owned() };
    let head: Vec<&str> = head.split('\t').collect();
    let (Some(id_c), Some(ex_c)) = (head.iter().position(|h| h.trim() == "Id"), head.iter().position(|h| h.trim() == "MonStatsEx")) else {
        return id.to_owned();
    };
    lines
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .find(|r| r.get(id_c).is_some_and(|v| v.trim().eq_ignore_ascii_case(id)))
        .and_then(|r| r.get(ex_c).map(|v| v.trim().to_owned()))
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| id.to_owned())
}

/// The monstats2 `Shadow` flag of a row (`1` = casts; empty or `0` = no shadow); None without the row or
/// the column.
pub fn shadow_cell(monstats2_txt: &str, row: &str) -> Option<bool> {
    let mut lines = monstats2_txt.lines();
    let head: Vec<&str> = lines.next()?.split('\t').collect();
    let at = head.iter().position(|h| h.trim().eq_ignore_ascii_case("Shadow"))?;
    let cells: Vec<&str> = lines.map(|l| l.split('\t').collect::<Vec<_>>()).find(|r| r.first().is_some_and(|v| v.trim().eq_ignore_ascii_case(row)))?;
    Some(cells.get(at).is_some_and(|v| v.trim().parse::<i64>().is_ok_and(|n| n != 0)))
}

/// The installed monstats2 `Shadow` flag of a monstats id (tables read through `read`).
pub fn installed_shadow_flag(read: &dyn Fn(&str) -> std::result::Result<Vec<u8>, String>, id: &str) -> Option<bool> {
    let row = match read("data/global/excel/monstats.txt") {
        Ok(b) => monstats2_row(&String::from_utf8_lossy(&b), id),
        Err(_) => id.to_owned(),
    };
    shadow_cell(&String::from_utf8_lossy(&read("data/global/excel/monstats2.txt").ok()?), &row)
}

/// The keep-shadow bit of a model entity: any ModelDefinitionComponent `ghostShadows` true (the loader reads
/// the literal boolean; missing = false).
pub fn keep_shadow(entity_json: &[u8]) -> bool {
    let text = String::from_utf8_lossy(entity_json);
    let mut rest = &text[..];
    while let Some(i) = rest.find("\"ghostShadows\"") {
        rest = &rest[i + 14..];
        let v = rest.trim_start().trim_start_matches(':').trim_start();
        if v.starts_with("true") {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;


    #[test]
    fn tables_synthetic() {
        let ms = "Id\tx\tMonStatsEx\nzombie1\t1\tzombie1\nuberdiablo\t2\tdiablo\nplain\t3\t\n";
        assert_eq!(monstats2_row(ms, "uberdiablo"), "diablo");
        assert_eq!(monstats2_row(ms, "plain"), "plain");
        assert_eq!(monstats2_row(ms, "missing"), "missing");
        let ms2 = "Id\tShadow\tLight\nzombie1\t1\t0\nwraith1\t\t1\nwisp\t0\t1\n";
        assert_eq!(shadow_cell(ms2, "zombie1"), Some(true));
        assert_eq!(shadow_cell(ms2, "wraith1"), Some(false));
        assert_eq!(shadow_cell(ms2, "wisp"), Some(false));
        assert_eq!(shadow_cell(ms2, "nobody"), None);
        assert!(!keep_shadow(br#"{"a":{"ghostShadows":false},"b":{"ghostShadows" : false}}"#));
        assert!(keep_shadow(br#"{"a":{"ghostShadows":false},"b":{"ghostShadows": true}}"#));
        assert!(!keep_shadow(br#"{"shadowMask":3}"#));
    }

}
