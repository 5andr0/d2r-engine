//! loadperf Report 72: compact binary bundle + index store for small `prepared/` cache entries
//! .
//!
//! Consolidates the loose startup entry folders (`bank-base`, `grass-wgsl`,
//! `resolve-wgsl`, `standard-spirv`, `prep-lift-terrain-cs`, and
//! `prep-dxil-terrain-cs`) into two binary files under `<prepared_dir>`:
//! - `entries1204.bin`: append-only Zstd-5 compressed records with a per-record CRC32 field.
//! - `entries1204.idx`: atomically replaced binary index with a full-file CRC32 trailer and crash
//!   recovery from `entries1204.bin` whenever the index is missing, malformed, or behind the data file.
//!
//! The writers still compute and store both
//! CRC32 fields, but loads never recompute them and Zstd frame checksums are not verified
//! (`ContentChecksum::None`). Loads check structure only: magics, lengths, bounds, the record header
//! against its index record (stored metadata, no hash), Zstd decode errors and the record layout.
//! A damaged payload that still decodes is accepted (accepted risk).
//!
//! Rollback switch: `D2R_PREPARED_BUNDLE=0` disables writing/reading the bundle and restores
//! loose per-entry folders on disk.

use crate::{Error, Result};
use flate2::Crc;
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use structured_zstd::decoding::{ContentChecksum, StreamingDecoder};
use structured_zstd::encoding::{CompressionLevel, compress_slice_to_vec};

pub const ENV_BUNDLE: &str = "D2R_PREPARED_BUNDLE";
pub const BIN_FILE: &str = "entries1204.bin";
pub const IDX_FILE: &str = "entries1204.idx";
/// Entries whose total output bytes stay at or below this cap go into `entries1204.bin`.
/// Multi-hundred-MiB streamed entries (e.g. `cast`) stay on their streamed directory path.
pub const MAX_BUNDLE_ENTRY_BYTES: u64 = 16 * 1024 * 1024;

const BIN_MAGIC: &[u8; 8] = b"D2PBN01\0";
const IDX_MAGIC: &[u8; 8] = b"D2PIX01\0";
const ZSTD_LEVEL: i32 = 5;

thread_local! {
    static THREAD_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Test helper: override `enabled()` on the calling thread (`Some(true/false)`, or `None` to clear).
pub fn set_thread_override_for_test(on: Option<bool>) {
    THREAD_OVERRIDE.with(|c| c.set(on));
}

/// Whether the compact `prepared/` binary bundle is active (`D2R_PREPARED_BUNDLE=0` disables it).
pub fn enabled() -> bool {
    if let Some(v) = THREAD_OVERRIDE.with(|c| c.get()) {
        return v;
    }
    #[cfg(test)]
    {
        // Legacy `prepared.rs` unit tests inspect loose entry folders directly; bundle unit tests
        // opt in via `set_thread_override_for_test(Some(true))`.
        false
    }
    #[cfg(not(test))]
    {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| std::env::var(ENV_BUNDLE).map_or(true, |v| v.trim() != "0"))
    }
}

#[derive(Clone, Debug)]
struct IndexRec {
    offset: u64,
    comp_len: u32,
    crc32: u32,
    mtime_secs: u64,
}

#[derive(Default)]
struct StoreState {
    bin_size: u64,
    entries: HashMap<String, IndexRec>,
}

struct BundleStore {
    root: PathBuf,
    state: Mutex<StoreState>,
}

fn stores() -> &'static Mutex<HashMap<PathBuf, Arc<BundleStore>>> {
    static MAP: OnceLock<Mutex<HashMap<PathBuf, Arc<BundleStore>>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn store_for(root: &Path) -> Arc<BundleStore> {
    let key = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut map = stores().lock().unwrap_or_else(|p| p.into_inner());
    map.entry(key)
        .or_insert_with(|| {
            Arc::new(BundleStore {
                root: root.to_path_buf(),
                state: Mutex::new(StoreState::default()),
            })
        })
        .clone()
}

