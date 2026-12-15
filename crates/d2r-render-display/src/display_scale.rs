//! Resolution scaling, resize safety, and display-state preservation helpers.
//!
//! Guards the display post-processing chain against minimized `0x0` surfaces,
//! out-of-range resolution scaling percentages (`50%..=200%`), and non-finite
//! bloom/grading parameters across live resizes and display-mode transitions.

use crate::display::{self, bloom_sizes};
use crate::display_calibration::Calibration;

/// Minimum supported resolution scale percentage (retail slider lower bound).
pub const RESOLUTION_SCALE_MIN: u32 = 50;
/// Maximum supported resolution scale percentage (retail slider upper bound).
pub const RESOLUTION_SCALE_MAX: u32 = 200;
/// Default native 1:1 resolution scale percentage.
pub const RESOLUTION_SCALE_DEFAULT: u32 = 100;

/// Minimum render extent per axis required by the 6-level bloom halving pyramid (`>> 6 >= 1`).
pub const BLOOM_MIN_EXTENT: u32 = 64;
/// Maximum display extent supported by the bloom schedule.
pub const BLOOM_MAX_EXTENT: u32 = 8192;

/// Default Act I neutral bloom fields used when a visual profile produces non-finite inputs.
pub const DEFAULT_BLOOM_FIELDS: [f32; 4] = [1.0, 1.0, 0.0, 1.0];
/// Default installed grading LUT path.
pub const DEFAULT_GRADING_LUT_PATH: &str = "data/hd/env/lut/default.dds";

/// Clamps a resolution scale percentage into the supported `50..=200` range.
pub fn clamp_resolution_scale(percent: u32) -> u32 {
    percent.clamp(RESOLUTION_SCALE_MIN, RESOLUTION_SCALE_MAX)
}

/// Validates and clamps a swapchain/UI surface resize extent.
///
/// Returns `None` when either dimension is zero (for example while minimized)
/// or when `max_dim == 0`, so callers skip reconfiguration instead of passing
/// an invalid `0x0` extent to `wgpu::Surface::configure`.
pub fn safe_surface_extent(width: u32, height: u32, max_dim: u32) -> Option<[u32; 2]> {
    if width == 0 || height == 0 || max_dim == 0 {
        return None;
    }
    Some([width.min(max_dim), height.min(max_dim)])
}

/// Returns true when `extent` is safe for the 13-draw bloom pyramid and every
/// pyramid level has non-zero width and height.
pub fn bloom_chain_extent_ok(extent: (u32, u32)) -> bool {
    if extent.0 < BLOOM_MIN_EXTENT
        || extent.1 < BLOOM_MIN_EXTENT
        || extent.0 > BLOOM_MAX_EXTENT
        || extent.1 > BLOOM_MAX_EXTENT
    {
        return false;
    }
    bloom_sizes(extent).into_iter().all(|(w, h)| w > 0 && h > 0)
}

/// Computes the clamped internal render extent for an output size and resolution scale (`50%..=200%`).
///
/// - Returns `None` when `output` has a zero dimension (minimized guard) or `max_dim < BLOOM_MIN_EXTENT`.
/// - Clamps `scale_percent` to `50..=200`.
/// - Preserves aspect ratio if the scaled size exceeds `min(max_dim, BLOOM_MAX_EXTENT)`.
/// - Guarantees each axis stays at least `BLOOM_MIN_EXTENT` so every bloom mip stays non-zero.
pub fn scaled_render_extent(output: [u32; 2], scale_percent: u32, max_dim: u32) -> Option<[u32; 2]> {
    if output[0] == 0 || output[1] == 0 || max_dim < BLOOM_MIN_EXTENT {
        return None;
    }
    let scale = u64::from(clamp_resolution_scale(scale_percent));
    let ceiling = max_dim.min(BLOOM_MAX_EXTENT);
    let mut w = ((u64::from(output[0]) * scale + 50) / 100).max(1);
    let mut h = ((u64::from(output[1]) * scale + 50) / 100).max(1);
    let max_axis = w.max(h);
    if max_axis > u64::from(ceiling) {
        let ratio = f64::from(ceiling) / max_axis as f64;
        w = ((w as f64 * ratio).floor() as u64).clamp(1, u64::from(ceiling));
        h = ((h as f64 * ratio).floor() as u64).clamp(1, u64::from(ceiling));
    }
    let w = (w as u32).clamp(BLOOM_MIN_EXTENT, ceiling);
    let h = (h as u32).clamp(BLOOM_MIN_EXTENT, ceiling);
    Some([w, h])
}

