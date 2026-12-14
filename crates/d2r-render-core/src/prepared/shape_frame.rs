//! shape_frame package identity audit (test support for the installed identity checks).
//!
//! Shape samples moved into the graph's Y-up frame (`d2r_particles::pvm::bind::shape_frame_on`). Every persistent
//! package that bakes simulated Shape samples (sizing captures, packed records) carries a converter version
//! above its v0.0.126 generation, and includes [`shape_frame_tag`] in its `params()` so `D2R_SHAPE_FRAME=0`
//! has an entry of its own. [`audit`] checks both properties against real prepared entries in a scratch cache.

use std::path::Path;
use std::sync::Mutex;

use d2r_assets::prepared::{Cache, Entry, GameSource, Inputs, Mode, Outputs, Preparer};
pub use d2r_particles::pvm::bind::{shape_frame_on, shape_frame_tag};

/// Serialises the frame switch: it is process-wide and read at bind time.
static FRAME: Mutex<()> = Mutex::new(());

fn set_frame(on: bool) {
    // SAFETY: only the identity audits change this variable, one at a time under `FRAME`; run them in their own
    // test launch (`--test-threads=1`), so no other thread binds a program while it changes.
    unsafe {
        if on {
            std::env::remove_var("D2R_SHAPE_FRAME");
        } else {
            std::env::set_var("D2R_SHAPE_FRAME", "0");
        }
    }
    assert_eq!(shape_frame_on(), on);
}

/// The package as a v0.0.126 build identified it: the former converter version, untagged parameters, former frame.
struct Former<'a> {
    inner: &'a dyn Preparer,
    kind: String,
    version: u32,
    params: Vec<u8>,
}
impl Preparer for Former<'_> {
    fn kind(&self) -> String {
        self.kind.clone()
    }
    fn version(&self) -> u32 {
        self.version
    }
    fn label(&self) -> String {
        format!("{} (v0.0.126 identity)", self.inner.label())
    }
    fn params(&self) -> Vec<u8> {
        self.params.clone()
    }
    fn prepare(&self, input: &Inputs, out: &mut Outputs) -> d2r_assets::Result<()> {
        self.inner.prepare(input, out)
    }
}

/// Result of [`audit`]: entry digests and identity folders of both frames.
#[derive(Debug)]
pub struct Audit {
    pub label: String,
    pub on_digest: String,
    pub off_digest: String,
    pub on_dir: String,
    pub off_dir: String,
    /// Actual key bytes for package-specific ordering checks.
    pub on_params: Vec<u8>,
    pub off_params: Vec<u8>,
    /// The v0.0.126 entry (former version and parameters, former frame), when a former version was given.
    pub former_digest: Option<String>,
}
impl Audit {
    /// The baked bytes depend on the frame.
    pub fn frame_dependent(&self) -> bool {
        self.on_digest != self.off_digest
    }
}

fn ensure(dir: &Path, p: &dyn Preparer, source: &dyn GameSource) -> Result<Entry, String> {
    Cache::open(dir, Mode::On).and_then(|c| c.ensure(p, source)).map_err(|e| format!("{}: {}", p.label(), e.0))
}

// Camp starts with the tag, CastSorc has tokens on both sides, and older keys ended with it.
// Removing exactly one tag must recover every default-frame byte.
fn frame_tag_only(on: &[u8], off: &[u8], tag: &[u8]) -> bool {
    if tag.is_empty() || off.len() != on.len() + tag.len() || on.windows(tag.len()).any(|w| w == tag) {
        return false;
    }
    let mut positions = off.windows(tag.len()).enumerate().filter_map(|(i, w)| (w == tag).then_some(i));
    let Some(i) = positions.next() else { return false };
    positions.next().is_none() && off[..i] == on[..i] && off[i + tag.len()..] == on[i..]
}

