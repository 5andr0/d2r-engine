use super::super::*;
use crate::ground_item::{GroundItem, GroundItemBase, ItemKind};
use crate::map_monster_missile::{EndKind, MonsterMissiles, SkillDo, Tables};
use crate::map_monsters as monsters;
use d2r_game::walkability::CollisionGrid;
use std::sync::Arc;

#[test]
#[ignore = "requires installed skill, unit, missile and original actor assets"]
fn installed_summon_resist_owner_rank_recipients_and_damage() {
    let files = d2r_assets::gamefiles::require();
    let read = |p: &str| files.read(p).map_err(|e| e.to_string());
    let excel = |n: &str| read(&format!("data/global/excel/{n}.txt")).unwrap();
    let skills = excel("skills");
    let mon = excel("monstats");
    let ext = excel("monstats2");
    let levels = excel("monlvl");
    let missiles = excel("missiles");
    let dirs = serde_json::from_slice(&read("data/hd/character/monsters.json").unwrap()).unwrap();
    let at = [48., 0., 40.];
    let grid = Arc::new(CollisionGrid {
        width: 80,
        height: 80,
        flags: vec![0; 6400],
        known: vec![1; 6400],
        sha256: String::new(),
    });
    let wanted = [32, 70, 75, 80, 85, 90, 94, 227, 373, 376, 377];
    let chosen: Vec<_> = specs(
        &Tsv::parse(&skills),
        &Tsv::parse(&mon),
        &Tsv::parse(&excel("pettype")),
        &Tsv::parse(&missiles),
        &dirs,
        1,
    )
    .into_iter()
    .filter(|s| wanted.contains(&s.skill))
    .collect();
    assert_eq!(chosen.len(), wanted.len());
    let mut roster = Roster::new(chosen.clone(), 45);
    roster.load_revives(&read, 1);
    let source = roster.summon_resist.as_ref().unwrap();
    assert_eq!(
        source.recipients.iter().copied().collect::<Vec<_>>(),
        [70, 75, 80, 85, 90, 94, 373, 376, 377, 382]
    );
    for (rank, expected) in [(1, 28), (4, 44), (20, 66), (99, 75)] {
        assert_eq!(
            goat::diminishing(source.minimum, source.maximum, rank),
            expected
        );
    }
    let mut enemies = UnitRegistry::new();
    let kind_for = |name: &str| {
        monsters::kind_from_tables(
            UnitKind::blank(name, name),
            &String::from_utf8_lossy(&mon),
            &String::from_utf8_lossy(&ext),
        )
        .0
    };
    let fallen_spec = roster
        .revives
        .as_ref()
        .unwrap()
        .spec(&kind_for("fallen1"), 95)
        .unwrap();
    for s in chosen.iter().chain(std::iter::once(&fallen_spec)) {
        let mut kind = holy_fire::installed_actor(&read, s, &mon, &ext);
        monsters::apply_hp_tables(
            &mut kind,
            &String::from_utf8_lossy(&mon),
            &String::from_utf8_lossy(&levels),
        );
        monsters::apply_resist_tables(&mut kind, &String::from_utf8_lossy(&mon));
        if s.skill == 95 {
            enemies.add_kind(kind.clone());
        }
        roster.register(kind);
    }
    roster.actors.set_damage_tables(
        Some(units::DamageTables::default()),
        D2Seed::for_unit(1, 1),
    );
    let fallen = enemies.spawn(0, at, 0.);
    let mut donor = enemies.unit(fallen).unwrap().clone();
    donor.resist_add[2] = 7;
    let binding = bind::BindingBook::read(&read).unwrap();
    let mut sword = GroundItem {
        code: "ssd".into(),
        item_type: "swor".into(),
        level: 1,
        pos: at,
        base: GroundItemBase {
            kind: ItemKind::Weapon,
            two_handed: false,
            body_locations: ["rarm".into(), "larm".into()],
            weapon_class: "1hs".into(),
        },
        stats: [("mindamage".into(), 2), ("maxdamage".into(), 7)]
            .into_iter()
            .collect(),
        identified: true,
        bitfield1: 2,
    };
    let shooter_kind = enemies.add_kind(kind_for("fallenshaman1"));
    let shooter = enemies.spawn(shooter_kind, [40., 0., 40.], 0.);
    let bolt_tables = Tables::parse(
        &missiles,
        &mon,
        &levels,
        &excel("difficultylevels"),
        &["shafire1"],
    )
    .unwrap()
    .with_skills(&skills);
    let pets = Mutex::new(roster);
    let mut bolts = Vec::new();
    for (rank, bonus) in [(0, 0), (4, 44)] {
        let mut roster = pets.lock().unwrap();
        roster.clear();
        if rank != 0 {
            roster.set_owner_summon_resist_rank(rank);
        }
        for skill in [70, 80, 75, 85, 90, 94, 32, 227, 373, 376, 377, 95, 382] {
            let id = match skill {
                90 => roster.iron_if(&sword, &*grid, |_| true).unwrap(),
                95 => {
                    let id = enemies.spawn(0, at, 0.);
                    enemies.unit_mut(id).unwrap().resist_add = donor.resist_add;
                    enemies.kill(id, "weapon", None);
                    enemies.advance(5.);
                    let corpse = crate::corpse::handle_for(&enemies, 95, id).unwrap();
                    roster
                        .revive_corpse_if(&mut enemies, corpse, &*grid, &|_, _| Some(at[1]), |_| true)
                        .unwrap()
                }
                382 => roster
                    .publish_bound(&binding, &donor, enemies.kind(0), 100, 1)
                    .unwrap(),
                _ => roster.spawn_if(skill, at, &*grid, |_| true).unwrap(),
            };
            let local = id & !FRIENDLY_BIT;
            let u = roster.actors.unit(local).unwrap();
            let mut addition = [0; 6];
            if !matches!(skill, 32 | 227 | 95) {
                addition[2..].fill(bonus);
            }
            if skill == 227 {
                addition[2..].fill(5); // CL1.skill-227: the rank-one wolf has its own resistance from spawn.
            }
            if skill == 94 {
                addition[2] = 64;
            } // Skill 94's own resistance and positive fire absorb.
            if skill == 382 {
                addition[2] += 7;
            }
            assert_eq!(
                u.resist_add, addition,
                "skill {skill}, owner rank {rank}"
            );
            let res = roster.actors.effective_resist(u);
            let initial = u.hp256;
            // Exercise the shared HP receivers for every channel. Each hit is small
            // enough to leave these actors alive, including the starting skeleton.
            for channel in 0..6 {
                let target = roster.actors.unit_mut(local).unwrap();
                target.hp256 = initial;
                target.hp = initial >> 8;
                let before = roster.actors.unit(local).unwrap().hp256;
                let raw = 256;
                if channel == 5 {
                    roster.actors.damage_poison_strike(
                        local,
                        "Poison Dagger",
                        [0, 0],
                        [raw; 2],
                        3,
                    );
                } else if channel == 2 {
                    roster.fire_contact(id, None, 0, raw, Some(0), false);
                } else {
                    roster
                        .actors
                        .damage_element_table(local, "Attack", None, channel, [raw; 2]);
                }
                let after = roster.actors.unit(local).unwrap().hp256;
                assert_eq!(
                    before - after,
                    units::apply_resist(raw, res[channel]),
                    "skill {skill}, rank {rank}, channel {channel}"
                );
            }
            if skill == 70 {
                // Changing the owner after the cast affects future summons.
                roster.set_owner_summon_resist_rank(if rank == 0 { 4 } else { 0 });
                assert_eq!(roster.actors.unit(local).unwrap().resist_add, addition);
                let before = roster.actors.unit(local).unwrap().hp256;
                drop(roster);
                let mut rounds = MonsterMissiles::new(3129).with_tables(bolt_tables.clone());
                rounds.grid = Some(grid.clone());
                rounds.on = true;
                let hero = [70., 0., 40.];
                assert!(matches!(
                    rounds.cast_skill(
                        &enemies,
                        "fallenshaman1",
                        shooter,
                        "ShamanFire",
                        1,
                        hero
                    ),
                    SkillDo::Missile { .. }
                ));
                for _ in 0..45 {
                    rounds.step_with_recipients(&mut enemies, hero, 1. / 25., &pets);
                }
                roster = pets.lock().unwrap();
                let (_, _, end) = &rounds.ends[0];
                assert_eq!(end.kind, EndKind::Companion(id));
                assert_eq!(rounds.ends.len(), 1);
                bolts.push((
                    end.roll256.unwrap(),
                    before - roster.actors.unit(local).unwrap().hp256,
                    res[2],
                ));
                roster.set_owner_summon_resist_rank(rank);
            }
        }
    }
    assert_eq!(bolts[0].0, bolts[1].0);
    assert!(bolts[0].1 > bolts[1].1 && bolts[1].1 > 0);
    assert_eq!(bolts[1].1, units::apply_resist(bolts[0].1, 44));
    println!(
        "summon resist shafire1 rank0={:?} rank4={:?} (raw Q8, HP loss Q8, effective fire resist)",
        bolts[0], bolts[1]
    );
    let mut r = pets.lock().unwrap();
    sword.stats.insert("item_absorblight_percent".into(), 1);
    sword.stats.insert("item_absorbcold_percent".into(), 2);
    let iron = r.iron_if(&sword, &*grid, |_| true).unwrap() & !FRIENDLY_BIT;
    assert_eq!(
        r.actors.unit(iron).unwrap().resist_add,
        [0, 0, 44, 0, 0, 44]
    );
    r.clear();
    let plain = r.spawn_if(70, at, &*grid, |_| true).unwrap() & !FRIENDLY_BIT;
    assert_eq!(r.actors.unit(plain).unwrap().resist_add, [0; 6]);
}
