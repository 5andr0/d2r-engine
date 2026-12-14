//! Machine-local pin manifests for the Standard668 and Background677 source factories.
//!
//! These manifests describe local input files, so they are not part of the source tree. They
//! are read at run time from the directory named by `D2R_IRIDIA_PRIVATE_PINS`, or by default
//! from a directory relative to the source checkout. The source pins only each
//! manifest's exact length and SHA-256; a manifest is parsed only after both match, so a
//! different local file cannot widen a seal.
use crate::{Error, Result, sha256};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::OnceLock;

/// Environment variable naming the directory that holds the local pin manifests.
pub const PRIVATE_PINS_ENV: &str = "D2R_IRIDIA_PRIVATE_PINS";

pub(crate) struct Manifest {
    file: &'static str,
    bytes: u64,
    sha256: &'static str,
    parsed: OnceLock<Value>,
}

pub(crate) static BACKGROUND_PINS: Manifest = Manifest {
    file: "background_pins677.private.json",
    bytes: 45970,
    sha256: "6eb9b405134bac6cc77a7da0566d9a4b4114ea574da95a30ffb7ac09dead954e",
    parsed: OnceLock::new(),
};

pub(crate) static STANDARD_PINS: Manifest = Manifest {
    file: "standard_pins668.private.json",
    bytes: 206182,
    sha256: "66e178ee5fe3dd328ae493e907b36fd61fcec7383fdedbb90eb7d3e252ad9f72",
    parsed: OnceLock::new(),
};

fn directory() -> PathBuf {
    std::env::var_os(PRIVATE_PINS_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../artifacts/iridia-private-pins")))
}

fn verify(manifest: &Manifest, data: &[u8]) -> Result<()> {
    if data.len() as u64 == manifest.bytes && sha256(data) == manifest.sha256 {
        Ok(())
    } else {
        Err(Error::Identity(format!(
            "local pin manifest {} differs from its pinned length/SHA-256",
            manifest.file
        )))
    }
}

/// Returns the authenticated manifest, reading and checking it once per process.
pub(crate) fn load(manifest: &'static Manifest) -> Result<Value> {
    if let Some(value) = manifest.parsed.get() {
        return Ok(value.clone());
    }
    let data = std::fs::read(directory().join(manifest.file)).map_err(|e| {
        Error::Identity(format!(
            "local pin manifest {} unavailable ({e}); set {PRIVATE_PINS_ENV}",
            manifest.file
        ))
    })?;
    verify(manifest, &data)?;
    let value: Value = serde_json::from_slice(&data)?;
    Ok(manifest.parsed.get_or_init(|| value).clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifests_refuse_unpinned_bytes() {
        for manifest in [&BACKGROUND_PINS, &STANDARD_PINS] {
            assert!(verify(manifest, b"{}").is_err());
            let same_length = vec![b' '; manifest.bytes as usize];
            assert!(verify(manifest, &same_length).is_err());
        }
    }
}
