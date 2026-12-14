use super::*;
use crate::stats::Attack;
use crate::tsv::Tsv;

fn fixture() -> Tables {
    let constants = [
        20, 100, 75, 50, 200, 150, 100, 300, 200, 100, 75, 100, 50, 100, 75, 150, 0, 33, 33, 0, 50,
        50, 33, 33, 33, 50, 50, 50, 66, 66, 66, 100, 100, 100, 75, 5,
    ];
    let mut mods = "uniquemod\tid\tconstants\tenabled\tchampion\tfPick\texclude1\texclude2\tcpick\tcpick (N)\tcpick (H)\tupick\tupick (N)\tupick (H)\n".to_owned();
    for id in 0..=39 {
        let champion = matches!(id, CHAMPION | GHOSTLY | FANATIC | POSSESSED | BERSERKER);
        let unique = matches!(
            id,
            STRONG
                | FAST
                | CURSED
                | RESISTANT
                | FIRE
                | LIGHTNING
                | COLD
                | MANA_BURN
                | TELEPORT
                | SPECTRAL_HIT
                | STONE_SKIN
                | MULTISHOT
                | AURA
        );
        let fast = match id {
            TELEPORT => 1,
            MULTISHOT => 2,
            FAST => 3,
            _ => 0,
        };
        let exclusion = if id == LIGHTNING { "leaper" } else { "" };
        let c = u8::from(champion);
        let u = u8::from(unique);
        let n = u8::from(unique && id != RESISTANT);
        let constant = constants.get(usize::from(id)).copied().unwrap_or(0);
        mods.push_str(&format!("modifier {id}\t{id}\t{constant}\t1\t{c}\t{fast}\t{exclusion}\t\t{c}\t{c}\t{c}\t{n}\t{u}\t{u}\n"));
    }
    Tables {
        monstats: Tsv::parse(b"Id\tBaseId\tMonStatsEx\tMonType\tenabled\tkillable\tisSpawn\tvelocity\tRarity\tisMelee\tnomultishot\talign\nrunner\trunner\trunner\trockleaper\t1\t1\t1\t12\t2\t1\t\t0\narcher\tarcher\tarcher\thuman\t1\t1\t1\t0\t2\t0\t0\t0\n"),
        monstats2: Tsv::parse(b"Id\tmWL\tmA1\nrunner\t1\t1\narcher\t0\t0\n"),
        montype: Tsv::parse(b"type\tequiv1\tequiv2\tequiv3\nrockleaper\tbeast\t\t\nbeast\t\tleaper\t\n"),
        levels: Tsv::parse(b"Id\tmon1\tumon1\tumon2\tnmon1\tnmon2\n1\trunner\trunner\tarcher\trunner\tarcher\n"),
        superuniques: Tsv::parse(b"Superunique\tClass\tMod1\tMod2\tMod3\nNamed\trunner\t27\t8\t5\n"),
        monumod: Tsv::parse(mods.as_bytes()),
        difficulty_levels: Tsv::parse(b"Name\tChampionDamageBonus\nNormal\t90\nNightmare\t75\nHell\t66\n"),
        ..Tables::default()
    }
}

fn by_name(t: &Tables, name: &str) -> Entry {
    t.entries()
        .into_iter()
        .find(|entry| entry.id == name)
        .expect(name)
}

fn ids(values: &[u16]) -> Vec<ModifierId> {
    values.iter().copied().map(ModifierId).collect()
}

fn fixed_ids(profile: &ModifierProfile) -> Vec<ModifierId> {
    profile.fixed.iter().map(|modifier| modifier.id).collect()
}

fn unavailable(
    profile: &ModifierProfile,
    id: u16,
    occupied: &[ModifierId],
) -> Option<&'static str> {
    profile
        .candidates(Rank::Unique, occupied)
        .into_iter()
        .find(|candidate| candidate.modifier.id == ModifierId(id))
        .expect("unique candidate")
        .unavailable
}

fn example_stats(difficulty: usize) -> Stats {
    Stats {
        difficulty,
        level: 50,
        no_ratio: false,
        l_columns: true,
        hp: [99, 101],
        defense: 95,
        experience: 1001,
        exp_boost_percent: 0,
        attacks: vec![Attack {
            mode: "A1",
            min: 10,
            max: 20,
            to_hit: 100,
        }],
        elementals: Vec::new(),
        resist: [110, 0, 50, 50, 50, 0],
        block: 0,
        drain: 100,
        cold_effect: 100,
        monlvl: [Some(100); 5],
    }
}

