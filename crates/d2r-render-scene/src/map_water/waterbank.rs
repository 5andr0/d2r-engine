//! bundles cut 11 (AUTHORED host staging; original programs and bank bytes unchanged): the water
//! placements use hitch's shared donor frame bank (crowd cut 1, `shared_bank`): the first placement
//! of a donor this frame stages its whole bank, which every later placement of the donor (same source bank
//! outside root 0) shares for roots 3, 10 (VS) and 14, 15, 17, 24 (PS); each later placement stages only its
//! root 0 (`shared_bank::unit_root0`, packed 28 per window by `BankRing::stage_root`).
//!
//! A placement's whole bank is `bank(actor_source_bank(source, world))` with CB10[53] written on VS root 10
//! and PS root 24; that row is the frame's depth range, the same for every placement, and outside root 0
//! and root 3 (where `unit_root0` reads `vr`). The CPU test below compares both with the whole bank for many
//! worlds. Off: `D2R_WATER_SHARED=0` or `D2R_SHARED_BANK=0` (every placement stages its whole bank).
use std::sync::OnceLock;

/// Whether the water placements share the donor frame bank this frame.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("D2R_WATER_SHARED").map_or(true, |v| v.trim() != "0");
        println!("906 water shared bank: water placements of one donor share its frame bank, root 0 per placement {} (D2R_WATER_SHARED=0 off)", if on { "ON" } else { "OFF" });
        on
    }) && crate::shared_bank::on()
}

#[cfg(test)]
mod tests {
    use crate::map_terrain::BANK_BYTES;
    use crate::shared_bank::{ROOT, unit_root0};

    fn world(k: u32) -> [f32; 16] {
        let (s, c) = ((k as f32 * 0.43).sin(), (k as f32 * 0.43).cos());
        let m = if k % 4 == 3 { -1. } else { 1. };
        let a = 0.9 + k as f32 * 0.03;
        [c * a * m, 0., -s * a, 0., 0., a, 0., 0., s * a, 0., c * a, 0., 2310. + k as f32 * 5., 0.5, 205. - k as f32 * 3., 1.]
    }

    /// bundles cut 11: the whole water bank of a placement (setter + CB10[53] on roots 10 and 24, as
    /// `MapWater::stage` writes it) equals the donor's shared frame bank outside root 0 and
    /// `unit_root0` inside it, for many worlds (rotated, scaled, mirrored), with the bank stamp on and off.
    /// CPU only.
    #[test]
    fn water_shared_bank_equals_whole_bank() {
        let donor: Vec<u8> = (0..BANK_BYTES as u32).map(|i| (i.wrapping_mul(31).wrapping_add(11) >> 2) as u8).collect();
        let cam = crate::map_terrain::OriginalCamera::gameplay([2310., 0.5, 205.]).unwrap();
        let sh: [u8; 144] = std::array::from_fn(|i| (i as u8).wrapping_mul(7) & 0x3f);
        let day: [u8; 80] = std::array::from_fn(|i| (i as u8).wrapping_mul(13) & 0x3f);
        let mut exposure = [0u8; 1568];
        exposure[1552..1556].copy_from_slice(&0.25f32.to_le_bytes());
        let bytes53: Vec<u8> = crate::map_terrain::cb10_53(crate::zoom_depth::range()).iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut compared = 0;
        for stamp_off in [false, true] {
            crate::standard_rock_component::bankstamp::set_bank_stamp_off(stamp_off);
            for fi in 0..2u32 {
                let frame = cam.frame([2310. + fi as f32 * 3., 0.5, 205.], fi as f32 / 60.);
                let whole = |w: &[f32; 16]| {
                    let src = crate::map_actor::actor_source_bank(&donor, w).unwrap();
                    let mut b = crate::standard_rock_component::patch_map_bank45(&src, &frame, &sh, &day, &exposure, true).unwrap();
                    for root in [10usize, 24] {
                        b[root * ROOT + 53 * 16..root * ROOT + 54 * 16].copy_from_slice(&bytes53);
                    }
                    (src, b)
                };
                let (_, shared) = whole(&world(0));
                for k in 1..10u32 {
                    let (src, b) = whole(&world(k));
                    assert!(b[ROOT..] == shared[ROOT..], "frame {fi} world {k}: roots 1..27");
                    assert!(unit_root0(&src, &world(k), &shared).unwrap() == b[..ROOT], "frame {fi} world {k}: root 0");
                    compared += 1;
                }
            }
        }
        crate::standard_rock_component::bankstamp::set_bank_stamp_off(false);
        assert_eq!(compared, 36);
    }
}
