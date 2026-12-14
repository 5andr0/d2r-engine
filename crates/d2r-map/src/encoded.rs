//! Complete retained five-role encoded window validation. This produces a
//! prepared graph, never durable readiness or GPU/world publication by itself.
use crate::{
    authority::{self, AssetSpec, Pin, SnapshotStore, SourceCapability, Ticket, parse_sha},
    snapshot::Snapshot,
};
use d2r_assets::source::AssetBytes;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("source authority: {0}")]
    Authority(#[from] authority::Error),
    #[error("source I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("source JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported or invalid encoded graph: {0}")]
    Invalid(&'static str),
}
pub type Result<T> = std::result::Result<T, Error>;
/// Reject duplicate keys rather than accepting a last-writer alias in a
/// hash-pinned graph or durable state. The standard recursion limit remains on.
pub(crate) fn parse_json(bytes: &[u8]) -> Result<Value> {
    struct Unique(Value);
    impl<'de> Deserialize<'de> for Unique {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
            struct V;
            impl<'de> serde::de::Visitor<'de> for V {
                type Value = Unique;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    write!(f, "JSON without duplicate object keys")
                }
                fn visit_bool<E: serde::de::Error>(
                    self,
                    v: bool,
                ) -> std::result::Result<Unique, E> {
                    Ok(Unique(v.into()))
                }
                fn visit_i64<E: serde::de::Error>(self, v: i64) -> std::result::Result<Unique, E> {
                    Ok(Unique(v.into()))
                }
                fn visit_u64<E: serde::de::Error>(self, v: u64) -> std::result::Result<Unique, E> {
                    Ok(Unique(v.into()))
                }
                fn visit_f64<E: serde::de::Error>(self, v: f64) -> std::result::Result<Unique, E> {
                    serde_json::Number::from_f64(v)
                        .map(|v| Unique(Value::Number(v)))
                        .ok_or_else(|| E::custom("nonfinite"))
                }
                fn visit_str<E: serde::de::Error>(self, v: &str) -> std::result::Result<Unique, E> {
                    Ok(Unique(v.into()))
                }
                fn visit_string<E: serde::de::Error>(
                    self,
                    v: String,
                ) -> std::result::Result<Unique, E> {
                    Ok(Unique(v.into()))
                }
                fn visit_unit<E: serde::de::Error>(self) -> std::result::Result<Unique, E> {
                    Ok(Unique(Value::Null))
                }
                fn visit_seq<A: serde::de::SeqAccess<'de>>(
                    self,
                    mut a: A,
                ) -> std::result::Result<Unique, A::Error> {
                    let mut out = Vec::new();
                    while let Some(Unique(v)) = a.next_element()? {
                        out.push(v);
                    }
                    Ok(Unique(Value::Array(out)))
                }
                fn visit_map<A: serde::de::MapAccess<'de>>(
                    self,
                    mut a: A,
                ) -> std::result::Result<Unique, A::Error> {
                    let mut out = serde_json::Map::new();
                    while let Some((k, Unique(v))) = a.next_entry::<String, Unique>()? {
                        if out.insert(k, v).is_some() {
                            return Err(serde::de::Error::custom("duplicate object key"));
                        }
                    }
                    Ok(Unique(Value::Object(out)))
                }
            }
            d.deserialize_any(V)
        }
    }
    Ok(serde_json::from_slice::<Unique>(bytes)?.0)
}
/// Per-reference byte bound (the authority's whole-input bound; generated BMMP2101 bank
/// packets inline every draw's vertices and reach ~700 MB for dense preset windows).
pub const MAX_REFERENCE_BYTES: u64 = crate::authority::MAX_BYTES;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
}
impl Reference {
    pub fn parse(v: &Value) -> Result<Self> {
        let r: Self = serde_json::from_value(v.clone())?;
        parse_sha(&r.sha256)?;
        if r.path.is_empty() || r.bytes == 0 || r.bytes > MAX_REFERENCE_BYTES {
            return Err(Error::Invalid("reference bound/path"));
        }
        Ok(r)
    }
}
/// Runtime hosts may resolve this from an immutable import store. The local
/// implementation is an acquisition source: its paths may change, its admitted
/// returned bytes may not. Expected references are independently pinned inputs.
pub trait Resolver {
    fn resolve(&mut self, reference: &Reference) -> Result<Snapshot>;
}
pub struct LocalResolver;
impl Resolver for LocalResolver {
    fn resolve(&mut self, r: &Reference) -> Result<Snapshot> {
        if r.bytes == 0 || r.bytes > MAX_REFERENCE_BYTES {
            return Err(Error::Invalid("reference bound"));
        }
        let mut b = Vec::new();
        std::fs::File::open(&r.path)?
            .take(r.bytes + 1)
            .read_to_end(&mut b)?;
        let asset = AssetBytes::new(r.path.clone(), b);
        Ok(Snapshot::admit_bounded(&asset, r.bytes, parse_sha(&r.sha256)?, MAX_REFERENCE_BYTES)?)
    }
}
fn acquire(resolver: &mut dyn Resolver, r: &Reference) -> Result<Snapshot> {
    let s = resolver.resolve(r)?;
    if s.len() != r.bytes || s.sha256() != parse_sha(&r.sha256)? {
        return Err(Error::Invalid("resolver reference mismatch"));
    }
    Ok(s)
}
pub(crate) fn fields(v: &Value, names: &[&str]) -> Result<()> {
    let o = v.as_object().ok_or(Error::Invalid("object"))?;
    if o.len() != names.len() || names.iter().any(|n| !o.contains_key(*n)) {
        return Err(Error::Invalid("exact fields"));
    }
    Ok(())
}
pub(crate) fn number(v: &Value) -> Result<u64> {
    v.as_u64().ok_or(Error::Invalid("unsigned number"))
}
pub(crate) fn string(v: &Value) -> Result<&str> {
    v.as_str().ok_or(Error::Invalid("string"))
}
pub(crate) fn digest(v: &Value) -> Result<String> {
    let b = serde_json::to_vec(v)?;
    Ok(Sha256::digest(b)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}
fn array(v: &Value, limit: usize) -> Result<&Vec<Value>> {
    let a = v.as_array().ok_or(Error::Invalid("array"))?;
    if a.len() > limit {
        return Err(Error::Invalid("array bound"));
    }
    Ok(a)
}
fn relative(root: &Path, name: &str) -> Result<PathBuf> {
    let p = Path::new(name);
    if p.as_os_str().is_empty() || p.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(Error::Invalid("relative path escape"));
    }
    Ok(root.join(p))
}
fn normalized(p: &Path) -> Result<PathBuf> {
    if !p.is_absolute() {
        return Err(Error::Invalid("absolute path required"));
    }
    Ok(p.canonicalize()?)
}
fn same_path(a: &str, b: &Path) -> Result<bool> {
    Ok(normalized(Path::new(a))? == normalized(b)?)
}
fn source_row_ref(v: &Value, root: &Path) -> Result<Reference> {
    let mut r = Reference::parse(v)?;
    if !Path::new(&r.path).is_absolute() {
        r.path = root.join(&r.path).to_string_lossy().to_string();
    }
    Ok(r)
}

