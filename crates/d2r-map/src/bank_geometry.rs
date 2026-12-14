//! Bounded immutable physical model sharing. Physical facts never carry source authority.
use crate::{
    authority::SnapshotStore,
    bank::{Error, Result},
    snapshot::Snapshot,
};
use d2r_assets::{
    gr2::Reader,
    model::{self, RawVertexStream, TopologyGroup},
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Condvar, Mutex, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

pub const MAX_RETAINED_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_MODELS: usize = 4096;
#[derive(Clone, Copy, Debug)]
pub struct GeometryLimits {
    pub retained_bytes: u64,
    pub max_models: usize,
}
impl Default for GeometryLimits {
    fn default() -> Self {
        Self {
            retained_bytes: MAX_RETAINED_BYTES,
            max_models: MAX_MODELS,
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct GeometryStats {
    pub retained_bytes: u64,
    pub peak_retained_bytes: u64,
    pub live_models: u64,
    pub live_meshes: u64,
    pub raw_vertex_bytes: u64,
    pub full_index_bytes: u64,
    pub material_fact_bytes: u64,
    pub source_snapshot_bytes_referenced: u64,
    pub decodes_started: u64,
    pub models_published: u64,
    pub cache_hits: u64,
    pub wait_events: u64,
    pub weak_entries: usize,
    pub decode_in_flight: bool,
}
#[derive(Default)]
struct Counts {
    retained: AtomicU64,
    peak: AtomicU64,
    models: AtomicU64,
    meshes: AtomicU64,
    raw: AtomicU64,
    indices: AtomicU64,
    source: AtomicU64,
    material: AtomicU64,
    decodes: AtomicU64,
    published: AtomicU64,
    hits: AtomicU64,
    waits: AtomicU64,
}
type Key = ([u8; 32], u64);
struct State {
    ready: BTreeMap<Key, Weak<PhysicalModel>>,
    loading: bool,
}
struct Inner {
    store: SnapshotStore,
    limits: GeometryLimits,
    state: Mutex<State>,
    changed: Condvar,
    counts: Arc<Counts>,
    #[cfg(test)]
    before_decode: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}
#[derive(Clone)]
pub struct BankGeometryStore {
    inner: Arc<Inner>,
}
pub(crate) struct PhysicalMesh {
    pub name: String,
    pub raw_vertices: RawVertexStream,
    pub indices: Arc<[u32]>,
    pub vertex_scale: f32,
    pub skinned: bool,
    pub render_layer: u32,
    pub groups: Box<[TopologyGroup]>,
    pub bone_names: Box<[String]>,
    pub physical_id: [u8; 32],
}
pub(crate) struct PhysicalModel {
    pub meshes: Box<[PhysicalMesh]>,
    pub materials: crate::bank_material::ModelMaterialFacts,
    _source: Snapshot,
    _lease: Retained,
}
struct Retained {
    counts: Arc<Counts>,
    bytes: u64,
    meshes: u64,
    raw: u64,
    indices: u64,
    source: u64,
    material: u64,
}
impl Drop for Retained {
    fn drop(&mut self) {
        for (v, n) in [
            (&self.counts.retained, self.bytes),
            (&self.counts.models, 1),
            (&self.counts.meshes, self.meshes),
            (&self.counts.raw, self.raw),
            (&self.counts.indices, self.indices),
            (&self.counts.source, self.source),
            (&self.counts.material, self.material),
        ] {
            v.fetch_sub(n, Ordering::AcqRel);
        }
    }
}
struct Loading {
    inner: Arc<Inner>,
    armed: bool,
}
impl Drop for Loading {
    fn drop(&mut self) {
        if self.armed {
            if let Ok(mut s) = self.inner.state.lock() {
                s.loading = false;
            }
            self.inner.changed.notify_all();
        }
    }
}
fn add(total: &mut u64, n: usize) -> Result<()> {
    *total = total
        .checked_add(u64::try_from(n).map_err(|_| Error::Invalid("geometry byte count"))?)
        .ok_or(Error::Invalid("geometry byte count"))?;
    Ok(())
}
impl BankGeometryStore {
    pub fn new(store: SnapshotStore, limits: GeometryLimits) -> Result<Self> {
        if limits.retained_bytes > MAX_RETAINED_BYTES || limits.max_models > MAX_MODELS {
            return Err(Error::Invalid("geometry store limits"));
        }
        Ok(Self {
            inner: Arc::new(Inner {
                store,
                limits,
                state: Mutex::new(State {
                    ready: BTreeMap::new(),
                    loading: false,
                }),
                changed: Condvar::new(),
                counts: Arc::new(Counts::default()),
                #[cfg(test)]
                before_decode: Mutex::new(None),
            }),
        })
    }
    pub(crate) fn matches(&self, store: &SnapshotStore) -> bool {
        self.inner.store.same_store(store)
    }
    /// Descriptive accounting, not a source permit or total allocator/RSS/VRAM measurement.
    /// Bytes include immutable raw/index/declaration/group/string payload, not BTree/Arc allocator overhead.
    pub fn stats(&self) -> Result<GeometryStats> {
        let mut state = self
            .inner
            .state
            .lock()
            .map_err(|_| Error::Invalid("geometry store poisoned"))?;
        state.ready.retain(|_, v| v.strong_count() != 0);
        let c = &self.inner.counts;
        let load = |v: &AtomicU64| v.load(Ordering::Acquire);
        Ok(GeometryStats {
            retained_bytes: load(&c.retained),
            peak_retained_bytes: load(&c.peak),
            live_models: load(&c.models),
            live_meshes: load(&c.meshes),
            raw_vertex_bytes: load(&c.raw),
            full_index_bytes: load(&c.indices),
            material_fact_bytes: load(&c.material),
            source_snapshot_bytes_referenced: load(&c.source),
            decodes_started: load(&c.decodes),
            models_published: load(&c.published),
            cache_hits: load(&c.hits),
            wait_events: load(&c.waits),
            weak_entries: state.ready.len(),
            decode_in_flight: state.loading,
        })
    }
    pub(crate) fn get(
        &self,
        source: &Snapshot,
        logical: &str,
        check: impl Fn() -> Result<()>,
    ) -> Result<Arc<PhysicalModel>> {
        let key = (source.sha256(), source.len());
        let mut loading = loop {
            check()?;
            let mut state = self
                .inner
                .state
                .lock()
                .map_err(|_| Error::Invalid("geometry store poisoned"))?;
            state.ready.retain(|_, v| v.strong_count() != 0);
            if let Some(model) = state.ready.get(&key).and_then(Weak::upgrade) {
                drop(state);
                check()?;
                self.inner.counts.hits.fetch_add(1, Ordering::Relaxed);
                return Ok(model);
            }
            if state.loading {
                self.inner.counts.waits.fetch_add(1, Ordering::Relaxed);
                let (state, _) = self
                    .inner
                    .changed
                    .wait_timeout(state, Duration::from_millis(10))
                    .map_err(|_| Error::Invalid("geometry wait poisoned"))?;
                drop(state);
                continue;
            }
            if state.ready.len() >= self.inner.limits.max_models {
                return Err(Error::Invalid("geometry model capacity"));
            }
            state.loading = true;
            drop(state);
            break Loading {
                inner: self.inner.clone(),
                armed: true,
            };
        };
        check()?;
        #[cfg(test)]
        {
            let hook = self
                .inner
                .before_decode
                .lock()
                .map_err(|_| Error::Invalid("test hook poisoned"))?
                .clone();
            if let Some(hook) = hook {
                hook();
            }
        }
        check()?;
        self.inner.counts.decodes.fetch_add(1, Ordering::Relaxed);
        let decoded = (|| -> Result<_> {
            let mut reader = Reader::new(source.bytes())?;
            let model = model::read_model(&mut reader)?;
            let materials = crate::bank_material::read(&mut reader, &model)?;
            Ok((model, materials))
        })();
        let (decoded, materials) = decoded.map_err(|e| Error::Model {
            logical: logical.into(),
            sha: source.sha256().iter().map(|v| format!("{v:02x}")).collect(),
            message: e.to_string(),
        })?;
        check()?;
        let mut meshes = Vec::with_capacity(decoded.meshes.len());
        let material_bytes = materials.accounted_bytes()?;
        let mut bytes = material_bytes;
        let mut raw = 0;
        let mut indices = 0;
        for (index, m) in decoded.meshes.into_iter().enumerate() {
            // Preserve whole original payload/metadata; expanded Vertex scratch is not a render input here.
            add(&mut raw, m.raw_vertices.bytes().len())?;
            add(
                &mut indices,
                m.indices
                    .len()
                    .checked_mul(4)
                    .ok_or(Error::Invalid("geometry index bytes"))?,
            )?;
            add(&mut bytes, std::mem::size_of::<PhysicalMesh>())?;
            add(&mut bytes, m.name.capacity())?;
            for field in m.raw_vertices.fields() {
                add(&mut bytes, std::mem::size_of_val(field))?;
                add(&mut bytes, field.name.capacity())?;
            }
            for group in &m.groups {
                add(&mut bytes, std::mem::size_of_val(group))?;
                for (k, v) in &group.texture_maps {
                    add(&mut bytes, k.capacity())?;
                    add(&mut bytes, v.capacity())?;
                }
            }
            for bone in &m.bone_names {
                add(&mut bytes, std::mem::size_of::<String>())?;
                add(&mut bytes, bone.capacity())?;
            }
            let mut h = Sha256::new();
            h.update(b"original-whole-model-geometry04/v1\0");
            h.update(source.sha256());
            h.update(source.len().to_le_bytes());
            h.update((index as u64).to_le_bytes());
            meshes.push(PhysicalMesh {
                name: m.name,
                raw_vertices: m.raw_vertices,
                indices: m.indices.into(),
                vertex_scale: m.vertex_scale,
                skinned: m.skinned,
                render_layer: m.render_layer,
                groups: m.groups.into_boxed_slice(),
                bone_names: m.bone_names.into_boxed_slice(),
                physical_id: h.finalize().into(),
            });
        }
        bytes = bytes
            .checked_add(raw)
            .and_then(|n| n.checked_add(indices))
            .ok_or(Error::Invalid("geometry total bytes"))?;
        check()?;
        let counts = self.inner.counts.clone();
        let mut old = counts.retained.load(Ordering::Acquire);
        loop {
            let n = old
                .checked_add(bytes)
                .filter(|n| *n <= self.inner.limits.retained_bytes)
                .ok_or(Error::Invalid("geometry retained capacity"))?;
            match counts
                .retained
                .compare_exchange_weak(old, n, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => {
                    counts.peak.fetch_max(n, Ordering::AcqRel);
                    break;
                }
                Err(n) => old = n,
            }
        }
        counts.models.fetch_add(1, Ordering::AcqRel);
        counts
            .meshes
            .fetch_add(meshes.len() as u64, Ordering::AcqRel);
        counts.raw.fetch_add(raw, Ordering::AcqRel);
        counts.indices.fetch_add(indices, Ordering::AcqRel);
        counts.source.fetch_add(source.len(), Ordering::AcqRel);
        counts.material.fetch_add(material_bytes, Ordering::AcqRel);
        let lease = Retained {
            counts,
            bytes,
            meshes: meshes.len() as u64,
            raw,
            indices,
            source: source.len(),
            material: material_bytes,
        };
        let model = Arc::new(PhysicalModel {
            meshes: meshes.into_boxed_slice(),
            materials,
            _source: source.clone(),
            _lease: lease,
        });
        check()?;
        {
            let mut state = self
                .inner
                .state
                .lock()
                .map_err(|_| Error::Invalid("geometry store poisoned"))?;
            state.ready.insert(key, Arc::downgrade(&model));
            state.loading = false;
            loading.armed = false;
        }
        self.inner.counts.published.fetch_add(1, Ordering::Relaxed);
        self.inner.changed.notify_all();
        check()?;
        Ok(model)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        authority::Domain,
        encoded::{LocalResolver, Reference, Resolver},
    };
    use std::sync::atomic::AtomicBool;
    fn actual() -> Vec<(String, Snapshot)> {
        let root = std::path::PathBuf::from(std::env::var_os("D2R_MAP_WORKSPACE").unwrap());
        let v: serde_json::Value = serde_json::from_slice(
            &std::fs::read(
                root.join("artifacts/rust-migration192/map/slice08/oracle01/input.json"),
            )
            .unwrap(),
        )
        .unwrap();
        [
            "data/hd/env/model/act1/outdoors/act1_outdoors_stones/boulder04_lod0.model",
            "data/hd/env/model/act1/outdoors/act1_outdoors_stones/fieldstone06_lod0.model",
        ]
        .iter()
        .map(|n| {
            (
                n.to_string(),
                LocalResolver
                    .resolve(&Reference::parse(&v["models"][*n]["reference"]).unwrap())
                    .unwrap(),
            )
        })
        .collect()
    }
    fn pool(cap: u64) -> BankGeometryStore {
        BankGeometryStore::new(
            SnapshotStore::new(Domain::new()).unwrap(),
            GeometryLimits {
                retained_bytes: cap,
                max_models: 4096,
            },
        )
        .unwrap()
    }
    #[test]
    #[ignore = "requires D2R_MAP_WORKSPACE; actual original decode and controlled CPU concurrency"]
    fn actual_coalesced_decode_cancel_capacity_and_retirement() {
        let originals = actual();
        let (name, source) = &originals[0];
        for mode in ["both", "waiter-cancel", "decoder-cancel"] {
            let p = pool(MAX_RETAINED_BYTES);
            let gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
            let first = Arc::new(AtomicBool::new(true));
            *p.inner.before_decode.lock().unwrap() = Some(Arc::new({
                let gate = gate.clone();
                let first = first.clone();
                move || {
                    if first.swap(false, Ordering::AcqRel) {
                        let (mut s, c) = (gate.0.lock().unwrap(), &gate.1);
                        s.0 = true;
                        c.notify_all();
                        while !s.1 {
                            s = c.wait(s).unwrap();
                        }
                    }
                }
            }));
            let owner_live = Arc::new(AtomicBool::new(true));
            let waiter_live = Arc::new(AtomicBool::new(true));
            let p1 = p.clone();
            let s1 = source.clone();
            let n1 = name.clone();
            let live1 = owner_live.clone();
            let owner = std::thread::spawn(move || {
                p1.get(&s1, &n1, || {
                    if live1.load(Ordering::Acquire) {
                        Ok(())
                    } else {
                        Err(Error::Invalid("test source withdrawn"))
                    }
                })
            });
            {
                let mut s = gate.0.lock().unwrap();
                while !s.0 {
                    let (v, t) = gate.1.wait_timeout(s, Duration::from_secs(3)).unwrap();
                    s = v;
                    assert!(!t.timed_out());
                }
            }
            let p2 = p.clone();
            let s2 = source.clone();
            let n2 = name.clone();
            let live2 = waiter_live.clone();
            let waiter = std::thread::spawn(move || {
                p2.get(&s2, &n2, || {
                    if live2.load(Ordering::Acquire) {
                        Ok(())
                    } else {
                        Err(Error::Invalid("test waiter withdrawn"))
                    }
                })
            });
            let start = std::time::Instant::now();
            while p.stats().unwrap().wait_events == 0 {
                assert!(start.elapsed() < Duration::from_secs(3));
                std::thread::sleep(Duration::from_millis(1));
            }
            if mode == "waiter-cancel" {
                waiter_live.store(false, Ordering::Release);
            }
            if mode == "decoder-cancel" {
                owner_live.store(false, Ordering::Release);
            }
            {
                let mut s = gate.0.lock().unwrap();
                s.1 = true;
                gate.1.notify_all();
            }
            let a = owner.join().unwrap();
            let b = waiter.join().unwrap();
            if mode == "both" {
                assert!(Arc::ptr_eq(a.as_ref().unwrap(), b.as_ref().unwrap()));
            }
            if mode == "waiter-cancel" {
                assert!(a.is_ok() && b.is_err());
            }
            if mode == "decoder-cancel" {
                assert!(a.is_err() && b.is_ok());
            }
            let stats = p.stats().unwrap();
            assert_eq!(stats.decodes_started, 1);
            assert_eq!(stats.models_published, 1);
            assert!(!stats.decode_in_flight);
            drop(a);
            drop(b);
            assert_eq!(p.stats().unwrap().retained_bytes, 0);
            assert_eq!(p.stats().unwrap().weak_entries, 0);
            println!("PASS actual one-decode sharing / cancellation {mode}");
        }
        let p = pool(MAX_RETAINED_BYTES);
        let a = p.get(source, name, || Ok(())).unwrap();
        let bytes = p.stats().unwrap().retained_bytes;
        assert!(bytes > 0);
        drop(a);
        assert_eq!(p.stats().unwrap().retained_bytes, 0);
        let p = pool(bytes);
        let a = p.get(source, name, || Ok(())).unwrap();
        let before = p.stats().unwrap();
        assert!(p.get(&originals[1].1, &originals[1].0, || Ok(())).is_err());
        assert_eq!(p.stats().unwrap().retained_bytes, before.retained_bytes);
        let b = p.get(source, name, || Ok(())).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        drop(a);
        drop(b);
        assert_eq!(p.stats().unwrap().retained_bytes, 0);
        assert!(pool(0).get(source, name, || Ok(())).is_err());
        let p = pool(MAX_RETAINED_BYTES);
        let invalid = d2r_assets::source::AssetBytes::new("explicit malformed model", vec![0; 104]);
        let invalid = Snapshot::admit(&invalid, 104, invalid.sha256()).unwrap();
        assert!(
            p.get(&invalid, "explicit malformed model", || Ok(()))
                .is_err()
        );
        assert!(!p.stats().unwrap().decode_in_flight);
        let good = p.get(source, name, || Ok(())).unwrap();
        assert_eq!(p.stats().unwrap().models_published, 1);
        assert_eq!(p.stats().unwrap().decodes_started, 2);
        drop(good);
        assert_eq!(p.stats().unwrap().retained_bytes, 0);
        println!(
            "PASS capacity old-owner preservation, zero capacity, malformed decode wake and final zero"
        );
    }
}
