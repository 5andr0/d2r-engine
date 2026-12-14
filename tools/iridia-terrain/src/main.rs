mod terrain_iridia;
use std::{fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<_> = std::env::args().collect();
    if a.len() != 3 && a.len() != 4 {
        return Err("iridia-terrain53 ORIGINAL_SOURCE_ROOT FRESH_OUTPUT [AUTHENTIC_SCENE_MANIFEST]; no native compiler argument/fallback".into());
    }
    let source = PathBuf::from(&a[1]);
    let out = PathBuf::from(&a[2]);
    if out.exists() {
        return Err("preserve existing output".into());
    }
    let s = terrain_iridia::Sources::load(|p| Ok(fs::read(source.join(p))?))?;
    let prefix = terrain_iridia::prepare_prefix(&s)?;
    terrain_iridia::validate_prefix(&s, &prefix)?;
    fs::create_dir_all(&out)?;
    fs::write(out.join("prefix.spv"), &prefix.spirv)?;
    fs::write(out.join("prefix.wgsl"), &prefix.canonical.wgsl)?;
    fs::write(out.join("prefix.json"), serde_json::to_vec_pretty(&prefix)?)?;
    fs::write(
        out.join("pixel-diagnostic.json"),
        serde_json::to_vec_pretty(&terrain_iridia::fragment_diagnostic(&s)?)?,
    )?;
    if let Some(manifest) = a.get(3) {
        let witness =
            terrain_iridia::terrain_scene::load_manifest(&s, std::path::Path::new(manifest))?;
        let result = terrain_iridia::terrain_scene::prepare_pixel(&s, &witness);
        match result {
            Ok(p) => {
                terrain_iridia::terrain_scene::validate_pixel(&s, &witness, &p)?;
                fs::write(out.join("pixel.wgsl"), &p.wgsl)?;
                fs::write(out.join("pixel-scene.json"), serde_json::to_vec_pretty(&p)?)?;
                println!("source-owned Terrain PS/stockNaga valid; no GPU/world admission");
            }
            Err(e) => {
                fs::write(
                    out.join("scene-failure.json"),
                    serde_json::to_vec_pretty(
                        &serde_json::json!({"error":e.to_string(),"GPU":false}),
                    )?,
                )?;
                return Err(e.into());
            }
        }
    }
    println!(
        "original402 prefix valid; GPU, current-world and general terrain admission remain separate"
    );
    Ok(())
}
