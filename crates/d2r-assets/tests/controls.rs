use d2r_assets::{
    gr2::Reader,
    pool::{decode_blte, hex, md5},
    source::resource_path,
    texture::read_texture,
};
#[test]
fn unsupported_and_truncated_inputs_fail() {
    for data in [
        &[][..],
        b"BLTE\0\0\0\0E",
        b"BLTE\0\0\0\0X",
        b"BLTE\0\0\0\x24\x0f\0\0\x01",
    ] {
        assert!(decode_blte(data).is_err());
    }
    assert!(Reader::new(&[0; 104]).is_err());
    assert!(read_texture(&[0; 44]).is_err());
    assert_eq!(decode_blte(b"BLTE\0\0\0\0Noriginal").unwrap(), b"original");
    assert_eq!(hex(&md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
}
#[test]
fn original_path_escape_rejected() {
    for p in [
        "../data/test",
        "data/../secret",
        "data/./test",
        "C:/data/test",
        "data/a:b",
        "data//test",
        "data/test\0bad",
        "/data/test",
    ] {
        assert!(resource_path(p).is_err(), "{p}");
    }
    assert_eq!(
        resource_path("data:data\\hd\\test.model")
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/"),
        "data/hd/test.model"
    );
}
#[test]
fn mip_offset_and_length_fail_closed() {
    let mut bytes = vec![0u8; 48];
    bytes[..4].copy_from_slice(&0x2845443cu32.to_le_bytes());
    bytes[4..8].copy_from_slice(&31u32.to_le_bytes());
    bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
    bytes[12..16].copy_from_slice(&1u32.to_le_bytes());
    bytes[28..32].copy_from_slice(&1u32.to_le_bytes());
    bytes[36..40].copy_from_slice(&4u32.to_le_bytes());
    bytes[40..44].copy_from_slice(&4u32.to_le_bytes());
    bytes[44..48].copy_from_slice(&[1, 2, 3, 4]);
    assert_eq!(
        read_texture(&bytes).unwrap().rgba8(0).unwrap(),
        [1, 2, 3, 4]
    );
    bytes[40..44].copy_from_slice(&(-8i32).to_le_bytes());
    assert!(read_texture(&bytes).is_err());
    bytes[40..44].copy_from_slice(&4u32.to_le_bytes());
    bytes[36..40].copy_from_slice(&8u32.to_le_bytes());
    assert!(read_texture(&bytes).is_err());
}
