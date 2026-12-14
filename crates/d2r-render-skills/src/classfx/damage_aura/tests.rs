use super::*;
use crate::{
    map_monsters as monsters, map_player_hit as player,
    map_units::{D2Seed, UnitKind, UnitMode, apply_resist, roll_damage256},
};
use d2r_game::walkability::CollisionGrid;

/// Both tests drive the shared aura states and the global unit frame.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[test]
#[ignore = "requires installed Paladin and monster tables"]
fn holy_shock_installed_server_pulse_receivers_and_selection() {
    let _serial = serial();
    let files = d2r_assets::gamefiles::require();
    let read = |p: &str| files.read(p).map_err(|e| e.to_string());
    let excel = |name| String::from_utf8_lossy(&read(&format!("data/global/excel/{name}.txt")).unwrap()).into_owned();
    let (skills, missiles, monsters, ext) = (excel("skills"), excel("missiles"), excel("monstats"), excel("monstats2"));
    let skill = crate::classfx::tsv_rows(skills.as_bytes())
        .into_iter()
        .find(|r| int(r, "*Id") == Some(118))
        .unwrap();

    // Installed row: 2 s clock, lightning channel, Do66 hit class 0x40 | 0x0d, soft hit.
    let rules = Rules::read(&SPECS[1], &skill).unwrap();
    assert_eq!((rules.period, rules.channel, rules.hit_class, rules.recover), (50, 3, 0x4d, false));
    assert_eq!((rules.first(0), rules.first(1), rules.first(50), rules.first(51)), (1, 51, 51, 101));
    // A changed row is refused instead of being guessed.
    for (key, value) in [
        ("ResultFlags", "16393"),               // knockback
        ("aurafilter", "59270"),                // Sanctuary's undead-only, boss-ignoring filter
        ("EType", "mag"),
        ("mana", "1"),
        ("srvdofunc", "65"),
        ("EDmgSymPerCalc", "skill('Resist Lightning'.blvl)*par8"),
    ] {
        let mut row = skill.clone();
        row.insert(key.into(), value.into());
        assert!(Rules::read(&SPECS[1], &row).is_err(), "{key} {value}");
    }
    let mut row = skill.clone();
    row.insert("HitClass".into(), "157".into());
    assert_eq!(Rules::read(&SPECS[1], &row).unwrap().hit_class, 157);

    let mut tables = monsters::damage_tables(&skills, &missiles, None, 1).unwrap();
    let src = tables.skill("Holy Shock").unwrap();
    assert_eq!((src.params[0], src.params[1], src.params[5]), (6, 1, 100));
    for (rank, range) in [(1, [1, 10]), (9, [1, 60]), (20, [1, 156])] {
        assert_eq!(src.elem_range256(rank), range.map(|v| v * 256));
        // Practice: no hard synergy ranks, the table range unchanged.
        assert_eq!(rules.range256(src, rank, HardRanks::PRACTICE), range.map(|v| v * 256));
    }
    // Synergies: both named skills are installed Paladin rows; Param8 per Resist Lightning, Param7 per Salvation.
    for name in ["Resist Lightning", "Salvation"] {
        let row = crate::classfx::tsv_rows(skills.as_bytes()).into_iter().find(|r| r.get("skill").map(String::as_str) == Some(name));
        assert_eq!(row.and_then(|r| r.get("charclass").cloned()).as_deref(), Some("pal"), "{name}");
    }
    assert_eq!(rules.synergy, [12, 4]);
    assert_eq!((src.e_min, src.e_min_lev[0], src.hit_shift), (1, 0, 8));
    let hard = |resist_lightning, salvation| HardRanks { resist: resist_lightning, salvation };
    for (rank, ranks, range) in [
        (1, hard(1, 0), [256, 2560 + 2560 * 12 / 100]),
        (9, hard(0, 5), [256, 15360 + 15360 * 20 / 100]),
        (20, hard(20, 20), [256, 39936 + 39936 * 320 / 100]),
        (20, hard(0, 0), [256, 39936]),
    ] {
        // The minimum 256 is not above 256 and EMinLev1 is 0: only the maximum takes the percent.
        assert_eq!(rules.range256(src, rank, ranks), range, "rank {rank} {ranks:?}");
    }
    // The minimum gate: EMinLev1 set, or a shifted minimum above 256.
    let mut gated = src.clone();
    gated.e_min_lev[0] = 1;
    assert_eq!(rules.range256(&gated, 1, hard(1, 0))[0], 256 + 256 * 12 / 100);
    gated.e_min_lev[0] = 0;
    gated.e_min = 2;
    assert_eq!(rules.range256(&gated, 1, hard(1, 0))[0], 512 + 512 * 12 / 100);
    let mut reg = UnitRegistry::new();
    let seed = D2Seed::for_unit(3118, 0);
    let rolled = roll_damage256(&mut seed.clone(), src.elem_range256(1));
    assert!(rolled > 0);
    reg.set_damage_tables(Some(tables.clone()), seed);
    let mut kind = |id| {
        let (mut k, _) = monsters::kind_from_tables(UnitKind::blank(id, id), &monsters, &ext);
        monsters::apply_resist_tables(&mut k, &monsters);
        reg.add_kind(k)
    };
    let demon = kind("fallen1");
    let undead = kind("skeleton1");
    let boss = kind("radament");
    let friendly = kind("necroskeleton");
    assert!(!reg.kind(friendly).corpse.hostile && reg.kind(demon).corpse.hostile && reg.kind(boss).boss);
    let (owner, full) = ([41., 0., 41.], 1000 * 256);
    let mut spawn = |k, dx, dz| {
        let id = reg.spawn(k, [owner[0] + 2. * dx as f32, 0., owner[2] + 2. * dz as f32], 0.);
        let u = reg.unit_mut(id).unwrap();
        u.hp_max = 1000;
        u.hp = 1000;
        u.hp256 = full;
        id
    };
    let near = spawn(demon, 2, 1);
    let skeleton = spawn(undead, 1, 1);
    let edge = spawn(demon, 3, 4);
    let middle = spawn(demon, 3, 0);
    let chief = spawn(boss, 1, 0);
    let resisted = spawn(demon, 2, 1);
    let immune = spawn(demon, 2, 1);
    let lethal = spawn(demon, 2, 1);
    let fragile = spawn(demon, 2, 1);
    let excluded = [
        spawn(demon, 5, 4),     // outside rank one (41 > 36), inside rank twenty
        spawn(friendly, 1, 0),
        spawn(demon, 0, 3),     // behind the missile barrier
        spawn(demon, -3, 0),    // in town
        spawn(demon, 1, 0),     // held draw
        spawn(demon, 1, 0),     // dead
    ];
    reg.unit_mut(resisted).unwrap().resist_add[3] = 50;
    reg.unit_mut(immune).unwrap().resist_add[3] = 100;
    let u = reg.unit_mut(lethal).unwrap();
    u.hp256 = 256;
    u.hp = 1;
    // Sanctuary's recovery case: a large share of a small life still gets no get-hit from a soft hit.
    let u = reg.unit_mut(fragile).unwrap();
    u.hp_max = 24;
    u.hp = 24;
    u.hp256 = 24 * 256;
    reg.unit_mut(excluded[4]).unwrap().draw_held = true;
    reg.set_mode(excluded[5], UnitMode::Dead);
    reg.corpse_towns.push([34., 40., 36., 42.]);
    let mut grid = CollisionGrid { width: 64, height: 64, flags: vec![0; 4096], known: vec![1; 4096], sha256: String::new() };
    grid.flags[22 * 64 + 20] = nav::mask::MISSILE_BARRIER;
    player::note_tables_from(&read);
    player::select_player_mana_class("Paladin");
    player::with_player(3118, |_| ()).unwrap();
    let mana = || player::current_player_mana().unwrap().current256;
    let start_mana = mana();
    let mut state = State { rules: Some(rules), ..Default::default() };
    let advance = |s: &mut State, r: &mut UnitRegistry, frame, alive| {
        r.frame = frame;
        s.advance(r, &grid, owner, alive)
    };
    let hp = |r: &UnitRegistry, id| r.unit(id).unwrap().hp256;
    let resist = |r: &UnitRegistry, id| r.effective_resist(r.unit(id).unwrap())[3];
    let soft_before = reg.soft_hits;

    state.select(true, 5);
    assert_eq!(advance(&mut state, &mut reg, 50, true), 0);
    state.select(true, 50); // repeated UI selection keeps the clock
    crate::map_cows::companions::death_fx::reset();
    assert_eq!(advance(&mut state, &mut reg, 51, true), 9);
    // The lethal packet and every soft-hit survivor (the immune one too: a zero-damage admitted soft
    // hit still sends the classic room refresh) queue the selector's 0x40 overlay, `lightning` (overlay.txt 1).
    // The queue is process-wide: parallel Thorns / Holy Fire tests add their own ids (21, 81).
    let queued: Vec<u32> = crate::map_cows::companions::death_fx::pending_ids().into_iter().filter(|&x| x == 1).collect();
    eprintln!("softhit queued victim overlays {queued:?}");
    assert_eq!(queued, if super::softhit_overlay_on() { vec![1; 9] } else { vec![1] });
    crate::map_cows::companions::death_fx::reset();
    let close = 2 * rolled; // squared distance at most five: the full Param6 bonus
    // The recipient curve is the one qualified against the native adjuster in the Sanctuary test.
    let (mid, far) = (aura_proximity_damage(rolled, 6, 9, 1.), aura_proximity_damage(rolled, 6, 25, 1.));
    assert!(close > mid && mid > far && far > rolled);
    assert_eq!(full - hp(&reg, near), apply_resist(close, resist(&reg, near)));
    assert_eq!(full - hp(&reg, skeleton), apply_resist(close, resist(&reg, skeleton)));
    assert_eq!(full - hp(&reg, chief), apply_resist(close, resist(&reg, chief)));
    assert_eq!(full - hp(&reg, middle), apply_resist(mid, resist(&reg, middle)));
    assert_eq!(full - hp(&reg, edge), apply_resist(far, resist(&reg, edge)));
    assert_eq!(full - hp(&reg, resisted), apply_resist(close, resist(&reg, resisted)));
    assert_eq!((hp(&reg, immune), hp(&reg, lethal)), (full, 0));
    assert_eq!(reg.unit(lethal).unwrap().last_hit_class, Some(0x4d));
    for id in [near, skeleton, chief, middle, edge, resisted, immune, fragile] {
        let u = reg.unit(id).unwrap();
        assert_eq!((u.last_hit_class, u.mode == UnitMode::GetHit), (Some(0x4d), false), "unit {id}");
    }
    assert!(hp(&reg, fragile) < 24 * 256);
    assert_eq!(reg.soft_hits - soft_before, 8); // every survivor; the lethal packet kills
    assert!(excluded.iter().all(|&id| hp(&reg, id) == full));
    assert_eq!(mana(), start_mana);
    let u = reg.unit_mut(fragile).unwrap();
    (u.hp_max, u.hp, u.hp256) = (1000, 1000, full);

    // One packet per 50-frame period, on the frames after the multiples.
    assert_eq!(advance(&mut state, &mut reg, 51, true), 0);
    assert_eq!(advance(&mut state, &mut reg, 100, true), 0);
    let hp100 = hp(&reg, near);
    assert_eq!(advance(&mut state, &mut reg, 101, true), 8);
    assert!(hp(&reg, near) < hp100);
    state.select(false, 101);
    assert_eq!(advance(&mut state, &mut reg, 151, true), 0);

    // Rank twenty reaches radius 25; town owner and a dead player skip the packet.
    tables.level = 20;
    reg.set_damage_tables(Some(tables), seed);
    state.select(true, 157);
    assert_eq!(advance(&mut state, &mut reg, 200, true), 0);
    let before = hp(&reg, excluded[0]);
    assert_eq!(advance(&mut state, &mut reg, 201, true), 9);
    assert!(hp(&reg, excluded[0]) < before);
    let hp201 = hp(&reg, near);
    reg.corpse_towns.push([40., 40., 42., 42.]);
    assert_eq!(advance(&mut state, &mut reg, 251, true), 0);
    reg.corpse_towns.pop();
    assert_eq!(advance(&mut state, &mut reg, 301, false), 0);
    assert_eq!(hp(&reg, near), hp201);
    // A rewound game frame restarts the clock from the new frame.
    assert_eq!(advance(&mut state, &mut reg, 10, true), 0);
    assert_eq!(advance(&mut state, &mut reg, 50, true), 0);
    assert_eq!(advance(&mut state, &mut reg, 51, true), 9);
    state.select(false, 51);

    // A packet rolled from the synergy range, on the same recipient curve.
    let ranks = hard(20, 20);
    let tables20 = reg.damage_tables().cloned().unwrap();
    let seed20 = D2Seed::for_unit(3118, 20);
    let synergy_roll = roll_damage256(&mut seed20.clone(), state.rules.as_ref().unwrap().range256(src_of(&tables20), 20, ranks));
    // One roll of the seed over the wider range (a modular roll, not ordered against the plain range's roll).
    assert!((256..=167_731).contains(&synergy_roll));
    reg.set_damage_tables(Some(tables20), seed20);
    let u = reg.unit_mut(near).unwrap();
    (u.hp_max, u.hp, u.hp256) = (100_000, 100_000, 100_000 * 256);
    assert!(state.rules.as_ref().unwrap().apply(&mut reg, &grid, owner, ranks) > 0);
    assert_eq!(100_000 * 256 - hp(&reg, near), apply_resist(2 * synergy_roll, resist(&reg, near)));

    // The ordinary monster frame runs the installed pulse of the selected aura.
    reg.frame = 300;
    let near_hp = hp(&reg, near);
    install(&read, &skill);
    assert!(installed(HOLY_SHOCK));
    assert_eq!(STATES[1].lock().unwrap().hard, HardRanks::PRACTICE);
    select(None);
    let previous_frame = with_units(|r| std::mem::replace(&mut r.frame, 300));
    select(Some(HOLY_SHOCK));
    let mut sim = monsters::MonsterSim::with_kind(demon, 3118, Default::default());
    sim.rules.max_alive = 0;
    sim.tick_on(
        &mut reg,
        &grid,
        &monsters::Frame { player: owner, walking: false, dt: 0.041, floor: &|_, _| Some(0.), hidden: &|_| false },
    );
    assert_eq!(reg.frame, 301);
    assert!(hp(&reg, near) < near_hp);
    assert_ne!(reg.unit(near).unwrap().mode, UnitMode::GetHit);
    select(None);
    with_units(|r| r.frame = previous_frame);
}