fn crc32_of(bytes: &[u8]) -> u32 {
    let mut c = Crc::new();
    c.update(bytes);
    c.sum()
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn read_u32(b: &[u8], at: &mut usize) -> Option<u32> {
    let end = at.checked_add(4)?;
    let v = u32::from_le_bytes(b.get(*at..end)?.try_into().ok()?);
    *at = end;
    Some(v)
}

fn read_u64(b: &[u8], at: &mut usize) -> Option<u64> {
    let end = at.checked_add(8)?;
    let v = u64::from_le_bytes(b.get(*at..end)?.try_into().ok()?);
    *at = end;
    Some(v)
}

fn read_bytes<'a>(b: &'a [u8], at: &mut usize) -> Option<&'a [u8]> {
    let len = read_u32(b, at)? as usize;
    let end = at.checked_add(len)?;
    let slice = b.get(*at..end)?;
    *at = end;
    Some(slice)
}

fn encode_plain_record(key: &str, mtime_secs: u64, files: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let cap = 16
        + key.len()
        + files
            .iter()
            .map(|(k, v)| 8 + k.len() + v.len())
            .sum::<usize>();
    let mut out = Vec::with_capacity(cap);
    out.extend_from_slice(&(key.len() as u32).to_le_bytes());
    out.extend_from_slice(key.as_bytes());
    out.extend_from_slice(&mtime_secs.to_le_bytes());
    out.extend_from_slice(&(files.len() as u32).to_le_bytes());
    for (name, data) in files {
        out.extend_from_slice(&(name.len() as u32).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(data);
    }
    out
}

fn decode_plain_record(plain: &[u8]) -> Option<(String, u64, BTreeMap<String, Vec<u8>>)> {
    let mut at = 0usize;
    let key = std::str::from_utf8(read_bytes(plain, &mut at)?).ok()?.to_owned();
    let mtime_secs = read_u64(plain, &mut at)?;
    let count = read_u32(plain, &mut at)? as usize;
    let mut files = BTreeMap::new();
    for _ in 0..count {
        let name = std::str::from_utf8(read_bytes(plain, &mut at)?).ok()?.to_owned();
        let data = read_bytes(plain, &mut at)?.to_vec();
        files.insert(name, data);
    }
    if at != plain.len() {
        return None;
    }
    Some((key, mtime_secs, files))
}

fn parse_index(bytes: &[u8]) -> Option<(u64, HashMap<String, IndexRec>)> {
    if bytes.len() < 8 + 8 + 4 + 4 || &bytes[..8] != IDX_MAGIC {
        return None;
    }
    // The trailing CRC32 is written at store time and is not recomputed on load.
    let body = &bytes[..bytes.len() - 4];
    let mut at = 8usize;
    let bin_size = read_u64(body, &mut at)?;
    let count = read_u32(body, &mut at)? as usize;
    let mut entries = HashMap::with_capacity(count);
    for _ in 0..count {
        let key = std::str::from_utf8(read_bytes(body, &mut at)?).ok()?.to_owned();
        let offset = read_u64(body, &mut at)?;
        let comp_len = read_u32(body, &mut at)?;
        let crc32 = read_u32(body, &mut at)?;
        let mtime_secs = read_u64(body, &mut at)?;
        entries.insert(
            key,
            IndexRec {
                offset,
                comp_len,
                crc32,
                mtime_secs,
            },
        );
    }
    if at != body.len() {
        return None;
    }
    Some((bin_size, entries))
}

fn encode_index(bin_size: u64, entries: &HashMap<String, IndexRec>) -> Vec<u8> {
    let mut keys: Vec<&String> = entries.keys().collect();
    keys.sort();
    let mut out = Vec::with_capacity(32 + entries.len() * 64);
    out.extend_from_slice(IDX_MAGIC);
    out.extend_from_slice(&bin_size.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for key in keys {
        let rec = &entries[key];
        out.extend_from_slice(&(key.len() as u32).to_le_bytes());
        out.extend_from_slice(key.as_bytes());
        out.extend_from_slice(&rec.offset.to_le_bytes());
        out.extend_from_slice(&rec.comp_len.to_le_bytes());
        out.extend_from_slice(&rec.crc32.to_le_bytes());
        out.extend_from_slice(&rec.mtime_secs.to_le_bytes());
    }
    let crc = crc32_of(&out);
    out.extend_from_slice(&crc.to_le_bytes());
    out
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    static SERIAL: AtomicU32 = AtomicU32::new(0);
    let n = SERIAL.fetch_add(1, Ordering::Relaxed);
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| Error(format!("{}: {e}", parent.display())))?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("entries1204.idx");
    let tmp = parent.join(format!(".{name}.{}-{n}.tmp", std::process::id()));
    fs::write(&tmp, bytes).map_err(|e| Error(format!("{}: {e}", tmp.display())))?;
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(path);
        if let Err(e) = fs::rename(&tmp, path) {
            let _ = fs::remove_file(&tmp);
            return Err(Error(format!("{}: {e}", path.display())));
        }
    }
    Ok(())
}

