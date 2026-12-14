//! Keep this test in its own integration binary. The first output and ring size
//! persist for the process, while offline builders require an unregistered output.
use d2r_map::generation::terrain_cache::{
    RING_SIZE_ENV, ring_texels, set_output_extent, tile_texels,
};

#[test]
fn first_registered_extent_drives_the_cached_ring() {
    let setting = std::env::var(RING_SIZE_ENV).unwrap_or_default();
    let expected = match setting.trim() {
        "" | "formula" | "1" | "game" => (5904, 328),
        "off" | "0" => (2304, 128),
        other => panic!("run with {RING_SIZE_ENV} unset, formula or off, got {other:?}"),
    };
    set_output_extent(3840, 2160);
    // A second registration before the first consumer must not replace the first.
    set_output_extent(1920, 1080);
    assert_eq!((ring_texels(), tile_texels()), expected);
    set_output_extent(2560, 1440);
    assert_eq!((ring_texels(), tile_texels()), expected);
}
