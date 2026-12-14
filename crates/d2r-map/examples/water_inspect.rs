//! Read-only original Water GR2 declaration/material inventory; no GPU or producer admission.
use d2r_assets::{gr2::Reader, model};
use serde_json::json;
use sha2::{Digest, Sha256};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut out = vec![];
    for path in std::env::args().skip(1) {
        let bytes = std::fs::read(&path)?;
        let mut r = Reader::new(&bytes)?;
        let m = model::read_model(&mut r)?;
        let field = r.find(r.root(), "Meshes")?;
        let mut materials = vec![];
        for n in r.array(field)? {
            let f = r.find(n, "MaterialBindings")?;
            for binding in r.array(f)? {
                let f = r.find(binding, "Material")?;
                let mat = r.object(f)?;
                let f = r.find(mat, "ExtendedData")?;
                let ext = r.object(f)?;
                let mut values = vec![];
                for member in r.members(ext)? {
                    let f = r.find(ext, &member.name)?;
                    let value = if member.kind == 8 {
                        json!(r.string(f)?)
                    } else {
                        let mut v = vec![];
                        for i in 0..member.array.max(1) {
                            v.push(r.number(f.clone(), i)?)
                        }
                        json!(v)
                    };
                    values.push(json!({"name":member.name,"kind":member.kind,"array":member.array,"value":value}));
                }
                materials.push(values);
            }
        }
        let meshes:Vec<_> = m.meshes.iter().map(|m| json!({"name":m.name,"scale":m.vertex_scale,"vertices":m.vertices.len(),"indices":m.indices.len(),"rawStride":m.raw_vertices.stride(),"fields":m.raw_vertices.fields().iter().map(|f|json!({"name":f.name,"kind":f.original_kind,"array":f.array_len,"offset":f.offset,"bytes":f.byte_size})).collect::<Vec<_>>(),"groups":m.groups.iter().map(|g|json!({"first":g.first_index,"count":g.index_count,"material":g.material,"maps":g.texture_maps})).collect::<Vec<_>>()})).collect();
        out.push(json!({"path":path,"sourceSHA":format!("{:x}",Sha256::digest(&bytes)),"meshes":meshes,"materials":materials}));
    }
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}
