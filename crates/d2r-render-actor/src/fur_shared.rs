//! The heroes' shared hair state created beside the scene build, off the frame thread (AUTHORED host
//! scheduling; no source value changes).
//!
//! Measured (GPU run 35, select act 1): the first stage frame of the front-end heroes blocked the frame thread
//! 3.8 s in `realm hero stage`, of which `fur bind: render pipelines` 3.1 s. The player hair bind
//! (`HairGpu::bind`) creates the shared part ([`HairShared::new`]: stage modules, the three render
//! pipelines, samplers and the reflectance mip compute) and then the unit's buffers and bind groups.
//!
//! [`start`] creates the shared part of every given hero look on one worker thread as soon as the device
//! exists (the front end: after the device opens; the client world: when the hero avatar load is adopted).
//! The hair bind takes it through [`take`] (`realm HOOK` in `map_actor.rs`) and creates only the
//! unit's part ([`HairGpu::bind_shared`], the same calls and objects as the former single bind).
//!
//! A look whose preparation is still running is waited for at its bind (the former inline cost, less the part
//! already done). A failed preparation, another device or an unknown look falls back to the former inline bind.
//! Off: `D2R_FUR_SHARED=0`.
use crate::map_actor::ActorSet;
use crate::map_hair::{HairGroup, HairMaterial, HairMesh, ActorHairPrograms, HairShaders, HairShared};
use crate::precise_stage::PreciseOwner;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

/// The off-thread creation runs unless `D2R_FUR_SHARED=0`.
pub fn on() -> bool {
    std::env::var("D2R_FUR_SHARED").map_or(true, |v| v != "0")
}

/// Cache inline-built player hair shared state and warm `others` looks off the frame thread
/// (`=0`: inline per bind / rebind, as before).
pub const HAIR_CACHE_ENV: &str = "D2R_HAIR_CACHE";
/// Whether `others` look warm-up and inline hair caching are on ([`HAIR_CACHE_ENV`], default on).
pub fn hair_cache_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| hair_cache_value(std::env::var(HAIR_CACHE_ENV).ok().as_deref()))
}
/// [`hair_cache_on`] for a value of the switch: only `0` turns it off.
pub fn hair_cache_value(v: Option<&str>) -> bool {
    v.map_or(true, |v| v.trim() != "0")
}

/// The inputs of one look's shared hair state: the installed hair containers, the reflectance volumes and the
/// first material of each reflectance path (the only mesh data [`HairShared::new`] reads).
pub struct Inputs {
    shaders: HairShaders,
    reflectance: Vec<(String, Arc<[u8]>, &'static str)>,
    materials: Vec<HairMaterial>,
}

impl Inputs {
    /// None: the set draws no hair or has no installed hair containers (nothing to prepare).
    pub fn of(set: &ActorSet) -> Option<Self> {
        let shaders = set.shaders.clone().filter(|_| !set.hair.is_empty())?;
        let materials = set.reflectance.iter().filter_map(|(path, ..)| first_material(&set.hair, path).cloned()).collect();
        Some(Self { shaders, reflectance: set.reflectance.clone(), materials })
    }

    /// One mesh per material with no geometry: [`HairShared::new`] reads the meshes only for the first
    /// material of each reflectance path.
    fn meshes(&self) -> Vec<HairMesh> {
        self.materials
            .iter()
            .map(|m| HairMesh {
                sets: None,
                name: "realm shared hair inputs".into(),
                raw28: vec![],
                indices: vec![],
                palette: vec![],
                groups: vec![HairGroup { source_group: 0, first_index: 0, index_count: 0, maps: Default::default(), material: m.clone() }],
                raw_facts: serde_json::Value::Null,
            })
            .collect()
    }
}

fn first_material<'a>(meshes: &'a [HairMesh], path: &str) -> Option<&'a HairMaterial> {
    meshes.iter().flat_map(|m| m.groups.iter()).map(|g| &g.material).find(|m| m.reflectance == path)
}

