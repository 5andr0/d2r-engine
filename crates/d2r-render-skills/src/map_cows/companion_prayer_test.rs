use super::*;
use crate::{classfx, classfx::prayer, map_player_hit as player};

#[test]
#[ignore = "requires installed Prayer and companion resources and the viewer cast catalogue (D2R_ROOT)"]
fn paladin_prayer_healing_clock_and_allies() {
    let game = std::path::PathBuf::from(std::env::var_os("D2R_PALADIN_GAME_FILES").unwrap());
    let files = d2r_assets::gamefiles::init(game.parent().unwrap()).unwrap();
    let read = |p: &str| files.read(p).map_err(|e| e.to_string());
    let excel = |name| read(&format!("data/global/excel/{name}.txt")).unwrap();
    let skills = excel("skills");
    let mons = excel("monstats");
    let missiles = excel("missiles");
    let dirs = serde_json::from_slice(&read("data/hd/character/monsters.json").unwrap()).unwrap();
    let spec = specs(
        &Tsv::parse(&skills),
        &Tsv::parse(&mons),
        &Tsv::parse(&excel("pettype")),
        &Tsv::parse(&missiles),
        &dirs,
        1,
    )
    .into_iter()
    .find(|s| s.skill == 75)
    .unwrap();
    let mut kind = holy_fire::installed_actor(&read, &spec, &mons, &excel("monstats2"));
    crate::map_monsters::apply_hp_tables(
        &mut kind,
        &String::from_utf8_lossy(&mons),
        &String::from_utf8_lossy(&excel("monlvl")),
    );
    let mut roster = Roster::new(vec![spec], 99);
    roster.register(kind);
    let grid = d2r_game::walkability::CollisionGrid {
        width: 96,
        height: 96,
        flags: vec![0; 9216],
        known: vec![1; 9216],
        sha256: String::new(),
    };
    let owner = [41., 0., 41.];
    let pet = roster.spawn_if(75, owner, &grid, |_| true).unwrap() & !FRIENDLY_BIT;
    let roster = Mutex::new(roster);
    let mut reg = UnitRegistry::new();
    let rank = |reg: &mut UnitRegistry, n| {
        let t = crate::map_monsters::damage_tables(
            &String::from_utf8_lossy(&skills),
            &String::from_utf8_lossy(&missiles),
            None,
            n,
        )
        .unwrap();
        reg.set_damage_tables(Some(t), D2Seed::default());
    };
    rank(&mut reg, 1);
    let enemy_kind = reg.add_kind(UnitKind::blank("fallen1", "fallen"));
    let enemy = reg.spawn(enemy_kind, owner, 0.);
    reg.unit_mut(enemy).unwrap().hp256 = 256;
    // The ordinary right-hand selection accepts a skill only after its effect plan has been bound.
    let root = std::path::PathBuf::from(std::env::var_os("D2R_ROOT").expect("set D2R_ROOT to the viewer asset root"));
    let mut catalogue = crate::map_particles::Catalogue { effects: Default::default() };
    crate::map_particles::cast::extend_catalogue(&mut catalogue, &root);
    assert!(crate::map_particles::cast::plan_ready(prayer::ID), "Prayer must have a bound cast plan");
    prayer::select(false);
    player::note_tables_from(&read);
    player::select_player_mana_class("Paladin");
    let max = player::with_player(0, |p| p.max256).unwrap();
    let hp = || player::player_life().unwrap().life256;
    let mp = || player::current_player_mana().unwrap().current256;
    let refill = || {
        player::restore_player_mana(i32::MAX).unwrap();
    };
    let life = |n| {
        player::with_player(0, |p| p.life256 = n).unwrap();
    };
    let tick = |reg: &mut UnitRegistry, f| {
        reg.frame = f;
        prayer::tick(reg, &roster, owner);
    };
    let pet_hp = || roster.lock().unwrap().actors.unit(pet).unwrap().hp256;
    let pet_at = |pos, val| {
        let mut roster = roster.lock().unwrap();
        let u = roster.actors.unit_mut(pet).unwrap();
        u.pos = pos;
        u.hp256 = val;
        u.hp = val >> 8;
    };
    let cap = roster.lock().unwrap().pets[0].max_life256;
    player::set_unlimited_cast_mana(false);
    life(max - 1024);
    refill();
    // cell_of uses two HD units per subtile. The rank-one radius is sixteen subtiles.
    pet_at([73., 0., 41.], cap - 37);
    units::with_units(|r| r.frame = 5);
    prayer::select(true);
    tick(&mut reg, 50);
    let full_mana = mp();
    assert_eq!((hp(), pet_hp()), (max - 1024, cap - 37));
    tick(&mut reg, 51);
    assert_eq!((hp(), pet_hp(), mp()), (max - 512, cap, full_mana - 512));
    prayer::select(true);
    tick(&mut reg, 51);
    assert_eq!(mp(), full_mana - 512);
    tick(&mut reg, 101);
    assert_eq!((hp(), mp()), (max, full_mana - 1024));
    tick(&mut reg, 151);
    assert_eq!(mp(), full_mana - 1280); // all full, one cost, regeneration released
    life(max);
    refill();
    pet_at([75., 0., 41.], cap - 60);
    tick(&mut reg, 201);
    assert_eq!((mp(), pet_hp()), (full_mana - 256, cap - 60));
    refill();
    pet_at(owner, cap - 60);
    reg.corpse_towns.push([40., 40., 44., 44.]);
    tick(&mut reg, 251);
    assert_eq!((mp(), pet_hp()), (full_mana - 256, cap - 60));
    reg.corpse_towns.clear();
    refill();
    tick(&mut reg, 301);
    assert_eq!((mp(), pet_hp()), (full_mana - 512, cap));
    refill();
    life(256);
    rank(&mut reg, 20);
    tick(&mut reg, 351);
    assert_eq!((hp(), mp()), (256 + 25 * 256, full_mana - 2 * 1168));
    // No second debit is possible with only one cost available; a subsequent dry pulse cannot heal.
    refill();
    player::spend_player_mana(full_mana - 1168).unwrap();
    tick(&mut reg, 401);
    let after = hp();
    assert_eq!(mp(), 0);
    tick(&mut reg, 451);
    assert_eq!((hp(), mp()), (after, 0));
    prayer::select(false);
    refill();
    life(256);
    tick(&mut reg, 501);
    assert_eq!((hp(), mp()), (256, full_mana));
    assert_eq!(reg.unit(enemy).unwrap().hp256, 256);
    player::set_unlimited_cast_mana(true);
    units::with_units(|r| r.frame = 501);
    prayer::select(true);
    life(0);
    pet_at(owner, cap - 37);
    tick(&mut reg, 551);
    assert_eq!((hp(), pet_hp(), mp()), (0, cap - 37, full_mana));
    life(256);
    tick(&mut reg, 601);
    assert_eq!((hp(), pet_hp(), mp()), (256 + 25 * 256, cap, full_mana));
    pet_at(owner, 0);
    tick(&mut reg, 651);
    assert_eq!(pet_hp(), 0, "Prayer cannot resurrect a dead pet");
    pet_at(owner, cap - 37);
    for (frame, id) in [(701, "akara"), (751, "bonewall")] {
        roster
            .lock()
            .unwrap()
            .actors
            .unit_mut(pet)
            .unwrap()
            .monstats = id.into();
        tick(&mut reg, frame);
        assert_eq!(
            pet_hp(),
            cap - 37,
            "installed npc/noAura exclusion for {id}"
        );
    }
    prayer::select(false);
    player::set_unlimited_cast_mana(false);
    // A
    // right pick of Prayer enters it once, a non-aura right pick (Smite 97) switches it off and releases the
    // regeneration block, and picking Prayer again enters it again (the start_aura activation cue entry).
    let assign = |skill| classfx::assign_right_skill(skill, true);
    assert!(!classfx::is_aura(97), "installed Smite is not an aura");
    units::with_units(|r| r.frame = 801);
    assert_eq!(assign(Some(prayer::ID)), Some(prayer::ID), "Prayer entry");
    assert_eq!(assign(Some(prayer::ID)), None, "held Prayer pick: no second entry");
    refill();
    life(256);
    tick(&mut reg, 851);
    assert_eq!(hp(), 256 + 25 * 256, "Prayer selected through the right pick");
    player::spend_player_mana(512).unwrap();
    let blocked = mp();
    player::with_player(0, |p| p.advance(861)).unwrap();
    assert_eq!(mp(), blocked, "a healing pulse blocks mana regeneration");
    assert_eq!(assign(Some(97)), None, "a non-aura right pick starts no aura");
    assert_eq!(classfx::selected_aura(), 0, "the non-aura right pick ends Prayer");
    player::with_player(0, |p| p.advance(900)).unwrap();
    assert!(mp() > blocked, "switch-off releases mana regeneration");
    refill();
    life(256);
    tick(&mut reg, 901);
    assert_eq!((hp(), mp()), (256, full_mana), "no pulse after the switch-off");
    units::with_units(|r| r.frame = 951);
    assert_eq!(assign(Some(prayer::ID)), Some(prayer::ID), "re-selected Prayer enters again (activation cue)");
    tick(&mut reg, 1001);
    assert_eq!(hp(), 256 + 25 * 256, "re-selected Prayer pulses again");
    assert_eq!(assign(None), None);
    assert_eq!(classfx::selected_aura(), 0);
    life(max);
    units::with_units(|r| r.frame = 0);
    println!(
        "Prayer 99: frames 51/101, ranks 1/20, 2/25 HP, 16-subtile edge, fractional pet cap, base/double/partial mana, regen, deselection, unlimited, dead/NPC controls and right-pick entry, non-aura switch-off, regen release and re-entry passed"
    );
}
