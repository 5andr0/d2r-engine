use super::*;
use crate::{classfx as class, map_player_hit as player};

// Shares the installed Paladin catalogue with the caster, action and onset regression.
pub(crate) fn installed(read: &dyn Fn(&str) -> Result<Vec<u8>, String>) {
    let excel = |name| read(&format!("data/global/excel/{name}.txt")).unwrap();
    let skills = excel("skills");
    let mons = excel("monstats");
    let sizes = excel("monstats2");
    let dirs = serde_json::from_slice(&read("data/hd/character/monsters.json").unwrap()).unwrap();
    let spec = specs(
        &Tsv::parse(&skills),
        &Tsv::parse(&mons),
        &Tsv::parse(&excel("pettype")),
        &Tsv::parse(&excel("missiles")),
        &dirs,
        1,
    )
    .into_iter()
    .find(|s| s.skill == 75)
    .unwrap();
    let Attack::Clay { range, .. } = spec.attack else {
        panic!("installed Clay A1")
    };
    let kind = holy_fire::installed_actor(read, &spec, &mons, &sizes);
    let action = kind.hit_seconds("attack1").unwrap();
    let mut roster = Roster::new(vec![spec], 98);
    roster.register(kind);
    roster.load_might(&skills, &mons, &sizes);
    let grid = d2r_game::walkability::CollisionGrid {
        width: 96,
        height: 96,
        flags: vec![0; 9216],
        known: vec![1; 9216],
        sha256: String::new(),
    };
    let owner = [41., 0., 41.];
    let pet = roster.spawn_if(75, owner, &grid, |_| true).unwrap() & !FRIENDLY_BIT;
    let mut reg = UnitRegistry::new();
    let mut kind = UnitKind::blank("fallen1", "fallen");
    kind.corpse.hostile = true;
    kind.corpse.switch_ai = true;
    kind.hp_range = [8192; 2];
    let target = reg.add_kind(kind);
    let enemy = reg.spawn(target, [42., 0., 41.], 0.);
    let rank = |reg: &mut UnitRegistry, level| {
        reg.set_damage_tables(
            Some(units::DamageTables {
                level,
                ..Default::default()
            }),
            D2Seed::for_unit(98, 0),
        )
    };
    rank(&mut reg, 1);
    player::note_tables_from(read);
    let previous_life =
        player::with_player(0, |p| std::mem::replace(&mut p.life256, p.max256)).unwrap();
    let pct = |r: &Roster, f| r.pets[0].might.percent(f);
    let sample = |r: &mut Roster, reg: &mut UnitRegistry, frame| {
        reg.frame = frame;
        r.tick_paladin_auras(reg, owner);
        pct(r, frame)
    };
    class::select_aura(None);
    let contact = |r: &mut Roster, reg: &mut UnitRegistry, expected: i32| {
        let base_hp = reg.unit(enemy).unwrap().hp256;
        rank(reg, 1);
        let scaled = range.map(|d| d + units::apply_ratio(d, expected, 100));
        reg.damage_physical_table(enemy, "Clay Golem", None, scaled);
        let want = reg.unit(enemy).unwrap().hp256;
        assert!(want < base_hp);
        let t = reg.unit_mut(enemy).unwrap();
        t.hp256 = base_hp;
        t.hp = base_hp >> 8;
        rank(reg, 1);
        r.actors.unit_mut(pet).unwrap().pos = owner;
        r.actors.set_mode(pet, Mode::Attack1);
        r.actors.unit_mut(pet).unwrap().clip_t = action;
        r.pets[0].target = Some(enemy);
        r.tick(
            reg,
            &grid,
            owner,
            0.001,
            false,
            &|_, _| Some(0.),
            &mut SupportFrame::default(),
        );
        assert_eq!(
            reg.unit(enemy).unwrap().hp256,
            want,
            "ordinary Clay A1 at {expected}%"
        );
        base_hp - want
    };
    reg.frame = 5;
    let baseline = contact(&mut roster, &mut reg, 0);
    assert_eq!(class::select_aura(Some(98)), Some(98));
    assert!(contact(&mut roster, &mut reg, 40) > baseline);
    assert_eq!((pct(&roster, 51), pct(&roster, 52)), (40, 0));
    assert_eq!(class::select_aura(Some(98)), None);
    roster.actors.unit_mut(pet).unwrap().pos = [75., 0., 41.]; // 17 subtiles
    assert_eq!(sample(&mut roster, &mut reg, 51), 40);
    assert_eq!(sample(&mut roster, &mut reg, 52), 0);
    roster.actors.unit_mut(pet).unwrap().pos = [73., 0., 41.]; // inclusive rank-one edge
    assert_eq!(sample(&mut roster, &mut reg, 100), 0);
    assert_eq!(sample(&mut roster, &mut reg, 101), 40);
    class::select_aura(Some(99));
    assert_eq!(sample(&mut roster, &mut reg, 151), 40);
    assert_eq!(sample(&mut roster, &mut reg, 152), 0);
    assert_eq!(contact(&mut roster, &mut reg, 0), baseline);
    rank(&mut reg, 5);
    roster.actors.unit_mut(pet).unwrap().pos = [89., 0., 41.]; // 24 subtiles
    assert_eq!(class::select_aura(Some(98)), Some(98));
    assert_eq!(sample(&mut roster, &mut reg, 153), 80);
    rank(&mut reg, 1);
    roster.actors.unit_mut(pet).unwrap().pos = owner;
    assert_eq!(
        sample(&mut roster, &mut reg, 201),
        80,
        "lower rank cannot replace a live stronger state"
    );
    assert_eq!(sample(&mut roster, &mut reg, 202), 0);
    rank(&mut reg, 20);
    class::select_aura(None);
    class::select_aura(Some(98));
    roster.actors.unit_mut(pet).unwrap().pos = [149., 0., 41.]; // 54 subtiles
    assert_eq!(sample(&mut roster, &mut reg, 203), 230);
    let enemy_life = reg.unit(enemy).unwrap().hp256;
    reg.corpse_towns.push([144., 36., 154., 48.]);
    assert_eq!(sample(&mut roster, &mut reg, 252), 0);
    reg.corpse_towns.clear();
    for (frame, excluded) in [(301, "akara"), (351, "bonewall")] {
        roster.actors.unit_mut(pet).unwrap().monstats = excluded.into();
        assert_eq!(sample(&mut roster, &mut reg, frame), 0);
    }
    let u = roster.actors.unit_mut(pet).unwrap();
    u.monstats = "claygolem".into();
    u.hp256 = 0;
    assert_eq!(sample(&mut roster, &mut reg, 401), 0);
    assert_eq!(reg.unit(enemy).unwrap().hp256, enemy_life);
    assert_eq!(reg.unit(enemy).unwrap().damage_pct_add, 0);
    class::select_aura(None);
    // The same installed recipient, target filter and pulse clock on the two resist auras.
    let u = roster.actors.unit_mut(pet).unwrap();
    u.hp256 = 20 * 256;
    u.pos = owner;
    let ally = reg.spawn(target, owner, 0.);
    let converted = crate::corpse::LivingHandle::from(reg.unit(ally).unwrap());
    let attacker = crate::corpse::LivingHandle::from(reg.unit(enemy).unwrap());
    assert!(reg.convert(converted, 500, 1, 1));
    let resists = |r: &Roster| {
        let u = r.actors.unit(pet).unwrap();
        let stats = r.actors.effective_resist(u);
        [stats[4], stats[3]]
    };
    let base = resists(&roster);
    rank(&mut reg, 1);
    for (skill, frame, expected) in [
        (105, 405, [52, 0]),
        (110, 410, [52, 52]),
        (105, 415, [52, 52]),
    ] {
        assert_eq!(class::select_aura(Some(skill)), Some(skill));
        reg.frame = frame;
        roster.actors.frame = frame;
        roster.tick_paladin_auras(&mut reg, owner);
        assert_eq!(
            resists(&roster),
            [base[0] + expected[0], base[1] + expected[1]]
        );
        assert_eq!(reg.effective_resist(reg.unit(enemy).unwrap()), [0; 6]);
        let before = reg.unit(ally).unwrap().hp256;
        reg.hostile_contact_packet(
            attacker,
            converted,
            None,
            [100, 0, 100, 1000, 1000, 0],
            0,
            None,
            false,
        )
        .unwrap();
        assert_eq!(
            before - reg.unit(ally).unwrap().hp256,
            2200 - 10 * (expected[0] + expected[1])
        );
    }
    roster.actors.unit_mut(pet).unwrap().pos = [75., 0., 41.];
    for frame in [451, 452] {
        roster.actors.frame = frame;
        reg.frame = frame;
        roster.tick_paladin_auras(&mut reg, owner);
    }
    assert_eq!(resists(&roster), base);
    roster.actors.unit_mut(pet).unwrap().pos = [73., 0., 41.];
    class::select_aura(None);
    assert_eq!(class::select_aura(Some(110)), Some(110));
    roster.tick_paladin_auras(&mut reg, owner);
    assert_eq!(resists(&roster), [base[0], base[1] + 52]);
    // Recycled lives must not inherit even an unexpired recipient state.
    roster.actors.unit_mut(pet).unwrap().life_generation += 1;
    assert_eq!(resists(&roster), base);
    class::select_aura(None);
    roster.clear();
    assert!(roster.pets.is_empty());
    player::with_player(0, |p| p.life256 = previous_life);
    println!(
        "Might 98 recipient: installed Clay A1 loss {baseline} Q8 baseline, immediate 40% enhanced, rank 5/20 edges, expiry, nonstacking, town/death and hostile controls passed"
    );
}