/// Hash-verified source and storage provenance. This is immutable data, not a
/// source epoch, a verified pathfinding implementation or a world commit.
#[derive(Clone)]
pub struct VerifiedWorld {
    active: Value,
    base: Snapshot,
    original: Snapshot,
    facts: Arc<[Snapshot]>,
}
impl VerifiedWorld {
    pub fn load(resolver: &mut dyn Resolver, active: &Value, original: &Reference) -> Result<Self> {
        fields(
            active,
            &["schema", "logical", "sourcePreparation", "runtimeStorage"],
        )?;
        fields(&active["logical"], &["assemblySHA256", "bounds", "pieces"])?;
        fields(
            &active["sourcePreparation"],
            &["manifest", "transaction", "sourceTerrainRoot"],
        )?;
        fields(
            &active["runtimeStorage"],
            &["manifest", "transaction", "converterSHA256", "graphVersion"],
        )?;
        let identity = parse_sha(string(&active["logical"]["assemblySHA256"])?)?;
        if active["schema"] != "d2r-world-storage-bundle151/v2"
            || active["runtimeStorage"]["graphVersion"] != "d2r-source-stream-textures151/v1"
        {
            return Err(Error::Invalid("active bundle schema"));
        }
        parse_sha(string(&active["runtimeStorage"]["converterSHA256"])?)?;
        let base = acquire(
            resolver,
            &Reference::parse(&active["runtimeStorage"]["manifest"])?,
        )?;
        let original = acquire(resolver, original)?;
        let runtime = acquire(
            resolver,
            &Reference::parse(&active["runtimeStorage"]["transaction"])?,
        )?;
        let preparation = acquire(
            resolver,
            &Reference::parse(&active["sourcePreparation"]["transaction"])?,
        )?;
        let original_base = acquire(
            resolver,
            &Reference::parse(&active["sourcePreparation"]["manifest"])?,
        )?;
        let r = parse_json(runtime.bytes())?;
        let p = parse_json(preparation.bytes())?;
        let b = parse_json(base.bytes())?;
        let o = parse_json(original.bytes())?;
        let ob = parse_json(original_base.bytes())?;
        for t in [&r, &p] {
            fields(
                t,
                &[
                    "schema",
                    "bounds",
                    "files",
                    "limitations",
                    "nativeSeedParity",
                    "preparedWindowKeys",
                    "previousAssemblySHA256",
                    "sourceAssemblySHA256",
                    "sourceOriginTile",
                ],
            )?;
            if t["schema"] != "d2r-source-world-transaction151/v1"
                || t["sourceAssemblySHA256"] != active["logical"]["assemblySHA256"]
                || t["bounds"] != active["logical"]["bounds"]
            {
                return Err(Error::Invalid("source transaction identity"));
            }
            fields(
                &t["files"],
                &[
                    "assembly",
                    "automap",
                    "collision",
                    "ground",
                    "layout",
                    "manifest",
                    "pieces",
                ],
            )?;
        }
        if r["files"]["manifest"] != active["runtimeStorage"]["manifest"]
            || p["files"]["manifest"] != active["sourcePreparation"]["manifest"]
            || p["preparedWindowKeys"] != r["preparedWindowKeys"]
            || p["sourceOriginTile"] != r["sourceOriginTile"]
            || p["limitations"] != r["limitations"]
            || p["nativeSeedParity"] != r["nativeSeedParity"]
            || p["previousAssemblySHA256"] != r["previousAssemblySHA256"]
        {
            return Err(Error::Invalid("transaction provenance"));
        }
        for v in [&b, &o, &ob] {
            if v["sourceAssemblySHA256"] != active["logical"]["assemblySHA256"] {
                return Err(Error::Invalid("catalog logical source"));
            }
        }
        if b["sourceTerrainRoot"] != active["sourcePreparation"]["sourceTerrainRoot"] {
            return Err(Error::Invalid("terrain provenance"));
        }
        let mut facts = Vec::new();
        for role in [
            "assembly",
            "automap",
            "collision",
            "ground",
            "layout",
            "pieces",
        ] {
            if r["files"][role] != p["files"][role] {
                return Err(Error::Invalid("runtime changed original source reference"));
            }
            let s = acquire(resolver, &Reference::parse(&p["files"][role])?)?;
            if role == "assembly" && s.sha256() != identity {
                return Err(Error::Invalid("assembly identity"));
            }
            if role == "pieces" && parse_json(s.bytes())? != active["logical"]["pieces"] {
                return Err(Error::Invalid("piece identity/topology provenance"));
            }
            facts.push(s);
        }
        let expected: BTreeSet<&str> = array(&r["preparedWindowKeys"], 4096)?
            .iter()
            .map(string)
            .collect::<Result<_>>()?;
        let rows = b["windows"]
            .as_object()
            .ok_or(Error::Invalid("base rows"))?;
        if rows.keys().map(String::as_str).collect::<BTreeSet<_>>() != expected
            || ob["windows"]
                .as_object()
                .ok_or(Error::Invalid("original base rows"))?
                .keys()
                .map(String::as_str)
                .collect::<BTreeSet<_>>()
                != expected
        {
            return Err(Error::Invalid("prepared source keys"));
        }
        for key in expected {
            if ob["windows"][key] != o["windows"][key] {
                return Err(Error::Invalid("selected original provenance"));
            }
        }
        facts.extend([
            base.clone(),
            original.clone(),
            runtime,
            preparation,
            original_base,
        ]);
        Ok(Self {
            active: active.clone(),
            base,
            original,
            facts: facts.into(),
        })
    }
    pub fn facts(&self) -> Vec<Snapshot> {
        self.facts.to_vec()
    }
    pub fn active(&self) -> &Value {
        &self.active
    }
}

