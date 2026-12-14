//! prep B12 W1a: the terrain cache CS as prepared DXIL.
//!
//! The DXIL is the CPU compile of `terrain_dxil::compile_terrain` (pinned SDK DXC `-Od`,
//! hal's HLSL options and register map; GPU-proven byte-equal to the hal route in B2). It is
//! filled on the first miss (the shader model is a device fact, so no first-start preparer can
//! make it) and read on every later start, so the terrain compute needs neither the lift parse
//! nor the DXC compile at start. A miss never refuses: the caller compiles as before.
//!
//! Store: `<prepared cache>/prep-dxil-terrain-cs/<key16>/{terrain.dxil,facts.json}`, written
//! to a temporary folder and renamed. The key covers everything the DXIL bytes depend on: the
//! prepared lift entry (its folder and stored artifact SHA-256), ring format, shader model,
//! SDK DXC SHA-256, the writer version of `terrain_dxil` and the target limits.
//!
//! A load
//! computes no hash. The DXIL bytes are not compared with their recorded SHA-256 (checked when the
//! entry is stored, cache build time; the risk of a damaged file is accepted); the structure checks
//! stay (facts parse, signed DXBC container). The key text carries the target contract JSON itself
//! instead of its SHA-256 (store v2: v1 entries miss once and are compiled and stored again). The
//! folder and bundle names are the first 16 hex digits of the SHA-256 of the key text (a metadata
//! string: names, revisions and recorded identities, no data); the full key text is stored in
//! `facts.json` and compared byte for byte on load.
use crate::terrain_dxil::{TerrainDxil, dxil_signed};
use naga::back::hlsl;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub use crate::terrain_cache_compute::RingFormat;

/// Entry kind (folder name in the prepared cache).
pub const KIND: &str = "prep-dxil-terrain-cs";
/// Layout of this store (bump on any change of the key or the files).
pub const STORE_VERSION: u32 = 2;
const DXIL: &str = "terrain.dxil";
const FACTS: &str = "facts.json";
/// Kind of the prepared lift the DXIL is compiled from (`lift`).
const LIFT_KIND: &str = "prep-lift-terrain-cs";
const LIFT_ARTIFACT: &str = "prepared.json";

/// A stored terrain DXIL that passed every check (`dxil.hlsl` is empty).
#[derive(Clone, Debug)]
pub struct PreparedTerrainDxil {
    pub dxil: TerrainDxil,
    /// Payload SHA-256 of the lift the DXIL was compiled from (the compute's payload pin).
    pub payload_sha256: String,
    pub facts: Value,
}

/// What the DXIL depends on, besides the bytes of the lift.
#[derive(Clone, Debug)]
pub struct DxilKey<'a> {
    pub format: RingFormat,
    pub shader_model: hlsl::ShaderModel,
    pub dxc_identity: &'a str,
    /// `terrain_dxil` writer version (HLSL options, register map, DXC arguments).
    pub writer_version: u32,
    pub limits: &'a wgpu::Limits,
}

fn sha(b: &[u8]) -> String {
    d2r_shader_iridia::sha256(b)
}
fn model(m: hlsl::ShaderModel) -> String {
    format!("{m:?}")
}

/// Identity of the installed lift entry: (cache root, "folder|artifact sha256").
fn lift_identity() -> Option<(PathBuf, String)> {
    let e = d2r_assets::prepared::get(LIFT_KIND)?;
    let (_, art) = e.files.get(LIFT_ARTIFACT).or_else(|| e.files.values().next())?;
    let root = e.dir.parent()?.parent()?.to_path_buf();
    let folder = e.dir.strip_prefix(&root).ok()?.to_string_lossy().replace('\\', "/");
    Some((root, format!("{folder}|{art}")))
}

