//! `_pksi_vvCreateAnimatedModelInstance_SI` / `_pksi_vvDestroyAnimatedModelInstance_SI`, the
//! object-effect model instances (SpawnObjectEffect).
//!
//! SOURCE (static):
//! - create: per particle, int4 `AnimatedModelInstanceIds`. Unused entries hold 0x80000000. One entry per model
//!   renderer of the layer, in renderer order, at most 4. A renderer counts when it uses the context model, or
//!   when it has its own mesh resource.
//! - A context-model renderer receives an id only while the effect's context model is available. The context is
//!   handed over once: the first create of the effect consumes it. Otherwise the original logs "Attempted to add
//!   invalid model instance to object effect" and the entry stays 0x80000000.
//! - ids are the first free slot of a 1024-entry occupancy table, 0x80000000 when the table is full.
//! - destroy(ids, bool): when the bool lane is true, every id other than 0x80000000 is released.
//!
//! HYPOTHESIS:
//! - "uses the context model" = a GeometryMesh renderer with an empty `General.Mesh`;
//! - "own mesh" = a GeometryMesh renderer with a `General.Mesh` path.
//!
//! HOST POLICY: the table belongs to the effect instance. The original table is global; only the id values differ,
//! and the viewer draws by particle, not by id.

/// The invalid id (create default, destroy skip value).
pub const INVALID: i32 = 0x8000_0000u32 as i32;
const CAP: usize = 1024;

/// The object-effect model table of one effect instance.
#[derive(Clone, Debug)]
pub struct ModelPool {
    used: Vec<bool>,
    /// The effect's context model (the entity model the object effect was spawned on), not yet taken.
    context: bool,
    /// Live ids and whether each uses the context model (for the host draw).
    pub live: Vec<(i32, bool)>,
    /// Creates refused because no context model was available (the original logs and ignores them).
    pub refused: u32,
}
impl Default for ModelPool {
    fn default() -> Self {
        Self { used: vec![false; CAP], context: false, live: Vec::new(), refused: 0 }
    }
}
impl ModelPool {
    /// Host: the effect was spawned on an entity model (object effect). Consumed by the first create.
    pub fn set_context(&mut self, available: bool) {
        self.context = available;
    }
    fn alloc(&mut self) -> i32 {
        match self.used.iter().position(|u| !*u) {
            Some(i) => {
                self.used[i] = true;
                i as i32
            }
            None => INVALID,
        }
    }
    /// One create: `renderers` = the layer's model renderers in order (true = uses the context model).
    pub fn create(&mut self, renderers: &[bool]) -> [i32; 4] {
        let mut out = [INVALID; 4];
        // The context is looked up and erased once per create call (first create of the effect only).
        let context = std::mem::take(&mut self.context);
        for (k, uses_context) in renderers.iter().take(4).enumerate() {
            if *uses_context && !context {
                self.refused += 1;
                continue;
            }
            let id = self.alloc();
            if id != INVALID {
                self.live.push((id, *uses_context));
            }
            out[k] = id;
        }
        out
    }
    pub fn destroy(&mut self, ids: [i32; 4]) {
        for id in ids {
            if id == INVALID || id < 0 || id as usize >= CAP {
                continue;
            }
            self.used[id as usize] = false;
            self.live.retain(|(l, _)| *l != id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn context_is_taken_once() {
        let mut p = ModelPool::default();
        assert_eq!(p.create(&[true]), [INVALID; 4], "no context: refused");
        assert_eq!(p.refused, 1);
        p.set_context(true);
        assert_eq!(p.create(&[true]), [0, INVALID, INVALID, INVALID]);
        assert_eq!(p.create(&[true])[0], INVALID, "the context is handed over once");
        assert_eq!(p.create(&[false, true])[0], 1, "an own-mesh renderer needs no context");
        p.destroy([0, INVALID, INVALID, INVALID]);
        assert_eq!(p.live, vec![(1, false)]);
        p.set_context(true);
        assert_eq!(p.create(&[true])[0], 0, "a released slot is reused first");
    }
}
