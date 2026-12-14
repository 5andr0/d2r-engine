//! mem-footprint 1212: CPU tests of the shared particle programs (`direct::share`).
use super::share;
use super::texmeta;
use super::DirectSession;
use std::sync::Arc;

#[test]
fn switch_values() {
    assert!(share::from_env(None));
    assert!(share::from_env(Some("1")));
    assert!(share::from_env(Some("")));
    assert!(!share::from_env(Some("0")));
    assert!(!share::from_env(Some(" 0 ")));
}

/// Check the active sharing policy and stable binding results on the installed game files.
#[test]
fn bindings_share_one_program() {
    d2r_assets::gamefiles::require();
    let session = DirectSession::new(&std::path::PathBuf::new()).unwrap();
    let src = crate::map_particles::castapi::fireball47::PROGRAM;
    let a = share::program(&session, src, false).unwrap();
    let b = share::program(&session, &src.to_ascii_uppercase(), false).unwrap();
    assert_eq!(Arc::ptr_eq(&a, &b), share::on(), "same source and override");
    let layers = a.layers.len();
    let routes = a.routes.len();
    let unresolved = a.unresolved_functions.clone();
    drop((a, b));
    let c = share::program(&session, src, false).unwrap();
    assert_eq!((c.layers.len(), c.routes.len(), &c.unresolved_functions), (layers, routes, &unresolved), "a rebind gives the same program");
    assert!(share::census().contains(if share::on() { "share on:" } else { "share off " }));
}

#[test]
fn texmeta_switch_values() {
    assert!(texmeta::from_env(None));
    assert!(texmeta::from_env(Some("1")));
    assert!(!texmeta::from_env(Some("0")));
}

/// The pre reading of a texture file, kept here as the reference: native mips and byte 4 of the whole file.
fn reference_meta(bytes: &[u8]) -> (bool, Option<u8>) {
    let native = match d2r_assets::texture::read_texture(bytes) {
        Ok(tex) if tex.mips.len() > 1 => tex.source_view_format().is_ok_and(|f| matches!(f.dxgi_format(), 77 | 78 | 80)),
        _ => false,
    };
    (native, bytes.get(4).copied())
}

/// Check every installed VFX texture against the whole-file reading and verify the active cache policy.
#[test]
fn texture_facts_equal_whole_files() {
    let gf = d2r_assets::gamefiles::require();
    let session = DirectSession::new(&std::path::PathBuf::new()).unwrap();
    let paths: Vec<String> =
        gf.paths().filter(|p| p.starts_with("data/hd/vfx/textures/") && p.ends_with(".texture")).map(|p| p.to_string()).collect();
    assert!(paths.len() > 100, "{} VFX textures", paths.len());
    let mut native = 0;
    for rel in &paths {
        let bytes = gf.read_io(rel).unwrap();
        let (n, b4) = reference_meta(&bytes);
        let m = session.tex_meta(rel).unwrap();
        assert_eq!((m.native_mips, m.byte4), (n, b4), "{rel}");
        assert_eq!(session.supports_native_mips(rel), n, "{rel}");
        native += n as usize;
    }
    assert!(session.tex_meta("data/hd/vfx/textures/no_such_texture.texture").is_err(), "a missing file is an error");
    let _ = share::program(&session, crate::map_particles::castapi::fireball47::PROGRAM, false).unwrap();
    let kept = super::lock(&session.files).keys().filter(|k| k.ends_with(".texture")).count();
    let facts = super::lock(&session.tex_meta).len();
    assert_eq!((kept, facts), if texmeta::on() { (0, paths.len()) } else { (paths.len(), 0) });
    eprintln!("texmeta: {} VFX textures, {native} with native mips, {facts} facts cached", paths.len());
}
