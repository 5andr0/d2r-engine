//! CPU listing of a model's sections (topology groups) and their materials.
//!
//! `model_sections ROOT MODEL...`: ROOT is a folder that holds the installed files at their
//! `data/...` paths (for example the GameFiles mirror `<D2R_GAME_FILES>/game`). For each model it
//! prints every raw mesh (vertex count, stride), every part (mesh, group, render layer, surface,
//! triangle count) and the material row it binds (material file, technique, scalar block,
//! alpha-threshold constant, maps in original order).
use d2r_map::generation::model_import::import_model;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        return Err("usage: model_sections ROOT MODEL...".into());
    }
    let root = PathBuf::from(&args[1]);
    for path in &args[2..] {
        let bytes = std::fs::read(root.join(path)).map_err(|e| format!("{path}: {e}"))?;
        let m = import_model(path, &bytes)?;
        println!("model {path} type {:?}, parts {}, materials {}", m.model_type, m.parts.len(), m.materials.len());
        for (i, r) in m.raw.iter().enumerate() {
            match &r.vertices {
                Some(v) => println!("  raw[{i}] {} vertices {} stride {} fields {}", r.name, v.count, v.stride, v.fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(",")),
                None => println!("  raw[{i}] {} (no vertex block)", r.name),
            }
        }
        for p in &m.parts {
            println!(
                "  part {} raw[{}] group {:?} layer {} surface {} ({}) tris {}",
                p.name,
                p.raw_mesh,
                p.group,
                p.render_layer,
                p.surface.name(),
                p.surface_detail.as_deref().unwrap_or("-"),
                p.indices.len() / 3
            );
            match p.material_row.map(|r| (r, &m.materials[r])) {
                Some((r, mat)) => {
                    println!(
                        "    row {r}: material {} technique {} scalar {:08x?} alpha_threshold {}",
                        mat.material.as_deref().unwrap_or("None"),
                        mat.technique.as_deref().unwrap_or("None"),
                        mat.scalar_block,
                        f32::from_bits(mat.alpha_threshold)
                    );
                    for (usage, file) in &mat.maps {
                        println!("      map {usage}: {}", file.as_deref().unwrap_or("None"));
                    }
                }
                None => println!("    no material row"),
            }
        }
    }
    Ok(())
}
