use super::*;
use crate::{corpse, map_monsters as mm};

#[test]
#[ignore = "changes process-global skill, unit or player state that parallel tests read; run alone with --include-ignored --exact"]
fn revive95_installed_shaman_casts_on_a_living_hostile() {
    use crate::map_monster_missile as missile;
    let files = d2r_assets::gamefiles::require();
    let read = |s: &str| files.read(s).map_err(|e| e.to_string());
    let sheet = |s| String::from_utf8(read(&format!("data/global/excel/{s}.txt")).unwrap()).unwrap();
    let mon = sheet("monstats");
    let ms2 = sheet("monstats2");
    let skills = sheet("skills");
    let missiles = sheet("missiles");
    let mut k = mm::kind_from_tables(UnitKind::blank("fallenshaman1", "fallenshaman1"), &mon, &ms2).0;
    let anim = units::animdata_records(&read("data/global/animdata.d2").unwrap()).unwrap();
    k.hit_frames = units::hit_frames_from_animdata(&k, &anim).0;
    mm::kind_skills(&mut k, &mon, &skills, &sheet("monseq"), &missiles);
    let (_, k) = crate::map_cows::Cows::load(&read, k, 1).unwrap();
    let mut roster = Roster::new(vec![], 95);
    roster.load_revives(&read, 1);
    let book = roster.revives.as_ref().unwrap();
    let spec = book.spec(&k, 95).unwrap();
    assert!(book.spec(&k, 382).is_err());
    let shot = &spec.shots[0];
    assert_eq!((shot.row.name.as_str(), shot.row.id, shot.rank, shot.row.range), ("shafire1", 22, 1, 40));
    assert_eq!(shot.row.travel_sound, "monster_fireball");
    assert!(matches!(shot.donor, Some(projectile::DonorShot::ShamanFire {fire256: [256, 1024], crit: 5})));
    let skill = k.skills.iter().find(|s| s.skill_id == 160).unwrap();
    assert_eq!(skill.action, Some((12, 17)));
    let action = k.cast_action_seconds(skill).unwrap();
    let mut missing_clip = k.clone();
    missing_clip.clip_seconds.retain(|(name, _)| name != "attack2");
    assert!(!roster.supports_revive(&missing_clip));
    let grid = d2r_game::walkability::CollisionGrid {
        width: 128, height: 128, flags: vec![0; 128 * 128], known: vec![1; 128 * 128], sha256: String::new(),
    };
    let mut reg = UnitRegistry::new();
    reg.set_damage_tables(Some(mm::damage_tables(&skills, &missiles, None, 1).unwrap()), D2Seed::for_unit(1, 1));
    let source = reg.add_kind(k);
    let fallen = mm::kind_from_tables(UnitKind::blank("fallen1", "fallen1"), &mon, &ms2).0;
    let fallen = reg.add_kind(fallen);
    let pos = [40., 0., 40.];
    let floor = |_, _| Some(0.);
    let donor = reg.spawn(source, pos, 0.);
    let unowned = reg.spawn(fallen, [44., 0., 40.], 0.);
    for id in [donor, unowned] { reg.kill(id, "weapon", None); }
    reg.advance(5.);
    let untouched = corpse::handle_for(&reg, 95, unowned).unwrap();
    let handle = corpse::handle_for(&reg, 95, donor).unwrap();
    let friendly = roster.revive_corpse_if(&mut reg, handle, &grid, &floor, |_| true).unwrap();
    assert!(corpse::resolve(&reg, 95, handle).is_none());
    let id = friendly & !FRIENDLY_BIT;
    let friendly_life = roster.actors.unit(id).unwrap().hp256;
    let victim = reg.spawn(source, [54., 0., 40.], 0.);
    let target = reg.unit_mut(victim).unwrap();
    target.hp_max = 1000;
    target.hp = target.hp_max;
    target.hp256 = target.hp << 8;
    let tick = 1. / 60.;
    let mut attempt = 0;
    let mut launches = 0;
    let mut hit = None;
    let mut cursor = 0;
    for _ in 0..3600 {
        let actor = roster.actors.unit(id).unwrap();
        let clip_time = actor.clip_t;
        let pending = roster.pets[0].spell_target.is_some();
        if !pending && roster.flights.is_empty() {
            reg.unit_mut(victim).unwrap().pos = [actor.pos[0] + 14., 0., actor.pos[2]];
        }
        let before = reg.unit(victim).unwrap().hp256;
        roster.tick(&mut reg, &grid, pos, tick, false, &floor, &mut SupportFrame::default());
        if !pending && roster.pets[0].spell_target.is_some() {
            attempt += 1;
            assert_eq!(roster.actors.unit(id).unwrap().mode, Mode::Attack2);
            if attempt == 1 {
                roster.actors.set_mode(id, Mode::GetHit);
            } else if attempt == 2 {
                reg.kill(victim, "weapon", None);
                reg.advance(5.);
                reg.resurrect(unowned, victim).unwrap();
            }
        }
        for l in missile::take_launches().into_iter().filter(|l| l.unit == friendly) {
            assert!(attempt >= 3 && pending && clip_time < action && clip_time + tick >= action);
            assert_eq!((l.missile.as_str(), l.plan_key), ("shafire1", missile::plan_key(22)));
            assert!(missile::take_audio_launches().iter().any(|audio| audio.serial == l.serial && audio.unit == friendly));
            launches += 1;
        }
        for event in reg.events_since(&mut cursor) {
            if event.id == victim && matches!(event.kind, units::UnitEventKind::Hit {ref skill, ref missile}
                if skill == "ShamanFire" && missile.as_deref() == Some("shafire1")) {
                let after = reg.unit(victim).unwrap().hp256;
                assert!(after < before && launches == 1);
                hit = Some((before, after));
            }
        }
        if hit.is_some() { break; }
    }
    println!("Revive ShamanFire attempts={attempt} launches={launches} action={action}s hostile={victim} HP256={hit:?}");
    assert!(hit.is_some(), "victim HP256 {:?}, AI {}", reg.unit(victim).map(|u| u.hp256),
        roster.revives.as_ref().unwrap().ai.report()["stats"]["fallenshaman1"]);
    // One impact cue per projectile: the registry hit names shafire1 (its HitSound at the victim),
    // so the unit-contact end keeps the explosion and drops the second HitSound.
    let ends: Vec<_> = missile::take_ends().into_iter()
        .filter(|e| e.missile == "shafire1" && e.serial & FRIENDLY_BIT != 0).collect();
    assert_eq!(ends.len(), 1, "{ends:?}");
    assert_eq!(ends[0].hit.kind, d2r_game::missile_collision::EndKind::Unit);
    assert_eq!(ends[0].hit.explosion.as_ref().unwrap().name, "shamanexp");
    assert_eq!(ends[0].hit.hit_sound, None, "the registry hit already carries the impact cue");
    assert_eq!(corpse::handle_for(&reg, 95, unowned), Some(untouched));
    assert_eq!(roster.actors.unit(id).unwrap().hp256, friendly_life);
    assert!(roster.unsummon(friendly));
    roster.tick(&mut reg, &grid, pos, 2., false, &floor, &mut SupportFrame::default());
    assert!(roster.flights.is_empty() && missile::take_launches().iter().all(|l| l.unit != friendly));
    // A bolt already cast can hit a wall. It ends there even when the victim
    // stands directly behind that wall and the caster's body is gone.
    let mut wall = grid.clone();
    wall.flags[20 * wall.width as usize + 22] = nav::mask::MISSILE_BARRIER;
    reg.unit_mut(victim).unwrap().pos = [54., 0., 40.];
    let target = reg.unit(victim).unwrap();
    let hp = target.hp256;
    roster.flights.push(projectile::Flight::launch(900, id, "fallenshaman1", shot.clone(), pos, target.pos).unwrap());
    roster.tick(&mut reg, &wall, pos, 2., false, &floor, &mut SupportFrame::default());
    assert!(roster.flights.is_empty());
    assert_eq!(reg.unit(victim).unwrap().hp256, hp);
    let ends = missile::take_ends();
    let wall_hit = ends.iter().find(|e| e.serial == (900 | FRIENDLY_BIT)).unwrap();
    assert_eq!(wall_hit.hit.kind, d2r_game::missile_collision::EndKind::Barrier);
    assert_eq!(wall_hit.hit.explosion.as_ref().unwrap().name, "shamanexp");
    assert_eq!(wall_hit.hit.hit_sound.as_deref(), Some("sorceress_firebolt_impact_1"));
    // Two distinct bolts released in the same tick at two hostiles: each projectile has
    // exactly one cue report (its own registry hit), so neither is folded into the other.
    reg.events_since(&mut cursor);
    let pair: Vec<_> = [[54., 0., 36.], [54., 0., 44.]].into_iter().map(|at| {
        let v = reg.spawn(source, at, 0.);
        let u = reg.unit_mut(v).unwrap();
        u.hp_max = 1000;
        u.hp = u.hp_max;
        u.hp256 = u.hp << 8;
        v
    }).collect();
    for (serial, v) in [910, 911].into_iter().zip(&pair) {
        let at = reg.unit(*v).unwrap().pos;
        roster.flights.push(projectile::Flight::launch(serial, id, "fallenshaman1", shot.clone(), pos, at).unwrap());
    }
    roster.tick(&mut reg, &grid, pos, 2., false, &floor, &mut SupportFrame::default());
    assert!(roster.flights.is_empty());
    let events = reg.events_since(&mut cursor);
    let ends = missile::take_ends();
    for (serial, v) in [910u64, 911].into_iter().zip(&pair) {
        let registry = events.iter().filter(|e| e.id == *v && matches!(&e.kind,
            units::UnitEventKind::Hit { missile, .. } | units::UnitEventKind::Died { missile, .. }
                if missile.as_deref() == Some("shafire1"))).count();
        let end = ends.iter().find(|e| e.serial == (serial | FRIENDLY_BIT)).unwrap();
        let contact = usize::from(end.hit.hit_sound.is_some());
        assert_eq!((registry, contact), (1, 0), "bolt {serial} on {v}: {events:?} {end:?}");
        assert_eq!(end.hit.explosion.as_ref().unwrap().name, "shamanexp");
    }
    roster.clear();
}

