//! Share live immutable actor shader containers and hair reflectance files.
//! Resolve the source for every request because callers can supply different asset namespaces.
use d2r_assets::source::AssetBytes;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, OnceLock, Weak};

pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_SHADER_SOURCE_SHARE").map_or(true, |v| v.trim() != "0"))
}

#[derive(Default)]
struct Containers {
    by_source: HashMap<(String, [u8; 32]), Weak<[u8]>>,
}

impl Containers {
    fn intern(&mut self, path: &str, asset: &AssetBytes) -> Arc<[u8]> {
        let key = (path.to_owned(), asset.sha256());
        if let Some(bytes) = self.by_source.get(&key).and_then(Weak::upgrade) {
            return bytes;
        }
        self.by_source.retain(|_, bytes| bytes.strong_count() > 0);
        let bytes = asset.shared_bytes();
        // The shader client then finds the container digest without hashing it again.
        #[cfg(feature = "shader-client")]
        d2r_shader_iridia::shader_payload::source_cache::remember_sha256_shared(&bytes, key.1);
        self.by_source.insert(key, Arc::downgrade(&bytes));
        bytes
    }
}

static SHARED: LazyLock<Mutex<Containers>> = LazyLock::new(Mutex::default);

pub fn shared<E>(path: &str, read: impl FnOnce() -> Result<(AssetBytes, &'static str), E>) -> Result<(Arc<[u8]>, &'static str), E> {
    let (asset, origin) = read()?;
    let bytes = if on() {
        SHARED.lock().unwrap_or_else(|e| e.into_inner()).intern(path, &asset)
    } else {
        asset.shared_bytes()
    };
    Ok((bytes, origin))
}

pub fn kept() -> (usize, usize) {
    let mut cache = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    // Weak slices still reserve the backing allocation until the last weak owner drops.
    cache.by_source.retain(|_, bytes| bytes.strong_count() > 0);
    cache.by_source.values()
        .filter_map(Weak::upgrade).fold((0, 0), |(count, size), bytes| (count + 1, size + bytes.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_source_before_sharing_and_retries_errors() {
        let path = "fixture/container";
        fn asset(path: &str, bytes: &[u8]) -> AssetBytes {
            AssetBytes::new(path.to_string(), Arc::<[u8]>::from(bytes))
        }
        let failure = shared(path, || Err::<(AssetBytes, &'static str), _>("missing"));
        assert_eq!(failure.unwrap_err(), "missing");
        let (a, _) = shared(path, || Ok::<_, ()>((asset(path, &[1, 2]), "fallback"))).unwrap();
        let (b, origin) = shared(path, || Ok::<_, ()>((asset(path, &[1, 2]), "preferred"))).unwrap();
        assert_eq!(origin, "preferred");
        assert_eq!(Arc::ptr_eq(&a, &b), on());
        let (other, _) = shared(path, || Ok::<_, ()>((asset(path, &[3, 4]), "preferred"))).unwrap();
        assert_eq!(&*other, &[3, 4]);
        let weak = Arc::downgrade(&other);
        drop(other);
        // The next census or cache miss prunes the expired weak slice.
        assert!(weak.upgrade().is_none());
    }

    #[cfg(feature = "shader-client")]
    #[test]
    fn shared_container_carries_its_asset_digest() {
        use d2r_shader_iridia::shader_payload::source_cache::remembered_sha256;
        let path = "fixture/digest";
        let data: Vec<u8> = (0..4096u32).map(|i| (i * 7 + 3) as u8).collect();
        let asset = AssetBytes::new(path.to_string(), Arc::<[u8]>::from(&data[..]));
        let want: String = asset.sha256().iter().map(|b| format!("{b:02x}")).collect();
        let (a, _) = shared(path, || Ok::<_, ()>((asset.clone(), "fixture"))).unwrap();
        let (b, _) = shared(path, || Ok::<_, ()>((asset, "fixture"))).unwrap();
        if on() {
            assert!(Arc::ptr_eq(&a, &b));
            assert_eq!(remembered_sha256(&a).as_deref(), Some(want.as_str()));
        }
    }
}
