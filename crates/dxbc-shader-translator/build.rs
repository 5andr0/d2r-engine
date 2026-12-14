//! Writes `OUT_DIR/translation_build.rs` with the build part of the cache id
//! (`TRANSLATION_BUILD`, 64 hex digits) and its input lines (`TRANSLATION_BUILD_LINES`).
//! See `src/transid.rs`.
#[path = "src/transid.rs"]
mod transid;

use std::path::PathBuf;

fn main() {
    let own = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let root = transid::normalize(&own.join("../.."));
    assert!(
        std::fs::read_to_string(root.join("Cargo.toml")).is_ok_and(|m| m.lines().any(|l| l.trim() == "[workspace]")),
        "transid: {} is not the workspace root",
        root.display()
    );
    let tc = transid::toolchain_from_build_env();
    let inputs = transid::build_inputs(&root, &own, &tc).unwrap_or_else(|e| panic!("transid: {e}"));
    for w in &inputs.watched {
        println!("cargo:rerun-if-changed={}", w.display());
    }
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("translation_build.rs");
    let text = format!(
        "pub const TRANSLATION_BUILD: &str = {:?};\npub const TRANSLATION_BUILD_LINES: &[&str] = &{:?};\n",
        inputs.digest,
        inputs.lines
    );
    std::fs::write(out, text).expect("transid: write OUT_DIR file");
}
