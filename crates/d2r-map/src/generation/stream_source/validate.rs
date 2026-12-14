//! Generated-world equivalent of `encoded::WindowValidator`: the same five-role
//! graph checks and the same `PreparedWindow` (typed texture payloads interned
//! in the world's `SnapshotStore`, packets reconstructed and SHA-verified by
//! `encoded::resolve_packet`), with the catalogue of produced windows in place
//! of the pinned native-host17 manifest and disk path identities.
use super::{GeneratedWorld, Result, WindowKey, hex, invalid, world::ROW_STATUS};
use super::world::{ROW_SCHEMA, runtime_grass_snapshot_label};
use super::store::{CONTENT_PREFIX, content_label};
use crate::{
    authority::{AssetSpec, SourceCapability, Ticket, parse_sha},
    encoded::{
        self, EncodedPacket, PacketPlan, PreparedWindow, Reference, Resolver, WindowData, fields,
        number, parse_json, resolve_packet, string,
    },
    snapshot::Snapshot,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Arc};

const ROLES: [&str; 5] = ["bank", "foliage", "grass-runtime", "grass-input", "source-wind"];

fn acquire(resolver: &mut dyn Resolver, r: &Reference) -> Result<Snapshot> {
    let s = resolver.resolve(r)?;
    if s.len() != r.bytes || s.sha256() != parse_sha(&r.sha256)? {
        return invalid("resolver reference mismatch");
    }
    Ok(s)
}

