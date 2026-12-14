//! CL1.skill-99: Prayer recipients beyond the companions (CPU only).
use super::heal_converted;
use crate::corpse::LivingHandle;
use crate::map_units::{UnitKind, UnitRegistry};
use std::collections::BTreeSet;

const OWNER: [f32; 3] = [41., 0., 41.];

fn registry() -> (UnitRegistry, impl FnMut(&mut UnitRegistry, [f32; 3], bool) -> u64) {
    let mut reg = UnitRegistry::new();
    let mut kind = UnitKind::blank("fallen1", "fallen");
    kind.corpse.switch_ai = true;
    kind.corpse.hostile = true;
    let kind = reg.add_kind(kind);
    let spawn = move |reg: &mut UnitRegistry, pos: [f32; 3], convert: bool| {
        let id = reg.spawn(kind, pos, 0.);
        let u = reg.unit_mut(id).unwrap();
        (u.hp, u.hp_max, u.hp256) = (100, 100, 100 * 256);
        if convert {
            // Equal levels keep the life maximum (SOURCE conversion: only a higher target level is reduced).
            let handle = LivingHandle::from(reg.unit(id).unwrap());
            assert!(reg.convert(handle, 1_000, 1, 1));
        }
        let u = reg.unit_mut(id).unwrap();
        (u.hp, u.hp256) = (40, 40 * 256);
        id
    };
    (reg, spawn)
}

#[test]
fn prayer_heals_converted_monsters_in_range() {
    let eligible: BTreeSet<String> = ["fallen1".to_owned()].into();
    let (mut reg, mut spawn) = registry();
    assert!(!heal_converted(&mut reg, OWNER, 16, 512, &eligible), "no converted monster: no recipient, no payment");
    // cell_of uses two HD units per subtile: x 73 is subtile 36, sixteen from the owner's subtile 20; x 75 is 37.
    let near = spawn(&mut reg, OWNER, true);
    let edge = spawn(&mut reg, [73., 0., 41.], true);
    let outside = spawn(&mut reg, [75., 0., 41.], true);
    let hostile = spawn(&mut reg, OWNER, false);
    assert!(heal_converted(&mut reg, OWNER, 16, 512, &eligible));
    let hp = |reg: &UnitRegistry, id| reg.unit(id).unwrap().hp256;
    assert_eq!([near, edge, outside, hostile].map(|id| hp(&reg, id)), [42 * 256, 42 * 256, 40 * 256, 40 * 256]);
    assert_eq!(reg.unit(near).unwrap().hp, 42);
    // Capped at the maximum; a full recipient changes nothing and does not count toward the aura payment.
    assert!(heal_converted(&mut reg, OWNER, 16, 100 * 256, &eligible));
    assert_eq!(hp(&reg, near), 100 * 256);
    for id in [edge, outside] {
        reg.unit_mut(id).unwrap().hp256 = 100 * 256;
    }
    assert!(!heal_converted(&mut reg, OWNER, 16, 512, &eligible));
    // aurafilter 0x2000 (no town rooms), the npc/noAura exclusion and no healing of a dead body.
    reg.unit_mut(near).unwrap().hp256 = 40 * 256;
    reg.corpse_towns.push([40., 40., 44., 44.]);
    assert!(!heal_converted(&mut reg, OWNER, 16, 512, &eligible));
    reg.corpse_towns.clear();
    assert!(!heal_converted(&mut reg, OWNER, 16, 512, &BTreeSet::new()));
    reg.unit_mut(near).unwrap().hp256 = 0;
    assert!(!heal_converted(&mut reg, OWNER, 16, 512, &eligible));
    assert_eq!(hp(&reg, near), 0);
}