/// Scans `entries1204.bin` starting at `start_offset` (at least 8), updating `entries` for every
/// structurally valid record (in-bounds length, Zstd decode, record layout; deps 1209: no CRC
/// recomputation) and returning the byte offset immediately after the last valid record.
fn scan_bin_tail(bin_path: &Path, start_offset: u64, entries: &mut HashMap<String, IndexRec>) -> u64 {
    let Ok(mut f) = File::open(bin_path) else {
        return 0;
    };
    let Ok(file_len) = f.metadata().map(|m| m.len()) else {
        return 0;
    };
    if file_len < 8 {
        return 0;
    }
    let mut magic = [0u8; 8];
    if f.read_exact(&mut magic).is_err() || &magic != BIN_MAGIC {
        return 0;
    }
    let mut pos = start_offset.max(8);
    if pos > file_len || f.seek(SeekFrom::Start(pos)).is_err() {
        return 0;
    }
    let mut hdr = [0u8; 8];
    while pos + 8 <= file_len {
        if f.read_exact(&mut hdr).is_err() {
            break;
        }
        let comp_len = u32::from_le_bytes(hdr[0..4].try_into().unwrap());
        let crc32 = u32::from_le_bytes(hdr[4..8].try_into().unwrap());
        let Some(next) = pos.checked_add(8).and_then(|p| p.checked_add(comp_len as u64)) else {
            break;
        };
        if next > file_len || comp_len == 0 {
            break;
        }
        let mut comp = vec![0u8; comp_len as usize];
        if f.read_exact(&mut comp).is_err() {
            break;
        }
        let mut plain = Vec::new();
        // A panic in the decoder (corrupt record) ends the index scan like a decode error (root 1209: no crash).
        let decoded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut frames = StreamingDecoder::new(comp.as_slice());
            // No frame checksum verification on load.
            frames.decoder_mut().set_content_checksum(ContentChecksum::None);
            frames.read_to_end(&mut plain).map(drop)
        }));
        if !matches!(decoded, Ok(Ok(()))) {
            if decoded.is_err() {
                eprintln!("prepared_bundle: zstd decoder panicked on a record; index scan stops there");
            }
            break;
        }
        let Some((key, mtime_secs, _)) = decode_plain_record(&plain) else {
            break;
        };
        entries.insert(
            key,
            IndexRec {
                offset: pos,
                comp_len,
                crc32,
                mtime_secs,
            },
        );
        pos = next;
    }
    pos
}

impl BundleStore {
    fn bin_path(&self) -> PathBuf {
        self.root.join(BIN_FILE)
    }
    fn idx_path(&self) -> PathBuf {
        self.root.join(IDX_FILE)
    }

    fn refresh(&self, st: &mut StoreState) {
        let bin_path = self.bin_path();
        let actual_len = fs::metadata(&bin_path).map(|m| m.len()).unwrap_or(0);
        if actual_len < 8 {
            st.bin_size = 0;
            st.entries.clear();
            return;
        }
        if st.bin_size == actual_len && !st.entries.is_empty() {
            return;
        }
        // Try reading `.idx` first (fast path, O(index size) with zero Zstd decompression).
        if let Ok(idx_bytes) = fs::read(self.idx_path()) {
            if let Some((idx_bin_size, mut idx_entries)) = parse_index(&idx_bytes) {
                if idx_bin_size == actual_len {
                    st.bin_size = actual_len;
                    st.entries = idx_entries;
                    return;
                }
                if idx_bin_size >= 8 && idx_bin_size < actual_len {
                    let valid_end = scan_bin_tail(&bin_path, idx_bin_size, &mut idx_entries);
                    st.bin_size = valid_end;
                    st.entries = idx_entries;
                    return;
                }
            }
        }
        // Crash recovery: rebuild index from `entries1204.bin`.
        let mut rebuilt = HashMap::new();
        let valid_end = scan_bin_tail(&bin_path, 8, &mut rebuilt);
        st.bin_size = valid_end;
        st.entries = rebuilt;
    }

