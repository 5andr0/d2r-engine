use super::*;
use crate::map_player_hit::{note_tables_from, player_life, with_player};
use crate::map_units::UnitKind;

pub(crate) fn stock_holy_shield(
    av: &mut crate::map_avatar::Avatars,
    weapon: &MountedWeaponStats,
    origin: [f32; 3],
    skills: &str,
    missiles: &str,
) {
    use crate::classfx::holy_shield as shield;
    use crate::map_avatar::CastOutcome;
    use crate::map_particles::cast::advance_clock as advance;
    use crate::map_player_hit as hero;
    let target = with_units(|r| {
        let mut kind = UnitKind::blank("doomknight1", "doomknight");
        kind.corpse.hostile = true;
        kind.hp_range = [5000; 2];
        kind.velocity = 1.;
        let k = r.add_kind(kind);
        let id = r.spawn(k, [51., 0., 51.], 0.);
        LivingHandle::from(r.unit(id).unwrap())
    });
    let rank = |rank| {
        let tables =
            crate::map_monsters::damage_tables(skills, missiles, None, rank).unwrap();
        with_units(|r| r.set_damage_tables(Some(tables), D2Seed::default()));
    };
    let mana = || hero::current_player_mana().unwrap().current256;
    let cast = |av: &mut crate::map_avatar::Avatars| {
        let clip = "1hs_cast";
        let prepared =
            shield::prepare(true, clip, av.active_actor().set().duration(clip).unwrap()).unwrap();
        let result = av.cast(shield::ID, origin, origin);
        assert!(
            matches!(result, CastOutcome::Started { clip: Some(ref name) } if name == clip),
            "{result:?}"
        );
        shield::begin(prepared);
    };
    let step = |av: &mut crate::map_avatar::Avatars, dt, drawn| {
        advance(dt);
        av.set_player(origin, false, dt);
        let actor = av.active_actor();
        shield::tick(
            true,
            || drawn,
            actor.action(),
            actor.action_time().unwrap_or_default(),
        );
    };
    let strike = |av: &mut crate::map_avatar::Avatars| {
        COMBAT.lock().unwrap().as_mut().unwrap().seed = D2Seed::default();
        let hp = || with_units(|r| r.unit(target.id).unwrap().hp256);
        let before = hp();
        let mut s = NormalAttack::default();
        assert!(s.start_smite(av.active_actor_mut(), target, weapon.clone()));
        step(av, 7. / 25. + 0.0001, true);
        s.tick(Some(av.active_actor()), Some(weapon));
        step(av, 0.8, true);
        before - hp()
    };
    rank(1);
    assert_eq!(shield::smite_damage(), [0, 0]);
    assert!(
        shield::prepare(true, "1hs_cast", 1.).is_err(),
        "level-one paid pool below 35 mana"
    );
    let old_level = with_player(7, |p| std::mem::replace(&mut p.level, 24)).unwrap();
    hero::select_player_mana_class("Sorceress");
    hero::select_player_mana_class("Paladin");
    let initial = mana();
    assert_eq!(initial, 49 * 256 + 128);
    assert!(shield::prepare(false, "1hs_cast", 1.).is_err());
    assert!(shield::prepare(true, "hth_cast", 1.).is_err());
    av.set_player(origin, false, 1.);
    assert_eq!(strike(av), 358);
    cast(av);
    step(av, 0.32, true);
    assert_eq!(shield::smite_damage(), [0, 0]);
    step(av, 0.041, false);
    step(av, 0.8, true);
    assert_eq!(mana(), initial - 2 * 256);
    assert_eq!(shield::smite_damage(), [0, 0]);
    cast(av);
    step(av, 0.32, true);
    assert_eq!(mana(), initial - 2 * 256);
    step(av, 0.041, true);
    assert_eq!(mana(), initial - 37 * 256);
    assert_eq!(shield::smite_damage(), [3, 6]);
    step(av, 0.8, true);
    assert_eq!(mana(), initial - 37 * 256);
    assert_eq!(strike(av), 1433);
    step(av, 0.1, false);
    step(av, 0.1, true);
    assert_eq!(shield::smite_damage(), [3, 6]);
    step(av, 28., true);
    assert_eq!(shield::smite_damage(), [0, 0]);
    assert_eq!(strike(av), 358);
    hero::set_unlimited_cast_mana(true);
    rank(20);
    cast(av);
    step(av, 0.361, true);
    assert_eq!(shield::smite_damage(), [57, 60]);
    step(av, 0.8, true);
    rank(1);
    cast(av);
    step(av, 0.361, true);
    assert_eq!(
        shield::smite_damage(),
        [57, 60],
        "lower recast cannot replace the stronger state"
    );
    step(av, 502., true);
    assert_eq!(shield::smite_damage(), [57, 60]);
    step(av, 2., true);
    assert_eq!(shield::smite_damage(), [0, 0]);
    cast(av);
    step(av, 0.361, true);
    step(av, 29., true);
    cast(av);
    step(av, 0.361, true);
    step(av, 2., true);
    assert_eq!(
        shield::smite_damage(),
        [3, 6],
        "equal recast refreshes duration"
    );
    shield::tick(false, || false, None, 0.);
    assert_eq!(shield::smite_damage(), [0, 0]);
    with_player(7, |p| p.level = old_level);
    hero::select_player_mana_class("Sorceress");
    hero::select_player_mana_class("Paladin");
    hero::set_unlimited_cast_mana(false);
    println!(
        "Holy Shield 117: paid ordinary cast at frame 9, missing shield, expiry, recast rank/control, Smite 358 -> 1433 -> 358 Q8"
    );
}