#[derive(Clone)]
struct Span {
    logical: u64,
    offset: u64,
    length: u64,
    data: Snapshot,
    asset: Option<String>,
}
#[derive(Clone)]
pub struct EncodedPacket {
    spans: Arc<[Span]>,
    bytes: u64,
    sha: [u8; 32],
    _facts: Arc<[Snapshot]>,
    uses: Arc<BTreeMap<u64, PacketTextureUse>>,
    /// mesh: the draws' upload keys from `packet.json` `meshIds1209` (assigned at emit);
    /// `None` for a packet written without them.
    meshes: Option<Arc<crate::generation::window_packets::packet::MeshIds>>,
}
#[derive(Clone)]
pub(crate) struct ByteSpan {
    pub data: Snapshot,
    pub offset: u64,
    pub length: u64,
}
#[derive(Clone)]
pub(crate) struct PacketTextureUse {
    pub header: [u32; 8],
    pub declaration: Value,
}
impl EncodedPacket {
    /// mesh: the draws' upload keys stored with the packet, if it carries them.
    pub(crate) fn mesh_ids(&self) -> Option<&crate::generation::window_packets::packet::MeshIds> {
        self.meshes.as_deref()
    }
    pub(crate) fn texture_use(&self, header: u64) -> Option<&PacketTextureUse> {
        self.uses.get(&header)
    }
    pub(crate) fn ranges(&self, at: u64, bytes: u64) -> Result<Vec<ByteSpan>> {
        if at.checked_add(bytes).is_none_or(|n| n > self.bytes) {
            return Err(Error::Invalid("view range"));
        }
        let mut at = at;
        let mut left = bytes;
        let mut parts = Vec::new();
        let mut i = self
            .spans
            .partition_point(|s| s.logical <= at)
            .saturating_sub(1);
        while left != 0 {
            let s = self.spans.get(i).ok_or(Error::Invalid("view coverage"))?;
            if at < s.logical || at >= s.logical + s.length {
                return Err(Error::Invalid("view gap"));
            }
            let n = left.min(s.logical + s.length - at);
            parts.push(ByteSpan {
                data: s.data.clone(),
                offset: s.offset + at - s.logical,
                length: n,
            });
            at += n;
            left -= n;
            i += 1;
        }
        Ok(parts)
    }
    pub fn len(&self) -> u64 {
        self.bytes
    }
    pub fn is_empty(&self) -> bool {
        self.bytes == 0
    }
    pub fn logical_sha256(&self) -> [u8; 32] {
        self.sha
    }
    pub fn read_exact_at(&self, at: u64, out: &mut [u8]) -> Result<()> {
        if at
            .checked_add(out.len() as u64)
            .is_none_or(|n| n > self.bytes)
        {
            return Err(Error::Invalid("logical range"));
        }
        let mut at = at;
        let mut written = 0;
        let mut i = self
            .spans
            .partition_point(|s| s.logical <= at)
            .saturating_sub(1);
        while written < out.len() {
            let s = self
                .spans
                .get(i)
                .ok_or(Error::Invalid("logical coverage"))?;
            if at < s.logical || at >= s.logical + s.length {
                return Err(Error::Invalid("logical gap"));
            }
            let n = (out.len() - written).min((s.logical + s.length - at) as usize);
            let start = (s.offset + at - s.logical) as usize;
            // perfb PF3: a chunked read, so a two-range or segmented span is not materialized.
            if !s.data.read_exact_at(start as u64, &mut out[written..written + n]) {
                return Err(Error::Invalid("span bounds"));
            }
            written += n;
            at += n as u64;
            i += 1;
        }
        Ok(())
    }
}

pub(crate) struct PacketPlan {
    pub(crate) metadata: Snapshot,
    pub(crate) json: Value,
    pub(crate) thin: Reference,
    pub(crate) specs: BTreeMap<String, AssetSpec>,
    pub(crate) logical: Reference,
}
fn plan_packet(
    resolver: &mut dyn Resolver,
    item: &Value,
    store_root: &Path,
    source: &SourceCapability,
) -> Result<PacketPlan> {
    source.check()?;
    let reference = Reference::parse(&item["reference"])?;
    if reference.bytes > 16 * 1024 * 1024 || !Path::new(&reference.path).is_absolute() {
        return Err(Error::Invalid("packet metadata bound/path"));
    }
    let metadata = acquire(resolver, &reference)?;
    let j = parse_json(metadata.bytes())?;
    // mesh: `meshIds1209` (the draws' upload keys, assigned at emit) is optional.
    const PACKET_FIELDS: [&str; 8] = [
        "schema",
        "legacy",
        "thin",
        "assets",
        "spans",
        "textureUses",
        "qualification",
        "meshIds1209",
    ];
    fields(&j, &PACKET_FIELDS[..if j.get("meshIds1209").is_some() { 8 } else { 7 }])?;
    if j["schema"] != "d2r-texture-packet151/v1" {
        return Err(Error::Invalid("packet schema"));
    }
    let logical = Reference::parse(&j["legacy"])?;
    let original = Reference::parse(&item["provenance"]["sourcePacket"])?;
    if logical.bytes != number(&item["logical"]["bytes"])?
        || logical.sha256 != string(&item["logical"]["sha256"])?
        || logical != original
    {
        return Err(Error::Invalid("logical/source packet identity"));
    }
    let assets = j["assets"]
        .as_object()
        .ok_or(Error::Invalid("packet assets"))?;
    if assets.len() > packet_asset_bound() {
        // The count goes to stderr; the error stays a static text.
        eprintln!("encoded: texture packet declares {} assets (bound {})", assets.len(), packet_asset_bound());
        return Err(Error::Invalid("asset count"));
    }
    let mut specs = BTreeMap::new();
    for (id, v) in assets {
        if string(&v["id"])? != id {
            return Err(Error::Invalid("asset key alias"));
        }
        specs.insert(id.clone(), AssetSpec::from_packet_declaration(v)?);
    }
    fields(&j["thin"], &["path", "sha256", "bytes"])?;
    let mut thin = Reference::parse(&j["thin"])?;
    thin.path = relative(store_root, &thin.path)?
        .to_string_lossy()
        .to_string();
    Ok(PacketPlan {
        metadata,
        json: j,
        thin,
        specs,
        logical,
    })
}
/// Label prefix of a logical packet named by its composite identity.
pub(crate) const COMPOSITE_PREFIX: &str = "generated://packet/";
pub(crate) fn composite_label(sha: &[u8; 32]) -> String {
    format!("{COMPOSITE_PREFIX}{}", crate::generation::stream_source::hex(sha))
}
/// The composite identity of a logical packet: SHA-256 over a domain tag, the
/// logical length, the thin SHA-256 and length, and every span in logical order (thin spans by
/// offset and length; pixel spans by asset id, payload SHA-256, offset and length). The thin and
/// every payload are content addressed by their own SHA-256, so equal identities are equal
/// logical streams without hashing the texture bytes once more per draw.
/// deps 1209 loadhash: the thin of a window produced in this process with stored draw keys
/// is addressed by its keyed thin name (`stream_source::convert`, label prefix
/// `generated://thin-keyed/`) instead of its SHA-256; the identity takes the thin's name
/// as admitted, so equal identities are equal logical streams as far as that name guarantees
/// (the draws' upload keys name their bytes up to a 64-bit collision). The recompute here hashes
/// about 150 B per span and no content byte.
/// loadperf Report 89: O(log N) binary search over strictly sorted `packet.spans` in
/// `resolve_packet` (eliminating quadratic O(N^2) scans on 15k+ span Harrogath windows),
/// zero-alloc stack hex formatting inside `CompositeIdentity`, and cached layout JSON bytes
/// in `renderer_prep::mesh`. Off: `D2R_PREP_FAST_RESOLVE=0`.
pub const PREP_FAST_RESOLVE_ENV: &str = "D2R_PREP_FAST_RESOLVE";
pub fn prep_fast_resolve_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var(PREP_FAST_RESOLVE_ENV).map_or(true, |v| v.trim() != "0"))
}