/// Key text of `k` for lift identity `lift` (stored in facts and compared byte for byte; its hash
/// names the folder). deps 1209: the target contract JSON itself, not its SHA-256 (no hash).
pub fn key_text(lift: &str, k: &DxilKey) -> String {
    let target = serde_json::to_string(&crate::terrain_cache_compute::target(k.limits)).unwrap_or_default();
    format!(
        "{KIND} v{STORE_VERSION}; lift={lift}; format={:?}; shader_model={}; dxc={}; writer=v{}; target={target}",
        k.format,
        model(k.shader_model),
        k.dxc_identity,
        k.writer_version,
    )
}
/// A file name for `key` (a metadata string), the first 16 hex digits of its
/// SHA-256; allowed by the root rule 1209 because the full key is stored in facts and compared
/// byte for byte on load.
fn name16(key: &str) -> String {
    sha(key.as_bytes())[..16].to_owned()
}
fn folder(root: &Path, key: &str) -> PathBuf {
    root.join(KIND).join(name16(key))
}

/// The stored DXIL for `k` when present and every check passes; else `None` with one console
/// line (the caller compiles as before). Never refuses.
pub fn terrain_dxil(k: &DxilKey) -> Option<PreparedTerrainDxil> {
    let Some((root, lift)) = lift_identity() else {
        eprintln!("dxil: terrain cache shader: no prepared lift installed; compiling");
        return None;
    };
    let t = std::time::Instant::now();
    match load_at(&root, &lift, k) {
        Ok(p) => {
            eprintln!("dxil: terrain cache shader: prepared DXIL loaded in {:.0} ms ({} bytes, {})", t.elapsed().as_secs_f64() * 1e3, p.dxil.dxil.len(), model(k.shader_model));
            Some(p)
        }
        Err(why) => {
            eprintln!("dxil: terrain cache shader: prepared DXIL not used ({why}); compiling");
            None
        }
    }
}

fn bundle_key(key: &str) -> String {
    format!("raw/{KIND}/{}", name16(key))
}

/// [`terrain_dxil`] in cache `root` for lift identity `lift`.
pub fn load_at(root: &Path, lift: &str, k: &DxilKey) -> Result<PreparedTerrainDxil, String> {
    let key = key_text(lift, k);
    let dir = folder(root, &key);
    let (facts_bytes, dxil) = if d2r_assets::prepared_bundle::enabled() {
        if let Some(files) = d2r_assets::prepared_bundle::get_files(root, &bundle_key(&key)) {
            let f = files.get(FACTS).cloned().ok_or_else(|| "absent (facts missing in bundle)".to_string())?;
            let d = files.get(DXIL).cloned().ok_or_else(|| "dxil: missing in bundle".to_string())?;
            (f, d)
        } else {
            let f = std::fs::read(dir.join(FACTS)).map_err(|e| format!("absent ({e})"))?;
            let d = std::fs::read(dir.join(DXIL)).map_err(|e| format!("dxil: {e}"))?;
            (f, d)
        }
    } else {
        let f = std::fs::read(dir.join(FACTS)).map_err(|e| format!("absent ({e})"))?;
        let d = std::fs::read(dir.join(DXIL)).map_err(|e| format!("dxil: {e}"))?;
        (f, d)
    };
    let facts: Value = serde_json::from_slice(&facts_bytes).map_err(|e| format!("facts: {e}"))?;
    if facts["key"].as_str() != Some(key.as_str()) {
        return Err("key differs".into());
    }
    let s = |n: &str| facts[n].as_str().map(str::to_owned).ok_or(format!("facts.{n} missing"));
    // The DXIL bytes are not hashed on load (checked against dxil_sha256 at store).
    if facts["dxil_bytes"].as_u64() != Some(dxil.len() as u64) {
        return Err("DXIL length differs from facts".into());
    }
    if !dxil_signed(&dxil) {
        return Err("DXIL is not signed".into());
    }
    let args = facts["args"].as_array().ok_or("facts.args missing")?.iter().map(|a| a.as_str().map(str::to_owned).ok_or("facts.args not text")).collect::<Result<Vec<_>, _>>()?;
    let v = facts["dxc_version"].as_array().ok_or("facts.dxc_version missing")?;
    let ver = |i: usize| v.get(i).and_then(Value::as_u64).map(|x| x as u32).ok_or("facts.dxc_version not numbers");
    let dxil = TerrainDxil {
        format: k.format,
        shader_model: k.shader_model,
        hlsl: String::new(),
        hlsl_sha256: s("hlsl_sha256")?,
        entry: s("entry")?,
        args,
        dxil_sha256: s("dxil_sha256")?,
        dxil,
        signed: true,
        dxc_identity: s("dxc_identity")?,
        dxc_version: (ver(0)?, ver(1)?),
    };
    Ok(PreparedTerrainDxil { dxil, payload_sha256: s("payload_sha256")?, facts })
}

