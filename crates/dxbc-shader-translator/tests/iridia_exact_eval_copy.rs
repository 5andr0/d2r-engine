//! The shared exact-eval algorithm is compiled twice: inside iridia against primase-naga
//! (`iridia/src/precision/exact_eval.rs` of the iridia fork's `d2r` branch) and inside
//! d2r-shader-iridia against naga (`src/iridia_exact_eval.rs`, included by `#[path]` from
//! `exact_move_carrier.rs`, `sample_import.rs` and `unary_carrier.rs`). The copy must equal the
//! file of the iridia package Cargo builds (git pin or a local fork checkout). The comparison is of the code: CR,
//! trailing blanks and whole-line comments are ignored, so a comment edit on one side needs no fork revision.
use std::path::PathBuf;
use std::process::Command;

#[test]
fn iridia_exact_eval_copy_matches_the_built_iridia() {
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--offline", "--manifest-path"])
        .arg(here.join("../../Cargo.toml"))
        .output()
        .expect("run cargo metadata");
    assert!(out.status.success(), "cargo metadata: {}", String::from_utf8_lossy(&out.stderr));
    let meta: serde_json::Value = serde_json::from_slice(&out.stdout).expect("cargo metadata JSON");
    let manifest = meta["packages"]
        .as_array()
        .and_then(|ps| ps.iter().find(|p| p["name"] == "iridia"))
        .and_then(|p| p["manifest_path"].as_str())
        .expect("iridia in the workspace graph");
    let built_path = PathBuf::from(manifest).parent().unwrap().join("src/precision/exact_eval.rs");
    let built = std::fs::read(&built_path).unwrap_or_else(|e| panic!("{}: {e}", built_path.display()));
    let copy = std::fs::read(here.join("../d2r-shader-iridia/src/iridia_exact_eval.rs")).expect("the copy");
    let code = |b: Vec<u8>| -> Vec<String> {
        String::from_utf8_lossy(&b)
            .lines()
            .map(|l| l.trim_end().to_owned())
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect()
    };
    assert!(
        code(built) == code(copy),
        "crates/d2r-shader-iridia/src/iridia_exact_eval.rs differs from {}; copy that file",
        built_path.display()
    );
}
