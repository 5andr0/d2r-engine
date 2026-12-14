//! paladin CPU probe: print every stored field of the `CParticleNodeSamplerData_Turbulence` objects of one
//! `.particles` file (raw bytes and float/u32 views). Read-only.
use d2r_particles::pvm::asset::Model;
fn main() {
    let path = std::env::args().nth(1).expect("file.particles");
    let bytes = std::fs::read(&path).unwrap();
    let model = Model::read(&bytes).unwrap();
    for o in &model.objects {
        if o.kind != "CParticleNodeSamplerData_Turbulence" {
            continue;
        }
        println!("object uid {} kind {}", o.uid, o.kind);
        for f in &o.fields {
            let w: Vec<String> = f.bytes.chunks_exact(4).take(4).map(|c| {
                let u = u32::from_le_bytes(c.try_into().unwrap());
                format!("{u:#010x}/{}", f32::from_bits(u))
            }).collect();
            println!("  {} {} len {} {:?} {}", f.name, f.kind, f.bytes.len(), w, f.string);
        }
    }
}
