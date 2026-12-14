//! Model LOD selection: the installed table `data/hd/model_lod_desc.bin` and the original path resolver.
//!
//! STATIC (original model path resolver):
//! - The model path is hashed with 32-bit FNV-1a over its ASCII-lower-cased bytes and looked up by binary
//!   search in the table's groups (sorted by key).
//! - A path that already names a LOD (`..._lodN.model`, with `_lod` five bytes before the last `.`) is loaded
//!   as given, at LOD `N` (one hex digit).
//! - A path that is not in the table is loaded as given, with no LOD.
//! - Otherwise the wanted LOD is the caller's, or by default Character Detail's LOD, or Environment Detail's
//!   LOD when the group's class byte has any of the bits `0x33`; it is limited to 4.
//! - The resolver walks from the wanted LOD towards LOD0 and takes the first LOD whose availability bit
//!   (`1 << (lod + 1)`) is set, loading `<stem>_lod<N><ext>`. With none available, the path is loaded as given.
//!
//! DATA (installed table, sha256 7a3c1d6f...bb88b): 14,310 groups. The availability byte's popcount equals
//! the group's view count for every group.
use std::ops::Range;

pub const PATH: &str = "data/hd/model_lod_desc.bin";
pub const LOD_TAG: &str = "_lod";
/// Group class bits that make the default LOD follow Environment Detail.
pub const ENVIRONMENT_CLASS_BITS: u8 = 0x33;

/// 32-bit FNV-1a over ASCII-lower-cased bytes (the original's model path key).
pub fn key(path: &str) -> u32 {
    path.bytes().fold(0x811c_9dc5u32, |h, c| (h ^ c.to_ascii_lowercase() as u32).wrapping_mul(0x0100_0193))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    pub key: u32,
    /// Bit `lod + 1` set: `_lod<lod>` exists for this model.
    pub available: u8,
    pub view_count: u32,
    /// Class word; its low byte is tested against [`ENVIRONMENT_CLASS_BITS`].
    pub class: u32,
}

impl Group {
    pub fn has(&self, lod: u8) -> bool {
        lod < 7 && self.available & (1 << (lod + 1)) != 0
    }
    pub fn environment(&self) -> bool {
        (self.class as u8) & ENVIRONMENT_CLASS_BITS != 0
    }
}

#[derive(Clone, Debug)]
pub struct LodTable {
    pub groups: Vec<Group>,
}

const GROUP_BYTES: usize = 44;

fn u32_at(b: &[u8], o: usize) -> Result<u32, String> {
    b.get(o..o + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap())).ok_or_else(|| format!("{PATH}: truncated at {o}"))
}

fn section(b: &[u8], header: usize, stride: usize) -> Result<Range<usize>, String> {
    let count = u32_at(b, header)? as usize;
    let rel = u32_at(b, header + 4)? as i32 as i64;
    let start = header as i64 + 4 + rel;
    let end = start + (count * stride) as i64;
    if start < 0 || end as usize > b.len() {
        return Err(format!("{PATH}: section at {header} outside the file"));
    }
    Ok(start as usize..end as usize)
}

impl LodTable {
    /// Parse the installed table's group section.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let r = section(bytes, 0, GROUP_BYTES)?;
        section(bytes, 8, 12)?;
        section(bytes, 16, 32)?;
        let mut groups = Vec::with_capacity(r.len() / GROUP_BYTES);
        for o in r.step_by(GROUP_BYTES) {
            groups.push(Group {
                key: u32_at(bytes, o)?,
                available: bytes[o + 28],
                view_count: u32_at(bytes, o + 32)?,
                class: u32_at(bytes, o + 40)?,
            });
        }
        if !groups.windows(2).all(|w| w[0].key < w[1].key) {
            return Err(format!("{PATH}: group keys are not strictly sorted"));
        }
        Ok(Self { groups })
    }

    pub fn find(&self, path: &str) -> Option<&Group> {
        let k = key(path);
        self.groups.binary_search_by_key(&k, |g| g.key).ok().map(|i| &self.groups[i])
    }
}

/// What the resolver loads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub path: String,
    /// `None`: loaded without a LOD (the original stores 0xff).
    pub lod: Option<u8>,
}