fn src_of(tables: &crate::map_units::DamageTables) -> &SkillDamageRow {
    tables.skill("Holy Shock").unwrap()
}

#[test]
#[ignore = "requires installed Paladin and monster tables"]
fn holy_fire_installed_server_pulse_caster_stats_and_selection() {
    let _serial = serial();
    let files = d2r_assets::gamefiles::require();
    let read = |p: &str| files.read(p).map_err(|e| e.to_string());
    let excel = |name| String::from_utf8_lossy(&read(&format!("data/global/excel/{name}.txt")).unwrap()).into_owned();
    let (skills, missiles, monsters, ext) = (excel("skills"), excel("missiles"), excel("monstats"), excel("monstats2"));
    let rows = crate::classfx::tsv_rows(skills.as_bytes());
    let row = |id| rows.iter().find(|r| int(r, "*Id") == Some(id)).unwrap().clone();
    let (fire, shock) = (row(102), row(118));

    // Installed row 102: the same Do66 clock as Holy Shock on the fire channel, hit class 0x20 | 0x0d.
    let rules = Rules::read(&SPECS[0], &fire).unwrap();
    assert_eq!((rules.period, rules.channel, rules.hit_class, rules.recover), (50, 2, 0x2d, false));
    assert_eq!(rules.synergy, [21, 10]);
    assert_eq!(rules.caster, Some([StatCalc::Endpoint(0, 6), StatCalc::Endpoint(1, 6)]));
    assert!(Rules::read(&SPECS[0], &shock).is_err() && Rules::read(&SPECS[1], &fire).is_err());
    assert!(Rules::read(&SPECS[1], &shock).unwrap().caster.is_none());
    for (key, value) in [
        ("EType", "ltng"),
        ("EDmgSymPerCalc", "skill('Resist Fire'.blvl)*par8"),
        ("passivestat1", "lightmindam"),
        ("passivecalc1", "enms*par5/128"),
        ("passivecalc2", "exms*par9/256"),
        ("passivestat3", "fireresist"),
        ("aurafilter", "59270"),
        ("ResultFlags", "16393"),
        ("lvlmana", "1"),
    ] {
        let mut changed = fire.clone();
        changed.insert(key.into(), value.into());
        assert!(Rules::read(&SPECS[0], &changed).is_err(), "{key} {value}");
    }
    let mut changed = fire.clone();
    changed.insert("HitClass".into(), "45".into());
    assert_eq!(Rules::read(&SPECS[0], &changed).unwrap().hit_class, 45);

    let mut tables = monsters::damage_tables(&skills, &missiles, None, 1).unwrap();
    let src = tables.skill("Holy Fire").unwrap().clone();
    assert_eq!((src.params[0], src.params[1], src.params[5]), (6, 1, 100));
    assert_eq!((src.e_min, src.e_min_lev[0], src.e_max, src.hit_shift), (2, 1, 6, 7));
    let hard = |resist, salvation| HardRanks { resist, salvation };
    for (rank, range, caster) in [
        (1, [256, 768], [6, 18]),
        (9, [1664, 3200], [39, 75]),
        (20, [8320, 11264], [195, 264]),
    ] {
        assert_eq!(src.elem_range256(rank), range, "rank {rank}");
        assert_eq!(rules.range256(&src, rank, HardRanks::PRACTICE), range, "rank {rank}");
        // firemindam / firemaxdam = endpoint * Param5 / 256 whole points, rolled << 8 by the attack.
        assert_eq!(rules.caster_range256(&src, rank, HardRanks::PRACTICE), Some(caster.map(|v| v << 8)), "rank {rank}");
    }
    assert_eq!(rules.caster_range256(&src, 0, HardRanks::PRACTICE), None);
    // EMinLev1 is 1: unlike Holy Shock, the minimum takes the synergy too.
    assert_eq!(rules.range256(&src, 1, hard(1, 0)), [256 + 256 * 21 / 100, 768 + 768 * 21 / 100]);
    assert_eq!(rules.range256(&src, 20, hard(20, 20)), [8320 + 8320 * 620 / 100, 11264 + 11264 * 620 / 100]);
    assert_eq!(rules.caster_range256(&src, 1, hard(1, 0)), Some([(309 * 6 / 256) << 8, (929 * 6 / 256) << 8]));

    let mut reg = UnitRegistry::new();
    let seed = D2Seed::for_unit(3102, 0);
    let rolled = roll_damage256(&mut seed.clone(), src.elem_range256(1));
    assert!(rolled >= 256);
    reg.set_damage_tables(Some(tables.clone()), seed);
    let mut kind = |id| {
        let (mut k, _) = monsters::kind_from_tables(UnitKind::blank(id, id), &monsters, &ext);
        monsters::apply_resist_tables(&mut k, &monsters);
        reg.add_kind(k)
    };
    let demon = kind("fallen1");
    let boss = kind("radament");
    let friendly = kind("necroskeleton");
    let (owner, full) = ([41., 0., 41.], 1000 * 256);
    let mut spawn = |k, dx, dz| {
        let id = reg.spawn(k, [owner[0] + 2. * dx as f32, 0., owner[2] + 2. * dz as f32], 0.);
        let u = reg.unit_mut(id).unwrap();
        (u.hp_max, u.hp, u.hp256) = (1000, 1000, full);
        id
    };
    let near = spawn(demon, 2, 1);
    let chief = spawn(boss, 1, 0);
    let resisted = spawn(demon, 2, 1);
    let immune = spawn(demon, 2, 1);
    let lethal = spawn(demon, 2, 1);
    let excluded = [spawn(friendly, 1, 0), spawn(demon, 5, 4), spawn(demon, -3, 0)];
    reg.unit_mut(resisted).unwrap().resist_add[2] = 50;
    reg.unit_mut(immune).unwrap().resist_add[2] = 100;
    let u = reg.unit_mut(lethal).unwrap();
    (u.hp, u.hp256) = (1, 256);
    reg.corpse_towns.push([34., 40., 36., 42.]);
    let grid = CollisionGrid { width: 64, height: 64, flags: vec![0; 4096], known: vec![1; 4096], sha256: String::new() };
    player::note_tables_from(&read);
    player::select_player_mana_class("Paladin");
    player::with_player(3102, |_| ()).unwrap();
    let mana = || player::current_player_mana().unwrap().current256;
    let start_mana = mana();
    let hp = |r: &UnitRegistry, id| r.unit(id).unwrap().hp256;
    let resist = |r: &UnitRegistry, id| r.effective_resist(r.unit(id).unwrap())[2];
    let mut state = State { rules: Some(rules), ..Default::default() };
    let advance = |s: &mut State, r: &mut UnitRegistry, frame, alive| {
        r.frame = frame;
        s.advance(r, &grid, owner, alive)
    };
    let caster = |s: &State, r: &mut UnitRegistry, frame| {
        r.frame = frame;
        s.caster_range256(r)
    };
    let soft_before = reg.soft_hits;

    // No caster stats before the first periodic frame; the pulse at 51 applies them until frame 102.
    state.select(true, 5);
    assert_eq!(advance(&mut state, &mut reg, 50, true), 0);
    assert_eq!(caster(&state, &mut reg, 50), None);
    crate::map_cows::companions::death_fx::reset();
    assert_eq!(advance(&mut state, &mut reg, 51, true), 5);
    // The lethal packet and the four soft-hit survivors (immune included) queue `fire_hit` (81).
    let queued = crate::map_cows::companions::death_fx::pending_ids().into_iter().filter(|&x| x == 81).count();
    assert_eq!(queued, if super::firehit_overlay_on() { 5 } else { 1 });
    crate::map_cows::companions::death_fx::reset();
    let close = 2 * rolled;
    for id in [near, chief, resisted] {
        assert_eq!(full - hp(&reg, id), apply_resist(close, resist(&reg, id)), "unit {id}");
        let u = reg.unit(id).unwrap();
        assert_eq!((u.last_hit_class, u.mode == UnitMode::GetHit), (Some(0x2d), false), "unit {id}");
    }
    assert!(resist(&reg, resisted) > resist(&reg, near));
    assert_eq!((hp(&reg, immune), hp(&reg, lethal)), (full, 0));
    assert_eq!(reg.unit(lethal).unwrap().last_hit_class, Some(0x2d));
    assert_eq!(reg.soft_hits - soft_before, 4);
    assert!(excluded.iter().all(|&id| hp(&reg, id) == full));
    assert_eq!(mana(), start_mana);
    assert_eq!(caster(&state, &mut reg, 51), Some([6 << 8, 18 << 8]));
    // Deselected at 60: the aura state lasts to its duration, the frame after the next periodic frame.
    state.select(false, 60);
    assert_eq!(caster(&state, &mut reg, 101), Some([6 << 8, 18 << 8]));
    assert_eq!(caster(&state, &mut reg, 102), None);
    assert_eq!(advance(&mut state, &mut reg, 151, true), 0);

    // A town owner keeps the caster state (applied before the town test) but hands out no packet.
    state.select(true, 152);
    reg.corpse_towns.push([40., 40., 42., 42.]);
    let before = hp(&reg, near);
    assert_eq!(advance(&mut state, &mut reg, 201, true), 0);
    assert_eq!(hp(&reg, near), before);
    assert_eq!(caster(&state, &mut reg, 201), Some([6 << 8, 18 << 8]));
    reg.corpse_towns.pop();
    // A dead player refreshes nothing: the state of the pulse at 201 ends at 252.
    assert_eq!(advance(&mut state, &mut reg, 251, false), 0);
    assert_eq!(caster(&state, &mut reg, 251), Some([6 << 8, 18 << 8]));
    assert_eq!(caster(&state, &mut reg, 252), None);
    state.select(false, 252);

    // Rank twenty: radius 25 and the rank-twenty caster stats.
    tables.level = 20;
    reg.set_damage_tables(Some(tables), seed);
    state.select(true, 252);
    assert_eq!(advance(&mut state, &mut reg, 301, true), 5); // the lethal unit is dead; (5, 4) joins
    assert!(hp(&reg, excluded[1]) < full);
    assert_eq!(caster(&state, &mut reg, 301), Some([195 << 8, 264 << 8]));
    state.select(false, 301);

    // The global states: both rows install, one selection at a time, the monster-frame tick and the attack query.
    install(&read, &fire);
    install(&read, &shock);
    assert!(installed(HOLY_FIRE) && installed(HOLY_SHOCK) && handles(102) && handles(118) && !handles(119));
    select(None);
    let previous_frame = with_units(|r| std::mem::replace(&mut r.frame, 400));
    select(Some(HOLY_FIRE));
    assert!(STATES[0].lock().unwrap().next.is_some() && STATES[1].lock().unwrap().next.is_none());
    reg.frame = 400;
    assert_eq!(caster_fire256(&reg), None);
    reg.frame = 401;
    assert!(tick(&mut reg, &grid, owner, 3102) > 0);
    assert_eq!(caster_fire256(&reg), Some([195 << 8, 264 << 8]));
    select(Some(HOLY_SHOCK));
    assert!(STATES[0].lock().unwrap().next.is_none() && STATES[1].lock().unwrap().next.is_some());
    assert_eq!(STATES[0].lock().unwrap().hard, HardRanks::PRACTICE);
    select(None);
    with_units(|r| r.frame = previous_frame);
}

