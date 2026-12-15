//! Object hover highlight and per-entry render-layer masks of the running stage call.
use serde_json::Value;
use std::cell::RefCell;
use std::sync::OnceLock;

const SETTINGS: &str = "data/hd/global/excel/translation_settings.json";

/// Fast `Doors::apply` (`D2R_DOOR_ANIM_FAST=0`: legacy path).
/// 1. Cull camp objects by `cull_xz` before `apply` (skip off-screen poses and mutex locks).
/// 2. Cache permanently-failed `write_variant` base models (`mesh not drawn`) so mismatched
///    models never re-skin every frame only to discard the result.
/// 3. Deduplicate per-frame `anim.pose(mode, since)` across instances sharing `(anim_ptr, mode, t)`.
/// 4. Use pre-decoded `rows_fast` and cached `D2R_DOOR_HIGHLIGHT` lookup.
pub fn door_anim_fast_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_DOOR_ANIM_FAST").map_or(true, |v| v.trim() != "0"))
}

/// A pose skips the rows of meshes the loaded
/// model withheld (hair material on the object host) instead of failing, so the drawn meshes take the pose and the
/// object keeps its drawn box. `D2R_DOOR_SKIP_WITHHELD=0`: the whole pose fails as before.
pub fn skip_withheld_meshes_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_DOOR_SKIP_WITHHELD").map_or(true, |v| v.trim() != "0"))
}

pub fn highlight_on() -> bool {
    if door_anim_fast_on() {
        static ON: OnceLock<bool> = OnceLock::new();
        return *ON.get_or_init(|| std::env::var("D2R_DOOR_HIGHLIGHT").map_or(true, |v| v.trim() != "0"));
    }
    std::env::var("D2R_DOOR_HIGHLIGHT").map_or(true, |v| v.trim() != "0")
}

/// Additive depth-EQUAL hover highlight pass (`highlight_pipeline`,
/// `blend_constant = |highlightBrightnessAdjustment| = 0.30` from `translation_settings.json`) for ALL hovered
/// world objects (`CampModels` + `ServerObjects`). Off: `D2R_OBJ_HIGHLIGHT=0` (falls back to
/// `highlight_bank` CB2[19].x bank write).
pub fn obj_highlight_on() -> bool {
    highlight_on() && std::env::var("D2R_OBJ_HIGHLIGHT").map_or(true, |v| v.trim() != "0")
}

/// The general `highlightBrightnessAdjustment` (any depth of the settings file).
pub fn highlight_scalar_in(settings: &Value) -> Option<f32> {
    match settings {
        Value::Object(m) => m.get("highlightBrightnessAdjustment").and_then(Value::as_f64).map(|v| v as f32).or_else(|| m.values().find_map(highlight_scalar_in)),
        Value::Array(a) => a.iter().find_map(highlight_scalar_in),
        _ => None,
    }
}

pub static SCALAR: OnceLock<Result<f32, String>> = OnceLock::new();

/// Reads the highlight scalar once (hosts call it at load when [`highlight_on`]).
pub fn load_highlight(read: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>) -> Result<f32, String> {
    SCALAR
        .get_or_init(|| {
            let b = read(SETTINGS)?;
            let b = b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b);
            let v: Value = serde_json::from_slice(b).map_err(|e| format!("{SETTINGS}: {e}"))?;
            highlight_scalar_in(&v).ok_or_else(|| format!("{SETTINGS}: no highlightBrightnessAdjustment"))
        })
        .clone()
}

/// The material composer's highlight fields of one whole frame bank (the bank layout of `corpse::highlight_bank`:
/// PS CB2[19].x = scalar, [19].w = 1 (adjust), [20].x |= 8 (light mask), [20].y = 0 (shadow off)).
pub fn highlight_bank(bank: &mut [u8], scalar: f32) {
    let cb = &mut bank[16 * 1536..17 * 1536];
    cb[304..308].copy_from_slice(&scalar.to_le_bytes());
    cb[316..320].copy_from_slice(&1_u32.to_le_bytes());
    let mask = u32::from_le_bytes(cb[320..324].try_into().unwrap()) | 8;
    cb[320..324].copy_from_slice(&mask.to_le_bytes());
    cb[324..328].copy_from_slice(&0_f32.to_le_bytes());
}

