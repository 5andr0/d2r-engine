//! diablo D4 step 4 (monfx decal plan): live particle Decal renderers -> 112-byte decal records for the
//! decal receivers (the producer side of `map_lights::pack_decals` / `tile_decals`).
//!
//! Same readout as light1124 (`map_particle_lights`): every live particle of each decal renderer, its plan inputs
//! from the PVM instance (pool ext slots or plan constants).
//! - Renderer selection and cache entry: `d2r_particles::decal::DecalCache::from_props` (SOURCE binder lift):
//!   the `Decal` property, the four map paths, the ApplyTo booleans and `Emissive`.
//! - Inputs: semantic 0 (position) and the eight `Decal.*` streams (`DECAL_STREAMS`), the two emissive streams
//!   only with the cache's emissive bit (SOURCE update body).
//! - Record: `write_record(inputs, slots, A)` with A = instance world x `map_lights::decal_attachment(view)`.
//!   HYPOTHESIS (decal plan item 1): the update's A is the same matrix the light branch applies to light positions;
//!   lights reach the grid as instance-local -> world (`world`, as light1124) -> view (`vr`), so A = world x vr.
//! HOST POLICY mapping: the binder's property byte (+4 of the runtime property record) is read as the low byte of
//! `PropertyValueNumeric` (as every other renderer flag here), strings from `PropertyValueStr`.
//! Admission: the grid takes at most 63 decals (t4 bits 0..5); further live decals are WITHHELD and counted (the
//! original pool / admission order beyond that is UNRESOLVED).
use crate::map_lights::{MAX_DECALS, decal_attachment};
use d2r_particles::decal::{DECAL_STREAMS, DecalCache, DecalInputs, DecalSlots, EMISSIVE_STREAMS, Mat4, mul_rows, write_record};
use d2r_particles::decal_slots::DecalTextures;
use d2r_particles::pvm::{EffectInstance, EffectProgram, capture::LayerPlan};

/// Row-vector 4x4 (row 3 = translation), as the particle instances' `world`.
pub type M4 = [f32; 16];

