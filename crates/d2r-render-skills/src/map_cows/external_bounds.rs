//! What the host reads back about the external units (`crate::map_external_units`) that the last
//! stage drew. It covers their screen bounds for its hover pick, and the external kinds it did not load.
use super::{Cows, DrawState};
use crate::map_external_units::{external_key, with_external_units};
use crate::map_viewer::{transform, M4};

impl Cows {
    /// Screen rectangles `(key, [x, y, w, h])` in output pixels (y down) of the external units drawn Ready in the
    /// last stage.
    ///
    /// - Each rectangle is the screen box of the unit's body pick box. That is the same box, around the posed body
    ///   world (`pick_world`, half extent `view_h`), that `monster_title_at` tests first.
    /// - `vp` is the frame's row-vector view x projection, as for the pick functions; `size` is the output size.
    /// - A unit whose box crosses behind the eye is left out.
    /// - The viewer's title pick also refines a hit on the posed triangles and the weapons. These bounds are the box
    ///   only.
    pub fn external_bounds(&self, vp: &M4, size: [f32; 2]) -> Vec<(u64, [f32; 4])> {
        let mut out = Vec::new();
        for kind in &self.kinds {
            for &(id, state) in &kind.states {
                let Some(key) = external_key(id) else { continue };
                if state != DrawState::Ready {
                    continue;
                }
                let Some(cow) = kind.cows.get(&id) else { continue };
                if cow.skinned.is_none() {
                    continue;
                }
                let half = kind.view_h;
                let centre = [cow.pick_world[12], cow.pick_world[13], cow.pick_world[14]];
                if let Some(rect) = screen_box(vp, centre, half, size) {
                    out.push((key, rect));
                }
            }
        }
        out.sort_by_key(|(key, _)| *key);
        out
    }

    /// The classic name anchor `(key, [x, y])` in output pixels (y down) of each external unit drawn
    /// Ready in the last stage whose kind has a monstats2 `pixHeight`: the bottom centre of the hover name box.
    ///
    /// LEGACY CODE RECONSTRUCTION (redivivus 44edd320 `D2Client/UI/ui.cpp` `DRAW_MonsterHealthBar`, interact
    /// branch, and `D2Win/Src/D2WinFont.cpp` `Draw_UnitNameUnderCursor`): the classic client names a hovered
    /// interact NPC at the unit's screen pivot raised by monstats2 `pixHeight`, centred (`TEXT_TooltipSetAttributes`
    /// alignment 1), and draws the box upward from that y + 2. HYPOTHESIS (HD mapping, as [`super::hover_box`]):
    /// classic pixels scale into the HD view with the classic ground metric at the feet (`pixel_ratio`).
    pub fn external_name_anchors(&self, vp: &M4, size: [f32; 2]) -> Vec<(u64, [f32; 2])> {
        let mut out = Vec::new();
        for kind in &self.kinds {
            let Some(lift) = kind.name_lift else { continue };
            for &(id, state) in &kind.states {
                let Some(key) = external_key(id) else { continue };
                if state != DrawState::Ready {
                    continue;
                }
                let Some(cow) = kind.cows.get(&id).filter(|cow| cow.skinned.is_some()) else { continue };
                let pivot = [cow.pick_world[12], cow.pick_world[13], cow.pick_world[14]];
                if let Some(anchor) = name_anchor(pivot, lift, vp, size) {
                    out.push((key, anchor));
                }
            }
        }
        out.sort_by_key(|(key, _)| *key);
        out
    }

    /// monstats ids of current external units whose kind this renderer did not load, so they are not drawn. The host
    /// loads kinds at `load_kinds`.
    pub fn external_unloaded(&self) -> Vec<String> {
        let mut missing: Vec<String> = with_external_units(|u| {
            u.iter().filter(|(_, unit)| !self.kinds.iter().any(|k| k.monstats == unit.monstats)).map(|(_, unit)| unit.monstats.clone()).collect()
        });
        missing.sort();
        missing.dedup();
        missing
    }
}

/// Classic pixels between the tooltip y and the bottom of its box (`Draw_UnitNameUnderCursor`: `nY + 2`).
const NAME_BOX_DROP: f32 = 2.;

/// The bottom centre of the classic name box of a unit at `pivot` with name lift `lift` (classic pixels).
pub(super) fn name_anchor(pivot: [f32; 3], lift: f32, vp: &M4, size: [f32; 2]) -> Option<[f32; 2]> {
    let (ratio, origin, _) = super::hover_box::pixel_ratio(pivot, vp, size)?;
    let anchor = [origin[0], origin[1] - (lift - NAME_BOX_DROP) * ratio];
    anchor.iter().all(|v| v.is_finite()).then_some(anchor)
}

/// Pixel rectangle of the axis-aligned cube `centre ± half` under `vp`; `None` when a corner is behind the eye.
pub(super) fn screen_box(vp: &M4, centre: [f32; 3], half: f32, size: [f32; 2]) -> Option<[f32; 4]> {
    let mut min = [f32::INFINITY; 2];
    let mut max = [f32::NEG_INFINITY; 2];
    for i in 0..8 {
        let p: [f32; 3] = std::array::from_fn(|a| centre[a] + if (i >> a) & 1 == 1 { half } else { -half });
        let [x, y, _, w] = transform([p[0], p[1], p[2], 1.], vp);
        if w <= 0. {
            return None;
        }
        let px = [(x / w + 1.) * 0.5 * size[0], (1. - y / w) * 0.5 * size[1]];
        for a in 0..2 {
            min[a] = min[a].min(px[a]);
            max[a] = max[a].max(px[a]);
        }
    }
    Some([min[0], min[1], max[0] - min[0], max[1] - min[1]])
}

#[cfg(test)]
mod tests {
    use super::{name_anchor, screen_box};

    #[test]
    fn name_anchor_lifts_the_pivot_by_classic_pixels() {
        use crate::map_viewer::{DepthConvention, FlyCamera, ORIGINAL_VFOV_DEG, mul, perspective};
        let size = [1920., 1080.];
        let camera = FlyCamera::original_pose([0.; 3]);
        let vp = mul(&camera.view(), &perspective(ORIGINAL_VFOV_DEG, DepthConvention::ReversedInfinite));
        let (ratio, origin, _) = super::super::hover_box::pixel_ratio([0.; 3], &vp, size).unwrap();
        let a = name_anchor([0.; 3], 80., &vp, size).unwrap();
        assert!((a[0] - origin[0]).abs() < 1e-3, "centred on the pivot");
        assert!((origin[1] - a[1] - 78. * ratio).abs() < 1e-2, "box bottom 78 classic px above the pivot");
        assert!(a[1] < origin[1]);
    }

    #[test]
    fn identity_projection_maps_ndc_to_pixels() {
        let identity: crate::map_viewer::M4 = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];
        let r = screen_box(&identity, [0., 0., 0.], 0.5, [200., 100.]).unwrap();
        assert_eq!(r, [50., 25., 100., 50.]);
        let behind: crate::map_viewer::M4 = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., -1.];
        assert_eq!(screen_box(&behind, [0., 0., 0.], 0.5, [200., 100.]), None);
    }
}
