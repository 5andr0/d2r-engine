//! Viewer-side form of the Terrain53 API (`d2r-iridia-terrain`). The sources are read
//! here (same paths and reader as in process) and stored as blobs; loading checks, prefix and pixel
//! preparation and the prefix validation run in the translator.

use crate::rpc::{self, Request};
use d2r_shader::{ShaderError, terrain};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub fn require_consumed_identity() -> Result<(&'static str, &'static str), &'static str> {
    static ID: std::sync::OnceLock<Result<(&'static str, &'static str), &'static str>> = std::sync::OnceLock::new();
    *ID.get_or_init(|| match crate::rpc::identity() {
        Ok(id) => match &id.terrain_consumed_identity {
            Ok((a, b)) => Ok((leak(a), leak(b))),
            Err(e) => Err(leak(e)),
        },
        Err(e) => Err(leak(&e.to_string())),
    })
}
fn leak(s: &str) -> &'static str {
    Box::leak(s.to_owned().into_boxed_str())
}

pub mod terrain_iridia {
    use super::*;

    pub const REVISION: &str = "terrain53-source-directed-402-iridia-provenance-v2";

    /// The four original terrain stage resources (path -> blob).
    pub struct Sources {
        pub(crate) files: BTreeMap<String, String>,
    }
    impl Sources {
        pub fn load(mut read: impl FnMut(&str) -> Result<Vec<u8>, ShaderError>) -> Result<Self, ShaderError> {
            let mut files = BTreeMap::new();
            for stage in terrain::OriginalTerrainStage::ALL {
                let p = terrain::profile(stage);
                let bytes = read(&p.path)?;
                files.insert(p.path.clone(), rpc::blob(&bytes).map_err(|m| ShaderError::Io(std::io::Error::other(m)))?);
            }
            let load_req = Request::TerrainLoad { files: files.clone() };
            let prefix_req = Request::TerrainPrefix { files: files.clone() };
            // When TerrainPrefix for these exact source blobs is already in the translator cache,
            // those blobs were already loaded and validated by the translator; skip the redundant
            // void TerrainLoad subprocess on warm restarts.
            if !rpc::cached_request_exists(&prefix_req) {
                rpc::call_shader::<()>(load_req)?;
            }
            Ok(Self { files })
        }
    }

