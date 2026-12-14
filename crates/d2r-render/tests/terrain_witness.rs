//! The Terrain53 pixel programs (main terrain PS and the 895
//! shadow-receiver variant) prepared from the installed game's shader files
//! alone are identical to the ones prepared through the Scene40 witness chain.
//!
//! Sources: GameFiles (`D2R_GAME_FILES`, the installed D2R CASC storage), required.
//! Witness: `<root>/artifacts/rust-migration192/iridia50/terrain53/AUTHENTIC-SCENE40.json`
//! with `<root>` = `D2R_TERRAIN_WITNESS_ROOT`, outside git: the comparison with it is an ignored test; the
//! source-only path needs no witness.
#![cfg(feature = "map-shadow")]
// pretrans (featgate1177): as in lib.rs, the Terrain53 API resolves to the GPL-free client
// (cross-process calls into dxbc-shader-translator).
extern crate d2r_shader_client as d2r_iridia_terrain;
use d2r_iridia_terrain::terrain_iridia as terrain_backend;
use std::path::PathBuf;
use std::sync::Mutex;

fn root() -> PathBuf {
    std::env::var_os("D2R_TERRAIN_WITNESS_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."))
}

/// Without `source_scope` (the witness receipt, receipt-only field).
fn rendering_fields(p: &terrain_backend::terrain_scene::PreparedPixel) -> serde_json::Value {
    let mut v = serde_json::to_value(p).unwrap();
    v.as_object_mut().unwrap().remove("source_scope");
    v
}

fn installed_sources() -> (terrain_backend::Sources, Vec<String>) {
    let game = d2r_assets::gamefiles::require();
    let reads = Mutex::new(Vec::<String>::new());
    let sources = terrain_backend::Sources::load(|p| {
        reads.lock().unwrap().push(p.to_string());
        Ok(game.read_io(p)?)
    })
    .expect("original Terrain sources from the installed game files");
    (sources, reads.into_inner().unwrap())
}

#[test]
fn terrain_pixel_from_installed_sources() {
    let game = d2r_assets::gamefiles::require();
    let (sources, reads) = installed_sources();
    // Version tolerance (another D2R patch): a resource that differs from the pinned one is
    // refused without D2R_VERSION_TOLERANT and searched for the pinned program with it.
    {
        use d2r_shader::terrain::{OriginalTerrainStage, original_code, profile};
        let p = profile(OriginalTerrainStage::Fragment);
        let resource = game.read_io(&p.path).unwrap();
        let pinned = original_code(&p, &resource).unwrap().to_vec();
        let mut moved = vec![0u8; 64];
        moved.extend_from_slice(&resource);
        assert!(original_code(&p, &moved).is_err() || d2r_shader::compiler::version_tolerant());
        // SAFETY: the other test of this binary is ignored (run it alone); no other thread reads the environment here.
        unsafe { std::env::set_var("D2R_VERSION_TOLERANT", "1") };
        assert_eq!(original_code(&p, &moved).unwrap(), pinned.as_slice(), "pinned program found at its moved offset");
        unsafe { std::env::remove_var("D2R_VERSION_TOLERANT") };
    }
    eprintln!("sources: files read = {reads:?}");
    assert_eq!(reads.len(), 4, "exactly the four original Terrain shader resources");
    assert!(reads.iter().all(|p| p.starts_with("data/hd/shaders/")), "installed shader files only");

    // Source-only path: the signature takes no witness, no file is read after Sources::load.
    let t0 = std::time::Instant::now();
    let pixel = terrain_backend::terrain_scene::prepare_pixel_from_sources(&sources).unwrap();
    let shadow = terrain_backend::terrain_scene::terrain_shadow::prepare_shadow_pixel_from_sources(&sources).unwrap();
    eprintln!("source-only preparation (pixel + shadow): {:.0} ms", t0.elapsed().as_secs_f64() * 1e3);
    eprintln!("pixel  key {} wgsl {}", pixel.preparation_key, pixel.wgsl_sha256);
    eprintln!("shadow key {} wgsl {}", shadow.preparation_key, shadow.wgsl_sha256);
    let physical: Vec<u32> = pixel.bindings["resources"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["physical_binding_required"] == true)
        .map(|r| r["binding"].as_u64().unwrap() as u32)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    assert_eq!(physical, d2r_render::map_terrain::PIXEL_BINDINGS);
    assert!(pixel.source_scope["witness"].is_null() && shadow.source_scope["witness"].is_null());
}

#[test]
#[ignore = "reads the Scene40 witness chain outside git (D2R_TERRAIN_WITNESS_ROOT)"]
fn terrain_pixel_from_installed_sources_equals_witness_path() {
    let witness = root().join(d2r_render::map_terrain::TERRAIN_SCENE_WITNESS);
    assert!(witness.is_file(), "Scene40 witness chain absent: {}", witness.display());
    let (sources, _) = installed_sources();
    let pixel = terrain_backend::terrain_scene::prepare_pixel_from_sources(&sources).unwrap();
    let shadow = terrain_backend::terrain_scene::terrain_shadow::prepare_shadow_pixel_from_sources(&sources).unwrap();
    let w = terrain_backend::terrain_scene::load_manifest(&sources, &witness).unwrap();
    let wp = terrain_backend::terrain_scene::prepare_pixel(&sources, &w).unwrap();
    let ws = terrain_backend::terrain_scene::terrain_shadow::prepare_shadow_pixel(&sources, &w).unwrap();
    assert_eq!(pixel.wgsl, wp.wgsl, "pixel WGSL text");
    assert_eq!(pixel.preparation_key, wp.preparation_key, "pixel_preparation_key");
    assert_eq!(shadow.wgsl, ws.wgsl, "shadow WGSL text");
    assert_eq!(shadow.preparation_key, ws.preparation_key, "shadow preparation key");
    assert_eq!(rendering_fields(&pixel), rendering_fields(&wp), "every pixel field but the witness receipt");
    assert_eq!(rendering_fields(&shadow), rendering_fields(&ws), "every shadow field but the witness receipt");
    assert_ne!(pixel.source_scope, wp.source_scope, "only the receipt names the witness");
    terrain_backend::terrain_scene::validate_pixel(&sources, &w, &wp).unwrap();
    eprintln!("witness comparison: WGSL, keys, bindings, projection and linking identical (pixel and shadow)");
}
