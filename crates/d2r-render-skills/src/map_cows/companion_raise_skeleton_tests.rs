use super::super::*;
use crate::{corpse, map_monsters as monsters};
use d2r_game::walkability::CollisionGrid;

#[test]
#[ignore = "requires installed Raise Skeleton model, attachment, missile and skill tables"]
fn installed_raise_skeleton_corpse_equipment_owner_roll_and_cap() {
    let files = d2r_assets::gamefiles::require();
    let read = |path: &str| files.read(path).map_err(|e| e.to_string());
    let excel = |n: &str| read(&format!("data/global/excel/{n}.txt")).unwrap();
    let mon = excel("monstats");
    let ext = excel("monstats2");
    let skills = Tsv::parse(&excel("skills"));
    let types = Tsv::parse(&excel("pettype"));
    let missiles = Tsv::parse(&excel("missiles"));
    let mons = Tsv::parse(&mon);
    let dirs = serde_json::from_slice(&read("data/hd/character/monsters.json").unwrap()).unwrap();
    let entity = read("data/hd/character/enemy/necroskeleton.json").unwrap();
    let grid = CollisionGrid {
        width: 80,
        height: 80,
        flags: vec![0; 6400],
        known: vec![1; 6400],
        sha256: String::new(),
    };
    let mut corpses = UnitRegistry::new();
    let fallen = monsters::kind_from_tables(
        UnitKind::blank("fallen1", "fallen1"),
        &String::from_utf8_lossy(&mon),
        &String::from_utf8_lossy(&ext),
    )
    .0;
    let donor = corpses.add_kind(fallen);
    let at = [40., 0., 40.];
    for (cast, cap) in [(1, 1), (2, 2), (3, 3), (4, 3), (6, 4)] {
        let spec = specs(&skills, &mons, &types, &missiles, &dirs, cast)
            .into_iter()
            .find(|s| s.skill == 70)
            .unwrap();
        assert_eq!(spec.max, cap);
        let Attack::Skeleton { shield_roll, .. } = spec.attack else {
            unreachable!()
        };
        assert_eq!(shield_roll, (cast > 2).then_some(5));
        let kind = holy_fire::installed_actor(&read, &spec, &mon, &ext);
        let mut roster = Roster::new(vec![spec], 141);
        roster.register(kind.clone());
        let mut ids = Vec::new();
        for i in 0..=cap {
            let body = corpses.spawn(donor, at, 0.);
            assert!(corpse::handle_for(&corpses, 70, body).is_none());
            corpses.kill(body, "Attack", None);
            corpses.set_mode(body, Mode::Dead);
            let handle = corpse::handle_for(&corpses, 70, body).unwrap();
            let before = roster.skeleton_owner_seed;
            assert!(!corpse::consume_if(&mut corpses, 70, handle, |u| roster
                .spawn_if(70, u.pos, &grid, |_| false)
                .is_ok()));
            assert_eq!(
                (before.lo, before.hi),
                (roster.skeleton_owner_seed.lo, roster.skeleton_owner_seed.hi)
            );
            assert!(corpse::resolve(&corpses, 70, handle).is_some());
            let mastery = if i == 0 { 0 } else { 4 };
            roster.set_owner_skeleton_mastery_rank(mastery);
            let mut paid = 0;
            assert!(corpse::consume_if(&mut corpses, 70, handle, |u| {
                let result = roster.spawn_if(70, u.pos, &grid, |cost| {
                    paid = cost;
                    true
                });
                ids.push(result.unwrap() & !FRIENDLY_BIT);
                true
            }));
            assert_eq!(paid, (6 + (cast - 1)) * 256);
            assert!(!corpse::consume_if(&mut corpses, 70, handle, |_| panic!(
                "reused original corpse"
            )));
            let id = *ids.last().unwrap();
            let raised = roster.actors.unit(id).unwrap();
            assert_eq!(raised.pos, at);
            assert_eq!(raised.mode, Mode::Skill1);
            let rh = raised.component_code(&kind, 5).unwrap();
            assert_eq!(rh, if mastery == 0 { "hax" } else { "mac" });
            let (item, _, _) = super::super::super::attachment(&entity, "rhand", rh).unwrap();
            assert!(
                item.ends_with(if mastery == 0 {
                    "skeleton_scythe.json"
                } else {
                    "morning_star.json"
                }),
                "{item}"
            );
            let mut expected = before;
            if cast > 2 {
                expected.roll_limited(100);
            }
            assert_eq!(
                (expected.lo, expected.hi),
                (roster.skeleton_owner_seed.lo, roster.skeleton_owner_seed.hi)
            );
        }
        assert_eq!(roster.pets.len(), cap);
        assert!(roster.retired.contains_key(&ids[0]));
        assert!(roster.pets.iter().all(|p| p.id != ids[0]));
        let body = super::body_definition(&kind, &entity, 0).unwrap();
        assert!(
            body.models
                .iter()
                .any(|m| m.part == "rhand" && m.variant == "hax")
        );
        assert!(
            !body
                .models
                .iter()
                .any(|m| matches!(m.part.as_str(), "special1" | "special2" | "shield"))
        );
        assert!(body.models.iter().any(|m| m.part == "special3"));
        roster.clear();
        assert!(roster.pets.is_empty() && roster.retired.is_empty());
    }
    for (mastery, rhand, head) in [
        (0, 0, 0),
        (1, 0, 0),
        (2, 1, 0),
        (4, 2, 1),
        (7, 3, 2),
        (9, 4, 2),
        (10, 4, 2),
        (20, 4, 2),
    ] {
        for roll in [4, 5] {
            let mut seed = (0..10000)
                .map(|i| D2Seed::for_unit(i, 0))
                .find(|s| {
                    let mut r = *s;
                    r.roll_limited(100) == roll
                })
                .unwrap();
            let mut parts = [4; 16];
            super::apply_components(&mut parts, mastery, &mut seed, Some(5));
            assert_eq!((parts[5], parts[0]), (rhand, head));
            let shield = match mastery {
                0 | 1 => 0,
                2..=6 => 1,
                7 | 8 => 2,
                _ => 3,
            };
            assert_eq!(parts[7], if roll == 4 { shield } else { 4 });
            assert_eq!(parts[10..], [4; 6]);
        }
    }
}
