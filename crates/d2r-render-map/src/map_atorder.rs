//! The switch and depth tests of the original prepass order, shared by the
//! AlphaThreshold passes ([`crate::map_alpha_threshold`], which documents the SOURCE) and the
//! terrain pipelines (hooks in map_terrain and map_shadows). Only needs the 878 depth convention.
//! `D2R_AT_ORDER=0` = former host state (GreaterEqual everywhere, AT prepass after the terrain).
use crate::map_terrain::{DepthConvention, HOST_DEPTH};

/// Original prepass state and order ON unless `D2R_AT_ORDER=0` (read once).
/// depth24: it belongs to the original D24 scene depth (on D24 the coplanar card and terrain
/// quantize to one value and the strict GREATER keeps the first-drawn card), so
/// without `D2R_DEPTH24=1` (default: Depth32Float) the former order stays.
pub fn original_order() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::map_terrain::depth24() && std::env::var("D2R_AT_ORDER").map_or(true, |v| v.trim() != "0");
        println!(
            "atorder: {} (D2R_AT_ORDER=0 = former host state: AT prepass GreaterEqual inside the Standard pass, terrain GreaterEqual first; Standard key-4 prepass not ported; bit-exact coplanar depth UNRESOLVED)",
            if on { "AT prepass GREATER before the terrain, terrain GREATER (original state and order)" } else { "OFF" }
        );
        on
    })
}
/// The original GREATER (strict) in the host depth convention.
pub fn original_greater() -> wgpu::CompareFunction {
    match HOST_DEPTH {
        DepthConvention::Reversed => wgpu::CompareFunction::Greater,
        DepthConvention::Forward => wgpu::CompareFunction::Less,
    }
}
/// AT prepass (key 4) depth test: original GREATER, or the former host test.
pub fn prepass_compare(original: bool) -> wgpu::CompareFunction {
    if original { original_greater() } else { HOST_DEPTH.compare() }
}
/// Terrain pipelines (hooks): the original terrain key-4 GREATER under [`original_order`].
pub fn terrain_compare() -> wgpu::CompareFunction {
    prepass_compare(original_order())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_greater_in_the_host_convention() {
        assert_eq!(original_greater(), wgpu::CompareFunction::Greater);
        assert_eq!(prepass_compare(true), wgpu::CompareFunction::Greater);
        assert_eq!(prepass_compare(false), wgpu::CompareFunction::GreaterEqual);
    }

    /// The colour pass of the original main-opaque order tests EQUAL without a
    /// write; the one-pass terrain keeps the prepass state (write, atorder compare).
    #[test]
    fn terrain_last_depth_states() {
        use crate::map_terrain::{terrain_colour_depth_state_for, terrain_prepass_depth_state};
        let last = terrain_colour_depth_state_for(true);
        assert_eq!(last.depth_compare, Some(wgpu::CompareFunction::Equal));
        assert_eq!(last.depth_write_enabled, Some(false));
        let pre = terrain_prepass_depth_state();
        assert_eq!(pre.depth_write_enabled, Some(true));
        assert_eq!(pre.depth_compare, Some(terrain_compare()));
        assert_eq!(terrain_colour_depth_state_for(false), pre);
        assert_eq!(last.format, pre.format);
    }
}