/// Sanitizes visual-profile bloom fields, falling back to neutral defaults if any lane is non-finite.
pub fn sanitize_bloom_fields(fields: [f32; 4]) -> [f32; 4] {
    if fields.iter().all(|v| v.is_finite()) {
        fields
    } else {
        DEFAULT_BLOOM_FIELDS
    }
}

/// Normalizes a grading LUT path so resize/rebind comparisons match case-insensitively with forward slashes.
pub fn normalize_grading_lut_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        DEFAULT_GRADING_LUT_PATH.to_owned()
    } else {
        trimmed.replace('\\', "/").to_ascii_lowercase()
    }
}

/// Snapshot of display post-processing state preserved across live resizes,
/// resolution-scale changes, and display-mode transitions.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayStateSnapshot {
    pub grading_path: String,
    pub bloom_fields: [f32; 4],
    pub sharpening: u32,
    pub calibration: Calibration,
    pub resolution_scale: u32,
}

impl Default for DisplayStateSnapshot {
    fn default() -> Self {
        Self {
            grading_path: DEFAULT_GRADING_LUT_PATH.to_owned(),
            bloom_fields: DEFAULT_BLOOM_FIELDS,
            sharpening: 6,
            calibration: Calibration::default(),
            resolution_scale: RESOLUTION_SCALE_DEFAULT,
        }
    }
}

impl DisplayStateSnapshot {
    /// Builds a sanitized snapshot whose fields are clamped and finite.
    pub fn sanitized(
        grading_path: &str,
        bloom_fields: [f32; 4],
        sharpening: u32,
        calibration: Calibration,
        resolution_scale: u32,
    ) -> Self {
        Self {
            grading_path: normalize_grading_lut_path(grading_path),
            bloom_fields: sanitize_bloom_fields(bloom_fields),
            sharpening: sharpening.min(100),
            calibration: calibration.clamped(),
            resolution_scale: clamp_resolution_scale(resolution_scale),
        }
    }

