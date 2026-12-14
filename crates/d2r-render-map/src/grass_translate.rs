//! Translation of the original grass programs at first start (pure, no file access).
//!
//! The streamed-map grass domain (881 modules) draws five original programs: the placement CS,
//! the shared VS, the visibility PS and the lighting PS. Until 1129 their WGSL came from files
//! written once by lane 881's probes (`S/map881/probe881d.rs`, `probe_e.rs`) with a frozen copy
//! of the project compiler. This module runs the same in-tree compiler (`d2r_shader_iridia`) with
//! the same caller contracts on the DXBC read from the installed game:
//!
//! - placement CS (`data/hd/shaders/cs_grass_placement_c.bin`, permutation 0):
//!   `prepare_controlled_compute("map-original-grass-placement", ..)`;
//! - visibility pair VS (`vs_grass_visibility_v.bin`) + PS (`ps_grass_visibility_p.bin`) and
//!   lighting pair VS + PS (`ps_grass_lighting_p.bin`), both linked with the source
//!   `triangle-strip` topology: `prepare_graphics_pair("map-original-grass-{visibility,lighting}881", ..)`.
//!
//! Everything here is a function of the input bytes: no clock, no path, no cache, no hash pin.
//! A different game build only changes the input bytes; the translator either prepares them or
//! returns its own refusal. The caller contracts below are the reference host's bindings (881):
//! they are authored host policy, and the lighting PS
//! contract is derived from that program's own declarations (one general rule, see
//! [`lighting_contract`]).
use d2r_shader_iridia::{self as compiler, extract_original, SourceIdentity, Stage, TargetContract};
use compiler::resource_contract::{BufferView, CallerContract, RegisterClass as C, ResourceContract, ResourceContractKind as K, RESOURCE_REVISION};
use compiler::stage_link::{DrawContract, DRAW_REVISION};

pub type Result<T> = std::result::Result<T, String>;

/// Installed shader containers (and permutation keys) of the five grass programs.
pub const CS_BIN: &str = "data/hd/shaders/cs_grass_placement_c.bin";
pub const VS_BIN: &str = "data/hd/shaders/vs_grass_visibility_v.bin";
pub const VIS_BIN: &str = "data/hd/shaders/ps_grass_visibility_p.bin";
pub const LIT_BIN: &str = "data/hd/shaders/ps_grass_lighting_p.bin";
pub const PERMUTATION: u32 = 0;
/// Output names; identical to the 881 payload file names, so a translated set and the labelled
/// `--grass-wgsl` override directory are interchangeable.
/// (Same order and names as `map_grass::WGSL_FILES`.)
pub const OUT_FILES: [&str; 5] = ["grass-vis-vs-881.wgsl", "grass-vis-fs-881.wgsl", "grass-lit-vs-881.wgsl", "grass-lit-fs-881.wgsl", "grass-cs-881.wgsl"];

/// Reference host record capacity of one streamed window (1152 x 1152 placement threads).
/// It sizes the structured-buffer views of the caller contracts; it does not appear in the WGSL.
pub const RECORD_CAPACITY: u32 = 1_327_104;
pub const RECORD_STRIDE: u32 = 160;
/// Profiles named by the 881 probes (part of the compiler's cache identity).
pub const CS_PROFILE: &str = "map-original-grass-placement";
pub const VIS_PROFILE: &str = "map-original-grass-visibility";
pub const LIT_PROFILE: &str = "map-original-grass-lighting";