#[derive(Clone)]
pub struct GeneratedValidator {
    world: GeneratedWorld,
    source: SourceCapability,
}
impl GeneratedValidator {
    pub(crate) fn new(world: GeneratedWorld) -> Self {
        let source = world.inner.authority.source();
        Self { world, source }
    }
    pub fn world(&self) -> &GeneratedWorld {
        &self.world
    }
    pub fn source(&self) -> &SourceCapability {
        &self.source
    }
    fn header(&self, key: &str, row: &Value) -> Result<WindowKey> {
        fields(row, &["storageSchema", "status", "worldSHA256", "bounds", "inputs", "provenance"])?;
        if row["storageSchema"] != ROW_SCHEMA
            || row["status"] != ROW_STATUS
            || parse_sha(string(&row["worldSHA256"])?)? != self.source.identity()
        {
            return invalid("generated window/world schema");
        }
        let k = WindowKey::parse(key)?;
        if row["bounds"] != k.bounds_json() {
            return invalid("generated key/bounds");
        }
        Ok(k)
    }
    /// Demand content hash (ticket content) of a structurally valid row.
    pub fn demand_content(&self, key: &str, row: &Value) -> Result<[u8; 32]> {
        self.header(key, row)?;
        // bank_template: the bytes of `json!({"schema":..,"world":..,"key":key,"row":row})` (serde_json
        // objects are key-sorted maps: key, row, schema, world), streamed into the hasher from a
        // borrowed row: no copy of the row's Value and no serialized buffer.
        let mut h = HashWriter(Sha256::new());
        write_demand(&mut h, key, row, hex(self.source.identity()))?;
        Ok(h.0.finalize().into())
    }
    /// loadperf Report 79: compute both `json_len(row)` and `demand_content(key, row)` in a
    /// single streaming JSON pass.
    pub(crate) fn demand_len_and_content(&self, key: &str, row: &Value) -> Result<(usize, [u8; 32])> {
        self.header(key, row)?;
        demand_len_and_content_raw(key, row, self.source.identity())
    }
    /// loadperf Report 79: O(1) lookup of the `(len, demand_content)` memo precomputed on the
    /// producer thread in `GeneratedWorld::add_stream_window_arc` when `row` is the exact
    /// shared `Arc<Value>` stored in the catalogue (`Arc::ptr_eq`). deps 1209 (user decision
    /// 2026-12-09: no hashing on load): an equal row in another allocation (a caller that moved
    /// the row into a fresh `Arc`, as the Bestiary stage load publishes it) compares deeply, as
    /// the driver's own row memo does, instead of hashing the row a second time.
    pub(crate) fn cached_demand_memo(&self, key: &str, row: &Arc<Value>) -> Option<(usize, [u8; 32])> {
        let k = WindowKey::parse(key).ok()?;
        let c = self.world.inner.lock().ok()?;
        let e = c.rows.get(&k)?;
        if Arc::ptr_eq(&e.row, row) || *e.row == **row {
            e.demand_memo
        } else {
            None
        }
    }
    /// stream-row-limit 1210: whether `row` is the world catalogue's own row of `key` (the same
    /// shared allocation, or an equal one). A demand snapshot references such a row instead of
    /// carrying it (`driver::demand_reference_bytes`).
    pub(crate) fn is_catalogued(&self, key: &str, row: &Arc<Value>) -> bool {
        let Ok(k) = WindowKey::parse(key) else { return false };
        let Ok(c) = self.world.inner.lock() else { return false };
        c.rows.get(&k).is_some_and(|e| Arc::ptr_eq(&e.row, row) || *e.row == **row)
    }
    /// Generated authority: only the exact catalogued row of `key` prepares.
    /// Returns the catalogue sequence at which it was admitted.
    pub fn catalogued(&self, key: &str, row: &Value) -> Result<u64> {
        let k = self.header(key, row)?;
        let c = self.world.inner.lock()?;
        match c.rows.get(&k) {
            Some(e) if *e.row == *row => Ok(e.sequence),
            Some(_) => invalid("row differs from the generated catalogue"),
            None => invalid("window absent from the generated catalogue"),
        }
    }
    /// loadperf Report 79: O(1) `Arc::ptr_eq` fast path for `catalogued` on the prepare worker.
    pub(crate) fn catalogued_arc(&self, key: &str, row: &Arc<Value>) -> Result<u64> {
        let k = self.header(key, row)?;
        let c = self.world.inner.lock()?;
        match c.rows.get(&k) {
            Some(e) if Arc::ptr_eq(&e.row, row) || *e.row == **row => Ok(e.sequence),
            Some(_) => invalid("row differs from the generated catalogue"),
            None => invalid("window absent from the generated catalogue"),
        }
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
                return invalid("exact demand content");
            }
        }
        self.header(key, row)?;
        let items = row["inputs"].as_array().ok_or(encoded::Error::Invalid("inputs"))?;
        let mut roles = BTreeMap::new();
        for item in items {
            if roles.insert(string(&item["role"])?, item).is_some() {
                return invalid("duplicate role");
            }
        }
        if items.len() != 5 || roles.len() != 5 || ROLES.iter().any(|r| !roles.contains_key(r)) {
            return invalid("complete five roles required");
        }
        // Grass-input content identity: a generated content label must name the
        // referenced SHA-256 exactly; the bytes are then admitted against that
        // SHA-256 and size (acquire), as a disk-backed reference would be.
        let input_ref = Reference::parse(&roles["grass-input"]["reference"])?;
        if input_ref.path.starts_with(CONTENT_PREFIX) && input_ref.path != content_label(&parse_sha(&input_ref.sha256)?) {
            return invalid("grass-input label names other content");
        }
        let mut plans = Vec::new();
        let mut originals = Vec::new();
        let mut all: BTreeMap<String, (Value, AssetSpec)> = BTreeMap::new();
        for (i, name) in ROLES.iter().enumerate() {
            self.source.check()?;
            let item = roles[name];
            if i < 2 {
                fields(item, &["role", "encoding", "reference", "logical"])?;
                fields(&item["logical"], &["sha256", "bytes"])?;
                if item["encoding"] != "texture-reference-v1" {
                    return invalid("generated packet encoding");
                }
                let reference = Reference::parse(&item["reference"])?;
                if reference.bytes > 16 * 1024 * 1024 {
                    return invalid("packet metadata bound");
                }
                let metadata = acquire(resolver, &reference)?;
                let j = parse_json(metadata.bytes())?;
                fields(&j, &["schema", "legacy", "thin", "assets", "spans", "textureUses", "qualification", "meshIds1209"][..if j.get("meshIds1209").is_some() { 8 } else { 7 }])?;
                if j["schema"] != "d2r-texture-packet151/v1" {
                    return invalid("packet schema");
                }
                let logical = Reference::parse(&j["legacy"])?;
                if logical.bytes != number(&item["logical"]["bytes"])?
                    || logical.sha256 != string(&item["logical"]["sha256"])?
                {
                    return invalid("logical packet identity");
                }
                fields(&j["thin"], &["path", "sha256", "bytes"])?;
                let thin = Reference::parse(&j["thin"])?;
                let assets = j["assets"].as_object().ok_or(encoded::Error::Invalid("packet assets"))?;
                if assets.len() > crate::encoded::packet_asset_bound() {
                    return invalid("asset count");
                }
                let mut specs = BTreeMap::new();
                for (id, v) in assets {
                    if string(&v["id"])? != id {
                        return invalid("asset key alias");
                    }
                    let spec = AssetSpec::from_packet_declaration(v)?;
                    if let Some((prior, _)) = all.get(id) {
                        if prior != v {
                            return invalid("cross-packet typed alias");
                        }
                    } else {
                        all.insert(id.clone(), (v.clone(), spec.clone()));
                    }
                    specs.insert(id.clone(), spec);
                }
                plans.push(PacketPlan { metadata, json: j, thin, specs, logical });
            } else {
                fields(item, &["role", "encoding", "reference"])?;
                if item["encoding"] != "original-file" {
                    return invalid("original role encoding");
                }
                originals.push(acquire(resolver, &Reference::parse(&item["reference"])?)?);
            }
        }
        if originals[1].len() != input_ref.bytes || originals[1].sha256() != parse_sha(&input_ref.sha256)? {
            return invalid("grass-input content identity");
        }
        if runtime_grass_snapshot_label(&originals[0])? != input_ref.path {
            return invalid("runtime grass does not name this grass input");
        }
        let store = &self.world.inner.store;
        // b3ring S1b: resident slots (0 bytes) have no payload: not reserved, not acquired.
        let reservation = store.reserve(&all.values().filter(|(_, s)| !s.is_resident()).map(|(_, s)| s.clone()).collect::<Vec<_>>())?;
        let mut inputs = Vec::new();
        let mut payloads = BTreeMap::new();
        for (id, (decl, spec)) in all {
            self.source.check()?;
            if spec.is_resident() {
                continue;
            }
            let s = if let Some(cached) = reservation.cached(spec.id())? {
                cached
            } else {
                let sha = string(&decl["payloadSHA256"])?;
                acquire(resolver, &Reference {
                    path: content_label(&parse_sha(sha)?),
                    sha256: sha.into(),
                    bytes: spec.bytes(),
                })?
            };
            payloads.insert(id, s.clone());
            inputs.push((spec, s));
        }
        let pin = reservation.complete(&inputs)?;
        for (id, snapshot) in &mut payloads {
            *snapshot = pin.snapshot(parse_sha(id)?)?.clone();
        }
        drop(inputs);
        let mut packets: Vec<EncodedPacket> = Vec::new();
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
                packets: packets.try_into().map_err(|_| encoded::Error::Invalid("two packet roles"))?,
                originals: originals.try_into().map_err(|_| encoded::Error::Invalid("three original roles"))?,
                _facts: vec![self.world.inner.descriptor.clone()],
            }),
        })
    }

    /// loadperf Report 85: parallel `bank`/`foliage` metadata JSON parse + `resolve_packet`
    /// and O(1) `Arc::ptr_eq` cached demand hash verification during prepare (`D2R_PREP_PAR_VALIDATE=0` off).
    pub(crate) fn validate_arc(
        &self,
        store: &super::ContentStore,
        key: &str,
        row: &Arc<Value>,
        ticket: &Ticket,
    ) -> Result<PreparedWindow> {
        struct TicketResolver<'a> {
            source: &'a SourceCapability,
            ticket: &'a Ticket,
            inner: super::ContentStore,
        }
        impl Resolver for TicketResolver<'_> {
            fn resolve(&mut self, r: &Reference) -> Result<Snapshot> {
                self.source.check_ticket(self.ticket)?;
                let v = self.inner.resolve(r)?;
                self.source.check_ticket(self.ticket)?;
                Ok(v)
            }
        }
        self.source.check()?;
        self.source.check_ticket(ticket)?;
        let expected_content = if demand_row_memo_on() {
            match self.cached_demand_memo(key, row) {
                Some((_, sha)) => {
                    self.header(key, row)?;
                    sha
                }
                None => self.demand_content(key, row)?,
            }
        } else {
            self.demand_content(key, row)?
        };
        if ticket.key() != key || ticket.content() != expected_content {
            return invalid("exact demand content");
        }
        self.header(key, row)?;
        let items = row["inputs"].as_array().ok_or(encoded::Error::Invalid("inputs"))?;
        let mut roles = BTreeMap::new();
        for item in items {
            if roles.insert(string(&item["role"])?, item).is_some() {
                return invalid("duplicate role");
            }
        }
        if items.len() != 5 || roles.len() != 5 || ROLES.iter().any(|r| !roles.contains_key(r)) {
            return invalid("complete five roles required");
        }
        let input_ref = Reference::parse(&roles["grass-input"]["reference"])?;
        if input_ref.path.starts_with(CONTENT_PREFIX) && input_ref.path != content_label(&parse_sha(&input_ref.sha256)?) {
            return invalid("grass-input label names other content");
        }
        let mut resolver = TicketResolver { source: &self.source, ticket, inner: store.clone() };
        let mut meta_snaps: Vec<(Snapshot, &Value)> = Vec::with_capacity(2);
        let mut originals = Vec::with_capacity(3);
        for (i, name) in ROLES.iter().enumerate() {
            self.source.check()?;
            let item = roles[name];
            if i < 2 {
                fields(item, &["role", "encoding", "reference", "logical"])?;
                fields(&item["logical"], &["sha256", "bytes"])?;
                if item["encoding"] != "texture-reference-v1" {
                    return invalid("generated packet encoding");
                }
                let reference = Reference::parse(&item["reference"])?;
                if reference.bytes > 16 * 1024 * 1024 {
                    return invalid("packet metadata bound");
                }
                let metadata = acquire(&mut resolver, &reference)?;
                meta_snaps.push((metadata, item));
            } else {
                fields(item, &["role", "encoding", "reference"])?;
                if item["encoding"] != "original-file" {
                    return invalid("original role encoding");
                }
                originals.push(acquire(&mut resolver, &Reference::parse(&item["reference"])?)?);
            }
        }
        let parse_one = |metadata: Snapshot, item: &Value| -> Result<(PacketPlan, Vec<(String, Value, AssetSpec)>)> {
            let j = parse_json(metadata.bytes())?;
            fields(&j, &["schema", "legacy", "thin", "assets", "spans", "textureUses", "qualification", "meshIds1209"][..if j.get("meshIds1209").is_some() { 8 } else { 7 }])?;
            if j["schema"] != "d2r-texture-packet151/v1" {
                return invalid("packet schema");
            }
            let logical = Reference::parse(&j["legacy"])?;
            if logical.bytes != number(&item["logical"]["bytes"])?
                || logical.sha256 != string(&item["logical"]["sha256"])?
            {
                return invalid("logical packet identity");
            }
            fields(&j["thin"], &["path", "sha256", "bytes"])?;
            let thin = Reference::parse(&j["thin"])?;
            let assets = j["assets"].as_object().ok_or(encoded::Error::Invalid("packet assets"))?;
            if assets.len() > crate::encoded::packet_asset_bound() {
                return invalid("asset count");
            }
            let mut specs = BTreeMap::new();
            let mut decls = Vec::with_capacity(assets.len());
            for (id, v) in assets {
                if string(&v["id"])? != id {
                    return invalid("asset key alias");
                }
                let spec = AssetSpec::from_packet_declaration(v)?;
                specs.insert(id.clone(), spec.clone());
                decls.push((id.clone(), v.clone(), spec));
            }
            Ok((PacketPlan { metadata, json: j, thin, specs, logical }, decls))
        };
        let (m1_snap, m1_item) = meta_snaps.pop().unwrap();
        let (m0_snap, m0_item) = meta_snaps.pop().unwrap();
        let (r0, r1) = std::thread::scope(|sc| {
            let h1 = sc.spawn(move || parse_one(m1_snap, m1_item));
            let r0 = parse_one(m0_snap, m0_item);
            let r1 = h1.join().unwrap_or_else(|_| invalid("validate parse worker panicked"));
            (r0, r1)
        });
        let (plan0, decls0) = r0?;
        let (plan1, decls1) = r1?;
        let mut all: BTreeMap<String, (Value, AssetSpec)> = BTreeMap::new();
        for (id, v, spec) in decls0.into_iter().chain(decls1) {
            if let Some((prior, _)) = all.get(&id) {
                if *prior != v {
                    return invalid("cross-packet typed alias");
                }
            } else {
                all.insert(id, (v, spec));
            }
        }
        if originals[1].len() != input_ref.bytes || originals[1].sha256() != parse_sha(&input_ref.sha256)? {
            return invalid("grass-input content identity");
        }
        if runtime_grass_snapshot_label(&originals[0])? != input_ref.path {
            return invalid("runtime grass does not name this grass input");
        }
        let store_pin = &self.world.inner.store;
        let reservation = store_pin.reserve(&all.values().filter(|(_, s)| !s.is_resident()).map(|(_, s)| s.clone()).collect::<Vec<_>>())?;
        let mut inputs = Vec::new();
        let mut payloads = BTreeMap::new();
        for (id, (decl, spec)) in all {
            self.source.check()?;
            if spec.is_resident() {
                continue;
            }
            let s = if let Some(cached) = reservation.cached(spec.id())? {
                cached
            } else {
                let sha = string(&decl["payloadSHA256"])?;
                acquire(&mut resolver, &Reference {
                    path: content_label(&parse_sha(sha)?),
                    sha256: sha.into(),
                    bytes: spec.bytes(),
                })?
            };
            payloads.insert(id, s.clone());
            inputs.push((spec, s));
        }
        let pin = reservation.complete(&inputs)?;
        for (id, snapshot) in &mut payloads {
            *snapshot = pin.snapshot(parse_sha(id)?)?.clone();
        }
        drop(inputs);
        let payloads_ref = &payloads;
        let source_ref = &self.source;
        let (p0, p1) = std::thread::scope(|sc| {
            let mut r1 = TicketResolver { source: source_ref, ticket, inner: store.clone() };
            let h1 = sc.spawn(move || resolve_packet(plan1, &mut r1, payloads_ref, source_ref));
            let p0 = resolve_packet(plan0, &mut resolver, payloads_ref, source_ref);
            let p1 = h1.join().unwrap_or_else(|_| invalid("validate resolve worker panicked"));
            (p0, p1)
        });
        let packets: [EncodedPacket; 2] = [p0?, p1?];
        self.source.check()?;
        self.source.check_ticket(ticket)?;
        Ok(PreparedWindow {
            inner: Arc::new(WindowData {
                source: self.source.clone(),
                key: key.into(),
                row: (**row).clone(),
                pin,
                packets,
                originals: originals.try_into().map_err(|_| encoded::Error::Invalid("three original roles"))?,
                _facts: vec![self.world.inner.descriptor.clone()],
            }),
        })
    }
}

