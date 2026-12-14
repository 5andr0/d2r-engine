//! CPU recording only. The scene arms one synchronous actor call at a time.
//! No GPU object IDs, asset paths, readbacks or API calls that wait for work.
//! Indexed rows are [part, mesh, first index, index count] in command order.
//! Skin uses body mesh indices. Hair numbers its own meshes.
use super::PlayerActor;
use d2r_shader::sha256;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::rc::Rc;

// The player forwarding layers do not take a diagnostic sink. Keep the one
// outer gate independent of the collecting TLS (and its destructor).
thread_local! {
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static ROWS: RefCell<Vec<(*const PlayerActor, Value)>> = const { RefCell::new(Vec::new()) };
}

#[inline]
pub(super) fn enabled() -> bool {
    ACTIVE.get()
}

/// Never send an active scope across threads. Addresses join to the very same
/// actors inside this call only. They are never dereferenced or serialized.
pub struct Capture<'a> {
    out: &'a mut Value,
    local: PhantomData<Rc<()>>,
}

impl<'a> Capture<'a> {
    #[cold]
    pub fn begin(out: &'a mut Value) -> Self {
        assert!(!ACTIVE.replace(true), "nested actor recording");
        Self {
            out,
            local: PhantomData,
        }
    }

    #[cold]
    pub fn finish<'p>(self, players: impl IntoIterator<Item = (u32, &'p PlayerActor)>) {
        ROWS.with_borrow_mut(|rows| {
            for (id, actor) in players {
                for (key, row) in rows.iter_mut() {
                    if std::ptr::eq(*key, actor) {
                        row["player"] = json!(id);
                    }
                }
            }
            *self.out = Value::Array(rows.drain(..).map(|(_, row)| row).collect());
        });
    }
}

impl Drop for Capture<'_> {
    fn drop(&mut self) {
        ACTIVE.set(false);
        ROWS.with_borrow_mut(Vec::clear);
    }
}

