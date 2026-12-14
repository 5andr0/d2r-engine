//! hitch: equipment effect programs loaded off the frame thread (AUTHORED host scheduling; no source
//! value changes).
//!
//! Measured (m1c hold, 4K): the first Fallen torch flame spent 288 ms on the frame thread in
//! `NativeEffect::load` (file read, `EffectProgram::bind`, capture plan, records) inside
//! `CastFx::equipment_fx`. [`preload`] runs the same load on a worker as soon as the effect
//! joins the start catalogue; the first instance takes the loaded program ([`take`]). When the worker
//! has not finished yet, the first instance waits for it (a shorter stall, printed); a failed preload
//! falls back to the former inline load. Off: `D2R_EFFECT_PRELOAD=0`.
use crate::map_particles::native_particles::NativeEffect;
use crate::map_particles::ParticleEffect;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

type Loaded = Result<(NativeEffect, f64), String>;

static PRELOADS: Mutex<Option<HashMap<String, JoinHandle<Loaded>>>> = Mutex::new(None);

/// The preload runs unless `D2R_EFFECT_PRELOAD=0`.
pub fn on() -> bool {
    std::env::var("D2R_EFFECT_PRELOAD").map_or(true, |v| v != "0")
}

/// Loads `effect` (catalogue key `key`) under `extracted` on a worker thread (once per key).
pub fn preload(extracted: &Path, key: &str, effect: Arc<ParticleEffect>) {
    if !on() {
        return;
    }
    let mut g = PRELOADS.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(HashMap::new);
    if m.contains_key(key) {
        return;
    }
    let dir = extracted.to_path_buf();
    let k = key.to_string();
    match std::thread::Builder::new().name("effect preload".into()).spawn(move || {
        let t0 = Instant::now();
        let r = NativeEffect::load(&dir, effect).map_err(|e| format!("{e:?}"));
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        d2r_assets::hitch::record(format!("effect preload {k}"), ms);
        r.map(|n| (n, ms))
    }) {
        Ok(h) => {
            m.insert(key.to_string(), h);
            println!("906 hitch effect {key}: loading off the frame thread (D2R_EFFECT_PRELOAD=0 off)");
        }
        Err(e) => println!("906 hitch effect {key}: preload thread not started ({e}); loaded inline at its first use"),
    }
}

/// The preloaded program of `key` (None = never preloaded, or the preload failed: load inline). Waits for
/// a preload that is still running; the wait is printed.
pub fn take(key: &str) -> Option<NativeEffect> {
    let h = PRELOADS.lock().unwrap_or_else(|e| e.into_inner()).as_mut()?.remove(key)?;
    let finished = h.is_finished();
    let t0 = Instant::now();
    let r = h.join();
    let waited = t0.elapsed().as_secs_f64() * 1e3;
    match r {
        Ok(Ok((n, ms))) => {
            if finished {
                println!("906 hitch effect {key}: first use took the program loaded off the frame thread ({ms:.0} ms on the worker, no wait)");
            } else {
                println!("906 hitch effect {key}: first use WAITED {waited:.0} ms for the worker (load {ms:.0} ms)");
            }
            Some(n)
        }
        Ok(Err(e)) => {
            println!("906 hitch effect {key}: preload failed ({e}); loaded inline");
            None
        }
        Err(_) => {
            println!("906 hitch effect {key}: preload thread panicked; loaded inline");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key that was never preloaded is loaded inline (no wait, no program).
    #[test]
    fn take_without_preload_is_none() {
        assert!(take("data/hd/vfx/particles/none.particles").is_none());
    }
}
