use crate::lift::*;
use std::path::{Path, PathBuf};

fn repo() -> PathBuf {
    std::env::var("D2R_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."))
}
fn source_line() {
    if let Some(g) = d2r_assets::gamefiles::init_from_env().unwrap() {
        eprintln!("source: installed game (mirror {})", g.mirror().display());
    }
}
/// One scene program set (PPR reflections: two compute lifts, two graphics pairs): serialized and
/// deserialized artifacts equal a fresh lift from a second preparation.
#[test]
#[cfg(feature = "map-reflections")]
#[ignore = "lifts the six PPR programs twice (~3 s); CPU only"]
fn scene_program_roundtrip_equals_fresh_lift() {
    use crate::map_reflections::ReflectionPrograms;
    let r = repo();
    source_line();
    let ext = [1920u32, 1080];
    let a = ReflectionPrograms::prepare_at(&r, ext).unwrap();
    let b = ReflectionPrograms::prepare_at(&r, ext).unwrap();
    for (name, p, fresh) in [("init", &a.init, &b.init), ("projection", &a.projection, &b.projection)] {
        let bytes = serde_json::to_vec(p).unwrap();
        let back = accept(&bytes, &p.identity().source, p.caller_contract(), p.target_capabilities()).unwrap();
        assert_eq!(&back, fresh, "{name}: deserialized PreparedShader equals a fresh lift");
        eprintln!("{name}: {} bytes, equal", bytes.len());
    }
    for (name, p, fresh) in [("linearize", &a.linearize, &b.linearize), ("resolve", &a.resolve, &b.resolve)] {
        let bytes = serde_json::to_vec(p).unwrap();
        let back: d2r_shader_iridia::PreparedGraphics = serde_json::from_slice(&bytes).unwrap();
        back.validate_artifact().unwrap();
        assert_eq!(&back, fresh, "{name}: deserialized PreparedGraphics equals a fresh lift");
        eprintln!("{name}: {} bytes, equal", bytes.len());
    }
}