/// DXBC containers of the five programs (four distinct: the VS is shared by both pairs).
pub struct GrassDxbc {
    pub cs: Vec<u8>,
    pub vs: Vec<u8>,
    pub vis: Vec<u8>,
    pub lit: Vec<u8>,
}
/// Translated WGSL, in [`OUT_FILES`] order: vis-vs, vis-fs, lit-vs, lit-fs, cs.
pub struct GrassWgsl {
    pub files: [(&'static str, String); 5],
}

/// Permutation [`PERMUTATION`] of each installed shader container (`ShaderResource` format).
pub fn dxbc_from_containers(cs_bin: &[u8], vs_bin: &[u8], vis_bin: &[u8], lit_bin: &[u8]) -> Result<GrassDxbc> {
    let one = |name: &str, b: &[u8]| -> Result<Vec<u8>> {
        let r = d2r_assets::shader_container::ShaderResource::parse(b).map_err(|e| format!("{name}: {}", e.0))?;
        Ok(r.dxbc(PERMUTATION).map_err(|e| format!("{name}: {}", e.0))?.to_vec())
    };
    Ok(GrassDxbc { cs: one(CS_BIN, cs_bin)?, vs: one(VS_BIN, vs_bin)?, vis: one(VIS_BIN, vis_bin)?, lit: one(LIT_BIN, lit_bin)? })
}

fn source(bytes: &[u8], stage: Stage) -> Result<compiler::SourceShader> {
    let hash = compiler::sha256(bytes);
    // The identity path is the 881 probes' relative label (content-addressed, no machine path).
    let id = SourceIdentity { path: format!("retained-source/{hash}.dxbc"), resource_sha256: hash.clone(), resource_bytes: bytes.len() as u64, offset: 0, byte_count: bytes.len() as u64, dxbc_sha256: hash, stage };
    let owned = bytes.to_vec();
    extract_original(&id, |_| Ok(owned)).map_err(|e| e.to_string())
}
fn binding(class: C, register: u32, group: u32, binding: u32, resource: K) -> ResourceContract {
    ResourceContract { class, register, space: 0, count: 1, group, binding, resource }
}
fn view(n: u64, stride: u64) -> BufferView {
    BufferView { source_first_element: 0, source_num_elements: n, source_stride_bytes: stride, source_resource_bytes: n * stride }
}
fn target(compute: bool) -> TargetContract {
    TargetContract {
        revision: "d2r-iridia50-target-v1".into(),
        backend: "vulkan".into(),
        max_bind_groups: 4,
        max_bindings_per_bind_group: 128,
        max_uniform_buffer_binding_size: 65536,
        max_storage_buffer_binding_size: 256 * 1024 * 1024,
        compute: compute.then(|| compiler::ComputeLimits { max_invocations_per_workgroup: 256, max_workgroup_size: [256, 256, 64], max_workgroup_storage_size: 16384 }),
    }
}
fn records() -> K {
    K::StructuredBuffer { stride_bytes: RECORD_STRIDE, view: view(RECORD_CAPACITY.into(), RECORD_STRIDE.into()) }
}

/// Placement CS caller contract (reference host `source_grass_runtime.h` bindings).
pub fn placement_contract() -> CallerContract {
    let mut r = vec![];
    for (reg, bytes) in [(10, 928), (3, 400), (11, 56336), (2, 64)] {
        r.push(binding(C::ConstantBuffer, reg, 0, reg, K::ConstantBuffer { bound_bytes: bytes }));
    }
    for reg in [0, 3, 4] {
        r.push(binding(C::Sampler, reg, 1, 64 + reg, K::Sampler { comparison: false }));
    }
    r.push(binding(C::ShaderResource, 10, 1, 10, K::Texture { dimension: "d2".into(), arrayed: true, multisampled: false, sample: "float".into() }));
    for reg in [35, 36, 41] {
        r.push(binding(C::ShaderResource, reg, 1, reg, K::Texture { dimension: "d2".into(), arrayed: false, multisampled: false, sample: "float".into() }));
    }
    r.push(binding(C::UnorderedAccess, 0, 2, 0, K::StorageBuffer { access: "write".into(), stride_bytes: RECORD_STRIDE, view: view(RECORD_CAPACITY.into(), RECORD_STRIDE.into()) }));
    r.push(binding(C::UnorderedAccess, 1, 2, 1, K::StorageBuffer { access: "read_write".into(), stride_bytes: 4, view: view(8, 4) }));
    CallerContract { revision: RESOURCE_REVISION.into(), resources: r }
}
/// Shared VS caller contract: bank root 3 (1536 B), zero biome CB4 (256 B), records t4.
pub fn vertex_contract() -> CallerContract {
    CallerContract { revision: RESOURCE_REVISION.into(), resources: vec![binding(C::ConstantBuffer, 3, 0, 3, K::ConstantBuffer { bound_bytes: 1536 }), binding(C::ConstantBuffer, 4, 0, 4, K::ConstantBuffer { bound_bytes: 256 }), binding(C::ShaderResource, 4, 1, 4, records())] }
}
/// Visibility PS caller contract: grass CB4 (56,336 B), s1, atlas t10 (2D array).
pub fn visibility_contract() -> CallerContract {
    CallerContract { revision: RESOURCE_REVISION.into(), resources: vec![binding(C::ConstantBuffer, 4, 2, 4, K::ConstantBuffer { bound_bytes: 56336 }), binding(C::Sampler, 1, 3, 65, K::Sampler { comparison: false }), binding(C::ShaderResource, 10, 3, 10, K::Texture { dimension: "d2".into(), arrayed: true, multisampled: false, sample: "float".into() })] }
}
/// Lighting PS caller contract, derived from the program's own resource declarations with one
/// rule per class (881 probe_e): constant buffers in group 2 at binding = register with the
/// reference host extents (CB2 zero biome 256 B, CB4 grass constants 56,336 B, every other CB a
/// 1536 B bank root); samplers in group 3 at 64 + register; buffers in group 2 at 20 + register
/// (structured t7 = window records, other structured buffers one element, typed buffers the
/// reference host light grid of 10 R32G32B32A32 elements); textures in group 3 at binding =
/// register with their declared dimension and sample type.
pub fn lighting_contract(lit: &compiler::SourceShader) -> Result<CallerContract> {
    let iface = compiler::inspect_source(lit).map_err(|e| e.to_string())?.interface;
    let mut res = vec![];
    for r in iface["resources"].as_array().ok_or("lighting PS resource list")? {
        let reg = r["provenance"]["d3d"]["register"].as_u64().ok_or("lighting PS register")? as u32;
        let k = &r["kind"];
        if k.get("constant_buffer").is_some() {
            let bound = match reg { 2 => 256, 4 => 56336, _ => 1536 };
            res.push(binding(C::ConstantBuffer, reg, 2, reg, K::ConstantBuffer { bound_bytes: bound }));
        } else if let Some(s) = k.get("sampler") {
            res.push(binding(C::Sampler, reg, 3, 64 + reg, K::Sampler { comparison: s["comparison"].as_bool().ok_or("sampler comparison flag")? }));
        } else if let Some(b) = k.get("buffer") {
            let kind = if let Some(st) = b.get("structured") {
                let stride = st["stride"].as_u64().ok_or("structured stride")?;
                let n = if reg == 7 { u64::from(RECORD_CAPACITY) } else { 1 };
                K::StructuredBuffer { stride_bytes: stride as u32, view: view(n, stride) }
            } else {
                K::TypedBuffer { format: "R32G32B32A32_FLOAT".into(), view: view(10, 16) }
            };
            res.push(binding(C::ShaderResource, reg, 2, 20 + reg, kind));
        } else if let Some(t) = k.get("texture") {
            res.push(binding(C::ShaderResource, reg, 3, reg, K::Texture { dimension: t["dim"].as_str().ok_or("texture dim")?.into(), arrayed: t["arrayed"].as_bool().ok_or("texture arrayed")?, multisampled: false, sample: t["sample"].as_str().ok_or("texture sample")?.into() }));
        } else {
            return Err(format!("lighting PS resource class not covered by the rule: {k}"));
        }
    }
    Ok(CallerContract { revision: RESOURCE_REVISION.into(), resources: res })
}
fn strip() -> DrawContract {
    DrawContract { revision: DRAW_REVISION.into(), topology: "triangle-strip".into(), base_group: 1, base_binding: 0 }
}

/// Translates the five grass programs. Pure: the same DXBC gives the same text.
pub fn translate(dxbc: &GrassDxbc) -> Result<GrassWgsl> {
    let cs = source(&dxbc.cs, Stage::Compute)?;
    let vs = source(&dxbc.vs, Stage::Vertex)?;
    let vis = source(&dxbc.vis, Stage::Fragment)?;
    let lit = source(&dxbc.lit, Stage::Fragment)?;
    let text = |p: &compiler::PreparedShader, what: &str| p.wgsl().map(str::to_owned).map_err(|e| format!("{what}: {e}"));
    let vc = vertex_contract();
    let visp = compiler::prepare_graphics_pair(VIS_PROFILE, &vs, &vis, &vc, &visibility_contract(), &strip(), &target(false), None).map_err(|e| format!("visibility pair: {e}"))?;
    let litp = compiler::prepare_graphics_pair(LIT_PROFILE, &vs, &lit, &vc, &lighting_contract(&lit)?, &strip(), &target(false), None).map_err(|e| format!("lighting pair: {e}"))?;
    let csp = compiler::prepare_controlled_compute(CS_PROFILE, &cs, &placement_contract(), &target(true)).map_err(|e| format!("placement CS: {e}"))?;
    Ok(GrassWgsl {
        files: [
            (OUT_FILES[0], text(&visp.vertex, "visibility VS")?),
            (OUT_FILES[1], text(&visp.fragment, "visibility PS")?),
            (OUT_FILES[2], text(&litp.vertex, "lighting VS")?),
            (OUT_FILES[3], text(&litp.fragment, "lighting PS")?),
            (OUT_FILES[4], text(&csp, "placement CS")?),
        ],
    })
}

/// 3.3.93847 DXBC identities (cs, vs, vis, lit) — for an informational console line only.
pub const REFERENCE_DXBC_SHA256: [&str; 4] = [
    "84ec08d1897567a0d66eb13e34672d2774d214ef1258241ddb1a60d4df75d584",
    "b39b1faa0603830f5f4f76315a63edba35c6f57829be9c321caff66bc245c1fa",
    "e76a442eff51bd6cf6b7d5cdba93f31f4c9f82a7a7eda250491785daf3dcfd99",
    "332a05da3da2717fcca68ae5dacde3beeee3e7412d39a21bf0e6727188495ae3",
];
/// Lines naming every program whose DXBC differs from the 3.3.93847 identity (never an error).
pub fn version_notes(dxbc: &GrassDxbc) -> Vec<String> {
    [(CS_BIN, &dxbc.cs), (VS_BIN, &dxbc.vs), (VIS_BIN, &dxbc.vis), (LIT_BIN, &dxbc.lit)]
        .iter()
        .zip(REFERENCE_DXBC_SHA256)
        .filter(|((_, b), want)| compiler::sha256(b) != *want)
        .map(|((name, b), want)| format!("grass: VERSION {name}: installed DXBC {} differs from the 3.3.93847 identity {want} (translated as installed)", compiler::sha256(b)))
        .collect()
}

// ------------------------------------------------------------ first-start preparer ----
/// prep preparer: kind `grass-wgsl`, outputs the five [`OUT_FILES`] plus `NOTES.txt`.
pub struct GrassWgslPreparer;
impl d2r_assets::prepared::Preparer for GrassWgslPreparer {
    fn kind(&self) -> String {
        "grass-wgsl".into()
    }
    /// Bump when the translator (compiler lineage or contracts) changes its output bytes.
    fn version(&self) -> u32 {
        1
    }
    fn label(&self) -> String {
        "grass shader translation".into()
    }
    fn params(&self) -> Vec<u8> {
        format!("capacity={RECORD_CAPACITY};adapter={};topology=triangle-strip", compiler::ADAPTER_REVISION).into_bytes()
    }
    fn prepare(&self, input: &d2r_assets::prepared::Inputs, out: &mut d2r_assets::prepared::Outputs) -> d2r_assets::Result<()> {
        let e = |s: String| d2r_assets::Error(s);
        input.progress(0, 2, "reading grass shader containers");
        let (cs, vs, vis, lit) = (input.game(CS_BIN)?, input.game(VS_BIN)?, input.game(VIS_BIN)?, input.game(LIT_BIN)?);
        let dxbc = dxbc_from_containers(&cs, &vs, &vis, &lit).map_err(e)?;
        let notes = version_notes(&dxbc);
        for n in &notes {
            eprintln!("{n}");
        }
        input.progress(1, 2, "translating 5 grass programs");
        let wgsl = translate(&dxbc).map_err(e)?;
        for (name, text) in wgsl.files {
            out.put(name, text.into_bytes())?;
        }
        out.put("NOTES.txt", notes.join("\n").into_bytes())?;
        input.progress(2, 2, "done");
        Ok(())
    }
}
/// The grass preparers (prep assembles the first-start list): the five grass programs
/// the P7 transparent resolve pair (`crate::resolve_translate`) and the map Standard pair
/// (`crate::standard_translate`).
pub fn preparers() -> Vec<Box<dyn d2r_assets::prepared::Preparer>> {
    vec![Box::new(GrassWgslPreparer), Box::new(crate::resolve_translate::ResolveWgslPreparer), Box::new(crate::standard_translate::StandardSpirvPreparer)]
}

#[cfg(test)]
#[path = "grass_translate_tests.rs"]
mod tests;
