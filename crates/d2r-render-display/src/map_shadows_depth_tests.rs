/// 910 item 2: CB10[53] = (510, 1/510, 550, 0) from the gameplay camera range 550..1060 (hex
/// 0000ff43 8180003b 00800944 00000000); reversed host projection -> that range; the 910 CPU
/// vectors of the original ps_linearize_depth normalisation `(lin - z) * y` (no saturate).
#[test]
fn finite_far_is_the_gameplay_linear_depth_range() {
    use crate::map_terrain as t;
    let r = t::cb10_53(t::GAMEPLAY_LINEAR_DEPTH_RANGE);
    let hex: Vec<u8> = r.iter().flat_map(|v| v.to_le_bytes()).collect();
    assert_eq!(hex, [0x00, 0x00, 0xff, 0x43, 0x81, 0x80, 0x00, 0x3b, 0x00, 0x80, 0x09, 0x44, 0, 0, 0, 0]);
    let mut p = [0f32; 16];
    p[0] = t::GAMEPLAY_P00;
    p[5] = t::GAMEPLAY_P11;
    p[11] = 1.;
    p[14] = t::GAMEPLAY_NEAR;
    assert_eq!(t::depth_convention(&p).unwrap(), t::DepthConvention::Reversed);
    assert_eq!(t::transport_near_far(&p).unwrap(), (550., 1060.));
    #[cfg(feature = "map-atmosphere")]
    assert_eq!(crate::map_atmosphere::near_far(&p).unwrap(), (550., 1060.));
    let norm = |view_depth: f32| {
        let hw = t::GAMEPLAY_NEAR / view_depth;
        let lin = t::GAMEPLAY_NEAR / hw;
        (lin - r[2]) * r[1]
    };
    for (z, want) in [(708.3319f32, 0.3104546f32), (885.108, 0.6570755), (550., 0.), (1060., 1.), (10000., 18.529412)] {
        assert!((norm(z) - want).abs() < 2e-4, "{z}: {} vs {want}", norm(z));
    }
    assert!((t::GAMEPLAY_NEAR / 708.3319f32 - 0.0141177).abs() < 1e-6);
}
