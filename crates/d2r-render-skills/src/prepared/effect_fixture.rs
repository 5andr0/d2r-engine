//! Installed packaging tests produce small, non-streamed entries. Unlike streamed
//! cast packs, these normally live in entries1204.bin and have no directory.
use crate::map_particles::ParticleEffect;
use d2r_assets::prepared::{Cache, InstalledGame, Mode, Preparer, sha256_hex};
use d2r_assets::prepared_bundle;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) struct EffectFixture {
    scratch: PathBuf,
    root: PathBuf,
}

impl EffectFixture {
    pub(crate) fn prepare(pack: &dyn Preparer) -> d2r_assets::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let scratch = loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("fx-{}-{id}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => break path,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("{}: {e}", path.display()),
            }
        };
        let mut fixture = Self {
            root: scratch.join("load"),
            scratch,
        };
        let dir = fixture.scratch.join("cache");
        let fresh = Cache::open(&dir, Mode::On)?.ensure(pack, &InstalledGame)?;
        assert!(fresh.converted);

        // Reopening bypasses the converter's ready list. cached requires
        // a hit without running the converter a second time.
        let cached = Cache::open(&dir, Mode::On)?
            .cached(pack, &InstalledGame)?
            .expect("freshly published effect entry missing");
        assert_eq!(cached.files, fresh.files);
        let size: u64 = fresh.files.values().map(|(len, _)| *len).sum();
        let bundled =
            prepared_bundle::enabled() && size <= prepared_bundle::MAX_BUNDLE_ENTRY_BYTES;
        if bundled {
            assert!(dir.join(prepared_bundle::BIN_FILE).is_file());
            assert!(!cached.dir.exists(), "expected a virtual entry");
        } else {
            assert!(cached.dir.is_dir());
            fixture.root = cached.dir.clone();
        }

        // ParticleEffect, the native bind and the texture reader need real paths.
        // Stage verified bytes in a separate directory outside the cache.
        for (name, (len, sha)) in &fresh.files {
            let bytes = cached.read(name)?;
            assert_eq!(bytes.len() as u64, *len, "{name}");
            assert_eq!(&sha256_hex(&bytes), sha, "{name}");
            if bundled {
                let path = fixture.root.join(name);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, bytes).unwrap();
            }
        }
        Ok(fixture)
    }

    pub(crate) fn load(&self, key: &str, source: &str) -> (serde_json::Value, Arc<ParticleEffect>) {
        let bundle = self.root.join(format!("bundles/fx-{key}"));
        let meta: serde_json::Value =
            serde_json::from_slice(&fs::read(bundle.join("effect.json")).unwrap()).unwrap();
        assert_eq!(meta["source"], source);
        let effect = ParticleEffect::load(source, &bundle, &self.root).unwrap();
        assert!(!effect.records.is_empty(), "{key}");
        assert_eq!(meta["draws"], effect.records.len(), "{key}");
        (meta, effect)
    }
}

impl Drop for EffectFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.scratch);
    }
}
