//! Iridia lifts as prepared entries. The first start lifts the original program
//! (DXBC -> Iridia -> WGSL / controlled SPIR-V) and stores the serialized `PreparedShader`; later
//! starts load it instead of lifting again.
//!
//! Key (ENTRY.json): the container bytes read through `Inputs::game` (the DXBC input) plus
//! [`converter_identity`] and the program's profile, caller contract and target in `params()`.
//! Load: every check below must pass, otherwise the caller lifts as before and a console line
//! names the reason (never fatal):
//! - the entry is installed and `prepared.json` parses as a `PreparedShader`;
//! - `validate_artifact()` (current Iridia converter identity, payload/contract checksums, stock
//!   Naga validation), unless the entry carries the store mark (`validated.mark`,
//!   written by [`TerrainCsLift`] next to an artifact that passed `validate_artifact` when it was
//!   stored; the converter identity is part of the entry key, so a marked entry was validated by this
//!   converter). An entry without the mark (written before the mark existed) is validated as before;
//! - source identity, stored caller contract and stored target equal what the caller would lift
//!   with now.

use d2r_assets::prepared::{self, Inputs, Outputs, Preparer};
use d2r_shader_iridia::{PreparedShader, SourceIdentity};
use std::sync::OnceLock;

/// Bump when the stored bytes change for the same inputs and converter identity.
pub const LIFT_VERSION: u32 = 1;
/// Kind of the terrain-cache compute lift (`cs_terrain_composite_c`).
pub const TERRAIN_CS: &str = "prep-lift-terrain-cs";
/// Converter version of the [`TerrainCsLift`] entry (its own, so [`LIFT_VERSION`], which is part of
/// [`converter_identity`] and so of the actor and pair cache keys, stays unchanged). 2: the entry carries [`STORE_MARK_FILE`]; a v1 entry (no mark) is converted once more.
pub const TERRAIN_CS_VERSION: u32 = 2;
const ARTIFACT: &str = "prepared.json";
/// No translator round trip per start: output written next to [`ARTIFACT`] when the
/// stored artifact passed `validate_artifact` at store time; its content is [`STORE_MARK`].
pub const STORE_MARK_FILE: &str = "validated.mark";
/// The store mark (fixed bytes; nothing is hashed on load).
pub const STORE_MARK: &[u8; 64] = b"lift1130 entry validated when stored............................";

/// The workspace manifest's `[patch.crates-io]` block: the `d2r` branches of our forks (iridia,
/// iridia-dxbc, iridia-ir, naga, primase-naga, wgpu, ...) pinned by git rev, so a patched source
/// change bumps a rev and changes this text.
pub fn patched_crates_block() -> &'static str {
    const MANIFEST: &str = include_str!("../../../Cargo.toml");
    let begin = MANIFEST.find("# BEGIN patched-crates").unwrap_or(0);
    let end = MANIFEST.find("# END patched-crates").unwrap_or(MANIFEST.len());
    &MANIFEST[begin..end.max(begin)]
}

/// start: SHA-256 of the translator sources (d2r-shader-iridia src/**, build.rs, Cargo.toml,
/// Cargo.lock; the workspace Cargo.lock; rustc -vV; target), written by build.rs.
pub const TRANSLATOR_SOURCES: &str = include!(concat!(env!("OUT_DIR"), "/translator_identity.rs"));
/// start: `D2R_TRANSLATOR_EXE=1` keys an unqualified build by its executable again (the former rule).
pub const EXE_ENV: &str = "D2R_TRANSLATOR_EXE";

/// Converter identity: lift version, Iridia adapter and compute revisions, the patched crate
/// directories, and the build. A qualified build carries the consumed Cargo closure identity (every
/// authored adapter source and pinned package). start: an unqualified (standalone) build is
/// identified by its translator sources ([`TRANSLATOR_SOURCES`]; the patched crates are in the
/// patched block by content digest), so a rebuild that leaves the translator alone keeps every
/// lift and pair. Before, it was the SHA-256 of the running executable, so any rebuild, lane exe or
/// zip, lifted and translated everything once more (`D2R_TRANSLATOR_EXE=1`: that rule).
pub fn converter_identity() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| {
        let by_exe = std::env::var(EXE_ENV).is_ok_and(|v| v == "1");
        let build = match d2r_shader_iridia::consumed_build_identity_sha256() {
            Some(s) => format!("consumed:{s}"),
            None if !by_exe => format!("sources:{TRANSLATOR_SOURCES}"),
            None => {
                let exe = std::env::current_exe().and_then(std::fs::read);
                match exe {
                    Ok(b) => format!("exe:{}", d2r_shader_iridia::sha256(&b)),
                    // Unreadable executable: a per-process value, so nothing cached is ever reused.
                    Err(e) => format!("exe-unreadable:{e}:{}:{:?}", std::process::id(), std::time::SystemTime::now()),
                }
            }
        };
        format!(
            "lift=v{LIFT_VERSION};adapter={};compute={};build={build};patched={}",
            d2r_shader_iridia::ADAPTER_REVISION,
            d2r_shader_iridia::COMPUTE_REVISION,
            d2r_shader_iridia::sha256(patched_crates_block().as_bytes()),
        )
    })
}