    fn list_prefix(&self, prefix: &str) -> Vec<(String, u64)> {
        let mut st = self.state.lock().unwrap_or_else(|p| p.into_inner());
        self.refresh(&mut st);
        let mut out: Vec<(String, u64)> = st
            .entries
            .iter()
            .filter(|(k, _)| k.starts_with(prefix))
            .map(|(k, r)| (k.clone(), r.mtime_secs))
            .collect();
        out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        out
    }

    fn get_files(&self, key: &str) -> Option<BTreeMap<String, Vec<u8>>> {
        let rec = {
            let mut st = self.state.lock().unwrap_or_else(|p| p.into_inner());
            self.refresh(&mut st);
            st.entries.get(key).cloned()?
        };
        let mut f = File::open(self.bin_path()).ok()?;
        f.seek(SeekFrom::Start(rec.offset)).ok()?;
        let mut hdr = [0u8; 8];
        f.read_exact(&mut hdr).ok()?;
        let comp_len = u32::from_le_bytes(hdr[0..4].try_into().unwrap());
        let crc32 = u32::from_le_bytes(hdr[4..8].try_into().unwrap());
        // Stored-metadata compare only (header vs index record); no checksum is computed.
        if comp_len != rec.comp_len || crc32 != rec.crc32 {
            return None;
        }
        let mut comp = vec![0u8; comp_len as usize];
        f.read_exact(&mut comp).ok()?;
        let mut plain = Vec::new();
        let decoded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut frames = StreamingDecoder::new(comp.as_slice());
            // No frame checksum verification on load.
            frames.decoder_mut().set_content_checksum(ContentChecksum::None);
            frames.read_to_end(&mut plain).map(drop)
        }));
        if decoded.is_err() {
            eprintln!("prepared_bundle: zstd decoder panicked on the record of {key}; treated as a miss");
        }
        decoded.ok()?.ok()?;
        let (got_key, _, files) = decode_plain_record(&plain)?;
        if got_key != key {
            return None;
        }
        Some(files)
    }

    fn put_files(&self, key: &str, files: &BTreeMap<String, Vec<u8>>) -> Result<()> {
        let mtime_secs = now_secs();
        let plain = encode_plain_record(key, mtime_secs, files);
        // An encoder panic skips this cache write (the caller keeps the in-memory entry; the next start converts
        // again) instead of taking the client down (root 1209).
        let Ok(comp) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| compress_slice_to_vec(&plain, CompressionLevel::from_level(ZSTD_LEVEL)))) else {
            eprintln!("prepared_bundle: zstd encoder panicked on {key}; cache write skipped");
            return Ok(());
        };
        let comp_len = u32::try_from(comp.len())
            .map_err(|_| Error(format!("prepared_bundle record too large: {key}")))?;
        let crc32 = crc32_of(&comp);

        let mut st = self.state.lock().unwrap_or_else(|p| p.into_inner());
        self.refresh(&mut st);
        fs::create_dir_all(&self.root)
            .map_err(|e| Error(format!("{}: {e}", self.root.display())))?;
        let bin_path = self.bin_path();
        let mut f = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(&bin_path)
            .map_err(|e| Error(format!("{}: {e}", bin_path.display())))?;
        let file_len = f
            .metadata()
            .map_err(|e| Error(format!("{}: {e}", bin_path.display())))?
            .len();
        let offset = if file_len < 8 || st.bin_size < 8 {
            f.set_len(0)
                .map_err(|e| Error(format!("{}: {e}", bin_path.display())))?;
            f.seek(SeekFrom::Start(0))
                .map_err(|e| Error(format!("{}: {e}", bin_path.display())))?;
            f.write_all(BIN_MAGIC)
                .map_err(|e| Error(format!("{}: {e}", bin_path.display())))?;
            st.entries.clear();
            8u64
        } else {
            // Truncate any corrupt partial trailing bytes past `st.bin_size` before appending.
            if file_len != st.bin_size {
                f.set_len(st.bin_size)
                    .map_err(|e| Error(format!("{}: {e}", bin_path.display())))?;
            }
            f.seek(SeekFrom::Start(st.bin_size))
                .map_err(|e| Error(format!("{}: {e}", bin_path.display())))?;
            st.bin_size
        };
        f.write_all(&comp_len.to_le_bytes())
            .map_err(|e| Error(format!("{}: {e}", bin_path.display())))?;
        f.write_all(&crc32.to_le_bytes())
            .map_err(|e| Error(format!("{}: {e}", bin_path.display())))?;
        f.write_all(&comp)
            .map_err(|e| Error(format!("{}: {e}", bin_path.display())))?;
        f.flush()
            .map_err(|e| Error(format!("{}: {e}", bin_path.display())))?;
        let new_size = offset + 8 + comp_len as u64;
        st.bin_size = new_size;
        st.entries.insert(
            key.to_owned(),
            IndexRec {
                offset,
                comp_len,
                crc32,
                mtime_secs,
            },
        );
        let idx_bytes = encode_index(st.bin_size, &st.entries);
        write_atomic(&self.idx_path(), &idx_bytes)?;
        Ok(())
    }

    fn put_entry_file(&self, key: &str, name: &str, bytes: Vec<u8>) -> Result<()> {
        let mut files = self.get_files(key).unwrap_or_default();
        files.insert(name.to_owned(), bytes);
        self.put_files(key, &files)
    }
}