pub(crate) fn stock_smite(
    actor: &mut PlayerActor,
    weapon: &MountedWeaponStats,
    origin: [f32; 3],
    skills: &str,
    missiles: &str,
    draw: impl FnOnce(
        Vec<crate::map_particles::castapi::EffectUnit>,
    ) -> std::sync::Arc<dyn crate::map_particles::castapi::EffectMotion>,
) {
    use crate::map_knockback::take_knockbacks;
    use crate::map_player_hit as hero;
    let mana = || hero::current_player_mana().unwrap().current256;
    let life = || hero::player_life().unwrap().life256;
    let mut cursor = 0;
    take_knockbacks(&mut cursor);
    let target = with_units(|r| {
        let mut k = UnitKind::blank("doomknight1", "doomknight");
        k.corpse.hostile = true;
        k.hp_range = [900; 2];
        k.velocity = 1.;
        let kind = r.add_kind(k);
        let id = r.spawn(kind, [51., 0., 51.], 0.);
        LivingHandle::from(r.unit(id).unwrap())
    });
    let hp = || with_units(|r| r.unit(target.id).unwrap().hp256);
    let reset = || {
        COMBAT.lock().unwrap().as_mut().unwrap().seed = D2Seed::default();
    };
    let rank = |level| {
        let tables =
            crate::map_monsters::damage_tables(skills, missiles, None, level).unwrap();
        with_units(|r| r.set_damage_tables(Some(tables), D2Seed::default()));
    };
    let tick = |s: &mut NormalAttack, actor: &mut PlayerActor, dt| {
        actor.set_player(origin, false, dt);
        s.tick(Some(actor), Some(weapon));
    };
    let mut s = NormalAttack::default();
    let old_life = life();
    let mut draw = Some(draw);
    let mut motion = None;
    for (level, expect, duration) in [(1, 358, 15), (5, 512, 35), (20, 1088, 110), (60, 2624, 250)]
    {
        rank(level);
        reset();
        let before = hp();
        let pool = mana();
        assert!(s.start_smite(actor, target, weapon.clone()));
        assert_eq!(actor.action(), Some("1hs_skill1"));
        let cue = s.take_smite_start_sound().unwrap().into_scheduled(10.);
        assert_eq!(cue, (10.24, "weapon_2hs_large_1".into()));
        assert!(s.take_smite_start_sound().is_none());
        assert!(!s.start_smite(actor, target, weapon.clone()));
        assert!(s.take_smite_start_sound().is_none());
        tick(&mut s, actor, 6. / 25.);
        assert_eq!((hp(), mana()), (before, pool));
        tick(&mut s, actor, 1. / 25. + 0.0001);
        assert_eq!(
            (hp(), mana(), life()),
            (before - expect, pool - 512, old_life)
        );
        with_units(|r| {
            assert_eq!(r.unit(target.id).unwrap().last_hit_class, Some(0x65));
            assert_eq!(r.stunned_until(target.id), Some(r.frame + duration));
        });
        assert_eq!(take_knockbacks(&mut cursor).len(), 1);
        let units = super::stun_overlay::take_units();
        if let Some(draw) = draw.take() {
            motion = Some(draw(units));
        } else {
            assert!(units.is_empty());
        }
        s.tick(Some(actor), Some(weapon));
        assert_eq!((hp(), mana()), (before - expect, pool - 512));
        actor.set_player(origin, false, 1.);
    }
    let motion = motion.unwrap();
    rank(1);
    let boss = with_units(|r| {
        let mut k = UnitKind::blank("mephisto", "mephisto");
        k.corpse.hostile = true;
        k.boss = true;
        k.velocity = 1.;
        k.hp_range = [100; 2];
        k.resist[0] = 50;
        let kind = r.add_kind(k);
        let id = r.spawn(kind, [51., 0., 51.], 0.);
        LivingHandle::from(r.unit(id).unwrap())
    });
    // With the ordinary to-hit roll this 99 always misses. SrvDo150 forces success.
    COMBAT.lock().unwrap().as_mut().unwrap().seed = D2Seed { lo: 0, hi: 99 };
    assert!(s.start_smite(actor, boss, weapon.clone()));
    tick(&mut s, actor, 7. / 25. + 0.0001);
    with_units(|r| {
        assert_eq!(r.unit(boss.id).unwrap().hp256, 100 * 256 - (358 + 99) / 2);
        assert!(!r.is_stunned(boss.id));
    });
    assert!(super::stun_overlay::take_units().is_empty());
    take_knockbacks(&mut cursor);
    actor.set_player(origin, false, 1.);
    let pool = mana();
    let before = hp();
    assert!(s.start_smite(actor, target, weapon.clone()));
    with_units(|r| r.unit_mut(target.id).unwrap().pos[0] += 30.);
    tick(&mut s, actor, 7. / 25. + 0.0001);
    assert_eq!((hp(), mana()), (before, pool));
    motion.advance_to(1.);
    assert_eq!(motion.path(1.).0, [30., 0., 0.]);
    actor.set_player(origin, false, 1.);
    with_units(|r| r.unit_mut(target.id).unwrap().pos[0] -= 30.);
    assert!(s.start_smite(actor, target, weapon.clone()));
    s.cancel_deselected_skill(Some(("pal".into(), 96)));
    assert_eq!(
        s.take_smite_start_sound().unwrap().into_scheduled(20.),
        (20.24, "weapon_2hs_large_1".into())
    );
    assert!(s.take_smite_start_sound().is_none());
    tick(&mut s, actor, 7. / 25. + 0.0001);
    assert_eq!((hp(), mana()), (before, pool));
    actor.set_player(origin, false, 1.);
    // AttackNoMana selects the ordinary sword action. It cannot emit Smite sound or KB.
    assert!(hero::spend_player_mana(pool).unwrap().2);
    assert!(s.start_smite(actor, target, weapon.clone()));
    assert_eq!(actor.action(), Some(CLIP));
    assert!(s.take_smite_start_sound().is_none());
    tick(&mut s, actor, 7. / 25. + 0.0001);
    assert!(take_knockbacks(&mut cursor).is_empty());
    assert_eq!(mana(), 0);
    hero::restore_player_mana(pool);
    with_units(|r| r.frame = r.stunned_until(target.id).unwrap());
    motion.advance_to(1.2);
    assert_eq!(motion.end_s(), Some(1.2));
    assert!(super::stun_overlay::take_units().is_empty());
    actor.set_player(origin, false, 1.);
    assert!(s.start_smite(actor, target, weapon.clone()));
    tick(&mut s, actor, 7. / 25. + 0.0001);
    let mut units = super::stun_overlay::take_units();
    assert_eq!(units.len(), 1);
    let replaced = units.pop().unwrap().motion;
    with_units(|r| r.unit_mut(target.id).unwrap().life_generation += 1);
    replaced.advance_to(0.1);
    assert_eq!(replaced.end_s(), Some(0.1));
    assert!(super::stun_overlay::take_units().is_empty());
    let next = with_units(|r| LivingHandle::from(r.unit(target.id).unwrap()));
    actor.set_player(origin, false, 1.);
    assert!(!s.start_smite(actor, target, weapon.clone()));
    assert!(s.start_smite(actor, next, weapon.clone()));
    tick(&mut s, actor, 7. / 25. + 0.0001);
    let killed = super::stun_overlay::take_units().pop().unwrap().motion;
    with_units(|r| r.damage(next.id, 2000, "Attack", None));
    killed.advance_to(0.2);
    assert_eq!(killed.end_s(), Some(0.2));
    assert!(super::stun_overlay::take_units().is_empty());
    println!(
        "Smite 97: 4 installed ranks, fixed hit class, shield contact, stun/refresh, original overlay, knockback, two mana, low-mana sword fallback and retirement passed"
    );
}

