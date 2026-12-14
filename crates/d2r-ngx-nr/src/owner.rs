//! dlsskeys step 3 (user 2026-11-22 15:22, -57s black picture): one NGX owner per D3D12 device.
//!
//! DLSS SR (d2r-ngx-sr) and DLSS NR (this crate) link the same static NGX library, so NGX state is one per
//! process. Before this module each feature owner did its own `Init` and, at its end, `Shutdown1(device)`:
//! - a second `Init` on a device that is already initialised did not find its feature (NR beside SR:
//!   0xBAD0000B / FeatureInitResult 0xBAD00004; SR beside NR: Available=0). HYPOTHESIS: the first `Init`'s search
//!   path list stays in force, and it named only the first feature's runtime folder;
//! - the failing owner's `Shutdown1` ended NGX for the other one too (SR evaluations then failed 0xBAD00007,
//!   NotInitialized: the black picture);
//! - a concurrent `Init` on a worker beside the frame thread's evaluations lost the device (hold live_nr).
//!
//! Here: the first user of a device does the one `Init`, with ITS runtime folders first and then every runtime
//! folder registered by the runtime searches ([`register_dirs`]), so the other feature finds its runtime too.
//! Later users only count. `Shutdown1` runs once, when the last user's [`Lease`] drops. Every NGX call of both
//! crates runs under one process lock ([`calls`]), so calls never overlap (HYPOTHESIS: serialised calls from
//! different threads are accepted; NVIDIA's rule is "not concurrent").
//!
//! `D2R_NGX_OWNER=0` turns this off: every user does its own `Init` and `Shutdown1` again (the old path).
//! CPU only and generic (the caller passes its own `Init` / `Shutdown1` calls), so it builds without the SDK.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

/// The process lock every NGX call of SR and NR runs under. Not re-entrant: never call [`acquire`] or drop a
/// [`Lease`] while holding it.
static CALLS: Mutex<()> = Mutex::new(());
/// Users per device (key = the raw ID3D12Device pointer) and the device's Shutdown call.
static DEVICES: Mutex<Option<HashMap<usize, Entry>>> = Mutex::new(None);
/// Runtime folders found by the runtime searches (SR and NR), in the order they were found.
static DIRS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

struct Entry {
    users: u32,
    shutdown: Box<dyn Fn() -> u32 + Send>,
}

fn lock<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The one-owner path is on (default); `D2R_NGX_OWNER=0` turns it off.
pub fn enabled() -> bool {
    !std::env::var("D2R_NGX_OWNER").is_ok_and(|v| v.trim() == "0")
}

/// Guard of the process NGX call lock: hold it around every NGX call (Init, GetCapabilityParameters,
/// CreateFeature, EvaluateFeature, ReleaseFeature, DestroyParameters, Shutdown1).
pub fn calls() -> MutexGuard<'static, ()> {
    lock(&CALLS)
}

/// A runtime search found these folders: the device's one `Init` names them after the first user's own folders.
pub fn register_dirs(dirs: &[PathBuf]) {
    let mut g = lock(&DIRS);
    for d in dirs {
        if !g.contains(d) {
            g.push(d.clone());
        }
    }
}

/// The search path list of an `Init` by a user with runtime folders `own`: `own` first, then the registered ones.
pub fn init_dirs(own: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for d in own.iter().chain(lock(&DIRS).iter()) {
        if !out.contains(d) {
            out.push(d.clone());
        }
    }
    out
}

/// One user's hold on NGX for a device; dropping the last one runs the device's `Shutdown1`.
pub struct Lease {
    key: usize,
    /// Off path: this user's own Shutdown call (run at drop).
    own_shutdown: Option<Box<dyn Fn() -> u32 + Send>>,
    /// Which user this was (console lines).
    who: &'static str,
    /// The `Init` result code of this user (0x1 for a counted user).
    pub init_code: u32,
    /// This user did the device's `Init` (false: an existing `Init` was shared).
    pub did_init: bool,
}

