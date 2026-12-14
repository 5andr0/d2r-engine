//! The one-time move of a program's older settings folders into its settings folder. HOST POLICY.
//!
//! [`migrate`] runs at the program's start ([`crate::file::init_settings`]):
//! - When the new folder exists, it does nothing: the move happens once, and a new folder is never changed.
//! - Otherwise it copies the older folders, in the order given (the newest first), into `<new>.migrating` beside
//!   the new folder. A file a newer folder already gave is kept, never replaced. Every copied file is read back
//!   and compared with its source. Symbolic links and junctions are skipped, never followed.
//! - Then the staging folder is renamed to the new folder in one step: the new folder holds either all of the
//!   older settings or does not exist. It also gets `migrated-from.txt` with the folders and files it came from.
//! - On any error the staging folder is removed and the new folder is not made; the next start tries again.
//! - The older folders are never changed or removed, apart from a note file (`<program>-settings-moved.txt`)
//!   that names the new folder. Older versions and other programs that still read them keep working; the user
//!   can delete them by hand.
//!
//! When no older folder holds anything to copy, nothing is made: the program makes the new folder when it first
//! saves a setting.
use std::io;
use std::path::{Path, PathBuf};

/// What to copy from an older folder (names of its top-level entries).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// Every entry but these (caches and program links that are not settings).
    All { skip: &'static [&'static str] },
    /// Only these entries (a folder that holds other things too).
    Only(&'static [&'static str]),
}

impl Pick {
    fn takes(self, name: &str) -> bool {
        match self {
            Pick::All { skip } => !skip.contains(&name),
            Pick::Only(only) => only.contains(&name),
        }
    }
}

/// An older settings folder of the program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Legacy {
    pub dir: PathBuf,
    pub pick: Pick,
}