/// Runs in the same installed-actor batch as basic Attack and Might.
pub(crate) fn stock_sacrifice(
    actor: &mut PlayerActor,
    weapon: &MountedWeaponStats,
    target: LivingHandle,
    origin: [f32; 3],
    skills: &str,
    missiles: &str,
    read: Read,
) {
    note_tables_from(read);
    let prior_life = with_player(7, |p| p.life256).unwrap();
    let set_life = |hp| with_player(7, |p| p.life256 = hp).unwrap();
    let life = || player_life().unwrap().life256;
    let hp = |t: LivingHandle| with_units(|r| r.unit(t.id).unwrap().hp256);
    let set_target = |t: LivingHandle, hp: i32, resist| {
        with_units(|r| {
            let u = r.unit_mut(t.id).unwrap();
            u.hp = hp >> 8;
            u.hp256 = hp;
            u.resist_add[0] = resist;
        })
    };
    let seed =
        |first| COMBAT.lock().unwrap().as_mut().unwrap().seed = D2Seed { lo: 0, hi: first };
    let mut attack = NormalAttack::default();
    let release = |attack: &mut NormalAttack, actor: &mut PlayerActor| {
        assert!(attack.take_smite_start_sound().is_none());
        let cue = attack.take_sacrifice_start_sound().unwrap().into_scheduled(10.);
        assert_eq!(cue, (10.24, "paladin_sacrifice".into()));
        assert!(attack.take_sacrifice_start_sound().is_none());
        actor.set_player(origin, false, 7. / 25. + 0.0001);
        attack.tick(Some(actor), Some(weapon));
        assert!(!attack.pending());
        actor.set_player(origin, false, 1.);
    };
    super::super::select_aura(None);
    let position = with_units(|r| r.unit(target.id).unwrap().pos);
    let gate = |p: [f32; 3]| [p[0]-0.25, p[2]-0.25, p[0]+0.25, p[2]+0.25];
    assert_ne!([origin[0], origin[2]], [position[0], position[2]]);
    with_units(|r| r.corpse_towns.push(gate(origin)));
    assert_eq!(sacrifice_approach(target, origin, weapon), Some(([position[0], position[2]], false)));
    assert!(!attack.start_sacrifice(actor, target, weapon.clone()));
    with_units(|r| { r.corpse_towns.pop(); r.corpse_towns.push(gate(position)); });
    assert!(sacrifice_approach(target, origin, weapon).is_none());
    with_units(|r| r.corpse_towns.pop());
    for (rank, ed, ar, pct) in [
        (1, 180, 20, 8),
        (2, 195, 27, 8),
        (3, 210, 34, 7),
        (18, 435, 139, 2),
        (20, 465, 153, 2),
        (21, 480, 160, 1),
        (60, 1065, 433, 1),
    ] {
        let combat = COMBAT.lock().unwrap();
        let rules = combat.as_ref().unwrap().sacrifice.as_ref().unwrap();
        assert_eq!(rules.bonuses(rank, 0, 0), (ed, ar, pct));
        assert_eq!(rules.bonuses(rank, 2, 3), (ed + 45, ar, pct));
        drop(combat);
        let tables =
            crate::map_monsters::damage_tables(skills, missiles, None, rank).unwrap();
        with_units(|r| r.set_damage_tables(Some(tables), D2Seed::default()));
        seed(0);
        let before = 200 * 256;
        set_target(target, before, 0);
        set_life(10000);
        assert!(attack.start_sacrifice(actor, target, weapon.clone()));
        assert_eq!(actor.action(), Some(CLIP));
        assert!(!attack.start_sacrifice(actor, target, weapon.clone()));
        actor.set_player(origin, false, 6. / 25.);
        attack.tick(Some(actor), Some(weapon));
        assert_eq!((hp(target), life()), (before, 10000));
        actor.set_player(origin, false, 1. / 25. + 0.0001);
        attack.tick(Some(actor), Some(weapon));
        let raw = 512 + 512 * (25 + ed) / 100;
        assert_eq!(
            (hp(target), life()),
            (before - raw, 10000 - raw * pct / 100)
        );
        attack.tick(Some(actor), Some(weapon));
        assert_eq!(
            (hp(target), life()),
            (before - raw, 10000 - raw * pct / 100)
        );
        actor.set_player(origin, false, 1.);
    }
    let tables = crate::map_monsters::damage_tables(skills, missiles, None, 1).unwrap();
    with_units(|r| r.set_damage_tables(Some(tables), D2Seed::default()));
    let before = 200 * 256;
    let raw = 1561; // 2 * 256 + (2 * 256 * (180 + 25)) / 100
    let debit = raw * 8 / 100;
    for (roll, resist, starting, expected_cost, dealt) in [
        (99, 0, 10000, 0, 0),
        (0, 100, 10000, 0, 0),
        (0, 50, 10000, (raw / 2) * 8 / 100, raw / 2),
        (0, 0, 256 + debit, debit, raw),
        (0, 0, 255 + debit, 255 + debit, 0),
    ] {
        set_target(target, before, resist);
        set_life(starting);
        seed(roll);
        assert!(attack.start_sacrifice(actor, target, weapon.clone()));
        release(&mut attack, actor);
        assert_eq!(
            (life(), hp(target)),
            (starting - expected_cost, before - dealt)
        );
    }
    assert!(!attack.start_sacrifice(actor, target, weapon.clone()));
    assert!(!attack.start(actor, target, weapon.clone()));
    set_life(10000);
    // A confirmed accuracy roll against a successful original defender block.
    let blocker = with_units(|reg| {
        let mut k = UnitKind::blank("mephisto", "mephisto");
        k.corpse.hostile = true;
        k.hp_range = [200; 2];
        let k = reg.add_kind(k);
        loop {
            let id = reg.spawn(k, [51., 0., 51.], 0.);
            if D2Seed::for_unit(0, id).roll_limited(100) < 20 {
                break LivingHandle::from(reg.unit(id).unwrap());
            }
        }
    });
    seed(0);
    assert!(attack.start_sacrifice(actor, blocker, weapon.clone()));
    release(&mut attack, actor);
    assert_eq!((life(), hp(blocker)), (10000, before));
    // A rejected, interrupted, or stale target cannot charge the pool.
    set_target(target, before, 0);
    seed(0);
    assert!(attack.start_sacrifice(actor, target, weapon.clone()));
    attack.cancel_deselected_skill(Some(("pal".into(), 98)));
    release(&mut attack, actor);
    assert_eq!((life(), hp(target)), (10000, before));
    seed(0);
    assert!(attack.start_sacrifice(actor, target, weapon.clone()));
    with_units(|r| r.unit_mut(target.id).unwrap().life_generation += 1);
    release(&mut attack, actor);
    assert_eq!((life(), hp(target)), (10000, before));
    assert!(!attack.start_sacrifice(actor, target, weapon.clone()));
    let target = with_units(|r| LivingHandle::from(r.unit(target.id).unwrap()));
    seed(0);
    assert!(attack.start_sacrifice(actor, target, weapon.clone()));
    with_units(|r| r.unit_mut(target.id).unwrap().pos = [90., 0., 90.]);
    release(&mut attack, actor);
    assert_eq!((life(), hp(target)), (10000 - debit, before));
    assert!(!attack.start_sacrifice(actor, target, weapon.clone()));
    with_units(|r| r.unit_mut(target.id).unwrap().pos = [51., 0., 51.]);
    set_life(10000);
    seed(0);
    assert!(attack.start_sacrifice(actor, target, weapon.clone()));
    set_target(target, 513, 100); // live HP cap at release; resistance belongs to the stored strike.
    release(&mut attack, actor);
    assert_eq!((life(), hp(target)), (10000 - 513 * 8 / 100, 0));
    set_life(prior_life);
    println!(
        "Sacrifice: 7 installed ranks, mounted Attack1, press/contact, miss, block, immunity, fractional resistance/cap, lethal boundary, target/selection retirement passed"
    );
}
pub(crate) fn stock_conversion(actor: &mut PlayerActor, weapon: &MountedWeaponStats, origin: [f32;3], read: Read) -> (
    std::sync::Arc<dyn crate::map_particles::castapi::EffectMotion>, crate::map_particles::castapi::EffectUnit
) {
    use crate::{map_player_hit as player, map_units::{UnitKind, DamageTables}};
    player::restore_player_mana(i32::MAX);
    player::with_player(0, |p| p.life256 = p.max256);
    let table = |name| String::from_utf8(read(&format!("data/global/excel/{name}.txt")).unwrap()).unwrap();
    let matches = |row: &Row, fields: &[(&str, &str)]| {
        fields.iter().all(|&(key, value)| row.get(key).is_some_and(|entry| entry == value))
    };
    let states = tsv_rows(table("states").as_bytes());
    assert!(states.iter().any(|row| matches(row, &[
        ("state", "conversion"), ("*ID", "53"), ("onsound", "paladin_conversion"),
    ])));
    let sounds = tsv_rows(table("sounds").as_bytes());
    assert!(sounds.iter().any(|row| matches(row, &[("Sound", "paladin_conversion"), ("Redirect", "paladin_conversion_hd")])));
    assert!(sounds.iter().any(|row| matches(row, &[
        ("Sound", "paladin_conversion_hd"), ("Channel", "sfx/player-skills_hd"), ("Tracking", "1"), ("Is2D", "0"),
    ])));
    let k = crate::map_monsters::kind_from_tables(UnitKind::blank("quillrat1","quillrat"), &table("monstats"), &table("monstats2")).0;
    let target = with_units(|reg| {
        reg.set_damage_tables(Some(DamageTables { level:20, ..Default::default() }), D2Seed::default());
        let idx = reg.add_kind(k);
        let id = reg.spawn(idx, [origin[0]+2.,origin[1],origin[2]], 0.);
        let u = reg.unit_mut(id).unwrap();
        u.hp_max=1000; u.hp=1000; u.hp256=1000*256;
        LivingHandle::from(&*u)
    });
    let mut attack = NormalAttack::default();
    let take_conversion_sounds = || crate::classfx::ring_presentation::take_state_sounds()
        .into_iter().filter(|(skill, ..)| *skill == 116).collect::<Vec<_>>();
    assert!(take_conversion_sounds().is_empty());
    // Force only the application roll to fail after admitting a real, equipped attack.
    actor.set_player(origin, false, 2.);
    let mana_before = player::current_player_mana().unwrap().current256;
    assert!(attack.start_left_conversion(actor, target, weapon.clone()));
    let fail = (1..=128).map(|attempt| D2Seed::for_unit(116, attempt))
        .find(|seed| { let mut roll = *seed; roll.roll_limited(100) >= 90 }).unwrap();
    COMBAT.lock().unwrap().as_mut().unwrap().seed = fail;
    let contact = COMBAT.lock().unwrap().as_ref().unwrap().contact_s + 0.0001;
    actor.set_player(origin, false, contact);
    attack.tick(Some(actor), Some(weapon));
    assert!(!attack.pending());
    assert_eq!(mana_before - player::current_player_mana().unwrap().current256, 4 * 256);
    assert!(with_units(|reg| !reg.unit(target.id).unwrap().converted()));
    assert!(take_conversion_sounds().is_empty(), "failed application played Conversion");
    let mut converted = false;
    let mut fx = None;
    assert_eq!(crate::classfx::select_aura(Some(98)),Some(98));
    let contact_pos = [origin[0] + 2.25, origin[1], origin[2]];
    for attempt in 1..=12 {
        COMBAT.lock().unwrap().as_mut().unwrap().seed = D2Seed::for_unit(116,attempt);
        actor.set_player(origin,false,2.);
        player::restore_player_mana(i32::MAX);
        let pre = player::current_player_mana().unwrap().current256;
        assert!(COMBAT.lock().unwrap().as_ref().unwrap().conversion.is_some(),"installed St32/Do79 rules");
        assert!(actor.set().duration(CLIP).is_ok(),"Paladin starter 1hs clip");
        assert!(attack.start_left_conversion(actor,target,weapon.clone()), "eligible Quill Rat under an equipped Paladin at {:?}, action {:?}",actor.at(),actor.action());
        assert_eq!(actor.action(),Some("1hs_attack1"));
        assert!(take_conversion_sounds().is_empty(), "Conversion played before its contact");
        with_units(|reg| reg.unit_mut(target.id).unwrap().pos = contact_pos);
        actor.set_player(origin,false,COMBAT.lock().unwrap().as_ref().unwrap().contact_s+0.0001);
        attack.tick(Some(actor),Some(weapon));
        assert!(!attack.pending());
        assert_eq!(pre - player::current_player_mana().unwrap().current256, 4*256);
        let cues = take_conversion_sounds();
        if with_units(|r| r.unit(target.id).unwrap().converted()) {
            assert_eq!(cues, [(116, target.id, contact_pos, "paladin_conversion")]);
            assert!(with_units(|r| resolve_living(r,target).is_none()));
            let mut units = super::stun_overlay::take_units();
            let i = units.iter().position(|u| u.label=="Conversion target").unwrap();
            let u = units.swap_remove(i);
            assert!(u.program.ends_with("FX_ConversionAura_Overlay.particles") || u.program.to_lowercase().contains("fx_conversionaura_overlay"));
            assert!(!u.hide_at_end);
            fx=Some((u.motion.clone(),u));
            converted=true;
            break;
        }
        assert!(cues.is_empty(), "failed application played Conversion");
    }
    assert!(converted);
    actor.set_player(origin, false, 2.);
    assert!(!attack.start_left_conversion(actor, target, weapon.clone()), "allied target must reject another attack");
    assert!(take_conversion_sounds().is_empty());
    println!("Conversion 116: failed roll silent, successful contact queued one positional onsound, allied target rejected");
    let out=fx.unwrap();
    let mut roster=crate::map_cows::companions::Roster::new(vec![], 116);
    roster.load_might(table("skills").as_bytes(),table("monstats").as_bytes(),table("monstats2").as_bytes());
    assert_eq!(crate::classfx::selected_aura(),98);
    with_units(|r| {
        roster.tick(r,&collision().unwrap(),origin,0.001,false,&|_,_| Some(0.),&mut Default::default());
        assert_eq!(r.unit(target.id).unwrap().converted_might(r.frame),230);
        assert!(!r.companion_enemy(r.unit(target.id).unwrap()));
        let original=r.unit(target.id).unwrap().pos;
        r.unit_mut(target.id).unwrap().pos[0]=original[0]+3.;
    });
    out.0.advance_to(0.04);
    assert_eq!(out.0.path(0.04).0[0],3.);
    crate::classfx::select_aura(None);
    out
}