#[test]
fn champion_subtypes_project_each_difficulty_without_rescaling_base_stats() {
    let t = fixture();
    let entry = by_name(&t, "runner");
    let life = [[297, 303], [247, 252], [198, 202]];
    let possessed_life = [[594, 606], [495, 505], [396, 404]];
    let berserk_life = [[74, 75], [61, 63], [49, 50]];
    let attack = [[19, 38, 167], [17, 35, 156], [16, 33, 149]];
    let berserk_attack = [[37, 74, 370], [32, 65, 325], [29, 59, 298]];
    for d in 0..3 {
        let p = profile(&t, &entry, d);
        assert_eq!(p.roll_budget(Rank::Champion), 1);
        assert_eq!(
            p.resolve(Rank::Champion, &ids(&[STRONG])).selected,
            ids(&[CHAMPION])
        );
        let base = example_stats(d);
        let at_rank = Stats {
            hp: [700, 800],
            defense: 500,
            monlvl: [Some(200); 5],
            ..base.clone()
        };
        for (id, hp, atk, level, experience, defense, resist, movement) in [
            (CHAMPION, life[d], attack[d], 52, 3003, 95, 110, 20),
            (GHOSTLY, life[d], attack[d], 52, 3003, 95, 80, 0),
            (FANATIC, life[d], attack[d], 52, 3003, 28, 110, 42),
            (
                POSSESSED,
                possessed_life[d],
                attack[d],
                52,
                3003,
                95,
                110,
                20,
            ),
            (
                BERSERKER,
                berserk_life[d],
                berserk_attack[d],
                53,
                5005,
                95,
                110,
                0,
            ),
        ] {
            let selection = p.resolve(Rank::Champion, &ids(&[id, CHAMPION]));
            assert_eq!(selection.selected, ids(&[id]));
            let result = p.project(&selection, &base, &at_rank);
            let stats = result.stats;
            assert_eq!(
                (stats.level, stats.hp, stats.experience),
                (level, hp, experience),
                "{id} at {d}"
            );
            assert_eq!(
                (
                    stats.defense,
                    stats.resist[0],
                    result.movement_bonus_percent
                ),
                (defense, resist, movement)
            );
            assert_eq!(
                [
                    stats.attacks[0].min,
                    stats.attacks[0].max,
                    stats.attacks[0].to_hit
                ],
                atk
            );
            assert!(result.suppresses_regeneration);
            assert_eq!(result.curse_immune, id == POSSESSED);
            if id == GHOSTLY {
                assert!(
                    result
                        .effects
                        .iter()
                        .any(|effect| effect.contains("66–100") && effect.contains("6.00 s"))
                );
            }
        }
    }
}

#[test]
fn roll_filters_preserve_order_and_budget() {
    let t = fixture();
    let runner = by_name(&t, "runner");
    let archer = by_name(&t, "archer");
    for d in 0..3 {
        let p = profile(&t, &runner, d);
        assert_eq!(p.roll_budget(Rank::Unique), d + 1);
        assert!(
            unavailable(&p, LIGHTNING, &[])
                .unwrap()
                .contains("excluded")
        );
        assert!(
            unavailable(&p, MULTISHOT, &[])
                .unwrap()
                .contains("multiple shots")
        );
        assert_eq!(unavailable(&p, RESISTANT, &[]).is_some(), d == 0);
        let requested = ids(&[
            LIGHTNING,
            STRONG,
            STRONG,
            CHAMPION,
            1000,
            MANA_BURN,
            SPECTRAL_HIT,
            FIRE,
        ]);
        let mut result = p.resolve(Rank::Unique, &requested);
        assert_eq!(
            result.selected,
            ids(&[STRONG, MANA_BURN, SPECTRAL_HIT][..d + 1])
        );
        assert!(
            unavailable(&p, FIRE, &result.selected)
                .unwrap()
                .contains("filled")
        );
        assert!(
            unavailable(&p, STRONG, &result.selected)
                .unwrap()
                .contains("selected")
        );
        result.selected = requested;
        let base = example_stats(d);
        assert_eq!(
            p.project(&result, &base, &base).stats.hp,
            [[396, 404], [297, 303], [198, 202]][d]
        );
    }
    let p = profile(&t, &archer, 0);
    assert_eq!(unavailable(&p, MULTISHOT, &[]), None);
    assert!(unavailable(&p, FAST, &[]).unwrap().contains("walk"));
    assert!(unavailable(&p, TELEPORT, &[]).unwrap().contains("Attack 1"));
}

