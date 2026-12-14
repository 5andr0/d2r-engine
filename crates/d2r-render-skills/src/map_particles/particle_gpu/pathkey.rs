//! clientload pathkey (root 2026-11-29 item 1, the texture reads of the cast stream): the image key (SHA-256
//! of the file bytes) and PNG extent of each record texture path, kept per process and checked against the file's
//! length and modification time.
//!
//! Why: `record_gpu` read and hashed a record's PNG on **every record**, also when the image was already on the
//! GPU (the key is the hash of the bytes, so the bytes had to be read to find the image). The late cast stream builds
//! about 10.8k records over about 300 unique images. Live run 18 (CPU 100% builds) measured "texture read 18449 ms"
//! of the stream (build_timings); decode was 1003 ms and create+upload 199 ms, so the unique images were not the cost.
//! Now a known, unchanged path finds its image without a read:
//! - in this cache (`shared.images`) by its key;
//! - or, with the late stream's image share, among the images kept on the device from an earlier world
//!   (`imageshare::find` with the PNG extent; the same checks as before: device, format, mips, extent).
//!
//! Round 2 (live run 19): the first cut checked the stamp (`std::fs::metadata`) on every record. That was 73694
//! checks and "texture read 10032 ms" (run 18: 18449 ms). A load ([`Load`], one per `GpuTimings`) now checks each
//! path's stamp once; its later records use the key without a check.
//!
//! An unknown or changed path (length or time differs) is read, hashed and decoded as before. The same images,
//! keys and bind groups result. `D2R_TEXTURE_PATH_KEY=0`: every record reads its file, as before. AUTHORED host
//! policy.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

pub const ENV: &str = "D2R_TEXTURE_PATH_KEY";

pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var(ENV).map_or(true, |v| v.trim() != "0"))
}

#[derive(Clone, PartialEq, Debug)]
struct Entry {
    len: u64,
    modified: Option<SystemTime>,
    key: String,
    extent: Option<(u32, u32)>,
}

// Keyed by the path's text. `Path` ordering parses both paths into components on every comparison
// (profile of build 8: 1.2 s of a 2.9 s cast stream in `compare_components` for 83k lookups). Another spelling of
// one file is another entry and is read once more, as an unknown path is.
static MEMO: Mutex<BTreeMap<OsString, Entry>> = Mutex::new(BTreeMap::new());

/// The paths whose stamp one load (stream or cache build) has checked or just read.
#[derive(Default)]
pub(crate) struct Load(BTreeSet<OsString>);

fn stamp(path: &Path) -> Option<(u64, Option<SystemTime>)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()))
}

/// The key and PNG extent of `path` when it was read before and is unchanged since (off: `None`).
/// A path this `load` checked already is not checked again.
pub(super) fn known(path: &Path, load: &mut Load) -> Option<(String, Option<(u32, u32)>)> {
    if !on() {
        return None;
    }
    let e = MEMO.lock().unwrap_or_else(|p| p.into_inner()).get(path.as_os_str()).cloned()?;
    if load.0.contains(path.as_os_str()) {
        return Some((e.key, e.extent));
    }
    let (len, modified) = stamp(path)?;
    let same = e.len == len && e.modified == modified;
    if same {
        load.0.insert(path.as_os_str().to_os_string());
    }
    same.then_some((e.key, e.extent))
}

/// Whether `path` was read before in this process (no stamp check; the decode made ahead skips it).
pub(super) fn seen(path: &Path) -> bool {
    on() && MEMO.lock().unwrap_or_else(|p| p.into_inner()).contains_key(path.as_os_str())
}

/// Records the key of the bytes just read from `path` (off: nothing).
pub(super) fn note(path: &Path, key: &str, extent: Option<(u32, u32)>, load: &mut Load) {
    if !on() {
        return;
    }
    if let Some((len, modified)) = stamp(path) {
        MEMO.lock().unwrap_or_else(|p| p.into_inner()).insert(path.as_os_str().to_os_string(), Entry { len, modified, key: key.to_string(), extent });
        load.0.insert(path.as_os_str().to_os_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A noted path is known while unchanged; a rewrite (other length) makes it unknown again.
    #[test]
    fn pathkey_knows_an_unchanged_path_only() {
        let dir = std::env::temp_dir().join(format!("pathkey-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.png");
        std::fs::write(&p, b"12345").unwrap();
        let mut first = Load::default();
        assert_eq!(known(&p, &mut first), None);
        note(&p, "k1", Some((4, 2)), &mut first);
        assert_eq!(known(&p, &mut Load::default()), Some(("k1".to_string(), Some((4, 2)))));
        std::fs::write(&p, b"123456").unwrap();
        assert_eq!(known(&p, &mut Load::default()), None, "the file changed: a new load checks it again");
        assert_eq!(known(&p, &mut first), Some(("k1".to_string(), Some((4, 2)))), "one load checks a path once");
        std::fs::remove_file(&p).unwrap();
        assert_eq!(known(&p, &mut Load::default()), None, "the file is gone");
        let _ = std::fs::remove_dir(&dir);
    }
}