/// One decal renderer: layer, renderer index, its cache entry and plan input indices
/// (semantic 0, the eight `Decal.*` streams, then the two emissive streams when the cache reads them).
#[derive(Clone, Debug, PartialEq)]
pub struct DecalRenderer {
    pub layer: usize,
    pub renderer: usize,
    pub cache: DecalCache,
    pub inputs: Vec<usize>,
    handle: HandleInputs,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum HandleInputs {
    Pair(u16),
    Scalars { uid: u16, slot: u16 },
}

impl HandleInputs {
    fn words(self, read: impl Fn(u16) -> Option<[u32; 4]>) -> Option<(i32, i32)> {
        let (uid, slot) = match self {
            Self::Pair(s) => { let pair = read(s)?; (pair[0], pair[1]) }
            Self::Scalars { uid, slot } => (read(uid)?[0], read(slot)?[0]),
        };
        Some((uid as i32, slot as i32))
    }
}

/// Renderer properties as the binder reads them: low byte of the numeric value, and the string value.
fn props(program: &EffectProgram, li: usize, ri: usize) -> Result<Vec<(String, u32, String)>, String> {
    let model = program.model();
    let uid = &program.layers.get(li).ok_or("record layer")?.source_uid;
    let cache = model.objects.iter().find(|o| o.uid_is(uid)).ok_or("layer cache")?;
    let rid = *cache.links("Renderers").get(ri).ok_or("record renderer")?;
    let rr = model.object(rid).ok_or("renderer object")?;
    let mut out = Vec::new();
    for u in rr.links("Properties") {
        let o = model.object(u).ok_or("renderer property")?;
        let b = o.bytes("PropertyValueNumeric");
        out.push((o.string("PropertyName").to_owned(), b.first().copied().unwrap_or(0) as u32, o.string("PropertyValueStr").to_owned()));
    }
    Ok(out)
}

/// The decal renderers of a bound program (empty when it has none). Errors name the layer / renderer whose decal
/// inputs are missing from the plan.
pub fn decal_renderers(program: &EffectProgram, plans: &[LayerPlan]) -> Result<Vec<DecalRenderer>, String> {
    let mut out = Vec::new();
    for (li, lp) in program.layers.iter().enumerate() {
        for ri in 0..lp.renderers.len() {
            let p = props(program, li, ri)?;
            let boolean = |n: &str| p.iter().any(|(k, v, _)| k == n && *v != 0);
            let string = |n: &str| p.iter().find(|(k, _, _)| k == n).map(|(_, _, s)| s.clone());
            let Some(cache) = DecalCache::from_props(boolean, string) else { continue };
            let plan = &plans.get(li).ok_or_else(|| format!("layer {li}: no input plan"))?.inputs;
            let find = |f: &dyn Fn(&d2r_particles::pvm::capture::InputPlan) -> bool| plan.iter().position(|i| i.renderer == ri && f(i));
            let mut inputs = vec![find(&|i| i.semantic == 0 && i.name.is_empty())];
            inputs.extend(DECAL_STREAMS.iter().map(|s| find(&|i| i.name == *s)));
            if cache.reads_emissive() {
                inputs.extend(EMISSIVE_STREAMS.iter().map(|s| find(&|i| i.name == *s)));
            }
            let inputs: Option<Vec<usize>> = inputs.into_iter().collect();
            let inputs = inputs.ok_or_else(|| format!("layer {li} renderer {ri}: decal inputs missing from the plan"))?;
            let slot = |name, ty| plan.iter().find(|i| i.renderer == ri && i.name == name && i.native_type == ty).and_then(|i| i.slot);
            let handle = match (slot("Light.UID", 25), slot("Light.Handle", 25), slot("Light.Handle", 26)) {
                (Some(uid), Some(slot), None) => HandleInputs::Scalars { uid, slot },
                (None, None, Some(pair)) => HandleInputs::Pair(pair),
                _ => return Err(format!("layer {li} renderer {ri}: unresolved decal handle layout")),
            };
            if inputs.iter().any(|&i| plan[i].slot.is_none() && plan[i].constant.is_none()) {
                return Err(format!("layer {li} renderer {ri}: unresolved decal stream"));
            }
            out.push(DecalRenderer { layer: li, renderer: ri, cache, inputs, handle });
        }
    }
    Ok(out)
}

/// One live decal particle of this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct DecalSample {
    pub layer: usize,
    pub renderer: usize,
    pub particle: usize,
    pub handle: (i32, i32),
    pub inputs: DecalInputs,
}

/// The live decal particles of `inst` (pool order per renderer). Positions stay in the instance's space (the record's
/// A carries `world`, see [`attachment`]).
pub fn decal_samples(inst: &EffectInstance, plans: &[LayerPlan], renderers: &[DecalRenderer]) -> Vec<DecalSample> {
    let mut out = Vec::new();
    let enabled: std::collections::BTreeSet<_> = inst.decals().live()
        .filter_map(|(uid, slot, enabled)| enabled.then_some((uid, slot))).collect();
    if enabled.is_empty() { return out; }
    for r in renderers {
        let (Some(pool), Some(plan)) = (inst.pools.get(r.layer), plans.get(r.layer)) else { continue };
        let ec = pool.ext_count;
        for (pi, p) in pool.particles.iter().enumerate() {
            if p.is_dead() {
                continue;
            }
            let ext = &pool.ext[pi * ec..(pi + 1) * ec];
            let Some(handle) = r.handle.words(|s| ext.get(s as usize).map(|v| v.l)) else { continue };
            if !enabled.contains(&handle) { continue; }
            // Every required input must resolve in this particle's own extent.
            let mut streams = [[0.; 4]; 11];
            let resolved = r.inputs.iter().zip(&mut streams).all(|(&i, dst)| {
                let input = &plan.inputs[i];
                let value = match input.slot {
                    Some(slot) => ext.get(usize::from(slot)).map(|v| v.l),
                    None => input.constant,
                };
                value.is_some_and(|words| { *dst = words.map(f32::from_bits); true })
            });
            if !resolved { continue; }
            let read = |k: usize| streams[k];
            let v3 = |k: usize| {
                let v = read(k);
                [v[0], v[1], v[2]]
            };
            let inputs = DecalInputs {
                position: v3(0),
                direction: v3(1),
                size: v3(2),
                edge_fade: read(3)[0],
                fade_in_angle: read(4)[0],
                fade_out_angle: read(5)[0],
                decal_weight: read(6)[0],
                threshold_value: read(7)[0],
                threshold_hardness: read(8)[0],
                emissive: r.cache.reads_emissive().then(|| (read(9)[0], read(10)[0])),
            };
            out.push(DecalSample { layer: r.layer, renderer: r.renderer, particle: pi, handle, inputs });
        }
    }
    out
}

