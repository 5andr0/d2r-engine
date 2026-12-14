//! Offline NGDP/TACT pool. Exact hashes are checked; encrypted chunks fail explicitly.
use crate::{
    Error, Result, require,
    source::{AssetBytes, AssetSource, resource_path},
};
use md5::{Digest, Md5};
use std::{
    collections::BTreeMap,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
pub type Hash = [u8; 16];
pub fn md5(bytes: &[u8]) -> Hash {
    Md5::digest(bytes).into()
}
pub fn hex(hash: &Hash) -> String {
    hash.iter().map(|v| format!("{v:02x}")).collect()
}
pub fn parse_hash(s: &str) -> Result<Hash> {
    require(
        s.len() == 32 && s.is_ascii(),
        "TACT hash must be 32 hex characters",
    )?;
    let mut h = [0; 16];
    for (i, v) in h.iter_mut().enumerate() {
        *v = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16)
            .map_err(|_| Error("Invalid TACT hash".into()))?;
    }
    Ok(h)
}
fn slice(bytes: &[u8], at: usize, len: usize) -> Result<&[u8]> {
    bytes
        .get(
            at..at
                .checked_add(len)
                .ok_or_else(|| Error("Pool offset overflow".into()))?,
        )
        .ok_or_else(|| Error("Truncated pool field".into()))
}
fn be(bytes: &[u8], at: usize, len: usize) -> Result<u64> {
    require(len <= 8, "Oversized integer")?;
    Ok(slice(bytes, at, len)?
        .iter()
        .fold(0, |v, b| (v << 8) | *b as u64))
}
fn read(path: &Path, max: u64) -> Result<Vec<u8>> {
    let f = std::fs::File::open(path).map_err(|e| Error(format!("{}: {e}", path.display())))?;
    require(
        f.metadata().map_err(|e| Error(e.to_string()))?.len() <= max,
        "Pool file byte limit",
    )?;
    let mut out = vec![];
    f.take(max + 1)
        .read_to_end(&mut out)
        .map_err(|e| Error(e.to_string()))?;
    require(out.len() as u64 <= max, "Pool file grew beyond byte limit")?;
    Ok(out)
}
pub fn decode_blte(raw: &[u8]) -> Result<Vec<u8>> {
    decode(raw, 0)
}
fn decode(raw: &[u8], depth: u32) -> Result<Vec<u8>> {
    require(depth <= 4, "BLTE recursion limit")?;
    require(
        raw.len() >= 9 && &raw[..4] == b"BLTE",
        "Not a supported BLTE blob",
    )?;
    let header = be(raw, 4, 4)? as usize;
    let mut out = vec![];
    let chunk = |part: &[u8], out: &mut Vec<u8>| -> Result<usize> {
        require(!part.is_empty(), "Empty BLTE chunk")?;
        let decoded = match part[0] {
            b'N' => part[1..].to_vec(),
            b'Z' => {
                let z = flate2::read::ZlibDecoder::new(&part[1..]);
                let mut b = vec![];
                z.take(128 * 1024 * 1024 + 1)
                    .read_to_end(&mut b)
                    .map_err(|e| Error(format!("BLTE zlib: {e}")))?;
                require(b.len() <= 128 * 1024 * 1024, "BLTE chunk exceeds 128MiB")?;
                b
            }
            b'F' => decode(&part[1..], depth + 1)?,
            b'E' => return Err(Error("Encrypted BLTE unsupported (no key guessing)".into())),
            mode => return Err(Error(format!("Unsupported BLTE mode {mode}"))),
        };
        require(
            decoded.len() <= 512 * 1024 * 1024 - out.len(),
            "BLTE expansion exceeds 512MiB",
        )?;
        let len = decoded.len();
        out.extend_from_slice(&decoded);
        Ok(len)
    };
    if header == 0 {
        chunk(&raw[8..], &mut out)?;
        return Ok(out);
    }
    require(
        raw.len() >= 12 && raw[8] == 15,
        "Unsupported BLTE chunk-table flags",
    )?;
    let count = be(raw, 9, 3)? as usize;
    require(
        count > 0 && count <= 100000 && header == 12 + count * 24 && header <= raw.len(),
        "Invalid BLTE chunk table",
    )?;
    let mut data = header;
    for i in 0..count {
        let entry = 12 + i * 24;
        let compressed = be(raw, entry, 4)? as usize;
        let expanded = be(raw, entry + 4, 4)? as usize;
        let part = slice(raw, data, compressed)?;
        require(
            md5(part).as_slice() == slice(raw, entry + 8, 16)?,
            "BLTE compressed chunk MD5 mismatch",
        )?;
        require(
            chunk(part, &mut out)? == expanded,
            "BLTE decoded chunk length mismatch",
        )?;
        data += compressed;
    }
    require(data == raw.len(), "Trailing BLTE data")?;
    Ok(out)
}
fn config(bytes: &[u8]) -> Result<BTreeMap<String, Vec<String>>> {
    let text = std::str::from_utf8(bytes).map_err(|_| Error("Non-text pool config".into()))?;
    let mut out = BTreeMap::new();
    for line in text.lines() {
        if line.trim_start().starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            if !key.is_empty() {
                out.insert(
                    key.into(),
                    value.split_whitespace().map(String::from).collect(),
                );
            }
        }
    }
    Ok(out)
}
pub struct Pool {
    path: PathBuf,
    pub build_hash: Hash,
    pub cdn_hash: Hash,
    build: BTreeMap<String, Vec<String>>,
    archives: Vec<String>,
    encoding: Option<BTreeMap<Hash, Hash>>,
    root: Option<BTreeMap<String, Hash>>,
}
impl Pool {
    /// Explicit config hashes avoid silently picking a different installed build.
    pub fn new(path: impl AsRef<Path>, build_hash: &str, cdn_hash: &str) -> Result<Self> {
        let path = path
            .as_ref()
            .canonicalize()
            .map_err(|e| Error(e.to_string()))?;
        require(
            path.join("config").is_dir() && path.join("data").is_dir(),
            "Expected raw CDN pool config/ and data/",
        )?;
        let build_hash = parse_hash(build_hash)?;
        let cdn_hash = parse_hash(cdn_hash)?;
        let checked = |h: &Hash| -> Result<BTreeMap<String, Vec<String>>> {
            let bytes = read(&Self::blob_at(&path, "config", h, ""), 1024 * 1024)?;
            require(md5(&bytes) == *h, "Config content-key mismatch")?;
            config(&bytes)
        };
        let build = checked(&build_hash)?;
        let cdn = checked(&cdn_hash)?;
        require(
            build.contains_key("root") && build.contains_key("encoding"),
            "Selected config lacks root/encoding",
        )?;
        let archives = cdn
            .get("archives")
            .ok_or_else(|| Error("Selected CDN config lacks archives".into()))?
            .clone();
        for h in &archives {
            parse_hash(h)?;
        }
        Ok(Self {
            path,
            build_hash,
            cdn_hash,
            build,
            archives,
            encoding: None,
            root: None,
        })
    }
    fn blob_at(root: &Path, kind: &str, key: &Hash, suffix: &str) -> PathBuf {
        let h = hex(key);
        root.join(kind)
            .join(&h[..2])
            .join(&h[2..4])
            .join(format!("{h}{suffix}"))
    }
    fn blob(&self, key: &Hash, suffix: &str) -> PathBuf {
        Self::blob_at(&self.path, "data", key, suffix)
    }
    pub fn read_encoded(&self, key: &Hash) -> Result<Vec<u8>> {
        let loose = self.blob(key, "");
        if loose.is_file() {
            return read(&loose, 512 * 1024 * 1024);
        }
        for archive in &self.archives {
            let archive = parse_hash(archive)?;
            let index = self.blob(&archive, ".index");
            if !index.is_file() {
                continue;
            }
            let bytes = read(&index, 64 * 1024 * 1024)?;
            require(bytes.len() >= 28, "Truncated archive index")?;
            let foot = bytes.len() - 28;
            let block = bytes[foot + 11] as usize * 1024;
            let ob = bytes[foot + 12] as usize;
            let sb = bytes[foot + 13] as usize;
            let kb = bytes[foot + 14] as usize;
            let count =
                u32::from_le_bytes(slice(&bytes, foot + 16, 4)?.try_into().unwrap()) as usize;
            require(
                block > 0
                    && ob > 0
                    && ob <= 8
                    && sb > 0
                    && sb <= 8
                    && kb == 16
                    && count <= 10_000_000,
                "Unsupported archive index layout/count",
            )?;
            let entry = kb + sb + ob;
            let per = block / entry;
            require(per > 0, "Bad archive entry stride")?;
            let mut seen = 0;
            let mut page = 0;
            while seen < count {
                require(page < bytes.len() / block + 1, "Truncated archive entries")?;
                for i in 0..per {
                    if seen == count {
                        break;
                    }
                    let at = page * block + i * entry;
                    require(at + entry <= foot, "Archive entry overlaps footer")?;
                    let found = slice(&bytes, at, 16)?;
                    if found.iter().all(|v| *v == 0) {
                        continue;
                    }
                    seen += 1;
                    if found != key {
                        continue;
                    }
                    let size = be(&bytes, at + kb, sb)?;
                    let offset = be(&bytes, at + kb + sb, ob)?;
                    let file = self.blob(&archive, "");
                    let mut file = std::fs::File::open(file).map_err(|_| {
                        Error(
                            "Archive index exists but raw archive absent; no network fallback"
                                .into(),
                        )
                    })?;
                    let len = file.metadata().map_err(|e| Error(e.to_string()))?.len();
                    require(
                        offset <= len && size <= len - offset && size <= 512 * 1024 * 1024,
                        "Invalid archive range",
                    )?;
                    file.seek(SeekFrom::Start(offset))
                        .map_err(|e| Error(e.to_string()))?;
                    let mut out = vec![0; size as usize];
                    file.read_exact(&mut out)
                        .map_err(|e| Error(e.to_string()))?;
                    return Ok(out);
                }
                page += 1;
            }
        }
        Err(Error(format!(
            "EKey {} missing from offline pool; no network fallback",
            hex(key)
        )))
    }
    fn load_encoding(&mut self) -> Result<()> {
        if self.encoding.is_some() {
            return Ok(());
        }
        let config = self
            .build
            .get("encoding")
            .ok_or_else(|| Error("Missing encoding config".into()))?;
        require(config.len() >= 2, "Build config lacks encoding EKey")?;
        let bytes = decode_blte(&self.read_encoded(&parse_hash(&config[1])?)?)?;
        require(
            md5(&bytes) == parse_hash(&config[0])?,
            "Encoding manifest CKey mismatch",
        )?;
        require(
            bytes.len() >= 22 && &bytes[..2] == b"EN" && bytes[3] == 16 && bytes[4] == 16,
            "Unsupported encoding magic/hash lengths",
        )?;
        let page_size = be(&bytes, 5, 2)? as usize * 1024;
        let pages = be(&bytes, 9, 4)? as usize;
        let espec = be(&bytes, 18, 4)? as usize;
        require(
            (1024..=1024 * 1024).contains(&page_size) && pages <= 1_000_000,
            "Invalid encoding pages",
        )?;
        let at = 22 + espec + pages * 32;
        slice(&bytes, at, pages * page_size)?;
        let mut map = BTreeMap::new();
        for page in 0..pages {
            let mut p = at + page * page_size;
            let end = p + page_size;
            while p < end && bytes[p] != 0 {
                let keys = bytes[p] as usize;
                p += 1;
                require(
                    keys <= 64 && p + 5 + 16 + keys * 16 <= end,
                    "Invalid encoding entry",
                )?;
                p += 5;
                let ck = slice(&bytes, p, 16)?.try_into().unwrap();
                p += 16;
                let ek = slice(&bytes, p, 16)?.try_into().unwrap();
                p += keys * 16;
                map.insert(ck, ek);
            }
        }
        self.encoding = Some(map);
        Ok(())
    }
    pub fn content(&mut self, key: &Hash) -> Result<Vec<u8>> {
        self.load_encoding()?;
        let ek = *self
            .encoding
            .as_ref()
            .unwrap()
            .get(key)
            .ok_or_else(|| Error("Content key missing from encoding map".into()))?;
        let bytes = decode_blte(&self.read_encoded(&ek)?)?;
        require(md5(&bytes) == *key, "Decoded file CKey mismatch")?;
        Ok(bytes)
    }
    fn load_root(&mut self) -> Result<()> {
        if self.root.is_some() {
            return Ok(());
        }
        let key = self
            .build
            .get("root")
            .and_then(|v| v.first())
            .ok_or_else(|| Error("Root CKey missing".into()))?
            .clone();
        let bytes = self.content(&parse_hash(&key)?)?;
        require(
            bytes.len() < 128 * 1024 * 1024
                && !bytes.starts_with(b"TSFM")
                && !bytes.starts_with(b"MNDX"),
            "Unsupported non-text root format",
        )?;
        let text =
            std::str::from_utf8(&bytes).map_err(|_| Error("Non-UTF8 root manifest".into()))?;
        let mut map = BTreeMap::new();
        for line in text.lines() {
            let mut fields = line.split('|');
            let Some(name) = fields.next() else {
                continue;
            };
            let Some(hash) = fields.next() else {
                continue;
            };
            if hash.len() != 32 {
                continue;
            }
            map.entry(name.replace('\\', "/").to_ascii_lowercase())
                .or_insert(parse_hash(hash)?);
        }
        require(!map.is_empty(), "Root has no supported text entries")?;
        self.root = Some(map);
        Ok(())
    }
}
impl AssetSource for Pool {
    fn read(&mut self, name: &str) -> Result<AssetBytes> {
        let relative = resource_path(name)?.to_string_lossy().replace('\\', "/");
        self.load_root()?;
        let normalized = name.replace('\\', "/").to_ascii_lowercase();
        let root = self.root.as_ref().unwrap();
        let key = root
            .get(&normalized)
            .or_else(|| root.get(&relative.to_ascii_lowercase()))
            .or_else(|| root.get(&format!("data:{}", relative.to_ascii_lowercase())))
            .ok_or_else(|| Error(format!("Path not in pinned root: {name}")))?;
        let key = *key;
        Ok(AssetBytes::new(relative, self.content(&key)?))
    }
}
