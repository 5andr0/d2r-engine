use super::super::*;
use crate::map_monsters as monsters;
use d2r_game::walkability::CollisionGrid;

#[test]
#[ignore = "requires installed Necromancer actor, skill and missile assets"]
fn installed_skeleton_mastery_spawn_strike_missiles_and_revive() {
    let files = d2r_assets::gamefiles::require();
    let read = |p: &str| files.read(p).map_err(|e| e.to_string());
    let excel = |n: &str| read(&format!("data/global/excel/{n}.txt")).unwrap();
    let skills = excel("skills");
    let mon = excel("monstats");
    let ext = excel("monstats2");
    let levels = excel("monlvl");
    let missiles = excel("missiles");
    let pettypes = excel("pettype");
    let dirs = serde_json::from_slice(&read("data/hd/character/monsters.json").unwrap()).unwrap();
    let grid = CollisionGrid {
        width: 80,
        height: 80,
        flags: vec![0; 6400],
        known: vec![1; 6400],
        sha256: String::new(),
    };
    let at = [40., 0., 40.];
    let mut contacts = Vec::new();
    let mut mage_hits = Vec::new();
    let mut clay = Vec::new();
    let mut revives = Vec::new();
    for cast in [1, 4] {
        let list: Vec<_> = specs(
            &Tsv::parse(&skills),
            &Tsv::parse(&mon),
            &Tsv::parse(&pettypes),
            &Tsv::parse(&missiles),
            &dirs,
            cast,
        )
        .into_iter()
        .filter(|s| matches!(s.skill, 70 | 75 | 80))
        .collect();
        assert_eq!(list.len(), 3);
        let mut roster = Roster::new(list.clone(), 45);
        roster.load_revives(&read, cast);
        assert!(roster.skeleton_mastery.is_some());
        let seed_kind = monsters::kind_from_tables(
            UnitKind::blank("fallen1", "fallen1"),
            &String::from_utf8_lossy(&mon),
            &String::from_utf8_lossy(&ext),
        )
        .0;
        let revived = roster.revives.as_ref().unwrap().spec(&seed_kind, 95).unwrap();
        let mut donorreg = UnitRegistry::new();
        for s in list.iter().chain(std::iter::once(&revived)) {
            let mut k = holy_fire::installed_actor(&read, s, &mon, &ext);
            monsters::apply_hp_tables(
                &mut k,
                &String::from_utf8_lossy(&mon),
                &String::from_utf8_lossy(&levels),
            );
            if s.skill == 95 {
                donorreg.add_kind(k.clone());
            }
            roster.register(k);
        }
        for rank in [0u8, 4] {
            roster.clear();
            assert_eq!(roster.skeleton_mastery_rank, 0);
            roster.set_owner_skeleton_mastery_rank(rank);
            let mastery = i32::from(rank);
            let mut enemies = UnitRegistry::new();
            let mut brute = UnitKind::blank("brute1", "brute");
            brute.corpse.hostile = true;
            brute.hp_range = [4096; 2];
            let k = enemies.add_kind(brute);
            let enemy = enemies.spawn(k, [42., 0., 40.], 0.);
            let damage = monsters::damage_tables(
                &String::from_utf8_lossy(&skills),
                &String::from_utf8_lossy(&missiles),
                None,
                cast,
            )
            .unwrap();
            let rng = D2Seed::for_unit(117, 0);
            enemies.set_damage_tables(Some(damage), rng);
            let warrior = roster.spawn_if(70, at, &grid, |_| true).unwrap() & !FRIENDLY_BIT;
            let stats = roster.pets.last().unwrap().skeleton.unwrap();
            let base = (21 + mastery * 8) * 256;
            let expected = base + units::apply_ratio(base, (cast - 3).max(0) * 50, 100);
            assert_eq!(roster.actors.unit(warrior).unwrap().hp256, expected);
            let book = roster.skeleton_mastery.as_ref().unwrap();
            assert_eq!(
                stats.attack_rating,
                Some(book.base_attack_rating + (cast + mastery) * 15)
            );
            assert_eq!(stats.armor_bonus, book.level_armor + (cast + mastery) * 15);
            let defender = enemies.unit(enemy).unwrap();
            let seed = (1..10000)
                .map(|n| D2Seed::for_unit(n, 0))
                .find(|s| {
                    let mut roll = *s;
                    roster
                        .incoming
                        .as_mut()
                        .unwrap()
                        .skeleton_connects(stats, &mut roll, defender, &enemies, 0)
                })
                .unwrap();
            roster.actors.set_mode(warrior, Mode::Attack1);
            roster.pets[0].seed = seed;
            roster.pets[0].target = Some(enemy);
            let action = roster
                .actors
                .kind(roster.actors.unit(warrior).unwrap().kind)
                .hit_seconds("attack1")
                .unwrap();
            let before = enemies.unit(enemy).unwrap().hp256;
            roster.tick(
                &mut enemies,
                &grid,
                at,
                action + 0.001,
                false,
                &|_, _| Some(0.),
                &mut SupportFrame::default(),
            );
            let loss = before - enemies.unit(enemy).unwrap().hp256;
            assert!(loss > 0);
            contacts.push(loss);
            let mage = roster.spawn_if(80, at, &grid, |_| true).unwrap() & !FRIENDLY_BIT;
            let base = (61 + mastery * 8) * 256;
            assert_eq!(
                roster.actors.unit(mage).unwrap().hp256,
                base + units::apply_ratio(base, (cast - 3).max(0) * 10, 100)
            );
            let pet = roster.pets.last().unwrap();
            let expected = (mastery + if cast < 4 { 0 } else { (cast - 2) / 2 }).max(1);
            assert_eq!(pet.spec.shots.len(), 4);
            assert!(pet.spec.shots.iter().all(|s| s.rank == expected));
            let stats = pet.skeleton.unwrap();
            assert_eq!(
                stats.armor_bonus,
                roster.skeleton_mastery.as_ref().unwrap().level_armor + (cast + mastery) * 10
            );
            enemies.unit_mut(enemy).unwrap().pos = [52., 0., 40.];
            let mut hits = Vec::new();
            for shot in &pet.spec.shots {
                let before = enemies.unit(enemy).unwrap().hp256;
                let mut flight = projectile::Flight::launch(
                    41,
                    mage,
                    &pet.spec.monster,
                    shot.clone(),
                    at,
                    enemies.unit(enemy).unwrap().pos,
                )
                .unwrap();
                assert!((0..100).any(|_| !flight.tick(1. / 25., &grid, &mut enemies)));
                let loss = before - enemies.unit(enemy).unwrap().hp256;
                assert!(loss > 0, "{} HP loss {loss}", shot.row.name);
                hits.push(loss);
            }
            mage_hits.push(hits);
            roster.set_owner_skeleton_mastery_rank(20);
            assert!(roster.spawn_if(80, at, &grid, |_| false).is_err());
            assert_eq!(roster.pets.last().unwrap().spec.shots[0].rank, expected);
            roster.set_owner_skeleton_mastery_rank(rank);
            let golem = roster.spawn_if(75, at, &grid, |_| true).unwrap() & !FRIENDLY_BIT;
            assert!(roster.pets.last().unwrap().skeleton.is_none());
            clay.push(roster.actors.unit(golem).unwrap().hp256);
            let donor_id = donorreg.spawn(0, at, 0.);
            donorreg.kill(donor_id, "weapon", None);
            donorreg.advance(5.);
            let corpse = crate::corpse::handle_for(&donorreg, 95, donor_id).unwrap();
            let id = roster
                .revive_corpse_if(&mut donorreg, corpse, &grid, &|_, _| Some(at[1]), |_| true)
                .unwrap()
                & !FRIENDLY_BIT;
            let Attack::Original(strikes) = roster.pets.last().unwrap().spec.attack else {
                panic!("original donor strikes")
            };
            let Attack::Original(original) = revived.attack else {
                unreachable!()
            };
            assert_eq!(
                [strikes.range(0, 0), strikes.range(1, 0)],
                original.base256.map(|range| range.map(|d| d + units::apply_ratio(
                    d,
                    mastery * 10,
                    100
                )))
            );
            let life = roster.actors.unit(id).unwrap().hp256;
            assert_eq!(life, roster.pets.last().unwrap().max_life256);
            revives.push((life, mastery));
        }
    }
    for pair in contacts.chunks_exact(2) {
        assert!(pair[1] >= pair[0] + 8 * 256);
    }
    for pair in mage_hits.chunks_exact(2) {
        assert!(pair[1].iter().zip(&pair[0]).any(|(a, b)| a > b));
    }
    for pair in clay.chunks_exact(2) {
        assert_eq!(pair[0], pair[1]);
    }
    for pair in revives.chunks_exact(2) {
        // Fallen have a randomized base life; scaling must admit a real integer donor roll.
        for &(life, rank) in pair {
            assert!(
                (1..200).any(|base| life
                    == base * 256 + units::apply_ratio(base * 256, 200 + rank * 5, 100))
            );
        }
    }
    println!(
        "Skeleton Mastery cast1/cast4, effective rank0/rank4: warrior contacts Q8 {contacts:?}, mage contacts Q8 {mage_hits:?}, Revive life Q8 {revives:?}"
    );
}