/// `who` starts using NGX on device `key`. The first user runs `init` with [`init_dirs`]`(own)` (under the call
/// lock); later users of the same device share that `Init`. Err = the `Init` result code (NGX success is bit 0
/// clear of 0xBAD00000; the caller's own check names it). `shutdown` is the device's `Shutdown1` call.
pub fn acquire(key: usize, own: &[PathBuf], who: &'static str, init: impl FnOnce(&[PathBuf]) -> u32, shutdown: Box<dyn Fn() -> u32 + Send>) -> Result<Lease, u32> {
    let ok = |r: u32| r & 0xFFF0_0000 != 0xBAD0_0000;
    if !enabled() {
        let dirs = own.to_vec();
        let r = {
            let _c = calls();
            init(&dirs)
        };
        return if ok(r) { Ok(Lease { key, own_shutdown: Some(shutdown), who, init_code: r, did_init: true }) } else { Err(r) };
    }
    let mut g = lock(&DEVICES);
    let map = g.get_or_insert_with(HashMap::new);
    if let Some(e) = map.get_mut(&key) {
        e.users += 1;
        println!("1245 NGX owner: {who} shares the device's NGX Init ({} users)", e.users);
        return Ok(Lease { key, own_shutdown: None, who, init_code: 1, did_init: false });
    }
    let dirs = init_dirs(own);
    let r = {
        let _c = calls();
        init(&dirs)
    };
    let list: Vec<String> = dirs.iter().map(|d| d.display().to_string()).collect();
    println!("1245 NGX owner: {who} does the device's NGX Init = 0x{r:X}, runtime search paths [{}]", list.join("; "));
    if !ok(r) {
        return Err(r);
    }
    map.insert(key, Entry { users: 1, shutdown });
    Ok(Lease { key, own_shutdown: None, who, init_code: r, did_init: true })
}

/// Users holding NGX on device `key` (0 = not initialised by the owner).
pub fn users(key: usize) -> u32 {
    lock(&DEVICES).as_ref().and_then(|m| m.get(&key)).map_or(0, |e| e.users)
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(s) = self.own_shutdown.take() {
            let _c = calls();
            s();
            return;
        }
        let mut g = lock(&DEVICES);
        let Some(map) = g.as_mut() else { return };
        let Some(e) = map.get_mut(&self.key) else { return };
        e.users -= 1;
        if e.users > 0 {
            println!("1245 NGX owner: {} ends; NGX stays initialised for {} other user(s)", self.who, e.users);
            return;
        }
        let e = map.remove(&self.key).expect("entry");
        let r = {
            let _c = calls();
            (e.shutdown)()
        };
        println!("1245 NGX owner: {} was the last user; Shutdown1 = 0x{r:X}", self.who);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    fn counter() -> (Arc<AtomicU32>, Arc<AtomicU32>) {
        (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)))
    }

    #[test]
    fn owner_one_init_one_shutdown_for_two_users() {
        let (inits, downs) = counter();
        let key = 0x1245_0001;
        let mk = |who| {
            let (i, d) = (inits.clone(), downs.clone());
            acquire(key, &[PathBuf::from("a")], who, move |_| { i.fetch_add(1, Ordering::SeqCst); 1 }, Box::new(move || { d.fetch_add(1, Ordering::SeqCst); 1 }))
        };
        let sr = mk("SR").unwrap();
        let nr = mk("NR").unwrap();
        assert!(sr.did_init && !nr.did_init);
        assert_eq!((inits.load(Ordering::SeqCst), users(key)), (1, 2));
        drop(sr);
        assert_eq!((downs.load(Ordering::SeqCst), users(key)), (0, 1), "the first user's end must not shut NGX down");
        drop(nr);
        assert_eq!((downs.load(Ordering::SeqCst), users(key)), (1, 0));
    }

    #[test]
    fn owner_failed_init_leaves_no_entry_and_no_shutdown() {
        let (_, downs) = counter();
        let key = 0x1245_0002;
        let d = downs.clone();
        let r = acquire(key, &[], "NR", |_| 0xBAD0_000B, Box::new(move || { d.fetch_add(1, Ordering::SeqCst); 1 }));
        assert_eq!(r.err(), Some(0xBAD0_000B));
        assert_eq!((users(key), downs.load(Ordering::SeqCst)), (0, 0));
    }

    #[test]
    fn owner_init_names_own_folders_first_then_registered() {
        register_dirs(&[PathBuf::from("nr-cache"), PathBuf::from("game")]);
        let dirs = init_dirs(&[PathBuf::from("game")]);
        assert_eq!(dirs[0], PathBuf::from("game"));
        assert!(dirs.contains(&PathBuf::from("nr-cache")));
        assert_eq!(dirs.iter().filter(|d| d.as_os_str() == "game").count(), 1);
    }

    #[test]
    fn owner_devices_are_independent() {
        let ok = |_: &[PathBuf]| 1u32;
        let a = acquire(0x1245_0003, &[], "preflight", ok, Box::new(|| 1)).unwrap();
        let b = acquire(0x1245_0004, &[], "SR", ok, Box::new(|| 1)).unwrap();
        assert!(a.did_init && b.did_init);
        drop(a);
        assert_eq!(users(0x1245_0004), 1);
    }
}
