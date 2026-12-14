//! P7 CPU tests (same environment as `grass_translate_tests.rs`; the ignored comparison reads the resolve09
//! receipt named by `D2R_RESOLVE_RECEIPT`, outside git).
use super::*;
use std::path::PathBuf;

fn installed() -> ResolveDxbc {
    let g = d2r_assets::gamefiles::require();
    let r = |p: &str| g.read(p).unwrap_or_else(|e| panic!("{p}: {}", e.0));
    dxbc_from_containers(&r(VS_BIN), &r(PS_BIN)).unwrap()
}

fn env_path(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")))
}

#[test]
fn binding_scanners() {
    let w = "@group(1) @binding(64) \nvar s0_: sampler;\n@group(0) @binding(3) \nvar<uniform> c: u32;\n@vertex \nfn main(@location(3) a: vec2<f32>, @location(0) b: vec3<f32>) -> V {";
    assert_eq!(declared_bindings(w), vec![(0, 3), (1, 64)]);
    assert_eq!(vertex_locations(w), vec![0, 3]);
}

#[test]
#[ignore = "reads retained DXBC copies outside git (D2R_SHADER_TRANSLATE_REPO)"]
fn retained_copies_equal_installed_dxbc() {
    let d = installed();
    let repo = env_path("D2R_SHADER_TRANSLATE_REPO");
    for (name, rel, i) in [
        ("vs", "artifacts/blizzard-worker/weighted-mrt01/shaders/vs_transparent_resolve-0.dxbc", &d.vs),
        ("ps", "artifacts/blizzard-worker/weighted-mrt01/shaders/ps_transparent_resolve-0.dxbc", &d.ps),
    ] {
        let r = std::fs::read(repo.join(rel)).unwrap();
        println!("RESOLVE_RETAINED_VS_INSTALLED {name}: retained {} ({} B) installed {} ({} B) equal={}", compiler::sha256(&r), r.len(), compiler::sha256(i), i.len(), &r == i);
        assert_eq!(&r, i, "{name}");
    }
    assert!(version_notes(&d).is_empty());
}

/// The installed translation is deterministic.
#[test]
fn installed_translation_is_deterministic() {
    let d = installed();
    let t0 = std::time::Instant::now();
    let w = translate(&d).unwrap();
    println!("RESOLVE_TRANSLATE_MS {:.0}", t0.elapsed().as_secs_f64() * 1e3);
    assert_eq!(translate(&d).unwrap().files[1].1, w.files[1].1, "deterministic");
    if let Some(out) = std::env::var_os("D2R_GRASS_TRANSLATE_OUT").map(PathBuf::from) {
        std::fs::create_dir_all(&out).unwrap();
        for (name, text) in &w.files {
            std::fs::write(out.join(name), text).unwrap();
        }
    }
}

/// The translation keeps the resolve09 consumer layout: same bindings, same vertex inputs.
#[test]
#[ignore = "reads the resolve09 receipt outside git (D2R_RESOLVE_RECEIPT)"]
fn installed_translation_keeps_frozen_resolve_layout() {
    let w = translate(&installed()).unwrap();
    let receipt = env_path("D2R_RESOLVE_RECEIPT");
    let bytes = std::fs::read(receipt).unwrap();
    let v: serde_json::Value = serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes)).unwrap();
    let old = [v["pair"]["vertex_wgsl"].as_str().unwrap(), v["pair"]["fragment_wgsl"].as_str().unwrap()];
    for ((name, text), old) in w.files.iter().zip(old) {
        println!("RESOLVE {name}: translated {} ({} B) bindings {:?} | resolve09 {} ({} B) bindings {:?} | identical={}", compiler::sha256(text.as_bytes()), text.len(), declared_bindings(text), compiler::sha256(old.as_bytes()), old.len(), declared_bindings(old), text == old);
        assert_eq!(declared_bindings(text), declared_bindings(old), "{name}: binding layout");
    }
    println!("RESOLVE vertex locations translated {:?} resolve09 {:?}", vertex_locations(&w.files[0].1), vertex_locations(old[0]));
    assert_eq!(vertex_locations(&w.files[0].1), vertex_locations(old[0]), "vertex inputs");
}