/// Parse and check a stored lift against what the caller would lift with now.
pub fn accept(bytes: &[u8], source: &SourceIdentity, contract: &serde_json::Value, target: &serde_json::Value) -> Result<PreparedShader, String> {
    accept_stored(bytes, false, source, contract, target)
}

/// [`accept`] for an artifact read from the prepared cache. `marked` (the entry
/// carries [`STORE_MARK`], written only after the artifact passed `validate_artifact` when it was
/// stored) skips the translator `ValidateShader` round trip; the identity, contract and target
/// comparisons always run.
pub fn accept_stored(bytes: &[u8], marked: bool, source: &SourceIdentity, contract: &serde_json::Value, target: &serde_json::Value) -> Result<PreparedShader, String> {
    let p: PreparedShader = serde_json::from_slice(bytes).map_err(|e| format!("parse: {e}"))?;
    if !marked {
        p.validate_artifact().map_err(|e| format!("validate: {e}"))?;
    }
    if &p.identity().source != source {
        return Err("source identity differs".into());
    }
    if p.caller_contract() != contract {
        return Err("caller contract differs".into());
    }
    if p.target_capabilities() != target {
        return Err("target differs".into());
    }
    Ok(p)
}

/// Installed lift of `kind` after [`accept`]; `None` (with a console line) means: lift as before.
pub fn load(kind: &str, label: &str, source: &SourceIdentity, contract: &serde_json::Value, target: &serde_json::Value) -> Option<PreparedShader> {
    let Some(e) = prepared::get(kind) else {
        eprintln!("lift: {label}: no prepared lift installed; lifting");
        return None;
    };
    let t = std::time::Instant::now();
    let marked = stored_marked(|n| e.read(n).ok());
    match e.read(ARTIFACT).map_err(|e| e.0).and_then(|b| accept_stored(&b, marked, source, contract, target)) {
        Ok(p) => {
            eprintln!("lift: {label}: prepared lift loaded in {:.0} ms ({})", t.elapsed().as_secs_f64() * 1e3, if marked { "validated when stored" } else { "validated now" });
            Some(p)
        }
        Err(why) => {
            eprintln!("lift: {label}: prepared lift refused ({why}); lifting");
            None
        }
    }
}

/// The entry whose outputs `read` serves carries the store mark.
fn stored_marked(read: impl Fn(&str) -> Option<Vec<u8>>) -> bool {
    read(STORE_MARK_FILE).is_some_and(|m| m.as_slice() == &STORE_MARK[..])
}

/// The terrain-cache compute lift for `limits` from the prepared cache, or `None` (lift as before).
pub fn terrain_cs(limits: &wgpu::Limits) -> Option<PreparedShader> {
    use crate::terrain_cache_compute as t;
    let target = serde_json::to_value(t::target(limits)).ok()?;
    load(TERRAIN_CS, "terrain cache shader", &t::source_identity(), &t::stored_contract(), &target)
}

/// Prepared entry `prep-lift-terrain-cs`: the terrain-cache compute program lifted for the
/// requested device limits of `TerrainCacheGpu` ([`crate::terrain_cache_compute::cache_limits`]).
pub struct TerrainCsLift;
impl Preparer for TerrainCsLift {
    fn kind(&self) -> String {
        TERRAIN_CS.into()
    }
    fn version(&self) -> u32 {
        TERRAIN_CS_VERSION
    }
    fn label(&self) -> String {
        "terrain cache shader lift".into()
    }
    fn params(&self) -> Vec<u8> {
        use crate::terrain_cache_compute as t;
        let target = serde_json::to_string(&t::target(&t::cache_limits())).unwrap_or_default();
        format!(
            "{};profile={};contract={};target={target}",
            converter_identity(),
            t::PROFILE,
            t::stored_contract()
        )
        .into_bytes()
    }
    fn prepare(&self, input: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
        use crate::terrain_cache_compute as t;
        input.progress(0, 1, "lifting cs_terrain_composite_c (Iridia)");
        let bytes = input.game(t::SHADER_PATH)?;
        // `prepare_with` returns only an artifact that passed `validate_artifact`.
        let p = t::prepare_with(|_| Ok(bytes.to_vec()), &t::cache_limits()).map_err(d2r_assets::Error)?;
        out.put(
            ARTIFACT,
            serde_json::to_vec(&p).map_err(|e| d2r_assets::Error(format!("{TERRAIN_CS}: serialize: {e}")))?,
        )?;
        // The store mark, so a later start does not validate the stored artifact again.
        out.put(STORE_MARK_FILE, STORE_MARK.to_vec())?;
        input.progress(1, 1, "done");
        Ok(())
    }
}

#[cfg(test)]
#[path = "lift_tests.rs"]
mod tests;

/// The store mark decides whether a stored lift is validated again.
#[cfg(test)]
mod store_mark_tests {
    use super::*;

