//! Owned fresh-mode character shadow. River Sorceress setup uses the qualified
//! constructor/initialization path; the reference frame's retail event history is unknown.
use super::*;
use crate::map_shadows::{self as sh, M4};
use std::sync::atomic::{AtomicU64, Ordering};

mod inverse;
type Rows = [[f32; 4]; 4];
#[derive(Debug)]
enum FitError {
    NonFiniteArithmetic,
    SingularInverse,
}

pub fn enabled() -> bool {
    std::env::var("D2R_RIVER_SECONDARY_FRESH").as_deref() == Ok("1")
}

/// loadperf Report 73: reinitialize `FreshSetup` / `FreshItem` generation cleanly when
/// `ShadowTargets` is replaced or when `PlayerActor::stage_owned_terrain` rebinds the
/// caster mid-frame (`D2R_RIVER_REINIT_GEN=0`: legacy permanent invalidation).
pub fn reinit_gen_on() -> bool {
    #[cfg(test)]
    if let Some(v) = TEST_REINIT_GEN.with(|c| c.get()) {
        return v;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_RIVER_REINIT_GEN").map_or(true, |v| v.trim() != "0"))
}

#[cfg(test)]
thread_local! {
    static TEST_REINIT_GEN: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn transition_generation_for_target(
    setup: &mut FreshSetup,
    items: &mut [FreshItem],
    enabled: bool,
) -> Result<u64> {
    if !reinit_gen_on() {
        setup.invalidate();
        return Err(bad("RF6 shadow allocation replaced; generation invalidated"));
    }
    setup.invalidate();
    let mut next = FreshSetup::construct();
    next.initialize(next.generation, enabled)?;
    let new_gen = next.generation;
    for item in items.iter_mut() {
        item.generation = new_gen;
    }
    *setup = next;
    Ok(new_gen)
}

pub fn river_policy(river: bool, sorceress: bool) -> bool {
    // pf HOOK (actor-prop-shadows-missing (a)): normal gameplay unit init writes instance shadowMask 4 (player)
    // and renderer setup adds the secondary view mask 0xC, so the player casts into slice 1 (the character shadow) in every area. The diagnostic
    // D2R_RIVER_SECONDARY_FRESH=0/1 keeps its meaning. D2R_UNIT_SLICE1=0: the River Sorceress policy only.
    let diagnostic = std::env::var("D2R_RIVER_SECONDARY_FRESH").ok();
    if unit_slice1_on() && diagnostic.is_none() {
        return true;
    }
    policy(river, sorceress, diagnostic.as_deref())
}
/// The player character shadow (slice 1) in every area for every class whose caster binds the RF6 programs,
/// and no player draw into slice 0 (`D2R_UNIT_SLICE1=0`: old River-only Sorceress slice 1 + slice-0 player).
pub fn unit_slice1_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_UNIT_SLICE1").map_or(true, |v| v.trim() != "0"))
}
pub use crate::map_environment::publish_character_orientation;
use crate::map_environment::ORIENTATION;
/// The slice-1 orientation used by [`fit`]: the published profile orientation with the gate on, else the
/// fresh mode0 constant (equal to the installed Lava profile value, so the River is unchanged).
pub fn slice1_orientation() -> M4 {
    let published = if unit_slice1_on() { *ORIENTATION.lock().unwrap_or_else(|e| e.into_inner()) } else { None };
    match published {
        Some(q) => quaternion_matrix(q),
        None => mode0_orientation(),
    }
}
fn policy(river: bool, sorceress: bool, diagnostic: Option<&str>) -> bool {
    sorceress && match diagnostic {
        Some("0") => false,
        Some("1") => true,
        _ => river,
    }
}

#[test]
fn river_shadow_policy() {
    for river in [false, true] {
        for sorceress in [false, true] {
            assert_eq!(policy(river, sorceress, None), river && sorceress);
            assert!(!policy(river, sorceress, Some("0")));
            assert_eq!(policy(river, sorceress, Some("1")), sorceress);
        }
    }
}

pub const BODY_DITHER: crate::map_hair::ContainerSlice = (
    "data/hd/shaders/ps_models_shadows_dither_p.bin",
    "4773d4d8511857bb6171eb6c73f2bf1f5b2c87a5b08afa0132f9dfc653e5d5c8",
    4024,
    336,
    696,
    "ecefceebf89e8997396d0bf2292a1ad64840dc7213d09f0fd7cbf7a8f997e0ed",
);
pub const HAIR_DITHER: crate::map_hair::ContainerSlice = (
    "data/hd/shaders/ps_hair_shadows_dither_p.bin",
    "dccff7985c8ff941fad3e53b407eb5dfedc795aa0aa94d92246a27bd7f194d3d",
    1080,
    236,
    844,
    "870863f4a80727b3b98ce32af7c41ac05651fad2a51a1d162ea0a34057aaea3f",
);

#[derive(Debug)]
pub struct FreshSetup {
    generation: u64,
    mask: u32,
    power: f32,
    enable: bool,
    initialized: bool,
    valid: bool,
}
impl FreshSetup {
    pub fn construct() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            generation: NEXT.fetch_add(1, Ordering::Relaxed),
            mask: 1,
            power: 0.,
            enable: false,
            initialized: false,
            valid: true,
        }
    }
    pub fn initialize(&mut self, generation: u64, shadow_setting: bool) -> Result<()> {
        need(
            self.valid && generation == self.generation && !self.initialized,
            "RF6 fresh setup event order/generation",
        )?;
        self.mask = 0xc; // setup replaces the constructor field; never union with ctor mask
        self.power = 1.;
        self.enable = shadow_setting;
        self.initialized = true;
        Ok(())
    }
    pub fn invalidate(&mut self) {
        self.valid = false;
    }
    fn check(&self, generation: u64) -> Result<()> {
        need(
            self.valid && self.initialized && self.generation == generation,
            "RF6 initialized same-generation setup",
        )
    }
    fn admits(&self, item: &FreshItem) -> Result<bool> {
        self.check(item.generation)?;
        Ok(item.regular_member
            && item.mask & self.mask != 0
            && self.enable
            && self.power > 0.
            && item.opacity()?.is_some())
    }
    fn receipt(&self) -> Value {
        json!({"generation":self.generation,"mode":0,"mask":self.mask,"power":self.power,"enabled":self.enable,
            "initialized":self.initialized,"valid":self.valid,"bias":1.5,
            "domain":"owned fresh renderer setup; retail event history not observed"})
    }
}

