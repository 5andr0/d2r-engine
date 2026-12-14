//! The ground asset of a gold pile by its amount (wiki "Items/Gold piles").
//!
//! - Item code `gld` maps to `gold/gold` in `data/hd/items/items.json`, and no entity is installed under that name. The
//!   item branch of the ground presentation picks one of four concrete assets by the amount (the
//!   selector compares the amount with the immediates 100, 500 and 5000 and returns index 0 .. 3; the
//!   reference passes the ten boundaries 0, 1, 99, 100, 499, 500, 4999, 5000, 5001, 99999, kept in
//!   artifacts/gold-ground150 `size-boundary-emulation.json`).
//! - The four entities are `data/hd/items/misc/gold/gold_<size>.json`, each with its own model, rig and
//!   `gold_<size>_flip001` clip, bound in Ground mode 3 (the clip `ground_actors` plays for a fresh drop).
//! - The host passes the decoded amount (d2r-client `GroundAmount::Gold`). A gold item whose amount is unknown keeps the
//!   items.json asset and stays absent with its reason.

/// The four ground assets by the selector's index.
pub const GOLD_ASSETS: [&str; 4] = ["gold/gold_small", "gold/gold_medium", "gold/gold_large", "gold/gold_xlarge"];

/// The selector's index of a gold `amount` (module note).
pub fn gold_size(amount: u32) -> usize {
    match amount {
        0..=99 => 0,
        100..=499 => 1,
        500..=4999 => 2,
        _ => 3,
    }
}

/// The ground asset of a gold pile of `amount`.
pub fn gold_asset(amount: u32) -> &'static str {
    GOLD_ASSETS[gold_size(amount)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ten boundaries of the retained reference (artifacts/gold-ground150 `size-boundary-emulation.json`).
    #[test]
    fn wire_gold_size_follows_the_reference_boundaries() {
        let cases = [(0, 0), (1, 0), (99, 0), (100, 1), (499, 1), (500, 2), (4999, 2), (5000, 3), (5001, 3), (99999, 3)];
        for (amount, index) in cases {
            assert_eq!(gold_size(amount), index, "{amount}");
        }
        assert_eq!(gold_asset(42), "gold/gold_small");
        assert_eq!(gold_asset(u32::MAX), "gold/gold_xlarge");
    }
}
