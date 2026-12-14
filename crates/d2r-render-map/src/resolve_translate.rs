//! grass / P7: the original weighted transparent resolve pair translated at first start
//! (pure, no file access).
//!
//! Until 1129 the map particle resolve (`map_particles::particle_gpu::WeightedResolve`) drew WGSL text
//! stored in `artifacts/rust-migration192/shader/resolve09/probe-final/receipt.json`, produced once
//! by the old vkd3d route (`d2r-shader`, a separately loaded LGPL library). The foliage resolve
//! (`map_foliage::ResolveStages`) already translates the same DXBC in process. This module
//! translates the installed `vs_transparent_resolve.bin` / `ps_transparent_resolve.bin`
//! (permutation 0) with the in-tree compiler into the **resolve09 binding layout**, so the
//! consumer keeps its bind group layouts, vertex layout and host inputs unchanged:
//!
//! - VS constant buffers: group 0, binding = register (CB3 -> `@group(0) @binding(3)`), 256 B
//!   (the source host's resolve root, `source_foliage_resolve23.h`);
//! - PS textures: group 1, binding 32 + register (t10..t13 -> 42..45), 2D float;
//! - PS samplers: group 1, binding 64 + register (s0 -> 64).
//!
//! One rule per resource class, derived from each program's own declarations; a declaration the
//! rule does not cover is a refusal with the program's text, never a guess.
use d2r_shader_iridia::{self as compiler, extract_original, SourceIdentity, Stage, TargetContract};
use compiler::resource_contract::{CallerContract, RegisterClass as C, ResourceContract, ResourceContractKind as K, RESOURCE_REVISION};
use compiler::stage_link::{DrawContract, DRAW_REVISION};

pub type Result<T> = std::result::Result<T, String>;

pub const VS_BIN: &str = "data/hd/shaders/vs_transparent_resolve.bin";
pub const PS_BIN: &str = "data/hd/shaders/ps_transparent_resolve.bin";
pub const PERMUTATION: u32 = 0;
pub const OUT_FILES: [&str; 2] = ["resolve-vs.wgsl", "resolve-fs.wgsl"];
pub const PROFILE: &str = "map-original-transparent-resolve";
/// 3.3.93847 DXBC identities (vs, ps) — informational console line only.
pub const REFERENCE_DXBC_SHA256: [&str; 2] =
    ["a23789185ad92ecd1f4fda84538b3e114498e0d3d68da36dcff0c3a81ca9a177", "37c94a4e28eae010f720e258267f9035b8b9fcfe83c3ffa5486eadddfac4364c"];
/// The source host binds every resolve constant buffer root at 256 bytes.
pub const CB_BYTES: u32 = 256;

