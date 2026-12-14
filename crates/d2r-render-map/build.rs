//! Pair cache key: the translator source identity for
//! `lift::converter_identity` on builds without the consumed-build qualification.
//!
//! Before, such builds were identified by the SHA-256 of the running executable, so every
//! build and every zip translated all particle pairs (and the terrain CS lift, and the actor
//! preparations) again. The translation is the d2r-shader-iridia crate and its dependencies:
//! the patched crates come from our forks pinned by git rev (the manifest's patched-crates block,
//! part of the identity, and the workspace Cargo.lock name the commit), the other pinned packages
//! are in the workspace Cargo.lock. This script hashes d2r-shader-iridia's sources (src/**,
//! build.rs, Cargo.toml, Cargo.lock), the workspace Cargo.lock, the compiler version and the
//! target, and writes `OUT_DIR/translator_identity.rs` (one `&str`, 64 hex digits).
//! A translator crate that a local Cargo config points at a fork checkout (`[patch.*]` path
//! entry in a `.cargo/config.toml` above this crate, for editing a fork) has no commit to name:
//! its sources (src/**, build.rs, Cargo.toml) are hashed instead.
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// The crates the translation runs through (the `d2r` branches of our forks).
const TRANSLATOR_CRATES: [&str; 5] = ["iridia", "iridia-dxbc", "iridia-ir", "naga", "primase-naga"];

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else {
            out.push(p);
        }
    }
}

/// `[patch.*]` path entries (package name -> folder) of the Cargo config files in `dir` and its
/// parents, as Cargo reads them: a path is relative to the folder that holds `.cargo`. Commented
/// lines are ignored. Each config file found is watched.
fn config_patch_paths(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for base in dir.ancestors() {
        for name in [".cargo/config.toml", ".cargo/config"] {
            let file = base.join(name);
            let Ok(text) = std::fs::read_to_string(&file) else { continue };
            println!("cargo:rerun-if-changed={}", file.display());
            let mut in_patch = false;
            for line in text.lines() {
                let t = line.trim();
                if t.starts_with('[') {
                    in_patch = t.starts_with("[patch.");
                    continue;
                }
                if !in_patch || t.starts_with('#') {
                    continue;
                }
                let Some((key, spec)) = t.split_once('=') else { continue };
                let Some(path) = inline_path(spec) else { continue };
                let key = key.trim().trim_matches('"').to_string();
                if !out.iter().any(|(k, _): &(String, PathBuf)| *k == key) {
                    out.push((key, base.join(path)));
                }
            }
        }
    }
    out
}

/// The `path = "..."` value of an inline table such as `{ path = "forks/wgpu/naga" }`.
fn inline_path(spec: &str) -> Option<String> {
    let body = spec.trim().strip_prefix('{')?.strip_suffix('}')?;
    body.split(',').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k.trim() == "path").then(|| v.trim().trim_matches('"').to_string())
    })
}

fn main() {
    let here = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let iridia = here.join("../d2r-shader-iridia");
    let lock = here.join("../../Cargo.lock");
    let mut list = Vec::new();
    files(&iridia.join("src"), &mut list);
    for f in ["build.rs", "Cargo.toml", "Cargo.lock"] {
        list.push(iridia.join(f));
    }
    list.push(lock.clone());
    // Translator crates that a local Cargo config points at a fork checkout: no git rev names
    // their content, so their sources are hashed (under `fork/<crate>/`, independent of where the
    // checkout lives). Git-pinned crates are identified by the Cargo.lock above.
    let mut patched = Vec::new();
    let mut fork_files = Vec::new();
    for (name, dir) in config_patch_paths(&here) {
        if !TRANSLATOR_CRATES.contains(&name.as_str()) {
            continue;
        }
        let mut own = Vec::new();
        files(&dir.join("src"), &mut own);
        for f in ["build.rs", "Cargo.toml"] {
            own.push(dir.join(f));
        }
        for p in own {
            let rel = p.strip_prefix(&dir).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            fork_files.push((format!("fork/{name}/{rel}"), p));
        }
        patched.push(dir);
    }
    let mut named: Vec<(String, PathBuf)> = list
        .into_iter()
        .map(|p| {
            let rel = p.strip_prefix(&here).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            (rel, p)
        })
        .chain(fork_files)
        .collect();
    named.sort();
    let mut h = Sha256::new();
    h.update(b"d2rvs-translator-identity1243/v1\n");
    for (rel, p) in &named {
        // Line endings normalised: a CRLF checkout and an LF checkout are the same source.
        let b: Vec<u8> = std::fs::read(p).unwrap_or_default().into_iter().filter(|&c| c != b'\r').collect();
        h.update(rel.as_bytes());
        h.update(b"\0");
        h.update((b.len() as u64).to_le_bytes());
        h.update(&b);
    }
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let version = std::process::Command::new(&rustc).arg("-vV").output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    h.update(version.as_bytes());
    h.update(std::env::var("TARGET").unwrap_or_default().as_bytes());
    let digest: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("translator_identity.rs");
    std::fs::write(&out, format!("{digest:?}\n")).unwrap();
    println!("cargo:rerun-if-changed=../d2r-shader-iridia/src");
    println!("cargo:rerun-if-changed=../d2r-shader-iridia/build.rs");
    println!("cargo:rerun-if-changed=../d2r-shader-iridia/Cargo.toml");
    println!("cargo:rerun-if-changed=../d2r-shader-iridia/Cargo.lock");
    println!("cargo:rerun-if-changed=../../Cargo.lock");
    println!("cargo:rerun-if-changed=../../Cargo.toml");
    for p in &patched {
        let p = p.display();
        println!("cargo:rerun-if-changed={p}/src");
        // Only an existing file: cargo treats a missing rerun-if-changed path as changed on every
        // build, which reran this script and rebuilt d2r-render and the viewer bin on every build
        // (iridia, iridia-dxbc and iridia-ir have no build.rs; buildtime). A build.rs added
        // later changes the crate's Cargo.toml, which is watched.
        if Path::new(&format!("{p}/build.rs")).exists() {
            println!("cargo:rerun-if-changed={p}/build.rs");
        }
        println!("cargo:rerun-if-changed={p}/Cargo.toml");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