/// A real owned item input for each retained caster draw, not MAIN's material opacity.
struct FreshItem {
    generation: u64,
    mask: u32,
    regular_member: bool,
    descriptor: u8,
    component: [f32; 2],
}
impl FreshItem {
    fn construct(generation: u64) -> Self {
        Self {
            generation,
            mask: 4,
            regular_member: true,
            descriptor: 0,
            component: [1., 1.],
        }
    }
    fn opacity(&self) -> Result<Option<f32>> {
        need(
            self.component.iter().all(|v| v.is_finite()),
            "RF6 finite same-incarnation Component44",
        )?;
        let opacity = if self.descriptor & 0x10 != 0 {
            1.
        } else {
            if self.component[0] < self.component[1] {
                self.component[0]
            } else {
                self.component[1]
            }
        };
        Ok((opacity >= f32::from_bits(0x34000000)).then_some(opacity))
    }
    fn bank(&self) -> Result<[u8; 464]> {
        let mut bank = [0; 464];
        let opacity = self
            .opacity()?
            .ok_or_else(|| bad("RF6 item opacity rejected by issuer"))?;
        bank[0x138..0x13c].copy_from_slice(&opacity.to_le_bytes());
        Ok(bank)
    }
    fn receipt(&self) -> Result<Value> {
        Ok(
            json!({"generation":self.generation,"caster_mask":self.mask,"regular_query_member":self.regular_member,
            "descriptor24":self.descriptor,"component44":self.component,"opacity":self.opacity()?,
            "bank_bytes":464,"defined_read":[312,316],"fragment_cb2_bound_bytes":320,
            "producer":"owned fresh Component44, no callbacks/updates in this fixture"}),
        )
    }
}

/// The RF6 slice-1 programs (installed ActorDepthVertex4 VS, the two dither PS
/// containers) prepared once per device and kept in the owner's device caches. Before, every actor's RF6 bind read
/// the VS from CASC and translated both programs again (the same inputs, the same prepared programs).
#[derive(Default)]
struct ProgramsStore(std::sync::Mutex<Option<std::sync::Arc<Programs>>>);
pub(super) fn programs_cached(owner: &crate::precise_stage::PreciseOwner) -> Result<std::sync::Arc<Programs>> {
    use d2r_assets::source::AssetSource;
    let store = owner.caches().get::<ProgramsStore>();
    let mut slot = store.0.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(p) = slot.as_ref() {
        return Ok(p.clone());
    }
    let mut source = d2r_assets::casc::CascSource::locate().map_err(bad)?;
    let profile = d2r_shader::actor::profile(d2r_shader::actor::ActorShader::ActorDepthVertex4);
    let mut shaders = crate::map_hair::HairShaders::default();
    let bytes = source.read(&profile.path).map_err(bad)?;
    shaders.files.push((profile.path, bytes.shared_bytes(), "installed RF6 VS"));
    let programs = std::sync::Arc::new(Programs::prepare(&shaders, &owner.device().limits())?);
    *slot = Some(programs.clone());
    Ok(programs)
}
/// A category-1 caster draw binds the first 320 bytes of the item bank as fragment CB2.
/// Monsters and NPCs start with shadowMask 8, so `8 & 0xC` selects slice 1. As for a fresh player
/// item, Component44 (1, 1) and descriptor 0 give opacity 1. The per-part Component44 values
/// for a fading unit remain unresolved.
pub(super) fn unit_item_bank(enabled: bool) -> Result<Option<[u8; 320]>> {
    let item = FreshItem { generation: 0, mask: 8, regular_member: true, descriptor: 0, component: [1., 1.] };
    // FreshSetup::admits with the initialized setup (mask 0xC, power 1) and the renderer shadow setting.
    if !(item.regular_member && item.mask & 0xc != 0 && enabled && item.opacity()?.is_some()) {
        return Ok(None);
    }
    let bank = item.bank()?;
    let mut out = [0u8; 320];
    out.copy_from_slice(&bank[..320]);
    Ok(Some(out))
}
pub struct Programs {
    pub body: d2r_shader_iridia::PreparedGraphics,
    pub hair: d2r_shader_iridia::PreparedGraphics,
    pub receipt: Value,
}

