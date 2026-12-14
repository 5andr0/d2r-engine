use crate::formats::*;

#[cfg(feature = "map-display")] // perf feature-gate repair: (the map_display check)
#[test]
fn formats_hdr_format_is_the_original() {
    assert_eq!(hdr_format_for(true), wgpu::TextureFormat::Rg11b10Ufloat);
    assert_eq!(hdr_format_for(false), wgpu::TextureFormat::Rgba16Float);
    // Every reader binds the HDR (or a copy) as a filterable float texture.
    for f in [HDR_ORIGINAL, HDR_BEFORE] {
        assert!(matches!(f.sample_type(None, None), Some(wgpu::TextureSampleType::Float { filterable: true })), "{f:?}");
    }
    // Rendering to it needs RG11B10UFLOAT_RENDERABLE, which the display chain already requires.
    assert!(crate::map_display::required_features().contains(wgpu::Features::RG11B10UFLOAT_RENDERABLE));
    // 8 -> 4 bytes per pixel.
    assert_eq!(HDR_ORIGINAL.block_copy_size(None), Some(4));
    assert_eq!(HDR_BEFORE.block_copy_size(None), Some(8));
}