/// Stores `d` (the compile for `k`) after a miss, with the lift payload SHA-256 and the
/// adapter/driver facts. Failures print one line; the run goes on.
pub fn store_terrain_dxil(k: &DxilKey, payload_sha256: &str, adapter_facts: &Value, d: &TerrainDxil) {
    let Some((root, lift)) = lift_identity() else { return };
    match store_at(&root, &lift, k, payload_sha256, adapter_facts, d) {
        Ok(dir) => eprintln!("dxil: terrain cache shader: DXIL stored for later starts ({})", dir.display()),
        Err(e) => eprintln!("dxil: terrain cache shader: DXIL not stored ({e})"),
    }
}

/// [`store_terrain_dxil`] in cache `root` for lift identity `lift`.
pub fn store_at(root: &Path, lift: &str, k: &DxilKey, payload_sha256: &str, adapter_facts: &Value, d: &TerrainDxil) -> Result<PathBuf, String> {
    if d.format != k.format || d.shader_model != k.shader_model || d.dxc_identity != k.dxc_identity {
        return Err("the compile does not match its key".into());
    }
    if !d.signed || !dxil_signed(&d.dxil) || sha(&d.dxil) != d.dxil_sha256 {
        return Err("the DXIL is unsigned or differs from its SHA-256".into());
    }
    let key = key_text(lift, k);
    let dir = folder(root, &key);
    let facts = json!({"key": key, "kind": KIND, "store_version": STORE_VERSION, "format": format!("{:?}", d.format), "shader_model": model(d.shader_model),
        "hlsl_sha256": d.hlsl_sha256, "entry": d.entry, "args": d.args, "dxil_sha256": d.dxil_sha256, "dxil_bytes": d.dxil.len(), "signed": d.signed,
        "dxc_identity": d.dxc_identity, "dxc_version": [d.dxc_version.0, d.dxc_version.1], "payload_sha256": payload_sha256, "adapter": adapter_facts});
    if d2r_assets::prepared_bundle::enabled() {
        let mut files = std::collections::BTreeMap::new();
        files.insert(DXIL.to_owned(), d.dxil.clone());
        files.insert(FACTS.to_owned(), serde_json::to_vec_pretty(&facts).unwrap_or_default());
        d2r_assets::prepared_bundle::put_files(root, &bundle_key(&key), &files).map_err(|e| e.0)?;
        return Ok(dir);
    }
    let parent = dir.parent().ok_or("no parent")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let tmp = parent.join(format!(".tmp-{}-{}", std::process::id(), name16(&key)));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let write = || -> std::io::Result<()> {
        std::fs::write(tmp.join(DXIL), &d.dxil)?;
        std::fs::write(tmp.join(FACTS), serde_json::to_vec_pretty(&facts).unwrap_or_default())
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e.to_string());
    }
    // A concurrent start may have stored the same key: an existing folder is replaced only
    // when it does not load.
    if dir.exists() {
        if load_at(root, lift, k).is_ok() {
            let _ = std::fs::remove_dir_all(&tmp);
            return Ok(dir);
        }
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, &dir).map_err(|e| {
        let _ = std::fs::remove_dir_all(&tmp);
        e.to_string()
    })?;
    Ok(dir)
}

#[cfg(test)]
#[path = "dxil_tests.rs"]
mod tests;