/// Key of one look's shared state: the identities of its immutable installed inputs (the shared `Arc` bytes of the
/// hair containers and volumes, read once per process) and the bytes of the first materials. The entry keeps the
/// inputs alive, so an identity is never reused while it is stored.
fn key(shaders: &HairShaders, reflectance: &[(String, Arc<[u8]>, &'static str)], materials: &mut dyn Iterator<Item = [u8; 96]>) -> String {
    let mut k = String::new();
    for (p, b, _) in &shaders.files {
        k += &format!("{p}@{:x}/{};", b.as_ptr() as usize, b.len());
    }
    for (p, b, _) in reflectance {
        k += &format!("{p}@{:x}/{};", b.as_ptr() as usize, b.len());
    }
    for m in materials {
        k += &d2r_shader_iridia::sha256(&m);
        k.push(';');
    }
    k
}

fn key_of_set(set: &ActorSet) -> Option<String> {
    let shaders = set.shaders.as_ref()?;
    Some(key(shaders, &set.reflectance, &mut set.reflectance.iter().filter_map(|(p, ..)| first_material(&set.hair, p).map(|m| m.packed96))))
}

/// One look's prepared hair: the programs and the shared state built from them.
pub type Ready = (Arc<ActorHairPrograms>, Arc<HairShared>);

enum State {
    Pending,
    Ready(Ready),
    Failed,
}

struct Entry {
    state: State,
    device: wgpu::Device,
    _inputs: Arc<Inputs>,
    queued: Instant,
    ms: f64,
}

static WORKERS: Mutex<Vec<std::thread::JoinHandle<()>>> = Mutex::new(Vec::new());
static STORE: Mutex<Vec<(String, Entry)>> = Mutex::new(Vec::new());
static DONE: Condvar = Condvar::new();

/// Forgets every prepared look. A reopened world's
/// device compares equal to the closed one (wgpu compares a device by its id in its own instance), so a kept entry
/// handed the closed device's `HairShared` to the new world: live run, Dark Wood waypoint reopen,
/// "Cannot get non-existent resource BindGroupLayoutId" in `HairGpu::bind_donor` on the open thread. A
/// worker still preparing writes into no entry; a waiting `take` binds inline as before. Returns the count.
pub fn release() -> usize {
    let (count, joined) = release_checked();
    if let Err(e) = joined { eprintln!("{e}"); }
    count
}

pub fn release_checked() -> (usize, Result<(), String>) {
    // All callers scheduling jobs have left before scene retirement. The workers never lock WORKERS.
    let mut workers = WORKERS.lock().unwrap_or_else(|e| e.into_inner());
    let joined = join_hair_workers(&mut workers);
    let mut store = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let n = store.len();
    store.clear();
    DONE.notify_all();
    (n, joined)
}

pub fn join_hair_workers(workers: &mut Vec<std::thread::JoinHandle<()>>) -> Result<(), String> {
    let mut failures = Vec::new();
    for job in workers.drain(..) {
        let name = job.thread().name().unwrap_or("hair worker").to_owned();
        if job.join().is_err() { failures.push(format!("{name} panicked")); }
    }
    if failures.is_empty() { Ok(()) } else { Err(failures.join("; ")) }
}

// A refused launch or panicking worker releases precisely the look reservations it owns.
struct PendingLooks(Vec<(String, Arc<Inputs>)>);

impl PendingLooks {
    fn complete(mut self) { self.0.clear(); }
}

impl Drop for PendingLooks {
    fn drop(&mut self) {
        if self.0.is_empty() { return; }
        let mut store = STORE.lock().unwrap_or_else(|e| e.into_inner());
        for (key, inputs) in &self.0 {
            if let Some((_, entry)) = store.iter_mut().find(|(k, e)| k == key && Arc::ptr_eq(&e._inputs, inputs))
                && matches!(entry.state, State::Pending) {
                entry.state = State::Failed;
            }
        }
        DONE.notify_all();
    }
}

/// Starts one worker that creates the shared hair state of every look in `looks` (duplicates once) on `owner`'s
/// device. Entries of another device are dropped (a closed front end's objects are released).
pub fn start(owner: &Arc<PreciseOwner>, root: &Path, looks: Vec<Inputs>, origin: &str) {
    if !on() {
        return;
    }
    let mut workers = WORKERS.lock().unwrap_or_else(|e| e.into_inner());
    let device = owner.device().clone();
    let mut jobs: Vec<(String, Arc<Inputs>)> = vec![];
    {
        let mut store = STORE.lock().unwrap_or_else(|e| e.into_inner());
        store.retain(|(_, e)| e.device == device);
        for inputs in looks {
            let k = key(&inputs.shaders, &inputs.reflectance, &mut inputs.materials.iter().map(|m| m.packed96));
            if store.iter().any(|(s, _)| *s == k) || jobs.iter().any(|(s, _)| *s == k) {
                continue;
            }
            let inputs = Arc::new(inputs);
            store.push((k.clone(), Entry { state: State::Pending, device: device.clone(), _inputs: inputs.clone(), queued: Instant::now(), ms: 0.0 }));
            jobs.push((k, inputs));
        }
    }
    if jobs.is_empty() {
        return;
    }
    let n = jobs.len();
    let (owner, root): (Arc<PreciseOwner>, PathBuf) = (owner.clone(), root.to_path_buf());
    let batch = PendingLooks(jobs);
    let spawned = std::thread::Builder::new().name("hero hair shared".into()).spawn(move || {
        let limits = owner.device().limits();
        let mut programs: Vec<(String, Arc<ActorHairPrograms>)> = vec![];
        for (k, inputs) in &batch.0 {
            let t0 = Instant::now();
            let r = (|| -> Result<Ready, String> {
                let pk = key(&inputs.shaders, &[], &mut std::iter::empty());
                let p = match programs.iter().find(|(s, _)| *s == pk) {
                    Some((_, p)) => p.clone(),
                    None => {
                        let _h = d2r_assets::hitch::span("realm hero hair programs (worker)");
                        let p = Arc::new(ActorHairPrograms::prepare(&inputs.shaders, &limits).map_err(|e| format!("{e:?}"))?);
                        programs.push((pk, p.clone()));
                        p
                    }
                };
                let _h = d2r_assets::hitch::span("realm hero hair shared (worker)");
                let shared = Arc::new(HairShared::new(&owner, &root, &p, &inputs.meshes(), &inputs.reflectance).map_err(|e| format!("{e:?}"))?);
                Ok((p, shared))
            })();
            let ms = t0.elapsed().as_secs_f64() * 1e3;
            let mut store = STORE.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, e)) = store.iter_mut().find(|(s, e)| s == k && Arc::ptr_eq(&e._inputs, inputs)) {
                e.ms = ms;
                e.state = match r {
                    Ok(x) => State::Ready(x),
                    Err(err) => {
                        println!("realm hero hair shared FAILED off the frame thread in {ms:.0} ms ({err}); the inline bind is used");
                        State::Failed
                    }
                };
            }
            DONE.notify_all();
        }
        batch.complete();
    });
    match spawned {
        Ok(job) => { workers.push(job); println!("realm hero hair: {n} shared hair states created off the frame thread ({origin}; D2R_FUR_SHARED=0 off)"); },
        Err(e) => {
            println!("realm hero hair: worker not started ({e}); the inline bind is used");
        }
    }
}