/// Sacrifice's stored attack with Holy Fire's caster stats: one hit event whose physical and
/// fire parts keep the resistances fixed when the attack was stored (St29 AllocCombat).
#[test]
fn stored_fire_strike_uses_the_stored_resistances() {
    let mut reg = UnitRegistry::new();
    let mut kind = UnitKind::blank("zombie1", "zombie1");
    kind.corpse.hostile = true;
    let kind = reg.add_kind(kind);
    let id = reg.spawn(kind, [41., 0., 41.], 0.);
    let full = 1000 * 256;
    let u = reg.unit_mut(id).unwrap();
    (u.hp_max, u.hp, u.hp256) = (1000, 1000, full);
    // Present resistances changed after storage do not apply.
    u.resist_add = [100; 6];
    let (raw, resist) = ([3001, 1537], [25, 50]);
    let dealt = apply_resist(raw[0], resist[0]) + apply_resist(raw[1], resist[1]);
    assert_eq!(dealt, 2250 + 768);
    reg.stored_fire_strike(id, "Sacrifice", raw, resist);
    let u = reg.unit(id).unwrap();
    assert_eq!((u.hp256, u.hp, u.last_hit_class), (full - dealt, (full - dealt) >> 8, None));
    // An immune fire part leaves the physical part.
    reg.stored_fire_strike(id, "Sacrifice", raw, [0, 100]);
    assert_eq!(reg.unit(id).unwrap().hp256, full - dealt - raw[0]);
    // A lethal stored attack kills; a dead recipient is not a target.
    reg.stored_fire_strike(id, "Sacrifice", [full, 0], [0, 0]);
    assert_eq!(reg.unit(id).unwrap().hp256, 0);
    assert!(matches!(reg.stored_fire_strike(id, "Sacrifice", raw, resist), crate::map_units::UnitHitResult::NoUnit));
}
