//! The player casters' shared part, made once per device and off the frame thread (AUTHORED host
//! scheduling; no source value changes).
//!
//! Measured (GPU result, front-end heroes, build 21): every hero's first staging prepared the caster programs again
//! (5 to 10 ms) and created the two stage module pairs, their layouts, the three render pipelines and the s0 sampler
//! again (8 to 17 ms), on the frame thread. These depend on the installed containers, the device and the depth
//! policy, not on the actor. The first bind of the player skin pass on a device compiled its module pair and
//! pipeline in that frame (35 to 43 ms), and every skin bind rendered its own copy of the lookup image.
//!
//! [`get`] keeps one shared part per device ([`CasterShared`] and its programs) in the owner's device
//! caches, so it leaves with the device. [`start`] makes it on a worker thread as soon as the hero shaders and
//! the device exist, and on the same thread the player skin pass's pipeline and the lookup image
//! (`map_skin::surface_pipeline` / `shared_lookup`, the caches the first bind fills otherwise). The caster bind
//! takes the shared part (`loadperf HOOK` in `map_actor.rs`) and creates only the actor's buffers and bind
//! groups ([`PlayerCaster::bind_shared`](crate::map_actor_shadow::PlayerCaster::bind_shared)).
//!
//! A bind that comes while the worker is still running waits for it (the former inline cost, less the part already
//! done). A failed preparation is told once and every actor binds as before.
//! Off: `D2R_CASTER_SHARED=0` (shared caster part), `D2R_SKIN_AHEAD=0` (skin pipeline and lookup ahead),
//! `D2R_SKIN_LUT_SHARED=0` (one lookup image per device).
use crate::map_actor_shadow::{CasterPrograms, CasterShared};
use crate::map_hair::HairShaders;
use crate::map_shadows::DepthPolicy;
use crate::precise_stage::PreciseOwner;

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

fn switch(name: &str) -> bool {
    !std::env::var(name).is_ok_and(|v| v.trim() == "0")
}

/// The shared caster part is used unless `D2R_CASTER_SHARED=0`.
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch("D2R_CASTER_SHARED"))
}

/// One skin lookup image per device unless `D2R_SKIN_LUT_SHARED=0`.
pub fn lut_shared() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch("D2R_SKIN_LUT_SHARED"))
}

/// The programs and the device objects every caster bind of one device shares.
pub struct Entry {
    pub programs: CasterPrograms,
    pub shared: CasterShared,
}

type Slot = Arc<OnceLock<Option<Arc<Entry>>>>;

/// The entries of one device (in its owner's device caches). An entry keeps its containers alive, so the identity
/// in its key is never reused while it is stored.
#[derive(Default)]
struct Store(Mutex<Vec<(String, HairShaders, Slot)>>);

/// The identities of the immutable installed containers (shared `Arc` bytes, read once per process), the sampler
/// table's root and the depth policy.
fn key(root: &Path, shaders: &HairShaders, depth: &DepthPolicy) -> String {
    let mut k = format!("{}|{depth:?}|", root.display());
    for (p, b, _) in &shaders.files {
        k += &format!("{p}@{:x}/{};", b.as_ptr() as usize, b.len());
    }
    k
}

/// The shared part of this device's casters, made on the first call (a call during another thread's making waits for
/// it). None: off, or the making failed (told once); the caller binds as before.
pub fn get(owner: &PreciseOwner, root: &Path, shaders: &HairShaders, depth: DepthPolicy) -> Option<Arc<Entry>> {
    if !on() {
        return None;
    }
    let k = key(root, shaders, &depth);
    let slot = {
        let store = owner.caches().get::<Store>();
        let mut entries = store.0.lock().unwrap_or_else(|p| p.into_inner());
        match entries.iter().find(|(key, ..)| *key == k) {
            Some((.., slot)) => slot.clone(),
            None => {
                let slot = Slot::default();
                entries.push((k, shaders.clone(), slot.clone()));
                slot
            }
        }
    };
    slot.get_or_init(|| {
        let t = Instant::now();
        let made = CasterPrograms::prepare(shaders, &owner.device().limits())
            .and_then(|programs| CasterShared::new(owner, root, &programs, depth).map(|shared| Entry { programs, shared }));
        let thread = std::thread::current();
        match made {
            Ok(entry) => {
                println!(
                    "CASTER shared caster part made once in {:.1} ms on thread {} (programs, stage modules, three pipelines, sampler; D2R_CASTER_SHARED=0: made by every actor's bind)",
                    t.elapsed().as_secs_f64() * 1e3,
                    thread.name().unwrap_or("unnamed"),
                );
                Some(Arc::new(entry))
            }
            Err(e) => {
                println!("CASTER shared caster part not made ({e}); every actor binds its own as before");
                None
            }
        }
    })
    .clone()
}

/// The player skin pass's module pair, pipeline and lookup image into the device caches the first skin bind reads.
fn skin_ahead(owner: &PreciseOwner, shaders: &HairShaders) {
    let t = Instant::now();
    let made = crate::map_skin::SkinPrograms::prepare(shaders, &owner.device().limits()).and_then(|p| {
        crate::map_skin::surface_pipeline(owner, &p.skin, crate::map_skin::SurfacePass::PlayerSkin)?;
        crate::map_skin::shared_lookup(owner, &p.lut)?;
        Ok(())
    });
    match made {
        Ok(()) => println!("CASTER player skin pipeline and lookup made ahead in {:.1} ms (D2R_SKIN_AHEAD=0: at the first skin bind)", t.elapsed().as_secs_f64() * 1e3),
        Err(e) => println!("CASTER player skin pipeline not made ahead ({e}); the first skin bind makes it"),
    }
}

/// Begins the shared caster part and the player skin pass's pipeline of the given looks' containers on one worker
/// thread (`why`: the caller, for the log).
pub fn start(owner: &PreciseOwner, root: &Path, shaders: Vec<HairShaders>, why: &'static str) {
    let skin = switch("D2R_SKIN_AHEAD");
    if shaders.is_empty() || (!on() && !skin) {
        return;
    }
    let (owner, root) = (owner.clone(), root.to_path_buf());
    let spawned = std::thread::Builder::new().name("caster shared 1204".into()).spawn(move || {
        let depth = crate::map_shadows::depth_policy();
        let mut seen: Vec<String> = Vec::new();
        for s in &shaders {
            let k = key(&root, s, &depth);
            if seen.contains(&k) {
                continue;
            }
            seen.push(k);
            get(&owner, &root, s, depth);
            // A look without skin groups carries no skin containers.
            let skin_path = d2r_shader::actor::profile(d2r_shader::actor::ActorShader::ActorSkin152).path;
            if skin && s.files.iter().any(|(p, ..)| *p == skin_path) {
                skin_ahead(&owner, s);
            }
        }
    });
    if let Err(e) = spawned {
        println!("CASTER worker not started for {why} ({e}); the first binds make the shared parts");
    }
}
