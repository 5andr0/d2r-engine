//! Cold retained177 background sources. No assets, World, device or submission authority.
//! This is a three-draw subset, not complete scene integration or a native prepass.
use crate::{Error, Result, need};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::Read,
    ops::Range,
    path::Path,
    sync::{Arc, Weak},
};

#[path = "background_storage.rs"]
mod background_storage;
pub use background_storage::InactiveStorage;

pub const PACKET: &str = "artifacts/sorc-face-quality177/scene4k177/backdrop.bin";
pub const BASE: &str = "artifacts/developer-update43/bank45/layout28/draw-32-16/packet.bin";
pub const BANK_BYTES: usize = 28 * 1536;
pub const FUSED_ADAPTER: &str = "retained177 opaque LESS_EQUAL/depth-write; source mask1 EQUAL/no-write pass is distinct; no native prepass claim";
pub const REQUEST_SEMANTICS: &str = "source light/shadow masks0; patch unit_enabled=false; inherited t4 UNIT count is not a RockSelection/UnitWitness";
pub(crate) fn hash(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn bad(s: impl ToString) -> Error {
    Error::Invalid(s.to_string())
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Pin {
    #[serde(skip_serializing)]
    role: String,
    bytes: usize,
    sha256: String,
}
// The diagnostic manifest supplies names only. Pin the exact UTF-8 path as well
// as its content, so a caller cannot redirect a read or rename an owner for 438.
struct Pins(BTreeMap<String, Pin>);
fn pins() -> Pins {
    Pins(serde_json::from_str(include_str!("background_pins.json")).expect("authored pins"))
}
impl Pins {
    fn remove(&mut self, path: &str) -> Option<Pin> {
        self.0.remove(&hash(path.as_bytes()))
    }
}

const MANIFEST_LIMIT: u64 = 16 * 1024;
fn fixture_paths(reader: impl Read) -> Result<BTreeMap<String, String>> {
    let mut bytes = Vec::new();
    reader.take(MANIFEST_LIMIT + 1).read_to_end(&mut bytes)?;
    need(
        bytes.len() as u64 <= MANIFEST_LIMIT,
        "background manifest extent",
    )?;
    let paths: Vec<String> = serde_json::from_slice(&bytes)?;
    let mut remaining = pins();
    let mut names = BTreeMap::new();
    for path in paths {
        let pin = remaining
            .remove(&path)
            .ok_or_else(|| bad("unknown or duplicate background source path"))?;
        need(
            names.insert(pin.role, path).is_none(),
            "duplicate background role",
        )?;
    }
    need(
        remaining.0.is_empty() && names.len() == 21,
        "incomplete background manifest",
    )?;
    Ok(names)
}

/// CPU byte interning only. Equal immutable contents share allocation across instances.
/// No physical GPU cache or handle admission is implied; expired owners are removed.
#[derive(Default)]
pub struct SharedSources {
    owners: BTreeMap<String, Weak<[u8]>>,
}
impl SharedSources {
    // Derived immutable bytes are interned only by the private retained producer.
    pub(crate) fn intern_storage(&mut self, bytes: Vec<u8>) -> Result<Arc<[u8]>> {
        let digest = hash(&bytes);
        self.owners.retain(|_, owner| owner.strong_count() != 0);
        if let Some(owner) = self.owners.get(&digest).and_then(Weak::upgrade) {
            need(
                owner.as_ref() == bytes,
                "background derived byte hash collision",
            )?;
            return Ok(owner);
        }
        let owner: Arc<[u8]> = bytes.into();
        self.owners.insert(digest, Arc::downgrade(&owner));
        Ok(owner)
    }
    pub fn read(&mut self, repo: &Path, path: &str) -> Result<Arc<[u8]>> {
        let p = pins()
            .remove(path)
            .ok_or_else(|| bad("unknown background source path"))?;
        let file = std::fs::File::open(repo.join(path))?;
        need(
            file.metadata()?.len() == p.bytes as u64,
            "background source extent",
        )?;
        let mut b = Vec::with_capacity(p.bytes);
        file.take(p.bytes as u64 + 1).read_to_end(&mut b)?;
        self.authenticate(path, b)
    }
    pub fn authenticate(&mut self, path: &str, b: Vec<u8>) -> Result<Arc<[u8]>> {
        let p = pins()
            .remove(path)
            .ok_or_else(|| bad("unknown background source path"))?;
        need(
            b.len() == p.bytes && hash(&b) == p.sha256,
            "background source extent/SHA256",
        )?;
        self.owners.retain(|_, v| v.strong_count() != 0);
        if let Some(a) = self.owners.get(&p.sha256).and_then(Weak::upgrade) {
            need(a.as_ref() == b, "background hash collision")?;
            return Ok(a);
        }
        let a: Arc<[u8]> = b.into();
        self.owners.insert(p.sha256, Arc::downgrade(&a));
        Ok(a)
    }
}
#[derive(Clone, Debug)]
pub struct SharedByteRange {
    owner: Arc<[u8]>,
    range: Range<usize>,
}
impl SharedByteRange {
    pub fn bytes(&self) -> &[u8] {
        &self.owner[self.range.clone()]
    }
    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }
    pub fn shares_owner(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.owner, &other.owner)
    }
}
struct Cursor<'a> {
    b: &'a Arc<[u8]>,
    at: usize,
}
impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<SharedByteRange> {
        let end = self
            .at
            .checked_add(n)
            .ok_or_else(|| bad("background range overflow"))?;
        need(end <= self.b.len(), "background truncated range")?;
        let range = self.at..end;
        self.at = end;
        Ok(SharedByteRange {
            owner: self.b.clone(),
            range,
        })
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(
            self.take(4)?.bytes().try_into().unwrap(),
        ))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(
            self.take(8)?.bytes().try_into().unwrap(),
        ))
    }
}
#[derive(Clone, Debug)]
pub struct BackgroundTexture {
    /// stage mask, register, kind, width, height, layers/depth, mips, DXGI format.
    descriptor: [u32; 8],
    mips: Vec<SharedByteRange>,
}
impl BackgroundTexture {
    pub fn descriptor(&self) -> [u32; 8] {
        self.descriptor
    }
    pub fn mips(&self) -> &[SharedByteRange] {
        &self.mips
    }
}
fn textures(c: &mut Cursor<'_>, expected: &[[u32; 8]]) -> Result<Vec<BackgroundTexture>> {
    need(
        c.u32()? as usize == expected.len(),
        "background exact texture count",
    )?;
    let mut out = vec![];
    for desc in expected {
        let mut actual = [0; 8];
        for w in &mut actual {
            *w = c.u32()?;
        }
        need(
            actual == *desc,
            "background texture stage/slot/kind/extent/mip/format",
        )?;
        let [_, _, kind, width, height, layers, levels, format] = actual;
        let mut mips = vec![];
        for sub in 0..if kind == 3 { levels } else { layers * levels } {
            let mip = sub % levels;
            let w = (width >> mip).max(1) as usize;
            let h = (height >> mip).max(1) as usize;
            let depth = if kind == 3 {
                (layers >> mip).max(1) as usize
            } else {
                1
            };
            let bytes = match format {
                77 | 78 | 95 => w.div_ceil(4) * h.div_ceil(4) * 16 * depth,
                10 => w * h * 8 * depth,
                2 => w * h * 16 * depth,
                _ => return Err(bad("unsupported original background format")),
            };
            need(
                c.u64()? == bytes as u64,
                "background exact row/mip byte count",
            )?;
            mips.push(c.take(bytes)?);
        }
        out.push(BackgroundTexture {
            descriptor: actual,
            mips,
        });
    }
    Ok(out)
}
#[derive(Clone, Debug)]
pub struct BackgroundSceneDraw {
    cull: u32,
    vertices: SharedByteRange,
    indices: SharedByteRange,
    banks: SharedByteRange,
    textures: Vec<BackgroundTexture>,
}
impl BackgroundSceneDraw {
    pub fn cull(&self) -> u32 {
        self.cull
    }
    pub fn vertices(&self) -> &SharedByteRange {
        &self.vertices
    }
    pub fn indices(&self) -> &SharedByteRange {
        &self.indices
    }
    pub fn banks(&self) -> &SharedByteRange {
        &self.banks
    }
    pub fn textures(&self) -> &[BackgroundTexture] {
        &self.textures
    }
}
#[derive(Clone)]
pub struct BackgroundInputs {
    draws: Vec<BackgroundSceneDraw>,
    common: Vec<BackgroundTexture>,
    sources: BTreeMap<String, Arc<[u8]>>,
    #[cfg(feature = "gpu")]
    paths: BTreeMap<String, String>,
}
const LOCAL: [[u32; 8]; 3] = [
    [2, 10, 2, 1024, 1024, 1, 11, 78],
    [2, 11, 2, 128, 128, 1, 8, 77],
    [2, 12, 2, 512, 512, 1, 10, 77],
];
const COMMON: [[u32; 8]; 4] = [
    [2, 34, 6, 256, 256, 6, 9, 95],
    [2, 37, 2, 128, 128, 1, 1, 10],
    [2, 35, 2, 2304, 2304, 1, 2, 2],
    [2, 36, 2, 2304, 2304, 1, 2, 2],
];
fn parse_packet(b: &Arc<[u8]>) -> Result<Vec<BackgroundSceneDraw>> {
    let mut c = Cursor { b, at: 0 };
    need(c.take(8)?.bytes() == b"D2BG1771", "background packet tag")?;
    need(c.u32()? == 3, "background exactly three draws")?;
    let mut draws = vec![];
    for (cull, nv, ni, emission) in [
        (3, 99, 384, 20f32),
        (3, 99, 384, 20f32),
        (1, 1971, 8415, 75f32),
    ] {
        need(
            c.u32()? == cull && c.u32()? == nv && c.u32()? == ni,
            "background cull/vertex/index count",
        )?;
        let banks = c.take(BANK_BYTES)?;
        need(
            banks.bytes()[16 * 1536 + 320..16 * 1536 + 324] == [0; 4],
            "background source mask must remain zero",
        )?;
        let scalar = &banks.bytes()[18 * 1536..19 * 1536];
        need(
            scalar[..12] == [0; 12]
                && scalar[12..16] == emission.to_le_bytes()
                && scalar[16..].iter().all(|b| *b == 0),
            "background exact scalar block/emission",
        )?;
        let vertices = c.take(nv as usize * 20)?;
        let indices = c.take(ni as usize * 4)?;
        need(
            indices
                .bytes()
                .chunks_exact(4)
                .all(|v| u32::from_le_bytes(v.try_into().unwrap()) < nv),
            "background index outside raw20 vertex range",
        )?;
        let textures = textures(&mut c, &LOCAL)?;
        draws.push(BackgroundSceneDraw {
            cull,
            vertices,
            indices,
            banks,
            textures,
        });
    }
    need(c.at == b.len(), "background trailing bytes")?;
    Ok(draws)
}
fn common(b: &Arc<[u8]>) -> Result<Vec<BackgroundTexture>> {
    let mut c = Cursor { b, at: 0 };
    need(
        c.take(8)?.bytes() == b"BMMP2101",
        "background base packet tag",
    )?;
    for v in [1920, 1080, 5425, 5547, 242] {
        need(c.u32()? == v, "background base packet header")?;
    }
    c.take(BANK_BYTES + 5425 * 28 + 5547 * 4)?;
    textures(&mut c, &COMMON)
    // The complete base is authenticated, including the unused tail; no EOF claim
    // is made for this prefix parser. D2BG1771 itself has exact bounded EOF.
}
impl BackgroundInputs {
    #[cfg(feature = "iridia-adapter")]
    pub(crate) fn source_owners(&self) -> BTreeMap<String, Arc<[u8]>> {
        self.sources.clone()
    }
    /// The explicit fixture root must contain background.json, an array of
    /// all 21 original relative paths. Authenticate the full set before any payload read.
    pub fn load(repo: &Path, pool: &mut SharedSources) -> Result<Self> {
        need(
            !repo.as_os_str().is_empty(),
            "explicit background fixture root",
        )?;
        let paths = fixture_paths(std::fs::File::open(repo.join("background.json"))?)?;
        let sources = paths
            .values()
            .map(|p| Ok((p.clone(), pool.read(repo, p)?)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        let draws = parse_packet(&sources[PACKET])?;
        let common = common(&sources[BASE])?;
        let command: serde_json::Value = serde_json::from_slice(&sources[&paths["command"]])?;
        need(
            command["environment"]["D2R_BANK_UNIT_LIGHT"] == "1",
            "background inherited storage UNIT adapter provenance",
        )?;
        // Match every packed mip to its original texture-file block, byte for byte.
        let textures = [
            ["sky_albedo", "normal", "sky_orm"],
            ["tower_albedo", "normal", "tower_orm"],
        ];
        for (i, d) in draws.iter().enumerate() {
            for (j, t) in d.textures.iter().enumerate() {
                let role = textures[if i < 2 { 0 } else { 1 }][j];
                let b = &sources[&paths[role]];
                let word = |at| -> Result<u32> {
                    Ok(u32::from_le_bytes(
                        b.get(at..at + 4)
                            .ok_or_else(|| bad("original texture row"))?
                            .try_into()
                            .unwrap(),
                    ))
                };
                need(
                    u16::from_le_bytes(b[4..6].try_into().unwrap()) == if j == 0 { 62 } else { 61 }
                        && word(8)? == t.descriptor[3]
                        && word(12)? == t.descriptor[4]
                        && word(28)? == t.descriptor[6],
                    "original texture header",
                )?;
                for (m, r) in t.mips.iter().enumerate() {
                    let at = 36 + 8 * m;
                    let n = word(at)? as usize;
                    let start = (at + 4)
                        .checked_add(word(at + 4)? as usize)
                        .ok_or_else(|| bad("original texture range overflow"))?;
                    let end = start
                        .checked_add(n)
                        .ok_or_else(|| bad("original texture extent overflow"))?;
                    need(
                        b.get(start..end) == Some(r.bytes()),
                        "original texture mip differs from packed bytes",
                    )?;
                }
            }
        }
        Ok(Self {
            draws,
            common,
            sources,
            #[cfg(feature = "gpu")]
            paths,
        })
    }
    /// CPU source bytes only; no current-frame physical binding authority.
    pub fn inactive_storage(&self, pool: &mut SharedSources) -> Result<InactiveStorage> {
        InactiveStorage::prepare(self, pool)
    }
    pub fn draws(&self) -> &[BackgroundSceneDraw] {
        &self.draws
    }
    pub fn common_textures(&self) -> &[BackgroundTexture] {
        &self.common
    }
    pub fn source_identities(&self) -> serde_json::Value {
        let mut inventory = pins();
        let identities: BTreeMap<_, _> = self
            .sources
            .keys()
            .map(|path| (path, inventory.remove(path).expect("authenticated source")))
            .collect();
        serde_json::to_value(identities).expect("authored source pins")
    }
    pub fn source(&self, path: &str) -> Result<Arc<[u8]>> {
        self.sources
            .get(path)
            .cloned()
            .ok_or_else(|| bad("source outside authenticated inventory"))
    }

    #[cfg(feature = "gpu")]
    fn fixture_source(&self, role: &str) -> Result<Arc<[u8]>> {
        self.source(
            self.paths
                .get(role)
                .ok_or_else(|| bad("unknown background role"))?,
        )
    }

    /// Exact4K inputs are explicit. Existing setter validation currently refuses
    /// 4K; do not silently substitute1080 or claim frozen bank reproduction.
    #[cfg(feature = "gpu")]
    pub fn reproduce_native4k(&self) -> Result<Vec<Vec<u8>>> {
        let frame = frozen_background_frame();
        let sh = self.fixture_source("ambient")?;
        let day = self.fixture_source("day")?;
        let exposure = self.fixture_source("exposure")?;
        let mut out = vec![];
        for (i, d) in self.draws.iter().enumerate() {
            let b = crate::standard_rock_component::patch_source_banks(
                d.banks.bytes(),
                &frame,
                sh.as_ref().try_into().map_err(bad)?,
                day.as_ref().try_into().map_err(bad)?,
                exposure.as_ref().try_into().map_err(bad)?,
                false,
            )?;
            let expected = self.fixture_source(&format!("banks_{}", 243 + i))?;
            need(
                b.as_slice() == expected.as_ref(),
                "background full native4K final bank differs",
            )?;
            out.push(b);
        }
        Ok(out)
    }
}

/// Numerical CPU evidence only. A mismatch never yields a derived1080 product.
/// None of these values constitute renderer/resource/current-frame authority.
#[cfg(feature = "gpu")]
#[derive(Debug, serde::Serialize)]
pub struct BackgroundBankAudit {
    pub exact_native4k: bool,
    pub draws: Vec<BackgroundBankComparison>,
    pub viewport1080: Option<Vec<ViewportDelta>>,
    pub frame_words: serde_json::Value,
    #[serde(skip)]
    native_bytes: Vec<Arc<[u8]>>,
    #[serde(skip)]
    diagnostic1080_bytes: Option<Vec<Arc<[u8]>>>,
}
#[cfg(feature = "gpu")]
#[derive(Debug, serde::Serialize)]
pub struct BackgroundBankComparison {
    pub block: u32,
    pub source_sha256: String,
    pub expected_sha256: String,
    pub computed_sha256: String,
    pub compared_bytes: usize,
    pub differing_bytes: usize,
    pub words: Vec<BankWordDifference>,
}
#[cfg(feature = "gpu")]
#[derive(Debug, serde::Serialize)]
pub struct BankWordDifference {
    pub byte_offset: usize,
    pub word_index: usize,
    pub stage: &'static str,
    pub cb_register: usize,
    pub cb_byte_offset: usize,
    pub expected_bits: String,
    pub computed_bits: String,
    pub differing_byte_offsets: Vec<usize>,
}
#[cfg(feature = "gpu")]
#[derive(Debug, serde::Serialize)]
pub struct ViewportDelta {
    pub block: u32,
    pub bank1080_sha256: String,
    pub changed_word_byte_offsets: Vec<usize>,
    pub all_other_words_unchanged: bool,
    pub all_other_bytes_unchanged: bool,
    pub words: Vec<BankWordDifference>,
    pub differing_bytes: usize,
    pub label: &'static str,
}
#[cfg(feature = "gpu")]
fn bank_differences(expected: &[u8], computed: &[u8]) -> Result<Vec<BankWordDifference>> {
    need(
        expected.len() == BANK_BYTES && computed.len() == BANK_BYTES,
        "Background complete bank comparison required",
    )?;
    Ok(expected
        .chunks_exact(4)
        .zip(computed.chunks_exact(4))
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(word_index, (a, b))| {
            let byte_offset = word_index * 4;
            BankWordDifference {
                byte_offset,
                word_index,
                stage: if byte_offset / 1536 < 14 { "VS" } else { "PS" },
                cb_register: byte_offset / 1536 % 14,
                cb_byte_offset: byte_offset % 1536,
                expected_bits: format!("0x{:08x}", u32::from_le_bytes(a.try_into().unwrap())),
                computed_bits: format!("0x{:08x}", u32::from_le_bytes(b.try_into().unwrap())),
                differing_byte_offsets: (0..4)
                    .filter(|i| a[*i] != b[*i])
                    .map(|i| byte_offset + i)
                    .collect(),
            }
        })
        .collect())
}
#[cfg(feature = "gpu")]
impl BackgroundBankAudit {
    /// Computed bytes for private CPU evidence; never a GPU upload capability.
    pub fn native_bank_bytes(&self, draw: usize) -> Option<&[u8]> {
        self.native_bytes.get(draw).map(AsRef::as_ref)
    }
    /// Derived diagnostic bytes, not a measured native1080 reference or upload permit.
    pub fn diagnostic1080_bank_bytes(&self, draw: usize) -> Option<&[u8]> {
        self.diagnostic1080_bytes
            .as_ref()?
            .get(draw)
            .map(AsRef::as_ref)
    }
}
#[cfg(feature = "gpu")]
impl BackgroundInputs {
    /// New route, separate from the intentionally unchanged/Rock entry.
    /// Uses source banks and the same pure arithmetic body with UNIT=false.
    /// Compares every byte of every native bank before any1080 derivation.
    pub fn audit_background_banks(&self) -> Result<BackgroundBankAudit> {
        use crate::standard_rock_component::{
            BackgroundBankExtent as Extent, patch_background_bank,
        };
        let frame = frozen_background_frame();
        let sh = self.fixture_source("ambient")?;
        let day = self.fixture_source("day")?;
        let exposure = self.fixture_source("exposure")?;
        let patch = |d: &BackgroundSceneDraw, f: &crate::standard_rock_component::AuthoredFrame, extent| {
            patch_background_bank(
                d.banks.bytes(),
                f,
                extent,
                sh.as_ref().try_into().map_err(bad)?,
                day.as_ref().try_into().map_err(bad)?,
                exposure.as_ref().try_into().map_err(bad)?,
            )
        };
        let mut draws = Vec::new();
        let mut native_bytes = Vec::new();
        for (i, d) in self.draws.iter().enumerate() {
            let computed = patch(d, &frame, Extent::Native4k)?;
            let expected = self.fixture_source(&format!("banks_{}", 243 + i))?;
            let words = bank_differences(&expected, &computed)?;
            draws.push(BackgroundBankComparison {
                block: (243 + i) as u32,
                source_sha256: hash(d.banks.bytes()),
                expected_sha256: hash(&expected),
                computed_sha256: hash(&computed),
                compared_bytes: computed.len(),
                differing_bytes: words.iter().map(|w| w.differing_byte_offsets.len()).sum(),
                words,
            });
            native_bytes.push(Arc::from(computed));
        }
        let exact_native4k = draws.iter().all(|d| d.words.is_empty());
        let mut diagnostic1080_bytes = None;
        let viewport1080 = if exact_native4k {
            // Only width/height change. Same original view/projection/time/inputs.
            // The shared setter's only extent-dependent words are VS/PS b3
            // byte0..32: two identical [width,height,1/width,1/height] rows.
            let mut f = frame.clone();
            f.width = 1920;
            f.height = 1080;
            let mut deltas = Vec::new();
            let mut bytes1080 = Vec::new();
            for (i, d) in self.draws.iter().enumerate() {
                let small = patch(d, &f, Extent::Native1080)?;
                let differences = bank_differences(&native_bytes[i], &small)?;
                let allowed = |at| {
                    [3 * 1536..3 * 1536 + 32, 17 * 1536..17 * 1536 + 32]
                        .iter()
                        .any(|r| r.contains(&at))
                };
                need(
                    differences
                        .iter()
                        .all(|w| (w.byte_offset..w.byte_offset + 4).all(allowed)),
                    "Background non-viewport word changed; no1080 admission",
                )?;
                need(
                    native_bytes[i]
                        .iter()
                        .zip(&small)
                        .enumerate()
                        .all(|(at, (a, b))| a == b || allowed(at)),
                    "Background non-viewport byte changed; no1080 diagnostic inputs",
                )?;
                need(
                    differences.len() == 16,
                    "Background requires all sixteen viewport words to change",
                )?;
                deltas.push(ViewportDelta {
                    block: (243 + i) as u32,
                    bank1080_sha256: hash(&small),
                    changed_word_byte_offsets: differences.iter().map(|w| w.byte_offset).collect(),
                    all_other_words_unchanged: true,
                    all_other_bytes_unchanged: true,
                    differing_bytes: differences.iter().map(|w|w.differing_byte_offsets.len()).sum(),
                    words: differences,
                    label: "derived native1920x1080 diagnostic inputs; no measured native1080 reference",
                });
                bytes1080.push(Arc::from(small));
            }
            diagnostic1080_bytes = Some(bytes1080);
            Some(deltas)
        } else {
            None
        };
        let hex = |m: &[f32; 16]| {
            m.iter()
                .map(|v| format!("0x{:08x}", v.to_bits()))
                .collect::<Vec<_>>()
        };
        Ok(BackgroundBankAudit {
            exact_native4k,
            draws,
            viewport1080,
            native_bytes,
            diagnostic1080_bytes,
            frame_words: serde_json::json!({"width":frame.width,"height":frame.height,
                "seconds_bits":format!("0x{:08x}",frame.seconds.to_bits()),"view":hex(&frame.view),"projection":hex(&frame.projection),
                "source":"unchanged frozen_frame; authenticated hair_camera.h/command and setter files",
                "unit_enabled":false,"light_shadow_masks":0,"runtime_authority":false}),
        })
    }
}

/// hair_camera.h rawView plus its explicit Z reflection, unchanged crop and
/// source XY projection; render01 command --time1 agrees with both retained time
/// words0x3f800000. These are retained host inputs, not inferred live camera data.
#[cfg(feature = "gpu")]
fn frozen_background_frame() -> crate::standard_rock_component::AuthoredFrame {
    let raw = [
        0xb37ff607, 0x3c8ef85a, 0x3f7ff605, 0, 0x308ef85a, 0x3f7ff605, 0xbc8ef85a, 0, 0xbf800000,
        0xa5000000, 0xb3800001, 0, 0x42200000, 0xc0be2b74, 0xc30beae8, 0x3f800000,
    ];
    let mut view = raw.map(f32::from_bits);
    for row in 0..4 {
        view[row * 4 + 2] = -view[row * 4 + 2];
    }
    let [x, y, z, w] = [0.372831088f32, 0.103118497, 0.639916396, 0.370203805];
    let sx = z - x;
    let sy = w - y;
    crate::standard_rock_component::AuthoredFrame {
        width: 3840,
        height: 2160,
        seconds: f32::from_bits(0x3f800000),
        view,
        projection: [
            1.465362548828125 / sx,
            0.,
            0.,
            0.,
            0.,
            2.605088949203491 / sy,
            0.,
            0.,
            (1. - x - z) / sx,
            (y + w - 1.) / sy,
            10000. / 9990.,
            1.,
            0.,
            0.,
            -100000. / 9990.,
            0.,
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(feature = "gpu")]
    fn bank_difference_inventory_counts_every_bit_exact_word() {
        let a = vec![0; BANK_BYTES];
        let mut b = a.clone();
        for at in [0, 3 * 1536 + 144, 17 * 1536 + 144, BANK_BYTES - 4] {
            b[at..at + 4].copy_from_slice(&0x80000001u32.to_le_bytes());
        }
        let d = bank_differences(&a, &b).unwrap();
        assert_eq!(d.len(), 4);
        assert_eq!(
            d.iter()
                .map(|w| w.differing_byte_offsets.len())
                .sum::<usize>(),
            8
        );
        assert_eq!(d[1].byte_offset, 3 * 1536 + 144);
        assert_eq!(
            (d[2].stage, d[2].cb_register, d[2].cb_byte_offset),
            ("PS", 3, 144)
        );
        assert_eq!(d[3].computed_bits, "0x80000001");
        assert!(bank_differences(&a[..BANK_BYTES - 1], &b).is_err());
    }
    #[test]
    #[cfg(feature = "gpu")]
    #[ignore = "requires D2R_BACKGROUND_REPO with background.json and fresh D2R_BACKGROUND_OUTPUT"]
    fn bank_inverse_actual_native4k_then_viewport_only_diagnostic1080() {
        let repo = std::path::PathBuf::from(
            std::env::var_os("D2R_BACKGROUND_REPO").expect("explicit originals"),
        );
        let out = std::path::PathBuf::from(
            std::env::var_os("D2R_BACKGROUND_OUTPUT").expect("fresh output"),
        );
        crate::new_output(&out).unwrap();
        let mut pool = SharedSources::default();
        let inputs = BackgroundInputs::load(&repo, &mut pool).unwrap();
        let audit = inputs.audit_background_banks().unwrap();
        assert_eq!(audit.draws.len(), 3);
        assert_eq!(
            audit.exact_native4k,
            audit.draws.iter().all(|d| d.words.is_empty())
        );
        assert_eq!(audit.viewport1080.is_some(), audit.exact_native4k);
        for (i, d) in audit.draws.iter().enumerate() {
            assert_eq!(d.compared_bytes, BANK_BYTES);
            let expected = inputs
                .fixture_source(&format!("banks_{}", 243 + i))
                .unwrap();
            let actual = audit.native_bank_bytes(i).unwrap();
            assert_eq!(
                d.differing_bytes,
                expected.iter().zip(actual).filter(|(a, b)| a != b).count()
            );
            std::fs::write(
                out.join(format!("computed-{}-native4k-banks.bin", 243 + i)),
                actual,
            )
            .unwrap();
            if audit.exact_native4k {
                let small = audit
                    .diagnostic1080_bank_bytes(i)
                    .expect("derived diagnostic1080 bytes after4K equality");
                let delta = &audit.viewport1080.as_ref().unwrap()[i];
                let allowed = |at| {
                    [3 * 1536..3 * 1536 + 32, 17 * 1536..17 * 1536 + 32]
                        .iter()
                        .any(|r| r.contains(&at))
                };
                assert!(
                    actual
                        .iter()
                        .zip(small)
                        .enumerate()
                        .all(|(at, (a, b))| a == b || allowed(at))
                );
                assert_eq!(
                    delta.changed_word_byte_offsets,
                    [3 * 1536, 17 * 1536]
                        .into_iter()
                        .flat_map(|base| (base..base + 32).step_by(4))
                        .collect::<Vec<_>>()
                );
                assert_eq!(
                    delta.differing_bytes,
                    actual.iter().zip(small).filter(|(a, b)| a != b).count()
                );
                assert!(delta.all_other_words_unchanged && delta.all_other_bytes_unchanged);
                std::fs::write(
                    out.join(format!("derived-diagnostic-{}-1080-banks.bin", 243 + i)),
                    small,
                )
                .unwrap();
            }
        }
        crate::write_receipt(&out.join("BANK_AUDIT.private.json"), &audit).unwrap();
        crate::write_receipt(
            &out.join("INPUT_IDENTITIES.private.json"),
            &inputs.source_identities(),
        )
        .unwrap();
        println!(
            "423 native4K exact={} words={:?} bytes={:?} diagnostic1080_derived={}",
            audit.exact_native4k,
            audit
                .draws
                .iter()
                .map(|d| d.words.len())
                .collect::<Vec<_>>(),
            audit
                .draws
                .iter()
                .map(|d| d.differing_bytes)
                .collect::<Vec<_>>(),
            audit.viewport1080.is_some()
        );
        assert!(
            audit.exact_native4k,
            "retained4K mismatch; witness retained; stop without tuning"
        );
    }
    #[test]
    fn manifest_requires_the_exact_pinned_inventory() {
        let mut inventory = pins();
        assert_eq!(inventory.0.len(), 21);
        assert_eq!(inventory.remove(PACKET).unwrap().role, "packet");
        assert_eq!(inventory.remove(BASE).unwrap().role, "base");
        for (paths, reason) in [
            (vec![], "incomplete"),
            (vec![PACKET], "incomplete"),
            (vec![PACKET, PACKET], "unknown or duplicate"),
            (vec!["../untrusted"], "unknown or duplicate"),
        ] {
            let bytes = serde_json::to_vec(&paths).unwrap();
            assert!(
                fixture_paths(bytes.as_slice())
                    .unwrap_err()
                    .to_string()
                    .contains(reason)
            );
        }
        let oversized = vec![b' '; MANIFEST_LIMIT as usize + 1];
        assert!(
            fixture_paths(oversized.as_slice())
                .unwrap_err()
                .to_string()
                .contains("manifest extent")
        );
    }

    #[test]
    fn bounded_structure_refusals() {
        for n in [0, 7, 8, 11, 12, 20, 43020] {
            assert!(parse_packet(&Arc::from(vec![0; n])).is_err());
        }
        let mut b = b"D2BG1771".to_vec();
        b.extend(4u32.to_le_bytes());
        assert!(
            parse_packet(&Arc::from(b))
                .unwrap_err()
                .to_string()
                .contains("three draws")
        );
        let mut pool = SharedSources::default();
        assert!(pool.authenticate(PACKET, vec![]).is_err());
        assert!(pool.authenticate("../untrusted", vec![]).is_err());
    }
    #[test]
    #[ignore = "requires D2R_BACKGROUND_REPO with background.json"]
    fn retained_packet_mutation_and_sharing() {
        let repo = std::path::PathBuf::from(
            std::env::var_os("D2R_BACKGROUND_REPO").expect("explicit originals"),
        );
        let mut pool = SharedSources::default();
        let a = BackgroundInputs::load(&repo, &mut pool).unwrap();
        let b = BackgroundInputs::load(&repo, &mut pool).unwrap();
        assert!(a.draws[0].vertices.shares_owner(&b.draws[0].vertices));
        assert!(a.draws[0].vertices.shares_owner(&a.draws[2].indices));
        assert!(a.draws[0].textures[0].mips[0].bytes() == a.draws[1].textures[0].mips[0].bytes());
        assert_eq!(a.common.len(), 4);
        let original = a.sources[PACKET].clone();
        let mutate = |at: usize, bytes: &[u8], message: &str| {
            let mut x = original.to_vec();
            x[at..at + bytes.len()].copy_from_slice(bytes);
            let err = parse_packet(&Arc::from(x)).unwrap_err().to_string();
            assert!(err.contains(message), "{err}");
        };
        mutate(8, &4u32.to_le_bytes(), "three draws");
        mutate(12, &2u32.to_le_bytes(), "cull/vertex/index");
        mutate(
            a.draws[0].indices.range.start,
            &99u32.to_le_bytes(),
            "index outside",
        );
        mutate(
            a.draws[0].banks.range.start + 16 * 1536 + 320,
            &2u32.to_le_bytes(),
            "mask",
        );
        mutate(
            a.draws[0].banks.range.start + 18 * 1536 + 12,
            &0u32.to_le_bytes(),
            "scalar",
        );
        let mip = a.draws[0].textures[0].mips[0].range.start;
        mutate(mip - 8, &u64::MAX.to_le_bytes(), "row/mip");
        mutate(mip - 12, &77u32.to_le_bytes(), "format");
        for n in [1, 12, 43020, original.len() - 1] {
            assert!(parse_packet(&Arc::from(original[..n].to_vec())).is_err());
        }
        let mut x = original.to_vec();
        x.push(0);
        assert!(
            parse_packet(&Arc::from(x))
                .unwrap_err()
                .to_string()
                .contains("trailing")
        );
        let mut x = original.to_vec();
        x[a.draws[0].vertices.range.start] ^= 1;
        assert!(pool.authenticate(PACKET, x).is_err());
        // Guard 438 uses the original names, extents and hashes. The fixture
        // roles must never appear in the serialized source inventory.
        assert_eq!(
            hash(&serde_json::to_vec(&a.source_identities()).unwrap()),
            "3da508eddf167200255a523eb5917c3de34eb2d27b1efaf90ccef4e74c122901"
        );
        assert_eq!(a.sources.len(), 21);
        for p in a.sources.keys() {
            let mut x = a.sources[p].to_vec();
            x[0] ^= 1;
            assert!(pool.authenticate(p, x).is_err(), "{p}");
        }
        drop(a);
        assert_eq!(b.draws[2].vertices.bytes().len(), 1971 * 20);
        #[cfg(feature = "gpu")]
        assert!(
            b.reproduce_native4k()
                .unwrap_err()
                .to_string()
                .contains("requires explicit native1080/time")
        );
    }
}
