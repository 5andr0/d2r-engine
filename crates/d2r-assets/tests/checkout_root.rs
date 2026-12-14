//! Since the workspace split (117f3e4c6) every engine crate is d2r-engine/crates/<name>, three
//! levels below the checkout root that holds `.local/extracted`, `artifacts` and `S`. A
//! `CARGO_MANIFEST_DIR` fallback two levels up names the d2r-engine workspace folder instead, where
//! installed-data tests silently find nothing. Build scripts and the translator's build
//! id read the workspace itself and keep two levels.

use std::path::{Path, PathBuf};

const WORKSPACE_ROOT_READERS: [&str; 2] = ["build.rs", "transid_tests.rs"];

/// `"../..` or `"/../..` followed by the closing quote or one more component that is not `..`.
fn two_levels(line: &str) -> bool {
    let up = ["..", ".."].join("/");
    [format!("\"{up}"), format!("\"/{up}")].iter().any(|needle| {
        line.match_indices(needle.as_str()).any(|(at, m)| {
            let rest = &line[at + m.len()..];
            rest.starts_with('"') || (rest.starts_with('/') && !rest[1..].starts_with(".."))
        })
    })
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n != "target") {
                rust_files(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn manifest_relative_fallbacks_reach_the_checkout_root() {
    let crates = manifest_dir().join("..");
    let mut files = Vec::new();
    rust_files(&crates, &mut files);
    let mut stale = Vec::new();
    for file in &files {
        if file.file_name().is_some_and(|n| WORKSPACE_ROOT_READERS.iter().any(|r| n == *r)) {
            continue;
        }
        let text = std::fs::read_to_string(file).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let window = lines[i.saturating_sub(2)..=i].join("\n");
            if window.contains("CARGO_MANIFEST_DIR")
                && !["include_str", "include_bytes", "#[path"].iter().any(|k| window.contains(k))
                && two_levels(line)
            {
                stale.push(format!("{}:{}", file.display(), i + 1));
            }
        }
    }
    assert!(files.len() > 500, "only {} sources found under {}", files.len(), crates.display());
    assert!(stale.is_empty(), "CARGO_MANIFEST_DIR two levels up names the d2r-engine workspace, not the checkout root:\n{}", stale.join("\n"));
}

/// The crate folder: the runtime value (cargo and the host runner set it), else the compiled-in one.
fn manifest_dir() -> PathBuf {
    std::env::var_os("CARGO_MANIFEST_DIR").map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")), PathBuf::from)
}

#[test]
fn checkout_root_is_three_levels_up() {
    let root = manifest_dir().join("../../..");
    assert!(root.join("d2r-engine/Cargo.toml").is_file(), "{} is not the checkout root", root.display());
}

#[test]
fn two_level_detector() {
    let up = ["..", ".."].join("/");
    assert!(two_levels(&format!(".join(\"{up}\")")));
    assert!(two_levels(&format!("concat!(x, \"/{up}/.git\")")));
    assert!(two_levels(&format!(".join(\"{up}/artifacts/a.bin\")")));
    assert!(!two_levels(&format!(".join(\"{up}/..\")")));
    assert!(!two_levels(&format!(".join(\"{up}/../.local\")")));
}
