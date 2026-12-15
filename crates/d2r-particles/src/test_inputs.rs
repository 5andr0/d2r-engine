//! Test inputs from the installed game. Only explicitly ignored tests read external captures.
use crate::pvm::EffectProgram;
use d2r_assets::source::AssetBytes;
use std::sync::Arc;

// Read the installed programs independently of the storage backend. Keep the four variants in
// the same order as the missile bundles because cohort tests assign seeds by index.
fn skull(kind: &str) -> AssetBytes {
    let path = format!("data/hd/vfx/particles/missiles/skull_{kind}/vfx_skull_{kind}.particles");
    let bytes = d2r_assets::gamefiles::require()
        .read_io(&path)
        .unwrap_or_else(|e| panic!("{path}: {e}"));
    let asset = AssetBytes::new(path, bytes);
    assert!(!asset.bytes().is_empty(), "{}", asset.original_path());
    asset
}

pub(crate) fn unholy_skull() -> AssetBytes {
    skull("unholy")
}

pub(crate) fn skull_assets() -> [AssetBytes; 4] {
    ["ice", "fire", "poison", "unholy"].map(skull)
}

// Bind fresh programs so tests can check the lifetime of the last owner.
pub(crate) fn skull_programs() -> Vec<(String, Arc<EffectProgram>)> {
    skull_assets()
        .into_iter()
        .map(|asset| {
            let path = asset.original_path();
            println!(
                "SKULL {path} bytes={} sha={}",
                asset.bytes().len(),
                asset.sha256_hex()
            );
            let program =
                EffectProgram::bind(asset.bytes()).unwrap_or_else(|e| panic!("{path}: {}", e.0));
            (path.to_owned(), Arc::new(program))
        })
        .collect()
}

pub(crate) fn capture(variable: &str) -> AssetBytes {
    let path = std::env::var_os(variable)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| panic!("set {variable} to the required JSON capture file"));
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("cannot read {variable}: {e}"));
    AssetBytes::new(variable, bytes)
}