#[inline]
fn hex_sha256_stack(sha: &[u8; 32]) -> [u8; 64] {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = [0u8; 64];
    for (i, &b) in sha.iter().enumerate() {
        out[i * 2] = HEX[(b >> 4) as usize];
        out[i * 2 + 1] = HEX[(b & 0x0f) as usize];
    }
    out
}

pub(crate) struct CompositeIdentity(Sha256);
impl CompositeIdentity {
    pub(crate) fn new(logical_bytes: u64, thin_sha: &[u8; 32], thin_bytes: u64) -> Self {
        let mut h = Sha256::new();
        h.update(b"d2rvs/logical-packet-composite1204/v1\0");
        h.update(logical_bytes.to_le_bytes());
        h.update(thin_sha);
        h.update(thin_bytes.to_le_bytes());
        Self(h)
    }
    /// `asset`: the asset id and its payload SHA-256 (lower-case hex) of a pixel span.
    pub(crate) fn span(&mut self, asset: Option<(&str, &str)>, offset: u64, length: u64) {
        match asset {
            Some((id, payload)) => {
                self.0.update([1]);
                self.0.update((id.len() as u64).to_le_bytes());
                self.0.update(id.as_bytes());
                self.0.update((payload.len() as u64).to_le_bytes());
                self.0.update(payload.as_bytes());
            }
            None => self.0.update([0]),
        }
        self.0.update(offset.to_le_bytes());
        self.0.update(length.to_le_bytes());
    }
    pub(crate) fn finish(self) -> [u8; 32] {
        self.0.finalize().into()
    }
}
pub(crate) fn resolve_packet(
    plan: PacketPlan,
    resolver: &mut dyn Resolver,
    payloads: &BTreeMap<String, Snapshot>,
    source: &SourceCapability,
) -> Result<EncodedPacket> {
    source.check()?;
    let thin = acquire(resolver, &plan.thin)?;
    let j = &plan.json;
    let mut spans = Vec::new();
    let mut logical = 0u64;
    let mut consumed = 0u64;
    let mut pixels = Vec::new();
    for v in array(&j["spans"], 100000)? {
        source.check()?;
        let pixel = match string(&v["source"])? {
            "asset" => true,
            "thin" => false,
            _ => return Err(Error::Invalid("span kind")),
        };
        fields(
            v,
            if pixel {
                &["source", "offset", "length", "asset"]
            } else {
                &["source", "offset", "length"]
            },
        )?;
        let off = number(&v["offset"])?;
        let length = number(&v["length"])?;
        let asset = if pixel {
            Some(string(&v["asset"])?.to_string())
        } else {
            None
        };
        let data = if let Some(id) = &asset {
            payloads
                .get(id)
                .ok_or(Error::Invalid("unknown span asset"))?
                .clone()
        } else {
            if off != consumed {
                return Err(Error::Invalid("thin order"));
            }
            consumed = consumed
                .checked_add(length)
                .ok_or(Error::Invalid("thin overflow"))?;
            thin.clone()
        };
        if length == 0
            || off.checked_add(length).is_none_or(|n| n > data.len())
            || logical
                .checked_add(length)
                .is_none_or(|n| n > plan.logical.bytes)
        {
            return Err(Error::Invalid("span bounds"));
        }
        if pixel {
            pixels.push((logical, length));
        }
        spans.push(Span {
            logical,
            offset: off,
            length,
            data,
            asset,
        });
        logical += length;
    }
    if logical != plan.logical.bytes || consumed != thin.len() {
        return Err(Error::Invalid("full logical/thin coverage"));
    }
    // A packet named by its composite identity is checked against that identity
    // (the thin and every payload were admitted against their own SHA-256).
    let fast = prep_fast_resolve_on();
    let composite = plan.logical.path.starts_with(COMPOSITE_PREFIX).then(|| {
        let mut id = CompositeIdentity::new(plan.logical.bytes, &thin.sha256(), thin.len());
        if fast {
            for s in &spans {
                if let Some(asset_id) = s.asset.as_deref() {
                    let hex_buf = hex_sha256_stack(&s.data.sha256());
                    // SAFETY: `hex_sha256_stack` writes ASCII hex digits `0-9`, `a-f`.
                    let hex_str = std::str::from_utf8(&hex_buf).unwrap();
                    id.span(Some((asset_id, hex_str)), s.offset, s.length);
                } else {
                    id.span(None, s.offset, s.length);
                }
            }
        } else {
            for s in &spans {
                let payload = s.asset.as_ref().map(|_| crate::generation::stream_source::hex(s.data.sha256()));
                id.span(s.asset.as_deref().zip(payload.as_deref()), s.offset, s.length);
            }
        }
        id.finish()
    });
    let mut packet = EncodedPacket {
        spans: spans.into(),
        bytes: logical,
        sha: parse_sha(&plan.logical.sha256)?,
        _facts: vec![thin, plan.metadata].into(),
        uses: Arc::new(BTreeMap::new()),
        meshes: match j.get("meshIds1209") {
            Some(v) => Some(Arc::new(
                serde_json::from_value::<crate::generation::window_packets::packet::MeshIds>(v.clone())
                    .map_err(|_| Error::Invalid("mesh ids"))?,
            )),
            None => None,
        },
    };
    let mut typed_uses = BTreeMap::new();
    let mut used = Vec::new();
    let mut headers = BTreeSet::new();
    let mut used_assets = BTreeSet::new();
    for v in array(&j["textureUses"], 100000)? {
        source.check()?;
        fields(
            v,
            &["asset", "header", "logicalHeaderOffset", "subresources"],
        )?;
        let id = string(&v["asset"])?;
        let spec = plan.specs.get(id).ok_or(Error::Invalid("use asset"))?;
        let decl = &j["assets"][id];
        let h = array(&v["header"], 8)?;
        if h.len() != 8 {
            return Err(Error::Invalid("use header length"));
        }
        let header: Vec<u64> = h.iter().map(number).collect::<Result<_>>()?;
        used_assets.insert(id.to_owned());
        if !(1..=3).contains(&header[0])
            || header[1] >= 64
            || header.iter().any(|x| *x > u32::MAX as u64)
        {
            return Err(Error::Invalid("stage/slot/header"));
        }
        for (i, key) in ["kind", "width", "height", "layers", "mips", "format"]
            .iter()
            .enumerate()
        {
            if header[i + 2] != number(&decl["shape"][*key])? {
                return Err(Error::Invalid("header shape alias"));
            }
        }
        let at = number(&v["logicalHeaderOffset"])?;
        if !headers.insert(at) {
            return Err(Error::Invalid("duplicate use header"));
        }
        let mut actual = [0; 32];
        packet.read_exact_at(at, &mut actual)?;
        for (i, n) in header.iter().enumerate() {
            if actual[i * 4..i * 4 + 4] != (*n as u32).to_le_bytes() {
                return Err(Error::Invalid("original header alias"));
            }
        }
        let mut expected = at
            .checked_add(32)
            .ok_or(Error::Invalid("header overflow"))?;
        let mut asset_offset = 0u64;
        let subs = array(&v["subresources"], 3584)?;
        let lengths = array(&decl["lengths"], 3584)?;
        if subs.len() != lengths.len() {
            return Err(Error::Invalid("use count"));
        }
        for (sv, len) in subs.iter().zip(lengths) {
            fields(sv, &["logicalOffset", "assetOffset", "length"])?;
            let start = number(&sv["logicalOffset"])?;
            let offset = number(&sv["assetOffset"])?;
            let length = number(&sv["length"])?;
            if start
                != expected
                    .checked_add(8)
                    .ok_or(Error::Invalid("subresource overflow"))?
                || offset != asset_offset
                || length != number(len)?
            {
                return Err(Error::Invalid("subresource order/length"));
            }
            let mut prefix = [0; 8];
            packet.read_exact_at(expected, &mut prefix)?;
            if u64::from_le_bytes(prefix) != length {
                return Err(Error::Invalid("original length alias"));
            }
            // b3ring S1b: a resident slot's levels are 0 bytes with no span.
            if length == 0 && spec.is_resident() {
                expected = start;
                continue;
            }
            let span = if fast {
                let idx = packet
                    .spans
                    .binary_search_by_key(&start, |s| s.logical)
                    .map_err(|_| Error::Invalid("use span absent"))?;
                &packet.spans[idx]
            } else {
                packet
                    .spans
                    .iter()
                    .find(|s| s.logical == start)
                    .ok_or(Error::Invalid("use span absent"))?
            };
            if span.asset.as_deref() != Some(id) || span.offset != offset || span.length != length {
                return Err(Error::Invalid("use asset/span alias"));
            }
            used.push((start, length));
            expected = start + length;
            asset_offset += length;
        }
        if asset_offset != spec.bytes() {
            return Err(Error::Invalid("full asset use"));
        }
        typed_uses.insert(
            at,
            PacketTextureUse {
                header: header
                    .iter()
                    .map(|n| *n as u32)
                    .collect::<Vec<_>>()
                    .try_into()
                    .map_err(|_| Error::Invalid("typed header"))?,
                declaration: decl.clone(),
            },
        );
    }
    used.sort_unstable();
    pixels.sort_unstable();
    if used != pixels {
        return Err(Error::Invalid("every pixel span needs one exact typed use"));
    }
    if used_assets != plan.specs.keys().cloned().collect() {
        return Err(Error::Invalid("unconsumed asset declaration"));
    }
    if let Some(identity) = composite {
        if identity != packet.sha || plan.logical.path != composite_label(&packet.sha) {
            return Err(Error::Invalid("composite logical identity"));
        }
    } else if cfg!(debug_assertions) {
        // deps 1209 loadhash (user decision 2026-12-09: no hash checks on load): the full
        // reconstruction SHA-256 of a whole-stream logical identity (the `D2R_LOGICAL_SHA=bytes`
        // debug mode, a bridge `StreamPacket::Original` packet, an offline store or test packet)
        // reads every logical byte (about 245-380 ms per Act). It is a debug-build check only; a
        // release build takes the logical identity as the metadata names it (the thin and every
        // payload were resolved against their own references above).
        let mut hash = Sha256::new();
        for span in packet.spans.iter() {
            source.check()?;
            // perfb PF3: hashed chunk by chunk, so a two-range or segmented span is not materialized.
            for chunk in span.data.chunks(span.offset, span.length).ok_or(Error::Invalid("span bounds"))? {
                hash.update(chunk);
            }
        }
        let actual: [u8; 32] = hash.finalize().into();
        if actual != packet.sha {
            return Err(Error::Invalid("full logical reconstruction SHA"));
        }
    }
    packet.uses = Arc::new(typed_uses);
    Ok(packet)
}

