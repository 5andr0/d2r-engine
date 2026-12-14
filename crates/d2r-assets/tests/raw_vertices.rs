use d2r_assets::model::{RawVertexField, RawVertexStream};
use std::sync::Arc;
fn field(name: &str, kind: u32, array_len: u32, offset: u32, byte_size: u32) -> RawVertexField {
    RawVertexField {
        name: name.into(),
        original_kind: kind,
        array_len,
        offset,
        byte_size,
    }
}
#[test]
fn malformed_declarations_fail_without_indexing() {
    let bytes: Arc<[u8]> = Arc::from([0; 8]);
    for (count, stride, fields) in [
        (0, 8, vec![field("A", 12, 8, 0, 8)]),
        (1, 0, vec![field("A", 12, 8, 0, 8)]),
        (2, 8, vec![field("A", 12, 8, 0, 8)]),
        (1, 8, vec![field("A", 12, 9, 0, 9)]),
        (1, 8, vec![field("A", 10, 4, 0, 8)]),
        (1, 8, vec![field("A", 12, 4, u32::MAX - 1, 4)]),
        (1, 8, vec![field("A", 12, 4, 0, 4), field("A", 12, 4, 4, 4)]),
        (1, 8, vec![field("A", 12, 4, 0, 4), field("B", 12, 4, 2, 4)]),
    ] {
        assert!(RawVertexStream::new(Arc::clone(&bytes), count, stride, fields).is_err());
    }
    assert!(
        RawVertexStream::new(
            Arc::from([]),
            u32::MAX,
            u32::MAX,
            vec![field("A", 12, 1, 0, 1)]
        )
        .is_err()
    );
}
#[test]
fn exact_stored_lanes_are_unscaled_and_immutable() {
    let raw = RawVertexStream::new(
        Arc::from([0x80, 0, 127, 0x81, 1, 2, 3, 4]),
        1,
        8,
        vec![
            field("Tangent", 13, 4, 0, 4),
            field("UnknownSourceField", 999, 0, 4, 4),
        ],
    )
    .unwrap();
    assert_eq!(raw.attribute(0, "Tangent").unwrap(), [-1., 0., 1., -1.]);
    assert_eq!(
        raw.attribute_bytes(0, "Tangent").unwrap(),
        [128, 0, 127, 129]
    );
    assert!(raw.attribute(0, "UnknownSourceField").is_err());
    assert!(raw.attribute(0, "Missing").is_err());
    assert!(raw.row(1).is_err());
    let mut alias = raw.shared_bytes();
    Arc::make_mut(&mut alias)[0] = 0;
    assert_eq!(raw.bytes()[0], 128);
}
