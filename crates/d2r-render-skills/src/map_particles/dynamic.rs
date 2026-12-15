//! Effect instances of server-spawned objects, outside the window lifecycle.
//!
//! A window placement spawns when its window becomes resident and despawns with it (`ParticleStreamer::sync`). A server
//! object (a town portal from 0x51) has no window placement: the host spawns its effect when the object arrives and
//! despawns it when the object leaves (`world_host::object_fx`). The instance lives in `instances` like a
//! window instance (same select, advance, native simulation and draw), but no window owns it, so `sync` never
//! despawns it.
use super::*;

impl ParticleStreamer {
    /// Spawns one object effect at scene time `now`. The effect must be in the catalogue (bound by the native set at
    /// attach). Returns the instance serial.
    pub fn spawn_dynamic(&mut self, p: &VfxPlacement, owner: ParticleOwner, now: f64) -> Result<u64> {
        let key = p.effect_key();
        let effect = self
            .catalogue
            .effects
            .get(&key)
            .cloned()
            .ok_or_else(|| bad("object effect without loaded original effect"))?;
        let bounds = effect.bounds;
        self.serial += 1;
        let world = world_f32(p);
        let inst = ParticleInstance { serial: self.serial, window: p.window, key, world, spawned: now, entity_id: p.id, source: p.source.clone(), owner: Some(owner), world_bounds: cull_world_bounds(&bounds, &world) };
        if let Some(n) = &mut self.native {
            n.ensure_registered(&inst.key, effect);
            n.start(&inst);
        }
        self.instances.insert(self.serial, inst);
        Ok(self.serial)
    }

    /// Despawns a [`Self::spawn_dynamic`] instance. False when it is not resident.
    pub fn despawn_dynamic(&mut self, serial: u64) -> bool {
        if let Some(n) = &mut self.native {
            n.stop(serial);
        }
        self.instances.remove(&serial).is_some()
    }

    /// Whether `serial` is a resident instance (a rebuilt streamer holds none of the old serials).
    pub fn resident(&self, serial: u64) -> bool {
        self.instances.contains_key(&serial)
    }

    /// Writes object mode `state` into `__a_ObjectState` of one instance and its running simulation.
    pub fn set_dynamic_state(&mut self, serial: u64, state: u32) {
        if let Some(o) = self.instances.get_mut(&serial).and_then(|i| i.owner.as_mut()) {
            o.state = state;
        }
        if let Some(sim) = self.native.as_mut().and_then(|n| n.sims.get_mut(&serial)) {
            sim.inst.cfg.object_state = Some(state as i32);
        }
    }
}
