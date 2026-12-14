use d2r_animation::decode::{animation_names, read_animation};
use d2r_assets::gr2::Reader;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&a[1]).unwrap();
    let mut r = Reader::new(&bytes).unwrap();
    let names = animation_names(&mut r).unwrap();
    for n in names.iter().filter(|n| a[2..].iter().any(|p| n.contains(p.as_str()))) {
        let c = read_animation(&mut r, n).unwrap();
        println!("{n} {:.4} s step {:.5}", c.duration, c.time_step);
    }
}
