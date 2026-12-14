//! Lane 933: shared, reference-counted asset cache with a grace LRU.
//!
//! Assets are keyed by lower-case game path and identified by their CASC content key (MD5 of
//! the file content, computed when the file is read; no pinned hash or game version). One
//! value per key is in memory however many windows/instances use it. Each user holds a
//! [`Lease`]; when the last lease of a key is dropped the value moves to a grace LRU bounded
//! by a byte budget (so assets of a piece that just left view are not freed and reloaded
//! when the camera turns back), and is freed when the LRU overflows. A get of a key in the
//! grace LRU revives it without reloading.
//!
//! Generic over the value: the host cache holds file bytes / parsed assets, the renderer's
//! GPU cache holds device buffers/textures with the same lifetime rules.
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

/// CASC content key of `bytes` (MD5 of the decoded file content).
pub fn content_key(bytes: &[u8]) -> [u8; 16] {
    d2r_assets::pool::md5(bytes)
}

/// One cached asset: its key, content key, value and accounted bytes.
pub struct Asset<T> {
    pub path: String,
    pub ckey: [u8; 16],
    pub bytes: usize,
    pub value: T,
}

struct Entry<T> {
    asset: Arc<Asset<T>>,
    leases: usize,
}

struct Inner<T> {
    entries: HashMap<String, Entry<T>>,
    /// Keys with no lease, least recently released first.
    grace: VecDeque<String>,
    grace_bytes: usize,
    live_bytes: usize,
    stats: CacheStats,
}

/// Counters for the run log.
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct CacheStats {
    pub loads: u64,
    pub hits: u64,
    pub revived: u64,
    pub evicted: u64,
    pub evicted_bytes: u64,
}

/// Snapshot of the cache occupancy.
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct Occupancy {
    pub leased_entries: usize,
    pub leased_bytes: usize,
    pub grace_entries: usize,
    pub grace_bytes: usize,
    pub budget: usize,
    pub stats: CacheStats,
}

pub struct AssetCache<T> {
    inner: Mutex<Inner<T>>,
    budget: usize,
}

/// A user's hold on one asset. Dropping the last lease of a key moves it to the grace LRU.
pub struct Lease<T: Send + Sync + 'static> {
    asset: Arc<Asset<T>>,
    cache: Arc<AssetCache<T>>,
}
impl<T: Send + Sync + 'static> std::ops::Deref for Lease<T> {
    type Target = Asset<T>;
    fn deref(&self) -> &Asset<T> {
        &self.asset
    }
}
impl<T: Send + Sync + 'static> Clone for Lease<T> {
    fn clone(&self) -> Self {
        let mut g = self.cache.lock();
        if let Some(e) = g.entries.get_mut(&self.asset.path) {
            e.leases += 1;
        }
        drop(g);
        Self { asset: self.asset.clone(), cache: self.cache.clone() }
    }
}
impl<T: Send + Sync + 'static> Drop for Lease<T> {
    fn drop(&mut self) {
        self.cache.release(&self.asset.path);
    }
}