    #[test]
    fn store_mark_is_exact() {
        assert_eq!(STORE_MARK.len(), 64);
        let entry = |mark: Option<&[u8]>| {
            let mark = mark.map(<[u8]>::to_vec);
            move |n: &str| if n == STORE_MARK_FILE { mark.clone() } else { None }
        };
        assert!(stored_marked(entry(Some(&STORE_MARK[..]))));
        assert!(!stored_marked(entry(None)), "an entry written before 1209 is validated");
        assert!(!stored_marked(entry(Some(&b""[..]))));
        let mut other = STORE_MARK.to_vec();
        other[0] ^= 1;
        assert!(!stored_marked(entry(Some(&other[..]))));
        assert!(!stored_marked(entry(Some(&STORE_MARK[..63]))));
    }

    /// The comparisons still run for a marked artifact (a marked entry is never another program's lift).
    #[test]
    fn marked_lift_still_compares() {
        assert!(accept_stored(b"{", true, &crate::terrain_cache_compute::source_identity(), &serde_json::Value::Null, &serde_json::Value::Null).unwrap_err().starts_with("parse: "));
    }

    /// A v1 terrain lift entry (written before the store mark) is not accepted as the v2 entry: the
    /// version is part of the entry folder and of the entry check, so the first v2 start converts once.
    /// The stand-ins share the terrain kind and fixed parameters (the real parameters need the
    /// translator identity); only the version differs, and v2 is the real `TerrainCsLift` version.
    #[test]
    fn v1_entry_is_not_accepted_as_v2() {
        use d2r_assets::prepared::{Cache, ExtractedRoots, Mode};
        assert_eq!(LIFT_VERSION, 1, "LIFT_VERSION feeds the actor and pair cache keys; it stays 1");
        assert_eq!(TerrainCsLift.version(), 2);
        struct Stand(u32);
        impl Preparer for Stand {
            fn kind(&self) -> String {
                TERRAIN_CS.into()
            }
            fn version(&self) -> u32 {
                self.0
            }
            fn params(&self) -> Vec<u8> {
                b"store-mark1209 test parameters".to_vec()
            }
            fn prepare(&self, _: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
                out.put(ARTIFACT, b"{}".to_vec())
            }
        }
        let root = std::env::temp_dir().join(format!("prep-v1v2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let src = ExtractedRoots(vec![root.join("src")]);
        let v1 = Cache::open(&root.join("cache"), Mode::On).unwrap();
        assert!(v1.ensure(&Stand(1), &src).unwrap().converted);
        let v2 = Stand(TerrainCsLift.version());
        assert_ne!(v1.identity_dir(&Stand(1)), v1.identity_dir(&v2), "the version names the entry folder");
        // A fresh cache (a later start): the v1 entry is usable as v1 and not as v2.
        let later = Cache::open(&root.join("cache"), Mode::On).unwrap();
        assert!(later.cached(&Stand(1), &src).unwrap().is_some(), "the v1 entry itself is usable");
        let again = Cache::open(&root.join("cache"), Mode::On).unwrap();
        assert!(again.cached(&v2, &src).unwrap().is_none(), "a v1 entry is not accepted as v2");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A converted entry carries the mark; the marked load equals the validated load and still refuses
    /// another source, contract or target.
    #[test]
    #[ignore = "lifts cs_terrain_composite_c (~15 s); CPU only"]
    fn stored_entry_carries_the_mark() {
        use crate::terrain_cache_compute as t;
        use d2r_assets::prepared::{Cache, Mode};
        assert!(d2r_assets::gamefiles::init_from_env().ok().flatten().is_some(), "D2R_GAME_FILES names the installed game");
        let dir = std::env::temp_dir().join(format!("prep-mark-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = Cache::open(&dir, Mode::On).unwrap();
        let src = d2r_assets::prepared::InstalledGame;
        let e = cache.ensure(&TerrainCsLift, &src).unwrap();
        assert!(stored_marked(|n| e.read(n).ok()), "converted entry carries {STORE_MARK_FILE}");
        let bytes = e.read(ARTIFACT).unwrap();
        let target = serde_json::to_value(t::target(&t::cache_limits())).unwrap();
        let marked = accept_stored(&bytes, true, &t::source_identity(), &t::stored_contract(), &target).unwrap();
        let validated = accept(&bytes, &t::source_identity(), &t::stored_contract(), &target).unwrap();
        assert_eq!(marked, validated);
        let mut id = t::source_identity();
        id.dxbc_sha256 = "0".repeat(64);
        assert_eq!(accept_stored(&bytes, true, &id, &t::stored_contract(), &target).unwrap_err(), "source identity differs");
        let mut c = t::stored_contract();
        c["profile"] = "another-profile".into();
        assert_eq!(accept_stored(&bytes, true, &t::source_identity(), &c, &target).unwrap_err(), "caller contract differs");
        assert_eq!(accept_stored(&bytes, true, &t::source_identity(), &t::stored_contract(), &serde_json::Value::Null).unwrap_err(), "target differs");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
