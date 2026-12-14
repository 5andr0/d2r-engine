//! grass_clutter: translation of the original Clutter placement CS at first start (pure, no file
//! access), with the same in-tree compiler and caller-contract form as `grass_translate`.
//!
//! Program (public page `wiki/Technical/Clutter placement.md`): `cs_clutter_placement_c`,
//! permutation 0. It reads CB10 / CB3 / CB11 (the grass constant blocks; CB11 holds the clutter
//! rows written by `d2r_map::clutter_table`), s3, t36 (layer ids), t41 (height) and writes
//! u0 (32-byte records, 5184 per type) and u1 (one u32 counter per type).
//!
//! The bindings are the grass placement's (group 0 CBs at binding = register, group 1 samplers at
//! 64 + register and textures at binding = register, group 2 u0/u1), so the grass window's CB
//! buffers and input views bind unchanged. They are host policy (reference host form).
use d2r_shader_iridia::{self as compiler, extract_original, SourceIdentity, Stage, TargetContract};
use compiler::resource_contract::{BufferView, CallerContract, RegisterClass as C, ResourceContract, ResourceContractKind as K, RESOURCE_REVISION};

pub type Result<T> = std::result::Result<T, String>;

pub const CS_BIN: &str = "data/hd/shaders/cs_clutter_placement_c.bin";
pub const PERMUTATION: u32 = 0;
pub const CS_PROFILE: &str = "map-original-clutter-placement";
/// Records per type (72 x 72 grid points) and record stride (u0).
pub const RECORDS_PER_TYPE: u32 = d2r_map::clutter_table::RECORDS_PER_TYPE;
pub const RECORD_STRIDE: u32 = 32;
/// Counter words bound as u1 (the game's 39-type limit, rounded up).
pub const COUNTER_WORDS: u32 = 64;
/// Records capacity of the contract view: the game's 39-type limit.
pub const RECORD_CAPACITY: u32 = RECORDS_PER_TYPE * d2r_map::clutter_table::MAX_TYPES as u32;
/// 3.3.93847 DXBC identity (informational).
pub const REFERENCE_DXBC_SHA256: &str = "c490bf93";

/// Permutation [`PERMUTATION`] of the installed container.
pub fn dxbc_from_container(cs_bin: &[u8]) -> Result<Vec<u8>> {
    let r = d2r_assets::shader_container::ShaderResource::parse(cs_bin).map_err(|e| format!("{CS_BIN}: {}", e.0))?;
    Ok(r.dxbc(PERMUTATION).map_err(|e| format!("{CS_BIN}: {}", e.0))?.to_vec())
}

fn binding(class: C, register: u32, group: u32, binding: u32, resource: K) -> ResourceContract {
    ResourceContract { class, register, space: 0, count: 1, group, binding, resource }
}
fn view(n: u64, stride: u64) -> BufferView {
    BufferView { source_first_element: 0, source_num_elements: n, source_stride_bytes: stride, source_resource_bytes: n * stride }
}

/// Placement CS caller contract (grass placement form; CB extents of the grass blocks).
pub fn placement_contract() -> CallerContract {
    let mut r = vec![];
    for (reg, bytes) in [(10, 928), (3, 400), (11, 56336)] {
        r.push(binding(C::ConstantBuffer, reg, 0, reg, K::ConstantBuffer { bound_bytes: bytes }));
    }
    r.push(binding(C::Sampler, 3, 1, 67, K::Sampler { comparison: false }));
    for reg in [36, 41] {
        r.push(binding(C::ShaderResource, reg, 1, reg, K::Texture { dimension: "d2".into(), arrayed: false, multisampled: false, sample: "float".into() }));
    }
    let stride = u64::from(RECORD_STRIDE);
    r.push(binding(C::UnorderedAccess, 0, 2, 0, K::StorageBuffer { access: "write".into(), stride_bytes: RECORD_STRIDE, view: view(RECORD_CAPACITY.into(), stride) }));
    r.push(binding(C::UnorderedAccess, 1, 2, 1, K::StorageBuffer { access: "read_write".into(), stride_bytes: 4, view: view(COUNTER_WORDS.into(), 4) }));
    CallerContract { revision: RESOURCE_REVISION.into(), resources: r }
}