struct Draw {
    item: FreshItem,
    bank: wgpu::Buffer,
    last_bank: [u8; 320],
    ps: wgpu::BindGroup,
    mesh: usize,
    group: usize,
    source: Value,
}
/// Retains the same device and actor allocations as the existing caster. No geometry copies.
pub struct Caster {
    device: wgpu::Device,
    setup: FreshSetup,
    target: Option<wgpu::Texture>,
    pipelines: [wgpu::RenderPipeline; 3],
    vs: Vec<wgpu::BindGroup>,
    draws: Vec<Draw>,
    staged_serial: u64,
    staged_inputs: Value,
    last_cb3: Option<[u8; 1536]>,
    pub receipt: Value,
}
pub struct Frame {
    pub generation: u64,
    target: wgpu::Texture,
    expected_stage: u64,
    pub number: u64,
    pub fit: Fit,
    setup: Value,
}
impl Frame {
    pub fn receipt(&self) -> Value {
        json!({"frame":self.number,"setup":self.setup,"generation":self.generation,
            "expected_stage_serial":self.expected_stage,"view":self.fit.view,"clip":self.fit.slice.clip,
            "texture":self.fit.slice.texture,"inverse_projection":self.fit.slice.inverse_projection,"pcss":self.fit.slice.pcss,
            "camera_view":self.fit.camera_view,"camera_projection":self.fit.camera_projection,"focus":self.fit.focus,
            "fit_domain":"owned fresh mode0, position-present six-ray secondary; source ordered inverse",
            "retail_unresolved":["actual retail mode/event history","per-part post-callback Component44 and descriptor","retail query membership"]})
    }
}
impl Caster {
    pub(super) fn bind(
        owner: &crate::precise_stage::PreciseOwner,
        root: &Path,
        parent: &PlayerCaster,
        hair: &[crate::map_hair::HairMesh],
        views: &[(String, wgpu::TextureView)],
    ) -> Result<Self> {
        use crate::precise_stage as ps;
        use wgpu::util::DeviceExt;
        let device = owner.device();
        // The installed programs prepared once per device (`programs_cached`), not per actor bind.
        let programs = programs_cached(owner)?;
        let pair=|p:&d2r_shader_iridia::PreparedGraphics|->Result<(ps::StagePayload,ps::StagePayload)>{Ok((ps::StagePayload::from_shader_payload(p.vertex.payload())?,ps::StagePayload::from_shader_payload(p.fragment.payload())?))};
        let (bvs, bps) = pair(&programs.body)?;
        let (hvs, hps) = pair(&programs.hair)?;
        let bm = ps::create_pair(owner, &bvs, &bps)?;
        let hm = ps::create_pair(owner, &hvs, &hps)?;
        let bo = bm.layout.create(device, "RF6 original secondary body");
        let ho = hm.layout.create(device, "RF6 original secondary hair");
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
            .map(|(i, ((offset, ..), format))| wgpu::VertexAttribute {
                format,
                offset: *offset as u64,
                shader_location: i as u32,
            })
            .collect();
        let create = |mods: &ps::PrecisePipelineModules,
                      layout: &wgpu::PipelineLayout,
                      cull: sh::CasterCull| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("RF6 original secondary dither"),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &mods.vertex.module,
                    entry_point: Some(&mods.vertex.entry),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: 28,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &attrs,
                    })],
                },
                primitive: sh::caster_primitive(cull),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: sh::SHADOW_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(sh::depth_policy().compare),
                    stencil: Default::default(),
                    bias: sh::depth_policy().bias,
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &mods.fragment.module,
                    entry_point: Some(&mods.fragment.entry),
                    compilation_options: Default::default(),
                    targets: &[],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipelines = [
            create(&bm, &bo.pipeline_layout, sh::CasterCull::Back),
            create(&bm, &bo.pipeline_layout, sh::CasterCull::None),
            create(&hm, &ho.pipeline_layout, sh::CasterCull::None),
        ];
        let mut setup = FreshSetup::construct();
        setup.initialize(setup.generation, true)?;
        let mut vs = vec![];
        let mut draws = vec![];
        let table = crate::map_environment::original_sampler_table(root)?;
        let (sampler, _) = crate::map_hair::table_sampler(
            device,
            table.first().ok_or_else(|| bad("RF6 s0"))?,
            false,
        )?;
        let albedo = HAIR_MAPS.iter().find(|(s, _)| *s == 10).unwrap().1;
        let mut hair_mesh = 0;
        for (mi, m) in parent.meshes.iter().enumerate() {
            let is_hair = m.draws.first().is_some_and(|d| d.pipeline == 2);
            let (objects, vertex, fragment) = if is_hair {
                (&ho, &hvs, &hps)
            } else {
                (&bo, &bvs, &bps)
            };
            let mut bindings = vec![];
            for b in vertex.bindings() {
                need(b.group == 0, "RF6 original VS group")?;
                let resource = match b.binding {
                    0 => parent.cb0.as_entire_binding(),
                    2 => m.palette.as_entire_binding(),
                    3 => parent.cb3.as_entire_binding(),
                    127 => parent._static[0].as_entire_binding(),
                    b => return Err(bad(format!("RF6 VS binding {b}"))),
                };
                bindings.push(wgpu::BindGroupEntry {
                    binding: b.binding,
                    resource,
                });
            }
            vs.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("RF6 reused caster VS resources"),
                layout: &objects.bind_group_layouts[0],
                entries: &bindings,
            }));
            for (gi, _) in m.draws.iter().enumerate() {
                let item = FreshItem::construct(setup.generation);
                let bytes = item.bank()?;
                let bank = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("RF6 node4 fresh item bank"),
                    contents: &bytes[..320],
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                });
                let view = if is_hair {
                    let path = hair
                        .get(hair_mesh)
                        .and_then(|m| m.groups.get(gi))
                        .and_then(|g| g.maps.get(albedo))
                        .ok_or_else(|| bad("RF6 exact hair group albedo"))?;
                    Some(
                        views
                            .iter()
                            .find(|(p, _)| p == path)
                            .map(|(_, v)| v)
                            .ok_or_else(|| bad("RF6 uploaded hair albedo"))?,
                    )
                } else {
                    None
                };
                let mut entries = vec![];
                for b in fragment.bindings() {
                    need(b.group == 1, "RF6 original fragment group")?;
                    let resource = match b.binding {
                        2 => bank.as_entire_binding(),
                        42 => wgpu::BindingResource::TextureView(
                            view.ok_or_else(|| bad("RF6 actual hair t10"))?,
                        ),
                        128 => wgpu::BindingResource::Sampler(&sampler),
                        b => return Err(bad(format!("RF6 PS binding {b}"))),
                    };
                    entries.push(wgpu::BindGroupEntry {
                        binding: b.binding,
                        resource,
                    });
                }
                let ps = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("RF6 original item opacity and hair inputs"),
                    layout: &objects.bind_group_layouts[1],
                    entries: &entries,
                });
                let source = json!({"mesh":mi,"group":gi,"first":m.draws[gi].first,"count":m.draws[gi].count,
                    "program":if is_hair {"ps_hair_shadows_dither_p"}else{"ps_models_shadows_dither_p ALPHA_THRESHOLD=0"},
                    "t10":if is_hair{hair[hair_mesh].groups[gi].maps.get(albedo)}else{None},"s0":if is_hair{Some("original sampler table s0")}else{None}});
                let mut last_bank = [0u8; 320];
                last_bank.copy_from_slice(&bytes[..320]);
                draws.push(Draw {
                    item,
                    bank,
                    last_bank,
                    ps,
                    mesh: mi,
                    group: gi,
                    source,
                });
            }
            if is_hair {
                hair_mesh += 1;
            }
        }
        need(hair_mesh == hair.len(), "RF6 actual StandardHair roster")?;
        let receipt = json!({"programs":programs.receipt,"setup":setup.receipt(),"items":draws.iter().map(|d|d.item.receipt()).collect::<Result<Vec<_>>>()?,
            "draw_sources":draws.iter().map(|d|&d.source).collect::<Vec<_>>(),"mesh_sources":parent.receipt["meshes"],
            "geometry":"shared original caster VB/IB/palette/CB0/CB3; no duplicate meshes/textures"});
        Ok(Self {
            device: device.clone(),
            setup,
            target: None,
            pipelines,
            vs,
            draws,
            staged_serial: 0,
            staged_inputs: Value::Null,
            last_cb3: None,
            receipt,
        })
    }
    pub(super) fn stage(&mut self, bank: &[u8], palettes: Vec<Value>) {
        self.staged_serial += 1;
        if super::rf6_trace_receipts_needed() {
            self.staged_inputs =
                json!({"cb0_sha256":d2r_shader_iridia::sha256(&bank[..1536]),"palettes":palettes});
        }
    }
    pub(super) fn current_inputs(&self) -> Value {
        json!({"setup":self.setup.receipt(),"staged_serial":self.staged_serial,"staged":self.staged_inputs,
            "programs":self.receipt["programs"],"items":self.receipt["items"],"draw_sources":self.receipt["draw_sources"]})
    }
    pub(super) fn generation(&self) -> u64 {
        self.setup.generation
    }

    pub(super) fn frame(
        &mut self,
        device: &wgpu::Device,
        target: &sh::ShadowTargets,
        number: u64,
        focus: [f32; 3],
        view: &M4,
        projection: &M4,
        enabled: bool,
    ) -> Result<Frame> {
        self.build_frame(device, target, number, focus, view, projection, enabled, self.staged_serial + 1)
    }

    /// loadperf Report 73: resyncs the frame handle after `stage_owned_terrain` rebound and
    /// staged a new `PlayerCaster` mid-frame (`expected_stage = self.staged_serial`).
    pub(super) fn resync_after_stage(
        &mut self,
        device: &wgpu::Device,
        target: &sh::ShadowTargets,
        number: u64,
        focus: [f32; 3],
        view: &M4,
        projection: &M4,
        enabled: bool,
    ) -> Result<Frame> {
        self.build_frame(device, target, number, focus, view, projection, enabled, self.staged_serial)
    }

    #[allow(clippy::too_many_arguments)]
    fn build_frame(
        &mut self,
        device: &wgpu::Device,
        target: &sh::ShadowTargets,
        number: u64,
        focus: [f32; 3],
        view: &M4,
        projection: &M4,
        enabled: bool,
        expected_stage: u64,
    ) -> Result<Frame> {
        need(device == &self.device, "RF6 same device generation")?;
        if let Some(texture) = &self.target {
            if texture != &target.texture {
                let old_gen = self.setup.generation;
                let mut items: Vec<FreshItem> = self
                    .draws
                    .iter()
                    .map(|d| FreshItem {
                        generation: d.item.generation,
                        mask: d.item.mask,
                        regular_member: d.item.regular_member,
                        descriptor: d.item.descriptor,
                        component: d.item.component,
                    })
                    .collect();
                let new_gen = transition_generation_for_target(&mut self.setup, &mut items, enabled)?;
                for (d, item) in self.draws.iter_mut().zip(items) {
                    d.item = item;
                }
                self.target = Some(target.texture.clone());
                self.receipt["setup"] = self.setup.receipt();
                println!(
                    "906 RF6 shadow allocation replaced; reinitialized generation {old_gen} -> {new_gen} (D2R_RIVER_REINIT_GEN=0: invalidate)"
                );
            }
        } else {
            self.target = Some(target.texture.clone());
        }
        self.setup.check(self.setup.generation)?;
        self.setup.enable = enabled; // tracked current renderer shadow-setting publication
        let fit = fit(focus, view, projection, target.texture.width(), 1.5)?;
        Ok(Frame {
            generation: self.setup.generation,
            target: target.texture.clone(),
            expected_stage,
            number,
            fit,
            setup: if super::rf6_trace_receipts_needed() { self.setup.receipt() } else { Value::Null },
        })
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn record_fast(
        &mut self,
        queue: &wgpu::Queue,
        pass: &mut wgpu::RenderPass<'_>,
        meshes: &[CasterMeshGpu],
        hidden: &[bool],
        cb3: &wgpu::Buffer,
        frame: &Frame,
        restore: &wgpu::RenderPipeline,
    ) -> Result<(usize, Option<Value>)> {
        let fast = super::shadow_record_fast_on();
        let need_receipts = super::rf6_trace_receipts_needed();
        if !fast {
            let v = self.record(queue, pass, meshes, hidden, cb3, frame, restore)?;
            return Ok((v["draws"].as_u64().unwrap_or(0) as usize, Some(v)));
        }
        self.setup.check(frame.generation)?;
        need(
            self.target.as_ref() == Some(&frame.target)
                && self.staged_serial == frame.expected_stage,
            "RF6 same-frame target and staged actor",
        )?;
        let mut cb = [0u8; 1536];
        for (row, matrix) in [
            (5, &frame.fit.view),
            (21, &frame.fit.slice.clip),
            (29, &frame.fit.slice.clip),
        ] {
            for (i, v) in matrix.iter().enumerate() {
                cb[row * 16 + i * 4..row * 16 + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        if self.last_cb3.as_ref() != Some(&cb) {
            queue.write_buffer(cb3, 0, &cb);
            self.last_cb3 = Some(cb);
        }
        let mut n = 0usize;
        let mut items = if need_receipts { Vec::with_capacity(self.draws.len()) } else { Vec::new() };
        let mut last_pipe = usize::MAX;
        let mut last_mesh = usize::MAX;
        for d in &mut self.draws {
            if hidden.get(d.mesh).copied().unwrap_or(false) || !self.setup.admits(&d.item)? {
                continue;
            }
            let m = &meshes[d.mesh];
            let group = &m.draws[d.group];
            let bytes = d.item.bank()?;
            if d.last_bank != bytes[..320] {
                queue.write_buffer(&d.bank, 0, &bytes[..320]);
                d.last_bank.copy_from_slice(&bytes[..320]);
            }
            if group.pipeline != last_pipe {
                pass.set_pipeline(&self.pipelines[group.pipeline]);
                last_pipe = group.pipeline;
            }
            if d.mesh != last_mesh {
                pass.set_bind_group(0, &self.vs[d.mesh], &[]);
                pass.set_vertex_buffer(0, m.vb.slice(..));
                pass.set_index_buffer(m.ib.slice(..), wgpu::IndexFormat::Uint32);
                last_mesh = d.mesh;
            }
            pass.set_bind_group(1, &d.ps, &[]);
            pass.draw_indexed(group.first..group.first + group.count, 0, 0..1);
            n += 1;
            if need_receipts {
                items.push(
                    json!({"source":d.source,"pipeline":group.pipeline,"input":d.item.receipt()?}),
                );
            }
        }
        pass.set_pipeline(restore);
        let receipt = need_receipts.then(|| {
            json!({"draws":n,"slice":1,"frame":frame.number,"generation":frame.generation,"staged_serial":self.staged_serial,"fit":frame.receipt(),"items":items,"staged":self.staged_inputs})
        });
        Ok((n, receipt))
    }
    pub(super) fn record(
        &mut self,
        queue: &wgpu::Queue,
        pass: &mut wgpu::RenderPass<'_>,
        meshes: &[CasterMeshGpu],
        hidden: &[bool],
        cb3: &wgpu::Buffer,
        frame: &Frame,
        restore: &wgpu::RenderPipeline,
    ) -> Result<Value> {
        self.setup.check(frame.generation)?;
        need(
            self.target.as_ref() == Some(&frame.target)
                && self.staged_serial == frame.expected_stage,
            "RF6 same-frame target and staged actor",
        )?;
        let mut cb = [0u8; 1536];
        for (row, matrix) in [
            (5, &frame.fit.view),
            (21, &frame.fit.slice.clip),
            (29, &frame.fit.slice.clip),
        ] {
            for (i, v) in matrix.iter().enumerate() {
                cb[row * 16 + i * 4..row * 16 + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        queue.write_buffer(cb3, 0, &cb);
        let mut n = 0;
        let mut items = vec![];
        for d in &self.draws {
            if hidden.get(d.mesh).copied().unwrap_or(false) || !self.setup.admits(&d.item)? {
                continue;
            }
            let m = &meshes[d.mesh];
            let group = &m.draws[d.group];
            let bytes = d.item.bank()?;
            queue.write_buffer(&d.bank, 0, &bytes[..320]);
            pass.set_pipeline(&self.pipelines[group.pipeline]);
            pass.set_bind_group(0, &self.vs[d.mesh], &[]);
            pass.set_bind_group(1, &d.ps, &[]);
            pass.set_vertex_buffer(0, m.vb.slice(..));
            pass.set_index_buffer(m.ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(group.first..group.first + group.count, 0, 0..1);
            n += 1;
            items.push(
                json!({"source":d.source,"pipeline":group.pipeline,"input":d.item.receipt()?}),
            );
        }
        pass.set_pipeline(restore);
        Ok(
            json!({"draws":n,"slice":1,"frame":frame.number,"generation":frame.generation,"staged_serial":self.staged_serial,"fit":frame.receipt(),"items":items,"staged":self.staged_inputs}),
        )
    }
}
impl Programs {
    pub fn prepare(
        shaders: &crate::map_hair::HairShaders,
        limits: &wgpu::Limits,
    ) -> Result<Self> {
        use d2r_assets::source::AssetSource;
        use d2r_shader_iridia::resource_contract::{
            CallerContract, RESOURCE_REVISION, RegisterClass as R, ResourceContract,
            ResourceContractKind as K,
        };
        let mut shaders = shaders.clone();
        let mut casc = None;
        for spec in [BODY_DITHER, HAIR_DITHER] {
            if shaders.get(spec.0).is_err() {
                if casc.is_none() {
                    casc = Some(d2r_assets::casc::CascSource::locate().map_err(bad)?);
                }
                let bytes = casc.as_mut().unwrap().read(spec.0).map_err(bad)?;
                shaders.files.push((
                    spec.0.into(),
                    bytes.shared_bytes(),
                    "installed CASC, RF6 secondary original",
                ));
            }
        }
        let vp = d2r_shader::actor::profile(d2r_shader::actor::ActorShader::ActorDepthVertex4);
        let vs = crate::actor_prepare::source_from(&shaders, &vp).map_err(bad)?;
        let body_ps = shaders.extract(BODY_DITHER, d2r_shader_iridia::Stage::Fragment)?;
        let hair_ps = shaders.extract(HAIR_DITHER, d2r_shader_iridia::Stage::Fragment)?;
        let contracts = crate::map_hair::hair_contracts()?;
        let vc: CallerContract =
            serde_json::from_value(contracts["actor"]["ActorDepthVertex4"]["caller"].clone())
                .map_err(bad)?;
        let row = |class, register, binding, resource| ResourceContract {
            class,
            register,
            space: 0,
            count: 1,
            group: 1,
            binding,
            resource,
        };
        let opacity = row(
            R::ConstantBuffer,
            2,
            2,
            K::ConstantBuffer { bound_bytes: 320 },
        );
        let body_pc = CallerContract {
            revision: RESOURCE_REVISION.into(),
            resources: vec![opacity.clone()],
        };
        let hair_pc = CallerContract {
            revision: RESOURCE_REVISION.into(),
            resources: vec![
                opacity,
                row(
                    R::ShaderResource,
                    10,
                    42,
                    K::Texture {
                        dimension: "d2".into(),
                        arrayed: false,
                        multisampled: false,
                        sample: "float".into(),
                    },
                ),
                row(R::Sampler, 0, 128, K::Sampler { comparison: false }),
            ],
        };
        let target = crate::map_hair::ActorHairPrograms::target(limits);
        let draw = d2r_shader_iridia::stage_link::DrawContract {
            revision: d2r_shader_iridia::stage_link::DRAW_REVISION.into(),
            topology: "triangle-list".into(),
            base_group: 0,
            base_binding: 127,
        };
        let body = d2r_shader_iridia::prepare_controlled_graphics(
            "rof1261-fresh-secondary-body-v1",
            &vs,
            &body_ps,
            &vc,
            &body_pc,
            &draw,
            &target,
            None,
        )
        .map_err(bad)?;
        let hair = d2r_shader_iridia::prepare_controlled_graphics(
            "rof1261-fresh-secondary-hair-v1",
            &vs,
            &hair_ps,
            &vc,
            &hair_pc,
            &draw,
            &target,
            None,
        )
        .map_err(bad)?;
        body.validate_artifact().map_err(bad)?;
        hair.validate_artifact().map_err(bad)?;
        Ok(Self {
            receipt: json!({"body":body_ps.identity(),"hair":hair_ps.identity(),"vs":vs.identity(),
            "selection":"body ALPHA_THRESHOLD=0 and actual StandardHair, skin key4", "opacity":"node4 shadow item bank b2[19].z"}),
            body,
            hair,
        })
    }
}

fn finite(values: impl IntoIterator<Item = f32>) -> Result<()> {
    need(
        values
            .into_iter()
            .all(|v| v.is_finite() && !v.is_subnormal()),
        "RF6 finite normal-or-zero fit domain",
    )
}
fn inv(m: &M4) -> Result<M4> {
    let rows: Rows = std::array::from_fn(|r| std::array::from_fn(|c| m[r * 4 + c]));
    let rows = inverse::inverse(&rows).map_err(|e| bad(format!("RF6 ordered inverse {e:?}")))?;
    Ok(std::array::from_fn(|i| rows[i / 4][i % 4]))
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] * b[0] + a[1] * b[1]) + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(v: [f32; 3]) -> Result<[f32; 3]> {
    let length = dot(v, v).sqrt();
    need(length > 0. && length.is_finite(), "RF6 nonzero basis")?;
    let reciprocal = 1. / length;
    let out = v.map(|v| v * reciprocal);
    finite(out)?;
    Ok(out)
}
pub fn mode0_orientation() -> M4 {
    quaternion_matrix([0xbe652589, 0x3f3fdca3, 0xbe9ef18c, 0xbf0a4d5f].map(f32::from_bits))
}
fn quaternion_matrix([x, y, z, w]: [f32; 4]) -> M4 {
    [
        1. - 2. * (y * y + z * z),
        2. * (x * y + z * w),
        2. * (x * z - y * w),
        0.,
        2. * (x * y - z * w),
        1. - 2. * (x * x + z * z),
        2. * (y * z + x * w),
        0.,
        2. * (x * z + y * w),
        2. * (y * z - x * w),
        1. - 2. * (x * x + y * y),
        0.,
        0.,
        0.,
        0.,
        1.,
    ]
}

/// The slice-1 fit of a frame without the player's RF6 caster frame (a local hero
/// drawn by the other player path, a hidden avatar): the same six-ray fit and bias as `Caster::frame`, so every
/// slice-1 caster of the frame and the receivers share it.
pub fn unit_fit(target: &sh::ShadowTargets, focus: [f32; 3], view: &M4, projection: &M4) -> Result<Fit> {
    fit(focus, view, projection, target.texture.width(), 1.5)
}
#[derive(Clone)]
pub struct Fit {
    pub view: M4,
    pub slice: sh::SliceView,
    pub camera_view: M4,
    pub camera_projection: M4,
    pub focus: [f32; 3],
}
/// Position-present six-ray branch only. The host camera's LH basis is mapped
/// to the original ray axes; no AABB/position-absent or unknown mode branch.
pub fn fit(
    focus: [f32; 3],
    camera_view: &M4,
    camera_projection: &M4,
    resolution: u32,
    bias: f32,
) -> Result<Fit> {
    need(resolution > 0, "RF6 actual directional extent")?;
    finite(
        focus
            .into_iter()
            .chain([bias])
            .chain(*camera_view)
            .chain(*camera_projection),
    )?;
    let orientation = slice1_orientation(); // Profile characterShadowOrientation (was mode0_orientation())
    let forward = [orientation[8], orientation[9], orientation[10]];
    let eye = std::array::from_fn(|i| focus[i] - forward[i] * 200.);
    let z = norm(forward.map(|v| -v))?;
    let x = norm(cross([0., 1., 0.], z))?;
    let y = cross(z, x);
    let negative_eye = eye.map(|v| -v);
    let view = [
        x[0],
        y[0],
        z[0],
        0.,
        x[1],
        y[1],
        z[1],
        0.,
        x[2],
        y[2],
        z[2],
        0.,
        dot(negative_eye, x),
        dot(negative_eye, y),
        dot(negative_eye, z),
        1.,
    ];
    let mut inverse = inv(&view)?;
    let half = resolution as f32 * 0.5;
    for i in 12..15 {
        inverse[i] = (inverse[i] * half + 0.5).floor() / half;
    }
    inverse[15] = 1.;
    let view = inv(&inverse)?;
    let camera_inverse = inv(camera_view)?;
    let position = [camera_inverse[12], camera_inverse[13], camera_inverse[14]];
    let camera_right = [camera_inverse[0], camera_inverse[1], camera_inverse[2]];
    let camera_up = [camera_inverse[4], camera_inverse[5], camera_inverse[6]];
    let camera_forward = [camera_inverse[8], camera_inverse[9], camera_inverse[10]];
    let upper = focus[1] + 40.;
    let lower = focus[1];
    let mut points = [[0.; 3]; 6];
    for (i, point) in points.iter_mut().enumerate() {
        let pixel = if i < 2 {
            [i as f32, 1.]
        } else {
            [(i & 1) as f32, ((i >> 1) & 1) as f32]
        };
        let sx = (pixel[0] + pixel[0]) - 1.;
        let sy = 1. - (pixel[1] + pixel[1]);
        let (origin, direction) = if crate::camera::is_orthographic(camera_projection) {
            (
                std::array::from_fn(|c| {
                    (position[c] + sx * camera_right[c] / camera_projection[0])
                        + sy * camera_up[c] / camera_projection[5]
                }),
                camera_forward,
            )
        } else {
            (
                position,
                norm(std::array::from_fn(|c| {
                    (camera_forward[c] + sx * camera_right[c] / camera_projection[0])
                        + sy * camera_up[c] / camera_projection[5]
                }))?,
            )
        };
        let plane = if i < 2 { upper } else { lower };
        let distance = if direction[1] >= 0. {
            0.
        } else {
            (plane - origin[1]) / direction[1]
        };
        *point = std::array::from_fn(|c| direction[c] * distance + origin[c]);
        finite(*point)?;
    }
    let transform = |p: [f32; 3]| -> [f32; 3] {
        std::array::from_fn(|c| {
            ((p[0] * view[c] + view[12 + c]) + p[1] * view[4 + c]) + p[2] * view[8 + c]
        })
    };
    let mut min = [f32::MAX; 3];
    let mut max = [-f32::MAX; 3];
    for point in points {
        let p = transform(point);
        for c in 0..3 {
            min[c] = min[c].min(p[c]);
            max[c] = max[c].max(p[c]);
        }
    }
    for p in &points[2..] {
        max[2] = max[2].max(transform([p[0], upper, p[2]])[2]);
    }
    let width = max[0] - min[0];
    let height = max[1] - min[1];
    let far = -min[2];
    let near = -max[2];
    let depth = far - near;
    finite([width, height, far, near, depth])?;
    need(
        width > 0. && height > 0. && depth > 0.,
        "RF6 nondegenerate secondary fit",
    )?;
    let projection = [
        2. / width,
        0.,
        0.,
        0.,
        0.,
        2. / height,
        0.,
        0.,
        0.,
        0.,
        1. / depth,
        0.,
        -(min[0] + max[0]) / width,
        -(min[1] + max[1]) / height,
        far / depth,
        1.,
    ];
    let clip = sh::mul(&view, &projection);
    let texture = sh::mul(&clip, &sh::TEXTURE_BIAS);
    let slice = sh::SliceView {
        clip,
        texture,
        inverse_projection: inv(&projection)?,
        pcss: [bias / width, bias / height, near],
    };
    finite(
        slice
            .clip
            .into_iter()
            .chain(slice.texture)
            .chain(slice.inverse_projection)
            .chain(slice.pcss),
    )?;
    Ok(Fit {
        view,
        slice,
        camera_view: *camera_view,
        camera_projection: *camera_projection,
        focus,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fresh_shadow_fixture_lifecycle_opacity_fit() {
        let mut state = FreshSetup::construct();
        let generation = state.generation;
        let mut item = FreshItem::construct(generation);
        assert_eq!((state.mask, state.power), (1, 0.));
        assert!(state.admits(&item).is_err());
        assert!(state.initialize(generation + 1, true).is_err());
        state.initialize(generation, true).unwrap();
        assert_eq!(state.mask, 0xc);
        assert_eq!(state.power, 1.);
        assert!(state.initialize(generation, true).is_err());
        assert!(state.admits(&item).unwrap());
        state.enable = false;
        assert!(!state.admits(&item).unwrap());
        state.enable = true;
        state.power = 0.;
        assert!(!state.admits(&item).unwrap());
        state.power = 1.;
        state.mask = 1;
        assert!(!state.admits(&item).unwrap());
        state.mask = 0xc;
        item.regular_member = false;
        assert!(!state.admits(&item).unwrap());
        item.regular_member = true;
        assert!(!sh::casts_into_slice(0, item.mask));
        assert!(sh::casts_into_slice(1, item.mask));
        item.component = [0.25, 0.5];
        assert_eq!(item.opacity().unwrap(), Some(0.25));
        assert_eq!(
            f32::from_le_bytes(item.bank().unwrap()[312..316].try_into().unwrap()),
            0.25
        );
        item.descriptor = 0x10;
        assert_eq!(item.opacity().unwrap(), Some(1.));
        item.descriptor = 0;
        item.component = [0., 1.];
        assert!(!state.admits(&item).unwrap());
        item.component = [f32::from_bits(0x34000000), 1.];
        assert!(state.admits(&item).unwrap());
        item.component = [f32::from_bits(0x33ffffff), 1.];
        assert!(!state.admits(&item).unwrap());
        item.component = [f32::NAN, 1.];
        assert!(state.admits(&item).is_err());
        item = FreshItem::construct(generation + 1);
        assert!(state.admits(&item).is_err());
        state.invalidate();
        assert!(state.check(generation).is_err());
        let orientation = mode0_orientation();
        for (v, want) in orientation[8..11]
            .iter()
            .zip([-0.67084509, -0.70710671, -0.22353315])
        {
            assert!((v - want).abs() < 1e-6);
        }
        let focus = [861., 0., 1770.];
        let camera = crate::map_viewer::FlyCamera::original_pose(focus);
        let projection = crate::camera::foot_projection(
            1920.,
            1080.,
            crate::map_viewer::ORIGINAL_MODE1_DISTANCE,
        );
        let fit = fit(focus, &camera.view(), &projection, 4096, 1.5).unwrap();
        let old = sh::fit_slice(
            [-0.25853717, -0.7372773, 0.62416404],
            focus,
            &camera.view(),
            &projection,
            4096,
            false,
        )
        .unwrap();
        assert_ne!(fit.slice.clip, old.clip);
        let world = sh::transform(focus, &fit.slice.texture);
        assert!((0. ..=1.).contains(&world[0]) && (0. ..=1.).contains(&world[1]));
        let rows = sh::ReceiverRows::new(&camera.view(), &old, &fit.slice, 3, 0.8, 0.).unwrap();
        let mut reflection = d2r_animation::identity();
        reflection[10] = -1.;
        let rh_view = sh::mul(&camera.view(), &reflection);
        let point = sh::transform(focus, &rh_view);
        let receiver: M4 = std::array::from_fn(|i| {
            rows.rows.iter().find(|(r, _)| *r == 18 + i / 4).unwrap().1[i % 4]
        });
        let projected: [f32; 4] = std::array::from_fn(|c| {
            point[0] * receiver[c]
                + point[1] * receiver[4 + c]
                + point[2] * receiver[8 + c]
                + point[3] * receiver[12 + c]
        });
        for (a, b) in world.iter().zip(projected) {
            assert!((a - b).abs() < 0.0001, "caster and receiver matrices agree");
        }
        assert!(super::fit(focus, &camera.view(), &projection, 0, 1.5).is_err());
        println!(
            "RF6 fresh lifecycle, wrong generation, opacity minimum/force/threshold/NaN, independent fit and receiver agreement passed"
        );
    }
    #[test]
    #[ignore = "installed original containers and translator required"]
    fn fresh_shadow_fixture_original_fragments() {
        use d2r_assets::source::AssetSource;
        let mut source = d2r_assets::casc::CascSource::locate().unwrap();
        let mut shaders = crate::map_hair::HairShaders::default();
        let vs = d2r_shader::actor::profile(d2r_shader::actor::ActorShader::ActorDepthVertex4);
        let bytes = source.read(&vs.path).unwrap();
        shaders
            .files
            .push((vs.path, bytes.shared_bytes(), "installed CPU fixture"));
        let mut limits = wgpu::Limits::default();
        limits.max_bind_groups = 4;
        limits.max_bindings_per_bind_group = 1000;
        limits.max_uniform_buffer_binding_size = 65536;
        limits.max_storage_buffer_binding_size = 1 << 27;
        let programs = Programs::prepare(&shaders, &limits).unwrap();
        for (name, p) in [("body", programs.body), ("hair", programs.hair)] {
            let fragment =
                crate::precise_stage::StagePayload::from_shader_payload(p.fragment.payload())
                    .unwrap();
            println!(
                "RF6 original {name} fragment {} bindings {:?}",
                p.fragment.identity().source.dxbc_sha256,
                fragment.bindings()
            );
            assert!(
                fragment
                    .bindings()
                    .iter()
                    .any(|b| b.group == 1 && b.binding == 2)
            );
            if name == "hair" {
                assert!(fragment.bindings().iter().any(|b| b.binding == 42));
                assert!(fragment.bindings().iter().any(|b| b.binding == 128));
            }
        }
        println!("RF6 source programs {}", programs.receipt);
    }

    /// loadperf Report 73: ShadowTargets reallocation transitions `FreshSetup` and every
    /// `FreshItem` cleanly to a new generation (while rejecting stale old-generation handles and
    /// preserving legacy invalidation when `D2R_RIVER_REINIT_GEN=0`).
    #[test]
    fn rf6_target_reallocation_reinitializes_generation() {
        struct Guard;
        impl Drop for Guard {
            fn drop(&mut self) {
                TEST_REINIT_GEN.with(|c| c.set(None));
            }
        }
        let _g = Guard;

        // ON path: target reallocation invalidates gen1 and initializes a fresh gen2 for all items.
        TEST_REINIT_GEN.with(|c| c.set(Some(true)));
        let mut setup = FreshSetup::construct();
        let gen1 = setup.generation;
        setup.initialize(gen1, true).unwrap();
        let mut items = vec![FreshItem::construct(gen1), FreshItem::construct(gen1)];
        assert!(setup.admits(&items[0]).unwrap());

        let gen2 = transition_generation_for_target(&mut setup, &mut items, true).unwrap();
        assert_ne!(gen2, gen1, "new generation allocated");
        assert!(setup.check(gen1).is_err(), "stale generation rejected");
        assert!(setup.check(gen2).is_ok(), "new generation valid");
        for item in &items {
            assert_eq!(item.generation, gen2);
            assert!(setup.admits(item).unwrap());
        }
        // Second reallocation transitions cleanly gen2 -> gen3 as well.
        let gen3 = transition_generation_for_target(&mut setup, &mut items, false).unwrap();
        assert_ne!(gen3, gen2);
        assert!(setup.check(gen3).is_ok());
        assert!(!setup.admits(&items[0]).unwrap(), "enabled=false respected on new generation");

        // OFF rollback switch: legacy permanent invalidation preserved.
        TEST_REINIT_GEN.with(|c| c.set(Some(false)));
        let err = transition_generation_for_target(&mut setup, &mut items, true).unwrap_err();
        assert!(err.to_string().contains("generation invalidated"));
        assert!(setup.check(gen3).is_err(), "legacy off path invalidates setup");
    }
}
