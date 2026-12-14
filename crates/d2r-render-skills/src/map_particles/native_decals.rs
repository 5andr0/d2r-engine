//! The Decal renderers of native map particle programs reach the resident-terrain decal receiver.
//!
//! SOURCE (installed CASC, read 2026-12-08): the preset fire objects FireSmall / FireMedium / FireLarge
//! (`data/hd/objects/vfx_only/fire_*.json`) install no model; their whole look is the particle program
//! `vfx_fire_{small,medium,large}.particles`. Each program has a Decal renderer (`vfx/materials/Diablo_Decal.pkma`,
//! `Decal.DiffuseMap` `T_FX_burning_ash_ALB`, `Decal.EmissiveMap` `T_FX_burning_ash_E`, `Decal.OrmMap`
//! `T_FX_burning_ash_01_ORM`) that calls `AllocateDecal` / `UpdateDecal`. That is the dark pool under every fire in the
//! user's retail reference (Andariel's arena, ZIP 47d report). The native set simulated the layer, but only the
//! Corpse Explosion and critter decals (`world_host::decal_blood`) fed the receiver, so the pool never drew.
//!
//! Route: after the particle select advances the native sims, [`publish`] samples every live decal particle of
//! the sims whose program carries a Decal renderer (`decal_renderers` / `decal_samples`, the same functions as
//! the blood decals), with the sim's placement world as the attachment. `Decals::collect` appends the last
//! published set. The select runs on a worker beside the decal collect, so the receiver draws the set of the previous
//! select (one frame late; the fires are static). A set older than [`STALE_MS`] is dropped (scene change).
//!
//! `D2R_NATIVE_DECALS=0`: off (the former look: no pool).
//! HOST POLICY: the receiver holds 63 records per frame (`DECAL_GRID_BYTES`); records past that are withheld
//! by the existing packer, in sim serial order.
use super::native_particles::NativeSet;
use crate::map_particle_decals as pd;
use std::{collections::BTreeMap, sync::{Arc, Mutex, OnceLock}, time::Instant};

pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_NATIVE_DECALS").map_or(true, |v| v.trim() != "0"))
}

/// A published set older than this is not drawn (the native set that made it is gone).
pub const STALE_MS: u128 = 500;

#[derive(Clone)]
pub struct NativeDecal {
    pub serial: u64,
    pub tick: u64,
    pub key: String,
    pub renderers: Arc<Vec<pd::DecalRenderer>>,
    pub samples: Vec<pd::DecalSample>,
    pub world: pd::M4,
}

type Renderers = BTreeMap<String, Option<Arc<Vec<pd::DecalRenderer>>>>;
fn renderers() -> &'static Mutex<Renderers> {
    static R: OnceLock<Mutex<Renderers>> = OnceLock::new();
    R.get_or_init(Default::default)
}
fn latest() -> &'static Mutex<Option<(Instant, Vec<NativeDecal>)>> {
    static L: OnceLock<Mutex<Option<(Instant, Vec<NativeDecal>)>>> = OnceLock::new();
    L.get_or_init(Default::default)
}

/// Samples the live decal particles of every native sim (called after the select advanced them).
pub fn publish(set: &NativeSet) {
    if !on() {
        return;
    }
    let mut cache = renderers().lock().unwrap_or_else(|p| p.into_inner());
    let mut out = Vec::new();
    for (&serial, sim) in &set.sims {
        let effect = sim.effect();
        let key = &effect.effect.key;
        let renderers = cache.entry(key.clone()).or_insert_with(|| match pd::decal_renderers(&effect.program, &effect.plans) {
            Ok(r) if r.is_empty() => None,
            Ok(r) => {
                println!("906 native decal {key}: {} decal renderer(s) routed to the terrain receiver (D2R_NATIVE_DECALS=0 off)", r.len());
                Some(Arc::new(r))
            }
            Err(e) => {
                eprintln!("906 native decal {key} withheld: {e}");
                None
            }
        });
        let Some(renderers) = renderers.clone() else { continue };
        let samples = pd::decal_samples(&sim.inst, &effect.plans, &renderers);
        if samples.is_empty() {
            continue;
        }
        out.push(NativeDecal { serial, tick: sim.inst.frame, key: key.clone(), renderers, samples, world: *sim.world() });
    }
    *latest().lock().unwrap_or_else(|p| p.into_inner()) = Some((Instant::now(), out));
}

/// The last published set (empty when off, never published, or stale).
pub fn latest_set() -> Vec<NativeDecal> {
    if !on() {
        return Vec::new();
    }
    match &*latest().lock().unwrap_or_else(|p| p.into_inner()) {
        Some((at, set)) if at.elapsed().as_millis() <= STALE_MS => set.clone(),
        _ => Vec::new(),
    }
}