pub struct ResolveDxbc {
    pub vs: Vec<u8>,
    pub ps: Vec<u8>,
}
pub struct ResolveWgsl {
    pub files: [(&'static str, String); 2],
}

pub fn dxbc_from_containers(vs_bin: &[u8], ps_bin: &[u8]) -> Result<ResolveDxbc> {
    let one = |name: &str, b: &[u8]| -> Result<Vec<u8>> {
        let r = d2r_assets::shader_container::ShaderResource::parse(b).map_err(|e| format!("{name}: {}", e.0))?;
        Ok(r.dxbc(PERMUTATION).map_err(|e| format!("{name}: {}", e.0))?.to_vec())
    };
    Ok(ResolveDxbc { vs: one(VS_BIN, vs_bin)?, ps: one(PS_BIN, ps_bin)? })
}

fn source(bytes: &[u8], stage: Stage) -> Result<compiler::SourceShader> {
    let hash = compiler::sha256(bytes);
    let id = SourceIdentity { path: format!("retained-source/{hash}.dxbc"), resource_sha256: hash.clone(), resource_bytes: bytes.len() as u64, offset: 0, byte_count: bytes.len() as u64, dxbc_sha256: hash, stage };
    let owned = bytes.to_vec();
    extract_original(&id, |_| Ok(owned)).map_err(|e| e.to_string())
}

/// The resolve09 namespace rule (module docs). `group` is 0 for the VS and 1 for the PS.
pub fn contract(program: &compiler::SourceShader, group: u32) -> Result<CallerContract> {
    let iface = compiler::inspect_source(program).map_err(|e| e.to_string())?.interface;
    let mut resources = vec![];
    for r in iface["resources"].as_array().ok_or("resolve resource list")? {
        let register = r["provenance"]["d3d"]["register"].as_u64().ok_or("resolve register")? as u32;
        let k = &r["kind"];
        let (class, binding, resource) = if k.get("constant_buffer").is_some() {
            (C::ConstantBuffer, register, K::ConstantBuffer { bound_bytes: CB_BYTES })
        } else if let Some(s) = k.get("sampler") {
            (C::Sampler, 64 + register, K::Sampler { comparison: s["comparison"].as_bool().ok_or("sampler comparison flag")? })
        } else if let Some(t) = k.get("texture") {
            let (dim, arrayed, sample) = (t["dim"].as_str().ok_or("texture dim")?, t["arrayed"].as_bool().ok_or("texture arrayed")?, t["sample"].as_str().ok_or("texture sample")?);
            if (dim, arrayed, sample) != ("d2", false, "float") {
                return Err(format!("resolve t{register}: {k} is not a 2D float view (rule does not cover it)"));
            }
            (C::ShaderResource, 32 + register, K::Texture { dimension: dim.into(), arrayed, multisampled: false, sample: sample.into() })
        } else {
            return Err(format!("resolve resource class not covered by the rule: {k}"));
        };
        resources.push(ResourceContract { class, register, space: 0, count: 1, group, binding, resource });
    }
    Ok(CallerContract { revision: RESOURCE_REVISION.into(), resources })
}
fn target() -> TargetContract {
    TargetContract {
        revision: "d2r-iridia50-target-v1".into(),
        backend: "vulkan".into(),
        max_bind_groups: 4,
        max_bindings_per_bind_group: 128,
        max_uniform_buffer_binding_size: 65536,
        max_storage_buffer_binding_size: 268_435_456,
        compute: None,
    }
}
fn list() -> DrawContract {
    // Six-vertex full-screen quad as a triangle list; draw words (unused by this pair) at g0/b127.
    DrawContract { revision: DRAW_REVISION.into(), topology: "triangle-list".into(), base_group: 0, base_binding: 127 }
}

/// Translates the resolve pair. Pure: the same DXBC gives the same text.
pub fn translate(dxbc: &ResolveDxbc) -> Result<ResolveWgsl> {
    let vs = source(&dxbc.vs, Stage::Vertex)?;
    let ps = source(&dxbc.ps, Stage::Fragment)?;
    let pair = compiler::prepare_graphics_pair(PROFILE, &vs, &ps, &contract(&vs, 0)?, &contract(&ps, 1)?, &list(), &target(), None).map_err(|e| format!("resolve pair: {e}"))?;
    let text = |p: &compiler::PreparedShader, what: &str| p.wgsl().map(str::to_owned).map_err(|e| format!("{what}: {e}"));
    Ok(ResolveWgsl { files: [(OUT_FILES[0], text(&pair.vertex, "resolve VS")?), (OUT_FILES[1], text(&pair.fragment, "resolve PS")?)] })
}

pub fn version_notes(dxbc: &ResolveDxbc) -> Vec<String> {
    [("vs_transparent_resolve", &dxbc.vs), ("ps_transparent_resolve", &dxbc.ps)]
        .into_iter()
        .zip(REFERENCE_DXBC_SHA256)
        .filter(|((_, b), want)| compiler::sha256(b) != *want)
        .map(|((name, b), want)| format!("resolve: VERSION {name}: installed DXBC {} differs from the 3.3.93847 identity {want} (translated as installed)", compiler::sha256(b)))
        .collect()
}

/// `(group, binding)` pairs a WGSL module declares, sorted (consumer layout check).
pub fn declared_bindings(wgsl: &str) -> Vec<(u32, u32)> {
    let num = |s: &str, key: &str| -> Option<u32> { s.split(key).nth(1)?.split(')').next()?.trim().parse().ok() };
    let mut v: Vec<(u32, u32)> = wgsl.lines().filter_map(|l| Some((num(l, "@group(")?, num(l, "@binding(")?))).collect();
    v.sort_unstable();
    v
}
/// Vertex input locations a WGSL vertex module declares (consumer vertex layout check).
pub fn vertex_locations(wgsl: &str) -> Vec<u32> {
    let entry = wgsl.split("@vertex").nth(1).and_then(|s| s.split("->").next()).unwrap_or("");
    let mut v: Vec<u32> = entry.split("@location(").skip(1).filter_map(|s| s.split(')').next()?.trim().parse().ok()).collect();
    v.sort_unstable();
    v
}

/// prep preparer: kind `resolve-wgsl`, outputs [`OUT_FILES`] plus `NOTES.txt`.
pub struct ResolveWgslPreparer;
impl d2r_assets::prepared::Preparer for ResolveWgslPreparer {
    fn kind(&self) -> String {
        "resolve-wgsl".into()
    }
    fn version(&self) -> u32 {
        1
    }
    fn label(&self) -> String {
        "transparent resolve shader translation".into()
    }
    fn params(&self) -> Vec<u8> {
        format!("layout=resolve09;cb={CB_BYTES};adapter={};topology=triangle-list", compiler::ADAPTER_REVISION).into_bytes()
    }
    fn prepare(&self, input: &d2r_assets::prepared::Inputs, out: &mut d2r_assets::prepared::Outputs) -> d2r_assets::Result<()> {
        let e = |s: String| d2r_assets::Error(s);
        let dxbc = dxbc_from_containers(&input.game(VS_BIN)?, &input.game(PS_BIN)?).map_err(e)?;
        let notes = version_notes(&dxbc);
        for n in &notes {
            eprintln!("{n}");
        }
        input.progress(0, 1, "translating the transparent resolve pair");
        for (name, text) in translate(&dxbc).map_err(e)?.files {
            out.put(name, text.into_bytes())?;
        }
        out.put("NOTES.txt", notes.join("\n").into_bytes())?;
        input.progress(1, 1, "done");
        Ok(())
    }
}

#[cfg(test)]
#[path = "resolve_translate_tests.rs"]
mod tests;
