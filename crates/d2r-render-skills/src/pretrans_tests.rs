//! pretrans proof 3 (CPU): the viewer's start preparations (`prepared::preparers`, which
//! include the grass/resolve WGSL translations and the terrain-cache CS lift) written into a fresh
//! cache, with a manifest of every output file (kind, name, size, SHA-256).
//!
//! Run it in the translator-client build (the viewer's features, `dxbc-shader-translator` built next
//! to the test binary or named by `D2R_TRANSLATOR`) and compare the manifest with an accepted
//! one; the in-process comparison build was removed with the GPL crates' in-process features. Needs
//! `D2R_GAME_FILES` (installed game) and `D2R_PRETRANS_MANIFEST` (output file).

#[test]
#[ignore = "tool: writes the start preparation manifest to D2R_PRETRANS_MANIFEST for comparison with an accepted one"]
fn start_preparations_manifest() {
    let out = std::path::PathBuf::from(std::env::var_os("D2R_PRETRANS_MANIFEST").expect("D2R_PRETRANS_MANIFEST: the manifest output file"));
    use d2r_assets::prepared;
    d2r_assets::gamefiles::require();
    let dir = std::env::temp_dir().join(format!("pretrans-manifest-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cache = prepared::Cache::open(&dir, prepared::Mode::On).unwrap();
    let source = prepared::InstalledGame;
    let list = crate::prepared::preparers();
    let refs: Vec<&dyn prepared::Preparer> = list.iter().map(|p| p.as_ref()).collect();
    let (entries, failed) = cache.ensure_each(&refs, &source);
    let mut lines = Vec::new();
    for e in &entries {
        for (name, (size, sha)) in &e.files {
            lines.push(format!("{}\t{name}\t{size}\t{sha}", e.kind));
        }
    }
    for f in &failed {
        lines.push(format!("FAILED\t{f}"));
    }
    lines.sort();
    std::fs::write(&out, lines.join("\n") + "\n").unwrap();
    println!("PRETRANS_MANIFEST entries {} files {} failed {} -> {}", entries.len(), lines.len() - failed.len(), failed.len(), out.display());
    let _ = std::fs::remove_dir_all(&dir);
    assert!(failed.is_empty(), "failed entries: {failed:?}");
}
