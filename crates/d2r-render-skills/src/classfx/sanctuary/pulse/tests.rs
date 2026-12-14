use super::*;
use crate::{
    map_knockback::KnockKind,
    map_monsters as monsters, map_player_hit as player,
    map_units::{D2Seed, UnitKind, UnitMode, roll_damage256},
};
use d2r_game::walkability::CollisionGrid;

#[test]
#[ignore = "requires installed Paladin and monster tables"]
fn sanctuary_installed_server_pulse_receivers_and_selection() {
    let files = d2r_assets::gamefiles::require();
    let read = |p: &str| files.read(p).map_err(|e| e.to_string());
    let excel = |name| {
        String::from_utf8_lossy(&read(&format!("data/global/excel/{name}.txt")).unwrap())
            .into_owned()
    };
    let (skills, missiles, monsters, ext) = (
        excel("skills"),
        excel("missiles"),
        excel("monstats"),
        excel("monstats2"),
    );
    let skill = crate::classfx::tsv_rows(skills.as_bytes())
        .into_iter()
        .find(|r| int(r, "*Id") == Some(119))
        .unwrap();
    let rules = Rules::read(&read, &skill).unwrap();
    assert_eq!(
        (rules.period, rules.hit_class, rules.cost.cost256(20)),
        (50, 157, 256)
    );
    // Independently exercised the installed Do66 recipient function at both radius ranks.
    for (radius, squared, expected) in [
        (5, 0, 7682),
        (5, 5, 7682),
        (5, 9, 6620),
        (5, 25, 3841),
        (24, 5, 7682),
        (24, 144, 5958),
        (24, 576, 3841),
    ] {
        assert_eq!(
            aura_proximity_damage(3841, radius, squared, 1.),
            expected
        );
    }
    let mut tables = monsters::damage_tables(&skills, &missiles, None, 1).unwrap();
    let src = tables.skill("Sanctuary").unwrap();
    for (rank, range) in [(1, [8, 16]), (9, [40, 49]), (20, [88, 108])] {
        assert_eq!(src.elem_range256(rank), range.map(|v| v * 256));
    }
    let mut reg = UnitRegistry::new();
    let seed = D2Seed::for_unit(3101, 0);
    let rolled = roll_damage256(&mut seed.clone(), src.elem_range256(1));
    reg.set_damage_tables(Some(tables.clone()), seed);
    let mut kind = |id| {
        let (mut k, _) =
            monsters::kind_from_tables(UnitKind::blank(id, id), &monsters, &ext);
        monsters::apply_resist_tables(&mut k, &monsters);
        reg.add_kind(k)
    };
    let sk = kind("skeleton1");
    let high = kind("unraveler1");
    let half = kind("zombie5");
    let boss = kind("radament");
    let demon = kind("fallen1");
    let friendly = kind("necroskeleton");
    assert!(!reg.kind(friendly).corpse.hostile && reg.kind(sk).corpse.hostile);
    let (owner, full) = ([41., 0., 41.], 1000 * 256);
    let mut spawn = |k, dx, dz| {
        let id = reg.spawn(
            k,
            [owner[0] + 2. * dx as f32, 0., owner[2] + 2. * dz as f32],
            0.,
        );
        let u = reg.unit_mut(id).unwrap();
        u.hp_max = 1000;
        u.hp = 1000;
        u.hp256 = full;
        id
    };
    let near = spawn(sk, 2, 1);
    let edge = spawn(high, 3, 4);
    let middle = spawn(sk, 3, 0);
    let resisted = spawn(half, 2, 1);
    let immune = spawn(sk, 2, 1);
    let lethal = spawn(sk, 2, 1);
    let recovery = spawn(half, 2, 1);
    let excluded = [
        spawn(sk, 5, 1),
        spawn(boss, 1, 0),
        spawn(demon, 1, 0),
        spawn(friendly, 1, 0),
        spawn(sk, 0, 3),
        spawn(sk, -3, 0),
        spawn(sk, 1, 0),
        spawn(sk, 1, 0),
    ];
    reg.unit_mut(edge).unwrap().class = crate::map_units::UnitClass::SuperUnique(0);
    reg.unit_mut(immune).unwrap().resist_add[1] = 100;
    reg.unit_mut(lethal).unwrap().hp256 = 256;
    reg.unit_mut(lethal).unwrap().hp = 1;
    let u = reg.unit_mut(recovery).unwrap();
    u.hp_max = 24;
    u.hp = 24;
    u.hp256 = 24 * 256;
    reg.unit_mut(excluded[6]).unwrap().draw_held = true;
    reg.set_mode(excluded[7], UnitMode::Dead);
    assert_eq!(reg.kind(half).resist[1], 50);
    reg.corpse_towns.push([34., 40., 36., 42.]);
    let mut grid = CollisionGrid {
        width: 64,
        height: 64,
        flags: vec![0; 4096],
        known: vec![1; 4096],
        sha256: String::new(),
    };
    grid.flags[22 * 64 + 20] = nav::mask::MISSILE_BARRIER;
    player::note_tables_from(&read);
    player::select_player_mana_class("Paladin");
    player::with_player(3101, |_| ()).unwrap();
    player::set_unlimited_cast_mana(false);
    let mana = || player::current_player_mana().unwrap().current256;
    let original_mana = mana();
    player::restore_player_mana(i32::MAX).unwrap();
    let start_mana = mana();
    let mut state = State {
        rules: Some(rules),
        ..Default::default()
    };
    let advance = |s: &mut State, r: &mut UnitRegistry, frame, alive| {
        r.frame = frame;
        s.advance(r, &grid, owner, alive, |k| k != half)
    };
    state.select(true, 5);
    assert!(advance(&mut state, &mut reg, 50, true).is_empty());
    state.select(true, 50);
    assert_eq!(
        advance(&mut state, &mut reg, 51, true),
        [near, edge, middle, immune]
    );
    let hp = |r: &UnitRegistry, id| r.unit(id).unwrap().hp256;
    assert_eq!(full - hp(&reg, near), 2 * rolled);
    assert_eq!(full - hp(&reg, edge), rolled);
    assert_eq!(
        full - hp(&reg, middle),
        (rolled as f32 * (2. - (3. - 5_f32.sqrt()) / (5. - 5_f32.sqrt()))) as i32
    );
    assert_eq!(full - hp(&reg, resisted), rolled);
    assert_eq!((hp(&reg, immune), hp(&reg, lethal)), (full, 0));
    assert_eq!(reg.unit(recovery).unwrap().mode, UnitMode::GetHit);
    assert_eq!(reg.unit(near).unwrap().last_hit_class, Some(157));
    assert!(excluded.iter().all(|&id| hp(&reg, id) == full));
    assert_eq!(mana(), start_mana - 256);
    assert!(advance(&mut state, &mut reg, 51, true).is_empty());
    assert!(advance(&mut state, &mut reg, 100, true).is_empty());
    assert_eq!(
        (mana(), hp(&reg, near)),
        (start_mana - 256, full - 2 * rolled)
    );
    state.select(false, 100);
    assert!(advance(&mut state, &mut reg, 101, true).is_empty());
    tables.level = 20;
    reg.set_damage_tables(Some(tables), seed);
    state.select(true, 107);
    player::spend_player_mana(mana()).unwrap();
    assert!(advance(&mut state, &mut reg, 150, true).is_empty());
    let knocks = advance(&mut state, &mut reg, 151, true);
    assert!(knocks.contains(&excluded[0])); // outside rank one, inside rank twenty
    assert_eq!(mana(), 0);
    let near_hp = hp(&reg, near);
    reg.corpse_towns.push([40., 40., 42., 42.]);
    assert!(advance(&mut state, &mut reg, 201, true).is_empty());
    reg.corpse_towns.pop();
    assert!(advance(&mut state, &mut reg, 251, false).is_empty());
    assert_eq!(hp(&reg, near), near_hp);
    state.select(false, 251);
    assert!(advance(&mut state, &mut reg, 500, true).is_empty());

    // Use the ordinary monster frame to consume a surviving unit's request and move it.
    reg.frame = 300;
    let original_pos = reg.unit(near).unwrap().pos;
    install(&read, &skill);
    select(false);
    let previous_frame = with_units(|r| std::mem::replace(&mut r.frame, 300));
    select(true);
    let mut sim = monsters::MonsterSim::with_kind(sk, 3101, Default::default());
    sim.rules.max_alive = 0;
    sim.knock_kinds.insert(
        sk,
        KnockKind::from_tables(&monsters, &ext, "skeleton1").unwrap(),
    );
    sim.tick_on(
        &mut reg,
        &grid,
        &monsters::Frame {
            player: owner,
            walking: false,
            dt: 0.041,
            floor: &|_, _| Some(0.),
            hidden: &|_| false,
        },
    );
    assert_eq!(reg.unit(near).unwrap().mode, UnitMode::Knockback);
    assert_ne!(reg.unit(near).unwrap().pos, original_pos);
    select(false);
    with_units(|r| r.frame = previous_frame);
    player::restore_player_mana(original_mana).unwrap();
}
