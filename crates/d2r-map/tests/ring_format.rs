//! terrain_packet A8: ring outputs in the game's R8G8B8A8_UNORM form next to the old RGBA32F form.
use d2r_map::generation::window_packets::{RingFormat, RingOutputs};
use std::sync::Arc;

fn ring_file(f: RingFormat, n: u32) -> Arc<[u8]> {
    let mut b = f.magic().to_vec();
    b.extend_from_slice(&n.to_le_bytes());
    b.extend_from_slice(&n.to_le_bytes());
    b.resize(16 + (n * n) as usize * f.texel_bytes(), 0);
    b.into()
}

fn ring(f: RingFormat) -> Result<RingOutputs, String> {
    RingOutputs::new(ring_file(f, 2304), ring_file(f, 2304), ring_file(f, 1152), ring_file(f, 1152)).map_err(|e| e.to_string())
}

#[test]
fn ring_outputs_take_both_forms_by_magic() {
    let r8 = ring(RingFormat::Rgba8Unorm).unwrap();
    assert_eq!(r8.format, RingFormat::Rgba8Unorm);
    assert_eq!(r8.u4.len(), 16 + 2304 * 2304 * 4);
    assert_eq!(r8.u6.len(), 16 + 1152 * 1152 * 4);
    let r32 = ring(RingFormat::Rgba32Float).unwrap();
    assert_eq!(r32.format, RingFormat::Rgba32Float);
    // One window ring: 212 MB as RGBA32F, 53 MB in the game's form.
    let bytes = |r: &RingOutputs| r.u4.len() + r.u5.len() + r.u6.len() + r.u7.len();
    assert_eq!(bytes(&r32) - 64, 4 * (bytes(&r8) - 64));
    assert_eq!((RingFormat::Rgba8Unorm.dxgi(), RingFormat::Rgba32Float.dxgi()), (28, 2));
    assert_eq!(RingFormat::of(b"D2TCGPU8...."), Some(RingFormat::Rgba8Unorm));
    assert_eq!(RingFormat::of(b"D2TCGPU1...."), Some(RingFormat::Rgba32Float));
    assert_eq!(RingFormat::of(b"D2TCGPU9"), None);
}

#[test]
fn ring_outputs_refuse_mixed_forms_and_wrong_sizes() {
    let (a, b) = (RingFormat::Rgba8Unorm, RingFormat::Rgba32Float);
    assert!(RingOutputs::new(ring_file(a, 2304), ring_file(b, 2304), ring_file(a, 1152), ring_file(a, 1152)).is_err());
    // An RGBA8 header on an RGBA32F-sized body is refused.
    let mut wrong = ring_file(b, 1152).to_vec();
    wrong[..8].copy_from_slice(a.magic());
    assert!(RingOutputs::new(ring_file(a, 2304), ring_file(a, 2304), wrong.into(), ring_file(a, 1152)).is_err());
}
