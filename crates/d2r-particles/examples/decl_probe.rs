//! regress CPU probe: the exported attribute declarations of one `.particles` file (name, ExportedType, default
//! fields as f32/u32) and, per layer cache, which `Attribs` carry an `AttrDefaultValue*` field. Read-only; used to
//! see what `D2R_PVM_DECL_DEFAULTS` (Batch 24/25) newly supplies to the Act I town fog programs.
use d2r_particles::pvm::asset::Model;
fn words(b: &[u8]) -> String {
    b.chunks_exact(4)
        .map(|c| {
            let u = u32::from_le_bytes(c.try_into().unwrap());
            format!("{:.4}/{u}", f32::from_bits(u))
        })
        .collect::<Vec<_>>()
        .join(" ")
}
fn main() {
    let path = std::env::args().nth(1).expect("file.particles");
    let model = Model::read(&std::fs::read(&path).unwrap()).unwrap();
    let mut kinds = std::collections::BTreeMap::<&str, usize>::new();
    for o in &model.objects {
        *kinds.entry(o.kind.as_ref()).or_default() += 1;
    }
    println!("objects {} kinds {kinds:?}", model.objects.len());
    for o in &model.objects {
        if o.kind == "CParticleAttributeDeclaration" {
            let ty = o.field("ExportedType").map(|f| words(&f.bytes)).unwrap_or_else(|| "absent(31)".into());
            let defs: Vec<String> = o.fields.iter().filter(|f| f.name.starts_with("DefaultValue")).map(|f| format!("{}={}", f.name, words(&f.bytes))).collect();
            let other: Vec<String> = o.fields.iter().filter(|f| !f.name.starts_with("DefaultValue") && f.name != "ExportedType" && f.name != "ExportedName").map(|f| f.name.to_string()).collect();
            println!("decl {} type {ty} | {} | other {}", o.string("ExportedName"), defs.join(" "), other.join(","));
        }
    }
    for o in &model.objects {
        if o.kind != "CLayerCompileCache" {
            continue;
        }
        for uid in o.links("Attribs") {
            let Some(a) = model.object(uid) else { continue };
            let name = a.field("AttrName").map(|f| f.string.as_str().to_owned()).unwrap_or_default();
            let ty = a.field("AttrType").map(|f| words(&f.bytes)).unwrap_or_default();
            let defs: Vec<String> = a.fields.iter().filter(|f| f.name.starts_with("AttrDefault")).map(|f| format!("{}={}", f.name, words(&f.bytes))).collect();
            println!("layer {} attr {name} type {ty} | {}", o.uid, defs.join(" "));
        }
    }
}