fn hex_digit(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        b'A'..=b'F' => c - b'A' + 10,
        _ => 0,
    }
}

/// Resolve a declared model path (`x.model`) or an explicit LOD path (`x_lodN.model`).
///
/// `requested`: a caller-chosen LOD; `None` takes the settings default for the group's class.
/// `character_lod` / `environment_lod`: `QualitySettings::character_lod` / `environment_lod`.
/// Paths without a `.` are returned as given (that case of the original was not read).
pub fn resolve(table: &LodTable, path: &str, requested: Option<u8>, character_lod: u8, environment_lod: u8) -> Resolved {
    let plain = || Resolved { path: path.to_string(), lod: None };
    let Some(dot) = path.rfind('.') else { return plain() };
    if dot >= 5 && path.as_bytes()[dot - 5..dot - 1] == *LOD_TAG.as_bytes() {
        return Resolved { path: path.to_string(), lod: Some(hex_digit(path.as_bytes()[dot - 1])) };
    }
    let Some(group) = table.find(path) else { return plain() };
    let wanted = requested.unwrap_or(if group.environment() { environment_lod } else { character_lod }).min(4);
    match (0..=wanted).rev().find(|&l| group.has(l)) {
        Some(l) => Resolved { path: format!("{}{LOD_TAG}{l}{}", &path[..dot], &path[dot..]), lod: Some(l) },
        None => plain(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(groups: &[(&str, u8, u32)]) -> LodTable {
        let mut g: Vec<Group> = groups
            .iter()
            .map(|&(p, available, class)| Group { key: key(p), available, view_count: available.count_ones(), class })
            .collect();
        g.sort_by_key(|g| g.key);
        LodTable { groups: g }
    }

    #[test]
    fn fnv_lower() {
        assert_eq!(key(""), 0x811c9dc5);
        assert_eq!(key("a"), 0xe40c292c, "FNV-1a 32 of 'a'");
        assert_eq!(key("Data/HD/X.model"), key("data/hd/x.model"));
    }

    #[test]
    fn resolver() {
        let t = table(&[("m/full.model", 62, 0), ("m/env.model", 62, 32), ("m/lod0only.model", 2, 32), ("m/lod1only.model", 4, 32), ("m/none.model", 0, 0), ("m/lod13.model", 28, 1)]);
        let r = |p: &str, req: Option<u8>, c: u8, e: u8| resolve(&t, p, req, c, e);
        let at = |p: &str, l: u8| Resolved { path: p.into(), lod: Some(l) };
        let plain = |p: &str| Resolved { path: p.into(), lod: None };
        assert_eq!(r("m/full.model", None, 0, 3), at("m/full_lod0.model", 0), "class 0 follows Character Detail");
        assert_eq!(r("m/full.model", None, 2, 0), at("m/full_lod2.model", 2));
        assert_eq!(r("m/env.model", None, 0, 3), at("m/env_lod3.model", 3), "class 32 follows Environment Detail");
        assert_eq!(r("m/env.model", Some(9), 0, 0), at("m/env_lod4.model", 4), "limited to 4");
        assert_eq!(r("m/lod0only.model", None, 0, 3), at("m/lod0only_lod0.model", 0), "falls back towards LOD0");
        assert_eq!(r("m/lod1only.model", None, 0, 0), plain("m/lod1only.model"), "no LOD at or below the wanted one");
        assert_eq!(r("m/lod1only.model", None, 0, 2), at("m/lod1only_lod1.model", 1));
        assert_eq!(r("m/lod13.model", None, 0, 2), at("m/lod13_lod2.model", 2));
        assert_eq!(r("m/lod13.model", None, 0, 0), plain("m/lod13.model"));
        assert_eq!(r("m/none.model", None, 0, 0), plain("m/none.model"));
        assert_eq!(r("m/unknown.model", None, 0, 0), plain("m/unknown.model"));
        assert_eq!(r("m/full_lod1.model", None, 0, 0), at("m/full_lod1.model", 1), "explicit LOD kept");
        assert_eq!(r("m/full_lodb.model", None, 0, 0), at("m/full_lodb.model", 11));
    }
}