/// bank_template: writes the demand-content bytes (see [`GeneratedValidator::demand_content`]).
fn write_demand(w: impl std::io::Write, key: &str, row: &Value, world: String) -> Result<()> {
    #[derive(serde::Serialize)]
    struct Demand<'a> {
        key: &'a str,
        row: &'a Value,
        schema: &'static str,
        world: String,
    }
    serde_json::to_writer(w, &Demand { key, row, schema: "d2r-generated-demand908/v1", world }).map_err(encoded::Error::from)?;
    Ok(())
}
/// loadperf Report 79: `D2R_DEMAND_ROW_MEMO=0` disables off-frame producer pre-hashing
/// and single-pass `demand_len_and_content` in `publish_ranked_deferred`.
pub const DEMAND_ROW_MEMO_ENV: &str = "D2R_DEMAND_ROW_MEMO";
pub(crate) fn demand_row_memo_for(v: Option<&str>) -> bool {
    v.map(str::trim) != Some("0")
}
pub(crate) fn demand_row_memo_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| demand_row_memo_for(std::env::var(DEMAND_ROW_MEMO_ENV).ok().as_deref()))
}

/// loadperf Report 85: parallel `bank`/`foliage` metadata admit in `add_window_with` and
/// parallel `packet.json` parse + `resolve_packet` + O(1) demand memo check in `validate_arc`.
/// Off: `D2R_PREP_PAR_VALIDATE=0`.
pub const PREP_PAR_VALIDATE_ENV: &str = "D2R_PREP_PAR_VALIDATE";
pub(crate) fn prep_par_validate_for(v: Option<&str>) -> bool {
    v.map(str::trim) != Some("0")
}
pub(crate) fn prep_par_validate_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| prep_par_validate_for(std::env::var(PREP_PAR_VALIDATE_ENV).ok().as_deref()))
}