fn target() -> TargetContract {
    TargetContract {
        revision: "d2r-iridia50-target-v1".into(),
        backend: "vulkan".into(),
        max_bind_groups: 4,
        max_bindings_per_bind_group: 128,
        max_uniform_buffer_binding_size: 65536,
        max_storage_buffer_binding_size: 256 * 1024 * 1024,
        compute: Some(compiler::ComputeLimits { max_invocations_per_workgroup: 256, max_workgroup_size: [256, 256, 64], max_workgroup_storage_size: 16384 }),
    }
}

/// Translates the placement CS. Pure: the same DXBC gives the same text.
pub fn translate(cs_dxbc: &[u8]) -> Result<String> {
    let hash = compiler::sha256(cs_dxbc);
    let id = SourceIdentity { path: format!("retained-source/{hash}.dxbc"), resource_sha256: hash.clone(), resource_bytes: cs_dxbc.len() as u64, offset: 0, byte_count: cs_dxbc.len() as u64, dxbc_sha256: hash, stage: Stage::Compute };
    let owned = cs_dxbc.to_vec();
    let cs = extract_original(&id, |_| Ok(owned)).map_err(|e| e.to_string())?;
    let p = compiler::prepare_controlled_compute(CS_PROFILE, &cs, &placement_contract(), &target()).map_err(|e| format!("clutter placement CS: {e}"))?;
    p.wgsl().map(str::to_owned).map_err(|e| format!("clutter placement CS: {e}"))
}

// ------------------------------------------------------------------ draw pair ----

/// The Clutter draw programs. First requests (STATED): a type whose
/// material has AlphaThresholdEnabled = 1 draws `vs_clutter_v` with `ps_foliage_p` key 1
/// ({30:0, 32:1}); key [`VS_KEY_COLOUR`] when the model has a vertex colour stream.
pub const VS_BIN: &str = "data/hd/shaders/vs_clutter_v.bin";
pub const PS_BIN: &str = "data/hd/shaders/ps_foliage_p.bin";
pub const PS_KEY: u32 = 1;
/// VS keys: 0 = position, normal, tangent, uv (inputs v1..v4); 1 = with colour (v1..v5).
pub const VS_KEY_PLAIN: u32 = 0;
pub const VS_KEY_COLOUR: u32 = 1;
pub const DRAW_PROFILE: &str = "map-original-clutter-foliage";
/// 3.3.93847 DXBC identities (informational): VS key 0, VS key 1, PS key 1.
pub const REFERENCE_DRAW_SHA256: [&str; 3] = ["28fb6f71", "c9386f78", "a3e7889b"];
/// float4 elements of the shared light t8 (`map_lights::T8_BYTES` / 16: unit + 64 points + 32 spots).
pub const T8_ELEMENTS: u64 = crate::map_lights::T8_BYTES / 16;
/// Bank root bytes (one 96-row block per register), the foliage form.
pub const ROOT_BYTES: u32 = 1536;

/// Permutation `key` of an installed container.
pub fn permutation(bin: &[u8], key: u32, what: &str) -> Result<Vec<u8>> {
    let r = d2r_assets::shader_container::ShaderResource::parse(bin).map_err(|e| format!("{what}: {}", e.0))?;
    Ok(r.dxbc(key).map_err(|e| format!("{what} key {key}: {}", e.0))?.to_vec())
}

pub fn source(bytes: &[u8], stage: Stage) -> Result<compiler::SourceShader> {
    let hash = compiler::sha256(bytes);
    let id = SourceIdentity { path: format!("retained-source/{hash}.dxbc"), resource_sha256: hash.clone(), resource_bytes: bytes.len() as u64, offset: 0, byte_count: bytes.len() as u64, dxbc_sha256: hash, stage };
    let owned = bytes.to_vec();
    extract_original(&id, |_| Ok(owned)).map_err(|e| e.to_string())
}

