//! Local derived-cache storage. No source assets are written or distributed.
use crate::{Error, Result, require};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
pub(crate) const MAGIC: &[u8; 8] = b"RMOT192A";
const MAX_CACHE_BYTES: u64 = 512 * 1024 * 1024;
fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>> {
    use std::io::Read;
    require(
        fs::metadata(path)?.len() <= limit,
        "cache/marker exceeds size limit",
    )?;
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    require(
        bytes.len() as u64 <= limit,
        "cache/marker grew beyond size limit",
    )?;
    Ok(bytes)
}
static SERIAL: AtomicU64 = AtomicU64::new(0);
pub(crate) fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}
fn normalized(path: &Path) -> Result<PathBuf> {
    require(!path.as_os_str().is_empty(), "empty output path")?;
    if path.try_exists()? {
        return Ok(fs::canonicalize(path)?);
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .ok_or_else(|| Error::Invalid("output must name a file".into()))?;
    // The application creates its dedicated cache directory before this call.
    Ok(fs::canonicalize(parent)?.join(name))
}
#[cfg(windows)]
fn component_eq(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> bool {
    use std::os::windows::ffi::OsStrExt;
    unsafe extern "system" {
        fn CompareStringOrdinal(
            a: *const u16,
            na: i32,
            b: *const u16,
            nb: i32,
            ignore_case: i32,
        ) -> i32;
    }
    let a: Vec<u16> = a.encode_wide().collect();
    let b: Vec<u16> = b.encode_wide().collect();
    unsafe { CompareStringOrdinal(a.as_ptr(), a.len() as i32, b.as_ptr(), b.len() as i32, 1) == 2 }
}
#[cfg(not(windows))]
fn component_eq(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> bool {
    a == b
}
pub fn component_ancestry(file: &Path, directory: &Path) -> bool {
    let mut f = file.components();
    directory.components().all(|d| {
        f.next()
            .is_some_and(|p| component_eq(p.as_os_str(), d.as_os_str()))
    })
}
#[cfg(windows)]
fn file_identity(path: &Path) -> Result<(u64, [u8; 16])> {
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    struct FileId {
        volume: u64,
        id: [u8; 16],
    }
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(
            handle: *mut std::ffi::c_void,
            class: i32,
            data: *mut std::ffi::c_void,
            size: u32,
        ) -> i32;
    }
    let file = File::open(path)?;
    let mut id = FileId {
        volume: 0,
        id: [0; 16],
    };
    let result = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            18,
            (&mut id as *mut FileId).cast(),
            std::mem::size_of::<FileId>() as u32,
        )
    };
    if result == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok((id.volume, id.id))
}
#[cfg(unix)]
fn file_identity(path: &Path) -> Result<(u64, [u8; 16])> {
    use std::os::unix::fs::MetadataExt;
    let m = fs::metadata(path)?;
    let mut id = [0; 16];
    id[..8].copy_from_slice(&m.ino().to_le_bytes());
    Ok((m.dev(), id))
}
pub fn same_file(a: &Path, b: &Path) -> Result<bool> {
    if a.try_exists()? && b.try_exists()? && file_identity(a)? == file_identity(b)? {
        return Ok(true);
    }
    let a = normalized(a)?;
    let b = normalized(b)?;
    Ok(a.components().count() == b.components().count() && component_ancestry(&a, &b))
}
fn suffix(path: &Path, text: &str) -> PathBuf {
    let mut value = path.as_os_str().to_os_string();
    value.push(text);
    value.into()
}
#[derive(Debug, Clone)]
pub struct CacheLocation {
    path: PathBuf,
    owner: PathBuf,
    owner_bytes: Vec<u8>,
    source_files: Vec<PathBuf>,
    source_directories: Vec<PathBuf>,
}
impl CacheLocation {
    /// All input files and protected source directories must be supplied by their loader.
    /// Parent output directory must already exist; no original directory is created.
    pub fn checked(
        path: impl AsRef<Path>,
        source_files: &[PathBuf],
        source_directories: &[PathBuf],
    ) -> Result<Self> {
        let path = normalized(path.as_ref())?;
        let owner = suffix(&path, ".owner");
        for output in [&path, &owner] {
            for dir in source_directories {
                require(
                    !component_ancestry(&normalized(output)?, &fs::canonicalize(dir)?),
                    "cache output is inside original source directory",
                )?;
            }
            for source in source_files {
                require(
                    !same_file(output, source)?,
                    "cache output aliases original source file",
                )?;
            }
        }
        require(
            !same_file(&path, &owner)?,
            "cache and ownership marker alias",
        )?;
        // Identity comes from canonical location. It is local metadata, not a source hash.
        let text = path
            .to_str()
            .ok_or_else(|| Error::Invalid("cache path must be valid Unicode".into()))?;
        let key = if cfg!(windows) {
            text.to_lowercase()
        } else {
            text.to_string()
        };
        let owner_bytes = format!(
            "D2R_MOTION192_OWNED_V1\n{:x}\n",
            Sha256::digest(key.as_bytes())
        )
        .into_bytes();
        let result = Self {
            path,
            owner,
            owner_bytes,
            source_files: source_files.to_vec(),
            source_directories: source_directories.to_vec(),
        };
        result.check_ownership()?;
        Ok(result)
    }
    fn check_ownership(&self) -> Result<()> {
        for output in [&self.path, &self.owner] {
            for dir in &self.source_directories {
                require(
                    !component_ancestry(&normalized(output)?, &fs::canonicalize(dir)?),
                    "cache output is inside original source directory",
                )?;
            }
            for source in &self.source_files {
                require(
                    !same_file(output, source)?,
                    "cache output aliases original source file",
                )?;
            }
        }
        require(
            !same_file(&self.path, &self.owner)?,
            "cache and ownership marker alias",
        )?;
        let marked = if self.owner.try_exists()? {
            require(
                fs::metadata(&self.owner)?.is_file(),
                "ownership marker is not a file",
            )?;
            require(
                read_bounded(&self.owner, 1024)? == self.owner_bytes,
                "unrecognized existing ownership marker",
            )?;
            true
        } else {
            false
        };
        if self.path.try_exists()? {
            require(
                fs::metadata(&self.path)?.is_file(),
                "cache path is not a file",
            )?;
            require(
                marked || recognized(&read_bounded(&self.path, MAX_CACHE_BYTES)?),
                "refusing to replace unrecognized existing file at cache path",
            )?;
        }
        Ok(())
    }
    pub(crate) fn read(&self, source_hash: &[u8; 32]) -> Result<Option<Vec<u8>>> {
        self.check_ownership()?;
        if !self.path.try_exists()? {
            return Ok(None);
        }
        let bytes = read_bounded(&self.path, MAX_CACHE_BYTES)?;
        if !recognized(&bytes) || bytes[8..40] != source_hash[..] {
            return Ok(None);
        }
        if !self.owner.try_exists()? {
            atomic_write(&self.owner, &self.owner_bytes)?;
        }
        Ok(Some(bytes[72..].to_vec()))
    }
    pub(crate) fn write(&self, source_hash: &[u8; 32], payload: &[u8]) -> Result<()> {
        require(
            payload.len() as u64 <= MAX_CACHE_BYTES - 72,
            "generated cache exceeds size limit",
        )?;
        self.check_ownership()?;
        if !self.owner.try_exists()? {
            atomic_write(&self.owner, &self.owner_bytes)?;
        }
        let mut bytes = Vec::with_capacity(72 + payload.len());
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(source_hash);
        bytes.extend_from_slice(&digest(payload));
        bytes.extend_from_slice(payload);
        atomic_write(&self.path, &bytes)
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
}
fn recognized(bytes: &[u8]) -> bool {
    bytes.len() >= 72 && &bytes[..8] == MAGIC && digest(&bytes[72..]) == bytes[40..72]
}
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let temporary = suffix(
        path,
        &format!(
            ".partial-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ),
    );
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let result = (|| -> Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unrelated_files_and_aliases_are_preserved() {
        let root = std::env::temp_dir().join(format!(
            "motion-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let source = root.join("source");
        fs::create_dir(&source).unwrap();
        let input = source.join("input.bin");
        fs::write(&input, b"valuable").unwrap();
        assert!(
            CacheLocation::checked(
                &input,
                std::slice::from_ref(&input),
                std::slice::from_ref(&source)
            )
            .is_err()
        );
        let alias = root.join("alias");
        fs::hard_link(&input, &alias).unwrap();
        assert!(CacheLocation::checked(&alias, std::slice::from_ref(&input), &[]).is_err());
        let unrelated = root.join("unrelated");
        fs::write(&unrelated, b"RMOT192A").unwrap();
        assert!(CacheLocation::checked(&unrelated, &[], &[]).is_err());
        assert_eq!(fs::read(&input).unwrap(), b"valuable");
        assert_eq!(fs::read(&unrelated).unwrap(), b"RMOT192A");
        let cache = CacheLocation::checked(
            root.join("profile"),
            std::slice::from_ref(&input),
            std::slice::from_ref(&source),
        )
        .unwrap();
        cache.write(&[1; 32], b"test").unwrap();
        assert_eq!(cache.read(&[1; 32]).unwrap(), Some(b"test".to_vec()));
        fs::write(cache.path(), b"corrupt owned header").unwrap();
        assert!(cache.read(&[1; 32]).unwrap().is_none());
        cache.write(&[1; 32], b"test").unwrap();
        assert!(cache.read(&[2; 32]).unwrap().is_none());
        // This directory was exclusively created by this test and contains only its fixtures.
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn components_are_not_string_prefixes() {
        assert!(!component_ancestry(
            Path::new("/assets2/file"),
            Path::new("/assets")
        ));
    }
    #[cfg(windows)]
    #[test]
    fn windows_components_allow_other_drives_and_compare_case() {
        assert!(!component_ancestry(
            Path::new("D:/cache/pose"),
            Path::new("C:/assets")
        ));
        assert!(component_ancestry(
            Path::new("C:/ASSETS/clip"),
            Path::new("c:/assets")
        ));
        assert!(!component_ancestry(
            Path::new("C:/assets2/clip"),
            Path::new("C:/assets")
        ));
    }
    #[test]
    fn marker_and_post_initialization_aliases_are_rejected() {
        let root = std::env::temp_dir().join(format!(
            "motion-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let source = root.join("source.bin");
        fs::write(&source, b"original bytes").unwrap();
        let path = root.join("derived");
        let marker = suffix(&path, ".owner");
        fs::hard_link(&source, &marker).unwrap();
        assert!(CacheLocation::checked(&path, std::slice::from_ref(&source), &[]).is_err());
        assert_eq!(fs::read(&source).unwrap(), b"original bytes");
        fs::remove_file(&marker).unwrap();
        let cache = CacheLocation::checked(&path, std::slice::from_ref(&source), &[]).unwrap();
        fs::hard_link(&source, &path).unwrap();
        assert!(cache.write(&[1; 32], b"new").is_err());
        assert_eq!(fs::read(&source).unwrap(), b"original bytes");
        fs::remove_file(&path).unwrap();
        cache.write(&[1; 32], b"owned").unwrap();
        fs::remove_file(&marker).unwrap();
        fs::hard_link(&path, &marker).unwrap();
        assert!(CacheLocation::checked(&path, &[], &[]).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