#[test]
#[ignore = "changes process-global skill, unit or player state that parallel tests read; run alone with --include-ignored --exact"]
fn revive95_quill_installed_spike_hits_then_cleans_up() {
    use crate::map_monster_missile as missile;
    let files = d2r_assets::gamefiles::require();
    let read = |s: &str| files.read(s).map_err(|e| e.to_string());
    let sheet = |s| String::from_utf8(read(&format!("data/global/excel/{s}.txt")).unwrap()).unwrap();
    let mon = sheet("monstats");
    let ms2 = sheet("monstats2");
    let skills = sheet("skills");
    let missiles = sheet("missiles");
    let mut k = mm::kind_from_tables(UnitKind::blank("quillrat1", "quillrat1"), &mon, &ms2).0;
    let anim = units::animdata_records(&read("data/global/animdata.d2").unwrap()).unwrap();
    k.hit_frames = units::hit_frames_from_animdata(&k, &anim).0;
    mm::kind_skills(&mut k, &mon, &skills, &sheet("monseq"), &missiles);
    let (_, k) = crate::map_cows::Cows::load(&read, k, 1).unwrap();
    let mut roster = Roster::new(vec![], 95);
    roster.load_revives(&read, 1);
    let spec = roster.revive_spec(&k).unwrap().1;
    assert_eq!((spec.shots[0].row.id, spec.shots[0].row.vel, spec.shots[0].row.range), (7, 11, 40));
    assert!(roster.revives.as_ref().unwrap().spec(&k, 382).is_err());
    let mut missing_a2 = k.clone();
    missing_a2.hit_frames.retain(|r| r.0 != "attack2");
    assert!(!roster.supports_revive(&missing_a2));
    let grid = d2r_game::walkability::CollisionGrid {
        width: 128, height: 128, flags: vec![0; 128 * 128],
        known: vec![1; 128 * 128], sha256: String::new(),
    };
    let floor = |_, _| Some(0.);
    let mut reg = UnitRegistry::new();
    reg.set_damage_tables(Some(mm::damage_tables(&skills, &missiles, None, 1).unwrap()), D2Seed::for_unit(1, 1));
    let index = reg.add_kind(k);
    let pos = [40., 0., 40.];
    let body = reg.spawn(index, pos, 0.);
    reg.kill(body, "weapon", None);
    reg.advance(5.);
    let handle = corpse::handle_for(&reg, 95, body).unwrap();
    let pet = roster.revive_corpse_if(&mut reg, handle, &grid, &floor, |_| true).unwrap();
    assert!(corpse::resolve(&reg, 95, handle).is_none());
    let victim = reg.spawn(index, [54., 0., 40.], 0.);
    let start = 1000 * 256;
    let target = reg.unit_mut(victim).unwrap();
    target.hp = 1000;
    target.hp_max = 1000;
    target.hp256 = start;
    let mut cursor = 0;
    let mut flights = BTreeMap::new();
    let mut hit = false;
    let mut trained_hit = false;
    let mut active_at_cleanup = None;
    let mut a2_count = 0;
    let mut was_a2 = false;
    for _ in 0..3600 {
        let rat = roster.actors.unit(pet & !FRIENDLY_BIT).unwrap();
        let a2 = rat.mode == Mode::Attack2;
        if !a2 && roster.flights.is_empty() {
            // The rat's original AI retreats. The hostile follows into shooting range
            // and stands still from the start of A2 through the flight.
            reg.unit_mut(victim).unwrap().pos = [rat.pos[0] + 12., 0., rat.pos[2]];
        }
        if a2 && !was_a2 { a2_count += 1; }
        was_a2 = a2;
        let before = reg.unit(victim).unwrap().hp256;
        roster.tick(&mut reg, &grid, pos, 1./60., false, &floor, &mut SupportFrame::default());
        for launch in missile::take_launches().into_iter().filter(|l| l.unit == pet && l.missile == "spike1") {
            assert!(a2 && launch.serial & FRIENDLY_BIT != 0);
            assert_eq!(launch.plan_key, missile::plan_key(7));
            assert_eq!(launch.speed_world_per_s, missile::speed_world_per_s(11));
            assert!(flights.insert(launch.serial, launch.shared.clone()).is_none());
            assert!(flights.len() <= a2_count);
            if trained_hit { active_at_cleanup = Some(launch.shared); }
        }
        for event in reg.events_since(&mut cursor) {
            if event.id == victim && matches!(event.kind, units::UnitEventKind::Hit {ref skill, ref missile} if skill == "Revive" && missile.as_deref() == Some("spike1")) {
                let loss = before - reg.unit(victim).unwrap().hp256;
                if loss == 768 {
                    assert!(hit);
                    trained_hit = true;
                } else {
                    assert!((256..512).contains(&loss), "installed spike lost {loss} HP256");
                }
                assert!(flights.values().any(|f| f.end_s().is_some()));
                println!("Revive 95 spike1 friendly={pet} hostile={victim} HP256 {before}->{} loss={loss}", before-loss);
                hit = true;
                let Attack::Original(ranges) = &mut roster.pets[0].spec.attack else { panic!("missing donor attacks") };
                // The owner passive writes these per-pet ranges at creation.
                ranges.base256[1] = [768; 2];
            }
        }
        if active_at_cleanup.is_some() { break; }
    }
    assert!(hit, "no spike damage after {a2_count} A2 clips and {} launches; donor {:?}, hostile {:?}, AI {}",
        flights.len(), roster.actors.unit(pet & !FRIENDLY_BIT).map(|u| (u.pos,u.mode,u.clip_t)),
        reg.unit(victim).map(|u| (u.pos,u.hp256)), roster.revives.as_ref().unwrap().ai.report()["stats"]["quillrat1"]);
    assert!(trained_hit, "a later missile must snapshot the per-actor A2 damage");
    let in_air = active_at_cleanup.expect("a subsequent spike is still flying");
    assert!(in_air.end_s().is_none());
    assert!(roster.unsummon(pet));
    roster.tick(&mut reg, &grid, pos, 2., false, &floor, &mut SupportFrame::default());
    assert!(in_air.end_s().is_some() && roster.flights.is_empty());
    assert!(missile::take_launches().iter().all(|l| l.missile != "spike1"));
    let mut wall = grid.clone();
    wall.flags[20 * wall.width as usize + 22] = nav::mask::MISSILE_BARRIER;
    reg.unit_mut(victim).unwrap().pos = [54., 0., 40.];
    let target_pos = reg.unit(victim).unwrap().pos;
    let launch = |serial| projectile::Flight::launch(serial, pet & !FRIENDLY_BIT, "quillrat1",
        spec.shots[0].clone(), pos, target_pos).unwrap();
    let hp = reg.unit(victim).unwrap().hp256;
    roster.flights.push(launch(901));
    roster.tick(&mut reg, &wall, pos, 2., false, &floor, &mut SupportFrame::default());
    assert!(roster.flights.is_empty());
    assert_eq!(reg.unit(victim).unwrap().hp256, hp, "terrain stopped the spike");
    roster.flights.push(launch(902));
    let open = missile::take_launches().into_iter().find(|l| l.serial == 902 | FRIENDLY_BIT).unwrap();
    roster.clear();
    assert_eq!(open.shared.end_s(), Some(0.));
    assert!(roster.flights.is_empty());
    let hp = reg.unit(victim).unwrap().hp256;
    roster.tick(&mut reg, &grid, pos, 2., false, &floor, &mut SupportFrame::default());
    assert_eq!(reg.unit(victim).unwrap().hp256, hp);
    assert!(!roster.active(pet));
    let body = reg.spawn(index, pos, 0.);
    reg.kill(body, "weapon", None);
    reg.advance(5.);
    let handle = corpse::handle_for(&reg, 95, body).unwrap();
    roster.set_owner_skeleton_mastery_rank(4);
    roster.revive_corpse_if(&mut reg, handle, &grid, &floor, |_| true).unwrap();
    let Attack::Original(ranges) = &roster.pets[0].spec.attack else { panic!("missing trained A2") };
    assert_eq!(ranges.range(1, 0), [358, 716], "mastery 4 grants the revived spike 40% physical damage");
    roster.pets[0].spec.shots[0].assert_might_spike_snapshot(&roster.pets[0].spec.attack);
    reg.unit_mut(victim).unwrap().pos = [41., 0., 40.];
    for _ in 0..600 {
        roster.tick(&mut reg, &grid, pos, 1./60., false, &floor, &mut SupportFrame::default());
        if reg.unit(victim).unwrap().hp256 < hp { break; }
    }
    assert!(reg.unit(victim).unwrap().hp256 < hp, "A1 bite must still damage a close hostile");
    assert!(missile::take_launches().iter().all(|l| l.missile != "spike1"));
}