    /// Same fields and serde form as the GPL `PreparedPrefix` (`lifts` as JSON values).
    #[derive(Clone, Debug, Serialize, Deserialize)]
    pub struct PreparedPrefix {
        pub revision: String,
        pub preparation_key: String,
        pub compiler_identity: Value,
        pub lifts: Vec<Value>,
        pub canonical: terrain::TerrainProgram,
        #[serde(skip)]
        pub spirv: Vec<u8>,
        pub original_source_projection: bool,
        pub native_compiler_called: bool,
        pub native_compiler_fallback_available: bool,
        pub general_tessellation_supported: bool,
        pub automatic_native_domain_producer: bool,
        pub numerical_or_raster_acceptance: bool,
    }
    /// The prefix on the wire: its serde form plus the SPIR-V the serde form skips.
    #[derive(Clone, Debug, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct PrefixWire {
        pub prefix: Value,
        pub spirv: Vec<u8>,
    }

    /// No hashing of data at load time or at runtime: the prefixes this process knows valid for their
    /// sources (the translator validated them), compared structurally (sources, prefix value and
    /// SPIR-V; no hash). This replaces the validated set keyed by the SHA-256 of `(files, wire)`; a
    /// prefix that differs in any field is validated by the translator.
    fn validated_prefixes() -> &'static std::sync::Mutex<Vec<(BTreeMap<String, String>, PrefixWire)>> {
        static SET: std::sync::OnceLock<std::sync::Mutex<Vec<(BTreeMap<String, String>, PrefixWire)>>> = std::sync::OnceLock::new();
        SET.get_or_init(Default::default)
    }
    fn is_validated_prefix(files: &BTreeMap<String, String>, w: &PrefixWire) -> bool {
        let set = validated_prefixes().lock().unwrap_or_else(|p| p.into_inner());
        set.iter().any(|(f, v)| f == files && v.spirv == w.spirv && v.prefix == w.prefix)
    }
    fn mark_validated_prefix(files: &BTreeMap<String, String>, w: PrefixWire) {
        if !is_validated_prefix(files, &w) {
            validated_prefixes().lock().unwrap_or_else(|p| p.into_inner()).push((files.clone(), w));
        }
    }

    pub fn prepare_prefix(s: &Sources) -> Result<PreparedPrefix, ShaderError> {
        let w: PrefixWire = rpc::call_shader(Request::TerrainPrefix { files: s.files.clone() })?;
        let mut p: PreparedPrefix = rpc::decode("terrain_prefix", w.prefix.clone()).map_err(|m| ShaderError::Io(std::io::Error::other(m)))?;
        p.spirv = w.spirv.clone();
        // The translator ran validate_prefix before answering TerrainPrefix.
        mark_validated_prefix(&s.files, w);
        Ok(p)
    }
    /// The translator prepares the prefix again, requires it to equal `p` and runs the GPL check.
    pub fn validate_prefix(s: &Sources, p: &PreparedPrefix) -> Result<(), ShaderError> {
        let io = |m: String| ShaderError::Io(std::io::Error::other(m));
        let wire = PrefixWire { prefix: serde_json::to_value(p).map_err(|e| io(e.to_string()))?, spirv: p.spirv.clone() };
        if is_validated_prefix(&s.files, &wire) {
            return Ok(());
        }
        // A miss: the translator validates (the temporary blob is named by its SHA-256 there).
        let wire_bytes = serde_json::to_vec(&wire).map_err(|e| io(e.to_string()))?;
        let r = rpc::with_temp_blob(&wire_bytes, |prefix| {
            rpc::call_shader(Request::TerrainValidatePrefix { files: s.files.clone(), prefix })
        })
        .map_err(io)?;
        if r.is_ok() {
            mark_validated_prefix(&s.files, wire);
        }
        r
    }

    /// A validated prefix is recognised by structure, never by a hash; any change
    /// of sources, prefix value or SPIR-V is not recognised.
    #[cfg(test)]
    mod validated_prefix_tests {
        use super::*;

        #[test]
        fn prefixes_compare_by_structure() {
            let files: BTreeMap<String, String> = [("a".to_string(), "1".repeat(64))].into_iter().collect();
            let w = PrefixWire { prefix: serde_json::json!({"revision": "r", "lifts": [1, 2]}), spirv: vec![3, 2, 35, 7, 1] };
            let tag = format!("prefix-test-{}", std::process::id());
            let mut mine = w.clone();
            mine.prefix["tag"] = Value::String(tag);
            assert!(!is_validated_prefix(&files, &mine));
            mark_validated_prefix(&files, mine.clone());
            assert!(is_validated_prefix(&files, &mine));
            let mut other = mine.clone();
            other.spirv[0] ^= 1;
            assert!(!is_validated_prefix(&files, &other), "SPIR-V differs");
            let mut other = mine.clone();
            other.prefix["lifts"] = serde_json::json!([1]);
            assert!(!is_validated_prefix(&files, &other), "prefix differs");
            let mut other_files = files.clone();
            other_files.insert("b".into(), "2".repeat(64));
            assert!(!is_validated_prefix(&other_files, &mine), "sources differ");
            let n = validated_prefixes().lock().unwrap().len();
            mark_validated_prefix(&files, mine);
            assert_eq!(validated_prefixes().lock().unwrap().len(), n, "marking again adds nothing");
        }
    }

    pub mod terrain_scene {
        use super::*;
        pub const REVISION: &str = "terrain53-actual-scene40-bank16off-71-result-projection-v1";

        /// The scene40 witness manifest (the translator reads and seals it at each use).
        pub struct SceneWitness {
            path: String,
        }
        #[derive(Clone, Debug, Serialize, Deserialize)]
        pub struct PreparedPixel {
            pub revision: String,
            pub preparation_key: String,
            pub wgsl: String,
            pub wgsl_sha256: String,
            pub bindings: Value,
            pub source_scope: Value,
            pub projection: Value,
            pub linking: Value,
            pub source_math_control_preserved: bool,
            pub physical_null_substitutes: bool,
            pub current_world_or_gpu_authority: bool,
        }
        fn path_text(path: &std::path::Path) -> Result<String, ShaderError> {
            let p = std::path::absolute(path)?;
            p.to_str().map(str::to_owned).ok_or_else(|| ShaderError::Invalid("scene40 witness path is not UTF-8".into()))
        }
        pub fn load_manifest(s: &Sources, path: &std::path::Path) -> Result<SceneWitness, ShaderError> {
            let path = path_text(path)?;
            rpc::call_shader::<()>(Request::TerrainWitness { files: s.files.clone(), witness: path.clone() })?;
            Ok(SceneWitness { path })
        }
        pub fn prepare_pixel(s: &Sources, w: &SceneWitness) -> Result<PreparedPixel, ShaderError> {
            rpc::call_shader(Request::TerrainPixel { files: s.files.clone(), witness: Some(w.path.clone()), shadow: false, decals: false })
        }
        /// The in-process `validate_pixel` prepares the pixel program again from the same
        /// sources and witness and requires the same serde bytes. Here that preparation runs in the translator
        /// (witness requests are sealed at each use, never cached) and the bytes are compared on this side.
        pub fn validate_pixel(s: &Sources, w: &SceneWitness, p: &PreparedPixel) -> Result<(), ShaderError> {
            let expected = prepare_pixel(s, w)?;
            let bytes = |x: &PreparedPixel| serde_json::to_vec(x).map_err(|e| ShaderError::Unsupported(format!("Terrain53: {e}")));
            if bytes(&expected)? != bytes(p)? {
                return Err(ShaderError::Unsupported("Terrain53: source/current-input reconstructed pixel payload mismatch".into()));
            }
            Ok(())
        }
        pub fn prepare_pixel_from_sources(s: &Sources) -> Result<PreparedPixel, ShaderError> {
            rpc::call_shader(Request::TerrainPixel { files: s.files.clone(), witness: None, shadow: false, decals: false })
        }
        pub mod terrain_shadow {
            use super::*;
            pub fn prepare_shadow_pixel(s: &Sources, w: &SceneWitness) -> Result<PreparedPixel, ShaderError> {
                rpc::call_shader(Request::TerrainPixel { files: s.files.clone(), witness: Some(w.path.clone()), shadow: true, decals: false })
            }
            pub fn prepare_shadow_pixel_from_sources(s: &Sources) -> Result<PreparedPixel, ShaderError> {
                rpc::call_shader(Request::TerrainPixel { files: s.files.clone(), witness: None, shadow: true, decals: false })
            }
        }
        /// Decal receiver variant (t39 and t30..t32 physical; translator `decal`).
        pub mod decal {
            use super::*;
            pub fn prepare_decal_pixel(s: &Sources, w: &SceneWitness, shadow: bool) -> Result<PreparedPixel, ShaderError> {
                rpc::call_shader(Request::TerrainPixel { files: s.files.clone(), witness: Some(w.path.clone()), shadow, decals: true })
            }
            pub fn prepare_decal_pixel_from_sources(s: &Sources, shadow: bool) -> Result<PreparedPixel, ShaderError> {
                rpc::call_shader(Request::TerrainPixel { files: s.files.clone(), witness: None, shadow, decals: true })
            }
        }
    }
}