impl<T: Send + Sync + 'static> AssetCache<T> {
    /// `grace_budget`: bytes of released assets kept for revival.
    pub fn new(grace_budget: usize) -> Arc<Self> {
        Arc::new(Self { inner: Mutex::new(Inner { entries: HashMap::new(), grace: VecDeque::new(), grace_bytes: 0, live_bytes: 0, stats: CacheStats::default() }), budget: grace_budget })
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner<T>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// The asset of `path` (lower-cased), loading it with `load` on a miss. `load` returns
    /// (content key, accounted bytes, value) and runs without the cache lock, so concurrent
    /// misses of one key may both load; the first insert wins and the other result is dropped.
    pub fn get<E>(self: &Arc<Self>, path: &str, load: impl FnOnce(&str) -> Result<([u8; 16], usize, T), E>) -> Result<Lease<T>, E> {
        let key = path.to_lowercase();
        if let Some(l) = self.try_get(&key) {
            return Ok(l);
        }
        let (ckey, bytes, value) = load(&key)?;
        let mut g = self.lock();
        if let Some(e) = g.entries.get_mut(&key) {
            // Lost a race: share the winner.
            e.leases += 1;
            let asset = e.asset.clone();
            if e.leases == 1 {
                let b = asset.bytes;
                Self::unlink_grace(&mut g, &key, b);
            }
            return Ok(Lease { asset, cache: self.clone() });
        }
        g.stats.loads += 1;
        g.live_bytes += bytes;
        let asset = Arc::new(Asset { path: key.clone(), ckey, bytes, value });
        g.entries.insert(key, Entry { asset: asset.clone(), leases: 1 });
        Ok(Lease { asset, cache: self.clone() })
    }
    fn try_get(self: &Arc<Self>, key: &str) -> Option<Lease<T>> {
        let mut g = self.lock();
        let e = g.entries.get_mut(key)?;
        e.leases += 1;
        let (asset, revived) = (e.asset.clone(), e.leases == 1);
        if revived {
            let b = asset.bytes;
            Self::unlink_grace(&mut g, key, b);
            g.stats.revived += 1;
        } else {
            g.stats.hits += 1;
        }
        Some(Lease { asset, cache: self.clone() })
    }
    fn unlink_grace(g: &mut Inner<T>, key: &str, bytes: usize) {
        if let Some(i) = g.grace.iter().position(|k| k == key) {
            g.grace.remove(i);
            g.grace_bytes -= bytes;
            g.live_bytes += bytes;
        }
    }
    fn release(&self, key: &str) {
        let mut g = self.lock();
        let Some(e) = g.entries.get_mut(key) else { return };
        e.leases -= 1;
        if e.leases > 0 {
            return;
        }
        let b = e.asset.bytes;
        g.live_bytes -= b;
        g.grace_bytes += b;
        g.grace.push_back(key.to_owned());
        while g.grace_bytes > self.budget {
            let Some(old) = g.grace.pop_front() else { break };
            if let Some(e) = g.entries.remove(&old) {
                g.grace_bytes -= e.asset.bytes;
                g.stats.evicted += 1;
                g.stats.evicted_bytes += e.asset.bytes as u64;
            }
        }
    }
    pub fn occupancy(&self) -> Occupancy {
        let g = self.lock();
        Occupancy { leased_entries: g.entries.len() - g.grace.len(), leased_bytes: g.live_bytes, grace_entries: g.grace.len(), grace_bytes: g.grace_bytes, budget: self.budget, stats: g.stats }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn load(n: usize) -> impl FnOnce(&str) -> Result<([u8; 16], usize, Vec<u8>), ()> {
        move |_| {
            let v = vec![7u8; n];
            Ok((content_key(&v), n, v))
        }
    }
    #[test]
    fn one_copy_grace_and_eviction() {
        let c = AssetCache::<Vec<u8>>::new(150);
        let a = c.get("Data/A.texture", load(100)).unwrap();
        let a2 = c.get("data/a.texture", load(100)).unwrap();
        assert!(std::ptr::eq(&a.value, &a2.value));
        assert_eq!(c.occupancy().stats.loads, 1);
        drop(a);
        drop(a2);
        assert_eq!((c.occupancy().grace_entries, c.occupancy().grace_bytes), (1, 100));
        let a3 = c.get("data/a.texture", load(100)).unwrap();
        assert_eq!((c.occupancy().stats.revived, c.occupancy().stats.loads), (1, 1));
        drop(a3);
        let b = c.get("data/b.texture", load(100)).unwrap();
        drop(b); // grace 200 > 150: a (oldest) evicted
        let o = c.occupancy();
        assert_eq!((o.grace_entries, o.grace_bytes, o.stats.evicted), (1, 100, 1));
        let _a4 = c.get("data/a.texture", load(100)).unwrap();
        assert_eq!(c.occupancy().stats.loads, 3);
        assert_eq!(content_key(b""), [0xd4, 0x1d, 0x8c, 0xd9, 0x8f, 0x00, 0xb2, 0x04, 0xe9, 0x80, 0x09, 0x98, 0xec, 0xf8, 0x42, 0x7e]);
    }
}
