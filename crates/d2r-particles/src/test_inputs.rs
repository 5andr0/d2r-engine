//! Test inputs from the installed game. Only explicitly ignored tests read external captures.
use crate::pvm::EffectProgram;
use d2r_assets::source::AssetBytes;
use std::sync::Arc;

// Pin the installed programs independently of the storage backend. Keep the four variants in
// the same order as the missile bundles because cohort tests assign seeds by index.
const UNHOLY: (&str, &str) = (
    "unholy",
    "f4ef119d5a7b58642b2a9332e7834218d2899dcec74b418ca82cb3401031d35a",
);

fn skull((kind, sha256): (&str, &str)) -> AssetBytes {
    let path = format!("data/hd/vfx/particles/missiles/skull_{kind}/vfx_skull_{kind}.particles");
    let bytes = d2r_assets::gamefiles::require()
        .read_io(&path)
        .unwrap_or_else(|e| panic!("{path}: {e}"));
    let asset = AssetBytes::new(path, bytes);
    assert_eq!(asset.sha256_hex(), sha256, "{}", asset.original_path());
    asset
}

pub(crate) fn unholy_skull() -> AssetBytes {
    skull(UNHOLY)
}

pub(crate) fn skull_assets() -> [AssetBytes; 4] {
    [
        (
            "ice",
            "79b70d045128a4561bfd176562d761207ef7fc44a3292f5e0ca3ade9c461e04f",
        ),
        (
            "fire",
            "9c6e55e80dd916b0f2a01863b8d7e242fd08f5c07f2effab1a8046aec29dd1e6",
        ),
        (
            "poison",
            "8252ea06a7f6aa6556e36a56ed82b1be602dabdc3e19c20deb2b40833f7146b1",
        ),
        UNHOLY,
    ]
    .map(skull)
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
