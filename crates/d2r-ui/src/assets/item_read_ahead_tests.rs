use super::*;

/// Assets without files: a picture that draws can only have come from the read-ahead worker.
fn assets() -> Assets {
    Assets::synthetic(Profile::default(), Vec::new(), HashMap::new())
}

fn sprite() -> Vec<u8> {
    let mut b = d2r_assets::sprite::MAGIC.to_le_bytes().to_vec();
    b.extend_from_slice(&31u16.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    for v in [2u32, 2, 0, 1, 0, 0, 16, 4] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&[255; 16]);
    b
}

#[test]
fn item_draws_take_what_was_read_ahead_in_hd_and_legacy() {
    let assets = assets();
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = move || Some(Box::new(move |key: &str| {
        tx.send(key.to_string()).unwrap();
        Ok(if key.ends_with(".sprite") { sprite() } else { b"not a dc6".to_vec() })
    }) as crate::read_ahead::Reader);
    assets.read_ahead.request(vec![sprite_path("items/weapon/sword/axe"), "data/global/items/invcap.dc6".into()], reader);
    assets.read_ahead.wait_idle();
    assert!(assets.sheet("items/weapon/sword/axe").is_some(), "{:?}", assets.missing.borrow());
    // The DC6 reader parses the worker's bytes: the failure is the parse, not a second file read.
    assert!(assets.legacy.item_sprite(assets.files(), "invcap").is_none());
    assert_eq!(rx.try_iter().count(), 2, "each read once");
    // What is cached is not queued again.
    assets.read_ahead_item_icons(["items/weapon/sword/axe"]);
    assets.read_ahead_legacy_items(["invcap"]);
    assets.read_ahead.wait_idle();
    assert_eq!(assets.read_ahead.waiting(), (Vec::new(), 0));
    assert!(rx.try_recv().is_err());
}