/// Lists all bundled entry keys under `root` starting with `prefix`, newest first (`(key, mtime_secs)`).
pub fn list_prefix(root: &Path, prefix: &str) -> Vec<(String, u64)> {
    store_for(root).list_prefix(prefix)
}

/// Reads all files of bundled entry `key` under `root`. Returns `None` on miss or structure failure
/// (no checksum is recomputed on load, deps 1209).
pub fn get_files(root: &Path, key: &str) -> Option<BTreeMap<String, Vec<u8>>> {
    store_for(root).get_files(key)
}

/// Stores `files` under `key` in `<root>/entries1204.bin` + `<root>/entries1204.idx`.
pub fn put_files(root: &Path, key: &str, files: &BTreeMap<String, Vec<u8>>) -> Result<()> {
    store_for(root).put_files(key, files)
}

/// Updates or adds a single file inside bundled entry `key` (appends updated record + replaces `.idx`).
pub fn put_entry_file(root: &Path, key: &str, name: &str, bytes: Vec<u8>) -> Result<()> {
    store_for(root).put_entry_file(key, name, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("d2r-prep-bundle-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn bundle_roundtrip_prefix_update_and_crash_recovery() {
        let root = tmp("roundtrip");
        let mut f1 = BTreeMap::new();
        f1.insert("ENTRY.json".into(), br#"{"kind":"demo"}"#.to_vec());
        f1.insert("shader.wgsl".into(), "fn main() {}\n".repeat(200).into_bytes());
        put_files(&root, "demo@0123456789abcdef/aaaaaaaaaaaaaaaa", &f1).unwrap();

        let mut f2 = BTreeMap::new();
        f2.insert("facts.json".into(), br#"{"key":"k"}"#.to_vec());
        f2.insert("terrain.dxil".into(), vec![0x42u8; 4096]);
        put_files(&root, "raw/prep-dxil-terrain-cs/1122334455667788", &f2).unwrap();

        // Only the two binary bundle files exist under root.
        let mut names: Vec<String> = fs::read_dir(&root)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, vec![BIN_FILE.to_string(), IDX_FILE.to_string()]);

        assert_eq!(get_files(&root, "demo@0123456789abcdef/aaaaaaaaaaaaaaaa"), Some(f1.clone()));
        assert_eq!(get_files(&root, "raw/prep-dxil-terrain-cs/1122334455667788"), Some(f2.clone()));
        assert_eq!(list_prefix(&root, "demo@0123456789abcdef/").len(), 1);

        // Single-file update appends cleanly and preserves existing files.
        put_entry_file(&root, "demo@0123456789abcdef/aaaaaaaaaaaaaaaa", "INPUT_KEYS.json", b"{}".to_vec()).unwrap();
        let got = get_files(&root, "demo@0123456789abcdef/aaaaaaaaaaaaaaaa").unwrap();
        assert_eq!(got.get("INPUT_KEYS.json").map(Vec::as_slice), Some(&b"{}"[..]));
        assert_eq!(got.get("shader.wgsl"), f1.get("shader.wgsl"));

        // Crash recovery: corrupt `.idx` and append garbage tail to `.bin` -> both records survive.
        fs::write(root.join(IDX_FILE), b"corrupt-index").unwrap();
        {
            let mut bin = OpenOptions::new().append(true).open(root.join(BIN_FILE)).unwrap();
            bin.write_all(&[0xFF, 0x00, 0x12, 0x34, 0x56]).unwrap();
        }
        // Drop cached handle so refresh reloads from disk.
        stores().lock().unwrap().clear();
        let recovered = get_files(&root, "demo@0123456789abcdef/aaaaaaaaaaaaaaaa").unwrap();
        assert_eq!(recovered.get("INPUT_KEYS.json").map(Vec::as_slice), Some(&b"{}"[..]));
        assert_eq!(get_files(&root, "raw/prep-dxil-terrain-cs/1122334455667788"), Some(f2));

        // A payload byte flipped inside `.bin` no longer fails a CRC32 check; the load must not
        // panic and returns either a structure error (None) or the decoded record.
        let mut bin = fs::read(root.join(BIN_FILE)).unwrap();
        bin[20] ^= 0xFF;
        fs::write(root.join(BIN_FILE), &bin).unwrap();
        stores().lock().unwrap().clear();
        let _ = get_files(&root, "demo@0123456789abcdef/aaaaaaaaaaaaaaaa");

        let _ = fs::remove_dir_all(&root);
    }

    /// Deterministic incompressible bytes, so the Zstd encoder stores them as raw literals.
    fn noise(len: usize) -> Vec<u8> {
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect()
    }

    /// Loads perform no hashing. Wrong stored CRC32 fields (record header, index record and index
    /// trailer) and a flipped payload byte still load; structure errors are still refused.
    #[test]
    fn loads_check_structure_only() {
        let root = tmp("structure");
        let key = "demo@1209/structure";
        let mut files = BTreeMap::new();
        files.insert("blob.bin".into(), noise(4096));
        put_files(&root, key, &files).unwrap();
        stores().lock().unwrap().clear();
        assert_eq!(get_files(&root, key), Some(files.clone()));

        // 1. A wrong index trailer CRC32 still parses (the trailer is not recomputed).
        let mut idx = fs::read(root.join(IDX_FILE)).unwrap();
        let n = idx.len();
        idx[n - 1] ^= 0xFF;
        assert!(parse_index(&idx).is_some(), "a wrong index trailer CRC32 must still parse");
        // A truncated index is still refused.
        assert!(parse_index(&idx[..n - 5]).is_none());
        assert!(parse_index(b"corrupt-index").is_none());

        // 1b. With the intact index on disk, a record header length that disagrees with its index record is a miss
        // (stored-metadata compare, no hash).
        let good_bin = fs::read(root.join(BIN_FILE)).unwrap();
        let mut bad_len = good_bin.clone();
        bad_len[8] ^= 0x01;
        fs::write(root.join(BIN_FILE), &bad_len).unwrap();
        stores().lock().unwrap().clear();
        assert_eq!(get_files(&root, key), None);
        fs::write(root.join(BIN_FILE), &good_bin).unwrap();

        // 2. A wrong record CRC32 field (header + rebuilt index) still loads: drop the index so the scan takes the
        // header field, which is never compared with a recomputed checksum.
        let mut bin = fs::read(root.join(BIN_FILE)).unwrap();
        bin[12] ^= 0xFF;
        fs::write(root.join(BIN_FILE), &bin).unwrap();
        fs::remove_file(root.join(IDX_FILE)).unwrap();
        stores().lock().unwrap().clear();
        assert_eq!(get_files(&root, key), Some(files.clone()), "a wrong stored record CRC32 must still load");

        // 3. A flipped payload byte inside the raw literals still loads, with the flipped content (no hash).
        let needle = &files["blob.bin"][1000..1032];
        let at = bin
            .windows(needle.len())
            .position(|w| w == needle)
            .expect("incompressible payload is stored as raw literals");
        bin[at + 8] ^= 0x5A;
        fs::write(root.join(BIN_FILE), &bin).unwrap();
        stores().lock().unwrap().clear();
        let mut want = files["blob.bin"].clone();
        want[1008] ^= 0x5A;
        let got = get_files(&root, key).expect("a flipped payload byte must still load");
        assert_eq!(got["blob.bin"], want);

        // 4. Structure errors are still refused by the recovery scan (no index on disk since step 2): an
        // out-of-bounds record length and a truncated record are both dropped.
        let mut huge_len = bin.clone();
        huge_len[8..12].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
        fs::write(root.join(BIN_FILE), &huge_len).unwrap();
        stores().lock().unwrap().clear();
        assert_eq!(get_files(&root, key), None);
        fs::write(root.join(BIN_FILE), &bin[..bin.len() - 3]).unwrap();
        stores().lock().unwrap().clear();
        assert_eq!(get_files(&root, key), None);
        assert!(list_prefix(&root, "demo@1209/").is_empty());

        let _ = fs::remove_dir_all(&root);
    }
}