#[test]
fn shape_frame_exact_tag_insertion() {
    let tag = b" shapeframe125-off";
    let on = b"[47, 56] level 1 turb-native1300";
    assert!(frame_tag_only(b"", tag, tag));
    assert!(frame_tag_only(b" turb-native1300fastlit1204", b" shapeframe125-off turb-native1300fastlit1204", tag));
    assert!(frame_tag_only(on, b"[47, 56] level 1 shapeframe125-off turb-native1300", tag));
    assert!(frame_tag_only(on, b"[47, 56] level 1 turb-native1300 shapeframe125-off", tag));
    assert!(!frame_tag_only(on, on, b""));
    assert!(!frame_tag_only(on, on, tag));
    assert!(!frame_tag_only(on, b"[47, 56] level 1 shapeframe125-off shapeframe125-off turb-native1300", tag));
    assert!(!frame_tag_only(on, b"[47, 56] level 1 shapeframe125-ON! turb-native1300", tag));
    assert!(!frame_tag_only(on, b"[47, 56] level 2 shapeframe125-off turb-native1300", tag));
    assert!(!frame_tag_only(on, b"[47, 56] level 1 shapeframe125-off turb-native1301", tag));
    assert!(!frame_tag_only(on, b"[47, 56] level 1 shapeframe125-off", tag));
    assert!(!frame_tag_only(tag, b" shapeframe125-off shapeframe125-off", tag));
}

/// Prepares `p` in the scratch cache `dir` (a fresh folder per package) under both frames, each through a new
/// [`Cache`] (no in-process memo), and checks:
/// - pre-existing cache: with `former_version`, an entry written under the v0.0.126 identity (former version,
///   untagged parameters, former frame) is never reused by the default frame, and the off switch reproduces its bytes;
/// - rebuilt cache: the default frame converts once and then reuses its own entry;
/// - off switch: `D2R_SHAPE_FRAME=0` resolves to its own identity folder, converts there and then reuses only
///   that entry, so neither frame replays the other's geometry.
pub fn audit(p: &dyn Preparer, former_version: Option<u32>, source: &dyn GameSource, dir: &Path) -> Result<Audit, String> {
    audit_with_former_params(p, former_version, None, source, dir)
}