/// loadperf Report 79: streams the exact bytes of `write_demand` into SHA-256 while counting
/// `json_len(row)` in a single pass.
pub(crate) fn demand_len_and_content_raw(key: &str, row: &Value, world_id: [u8; 32]) -> Result<(usize, [u8; 32])> {
    struct HashCountWriter<'a> {
        sha: &'a mut Sha256,
        count: usize,
    }
    impl std::io::Write for HashCountWriter<'_> {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.sha.update(b);
            self.count += b.len();
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut sha = Sha256::new();
    sha.update(br#"{"key":"#);
    serde_json::to_writer(&mut HashWriterRef(&mut sha), key).map_err(encoded::Error::from)?;
    sha.update(br#","row":"#);
    let mut hc = HashCountWriter { sha: &mut sha, count: 0 };
    serde_json::to_writer(&mut hc, row).map_err(encoded::Error::from)?;
    let row_len = hc.count;
    sha.update(br#","schema":"d2r-generated-demand908/v1","world":"#);
    let world = hex(world_id);
    serde_json::to_writer(&mut HashWriterRef(&mut sha), &world).map_err(encoded::Error::from)?;
    sha.update(b"}");
    Ok((row_len, sha.finalize().into()))
}

struct HashWriterRef<'a>(&'a mut Sha256);
impl std::io::Write for HashWriterRef<'_> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.update(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// bank_template: `io::Write` that feeds a SHA-256.
struct HashWriter(Sha256);
impl std::io::Write for HashWriter {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.update(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
/// bank_template: length of `serde_json::to_vec(v)` without building it.
pub(crate) fn json_len(v: &Value) -> Result<usize> {
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0 += b.len();
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut c = Count(0);
    serde_json::to_writer(&mut c, v).map_err(encoded::Error::from)?;
    Ok(c.0)
}

#[cfg(test)]
mod demand_tests {
    use super::*;
    use serde_json::json;
    /// bank_template: the streamed demand hash and length equal the former `json!` + `to_vec` form.
    #[test]
    fn streamed_demand_hash_equals_the_json_form() {
        let row = json!({"storageSchema":"s","bounds":[1,2,3,4],"inputs":[{"role":"bank","x":1.5}],
            "provenance":{"bankDraws":[{"world":[1.0,-2.25e-7,3.0],"entity":"a\"b\u{e9}"}]}});
        let world = hex([7u8; 32]);
        let old = serde_json::to_vec(&json!({"schema":"d2r-generated-demand908/v1","world":world,"key":"16-0","row":row})).unwrap();
        let mut new = Vec::new();
        write_demand(&mut new, "16-0", &row, world).unwrap();
        assert_eq!(old, new);
        assert_eq!(json_len(&row).unwrap(), serde_json::to_vec(&row).unwrap().len());
    }

    #[test]
    fn demand_len_and_content_matches_legacy_exact() {
        assert!(demand_row_memo_for(None));
        assert!(demand_row_memo_for(Some("1")));
        assert!(!demand_row_memo_for(Some("0")));
        let row = json!({
            "storageSchema": "s",
            "bounds": [1, 2, 3, 4],
            "inputs": [{"role": "bank", "x": 1.5}],
            "provenance": {"bankDraws": [{"world": [1.0, -2.25e-7, 3.0], "entity": "a\"b\u{e9}\\n"}]}
        });
        let world_id = [7u8; 32];
        let mut h = HashWriter(Sha256::new());
        write_demand(&mut h, "16-0", &row, hex(world_id)).unwrap();
        let want_hash: [u8; 32] = h.0.finalize().into();
        let want_len = json_len(&row).unwrap();
        let (got_len, got_hash) = demand_len_and_content_raw("16-0", &row, world_id).unwrap();
        assert_eq!(got_len, want_len);
        assert_eq!(got_hash, want_hash);
    }

    #[test]
    fn prep_par_validate_gate() {
        assert!(prep_par_validate_for(None));
        assert!(prep_par_validate_for(Some("1")));
        assert!(!prep_par_validate_for(Some("0")));
        assert!(!prep_par_validate_for(Some(" 0 ")));
    }
}
