//! Full original scene40 CPU conversion with real source/after-setter owned bytes.
use d2r_shader::{compiler::CompilerModule, terrain, terrain_scene as scene};
use serde::Deserialize;
use std::{collections::BTreeMap, fs, path::PathBuf, sync::Arc};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Upload {
    banks: PathBuf,
    counts: PathBuf,
    indices: PathBuf,
    records: PathBuf,
    source_epoch: u64,
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<_> = std::env::args_os().collect();
    if a.len() != 8 {
        return Err("terrain_scene40_probe SOURCE APPROVED_COMPILER PACKET HOST_FILES ACTUAL_UPLOAD_FILES ASSOCIATION FRESH_OUTPUT".into());
    }
    let root = PathBuf::from(&a[1]);
    let out = PathBuf::from(&a[7]);
    if out.exists() {
        return Err("preserve existing outputs".into());
    }
    let s = terrain::TerrainSources::load(|p| Ok(fs::read(root.join(p))?))?;
    let files: BTreeMap<String, PathBuf> = serde_json::from_slice(&fs::read(&a[4])?)?;
    let host = Arc::new(scene::Host::seal(|r| {
        let path = files.get(&format!("{r:?}")).ok_or_else(|| {
            d2r_shader::ShaderError::Unsupported("required actual host role absent".into())
        })?;
        Ok(fs::read(path)?.into())
    })?);
    let source = Arc::new(scene::Source::seal(
        &s,
        fs::read(&a[3])?.into(),
        host,
        fs::read(&a[6])?.into(),
    )?);
    let u: Upload = serde_json::from_slice(&fs::read(&a[5])?)?;
    let w = scene::Inputs::seal(
        source,
        scene::OwnedFrame {
            banks: fs::read(u.banks)?.into(),
            counts: fs::read(u.counts)?.into(),
            indices: fs::read(u.indices)?.into(),
            records: fs::read(u.records)?.into(),
            source_epoch: u.source_epoch,
        },
    )?;
    let c = unsafe { CompilerModule::open(std::path::Path::new(&a[2])) }?;
    fs::create_dir_all(&out)?;
    let (raw, bindings, messages) = scene::translate(&s, &c)?;
    fs::write(out.join("pixel-translated.spv"), &raw)?;
    fs::write(
        out.join("descriptors.json"),
        serde_json::to_vec_pretty(&bindings)?,
    )?;
    fs::write(out.join("compiler-messages.txt"), messages)?;
    let (spec, report) = scene::specialize(&raw, &w)?;
    fs::write(out.join("pixel-specialized.spv"), &spec)?;
    fs::write(
        out.join("specialization-report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    let (p, b) = scene::convert(&raw, &s, &w, &c.identity)?;
    fs::write(out.join("pixel-lowered.spv"), &b)?;
    fs::write(out.join("pixel.wgsl"), &p.shader.wgsl)?;
    fs::write(
        out.join("fragment-program.json"),
        serde_json::to_vec_pretty(&p)?,
    )?;
    scene::store(&out.join("cache"), &s, &w, &p, &b)?;
    let (q, z) = scene::load(&out.join("cache"), &s, &w, &p.identity)?.ok_or("cache absent")?;
    scene::validate(&s, &w, &q, &z)?;
    if z != b {
        return Err("cache replay changed".into());
    }
    let (v, vb) = terrain::compose(&s)?;
    fs::write(out.join("vertex.spv"), &vb)?;
    fs::write(out.join("vertex.wgsl"), &v.wgsl)?;
    fs::write(
        out.join("vertex-program.json"),
        serde_json::to_vec_pretty(&v)?,
    )?;
    let pair = scene::link(&s, &w, &v, &vb, &p, &b)?;
    fs::write(out.join("pair.json"), serde_json::to_vec_pretty(&pair)?)?;
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"CPU_only":true,"GPU":false,"runtime_admitted":false,"compiler":c.identity,"identity":p.identity,"fragment_key":p.identity.key()?,"pair":pair,"tile":w.source().tile(),"frame":w.source().frame(),"bank_sha256":d2r_shader::sha256(w.banks()),"actual_light_sha256":w.light_bytes().map(d2r_shader::sha256),"qualification":"Actual source-owned current-controlled source host bank/light bytes; no current GPU/world/allocator/native domain/cycle/raster/Metal authority."}),
        )?,
    )?;
    Ok(())
}
