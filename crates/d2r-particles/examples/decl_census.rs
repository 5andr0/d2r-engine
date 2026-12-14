//! well (2026-12-08) CPU census: per installed `.particles` file, the exported attributes whose effect
//! declaration default (`CParticleAttributeDeclaration` `DefaultValue*`) differs from a layer compile cache default
//! (`CLayerCompileCacheAttrib` `AttrDefaultValueF4` / `AttrDefaultValueI4`). Those are the attributes where the bind
//! rule "cache first, declaration as fallback" (`bind.rs`, Batch 24) and "declaration first" disagree.
//! Usage: decl_census <file.particles>... (prints one line per differing attribute and a summary).
use d2r_particles::pvm::asset::Model;

fn w16(b: &[u8]) -> [u32; 4] {
    let mut v = [0u32; 4];
    for (i, c) in b.chunks_exact(4).take(4).enumerate() {
        v[i] = u32::from_le_bytes(c.try_into().unwrap());
    }
    v
}

fn main() {
    let (mut files, mut hit_files, mut hits) = (0usize, 0usize, 0usize);
    for path in std::env::args().skip(1) {
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let Ok(model) = Model::read(&bytes) else { continue };
        files += 1;
        let mut decl = std::collections::BTreeMap::<String, [u32; 4]>::new();
        for o in model.objects.iter().filter(|o| o.kind == "CParticleAttributeDeclaration") {
            let raw = ["DefaultValueF1", "DefaultValueF2", "DefaultValueF3", "DefaultValueF4", "DefaultValueF3C", "DefaultValueF3D", "DefaultValueF3S", "DefaultValueF4C", "DefaultValueI1", "DefaultValueI2", "DefaultValueI3", "DefaultValueI4"]
                .iter()
                .find_map(|n| o.field(n));
            let v = raw.map(|f| w16(&f.bytes)).unwrap_or([0; 4]);
            decl.insert(format!("__a_{}", o.string("ExportedName")), v);
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut file_hit = false;
        for o in model.objects.iter().filter(|o| o.kind == "CLayerCompileCache") {
            for uid in o.links("Attribs") {
                let Some(a) = model.object(uid) else { continue };
                let Some(name) = a.field("AttrName").map(|f| f.string.as_str().to_owned()) else { continue };
                let Some(cache) = a.field("AttrDefaultValueF4").or_else(|| a.field("AttrDefaultValueI4")).filter(|f| f.bytes.len() >= 16) else { continue };
                let Some(d) = decl.get(&name) else { continue };
                let c = w16(&cache.bytes);
                // Compare only the declared components (a missing declaration component reads 0).
                if c != *d && seen.insert(name.clone()) {
                    let f = |v: &[u32; 4]| v.iter().map(|x| format!("{:.3}", f32::from_bits(*x))).collect::<Vec<_>>().join(",");
                    println!("{path}\t{name}\tcache [{}]\tdecl [{}]", f(&c), f(d));
                    hits += 1;
                    file_hit = true;
                }
            }
        }
        if file_hit {
            hit_files += 1;
        }
    }
    eprintln!("decl_census: {files} files, {hit_files} with differing defaults, {hits} attributes");
}