/// One sampled `AnimateMaterialProperty` override for a single staged object entry.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialOverride {
    pub sub_mesh: String,
    pub group_index: u32,
    pub property: u32,
    pub value: f32,
}

thread_local! {
    static HIGHLIGHT: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
    static LAYER_MASKS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    static MATERIAL_OVERRIDES: RefCell<Vec<Vec<MaterialOverride>>> = const { RefCell::new(Vec::new()) };
}

/// Runs a host's stage call with per-entry `AnimateMaterialProperty` overrides sampled from each
/// instance's mode clock.
pub fn with_material_overrides<R>(overrides: Vec<Vec<MaterialOverride>>, f: impl FnOnce() -> R) -> R {
    struct Restore(Vec<Vec<MaterialOverride>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            MATERIAL_OVERRIDES.with(|slot| { slot.replace(std::mem::take(&mut self.0)); });
        }
    }
    let _restore = Restore(MATERIAL_OVERRIDES.with(|slot| slot.replace(overrides)));
    f()
}

/// Runs `f` with the sampled material overrides for world entry `j` of the running stage call.
pub fn with_entry_material_overrides<R>(j: usize, f: impl FnOnce(&[MaterialOverride]) -> R) -> R {
    MATERIAL_OVERRIDES.with(|slot| {
        let borrow = slot.borrow();
        let slice = borrow.get(j).map_or(&[][..], Vec::as_slice);
        f(slice)
    })
}

/// Runs a host's stage call with per-entry mesh render-layer visibility masks
/// (from per-mode `SetSingleMeshLayerVisibility` timelines and `hideAllMeshWhenInOpenedMode`).
/// Mask `0` hides all meshes of that entry (not staged); `u32::MAX` draws every loaded mesh.
pub fn with_layer_masks<R>(masks: Vec<u32>, f: impl FnOnce() -> R) -> R {
    struct Restore(Vec<u32>);
    impl Drop for Restore {
        fn drop(&mut self) {
            LAYER_MASKS.with(|slot| { slot.replace(std::mem::take(&mut self.0)); });
        }
    }
    let _restore = Restore(LAYER_MASKS.with(|slot| slot.replace(masks)));
    f()
}

/// The render-layer mask of world entry `j` of the running stage call, if set.
pub fn layer_mask(j: usize) -> Option<u32> {
    LAYER_MASKS.with(|m| m.borrow().get(j).copied())
}

/// Runs a host's stage call with the highlighted entries of its world list (map_actor HOOK reads
/// [`highlighted`] per entry).
pub fn with_highlight<R>(flags: Vec<bool>, f: impl FnOnce() -> R) -> R {
    struct Restore(Vec<bool>);
    impl Drop for Restore {
        fn drop(&mut self) {
            HIGHLIGHT.with(|slot| { slot.replace(std::mem::take(&mut self.0)); });
        }
    }
    let _restore = Restore(HIGHLIGHT.with(|slot| slot.replace(flags)));
    f()
}

/// The highlight scalar of world entry `j` of the running stage call, if highlighted.
/// Retail videos confirm hovered objects brighten (`+abs(highlightBrightnessAdjustment)`).
pub fn highlighted(j: usize) -> Option<f32> {
    if !HIGHLIGHT.with(|h| h.borrow().get(j).copied().unwrap_or(false)) {
        return None;
    }
    SCALAR.get().and_then(|r| r.as_ref().ok().copied()).map(f32::abs)
}

/// The loaded `highlightBrightnessAdjustment` scalar from `settings.json` (if loaded).
pub fn highlight_scalar_loaded() -> Option<f32> {
    SCALAR.get().and_then(|r| r.as_ref().ok().copied()).map(f32::abs)
}
