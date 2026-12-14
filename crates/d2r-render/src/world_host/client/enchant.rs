//! A server monster's unique modifiers for the enchant visuals.
//!
//! - The game server sends a monster's umods (monumod.txt rows) in its `0xAC` unique section. The client hands them
//!   here once per spawn ([`set_unit_enchant`]). They go to `enchant::set_enchant` under the unit's renderer
//!   id (`map_external_units`), so `enchant` draws the fire, lightning and cold enchanted missiles of that unit
//!   by its own mode rules (DEATH, GETHIT) and on the server's hits (`damaged`, from `feed_units`).
//! - `unique` is the unit's MONTYPEFLAG_UNIQUE. SOURCE (D2MOO `MonsterUnique.cpp`, legacy code reconstruction): the
//!   server sets it for unique, champion and superunique units, and the `0xAC` unique flag carries it.
//! - Presentation only: the server owns the missiles' hits and damage. That the classic client draws these from the
//!   same umod callbacks on its side is a HYPOTHESIS (the D2Common rules run on both sides); D2R parity unchecked.
//! - Off switch: `D2R_CLIENT_ENCHANT=0`.

use crate::map_particles::castapi::enchant::{damaged, set_enchant, Enchant};

/// Whether server umods reach the enchant visuals (`D2R_CLIENT_ENCHANT=0` turns them off).
pub fn on() -> bool {
    std::env::var("D2R_CLIENT_ENCHANT").map_or(true, |v| v.trim() != "0")
}

/// The renderer id of the server unit (`server_id`, spawn `generation`).
pub fn unit_id(server_id: u32, generation: u32) -> Option<u64> {
    crate::map_external_units::external_id(crate::world_frame::server_key(generation, server_id)?)
}

/// Registers the umods of a spawned server unit. False when off, without umods, or for a key out of range.
pub fn set_unit_enchant(server_id: u32, generation: u32, umods: &[u8], unique: bool) -> bool {
    let umods: Vec<u8> = umods.iter().copied().filter(|m| *m != 0).collect();
    if !on() || umods.is_empty() {
        return false;
    }
    let Some(id) = unit_id(server_id, generation) else { return false };
    set_enchant(id, Enchant { umods, unique });
    true
}

/// A server hit on an external unit (supplier key): the damaged column of its umods (lightning enchanted).
pub fn hit(key: u64) {
    if on() {
        if let Some(id) = crate::map_external_units::external_id(key) {
            damaged(id);
        }
    }
}

/// A server `0x0C` UnitHit life drop on a monster without a GET_HIT mode change (fires LE bolts when below hit recovery).
pub fn unit_hit(server_id: u32, generation: u32) {
    if on() {
        if let Some(id) = unit_id(server_id, generation) {
            damaged(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_unit_maps_to_its_external_renderer_id() {
        let id = unit_id(0x5102, 3).unwrap();
        assert_eq!(crate::map_external_units::external_key(id), crate::world_frame::server_key(3, 0x5102));
        assert!(!set_unit_enchant(0x5102, 3, &[0, 0], true), "no umods: nothing registered");
        assert!(set_unit_enchant(0x5102, 3, &[18, 0], true));
    }
}