/// The prepared hair of `set` on `owner`'s device, waiting for a pending preparation. None: not prepared here
/// (off, another device, an unknown look, failed); the caller binds inline as before.
pub fn take(owner: &PreciseOwner, set: &ActorSet) -> Option<Ready> {
    if !on() || set.hair.is_empty() {
        return None;
    }
    let k = key_of_set(set)?;
    let w0 = Instant::now();
    let mut store = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let mut reservation = None;
    loop {
        // None: pending; Some(None): failed; Some(Some(..)): ready.
        let (_, e) = store.iter().find(|(s, e)| *s == k && e.device == *owner.device())?;
        if reservation.as_ref().is_some_and(|inputs| !Arc::ptr_eq(inputs, &e._inputs)) { return None; }
        let found = match &e.state {
            State::Pending => None,
            State::Failed => Some(None),
            State::Ready(r) => Some(Some((r.clone(), e.ms, e.queued))),
        };
        match found {
            None => {
                reservation = Some(e._inputs.clone());
                store = DONE.wait(store).unwrap_or_else(|e| e.into_inner());
            }
            Some(None) => return None,
            Some(Some((r, ms, queued))) => {
                let waited = w0.elapsed().as_secs_f64() * 1e3;
                println!(
                    "realm hero hair shared taken: created off the frame thread in {ms:.0} ms, bind {:.0} ms after the start, waited {waited:.0} ms at the bind",
                    queued.elapsed().as_secs_f64() * 1e3
                );
                return Some(r);
            }
        }
    }
}

/// Stores an inline-built `(ActorHairPrograms, HairShared)` for `set` on `owner`'s device
/// so subsequent donor rebinds (e.g. `terrain:` -> Standard window on frame 4) or actor upgrades take it via
/// [`take`] instead of compiling all three hair pipelines again.
pub fn insert_ready(owner: &PreciseOwner, set: &ActorSet, ready: Ready, ms: f64) {
    if !on() || !hair_cache_on() || set.hair.is_empty() {
        return;
    }
    let Some(inputs) = Inputs::of(set) else { return };
    let Some(k) = key_of_set(set) else { return };
    let device = owner.device().clone();
    let mut store = STORE.lock().unwrap_or_else(|e| e.into_inner());
    store.retain(|(_, e)| e.device == device);
    if !store.iter().any(|(s, _)| *s == k) {
        store.push((k, Entry { state: State::Ready(ready), device, _inputs: Arc::new(inputs), queued: Instant::now(), ms }));
        DONE.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only `0` turns the hair cache / `others` warm switch off.
    #[test]
    fn hair_cache_switch() {
        assert!(hair_cache_value(None) && hair_cache_value(Some("1")) && hair_cache_value(Some("")));
        assert!(!hair_cache_value(Some("0")) && !hair_cache_value(Some(" 0 ")));
    }

    /// The key follows the input identities and the material bytes; a look that was never started is not taken.
    #[test]
    fn key_follows_inputs() {
        let a: Arc<[u8]> = Arc::from(vec![1u8; 4]);
        let b: Arc<[u8]> = Arc::from(vec![1u8; 4]);
        let s = |x: &Arc<[u8]>| HairShaders { files: vec![("hair.fxc".into(), x.clone(), "test")] };
        let k = |x: &Arc<[u8]>, m: u8| key(&s(x), &[], &mut std::iter::once([m; 96]));
        assert_eq!(k(&a, 0), k(&a.clone(), 0));
        assert_ne!(k(&a, 0), k(&b, 0), "same bytes, other identity: another entry");
        assert_ne!(k(&a, 0), k(&a, 1), "other material bytes: another entry");
    }
}
