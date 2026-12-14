//! perfb dynoff (root 04:48, PF3 cut): foliage per-draw constant buffers through dynamic offsets.
//!
//! GPU result (hold d1, 2026-11-22, user recipe): the foliage draw groups held 347k of the 411k
//! shader-visible descriptors of 12 bound windows. Every Foliage draw had its own groups because its
//! constant-buffer roots bind at per-draw offsets (frame setter roots, the uploaded original bank range,
//! the unit-light flag roots, the caster view ring slot), even where the textures and samplers are the
//! same as an earlier draw's.
//!
//! Cut: the pipelines take every physical constant buffer of the caller contracts as a dynamic-offset
//! uniform (wgpu `has_dynamic_offset`; DX12 root CBV after the group's tables, the precise DXIL register
//! rule of `PreciseLayout::dx12_hlsl_options`). The group binds the buffer at offset 0 and the draw passes
//! the former binding offset at `set_bind_group`. The bytes each draw reads are unchanged; groups whose
//! textures, samplers and buffers match are then one group (the draws content dedup).
//! A pipeline with more than [`crate::precise_stage::DYNAMIC_UNIFORMS_MAX`] constant buffers keeps
//! per-draw groups and says so once. `D2R_FOLIAGE_DYNOFF=0` turns the cut off (per-draw groups).
//!
//! The OIT pair (foliage) and the key-1 opaque pair declare 9 constant buffers (VS b0 b3 b10, PS b0 b1
//! b2 b3 b6 b10); PS b10 (root 24) stays static there ([`static_for`]); the raw20, key-4 prepass and
//! caster pairs fit entirely.
//!
//! GPU result (still holds s2on / s2off / s2offb, 2026-11-22, 3840x2160, NR off): 12 bound windows hold
//! 77,496 shader-visible descriptors instead of 411,707 and 14,064 live bind groups instead of 66,419;
//! the pixel difference ON vs OFF (frame 60: 0.077 % of the pixels, max 20) is the size of OFF vs OFF
//! (0.080 %, max 20): run-to-run variation of the viewer, not the cut. Frame interval median 14.94 ms ON
//! vs 17.12 / 16.86 ms OFF (submit 3.35 vs 5.99 / 5.94 ms; GPU 13.8 vs 13.6 ms).
pub use d2r_render_actor::dynoff::*;
use d2r_shader_iridia::resource_contract::{CallerContract, RegisterClass, ResourceContractKind as K};
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Mutex;

/// (group, binding) of every physical constant buffer the pair declares.
pub fn constant_buffers(vs: &CallerContract, ps: &CallerContract) -> BTreeSet<(u32, u32)> {
    [vs, ps]
        .iter()
        .flat_map(|c| c.resources.iter())
        .filter(|r| r.class == RegisterClass::ConstantBuffer && matches!(r.resource, K::ConstantBuffer { .. }))
        .map(|r| (r.group, r.binding))
        .collect()
}

/// Foliage root of a constant buffer (stage * 14 + register, the `map_foliage_gpu` bank root numbering).
fn root(stage: usize, register: u32) -> usize {
    stage * 14 + register as usize
}

/// The constant buffers to keep static when a pair declares more than the dynamic root limit: the
/// frame setter roots that the 878c grouped root layout binds once per source-root group (every
/// `SETTER_ROOTS` entry but root 0, identical by construction for the draws of a group, STATIC), highest
/// root first, until the rest fits. Draws of one source-root group then still share groups.
pub fn static_for(vs: &CallerContract, ps: &CallerContract, excess: usize) -> BTreeSet<(u32, u32)> {
    let mut grouped: Vec<(usize, (u32, u32))> = [vs, ps]
        .iter()
        .enumerate()
        .flat_map(|(stage, c)| c.resources.iter().map(move |r| (stage, r)))
        .filter(|(_, r)| r.class == RegisterClass::ConstantBuffer && matches!(r.resource, K::ConstantBuffer { .. }))
        .map(|(stage, r)| (root(stage, r.register), (r.group, r.binding)))
        .filter(|(root, _)| *root != 0 && crate::map_foliage::SETTER_ROOTS.contains(root))
        .collect();
    grouped.sort_by(|a, b| b.0.cmp(&a.0));
    grouped.into_iter().take(excess).map(|(_, gb)| gb).collect()
}