#[test]
fn three_fixed_slots_are_locked_and_apply_before_two_random_slots() {
    let t = fixture();
    let named = by_name(&t, "Named");
    let p = profile(&t, &named, 2);
    assert_eq!(p.default_rank, Rank::Unique);
    assert!(!p.allow_champion);
    assert_eq!(p.roll_budget(Rank::Unique), 2);
    assert_eq!(fixed_ids(&p), ids(&[SPECTRAL_HIT, RESISTANT, STRONG]));
    assert!(unavailable(&p, STRONG, &[]).unwrap().contains("fixed"));
    let mut selection = p.resolve(Rank::Champion, &ids(&[STRONG, FIRE, STONE_SKIN, MANA_BURN]));
    assert_eq!(selection.rank, Rank::Unique);
    assert_eq!(selection.selected, ids(&[FIRE, STONE_SKIN]));
    assert_eq!(
        selection.selected.len() + selection.fixed.len(),
        MAX_MODIFIER_SLOTS
    );
    selection.fixed.clear(); // Forged input cannot remove the fixed modifiers.
    let base = example_stats(2);
    let result = p.project(&selection, &base, &base);
    // Cold becomes the second immunity. Later resistance changes are blocked, but the defense doubles.
    assert_eq!(result.stats.resist, [110, 0, 70, 70, 110, 0]);
    assert_eq!(result.stats.defense, 190);
    assert_eq!(
        result.stats.attacks[0],
        Attack {
            mode: "A1",
            min: 19,
            max: 39,
            to_hit: 166
        }
    );
    assert!(
        result
            .effects
            .iter()
            .any(|effect| effect.contains("fire and physical explosion"))
    );
    assert_eq!(base.resist, [110, 0, 50, 50, 50, 0]);
}

#[test]
fn optional_modifiers_keep_resistance_order_and_suppress_all_bonuses_at_two_immunities() {
    let t = fixture();
    let p = profile(&t, &by_name(&t, "runner"), 2);
    let base = Stats {
        resist: [0, 0, 50, 50, 50, 0],
        ..example_stats(2)
    };
    let effective = |values| {
        p.project(&p.resolve(Rank::Unique, &ids(values)), &base, &base)
            .stats
            .resist
    };
    assert_eq!(effective(&[RESISTANT, SPECTRAL_HIT]), [0, 0, 90, 90, 90, 0]);
    assert_eq!(
        effective(&[SPECTRAL_HIT, RESISTANT]),
        [0, 0, 110, 70, 110, 0]
    );
    assert_eq!(
        effective(&[FIRE, RESISTANT, MANA_BURN]),
        [0, 20, 125, 90, 90, 0]
    );
    let base = Stats {
        resist: [100, 100, 0, 0, 0, 0],
        ..base
    };
    let result = p.project(
        &p.resolve(Rank::Unique, &ids(&[FIRE, STONE_SKIN, MANA_BURN])),
        &base,
        &base,
    );
    assert_eq!(result.stats.resist, base.resist);
    assert_eq!(result.stats.defense, 190);
    assert!(
        result
            .effects
            .iter()
            .any(|effect| effect.contains("Mana drain") && effect.contains("66–100"))
    );
}