/// A = instance world x `decal_attachment(view)` (HYPOTHESIS, module doc).
pub fn attachment(world: &M4, view: &[f32; 16]) -> Mat4 {
    let w: Mat4 = std::array::from_fn(|r| std::array::from_fn(|c| world[r * 4 + c]));
    mul_rows(&w, &decal_attachment(view))
}

/// Requests the texture slots of a program's decal renderers once, when the program is bound (SOURCE: the binder
/// requests per cache entry, not per frame). The caller uploads `textures.requested` and calls [`release`] when
/// the program is dropped.
pub fn bind_slots(renderers: &[DecalRenderer], textures: &mut DecalTextures) -> Vec<DecalSlots> {
    renderers.iter().map(|r| r.cache.slots(textures)).collect()
}
/// Releases slots from [`bind_slots`] (the permanent default alpha slot is kept, SOURCE).
pub fn release(slots: &[DecalSlots], textures: &mut DecalTextures) -> Result<(), String> {
    slots.iter().try_for_each(|s| textures.release(&s.indices).map_err(|e| e.0))
}

/// Append this owner's records to the frame. Report each accepted particle at its actual row.
pub fn append_records(
    records: &mut Vec<[u8; 112]>, samples: &[DecalSample], renderers: &[DecalRenderer],
    slots: &[DecalSlots], attachment: &Mat4, mut accepted: impl FnMut(usize, &DecalSample, &DecalSlots),
) -> usize {
    let start = records.len();
    for s in samples {
        if records.len() >= MAX_DECALS { break; }
        let Some(slot) = renderers.iter().position(|r| (r.layer, r.renderer) == (s.layer, s.renderer)).and_then(|i| slots.get(i)) else { continue };
        let record = write_record(&s.inputs, slot, attachment);
        if crate::map_lights::decal_corners(&record).is_err() { continue; }
        accepted(records.len(), s, slot);
        records.push(record);
    }
    samples.len() - (records.len() - start)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handle_pair_layout_matches_scalar_streams() {
        let read = |s| match s { 2 => Some([42, 3, 0, 0]), 4 => Some([42, 0, 0, 0]), 5 => Some([3, 0, 0, 0]), _ => None };
        assert_eq!(HandleInputs::Pair(2).words(read), Some((42,3)));
        assert_eq!(HandleInputs::Scalars { uid:4, slot:5 }.words(read), Some((42,3)));
        assert_eq!(HandleInputs::Pair(1).words(read), None);
    }

    #[test]
    fn attachment_composes_world_then_view() {
        let mut world = [0f32; 16];
        for i in 0..4 {
            world[i * 5] = 1.;
        }
        world[12] = 5.; // translate x by 5
        let mut view = [0f32; 16];
        for i in 0..4 {
            view[i * 5] = 1.;
        }
        let a = attachment(&world, &view);
        // world translation survives, z flips (diag(1, 1, -1, 1)).
        assert_eq!(a[3], [5., 0., 0., 1.]);
        assert_eq!(a[2], [0., 0., -1., 0.]);
    }
}