impl Legacy {
    pub fn all(dir: impl Into<PathBuf>, skip: &'static [&'static str]) -> Legacy {
        Legacy { dir: dir.into(), pick: Pick::All { skip } }
    }

    pub fn only(dir: impl Into<PathBuf>, only: &'static [&'static str]) -> Legacy {
        Legacy { dir: dir.into(), pick: Pick::Only(only) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The new folder exists: nothing was done.
    NewExists,
    /// No older folder holds anything to copy: nothing was made.
    NoLegacy,
    /// The new folder was made with `files` files of the older folders.
    Moved { files: usize },
    /// Nothing was made and no older folder was changed. `fallback`: the first older folder that is used whole
    /// (an [`Pick::All`] folder that exists), for the program to keep using in this run.
    Failed { error: String, fallback: Option<PathBuf> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Migration {
    pub outcome: Outcome,
    /// One line per event, for the program's log.
    pub log: Vec<String>,
}

/// Record of the move inside the new folder.
pub const RECORD: &str = "migrated-from.txt";

/// The note file left in each older folder that gave files.
pub fn note_name(program: &str) -> String {
    format!("{program}-settings-moved.txt")
}

/// Moves the older folders into `new` once (see the module doc).
pub fn migrate(new: &Path, legacy: &[Legacy], program: &str) -> Migration {
    migrate_with(new, legacy, program, &mut |from, to| std::fs::copy(from, to).map(|_| ()))
}

/// [`migrate`] with the file copy given (tests make it fail).
pub fn migrate_with(new: &Path, legacy: &[Legacy], program: &str, copy: &mut dyn FnMut(&Path, &Path) -> io::Result<()>) -> Migration {
    let mut log = Vec::new();
    if std::fs::symlink_metadata(new).is_ok() {
        return Migration { outcome: Outcome::NewExists, log };
    }
    let sources: Vec<&Legacy> = legacy.iter().filter(|l| l.dir != new && l.dir.is_dir()).collect();
    let fallback = sources.iter().find(|l| matches!(l.pick, Pick::All { .. })).map(|l| l.dir.clone());
    if sources.is_empty() {
        return Migration { outcome: Outcome::NoLegacy, log };
    }
    let Some(name) = new.file_name() else {
        log.push(format!("{} is not a folder name; older settings are not moved", new.display()));
        return Migration { outcome: Outcome::Failed { error: "no folder name".into(), fallback }, log };
    };
    let staging = new.with_file_name(format!("{}.migrating", name.to_string_lossy()));
    let note = note_name(program);
    let result = (|| -> Result<Vec<(PathBuf, Vec<String>)>, String> {
        if std::fs::symlink_metadata(&staging).is_ok() {
            // An earlier start stopped midway: the folder holds only its own copies.
            std::fs::remove_dir_all(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
            log.push(format!("removed the unfinished copy {}", staging.display()));
        }
        if let Some(parent) = staging.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::create_dir(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
        let mut gave = Vec::new();
        for source in &sources {
            let mut copied = Vec::new();
            let mut kept = 0usize;
            let entries = std::fs::read_dir(&source.dir).map_err(|e| format!("{}: {e}", source.dir.display()))?;
            let mut names: Vec<_> = entries.map(|e| e.map(|e| e.file_name())).collect::<Result<_, _>>().map_err(|e| format!("{}: {e}", source.dir.display()))?;
            names.sort();
            for entry in names {
                let entry_name = entry.to_string_lossy();
                if !source.pick.takes(&entry_name) || entry_name == note {
                    continue;
                }
                copy_tree(&source.dir.join(&entry), &staging.join(&entry), Path::new(&entry), copy, &mut copied, &mut kept, &mut log)?;
            }
            if kept > 0 {
                log.push(format!("{}: kept {kept} file(s) a newer folder gave", source.dir.display()));
            }
            if !copied.is_empty() {
                log.push(format!("copied {} file(s) from {}", copied.len(), source.dir.display()));
                gave.push((source.dir.clone(), copied));
            }
        }
        Ok(gave)
    })();
    let gave = match result {
        Ok(gave) => gave,
        Err(error) => {
            let _ = std::fs::remove_dir_all(&staging);
            log.push(format!("not moved to {}: {error}; the older folders are unchanged", new.display()));
            return Migration { outcome: Outcome::Failed { error, fallback }, log };
        }
    };
    if gave.is_empty() {
        let _ = std::fs::remove_dir_all(&staging);
        return Migration { outcome: Outcome::NoLegacy, log };
    }
    let files = gave.iter().map(|(_, f)| f.len()).sum();
    let mut record = format!("{program} copied these settings here on its first start (unix time {}):\n", unix_now());
    for (dir, list) in &gave {
        record.push_str(&format!("from {}:\n", dir.display()));
        for f in list {
            record.push_str(&format!("  {f}\n"));
        }
    }
    let finish = std::fs::write(staging.join(RECORD), &record)
        .map_err(|e| format!("{}: {e}", staging.join(RECORD).display()))
        .and_then(|()| std::fs::rename(&staging, new).map_err(|e| format!("{} to {}: {e}", staging.display(), new.display())));
    if let Err(error) = finish {
        let _ = std::fs::remove_dir_all(&staging);
        if new.is_dir() {
            // Another start of the program finished the same move first.
            log.push(format!("{} was made by another start; this copy is dropped", new.display()));
            return Migration { outcome: Outcome::NewExists, log };
        }
        log.push(format!("not moved to {}: {error}; the older folders are unchanged", new.display()));
        return Migration { outcome: Outcome::Failed { error, fallback }, log };
    }
    log.push(format!("moved {files} file(s) of older settings to {}", new.display()));
    for (dir, list) in &gave {
        let text = format!(
            "{program} copied its settings from this folder to\n  {}\non its first start (unix time {}): {}.\n\n\
             {program} no longer reads this folder. Nothing here was changed or deleted: older versions and other\n\
             programs that use this folder keep working. Delete the folder by hand when nothing uses it any more.\n",
            new.display(),
            unix_now(),
            list.join(", ")
        );
        match std::fs::write(dir.join(&note), text) {
            Ok(()) => log.push(format!("left the note {}", dir.join(&note).display())),
            Err(e) => log.push(format!("no note in {}: {e}", dir.display())),
        }
    }
    Migration { outcome: Outcome::Moved { files }, log }
}

/// Copies `from` to `to` (a file, or a folder with its contents), keeps what `to` already holds, skips links,
/// and reads every copied file back. `rel`: the path below the older folder, for the record.
fn copy_tree(
    from: &Path,
    to: &Path,
    rel: &Path,
    copy: &mut dyn FnMut(&Path, &Path) -> io::Result<()>,
    copied: &mut Vec<String>,
    kept: &mut usize,
    log: &mut Vec<String>,
) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(from).map_err(|e| format!("{}: {e}", from.display()))?;
    let kind = meta.file_type();
    if kind.is_symlink() || is_reparse_point(&meta) {
        log.push(format!("skipped the link {}", from.display()));
        return Ok(());
    }
    if kind.is_dir() {
        std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
        let mut names: Vec<_> =
            std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?.map(|e| e.map(|e| e.file_name())).collect::<Result<_, _>>().map_err(|e| format!("{}: {e}", from.display()))?;
        names.sort();
        for name in names {
            copy_tree(&from.join(&name), &to.join(&name), &rel.join(&name), copy, copied, kept, log)?;
        }
        return Ok(());
    }
    if !kind.is_file() {
        log.push(format!("skipped {} (not a file or folder)", from.display()));
        return Ok(());
    }
    if std::fs::symlink_metadata(to).is_ok() {
        *kept += 1;
        return Ok(());
    }
    copy(from, to).map_err(|e| format!("{} to {}: {e}", from.display(), to.display()))?;
    let a = std::fs::read(from).map_err(|e| format!("{}: {e}", from.display()))?;
    let b = std::fs::read(to).map_err(|e| format!("{}: {e}", to.display()))?;
    if a != b {
        return Err(format!("{} differs from {} after the copy", to.display(), from.display()));
    }
    copied.push(rel.to_string_lossy().replace('\\', "/"));
    Ok(())
}

#[cfg(windows)]
fn is_reparse_point(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_: &std::fs::Metadata) -> bool {
    false
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::fs;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Tmp {
            let p = std::env::temp_dir().join(format!("d2r-options-migrate-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn put(p: &Path, text: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn read(p: &Path) -> String {
        fs::read_to_string(p).unwrap()
    }

    /// Every file below `dir` with its text, sorted (for "unchanged" checks).
    fn snapshot(dir: &Path) -> Vec<(String, String)> {
        let mut out = Vec::new();
        fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
            for e in fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    walk(base, &p, out);
                } else {
                    out.push((p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/"), fs::read_to_string(&p).unwrap_or_default()));
                }
            }
        }
        walk(dir, dir, &mut out);
        out.sort();
        out
    }

    const SKIP: &[&str] = &["cache", "app"];

    #[test]
    fn old_only_is_copied_once_with_a_note_and_the_old_folder_unchanged() {
        let t = Tmp::new("old-only");
        let old = t.0.join("home").join(".d2rvs");
        put(&old.join("options.json"), r#"{"version":2}"#);
        put(&old.join("keybindings-client.json"), "{}");
        put(&old.join("character_bindings").join("a.json"), "[1]");
        put(&old.join("cache").join("big.bin"), "cache");
        let before = snapshot(&old);
        let new = t.0.join("home").join(".d2r-client");
        let m = migrate(&new, &[Legacy::all(&old, SKIP)], "d2r-client");
        assert_eq!(m.outcome, Outcome::Moved { files: 3 }, "{:?}", m.log);
        assert_eq!(read(&new.join("options.json")), r#"{"version":2}"#);
        assert_eq!(read(&new.join("keybindings-client.json")), "{}");
        assert_eq!(read(&new.join("character_bindings").join("a.json")), "[1]");
        assert!(!new.join("cache").exists(), "caches are not settings");
        assert!(read(&new.join(RECORD)).contains("character_bindings/a.json"));
        assert!(!t.0.join("home").join(".d2r-client.migrating").exists());
        // the old folder only gains the note
        let note = old.join(note_name("d2r-client"));
        assert!(read(&note).contains(".d2r-client"), "{}", read(&note));
        fs::remove_file(&note).unwrap();
        assert_eq!(snapshot(&old), before);
        assert!(m.log.iter().any(|l| l.starts_with("moved 3 file(s)")), "{:?}", m.log);
        // once: a second start changes nothing, even when the old folder changed meanwhile
        put(&old.join("options.json"), "changed");
        let again = migrate(&new, &[Legacy::all(&old, SKIP)], "d2r-client");
        assert_eq!(again.outcome, Outcome::NewExists);
        assert_eq!(read(&new.join("options.json")), r#"{"version":2}"#);
    }

    #[test]
    fn new_only_is_left_alone() {
        let t = Tmp::new("new-only");
        let new = t.0.join(".d2r-client");
        put(&new.join("options.json"), "new");
        let before = snapshot(&new);
        let m = migrate(&new, &[Legacy::all(t.0.join("missing"), SKIP)], "d2r-client");
        assert_eq!(m.outcome, Outcome::NewExists);
        assert!(m.log.is_empty());
        assert_eq!(snapshot(&new), before);
    }

    #[test]
    fn both_present_keeps_the_new_folder_and_never_touches_the_old_one() {
        let t = Tmp::new("both");
        let old = t.0.join(".d2rvs");
        put(&old.join("options.json"), "old");
        put(&old.join("realm-login1300.json"), "login");
        let new = t.0.join(".d2r-client");
        put(&new.join("options.json"), "new");
        let (old_before, new_before) = (snapshot(&old), snapshot(&new));
        let m = migrate(&new, &[Legacy::all(&old, SKIP)], "d2r-client");
        assert_eq!(m.outcome, Outcome::NewExists);
        assert_eq!(snapshot(&old), old_before, "no note: nothing was moved");
        assert_eq!(snapshot(&new), new_before, "never overwritten");
    }

    #[test]
    fn neither_present_makes_nothing() {
        let t = Tmp::new("neither");
        let new = t.0.join(".d2r-client");
        let empty = t.0.join("D2RES");
        put(&empty.join("cache").join("x"), "cache only");
        let m = migrate(&new, &[Legacy::all(t.0.join("missing"), SKIP), Legacy::all(&empty, SKIP)], "d2r-client");
        assert_eq!(m.outcome, Outcome::NoLegacy);
        assert!(!new.exists());
        assert!(!t.0.join(".d2r-client.migrating").exists());
        assert!(!empty.join(note_name("d2r-client")).exists());
    }

    #[test]
    fn several_older_folders_merge_newest_first_without_overwriting() {
        let t = Tmp::new("merge");
        let newest = t.0.join("D2RES");
        put(&newest.join("options.json"), "newest");
        put(&newest.join("character_bindings").join("a.json"), "newest a");
        let mid = t.0.join("local-d2r-client");
        put(&mid.join("settings1300.json"), "mid");
        put(&mid.join("character_bindings").join("a.json"), "mid a");
        put(&mid.join("character_bindings").join("b.json"), "mid b");
        put(&mid.join("game").join("manifest.tsv"), "not settings");
        let oldest = t.0.join(".d2rvs");
        put(&oldest.join("options.json"), "oldest");
        put(&oldest.join("keybindings-client.json"), "oldest keys");
        let new = t.0.join(".d2r-client");
        let legacy = [
            Legacy::all(&newest, SKIP),
            Legacy::only(&mid, &["settings1300.json", "character_bindings"]),
            Legacy::all(&oldest, SKIP),
        ];
        let m = migrate(&new, &legacy, "d2r-client");
        assert_eq!(m.outcome, Outcome::Moved { files: 5 }, "{:?}", m.log);
        assert_eq!(read(&new.join("options.json")), "newest");
        assert_eq!(read(&new.join("character_bindings").join("a.json")), "newest a");
        assert_eq!(read(&new.join("character_bindings").join("b.json")), "mid b");
        assert_eq!(read(&new.join("settings1300.json")), "mid");
        assert_eq!(read(&new.join("keybindings-client.json")), "oldest keys");
        assert!(!new.join("game").exists());
        assert_eq!(read(&mid.join("game").join("manifest.tsv")), "not settings");
        assert!(m.log.iter().any(|l| l.contains("kept 1 file(s)")), "{:?}", m.log);
        for dir in [&newest, &mid, &oldest] {
            assert!(dir.join(note_name("d2r-client")).exists(), "{}", dir.display());
        }
    }

    #[test]
    fn partial_copy_failure_makes_nothing_changes_nothing_and_retries() {
        let t = Tmp::new("fail");
        let old = t.0.join("D2RES");
        put(&old.join("a.json"), "a");
        put(&old.join("b.json"), "b");
        put(&old.join("c.json"), "c");
        let before = snapshot(&old);
        let new = t.0.join(".d2r-client");
        let mut n = 0;
        let m = migrate_with(&new, &[Legacy::all(&old, SKIP)], "d2r-client", &mut |from, to| {
            n += 1;
            if n == 2 { Err(io::Error::other("disk full")) } else { std::fs::copy(from, to).map(|_| ()) }
        });
        match &m.outcome {
            Outcome::Failed { error, fallback } => {
                assert!(error.contains("disk full"), "{error}");
                assert_eq!(fallback.as_deref(), Some(old.as_path()));
            }
            other => panic!("{other:?}"),
        }
        assert!(!new.exists(), "no half folder");
        assert!(!t.0.join(".d2r-client.migrating").exists(), "staging removed");
        assert_eq!(snapshot(&old), before, "old folder unchanged, no note");
        // a leftover staging folder of a run that stopped midway is replaced, then the move succeeds
        put(&t.0.join(".d2r-client.migrating").join("a.json"), "stale");
        let retry = migrate(&new, &[Legacy::all(&old, SKIP)], "d2r-client");
        assert_eq!(retry.outcome, Outcome::Moved { files: 3 }, "{:?}", retry.log);
        assert_eq!(read(&new.join("a.json")), "a");
        assert!(retry.log.iter().any(|l| l.starts_with("removed the unfinished copy")));
    }

    #[cfg(unix)]
    #[test]
    fn links_are_skipped_not_followed() {
        let t = Tmp::new("links");
        let target = t.0.join("elsewhere");
        put(&target.join("secret.json"), "x");
        let old = t.0.join("D2RES");
        put(&old.join("options.json"), "o");
        std::os::unix::fs::symlink(&target, old.join("linked")).unwrap();
        let new = t.0.join(".d2r-client");
        let m = migrate(&new, &[Legacy::all(&old, &[])], "d2r-client");
        assert_eq!(m.outcome, Outcome::Moved { files: 1 });
        assert!(!new.join("linked").exists());
    }

    #[cfg(windows)]
    #[test]
    fn links_are_skipped_not_followed() {
        let t = Tmp::new("links");
        let target = t.0.join("elsewhere");
        put(&target.join("secret.json"), "x");
        let old = t.0.join("D2RES");
        put(&old.join("options.json"), "o");
        // a directory symlink needs a privilege; a junction (mklink /J) does not
        let ok = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(old.join("app"))
            .arg(&target)
            .output()
            .is_ok_and(|o| o.status.success());
        let new = t.0.join(".d2r-client");
        let m = migrate(&new, &[Legacy::all(&old, &[])], "d2r-client");
        assert_eq!(m.outcome, Outcome::Moved { files: 1 }, "{:?}", m.log);
        assert!(!new.join("app").exists());
        if ok {
            assert!(m.log.iter().any(|l| l.starts_with("skipped the link")), "{:?}", m.log);
        }
    }
}