/// Caller contract of one draw stage (0 = VS, 1 = PS) by one rule over the program's own
/// declarations, in the foliage stage namespace (group = stage; CB r, SRV 32 + r, sampler 96 + r)
/// so the PS group binds like a Foliage draw's: CBs = 1536-byte roots; textures as declared;
/// VS t4 = the clutter records (`records` elements of 32 bytes); PS t4 / t5 / t8 = the shared
/// light grid (count, 256 offsets, typed float4 records).
pub fn stage_contract(shader: &compiler::SourceShader, stage: usize, records: u64) -> Result<CallerContract> {
    let iface = compiler::inspect_source(shader).map_err(|e| e.to_string())?.interface;
    let group = stage as u32;
    let mut res = vec![];
    for r in iface["resources"].as_array().ok_or("draw resource list")? {
        let reg = r["provenance"]["d3d"]["register"].as_u64().ok_or("draw register")? as u32;
        let k = &r["kind"];
        if k.get("constant_buffer").is_some() {
            res.push(binding(C::ConstantBuffer, reg, group, reg, K::ConstantBuffer { bound_bytes: ROOT_BYTES }));
        } else if let Some(s) = k.get("sampler") {
            res.push(binding(C::Sampler, reg, group, 96 + reg, K::Sampler { comparison: s["comparison"].as_bool().ok_or("sampler comparison flag")? }));
        } else if let Some(b) = k.get("buffer") {
            let kind = match (stage, reg, b.get("structured").and_then(|s| s["stride"].as_u64())) {
                (0, 4, Some(32)) => K::StructuredBuffer { stride_bytes: RECORD_STRIDE, view: view(records, 32) },
                (1, 4, Some(4)) => K::StructuredBuffer { stride_bytes: 4, view: view(1, 4) },
                (1, 5, Some(1024)) => K::StructuredBuffer { stride_bytes: 1024, view: view(1, 1024) },
                (1, 8, None) => K::TypedBuffer { format: "R32G32B32A32_FLOAT".into(), view: view(T8_ELEMENTS, 16) },
                other => return Err(format!("clutter draw buffer not covered by the rule: stage {stage} t{reg} {other:?}")),
            };
            res.push(binding(C::ShaderResource, reg, group, 32 + reg, kind));
        } else if let Some(t) = k.get("texture") {
            res.push(binding(C::ShaderResource, reg, group, 32 + reg, K::Texture { dimension: t["dim"].as_str().ok_or("texture dim")?.into(), arrayed: t["arrayed"].as_bool().ok_or("texture arrayed")?, multisampled: false, sample: t["sample"].as_str().ok_or("texture sample")?.into() }));
        } else {
            return Err(format!("clutter draw resource class not covered by the rule: {k}"));
        }
    }
    Ok(CallerContract { revision: RESOURCE_REVISION.into(), resources: res })
}

/// The prepared pair and its contracts.
pub struct DrawPair {
    pub prepared: compiler::PreparedGraphics,
    pub vertex: CallerContract,
    pub pixel: CallerContract,
    /// HOST POLICY precise-refused: (VS program word, lift refusal) of every precise mark that
    /// was cleared because the lift has no admission for it yet; empty = the original VS as is.
    pub cleared: Vec<(u32, String)>,
}

/// `D2R_CLUTTER_PRECISE_CLEAR=0`: no [`DrawPair::cleared`] fallback (the pair is withheld instead).
pub fn precise_clear_enabled() -> bool {
    std::env::var("D2R_CLUTTER_PRECISE_CLEAR").map_or(true, |v| v != "0")
}

/// The refused precise instruction of a lift refusal: (program word, reason), if `e` is one.
fn precise_refusal(e: &str) -> Option<(u32, String)> {
    let at = e.find("DXBC at word ")? + "DXBC at word ".len();
    let rest = &e[at..];
    let word: u32 = rest[..rest.find(':')?].trim().parse().ok()?;
    // Display or Debug text of the refusal (quotes may be escaped).
    let rest = rest.strip_prefix(&format!("{word}: PrecisionDiagnostic {{ reason: "))?.trim_start_matches(['\\', '"']);
    let reason: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    (!reason.is_empty()).then_some((word, reason))
}

/// Byte offset of the first program word (version token) of the SHEX/SHDR chunk and its word count.
fn program(dxbc: &[u8]) -> Result<(usize, usize)> {
    let u = |o: usize| dxbc.get(o..o + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap())).ok_or_else(|| "DXBC truncated".to_owned());
    for c in 0..u(28)? as usize {
        let off = u(32 + 4 * c)? as usize;
        if matches!(dxbc.get(off..off + 4), Some(b"SHEX") | Some(b"SHDR")) {
            let n = u(off + 4)? as usize / 4;
            dxbc.get(off + 8..off + 8 + 4 * n).ok_or("DXBC program truncated")?;
            return Ok((off + 8, n));
        }
    }
    Err("DXBC without a program chunk".into())
}

fn word_at(dxbc: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(dxbc[at..at + 4].try_into().unwrap())
}

