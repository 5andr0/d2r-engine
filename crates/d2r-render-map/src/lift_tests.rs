//! prep lift entries: a stored lift (serialized, written by the prepared cache, read back and
//! deserialized) equals a fresh lift of the same program, and the load checks refuse a lift whose
//! contract, target, source or bytes differ. Source: installed game via GameFiles when
//! `D2R_GAME_FILES` is set, else the repo's `.local/extracted`.

use super::*;
use crate::terrain_cache_compute as t;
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
fn secs(t: std::time::Instant) -> f64 {
    t.elapsed().as_secs_f64()
}

#[test]
fn converter_identity_parts() {
    let id = converter_identity();
    assert!(
        patched_crates_block().contains("iridia = { git = \"https://github.com/5andr0/iridia\", rev = \""),
        "patched block found in the workspace manifest"
    );
    assert!(
        id.contains(d2r_shader_iridia::ADAPTER_REVISION) && id.contains("build=") && id.contains("patched="),
        "{id}"
    );
    assert_eq!(id, converter_identity(), "stable within a process");
    // start: an unqualified build is keyed by its translator sources, not by its executable.
    assert!(TRANSLATOR_SOURCES.len() == 64 && TRANSLATOR_SOURCES.bytes().all(|c| c.is_ascii_hexdigit()));
    if d2r_shader_iridia::consumed_build_identity_sha256().is_none() && std::env::var(EXE_ENV).map_or(true, |v| v != "1") {
        assert!(id.contains(&format!("build=sources:{TRANSLATOR_SOURCES};")) && !id.contains("exe:"), "{id}");
    }
    eprintln!("{id}");
}

/// Terrain-cache CS: the entry converted through the prepared cache (first start), read back and
/// accepted, equals a fresh lift; the second ensure is a hit; mutated artifacts are refused.
#[test]
#[ignore = "lifts cs_terrain_composite_c twice (~15 s); CPU only"]
fn terrain_cs_entry_equals_fresh_lift() {
    use d2r_assets::prepared::{Cache, Mode};
    let r = repo();
    source_line();
    let dir = std::env::temp_dir().join(format!("prep-lift-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cache = Cache::open(&dir, Mode::On).unwrap();
    let src = d2r_assets::prepared::source_or(vec![r.join(".local/extracted")]);
    let s = std::time::Instant::now();
    let first = cache.ensure(&TerrainCsLift, src.as_ref()).unwrap();
    eprintln!("first start: converted={} in {:.2} s", first.converted, secs(s));
    assert!(first.converted);
    let s = std::time::Instant::now();
    let second = cache.ensure(&TerrainCsLift, src.as_ref()).unwrap();
    eprintln!("second start: converted={} in {:.3} s", second.converted, secs(s));
    assert!(!second.converted);

    let bytes = second.read(ARTIFACT).unwrap();
    let target = serde_json::to_value(t::target(&t::cache_limits())).unwrap();
    let s = std::time::Instant::now();
    let stored = accept(&bytes, &t::source_identity(), &t::stored_contract(), &target).unwrap();
    eprintln!("load + checks: {:.0} ms ({} bytes)", secs(s) * 1e3, bytes.len());
    let s = std::time::Instant::now();
    let fresh = t::prepare(&r, &t::cache_limits()).unwrap();
    eprintln!("fresh lift: {:.2} s", secs(s));
    assert_eq!(stored, fresh, "deserialized PreparedShader equals a fresh lift");
    assert_eq!(t::payload_sha256(&stored).unwrap(), t::payload_sha256(&fresh).unwrap());

    // Refusals: another target, another contract, another source, damaged bytes.
    let mut other = t::cache_limits();
    other.max_compute_workgroup_storage_size /= 2;
    let other_target = serde_json::to_value(t::target(&other)).unwrap();
    assert_eq!(
        accept(&bytes, &t::source_identity(), &t::stored_contract(), &other_target).unwrap_err(),
        "target differs"
    );
    let mut c = t::stored_contract();
    c["profile"] = "another-profile".into();
    assert_eq!(accept(&bytes, &t::source_identity(), &c, &target).unwrap_err(), "caller contract differs");
    let mut id = t::source_identity();
    id.dxbc_sha256 = "0".repeat(64);
    assert_eq!(accept(&bytes, &id, &t::stored_contract(), &target).unwrap_err(), "source identity differs");
    let mut v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    v["manifest"]["entry_point"] = "other".into();
    let e = accept(&serde_json::to_vec(&v).unwrap(), &t::source_identity(), &t::stored_contract(), &target).unwrap_err();
    assert!(e.starts_with("validate: "), "{e}");
    assert!(
        accept(b"{", &t::source_identity(), &t::stored_contract(), &target)
            .unwrap_err()
            .starts_with("parse: ")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