// Both specializations run the same render code. The unit sink adds no
// branch, TLS access, allocation or dynamic dispatch to individual draws.
pub(crate) trait Draws {
    fn indexed(&mut self, part: &'static str, mesh: usize, first: u32, count: u32);
}

impl Draws for () {
    #[inline(always)]
    fn indexed(&mut self, _: &'static str, _: usize, _: u32, _: u32) {}
}

#[derive(Default)]
pub(super) struct Ordered(Vec<(&'static str, usize, u32, u32)>);

impl Draws for Ordered {
    fn indexed(&mut self, part: &'static str, mesh: usize, first: u32, count: u32) {
        self.0.push((part, mesh, first, count));
    }
}

pub(crate) fn matrices(rows: &[[f32; 16]]) -> String {
    let mut sha = Sha256::new();
    for row in rows {
        sha.update(row.map(f32::to_le_bytes).as_flattened());
    }
    format!("{:x}", sha.finalize())
}

// Hash the existing bind-time draw descriptors (including material maps),
// never the whole receipt, timestamps, or a fresh lookup by window key.
fn descriptors(receipt: &Value) -> Option<String> {
    let draws = receipt.get("draws")?.as_array()?;
    serde_json::to_vec(draws).ok().map(|bytes| sha256(&bytes))
}

fn inputs(actor: &PlayerActor) -> Value {
    let gpu = actor.gpu.as_ref();
    let bank = actor.last_bank.as_deref();
    let pose = actor.last_pose.as_ref();
    // Metadata of the actual retained donor views' parent textures. This
    // cannot identify the sampled subresource or the resident texel bytes.
    let textures: Vec<_> = actor.donor_images.iter().map(|(slot, view)| {
        let t = view.texture();
        let size = t.size();
        json!({"slot": slot, "format": format!("{:?}", t.format()),
            "extent": [size.width, size.height, size.depth_or_array_layers], "mips": t.mip_level_count()})
    }).collect();
    json!({
        "player": null,
        "entity_key_sha256": sha256(actor.set.entity.as_bytes()),
        "variant_key_sha256": sha256(actor.set.variant.as_bytes()), "lod": actor.set.lod,
        "at_bits": actor.at.map(f32::to_bits), "yaw_bits": actor.yaw.to_bits(),
        "bank_offset": actor.staged, "donor": actor.donor, "rebinds": actor.rebinds,
        "donor_textures": textures,
        "source_bank_sha256": gpu.map(|g| sha256(g.source_bank())),
        "cached_bank_sha256": bank.map(sha256),
        "cached_world_sha256": bank.and_then(|b| b.get(..64)).map(sha256),
        "cached_pose_key_sha256": pose.and_then(|(key, _)| serde_json::to_vec(key).ok()).map(|b| sha256(&b)),
        "cached_skin_matrices_sha256": pose.map(|(_, p)| matrices(&p.skin)),
        "gpu_skin4": gpu.map(|g| g.is_skin4()),
        "body_bind_draws_sha256": gpu.and_then(|g| descriptors(&g.receipt)),
        "skin_bind_draws_sha256": actor.skin.as_ref().and_then(|s| descriptors(&s.receipt)),
        "hair_bind_draws_sha256": actor.hair.as_ref().and_then(|h| descriptors(&h.receipt)),
        "skin_inputs": actor.skin.as_ref().map(|s| s.bench_inputs(&actor.donor_images)),
        "hair_inputs": actor.hair.as_ref().map(|h| h.bench_inputs()),
    })
}

#[cold]
pub(super) fn colour(actor: &PlayerActor, record: impl FnOnce(&mut Ordered)) {
    let mut draws = Ordered::default();
    record(&mut draws);
    let mut row = inputs(actor);
    row["indexed"] = json!(draws.0);
    ROWS.with_borrow_mut(|rows| rows.push((actor, row)));
}

#[cold]
pub(super) fn secondary(
    actor: &PlayerActor,
    view: &[f32; 16],
    clip: &[f32; 16],
    count: Option<usize>,
) {
    let row = json!({"player": null, "draws": count, "bank_offset": actor.staged,
        "view_sha256": matrices(std::slice::from_ref(view)), "clip_sha256": matrices(std::slice::from_ref(clip))});
    ROWS.with_borrow_mut(|rows| rows.push((actor, row)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_and_recorded_sinks_preserve_the_same_command_order() {
        fn submit(sink: &mut impl Draws) -> Vec<u32> {
            let mut commands = vec![];
            for (part, first) in [
                ("body", 9),
                ("skin", 1),
                ("hair_depth", 7),
                ("hair_opaque", 7),
                ("tint", 4),
            ] {
                commands.push(first);
                sink.indexed(part, 0, first, 3);
            }
            commands
        }
        let mut draws = Ordered::default();
        assert_eq!(submit(&mut ()), submit(&mut draws));
        assert_eq!(
            json!(draws.0),
            json!([
                ["body", 0, 9, 3],
                ["skin", 0, 1, 3],
                ["hair_depth", 0, 7, 3],
                ["hair_opaque", 0, 7, 3],
                ["tint", 0, 4, 3]
            ])
        );
    }

    #[test]
    fn scope_is_thread_local_and_drops_unfinished_rows() {
        assert!(!enabled());
        let mut out = Value::Null;
        {
            let _capture = Capture::begin(&mut out);
            assert!(enabled());
            assert!(!std::thread::spawn(enabled).join().unwrap());
            ROWS.with_borrow_mut(|rows| rows.push((std::ptr::null(), json!({"old": true}))));
        }
        assert!(!enabled());
        assert_eq!(out, Value::Null);
        Capture::begin(&mut out).finish([]);
        assert_eq!(out, json!([]));
        assert!(!enabled());
    }

    #[test]
    fn only_observed_descriptor_and_exact_matrix_bytes_are_hashed() {
        let a = json!({"draws": [{"first": 1}], "ms": 10});
        let mut b = a.clone();
        b["ms"] = json!(30);
        assert_eq!(descriptors(&a), descriptors(&b));
        assert_eq!(descriptors(&Value::Null), None);
        b["draws"][0]["first"] = json!(2);
        assert_ne!(descriptors(&a), descriptors(&b));
        let mut rows = [[0.0; 16]; 2];
        assert_eq!(matrices(&rows), sha256(&[0; 128]));
        rows[1][15] = -0.0;
        assert_ne!(matrices(&rows), sha256(&[0; 128]));
    }
}