/// Like [`audit`], with explicit historical parameters for entries that gained other tokens since v0.0.126.
/// The current converter still runs under the former frame, so the digest comparison isolates the frame change.
pub fn audit_with_former_params(
    p: &dyn Preparer,
    former_version: Option<u32>,
    former_params: Option<&[u8]>,
    source: &dyn GameSource,
    dir: &Path,
) -> Result<Audit, String> {
    let _frame = FRAME.lock().unwrap_or_else(|e| e.into_inner());
    let _ = std::fs::remove_dir_all(dir);
    let probe = Cache::open(dir, Mode::On).map_err(|e| e.0)?;
    let label = p.label();
    let check = |ok: bool, what: String| if ok { Ok(()) } else { Err(format!("{label}: {what}")) };

    set_frame(true);
    let (on_kind, on_version, on_params, on_dir) = (p.kind(), p.version(), p.params(), probe.identity_dir(p));
    check(shape_frame_tag().is_empty(), "default frame tag is not empty".into())?;

    let former = match former_version {
        Some(v) => {
            check(v < on_version, format!("former version {v} is not below the current {on_version}"))?;
            set_frame(false);
            let mut key = Former { inner: p, kind: on_kind.clone(), version: v, params: on_params.clone() };
            check(probe.identity_dir(&key) != on_dir, "changing only the converter version preserved the identity".into())?;
            if let Some(params) = former_params {
                key.params = params.to_vec();
            }
            let former_dir = probe.identity_dir(&key);
            check(former_dir != on_dir, "the v0.0.126 identity equals the default frame's".into())?;
            let e = ensure(dir, &key, source)?;
            check(e.converted, "the former frame reused a pre-existing entry".into())?;
            Some((former_dir, e.digest()))
        }
        None => None,
    };

    set_frame(true);
    let on = ensure(dir, p, source)?;
    check(on.converted, "the default frame reused a pre-existing entry instead of converting".into())?;
    let again = ensure(dir, p, source)?;
    check(!again.converted && again.digest() == on.digest(), "the rebuilt default-frame entry was not reused".into())?;

    set_frame(false);
    let off_dir = probe.identity_dir(p);
    let off_params = p.params();
    check(p.kind() == on_kind && p.version() == on_version, "the frame changed the package kind or version".into())?;
    check(frame_tag_only(&on_params, &off_params, shape_frame_tag().as_bytes()), "expected only one frame tag added to the default parameters".into())?;
    check(off_dir != on_dir, "the off switch shares the default frame's identity folder".into())?;
    if let Some((former_dir, _)) = &former {
        check(*former_dir != off_dir, "the off switch shares the v0.0.126 identity folder".into())?;
    }
    let off = ensure(dir, p, source)?;
    check(off.converted, "the off switch reused an entry it does not own".into())?;
    let off_again = ensure(dir, p, source)?;
    check(!off_again.converted && off_again.digest() == off.digest(), "the off-switch entry was not reused".into())?;
    if let Some((_, f)) = &former {
        check(*f == off.digest(), "the off switch does not reproduce the former-frame bytes of the v0.0.126 identity".into())?;
    }

    set_frame(true);
    let back = ensure(dir, p, source)?;
    check(!back.converted && back.digest() == on.digest(), "the default frame did not return to its own entry".into())?;

    let name = |d: &Path| d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let audit = Audit {
        label: label.clone(),
        on_digest: on.digest(),
        off_digest: off.digest(),
        on_dir: name(&on_dir),
        off_dir: name(&off_dir),
        on_params,
        off_params,
        former_digest: former.map(|(_, digest)| digest),
    };
    println!(
        "shapeframe identity {label}: {} (on {} {}, off {} {}, former {})",
        if audit.frame_dependent() { "frame-dependent bytes" } else { "frame-independent bytes" },
        audit.on_dir,
        &audit.on_digest[..16],
        audit.off_dir,
        &audit.off_digest[..16],
        audit.former_digest.as_deref().map_or("-", |d| &d[..16]),
    );
    Ok(audit)
}

/// Unaffected control: a package without Shape samplers keeps its identity (no tag, no bump) and bakes the same
/// bytes under both frames (each frame prepared in its own fresh scratch folder, so nothing is reused).
pub fn control(p: &dyn Preparer, source: &dyn GameSource, dir: &Path) -> Result<String, String> {
    let _frame = FRAME.lock().unwrap_or_else(|e| e.into_inner());
    let label = p.label();
    let mut seen = Vec::new();
    for on in [true, false] {
        set_frame(on);
        let d = dir.join(if on { "on" } else { "off" });
        let _ = std::fs::remove_dir_all(&d);
        let id = Cache::open(&d, Mode::On).map_err(|e| e.0)?.identity_dir(p);
        let e = ensure(&d, p, source)?;
        seen.push((id.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), e.digest()));
    }
    set_frame(true);
    if seen[0] != seen[1] {
        return Err(format!("{label}: control changed with the frame: on {:?}, off {:?}", seen[0], seen[1]));
    }
    println!("shapeframe control {label}: identity {} and bytes {} under both frames", seen[0].0, &seen[0].1[..16]);
    Ok(seen[0].1.clone())
}

/// Installed game source of the identity audits (`D2R_GAME_FILES`).
pub fn installed() -> Box<dyn GameSource> {
    d2r_assets::gamefiles::require();
    d2r_assets::prepared::source_or(Vec::new())
}

/// Scratch cache folder of one audited package (under the system temporary folder, per process).
pub fn scratch(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("d2rvs-shapeframe-{}", std::process::id())).join(name)
}
