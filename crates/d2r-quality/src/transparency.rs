//! Transparency Quality: the original reduced-resolution transparent particle passes (STATIC unless marked).
//!
//! The original transparent draw list is drawn once per resolution level, full (0), half (1) and quarter (2),
//! each level into its own targets. A draw object's material carries a resolution class in its flags word,
//! and a draw belongs to exactly one level:
//! - `A = 3 - Transparency Quality` (High 0, VeryHigh -1, Ultra -2);
//! - the highest level is `C = clamp(A + 2, 0, 2)` (High 2, VeryHigh 1, Ultra 0);
//! - a material without a resolution class is drawn at level 0 only;
//! - a material of class `DR` (1 or 2) is drawn at level `clamp(A + DR, 0, C)`.
//!
//! `DR` is the renderer input `General.DrawResolution` of the `.particles` program. The original common
//! reader finds the field by name, requires field type 25, and takes the stored constant, or the first dword
//! of the field's range record when there is no constant; a value above 2 counts as 0 ([`draw_resolutions`]).
//!
//! The same `clamp(DR - Transparency Quality + 3, 0, 2)` term is the mip bias of the liquid billboard material,
//! which corroborates the mapping DR 1 -> half-class flag, DR 2 -> quarter-class flag. The instruction that
//! packs DR into the material flags was not read: HYPOTHESIS. The range-record read is a HYPOTHESIS.
//!
//! After all levels are drawn, the original upsamples level 2 into level 1 and level 1 into level 0
//! ("Upsample 2->1", "Upsample 1->0"), each after an additive tonemap of the source level ("Additive Tonemap
//! %d"), and the transparent resolve adds the level-0 additive target as its t13 (STATIC).
use d2r_particles::pvm::{bind::EffectProgram, capture};

/// The renderer input that carries the resolution class.
pub const FIELD: &str = "General.DrawResolution";

/// The level parameters of one Transparency Quality value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tier {
    /// `3 - Transparency Quality`.
    pub a: i32,
    /// Highest level drawn: `clamp(a + 2, 0, 2)`.
    pub c: i32,
}

impl Tier {
    /// From the stored value (3..5; clamped like the option descriptor).
    pub fn from_stored(stored: u8) -> Self {
        let a = 3 - stored.clamp(3, 5) as i32;
        Tier { a, c: (a + 2).clamp(0, 2) }
    }

    /// Highest level index (0 = full only).
    pub fn top(self) -> u8 {
        self.c as u8
    }

    /// The level a draw of resolution class `dr` belongs to.
    pub fn level(self, dr: u32) -> u8 {
        if dr == 0 || dr > 2 { 0 } else { (self.a + dr as i32).clamp(0, self.c) as u8 }
    }
}

/// Target extent of a level: each level halves the previous one, rounded down, at least 1 px.
///
/// HYPOTHESIS: the upsample shader clamps the destination position to `floor(size / 2) * 2 - 1`, which fits a
/// source of `floor(size / 2)` texels; the allocation size itself was not read.
pub fn level_extent(full: [u32; 2], level: u8) -> [u32; 2] {
    let mut e = full;
    for _ in 0..level {
        e = [(e[0] / 2).max(1), (e[1] / 2).max(1)];
    }
    e
}

/// Resolution class of every renderer: `[layer][renderer]`, 0 when the program declares none.
pub fn draw_resolutions(program: &EffectProgram) -> Result<Vec<Vec<u32>>, String> {
    let plans = capture::plan(program).map_err(|e| format!("capture plan: {e}"))?;
    let model = program.model();
    let mut out = Vec::with_capacity(program.layers.len());
    for (li, lp) in program.layers.iter().enumerate() {
        let cache = model.objects.iter().find(|o| o.uid_is(&lp.source_uid));
        let plan = plans.get(li).ok_or("capture plan per layer")?;
        let mut row = Vec::with_capacity(lp.renderers.len());
        for ri in 0..lp.renderers.len() {
            let input = plan.inputs.iter().find(|i| i.renderer == ri && i.name == FIELD);
            let value = match (input, cache) {
                (Some(i), Some(c)) => stored_value(&model, c, i.storage as usize),
                _ => 0,
            };
            row.push(if value <= 2 { value } else { 0 });
        }
        out.push(row);
    }
    Ok(out)
}

/// The original common reader: the field's stored constant, else the first dword of its range record.
fn stored_value(model: &d2r_particles::pvm::asset::Model, cache: &d2r_particles::pvm::asset::Object, storage: usize) -> u32 {
    let Some(f) = cache.links("Fields").get(storage).copied().and_then(|u| model.object(u)) else { return 0 };
    if f.uint("FieldType") != Some(25) || f.uint("FieldStorageSize") != Some(4) {
        return 0;
    }
    let dword = |data: &[u8], off: usize| data.get(off..off + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()));
    match f.int("FieldConstantSlot").and_then(|v| usize::try_from(v).ok()) {
        Some(slot) => dword(cache.bytes("ConstantData"), 4 + slot * 32),
        None => match f.int("FieldRangeSlot").and_then(|v| usize::try_from(v).ok()) {
            Some(rs) => dword(cache.bytes("RangeData"), 4 + rs * 64),
            None => 0,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers() {
        let (h, v, u) = (Tier::from_stored(3), Tier::from_stored(4), Tier::from_stored(5));
        assert_eq!((h.a, h.c, v.a, v.c, u.a, u.c), (0, 2, -1, 1, -2, 0));
        assert_eq!([h.level(0), h.level(1), h.level(2)], [0, 1, 2]);
        assert_eq!([v.level(0), v.level(1), v.level(2)], [0, 0, 1]);
        assert_eq!([u.level(0), u.level(1), u.level(2)], [0, 0, 0]);
        assert_eq!(h.level(7), 0, "values above 2 count as 0");
        assert_eq!(Tier::from_stored(9), u);
    }

    #[test]
    fn extents() {
        assert_eq!(level_extent([1920, 1080], 0), [1920, 1080]);
        assert_eq!(level_extent([1920, 1080], 1), [960, 540]);
        assert_eq!(level_extent([1920, 1080], 2), [480, 270]);
        assert_eq!(level_extent([3, 1], 2), [1, 1]);
    }
}