/// Program words of every instruction that carries a precise mask (opcode token bits 19..22).
pub fn precise_words(dxbc: &[u8]) -> Result<Vec<u32>> {
    let (base, n) = program(dxbc)?;
    let (mut p, mut out) = (2usize, vec![]);
    while p < n {
        let t = word_at(dxbc, base + 4 * p);
        let op = t & 0x7ff;
        // customdata (53) carries its length in the next word.
        let len = if op == 53 { if p + 1 < n { word_at(dxbc, base + 4 * (p + 1)) as usize } else { 0 } } else { ((t >> 24) & 0x7f) as usize };
        if op != 53 && (t >> 19) & 0xf != 0 {
            out.push(p as u32);
        }
        p += len.max(1);
    }
    Ok(out)
}

/// Clears the precise mask of the instruction at program `word` of `dxbc` (word 0 = version
/// token). Refuses a word outside the program or without a precise mask.
pub fn clear_precise(dxbc: &mut [u8], word: u32) -> Result<()> {
    let (base, n) = program(dxbc)?;
    if word as usize >= n {
        return Err(format!("word {word} outside the program"));
    }
    let at = base + 4 * word as usize;
    let t = word_at(dxbc, at);
    if (t >> 19) & 0xf == 0 {
        return Err(format!("word {word} carries no precise mask"));
    }
    dxbc[at..at + 4].copy_from_slice(&(t & !0x0078_0000).to_le_bytes());
    Ok(())
}

/// Translates a Clutter vertex and pixel pair, including foliage and Standard. Pure.
///
/// HOST POLICY precise-refused (unless `D2R_CLUTTER_PRECISE_CLEAR=0`): the lift admits a
/// precise mark only for the instruction forms the precision rules cover. The 3.3.93847 clutter VS
/// also marks forms no rule admits yet: `imad` (the record index), `ld_structured` (the record
/// reads) and `mov` with a source modifier.
/// 1. A mark the lift refuses is cleared at its word and the lift runs again; the other marks stay
///    controlled.
/// 2. If the lift then still refuses (the exact-move analysis of the remaining precise `mov`s does
///    not cover the structured record buffer), every remaining mark is cleared once and the VS lifts
///    uncontrolled (float contraction allowed). Standard uses the same translated vertex program
///    in its depth and opaque passes.
/// The cleared words and why are listed in [`DrawPair::cleared`].
pub fn translate_draw(vs_dxbc: &[u8], ps_dxbc: &[u8], records: u64) -> Result<DrawPair> {
    let mut vs = vs_dxbc.to_vec();
    let mut cleared: Vec<(u32, String)> = vec![];
    let mut all = false;
    loop {
        let e = match translate_draw_once(&vs, ps_dxbc, records) {
            Ok(mut p) => {
                p.cleared = cleared;
                return Ok(p);
            }
            Err(e) => e,
        };
        if !precise_clear_enabled() {
            return Err(e);
        }
        match precise_refusal(&e) {
            Some((word, reason)) if cleared.len() < 64 && !cleared.iter().any(|(w, _)| *w == word) => {
                clear_precise(&mut vs, word).map_err(|c| format!("{e} (precise clear: {c})"))?;
                cleared.push((word, reason));
            }
            _ if !all && !cleared.is_empty() => {
                all = true;
                let why = format!("all marks: {}", e.chars().take(120).collect::<String>());
                for w in precise_words(&vs)? {
                    clear_precise(&mut vs, w)?;
                    cleared.push((w, why.clone()));
                }
            }
            _ => return Err(e),
        }
    }
}

fn translate_draw_once(vs_dxbc: &[u8], ps_dxbc: &[u8], records: u64) -> Result<DrawPair> {
    let vs = source(vs_dxbc, Stage::Vertex)?;
    let ps = source(ps_dxbc, Stage::Fragment)?;
    let (vertex, pixel) = (stage_contract(&vs, 0, records)?, stage_contract(&ps, 1, records)?);
    let draw = compiler::stage_link::DrawContract { revision: compiler::stage_link::DRAW_REVISION.into(), topology: "triangle-list".into(), base_group: 0, base_binding: 127 };
    let mut t = target();
    t.compute = None;
    t.max_uniform_buffer_binding_size = u64::from(ROOT_BYTES);
    let prepared = compiler::prepare_graphics_pair(DRAW_PROFILE, &vs, &ps, &vertex, &pixel, &draw, &t, None).map_err(|e| format!("clutter draw pair: {e}"))?;
    Ok(DrawPair { prepared, vertex, pixel, cleared: vec![] })
}

#[cfg(test)]
#[path = "clutter_translate_tests.rs"]
mod tests;
