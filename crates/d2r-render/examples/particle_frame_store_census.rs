//! particle_frame_store: live heap of the 906 particle catalogue (the viewer's `particles` heap tag), stage by
//! stage, like `generated_particle_catalogue` (orbs, skulls, Diablo, Sorceress casts, buffs; the
//! camp extension lives in the viewer binary and is not counted here).
//!
//! `cargo run --release -p d2r-render --features map-particles --example particle_frame_store_census -- <repo root>`
//! Prints, per stage, the live heap (counting allocator) and the bytes of the record files the
//! catalogue holds (`ParticleRecord::files`, each `Arc` counted once). Before particle_frame_store the frame store
//! held a second copy of mesh-preview.d12 and the per-frame sidecars (live heap ~2x the files).

#[cfg(feature = "map-particles")]
mod census {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::collections::{BTreeSet, HashSet};
    use std::path::Path;
    use std::sync::atomic::{AtomicIsize, Ordering};

    use d2r_render::map_particles as mp;

    pub struct Counting;
    pub static LIVE: AtomicIsize = AtomicIsize::new(0);
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
            unsafe { System.alloc(l) }
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            LIVE.fetch_sub(l.size() as isize, Ordering::Relaxed);
            unsafe { System.dealloc(p, l) }
        }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
            LIVE.fetch_add(n as isize - l.size() as isize, Ordering::Relaxed);
            unsafe { System.realloc(p, l, n) }
        }
    }

    fn mib(b: isize) -> f64 {
        b as f64 / (1u64 << 20) as f64
    }

    /// Record count, frame count and the record file bytes (each `Arc` once).
    fn files_of(c: &mp::Catalogue) -> (usize, usize, usize) {
        let (mut recs, mut frames, mut bytes, mut seen) = (0, 0, 0, HashSet::new());
        for e in c.effects.values() {
            for r in &e.records {
                recs += 1;
                frames += r.frames;
                for f in r.files.values() {
                    if seen.insert(f.as_ptr() as usize) {
                        bytes += f.len();
                    }
                }
            }
        }
        (recs, frames, bytes)
    }

    pub fn run(root: &Path) {
        let base = LIVE.load(Ordering::Relaxed);
        let mut keys: BTreeSet<String> = mp::BUNDLES.iter().map(|(k, _)| k.to_string()).collect();
        keys.extend(mp::experience_orbs::ORB_BUNDLES.iter().map(|(k, _)| k.to_string()));
        keys.extend(mp::skull::skull_keys().map(str::to_owned));
        for (k, dir) in mp::diablo::DIABLO_BUNDLES {
            if mp::diablo::bundle_available(root, dir) {
                keys.insert(k.to_string());
            }
        }
        let t = std::time::Instant::now();
        let mut cat = match mp::Catalogue::load_with(root, &keys, false) {
            Ok(c) => c,
            Err(e) => {
                println!("pstore SKIPPED: catalogue inputs absent ({e})");
                return;
            }
        };
        let stage = |what: &str, c: &mp::Catalogue, t: std::time::Instant| {
            let (recs, frames, files) = files_of(c);
            let live = LIVE.load(Ordering::Relaxed) - base;
            println!(
                "pstore {what:12} effects {:4} records {recs:5} frames {frames:8} | live heap {:8.1} MiB | record files {:8.1} MiB | ratio {:.2} | {:.1} s",
                c.effects.len(),
                mib(live),
                mib(files as isize),
                live as f64 / files.max(1) as f64,
                t.elapsed().as_secs_f64()
            );
        };
        stage("base+orbs", &cat, t);
        mp::cast::extend_catalogue(&mut cat, root);
        stage("+casts", &cat, t);
        mp::buff::extend_catalogue_buffs(&mut cat, root);
        stage("+buffs", &cat, t);
    }
}

#[cfg(feature = "map-particles")]
#[global_allocator]
static GLOBAL: census::Counting = census::Counting;

#[cfg(feature = "map-particles")]
fn main() {
    let root = std::env::args().nth(1).or_else(|| std::env::var("D2R_WINDOW_FIXTURE_ROOT").ok()).unwrap_or_else(|| ".".into());
    census::run(std::path::Path::new(&root));
}

#[cfg(not(feature = "map-particles"))]
fn main() {
    eprintln!("pstore_census needs --features map-particles");
}