/// The dynamic set a foliage pipeline is created with: all constant buffers of the pair (above the limit
/// minus the grouped frame roots of [`static_for`]), or none when the cut is off or they still exceed
/// the dynamic root limit (then `label` is named once).
pub fn dynamic_for(label: &str, vs: &CallerContract, ps: &CallerContract) -> BTreeSet<(u32, u32)> {
    if !on() {
        return BTreeSet::new();
    }
    let mut set = constant_buffers(vs, ps);
    let max = crate::precise_stage::DYNAMIC_UNIFORMS_MAX;
    if set.len() > max {
        let keep = static_for(vs, ps, set.len() - max);
        if keep.len() == set.len() - max {
            println!(
                "906 DYNOFF {label}: {} constant buffers, above the {max} dynamic roots of a DX12 pipeline layout: {:?} stay static (878c grouped frame roots, one binding per source-root group), the other {max} take dynamic offsets",
                set.len(),
                keep
            );
            set.retain(|b| !keep.contains(b));
        }
    }
    if set.len() > max {
        println!(
            "906 DYNOFF {label}: {} constant buffers {:?}, above the {} dynamic roots of a DX12 pipeline layout: per-draw groups kept",
            set.len(),
            set,
            crate::precise_stage::DYNAMIC_UNIFORMS_MAX
        );
        KEPT.fetch_add(1, Relaxed);
        return BTreeSet::new();
    }
    set
}

/// Creator HOOK in place of `precise_stage::create_pair`: the pair with the dynamic set of
/// [`dynamic_for`]. A layout that refuses the set (a constant buffer that is not a uniform of the
/// receipts' layout) is named and created with per-draw groups. Call [`register`] after `layout.create`.
pub fn create_pair(
    owner: &crate::precise_stage::PreciseOwner,
    vs: &crate::precise_stage::StagePayload,
    fs: &crate::precise_stage::StagePayload,
    contracts: (&CallerContract, &CallerContract),
    label: &str,
) -> crate::precise_stage::Result<crate::precise_stage::PrecisePipelineModules> {
    let dynamic = dynamic_for(label, contracts.0, contracts.1);
    if dynamic.is_empty() {
        return crate::precise_stage::create_pair(owner, vs, fs);
    }
    match crate::precise_stage::create_pair_dynamic(owner, vs, fs, dynamic) {
        Ok(m) => Ok(m),
        Err(e) => {
            println!("906 DYNOFF {label}: the dynamic layout was refused ({e}): per-draw groups kept");
            KEPT.fetch_add(1, Relaxed);
            crate::precise_stage::create_pair(owner, vs, fs)
        }
    }
}

static LAYOUTS: Mutex<Option<HashMap<wgpu::BindGroupLayout, BTreeSet<u32>>>> = Mutex::new(None);

/// Creator HOOK, after `layout.create`: remembers which bindings of each created group layout are dynamic.
pub fn register(dynamic: &BTreeSet<(u32, u32)>, layouts: &[wgpu::BindGroupLayout]) {
    if dynamic.is_empty() {
        return;
    }
    PIPELINES.fetch_add(1, Relaxed);
    if let Ok(mut m) = LAYOUTS.lock() {
        let m = m.get_or_insert_with(HashMap::new);
        for (g, l) in layouts.iter().enumerate() {
            let set: BTreeSet<u32> = dynamic.iter().filter(|(dg, _)| *dg as usize == g).map(|(_, b)| *b).collect();
            if !set.is_empty() {
                m.insert(l.clone(), set);
            }
        }
    }
}

/// Forgets the closed device's group layouts (a
/// reopened world's layouts can hash as the closed ones).
pub fn release() {
    if let Ok(mut m) = LAYOUTS.lock() {
        *m = None;
    }
}

/// The dynamic bindings of a group layout (empty: a static layout).
pub fn bindings(layout: &wgpu::BindGroupLayout) -> BTreeSet<u32> {
    LAYOUTS.lock().ok().and_then(|m| m.as_ref().and_then(|m| m.get(layout).cloned())).unwrap_or_default()
}

/// Dynamic offsets of one group in binding order (wgpu sorts the layout's dynamic entries by binding).
pub fn offsets(mut pairs: Vec<(u32, u64)>) -> std::result::Result<Vec<u32>, String> {
    pairs.sort_by_key(|(b, _)| *b);
    pairs.iter().map(|(b, o)| u32::try_from(*o).map_err(|_| format!("dynoff: binding {b} offset {o} above u32"))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offsets_follow_the_binding_order() {
        assert_eq!(offsets(vec![(7, 1536), (2, 3072), (4, 0)]).unwrap(), vec![3072, 0, 1536]);
        assert!(offsets(vec![(0, 1 << 33)]).is_err());
    }
}
