//! paladin CPU probe: every object of one `.particles` file with its string fields (texture paths,
//! names) and uid links, to map renderers to their textures. Read-only.
use d2r_particles::pvm::asset::Model;
fn main() {
    let path = std::env::args().nth(1).expect("file.particles");
    let model = Model::read(&std::fs::read(&path).unwrap()).unwrap();
    for o in &model.objects {
        let s: Vec<String> = o.fields.iter().filter(|f| !f.string.is_empty()).map(|f| format!("{}={}", f.name, f.string)).collect();
        println!("obj uid {} {} | {}", o.uid, o.kind, s.join(" | "));
    }
}