#[test]
fn installed_affixes_and_numerical_fixtures() {
    d2r_assets::gamefiles::require();
    let read = crate::game_reader(std::path::PathBuf::new());
    let t = Tables::load(&read).unwrap_or_else(|e| panic!("installed tables: {e}"));
    assert!(!t.monumod.is_empty() && !t.difficulty_levels.is_empty() && !t.superuniques.is_empty());
    let entries = t.entries();
    let entry = |name| entries.iter().find(|entry| entry.id == name).expect(name);
    let fallen = entry("fallen1");
    for d in 0..3 {
        let p = profile(&t, fallen, d);
        assert_eq!(
            (p.roll_budget(Rank::Champion), p.roll_budget(Rank::Unique)),
            (1, d + 1)
        );
        assert_eq!(
            p.candidates(Rank::Champion, &[])
                .into_iter()
                .filter(|candidate| candidate.unavailable.is_none())
                .count(),
            5
        );
        let selection = p.resolve(Rank::Champion, &ids(&[POSSESSED]));
        let base = t.stats_at(fallen.row, d, t.base_level(fallen.row, d), true);
        let rank_level = t.stats_at(
            fallen.row,
            d,
            base.level + p.selection_level_bonus(&selection),
            true,
        );
        let result = p.project(&selection, &base, &rank_level);
        assert_eq!(result.stats.hp, [[6, 24], [655, 1440], [4112, 9044]][d]);
        assert_eq!(result.stats.experience, [54, 5007, 52128][d]);
        assert_eq!(result.stats.level, [3, 38, 69][d]);
        assert!(result.curse_immune);
        if d == 2 {
            let mut scaled = base.clone();
            (scaled.hp, scaled.experience) = base.for_players(8);
            let stats = p.project(&selection, &scaled, &rank_level).stats;
            assert_eq!((stats.hp, stats.experience), ([18504, 40696], 234576));
        }
    }
    let leaper = profile(&t, entry("sandleaper1"), 2);
    assert!(unavailable(&leaper, LIGHTNING, &[]).is_some());
    let archer = profile(&t, entry("cr_archer1"), 0);
    assert!(unavailable(&archer, MULTISHOT, &[]).is_none());

    for (title, fixed) in [
        ("Griswold", &[CURSED][..]),
        ("Radament", &[FAST]),
        ("Nihlathak Boss", &[]),
    ] {
        let boss = entry(title);
        for d in 0..3 {
            let p = profile(&t, boss, d);
            assert_eq!(
                (
                    p.default_rank,
                    p.roll_budget(Rank::Champion),
                    p.roll_budget(Rank::Unique)
                ),
                (Rank::Unique, 0, d)
            );
            assert_eq!(fixed_ids(&p), ids(fixed));
        }
    }
    for name in ["bloodraven", "summoner", "andariel"] {
        let boss = entry(name);
        let p = profile(&t, boss, 2);
        let base = t.stats_at(boss.row, 2, t.base_level(boss.row, 2), true);
        let selection = p.resolve(Rank::Unique, &ids(&[STRONG, FIRE]));
        assert_eq!(selection.rank, Rank::Normal);
        assert!(selection.fixed.is_empty() && selection.selected.is_empty());
        assert_eq!(p.project(&selection, &base, &base).stats, base);
    }
    let ancient = entry("ancientbarb1");
    for d in 0..3 {
        let profile = profile(&t, ancient, d);
        assert_eq!(profile.default_rank, Rank::Unique);
        assert_eq!(profile.roll_budget(Rank::Champion), 0);
        assert_eq!(profile.roll_budget(Rank::Unique), d);
    }

    let rakanishu = entry("Rakanishu");
    let p = profile(&t, rakanishu, 2);
    let selection = p.resolve(Rank::Unique, &ids(&[LIGHTNING, STONE_SKIN, STRONG, AURA]));
    assert_eq!(fixed_ids(&p), ids(&[LIGHTNING, FAST]));
    assert_eq!(selection.selected, ids(&[STONE_SKIN, STRONG]));
    let base = t.stats_at(rakanishu.row, 2, 68, true);
    let level = t.stats_at(rakanishu.row, 2, 71, true);
    let result = p.project(&selection, &base, &level);
    assert_eq!(result.stats.resist, [65, 0, 110, 75, 40, 0]);
    assert_eq!(
        (result.stats.level, result.stats.hp, result.stats.experience),
        (71, [2112, 4648], 91295)
    );
    assert_eq!(
        (result.stats.defense, result.movement_bonus_percent),
        (1892, 100)
    );
    assert_eq!(
        result.stats.attacks[0],
        Attack {
            mode: "A1",
            min: 69,
            max: 139,
            to_hit: 4125
        }
    );
    assert_eq!(
        p.fixed
            .iter()
            .map(|modifier| modifier.label.as_str())
            .collect::<Vec<_>>(),
        ["Lightning Enchanted", "Extra Fast"]
    );
}
