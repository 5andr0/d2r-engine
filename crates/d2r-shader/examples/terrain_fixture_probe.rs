//! Authentic CPU fixture conversion, no assumed domain samples or GPU authority.
use d2r_shader::{compiler::CompilerModule, terrain, terrain_fixture as fixture};
use std::{fs, path::PathBuf, sync::Arc};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<_> = std::env::args_os().collect();
    if a.len() != 6 {
        return Err(
            "terrain_fixture_probe SOURCE APPROVED_COMPILER PACKET HOST FRESH_OUTPUT".into(),
        );
    }
    let root = PathBuf::from(&a[1]);
    let out = PathBuf::from(&a[5]);
    if out.exists() {
        return Err("preserve existing output".into());
    }
    let s = terrain::TerrainSources::load(|p| Ok(fs::read(root.join(p))?))?;
    let w = fixture::Inputs::seal(&s, Arc::from(fs::read(&a[3])?), Arc::from(fs::read(&a[4])?))?;
    let c = unsafe { CompilerModule::open(std::path::Path::new(&a[2])) }?;
    fs::create_dir_all(&out)?;
    let (raw, bindings, messages) = fixture::translate(&s, &c)?;
    fs::write(out.join("pixel-translated.spv"), &raw)?;
    fs::write(
        out.join("descriptors.json"),
        serde_json::to_vec_pretty(&bindings)?,
    )?;
    fs::write(out.join("compiler-messages.txt"), messages)?;
    let (specialized, report) = fixture::specialize(&raw, &w)?;
    fs::write(out.join("pixel-specialized.spv"), &specialized)?;
    fs::write(
        out.join("specialization-report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    let (p, b) = fixture::convert(&raw, &s, &w, &c.identity)?;
    fs::write(out.join("pixel-lowered.spv"), &b)?;
    fs::write(out.join("pixel.wgsl"), &p.shader.wgsl)?;
    fs::write(
        out.join("fragment-program.json"),
        serde_json::to_vec_pretty(&p)?,
    )?;
    fixture::store(&out.join("cache"), &s, &w, &p, &b)?;
    let (replay, rb) =
        fixture::load(&out.join("cache"), &s, &w, &p.identity)?.ok_or("cache missing")?;
    fixture::validate(&s, &w, &replay, &rb)?;
    if rb != b {
        return Err("cache replay differs".into());
    }
    let (v, vb) = terrain::compose(&s)?;
    fs::write(out.join("vertex.spv"), &vb)?;
    fs::write(out.join("vertex.wgsl"), &v.wgsl)?;
    fs::write(
        out.join("vertex-program.json"),
        serde_json::to_vec_pretty(&v)?,
    )?;
    let pair = fixture::link(&s, &w, &v, &vb, &p, &b)?;
    fs::write(out.join("pair.json"), serde_json::to_vec_pretty(&pair)?)?;
    fs::write(
        out.join("receipt.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"CPU_only":true,"GPU":false,"runtime_admitted":false,"identity":p.identity,"fragment_key":p.identity.key()?,"pair":pair,"domain":w.domain(),"bank_bytes":w.banks().len(),"vertex_bytes":w.vertices().len(),"index_bytes":w.indices().len(),"current_resource_or_raster_authority":false,"qualification":"Whole original Terrain PS; exact unchanged owned Native08 banks. Eight mismatched array results UNOBSERVED, matching NULL semantics separate. Explicit domain/cycle/geometry, source-authoritative current setters/resources, actual uploads/allocator/last-use and raster/Metal remain separate."}),
        )?,
    )?;
    Ok(())
}
