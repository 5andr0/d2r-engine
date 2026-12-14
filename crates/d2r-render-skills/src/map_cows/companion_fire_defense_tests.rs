use super::*;
use crate::map_monster_missile::{EndKind, MonsterMissiles, SkillDo};
use crate::map_monsters as monsters;
use d2r_game::walkability::CollisionGrid;
use std::sync::Arc;

fn set_hp(roster: &mut Roster, id: u64, hp256: i32) {
    let u = roster.actors.unit_mut(id & !FRIENDLY_BIT).unwrap();
    u.hp256 = hp256;
    u.hp = hp256 >> 8;
}

fn hp(roster: &Roster, id: u64) -> i32 {
    roster.actors.unit(id & !FRIENDLY_BIT).unwrap().hp256
}

#[test]
#[ignore = "requires the installed summon, monster and missile tables and actors"]
fn installed_fire_golem_fire_defense_ranked_mixed_melee_and_shaman_contacts() {
    let files = d2r_assets::gamefiles::require();
    let read = |p: &str| files.read(p).map_err(|e| e.to_string());
    let excel = |n: &str| read(&format!("data/global/excel/{n}.txt")).unwrap();
    let skills = excel("skills");
    let mon = excel("monstats");
    let mon2 = excel("monstats2");
    let levels = excel("monlvl");
    let missiles = excel("missiles");
    let dirs = serde_json::from_slice(&read("data/hd/character/monsters.json").unwrap()).unwrap();
    let grid = Arc::new(CollisionGrid {
        width: 80,
        height: 80,
        flags: vec![0; 6400],
        known: vec![1; 6400],
        sha256: String::new(),
    });
    let front = [48., 0., 40.];
    let rear = [58., 0., 40.];
    let hero = [70., 0., 40.];
    let mut enemies = UnitRegistry::new();
    let monster_kind = |name: &str| {
        monsters::kind_from_tables(
            UnitKind::blank(name, ""),
            &String::from_utf8_lossy(&mon),
            &String::from_utf8_lossy(&mon2),
        )
        .0
    };
    let shaman = enemies.add_kind(monster_kind("fallenshaman1"));
    let shooter = enemies.spawn(shaman, [40., 0., 40.], 0.);
    let skeleton = enemies.add_kind(monster_kind("skeleton4"));
    let melee = enemies.spawn(skeleton, [50., 0., 40.], 0.);
    let actor = enemies.unit(melee).unwrap().clone();
    for (rank, absorb) in [(1, 36), (2, 45), (20, 88)] {
        let all = specs(
            &Tsv::parse(&skills),
            &Tsv::parse(&mon),
            &Tsv::parse(&excel("pettype")),
            &Tsv::parse(&missiles),
            &dirs,
            rank,
        );
        let chosen: Vec<_> = all
            .into_iter()
            .filter(|s| s.skill == 94 || s.skill == 70)
            .collect();
        let mut roster = Roster::new(chosen.clone(), 42);
        roster.incoming = Some(Incoming::read(&read, 20, 42).unwrap());
        for s in &chosen {
            let mut k = holy_fire::installed_actor(&read, s, &mon, &mon2);
            monsters::apply_hp_tables(
                &mut k,
                &String::from_utf8_lossy(&mon),
                &String::from_utf8_lossy(&levels),
            );
            monsters::apply_resist_tables(&mut k, &String::from_utf8_lossy(&mon));
            roster.register(k);
        }
        let id = roster.spawn_if(94, front, &*grid, |_| true).unwrap();
        let local = id & !FRIENDLY_BIT;
        let u = roster.actors.unit(local).unwrap();
        assert_eq!(roster.actors.kind(u.kind).resist[2], 100);
        assert_eq!(roster.actors.effective_resist(u)[2], 200 - absorb);
        let max = hp(&roster, id);
        let start = max - 10 * 256;
        set_hp(&mut roster, id, start);
        let immune_mode = roster.actors.unit(local).unwrap().mode;
        roster.fire_contact(id, None, 0, 10 * 256, Some(0), false);
        assert_eq!(hp(&roster, id), start, "immunity leaves no fire to absorb");
        assert_eq!(roster.actors.unit(local).unwrap().mode, immune_mode);
        // Lower effective fire resistance to 50 to exercise the otherwise immune path.
        roster.actors.unit_mut(local).unwrap().resist_add[2] -= 150 - absorb;
        let physical = units::apply_resist(
            3 * 256,
            roster
                .actors
                .effective_resist(roster.actors.unit(local).unwrap())[0],
        );
        let post_resist = 5 * 256;
        let credit = post_resist * absorb.min(40) / 100;
        for before in [start, max - 1, max] {
            set_hp(&mut roster, id, before);
            roster.fire_contact(id, None, 3 * 256, 10 * 256, Some(0), false);
            assert_eq!(
                hp(&roster, id),
                (before + credit).min(max) - physical - (post_resist - credit)
            );
        }
        let replacement = roster.spawn_if(94, front, &*grid, |_| true).unwrap();
        assert_eq!(
            roster.fire_contact(id, None, 0, 256, Some(0), false),
            UnitHitResult::NoUnit
        );
        assert_eq!(roster.incoming_candidates().len(), 1);
        assert_eq!(roster.incoming_candidates()[0].id, replacement);
        if rank != 1 {
            continue;
        }
        let local = replacement & !FRIENDLY_BIT;
        let original_resist = roster.actors.unit(local).unwrap().resist_add[2];
        let initial = hp(&roster, replacement);
        // Repeat a real accepted skeleton4 action with identical seed and HP; only
        // the recipient's fire resistance changes between the two contacts.
        let mut found = false;
        for n in 1..512 {
            let mut shot = |resist| {
                set_hp(&mut roster, replacement, initial);
                roster.actors.unit_mut(local).unwrap().resist_add[2] = resist;
                let mut seed = D2Seed::for_unit(n, melee);
                let hit = roster.hostile_melee(
                    &mut enemies,
                    &actor,
                    replacement,
                    Mode::Attack1,
                    &*grid,
                    &mut seed,
                );
                hit.map(|_| initial - hp(&roster, replacement))
            };
            if let (Some(a), Some(b)) = (shot(original_resist), shot(-100)) {
                if a > 0 && b > a {
                    println!(
                        "fire defense skeleton4 seed={n} immune_loss256={a} susceptible_loss256={b}"
                    );
                    found = true;
                    break;
                }
            }
        }
        assert!(found, "installed fire melee reaches the golem");
        roster.actors.unit_mut(local).unwrap().resist_add[2] = original_resist;
        set_hp(&mut roster, replacement, initial - 256);
        // A second live owned actor behind the golem competes for the same bolt.
        let skel = chosen.iter().find(|s| s.skill == 70).unwrap().clone();
        let index = roster.actors.kind_index(&skel.monster).unwrap();
        let other = roster.create(skel, index, rear, |_| true).unwrap();
        let before_other = hp(&roster, other);
        let pets = Mutex::new(roster);
        let tables = Tables::parse(
            &missiles,
            &mon,
            &levels,
            &excel("difficultylevels"),
            &["shafire1"],
        )
        .unwrap()
        .with_skills(&skills);
        let mut rounds = MonsterMissiles::new(3129).with_tables(tables);
        rounds.on = true;
        rounds.grid = Some(grid.clone());
        for (i, expected) in [
            EndKind::Companion(replacement),
            EndKind::Companion(replacement),
            EndKind::Companion(other),
            EndKind::Player,
        ]
        .into_iter()
        .enumerate()
        {
            assert!(matches!(
                rounds.cast_skill(&enemies, "fallenshaman1", shooter, "ShamanFire", 1, hero),
                SkillDo::Missile { .. }
            ));
            for _ in 0..55 {
                rounds.step_with_recipients(&mut enemies, hero, 1. / 25., &pets);
            }
            assert_eq!(rounds.flying(), 0);
            assert_eq!(rounds.ends.len(), i + 1);
            let (serial, _, end) = rounds.ends.last().unwrap();
            assert_eq!((*serial, end.kind), ((i + 1) as u64, expected));
            assert!(end.roll256.unwrap() > 0);
            let mut r = pets.lock().unwrap();
            if i == 0 {
                assert_eq!(hp(&r, replacement), initial - 256);
                assert_eq!(hp(&r, other), before_other);
                r.actors.unit_mut(local).unwrap().resist_add[2] = -100;
            } else if i == 1 {
                let raw = end.roll256.unwrap();
                let expected_hp = |raw: i32| {
                    let credit = raw * absorb / 100;
                    initial - 256 + credit.min(256) - (raw - credit)
                };
                let after = hp(&r, replacement);
                assert!(after == expected_hp(raw) || after == expected_hp(raw * 2));
                assert_eq!(hp(&r, other), before_other);
                set_hp(&mut r, replacement, 256);
                assert_eq!(
                    r.fire_contact(replacement, None, 10 * 256, 10 * 256, Some(0), false),
                    UnitHitResult::Killed
                );
                assert_eq!(hp(&r, replacement), 0);
            } else if i == 2 {
                assert!(hp(&r, other) < before_other);
                assert_eq!(
                    r.fire_contact(replacement, None, 0, 256, Some(0), false),
                    UnitHitResult::NoUnit
                );
                r.clear();
            }
        }
    }
}
