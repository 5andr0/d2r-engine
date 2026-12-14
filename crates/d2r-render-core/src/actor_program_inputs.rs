//! Portable, immutable original shader/caller inputs for the controlled actor.
//! A package authenticates source bytes only; it cannot grant World/device authority.
use crate::actor_prepare as prep;
use d2r_shader::{actor::{self, ActorShader}, compiler::Stage, resolve};
use d2r_shader_iridia::{Error, PreparedGraphics, Result, TargetContract, sha256};
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, BTreeSet}, fs, path::{Path, PathBuf}, sync::Arc};

const SCHEMA: &str = "d2r-actor-program-inputs187-v1";
const MANIFEST: &str = "program-inputs.json";
const MAX_FILE: u64 = 32 * 1024 * 1024;
fn invalid(s: &str) -> Error { Error::Identity(s.into()) }

// Deliberately crate-private: arbitrary implementations cannot become a package.
pub trait ProgramInput {
    fn read(&self, logical: &str) -> Result<Arc<[u8]>>;
}
/// Explicit compatibility caller. Never attempted after a package load fails.
pub(crate) struct DiagnosticRepo<'a>(pub &'a Path);
impl ProgramInput for DiagnosticRepo<'_> {
    fn read(&self, logical: &str) -> Result<Arc<[u8]>> {
        Ok(fs::read(self.0.join(logical))?.into())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry { logical: String, file: String, bytes: u64, sha256: String }
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest { schema: String, files: Vec<Entry> }

/// All required bytes are checked once, then shared immutably between consumers.
/// Loading has no renderer, World, device, compiler-DLL, or filesystem fallback.
#[derive(Clone)]
pub struct ActorProgramInputs {
    files: Arc<BTreeMap<String, Arc<[u8]>>>,
    manifest_sha256: String,
}
impl ProgramInput for ActorProgramInputs {
    fn read(&self, logical: &str) -> Result<Arc<[u8]>> {
        self.files.get(logical).cloned().ok_or_else(|| invalid("unlisted program input"))
    }
}

fn required() -> BTreeMap<String, (String, Option<u64>)> {
    let mut rows = BTreeMap::new();
    for &(name, hash) in prep::CALLER_FILES.iter().chain(prep::BODY_FILES) {
        rows.insert(name.into(), (hash.into(), None));
    }
    for p in ActorShader::ALL.into_iter().map(actor::profile)
        .chain([resolve::profile(Stage::Vertex), resolve::profile(Stage::Fragment)]) {
        let base = if resolve::is_resolve(&p) {
            "artifacts/blizzard-worker/weighted-mrt01/shaders/source"
        } else if matches!(p.identity.as_str(), "actor177-ActorBody104-v1" | "actor177-ActorSkin152-v1") {
            "artifacts/rust-migration192/shader/corpus42/source"
        } else { "artifacts/sorc-face-quality177/hair177/source" };
        rows.insert(format!("{base}/{}", p.path), (p.resource_sha256, Some(p.resource_bytes as u64)));
    }
    rows
}

fn hash_valid(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn plain(path: &Path) -> Result<PathBuf> {
    for ancestor in path.ancestors() {
        let meta = fs::symlink_metadata(ancestor)?;
        if meta.file_type().is_symlink() { return Err(invalid("linked package path")); }
        #[cfg(windows)] {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 { return Err(invalid("reparse package path")); }
        }
    }
    Ok(path.canonicalize()?)
}
fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>> {
    use std::io::Read;
    let file = fs::File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > limit { return Err(invalid("program input extent")); }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit { return Err(invalid("program input extent")); }
    Ok(bytes)
}
impl ActorProgramInputs {
    /// `expected_manifest_sha256` must come from the explicit packaging receipt,
    /// not be computed from an untrusted manifest at load time. The built-in source
    /// and caller pins remain authoritative even if a manifest is rehashed.
    pub fn open(root: &Path, expected_manifest_sha256: &str) -> Result<Self> {
        if !hash_valid(expected_manifest_sha256) { return Err(invalid("manifest identity format")); }
        let root = plain(&std::path::absolute(root)?)?;
        let manifest_path = plain(&root.join(MANIFEST))?;
        let bytes = read_bounded(&manifest_path, 1024 * 1024)?;
        if sha256(&bytes) != expected_manifest_sha256 { return Err(invalid("manifest identity changed")); }
        let manifest: Manifest = serde_json::from_slice(&bytes)?;
        let required = required();
        if manifest.schema != SCHEMA || manifest.files.len() != required.len() {
            return Err(invalid("program input schema/exact inventory"));
        }
        let mut files = BTreeMap::new();
        for row in manifest.files {
            let (expected, size) = required.get(&row.logical).ok_or_else(|| invalid("unknown logical input"))?;
            // Content-addressed flat filenames are the entire path grammar. No
            // absolute paths, separators, traversal, ADS, aliases or device names.
            if &row.sha256 != expected || !hash_valid(&row.sha256)
                || row.file != format!("objects/{}", row.sha256)
                || row.bytes > MAX_FILE || size.is_some_and(|n| n != row.bytes)
                || files.contains_key(&row.logical) {
                return Err(invalid("program input identity/path/inventory"));
            }
            let path = plain(&root.join(&row.file))?;
            if !path.starts_with(&root) { return Err(invalid("package path escaped root")); }
            let bytes = read_bounded(&path, row.bytes)?;
            if bytes.len() as u64 != row.bytes || sha256(&bytes) != row.sha256 {
                return Err(invalid("program input content changed"));
            }
            files.insert(row.logical, Arc::from(bytes));
        }
        if files.len() != required.len() { return Err(invalid("incomplete program input inventory")); }
        Ok(Self { files: Arc::new(files), manifest_sha256: expected_manifest_sha256.into() })
    }
    pub fn manifest_sha256(&self) -> &str { &self.manifest_sha256 }

    /// CPU-only original preparation, with the caller's explicit target contract.
    /// This returns source artifacts requiring the unchanged current-host admission.
    pub fn prepare(&self, target: &TargetContract) -> Result<Vec<Arc<PreparedGraphics>>> {
        prepare_all(self, target)
    }

    /// Explicit diagnostic export of the registered private source/caller files.
    /// Writes only a fresh directory; returns its exact manifest identity. The
    /// package contains private original inputs and must never be published.
    pub fn export_diagnostic(repo: &Path, output: &Path) -> Result<String> {
        let mut files = Vec::new();
        let mut payloads = BTreeMap::new();
        for (logical, (expected, size)) in required() {
            let bytes = read_bounded(&repo.join(&logical), MAX_FILE)?;
            if sha256(&bytes) != expected || size.is_some_and(|n| n != bytes.len() as u64) {
                return Err(invalid("diagnostic source changed"));
            }
            let file = format!("objects/{expected}");
            files.push(Entry { logical, file: file.clone(), bytes: bytes.len() as u64, sha256: expected });
            payloads.insert(file, bytes);
        }
        fs::create_dir(output)?;
        fs::create_dir(output.join("objects"))?;
        fs::write(output.join(".gitignore"), b"*\n")?;
        for (name, bytes) in payloads { fs::write(output.join(name), bytes)?; }
        let bytes = serde_json::to_vec_pretty(&Manifest { schema: SCHEMA.into(), files })?;
        fs::write(output.join(MANIFEST), &bytes)?;
        Ok(sha256(&bytes))
    }
}

pub(crate) fn prepare_all(input: &dyn ProgramInput, target: &TargetContract)
    -> Result<Vec<Arc<PreparedGraphics>>> {
    let mut pairs = prep::prepare_body(input, target)?.into_iter().map(|(_,p)| p).collect::<Vec<_>>();
    let callers = prep::pinned_inputs_from(input)?;
    for (_, pair) in prep::PAIRS {
        pairs.push(Arc::new(prep::prepare_from(input, &callers, target, pair)?));
    }
    Ok(pairs)
}

/// CPU-only relocation check against an explicit compatibility caller. No device
/// or host admission is attempted; complete serialized prepared artifacts match.
pub fn compare_diagnostic(repo: &Path, package: &ActorProgramInputs, target: &TargetContract)
    -> Result<serde_json::Value> {
    let original = prepare_all(&DiagnosticRepo(repo), target)?;
    let relocated = package.prepare(target)?;
    let mut rows = Vec::new();
    for (a,b) in original.iter().zip(&relocated) {
        if serde_json::to_vec(a)? != serde_json::to_vec(b)? || !b.requires_host_profile_admission {
            return Err(invalid("relocated prepared identity or ownership boundary differs"));
        }
        rows.push(serde_json::json!({"profile":b.profile,
            "vertex":b.vertex.identity(), "fragment":b.fragment.identity(),
            "negative_controls":prep::controls(b)?}));
    }
    Ok(serde_json::json!({"visibility":"private","publish":false,"draft":true,
        "manifest_sha256":package.manifest_sha256(),"pairs":rows,
        "complete_prepared_artifacts_equal":true,"GPU":false,"runtime_admission":false,
        "numerical_parity":false}))
}
