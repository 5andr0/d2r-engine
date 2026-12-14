//! Both clouds pack the same frame count on the installed data. That alone
//! cannot detect using one row's formula or program for the other.
use super::{MISSILES_TXT, Read, catalogue, int, plan_key, tsv_rows};
use crate::map_particles::{cast::missile_pack_spec, castapi::miasma::ChainPrograms};
use std::collections::BTreeMap;

fn check(read: Read<'_>, changed: Option<i32>) {
    let chains = ChainPrograms::load(read);
    if changed == Some(696) {
        assert!(matches!(&chains, Err(e) if e.contains("Range")));
    } else {
        let plans = chains.as_ref().unwrap();
        assert_eq!(plans.cloud.plan.missile, "miasmachainscloud");
        assert_eq!(plans.cloud.plan.entity, "miasma_chains_cloud");
        assert_eq!(missile_pack_spec(&plans.cloud.plan).sim.missile_frames, Some((150., 25.)));
    }
    for native in [false, true] {
        let plans = catalogue(read, native).collect::<BTreeMap<_, _>>();
        // 693 shares the Bolt cloud's HD entity. No marker, maker or Chains
        // plan may take the place of the independently disclosed 705.
        for id in [693, 696, 697, 711, 712, 713, 736] {
            assert!(!plans.contains_key(&plan_key(id)), "{id}");
        }
        for id in [69, 104, 105, 686, 687, 688, 699, 700, 701, 702, 703, 704] {
            assert!(plans[&plan_key(id)].is_ok(), "{id} after {changed:?}");
        }
        for id in [709, 716] {
            assert_eq!(plans.get(&plan_key(id)).map(Result::is_ok), native.then_some(true));
        }
        let bolt = &plans[&plan_key(705)];
        if changed == Some(705) {
            assert!(matches!(bolt, Err(e) if e.contains("Range")));
            continue;
        }
        let bolt = bolt.as_ref().unwrap();
        assert_eq!(bolt.missile, "miasmaboltcloud");
        assert_eq!(bolt.entity, "miasma_sparks");
        let spec = missile_pack_spec(bolt);
        assert_eq!(spec.sim.missile_frames, Some((150., 25.)));
        assert_eq!(spec.source, bolt.program);
        assert_eq!(spec.key, bolt.bundle_key());
        if let Ok(chains) = &chains {
            let other = missile_pack_spec(&chains.cloud.plan);
            assert_ne!(other.source, spec.source);
            assert_ne!(other.key, spec.key);
        }
    }
}

#[test]
fn confirmed_warlock_cloud_installed_ranges_do_not_alias_across_catalogues() {
    let game = d2r_assets::gamefiles::require();
    let read = |path: &str| game.read(path).map_err(|e| e.to_string());
    check(&read, None);
    let text = String::from_utf8(read(MISSILES_TXT).unwrap()).unwrap();
    let rows = tsv_rows(text.as_bytes());
    let range = |id| {
        let row = rows.iter().find(|r| int(r, "*ID") == Some(id)).unwrap();
        row["Range"].as_str()
    };
    // Preserve the installed quoting. Replace one Range with the other valid
    // expression, leaving all parameters and every other input unchanged.
    for (id, other) in [(696, 705), (705, 696)] {
        let original = range(id);
        assert_ne!(original, range(other));
        assert_eq!(text.matches(original).count(), 1);
        let altered = text.replacen(original, range(other), 1);
        check(
            &|path| {
                if path == MISSILES_TXT { Ok(altered.as_bytes().to_vec()) } else { read(path) }
            },
            Some(id),
        );
    }
}