#[test]
#[ignore = "changes process-global skill, unit or player state that parallel tests read; run alone with --include-ignored --exact"]
fn revive95_installed_selected_fallen_transfer_and_cleanup() {
    let files = d2r_assets::gamefiles::require();
    let read = |path: &str| files.read(path).map_err(|e| e.to_string());
    let sheet = |name| String::from_utf8(read(&format!("data/global/excel/{name}.txt")).unwrap()).unwrap();
    let mon = sheet("monstats");
    let ms2 = sheet("monstats2");
    let mut k = mm::kind_from_tables(UnitKind::blank("fallen1", "fallen1"), &mon, &ms2).0;
    let anim = units::animdata_records(&read("data/global/animdata.d2").unwrap()).unwrap();
    k.hit_frames = units::hit_frames_from_animdata(&k, &anim).0;
    mm::kind_skills(&mut k, &mon, &sheet("skills"), &sheet("monseq"), &sheet("missiles"));
    let (_, k) = crate::map_cows::Cows::load(&read, k, 1).unwrap();
    let mut roster = Roster::new(vec![], 58);
    roster.revives = Some(Revives::read(&read, 58, 1).unwrap());
    roster.load_unsummon(&read);
    assert!(roster.supports_revive(&k));
    let mut lancer = mm::kind_from_tables(UnitKind::blank("cr_lancer1", "cr_lancer1"), &mon, &ms2).0;
    lancer.hit_frames = units::hit_frames_from_animdata(&lancer, &anim).0;
    mm::kind_skills(&mut lancer, &mon, &sheet("skills"), &sheet("monseq"), &sheet("missiles"));
    let (_, lancer) = crate::map_cows::Cows::load(&read, lancer, 1).unwrap();
    assert!(roster.supports_revive(&lancer));
    let book = roster.revives.as_ref().unwrap();
    assert!(book.spec(&lancer, 382).is_err());
    let shaman = mm::kind_from_tables(UnitKind::blank("fallenshaman1", "fallenshaman1"), &mon, &ms2).0;
    assert!(shaman.corpse.revive && book.spec(&shaman, 95).is_err());
    let mut missing_clip = k.clone();
    missing_clip.clip_seconds.clear();
    assert!(!roster.supports_revive(&missing_clip));
    struct Grid(u16);
    impl PathGrid for Grid {
        fn mask(&self, _: nav::Cell) -> u16 { self.0 }
    }
    let clear = d2r_game::walkability::CollisionGrid {
        width: 128, height: 128, flags: vec![0; 128 * 128],
        known: vec![1; 128 * 128], sha256: String::new(),
    };
    let floor = |_, _| Some(0.);
    let no_charge = |_| -> bool { panic!("ineligible cast charged") };
    let pos = [40., 0., 44.];
    let mut enemies = UnitRegistry::new();
    let kind = enemies.add_kind(k);
    let other = enemies.spawn(kind, pos, 0.);
    let chosen = enemies.spawn(kind, pos, 1.25);
    let champion = enemies.spawn_class(kind, pos, 0., units::UnitClass::Champion);
    assert!(corpse::handle_for(&enemies, 95, chosen).is_none());
    let sh = crate::map_cows::COMPONENT_SH;
    assert!(enemies.kind(kind).components[sh].len() > 1);
    enemies.unit_mut(chosen).unwrap().components[sh] = 1;
    for id in [chosen, other, champion] { enemies.kill(id, "weapon", None); }
    assert!(corpse::handle_for(&enemies, 95, chosen).is_none());
    enemies.advance(5.);
    assert!(corpse::handle_for(&enemies, 95, champion).is_none());
    let neighbor = corpse::handle_for(&enemies, 95, other).unwrap();
    let stale = corpse::handle_for(&enemies, 95, chosen).unwrap();
    enemies.resurrect(other, chosen).unwrap();
    enemies.kill(chosen, "weapon", None);
    enemies.advance(5.);
    let h = corpse::handle_for(&enemies, 95, chosen).unwrap();
    assert_ne!(stale, h);
    assert!(roster.revive_corpse_if(&mut enemies, stale, &clear, &floor, no_charge).is_err());
    assert!(roster.revive_corpse_if(&mut enemies, h, &clear, &|_, _| None, no_charge).is_err());
    assert!(roster.revive_corpse_if(&mut enemies, h, &Grid(u16::MAX), &floor, no_charge).is_err());
    assert!(roster.revive_corpse_if(&mut enemies, h, &clear, &floor, |_| false).is_err());
    assert_eq!(roster.active_count(), 0);
    let before = corpse::resolve(&enemies, 95, h).unwrap().clone();
    let friendly = corpse::with_press(Some((95, h)), || {
        roster.revive_corpse_if(&mut enemies, corpse::pressed(95).unwrap(), &clear, &floor, |cost| {
            assert_eq!(cost, 45 * 256);
            true
        }).unwrap()
    });
    assert!(corpse::pressed(95).is_none());
    assert!(roster.revive_corpse_if(&mut enemies, h, &clear, &floor, no_charge).is_err());
    assert_eq!(corpse::handle_for(&enemies, 95, other), Some(neighbor));
    assert!(enemies.unit(chosen).is_none());
    let id = friendly & !FRIENDLY_BIT;
    let actor = roster.actors.unit(id).unwrap();
    let source = enemies.kind(kind);
    let model = roster.actors.kind(actor.kind);
    assert_eq!((&actor.monstats, &model.hd_dir, model.trans_lvl), (&before.monstats, &source.hd_dir, source.trans_lvl));
    assert_eq!((actor.pos, actor.facing, actor.components), (pos, before.facing, before.components));
    assert_eq!(actor.component_code(model, sh), before.component_code(source, sh));
    assert_ne!(actor.life_generation, before.life_generation);
    assert!(actor.live() && actor.no_xp && roster.revived_ids().contains(&friendly));
    enemies.spawn(kind, [42., 0., 44.], 0.);
    roster.tick(&mut enemies, &clear, pos, 14. / 25., false, &floor, &mut SupportFrame::default());
    let waiting = roster.actors.unit(id).unwrap();
    assert_eq!((waiting.facing, waiting.pos, waiting.mode), (before.facing, pos, Mode::Neutral));
    assert!(roster.unsummon(friendly));
    assert!(!roster.unsummon(friendly));
    roster.actors.advance(5.);
    roster.cull_retired(pos);
    assert!(roster.revived_ids().contains(&friendly));
    assert!(corpse::handle_for(&roster.actors, 95, id).is_none());
    assert_eq!(roster.actors.unit(id).unwrap().mode, Mode::Dead);
    roster.clear();
    assert!(roster.revived_ids().is_empty() && roster.actors.unit(id).is_none());
}
