//! paladin CPU census: every `CParticleNodeSamplerData_Turbulence` object under a directory of
//! `.particles` files, grouped by the vector-field branch it selects (native-parity branch or not).
//! Read-only; prints one line per file and a branch summary.
use d2r_particles::pvm::{asset::Model, turbulence::Turbulence};
use std::collections::BTreeMap;
fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "particles") {
            out.push(p);
        }
    }
}
fn main() {
    let root = std::path::PathBuf::from(std::env::args().nth(1).expect("dir"));
    let mut files = Vec::new();
    walk(&root, &mut files);
    files.sort();
    let mut branches: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for f in &files {
        let Ok(bytes) = std::fs::read(f) else { continue };
        let Ok(model) = Model::read(&bytes) else { continue };
        let mut keys = Vec::new();
        for o in model.objects.iter().filter(|o| o.kind == "CParticleNodeSamplerData_Turbulence") {
            let t = Turbulence::bind(o);
            let key = format!(
                "native={} ext={} interp={} flow={} div={} fff={} oct={} ts={} trv={}",
                t.native_branch(), t.external, t.interpolator, t.flow, t.divergence, t.fast_fake_flow, t.octaves, t.time_scale, t.time_random_variation
            );
            keys.push(key);
        }
        if keys.is_empty() {
            continue;
        }
        keys.sort();
        keys.dedup();
        for k in &keys {
            let e = branches.entry(k.clone()).or_default();
            e.0 += 1;
        }
        let rel = f.strip_prefix(&root).unwrap_or(f).display().to_string().replace(std::path::MAIN_SEPARATOR, "/");
        println!("file {rel} | {}", keys.join(" ; "));
    }
    for (k, (n, _)) in &branches {
        println!("branch {k}: {n} files");
    }
}