#[derive(Clone)]
pub struct WindowValidator {
    source: SourceCapability,
    store: SnapshotStore,
    store_root: PathBuf,
    input_root: PathBuf,
    terrain: PathBuf,
    base: Snapshot,
    base_json: Arc<Value>,
    original_json: Arc<Value>,
    world: VerifiedWorld,
}
#[derive(Clone)]
pub struct PreparedWindow {
    pub(crate) inner: Arc<WindowData>,
}
/// Immutable verified baseline resource owners, not live source authorization.
/// A restarted source epoch can retain these same allocations only with the
/// identical manifest, canonical source identity, store incarnation and Domain.
#[derive(Clone)]
pub struct BaseOwners {
    windows: Arc<[PreparedWindow]>,
    store: SnapshotStore,
    base: [u8; 32],
    source: [u8; 32],
}
impl BaseOwners {
    pub fn len(&self) -> usize {
        self.windows.len()
    }
    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }
    pub(crate) fn validate_for(&self, v: &WindowValidator) -> Result<()> {
        v.source.check()?;
        if self.base != v.base_sha256()
            || self.source != v.source.identity()
            || !self.store.same_store(&v.store)
        {
            return Err(Error::Invalid("baseline manifest/source/store ownership"));
        }
        for w in self.windows.iter() {
            w.inner.pin.check()?;
            if !w.inner.pin.same_domain(&v.source.domain()) {
                return Err(Error::Invalid("baseline Domain"));
            }
        }
        Ok(())
    }
}
pub(crate) struct WindowData {
    pub(crate) source: SourceCapability,
    pub(crate) key: String,
    pub(crate) row: Value,
    pub(crate) pin: Pin,
    pub(crate) packets: [EncodedPacket; 2],
    pub(crate) originals: [Snapshot; 3],
    pub(crate) _facts: Vec<Snapshot>,
}
impl WindowValidator {
    /// Prefetch plan only: the Reference values `validate` will request for
    /// this row, excluding asset payloads this store already retains. It reads
    /// only packet metadata JSON; every value is still verified by `validate`.
    pub fn prefetch_references(&self, row: &Value) -> Result<Vec<Reference>> {
        let mut out = Vec::new();
        for item in array(&row["inputs"], 16)? {
            match string(&item["encoding"])? {
                "texture-reference-v1" => {
                    let meta = Reference::parse(&item["reference"])?;
                    if meta.bytes > 16 * 1024 * 1024 || !Path::new(&meta.path).is_absolute() {
                        return Err(Error::Invalid("packet metadata bound/path"));
                    }
                    let j = parse_json(&std::fs::read(&meta.path)?)?;
                    let mut thin = Reference::parse(&j["thin"])?;
                    thin.path = relative(&self.store_root, &thin.path)?.to_string_lossy().to_string();
                    out.push(meta);
                    out.push(thin);
                    for v in j["assets"].as_object().ok_or(Error::Invalid("packet assets"))?.values() {
                        let spec = AssetSpec::from_packet_declaration(v)?;
                        // b3ring S1b: a resident slot has no payload to prefetch.
                        if spec.is_resident() || self.store.is_interned(spec.id())? {
                            continue;
                        }
                        out.push(Reference {
                            path: relative(&self.store_root, string(&v["path"])?)?.to_string_lossy().to_string(),
                            sha256: string(&v["payloadSHA256"])?.into(),
                            bytes: spec.bytes(),
                        });
                    }
                }
                "original-file" => out.push(Reference::parse(&item["reference"])?),
                _ => return Err(Error::Invalid("prefetch encoding")),
            }
        }
        Ok(out)
    }
    pub fn pin_base(&self, resolver: &mut dyn Resolver) -> Result<BaseOwners> {
        self.source.check()?;
        let rows = self
            .base_rows()
            .as_object()
            .ok_or(Error::Invalid("base rows"))?;
        if rows.is_empty() || rows.len() > 4096 {
            return Err(Error::Invalid("baseline owner count"));
        }
        let mut windows = Vec::new();
        for (key, row) in rows {
            windows.push(self.validate(resolver, key, row, None)?);
        }
        Ok(BaseOwners {
            windows: windows.into(),
            store: self.store.clone(),
            base: self.base_sha256(),
            source: self.source.identity(),
        })
    }
    pub fn new(
        source: SourceCapability,
        store: SnapshotStore,
        store_root: PathBuf,
        input_root: PathBuf,
        world: VerifiedWorld,
    ) -> Result<Self> {
        let base = world.base.clone();
        let original = world.original.clone();
        source.check()?;
        if !store.same_domain(&source.domain()) {
            return Err(Error::Invalid("store/source must share Domain"));
        }
        let b = parse_json(base.bytes())?;
        let o = parse_json(original.bytes())?;
        fields(
            &b,
            &[
                "schema",
                "sourceAssemblySHA256",
                "sourceTerrainRoot",
                "windows",
            ],
        )?;
        if b["schema"] != "d2r-source-stream-textures151/v1"
            || parse_sha(string(&b["sourceAssemblySHA256"])?)? != source.identity()
            || o["sourceAssemblySHA256"] != b["sourceAssemblySHA256"]
        {
            return Err(Error::Invalid("source catalog identity"));
        }
        let terrain = normalized(Path::new(string(&b["sourceTerrainRoot"])?))?;
        let store_root = normalized(&store_root)?;
        let input_root = normalized(&input_root)?;
        Ok(Self {
            source,
            store,
            store_root,
            input_root,
            terrain,
            base,
            base_json: Arc::new(b),
            original_json: Arc::new(o),
            world,
        })
    }
    pub fn source(&self) -> &SourceCapability {
        &self.source
    }
    pub fn base_sha256(&self) -> [u8; 32] {
        self.base.sha256()
    }
    pub fn base_rows(&self) -> &Value {
        &self.base_json["windows"]
    }
    pub fn active(&self) -> &Value {
        self.world.active()
    }
    pub fn demand_content(&self, key: &str, row: &Value) -> Result<[u8; 32]> {
        let j = json!({"baseManifestSHA256":self.base_sha256(),"source":self.source.identity(),"original":self.original_json["windows"][key],"encoded":row,"store":self.store_root});
        Ok(Sha256::digest(serde_json::to_vec(&j)?).into())
    }
    pub fn validate(
        &self,
        resolver: &mut dyn Resolver,
        key: &str,
        row: &Value,
        ticket: Option<&Ticket>,
    ) -> Result<PreparedWindow> {
        self.source.check()?;
        if let Some(t) = ticket {
            self.source.check_ticket(t)?;
            if t.key() != key || t.content() != self.demand_content(key, row)? {
                return Err(Error::Invalid("exact demand content"));
            }
        }
        fields(
            row,
            &[
                "storageSchema",
                "status",
                "sourceAssemblySHA256",
                "bounds",
                "inputs",
                "provenance",
            ],
        )?;
        if row["storageSchema"] != "d2r-source-window-textures151/v1"
            || row["status"] != "prepared-original-inputs"
            || parse_sha(string(&row["sourceAssemblySHA256"])?)? != self.source.identity()
        {
            return Err(Error::Invalid("window/source schema"));
        }
        let (x, z) = key.split_once('-').ok_or(Error::Invalid("window key"))?;
        let x: u32 = x.parse().map_err(|_| Error::Invalid("window x"))?;
        let z: u32 = z.parse().map_err(|_| Error::Invalid("window z"))?;
        if format!("{x}-{z}") != key
            || x % 16 != 0
            || z % 16 != 0
            || row["bounds"]
                != json!([
                    u64::from(x) * 10,
                    u64::from(z) * 10,
                    (u64::from(x) + 16) * 10,
                    (u64::from(z) + 16) * 10
                ])
        {
            return Err(Error::Invalid("key/bounds"));
        }
        let old = &self.original_json["windows"][key];
        let old_files = array(&old["files"], 5)?;
        if old_files.len() != 5 || old["bounds"] != row["bounds"] {
            return Err(Error::Invalid("original complete row"));
        }
        fields(&row["provenance"], &["legacyRowSHA256", "metadata"])?;
        if string(&row["provenance"]["legacyRowSHA256"])? != digest(old)? {
            return Err(Error::Invalid("original row SHA"));
        }
        let mut meta = old
            .as_object()
            .ok_or(Error::Invalid("original row object"))?
            .clone();
        for k in ["files", "status", "sourceAssemblySHA256", "bounds"] {
            meta.remove(k);
        }
        if row["provenance"]["metadata"] != Value::Object(meta) {
            return Err(Error::Invalid("original metadata"));
        }
        let mut roles = BTreeMap::new();
        for item in array(&row["inputs"], 5)? {
            let role = string(&item["role"])?;
            if roles.insert(role, item).is_some() {
                return Err(Error::Invalid("duplicate role"));
            }
        }
        let names = [
            "bank",
            "foliage",
            "grass-runtime",
            "grass-input",
            "source-wind",
        ];
        if roles.len() != 5 || names.iter().any(|k| !roles.contains_key(k)) {
            return Err(Error::Invalid("complete five roles required"));
        }
        let grass = self.terrain.join(format!("grass-height-{key}"));
        let expected = [
            self.terrain.join(format!("draw-{key}/packet.bin")),
            self.terrain.join(format!("foliage/draw-{key}/packet.bin")),
            grass.join("runtime-grass.d12"),
            grass.join("input.d12"),
            grass.join("source-wind.d12"),
        ];
        let mut plans = Vec::new();
        let mut originals = Vec::new();
        let mut all = BTreeMap::new();
        for (i, name) in names.iter().enumerate() {
            self.source.check()?;
            let item = roles[name];
            let oldref = source_row_ref(&old_files[i], &self.input_root)?;
            if !same_path(&oldref.path, &expected[i])? {
                return Err(Error::Invalid("source role path"));
            }
            if i < 2 {
                fields(
                    item,
                    &[
                        "role",
                        "encoding",
                        "reference",
                        "logical",
                        "provenance",
                        "storeRoot",
                    ],
                )?;
                fields(&item["logical"], &["sha256", "bytes"])?;
                fields(&item["provenance"], &["sourcePacket", "converterSHA256"])?;
                parse_sha(string(&item["provenance"]["converterSHA256"])?)?;
                if item["encoding"] != "texture-reference-v1"
                    || !same_path(string(&item["storeRoot"])?, &self.store_root)?
                {
                    return Err(Error::Invalid("encoding/store unsupported"));
                }
                let proven = Reference::parse(&item["provenance"]["sourcePacket"])?;
                if proven.sha256 != oldref.sha256
                    || proven.bytes != oldref.bytes
                    || !same_path(&proven.path, &expected[i])?
                {
                    return Err(Error::Invalid("source packet reference"));
                }
                let plan = plan_packet(resolver, item, &self.store_root, &self.source)?;
                for (id, spec) in &plan.specs {
                    let decl = &plan.json["assets"][id];
                    if let Some((prior, _)) = all.get(id) {
                        if prior != decl {
                            return Err(Error::Invalid("cross-packet typed alias"));
                        }
                    } else {
                        all.insert(id.clone(), (decl.clone(), spec.clone()));
                    }
                }
                plans.push(plan);
            } else {
                fields(item, &["role", "encoding", "reference"])?;
                let r = Reference::parse(&item["reference"])?;
                if item["encoding"] != "original-file"
                    || r.sha256 != oldref.sha256
                    || r.bytes != oldref.bytes
                    || !same_path(&r.path, &expected[i])?
                {
                    return Err(Error::Invalid("original role identity"));
                }
                originals.push(acquire(resolver, &r)?);
            }
        }
        // b3ring S1b: resident slots (0 bytes) have no payload: not reserved, not acquired.
        let reservation = self
            .store
            .reserve(&all.values().filter(|(_, s)| !s.is_resident()).map(|(_, s)| s.clone()).collect::<Vec<_>>())?;
        let mut inputs = Vec::new();
        let mut payloads = BTreeMap::new();
        for (id, (decl, spec)) in all {
            self.source.check()?;
            if spec.is_resident() {
                continue;
            }
            let r = Reference {
                path: relative(&self.store_root, string(&decl["path"])?)?
                    .to_string_lossy()
                    .to_string(),
                sha256: string(&decl["payloadSHA256"])?.into(),
                bytes: spec.bytes(),
            };
            let s = if let Some(cached) = reservation.cached(spec.id())? {
                cached
            } else {
                acquire(resolver, &r)?
            };
            payloads.insert(id, s.clone());
            inputs.push((spec, s));
        }
        let pin = reservation.complete(&inputs)?;
        // Read through the admitted interned allocation, not a duplicate acquisition.
        for (id, snapshot) in &mut payloads {
            *snapshot = pin.snapshot(parse_sha(id)?)?.clone();
        }
        drop(inputs);
        let mut packets = Vec::new();
        for plan in plans {
            packets.push(resolve_packet(plan, resolver, &payloads, &self.source)?);
        }
        self.source.check()?;
        if let Some(t) = ticket {
            self.source.check_ticket(t)?;
        }
        Ok(PreparedWindow {
            inner: Arc::new(WindowData {
                source: self.source.clone(),
                key: key.into(),
                row: row.clone(),
                pin,
                packets: packets
                    .try_into()
                    .map_err(|_| Error::Invalid("two packet roles"))?,
                originals: originals
                    .try_into()
                    .map_err(|_| Error::Invalid("three original roles"))?,
                _facts: self.world.facts(),
            }),
        })
    }
}
impl PreparedWindow {
    pub fn check(&self) -> Result<()> {
        self.inner.source.check()?;
        self.inner.pin.check()?;
        Ok(())
    }
    pub fn check_ticket(&self, ticket: &Ticket) -> Result<()> {
        self.check()?;
        self.inner.source.check_ticket(ticket)?;
        if ticket.key() != self.key() {
            return Err(Error::Invalid("prepared key"));
        }
        Ok(())
    }
    pub fn source(&self) -> &SourceCapability {
        &self.inner.source
    }
    pub fn key(&self) -> &str {
        &self.inner.key
    }
    pub fn row(&self) -> &Value {
        &self.inner.row
    }
    pub fn pin(&self) -> Result<Pin> {
        self.check()?;
        Ok(self.inner.pin.clone())
    }
    pub fn packet(&self, index: usize) -> Result<&EncodedPacket> {
        self.check()?;
        self.inner
            .packets
            .get(index)
            .ok_or(Error::Invalid("packet role"))
    }
    pub fn original(&self, index: usize) -> Result<&Snapshot> {
        self.check()?;
        self.inner
            .originals
            .get(index)
            .ok_or(Error::Invalid("original role"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ranged_packet() -> EncodedPacket {
        let b = AssetBytes::new("range-fixture", (0u8..64).collect::<Vec<_>>());
        let s = Snapshot::admit(&b, 64, b.sha256()).unwrap();
        EncodedPacket {
            spans: vec![
                Span {
                    logical: 0,
                    offset: 7,
                    length: 9,
                    data: s.clone(),
                    asset: None,
                },
                Span {
                    logical: 9,
                    offset: 32,
                    length: 16,
                    data: s.clone(),
                    asset: None,
                },
                Span {
                    logical: 25,
                    offset: 0,
                    length: 7,
                    data: s,
                    asset: None,
                },
            ]
            .into(),
            bytes: 32,
            sha: [0; 32],
            _facts: Vec::new().into(),
            uses: Arc::new(BTreeMap::new()),
            meshes: None,
        }
    }
    #[test]
    fn view_ranges_preserve_noncontiguous_backing() {
        let p = ranged_packet();
        let expected: Vec<u8> = (7..16).chain(32..48).chain(0..7).collect();
        for start in 0..32 {
            for n in 0..=32 - start {
                let parts = p.ranges(start, n).unwrap();
                let got: Vec<u8> = parts
                    .iter()
                    .flat_map(|p| {
                        p.data.bytes()[p.offset as usize..(p.offset + p.length) as usize]
                            .iter()
                            .copied()
                    })
                    .collect();
                assert_eq!(got, &expected[start as usize..(start + n) as usize]);
                assert!(
                    parts
                        .iter()
                        .all(|r| r.data.same_allocation(&p.spans[0].data))
                );
            }
        }
    }
    #[test]
    fn view_range_overflow_rejects() {
        let p = ranged_packet();
        assert!(p.ranges(u64::MAX, 2).is_err());
        assert!(p.ranges(31, 2).is_err());
        assert!(p.ranges(33, 0).is_err());
    }
    #[test]
    fn empty_view_at_end_has_no_copy() {
        assert!(ranged_packet().ranges(32, 0).unwrap().is_empty());
    }
    #[test]
    fn duplicate_nested_key_rejects() {
        assert!(parse_json(br#"{"a":{"x":1,"x":2}}"#).is_err());
    }
    #[test]
    fn escaped_duplicate_key_rejects() {
        assert!(parse_json(br#"{"a":1,"\u0061":1}"#).is_err());
    }
    #[test]
    fn trailing_json_rejects() {
        assert!(parse_json(b"{} false").is_err());
    }
    #[test]
    fn preserves_fullwidth_integer() {
        assert_eq!(
            parse_json(b"18446744073709551615").unwrap(),
            json!(u64::MAX)
        );
    }
    #[test]
    fn path_escape_rejects() {
        for p in ["../asset", "/absolute", "a/../b", ""] {
            assert!(relative(Path::new("root"), p).is_err());
        }
    }
    #[test]
    fn reference_extra_fields_and_bounds_reject() {
        let mut r = json!({"path":"file","sha256":"0".repeat(64),"bytes":1});
        assert!(Reference::parse(&r).is_ok());
        r["unknown"] = json!(1);
        assert!(Reference::parse(&r).is_err());
        r.as_object_mut().unwrap().remove("unknown");
        r["bytes"] = json!(MAX_REFERENCE_BYTES + 1);
        assert!(Reference::parse(&r).is_err());
    }
    #[test]
    fn prep_fast_resolve_binary_search_and_hex() {
        assert_eq!(PREP_FAST_RESOLVE_ENV, "D2R_PREP_FAST_RESOLVE");
        assert!(prep_fast_resolve_on());
        let sha: [u8; 32] = std::array::from_fn(|i| (i as u8).wrapping_mul(13).wrapping_add(7));
        let stack = hex_sha256_stack(&sha);
        let fast = std::str::from_utf8(&stack).unwrap();
        let slow = crate::generation::stream_source::hex(sha);
        assert_eq!(fast, slow);
        let p = ranged_packet();
        for s in p.spans.iter() {
            let idx = p.spans.binary_search_by_key(&s.logical, |x| x.logical).unwrap();
            assert_eq!(p.spans[idx].logical, s.logical);
            assert_eq!(p.spans[idx].length, s.length);
        }
        assert!(p.spans.binary_search_by_key(&1, |x| x.logical).is_err());
    }
}

/// The reader's bound on the assets one texture packet declares. It was an authored
/// sanity bound of 512 (no original or GPU source; the renderer binds per draw, no slot array). Act V town windows
/// (Harrogath, level 109) declare more, and every such window was refused (`asset count`), so the town drew black.
/// 4096 is the new AUTHORED bound. `D2R_PACKET_ASSETS=0`: 512, as before.
pub(crate) fn packet_asset_bound() -> usize {
    static BOUND: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *BOUND.get_or_init(|| if std::env::var("D2R_PACKET_ASSETS").is_ok_and(|v| v.trim() == "0") { 512 } else { 4096 })
}
