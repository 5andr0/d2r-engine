//! Physical Windows leases. On other platforms this fails explicitly: an
//! ordinary open file is not equivalent to the no-write/no-delete contract.
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::Arc,
};
use thiserror::Error;
#[derive(Debug, Error)]
pub enum Error {
    #[error("lease I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("lease contract: {0}")]
    Invalid(&'static str),
}
#[derive(Clone, Debug)]
pub struct VerifiedFile {
    inner: Arc<FileData>,
}
#[derive(Debug)]
struct FileData {
    file: File,
    path: PathBuf,
    bytes: u64,
    sha: [u8; 32],
}
#[derive(Clone, Debug)]
pub struct StoreLease {
    inner: Arc<StoreData>,
}
#[derive(Debug)]
struct StoreData {
    _file: File,
    path: PathBuf,
}
#[cfg(windows)]
fn open(path: &Path, directory: bool) -> Result<File, Error> {
    use std::os::windows::fs::OpenOptionsExt;
    let mut o = std::fs::OpenOptions::new();
    if directory {
        o.access_mode(0x80).share_mode(3).custom_flags(0x02000000);
    } else {
        o.read(true).share_mode(1);
    }
    Ok(o.open(path)?)
}
#[cfg(not(windows))]
fn open(_: &Path, _: bool) -> Result<File, Error> {
    Err(Error::Invalid(
        "physical lease unsupported on this platform",
    ))
}
impl VerifiedFile {
    pub fn open(path: impl AsRef<Path>, bytes: u64, sha: [u8; 32]) -> Result<Self, Error> {
        let path = path.as_ref().canonicalize()?;
        let mut file = open(&path, false)?;
        if !file.metadata()?.is_file() || file.metadata()?.len() != bytes {
            return Err(Error::Invalid("source size/type"));
        }
        let mut hash = Sha256::new();
        let mut buf = [0; 65536];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        let actual: [u8; 32] = hash.finalize().into();
        if actual != sha {
            return Err(Error::Invalid("source SHA"));
        }
        file.seek(SeekFrom::Start(0))?;
        Ok(Self {
            inner: Arc::new(FileData {
                file,
                path,
                bytes,
                sha,
            }),
        })
    }
    pub fn path(&self) -> &Path {
        &self.inner.path
    }
    pub fn len(&self) -> u64 {
        self.inner.bytes
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn sha256(&self) -> [u8; 32] {
        self.inner.sha
    }
    /// Cursor-free reads can run on different threads. The file's write/delete
    /// exclusion survives until the last lease clone is released.
    pub fn read_exact_at(&self, offset: u64, mut out: &mut [u8]) -> Result<(), Error> {
        if offset
            .checked_add(out.len() as u64)
            .is_none_or(|end| end > self.len())
        {
            return Err(Error::Invalid("read range"));
        }
        let mut at = offset;
        while !out.is_empty() {
            #[cfg(windows)]
            let n = {
                use std::os::windows::fs::FileExt;
                self.inner.file.seek_read(out, at)?
            };
            #[cfg(not(windows))]
            let n = {
                let _ = at;
                return Err(Error::Invalid("physical lease unsupported"));
                #[allow(unreachable_code)]
                0usize
            };
            if n == 0 {
                return Err(Error::Invalid("short leased read"));
            }
            at += n as u64;
            out = &mut out[n..];
        }
        Ok(())
    }
    pub fn reader(&self) -> LeaseReader {
        LeaseReader {
            lease: self.clone(),
            position: 0,
        }
    }
}
impl StoreLease {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        let path = path.as_ref().canonicalize()?;
        let file = open(&path, true)?;
        if !file.metadata()?.is_dir() {
            return Err(Error::Invalid("store is not directory"));
        }
        Ok(Self {
            inner: Arc::new(StoreData { _file: file, path }),
        })
    }
    pub fn path(&self) -> &Path {
        &self.inner.path
    }
    pub fn asset_path(&self, id: [u8; 32]) -> PathBuf {
        let hex: String = id.iter().map(|b| format!("{b:02x}")).collect();
        self.path()
            .join("assets")
            .join(&hex[..2])
            .join(format!("{hex}.bin"))
    }
}
pub struct LeaseReader {
    lease: VerifiedFile,
    position: u64,
}
impl Read for LeaseReader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let n = out
            .len()
            .min(self.lease.len().saturating_sub(self.position) as usize);
        self.lease
            .read_exact_at(self.position, &mut out[..n])
            .map_err(std::io::Error::other)?;
        self.position += n as u64;
        Ok(n)
    }
}
impl Seek for LeaseReader {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let next = match pos {
            SeekFrom::Start(n) => i128::from(n),
            SeekFrom::Current(n) => i128::from(self.position) + i128::from(n),
            SeekFrom::End(n) => i128::from(self.lease.len()) + i128::from(n),
        };
        if next < 0 || next > u64::MAX as i128 {
            return Err(std::io::Error::other("seek range"));
        }
        self.position = next as u64;
        Ok(self.position)
    }
}