    /// Rebuilds the 13-draw bloom schedule for a new resized extent using this snapshot's
    /// preserved bloom fields, returning `Err` if the extent is invalid (e.g. `0x0`).
    pub fn bloom_plan_for_extent(&self, extent: (u32, u32)) -> crate::Result<display::SourceDisplayPlan> {
        let mut base = [0u8; 32];
        for (i, v) in sanitize_bloom_fields(self.bloom_fields).iter().enumerate() {
            base[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        let w = extent.0.max(1) as f32;
        let h = extent.1.max(1) as f32;
        base[16..20].copy_from_slice(&(1.0f32 / w).to_le_bytes());
        base[20..24].copy_from_slice(&(1.0f32 / h).to_le_bytes());
        base[24..28].copy_from_slice(&0x3acccccdu32.to_le_bytes());
        base[28..32].copy_from_slice(&0u32.to_le_bytes());
        display::SourceDisplayPlan::original_at(&base, extent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_extent_resize_is_rejected_safely() {
        assert_eq!(safe_surface_extent(0, 0, 8192), None);
        assert_eq!(safe_surface_extent(0, 1080, 8192), None);
        assert_eq!(safe_surface_extent(1920, 0, 8192), None);
        assert_eq!(safe_surface_extent(1920, 1080, 0), None);
        assert_eq!(safe_surface_extent(1920, 1080, 8192), Some([1920, 1080]));
        assert_eq!(safe_surface_extent(12000, 9000, 8192), Some([8192, 8192]));

        assert_eq!(scaled_render_extent([0, 0], 100, 8192), None);
        assert_eq!(scaled_render_extent([0, 1080], 100, 8192), None);
        assert_eq!(scaled_render_extent([1920, 0], 100, 8192), None);
        assert_eq!(scaled_render_extent([1920, 1080], 100, 32), None);
        assert!(!bloom_chain_extent_ok((0, 0)));
        assert!(!bloom_chain_extent_ok((63, 1080)));
        assert!(!bloom_chain_extent_ok((1920, 8193)));
        assert!(bloom_chain_extent_ok((64, 64)));
        assert!(bloom_chain_extent_ok((1920, 1080)));
        assert!(bloom_chain_extent_ok((3840, 2160)));
    }

    #[test]
    fn resolution_scale_clamps_dimensions_within_bounds() {
        assert_eq!(clamp_resolution_scale(0), 50);
        assert_eq!(clamp_resolution_scale(49), 50);
        assert_eq!(clamp_resolution_scale(50), 50);
        assert_eq!(clamp_resolution_scale(100), 100);
        assert_eq!(clamp_resolution_scale(200), 200);
        assert_eq!(clamp_resolution_scale(500), 200);

        // 100% is exact identity for valid extents.
        assert_eq!(scaled_render_extent([1920, 1080], 100, 8192), Some([1920, 1080]));
        assert_eq!(scaled_render_extent([2560, 1440], 100, 8192), Some([2560, 1440]));
        // 50% and 200% scale cleanly.
        assert_eq!(scaled_render_extent([1920, 1080], 50, 8192), Some([960, 540]));
        assert_eq!(scaled_render_extent([1920, 1080], 200, 8192), Some([3840, 2160]));
        // Out-of-range percentages clamp to 50%..=200%.
        assert_eq!(scaled_render_extent([1920, 1080], 10, 8192), Some([960, 540]));
        assert_eq!(scaled_render_extent([1920, 1080], 999, 8192), Some([3840, 2160]));
        // Tiny window scaled down still respects the 64px bloom floor.
        let floor = scaled_render_extent([80, 64], 50, 8192).unwrap();
        assert_eq!(floor, [64, 64]);
        assert!(bloom_chain_extent_ok((floor[0], floor[1])));
        // Large 4K at 200% respects device ceiling while preserving aspect ratio.
        let capped = scaled_render_extent([3840, 2160], 200, 4096).unwrap();
        assert_eq!(capped, [4096, 2304]);
        assert!(bloom_chain_extent_ok((capped[0], capped[1])));
    }

    #[test]
    fn display_snapshot_preserves_bloom_and_grading_across_resize_and_scale() {
        let custom_bloom = [0.85, 1.35, 0.15, 1.5];
        let snap = DisplayStateSnapshot::sanitized(
            "DATA\\HD\\ENV\\LUT\\ACT2_DESERT.DDS",
            custom_bloom,
            150,
            Calibration { gamma_hd: 2800, mode: 2, strength: 75 },
            150,
        );
        assert_eq!(snap.grading_path, "data/hd/env/lut/act2_desert.dds");
        assert_eq!(snap.bloom_fields, custom_bloom);
        assert_eq!(snap.sharpening, 100);
        assert_eq!(snap.calibration, Calibration { gamma_hd: 2800, mode: 2, strength: 75 });
        assert_eq!(snap.resolution_scale, 150);

        // Resizing from 1080p to 4K and scaled extents keeps bloom fields intact and updates reciprocals.
        for ext in [(1920, 1080), (2560, 1440), (3840, 2160)] {
            let scaled = scaled_render_extent([ext.0, ext.1], snap.resolution_scale, 8192).unwrap();
            let plan = snap.bloom_plan_for_extent((scaled[0], scaled[1])).expect("valid bloom plan");
            plan.validate().unwrap();
            assert_eq!(plan.extent, (scaled[0], scaled[1]));
            let expected_fields: Vec<u8> = custom_bloom.iter().flat_map(|f| f.to_le_bytes()).collect();
            assert!(plan.bloom.iter().all(|d| d.source_cb32[..16] == expected_fields[..]));
        }
        // Minimized 0x0 extent fails closed instead of dividing by zero.
        assert!(snap.bloom_plan_for_extent((0, 0)).is_err());

        // Non-finite bloom fields and empty LUT path sanitize to safe defaults.
        let bad = DisplayStateSnapshot::sanitized(
            "   ",
            [f32::NAN, 1.0, 0.0, 1.0],
            6,
            Calibration::default(),
            100,
        );
        assert_eq!(bad.grading_path, DEFAULT_GRADING_LUT_PATH);
        assert_eq!(bad.bloom_fields, DEFAULT_BLOOM_FIELDS);
    }
}
