//! CPU tests. The `installed_*` tests read the user's install through GameFiles (D2R_GAME_FILES) and fail
//! without it; the synthetic tests use tiny authored tables (shape only, no game values).
use crate::catalog::{EntryKind, FilterKind};
use crate::support::{NoEngine, StorageProbe, SupportLevel};
use crate::*;

fn installed() -> &'static Tables {
    static DATA: std::sync::OnceLock<Tables> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        d2r_assets::gamefiles::require();
        Tables::load(&game_reader(std::path::PathBuf::new())).unwrap_or_else(|e| panic!("installed tables: {e}"))
    })
}

fn table<'a>(lines: &'a [page::Line], title: &str) -> Option<&'a page::Table> {
    lines.iter().find_map(|line| match line {
        page::Line::Table(t) if t.title == title => Some(t),
        _ => None,
    })
}

fn tips<'a>(lines: &'a [page::Line], title: &str) -> impl Iterator<Item = &'a str> {
    table(lines, title).into_iter().flat_map(|t| {
        t.tip.iter().chain(t.row_tips.values()).map(String::as_str)
    })
}

#[test]
fn apply_ratio_matches_the_classic_branches() {
    assert_eq!(stats::apply_ratio(133, 120, 100), 159);
    assert_eq!(stats::apply_ratio(285, 120, 100), 342);
    assert_eq!(stats::apply_ratio(5, 0, 100), 0);
    assert_eq!(stats::apply_ratio(5, 7, 0), 0);
    // large multiplier branch: value * (mult / div)
    assert_eq!(stats::apply_ratio(10, 200_000, 100), 20_000);
}

fn synthetic() -> Tables {
    synthetic_with(&[])
}

#[test]
fn indirect_links_keep_provenance_and_unknowns_through_cycles() {
    use crate::page::{Inputs, lines};
    let t = synthetic_with(&[
        (tables::SKILLS, "skill\tsrvmissile\tauratargetstate\taurastat1\taurastatcalc1\tauralencalc\nSk\tParent\tRot\tvelocitypercent\t-par1\tln12\n"),
        (tables::MISSILES, "Missile\tEType\tSubMissile1\tHitSubMissile1\tExplosionMissile\tCltHitSubMissile1\tELen\nParent\t\tChild\tGone\tGlow\tVisualOnly\nChild\tpois\tParent\t\t\t\t75\nGlow\tltng\nVisualOnly\tfire\n"),
        (tables::STATES, "state\tstat\tcurse\nRot\tvelocitypercent\t1\n"),
    ]);
    let monster = &t.entries()[0];
    let rows = lines(&t, &t.info(monster, &NoEngine), &Inputs::default());
    let has = |s: &str| tips(&rows, "Skills").any(|tip| tip.contains(s));
    assert!(has("Modifier velocitypercent, formula -par1"));
    assert!(has("states.txt[Rot].stat"));
    assert!(has("skills.txt[Sk].auratargetstate"));
    assert!(has("State duration formula ln12"));
    assert!(has("missiles.txt[Parent].SubMissile1"));
    assert!(has("missiles.txt[Child].SubMissile1"));
    assert!(has("Unknown missile Gone [missiles.txt[Parent].HitSubMissile1]"));
    assert!(has("Child base elemental duration 75 frames"));
    assert!(has("Visual impact Glow [missiles.txt[Parent].ExplosionMissile]"));
    assert!(!has("VisualOnly"));
    assert_eq!(tips(&rows, "Skills").map(|tip| tip.matches("missiles.txt[Parent].SubMissile1").count()).sum::<usize>(), 1);
}

#[test]
fn installed_indirect_bestiary_effects_use_the_ordinary_stats_lines() {
    use crate::page::{Inputs, lines};
    let t = installed();
    let es = t.entries();
    let page = |id| {
        let e = es.iter().find(|entry| entry.id == id).unwrap();
        lines(&t, &t.info(e, &NoEngine), &Inputs::default())
    };
    let has = |rows: &[page::Line], s: &str| tips(rows, "Skills").any(|tip| tip.contains(s));
    let witch = page("succubus1");
    assert!(has(&witch, "Modifier skill_armor_percent, formula -ln56"));
    assert!(has(&witch, "State stat skill_armor_percent [states.txt[defense_curse].stat]"));
    assert!(has(&witch, "State modifiers are unknown for blood_mana"));
    let diablo = page("diablo");
    assert!(has(&diablo, "missiles.txt[diabwallmaker].SubMissile1"));
    assert!(has(&diablo, "missiles.txt[vampirefirewallmaker].SubMissile1"));
    let shaman = page("fallenshaman1");
    assert!(has(&shaman, "Visual impact shamanexp [missiles.txt[shafire1].ExplosionMissile]"));
    let duriel = page("duriel");
    assert!(has(&duriel, "State stat velocitypercent [states.txt[holywindcold].stat]"));
    assert!(has(&duriel, "Modifier attackrate, formula -dm34"));
}

/// The synthetic tables with some files replaced (path, text).
fn synthetic_with(over: &[(&'static str, &'static str)]) -> Tables {
    let mut files: std::collections::HashMap<&str, &str> = [
        (tables::MONSTATS, "Id\tNameStr\tMonStatsEx\tMonType\tenabled\tLevel\tLevel(N)\tLevel(H)\tnoRatio\tboss\tminHP\tmaxHP\tAC\tExp\tA1MinD\tA1MaxD\tA1TH\tMinHP(N)\tMaxHP(N)\tResFi(N)\tSkill1\tSk1mode\tSk1lvl\tMonSound\tVelocity\tRun\tkillable\tAlign\n\
a1\tNameA\ta1\tt1\t1\t2\t30\t60\t\t\t10\t20\t30\t40\t5\t9\t50\t11\t22\t75\tSk\tS1\t3\tsnd\t3\t6\t1\t0\n\
b1\tNameB\tb1\tt2\t1\t5\t5\t5\t1\t1\t100\t100\t0\t0\t\t\t\t\t\t\t\t\t\t\t2\t2\t1\t1\n"),
        (tables::MONSTATS2, "Id\tmNU\tmWL\tmA1\tmS1\tdNU\tRHv\n a1\t1\t1\t1\t1\t8\t\"axe,mac\"\nb1\t1\t\t\t\t8\t\n"),
        (tables::MONLVL, "Level\tHP\tHP(N)\tAC\tXP\tDM\tTH\n0\t1\t1\t1\t1\t1\t1\n1\t50\t60\t50\t50\t50\t50\n2\t200\t300\t100\t300\t200\t100\n"),
        (tables::LEVELS, "Name\tId\tAct\tLevelName\tMonLvl\tMonLvlEx(N)\tMonLvlEx(H)\tmon1\tnmon1\tumon1\nX\t7\t1\tLevel Seven\t2\t31\t61\ta1\ta1\t\n"),
        (tables::MONTYPE, "type\tequiv1\tequiv2\tequiv3\tstrplur\nt1\tt0\t\t\t\nt0\t\t\t\t\n"),
        (tables::SKILLS, "skill\tsrvdofunc\tEType\tsrvmissile\nSk\t85\tfire\tmis\n"),
        (tables::MISSILES, "Missile\tEType\nmis\tfire\n"),
        (tables::MONSOUNDS, "Id\tAttack1\tDeathSound\nsnd\tatk\tgone\n"),
        (tables::MONUMOD, "uniquemod\tid\tconstants\nm0\t0\t10\nm1\t1\t20\nm2\t2\t30\nm3\t3\t40\nm4\t4\t50\nm5\t5\t60\nm6\t6\t70\nm7\t7\t80\nm8\t8\t90\nm9\t9\t100\n"),
        (tables::SOUNDS, "Sound\tFileName\natk\tmonster\\a\\atk.flac\n"),
        (tables::STR_MONSTERS, "[{\"Key\":\"NameA\",\"enUS\":\"Alpha\"}]"),
        (tables::STR_LEVELS, "[{\"Key\":\"Level Seven\",\"enUS\":\"The Seventh\"}]"),
        (tables::DESECRATED, "{\"desecrated_zones\":[{\"game_difficulties\":{\"expansion\":{\"normal\":{\"defaults\":{\"bound_incl_min\":1,\"bound_incl_max\":2,\"boost_level\":2,\"boost_experience_percent\":25,\"difficulty_scale\":3}}}},\"zones\":[{\"id\":\"Z\",\"levels\":[{\"level_id\":7}]}]}]}"),
    ]
    .into_iter()
    .collect();
    for (k, v) in over {
        files.insert(k, v);
    }
    let read = move |p: &str| files.get(p).map(|s| s.as_bytes().to_vec()).ok_or_else(|| format!("{p}: absent"));
    Tables::load(&read).unwrap()
}

#[test]
fn synthetic_stats_spawns_and_support() {
    let t = synthetic();
    let es = t.entries();
    assert_eq!(es.len(), 2);
    let a = &es[0];
    assert_eq!(a.label(), "Alpha");
    assert_eq!(es[1].label(), "[b1]");
    assert!(a.acts.contains(&2));
    // Normal: level 2 -> HP 200 %, AC 100 %, XP 300 %, DM 200 %, TH 100 %.
    let s = t.stats_at(a.row, 0, 2, false);
    assert_eq!((s.hp, s.defense, s.experience), ([20, 40], 30, 120));
    assert_eq!((s.attacks[0].min, s.attacks[0].max, s.attacks[0].to_hit), (10, 18, 50));
    // Nightmare at level 1: HP(N) 60 %.
    let n = t.stats_at(a.row, 1, 1, false);
    assert_eq!((n.hp, n.resist[2]), ([6, 13], 75));
    // noRatio keeps the table hp; boss + noRatio never uses the area level.
    let b = t.stats_at(es[1].row, 0, 2, false);
    assert_eq!(b.hp, [100, 100]);
    assert!(!t.uses_area_level(es[1].row, 1) && t.uses_area_level(a.row, 1));
    let info = t.info(a, &NoEngine);
    assert_eq!(info.montype, vec!["t1", "t0"]);
    assert_eq!(info.spawns.len(), 1);
    assert_eq!(info.spawns[0].name, "The Seventh");
    assert_eq!(info.spawns[0].lists, vec!["mon", "nmon"]);
    assert_eq!(info.spawns[0].area_level, [2, 31, 61]);
    assert_eq!(info.spawns[0].terror_zone.as_deref(), Some("Z"));
    assert_eq!(info.modes.iter().map(|m| m.token).collect::<Vec<_>>(), vec!["NU", "WL", "A1", "S1"]);
    assert_eq!(info.components[0].slot, "RH");
    assert_eq!(info.components[0].choices.len(), 2);
    assert_eq!(info.skills[0].srvdofunc, Some(85));
    assert_eq!(info.skills[0].missile_etypes, vec!["fire"]);
    assert_eq!(info.sounds.len(), 2);
    assert!(info.sounds[1].file.is_none());
    // No HD model entry in the synthetic tables -> None, with the sound row failure named.
    assert_eq!(info.support.level, SupportLevel::None);
    assert!(info.support.reasons().iter().any(|r| r.contains("gone (no sounds.txt row)")), "{:?}", info.support.reasons());
    let tz = t.terror.as_ref().unwrap();
    assert_eq!(tz.level_in(0, 2), Some(2));
    assert_eq!(tz.level_in(0, 3), None);
    assert_eq!(tz.level_in(1, 1), None);
}

#[test]
fn filter_rules() {
    let t = synthetic();
    let es = t.entries();
    let named = Filter::default();
    assert!(named.matches(&es[0], None));
    assert!(!named.matches(&es[1], None), "a row without an in-game name is hidden by default");
    assert!(Filter { kind: FilterKind::All, search: String::new() }.matches(&es[1], None));
    assert!(Filter { kind: FilterKind::Act(2), search: String::new() }.matches(&es[0], None));
    assert!(!Filter { kind: FilterKind::Act(1), search: String::new() }.matches(&es[0], None));
    assert!(Filter { kind: FilterKind::Named, search: "alp".into() }.matches(&es[0], None));
    assert!(Filter { kind: FilterKind::Named, search: "a1".into() }.matches(&es[0], None), "search also matches the id");
    assert!(!Filter { kind: FilterKind::Named, search: "zzz".into() }.matches(&es[0], None));
    assert!(Filter { kind: FilterKind::Support(SupportLevel::Partial), search: String::new() }.matches(&es[0], Some(SupportLevel::Partial)));
    assert!(!Filter { kind: FilterKind::Support(SupportLevel::Full), search: String::new() }.matches(&es[0], Some(SupportLevel::Partial)));
}

/// The installed Hell Bovine on Normal: level 28, 159 .. 342 hp (the same numbers as
/// map_monsters's installed_hell_bovine_hp).
#[test]
fn installed_hell_bovine_stats() {
    let t = installed();
    let e = t.entries().into_iter().find(|e| e.id == "hellbovine").expect("hellbovine row");
    let s = t.base_stats(&e, false);
    assert_eq!((s[0].level, s[0].hp), (28, [159, 342]));
    let info = t.info(&e, &NoEngine);
    assert_eq!((info.velocity, info.run), (5, 5));
    assert_eq!(info.hd_dir.as_deref(), Some("hellbovine"));
    println!("{:?}\n{:?}", s[0], info.support);
}

#[test]
fn installed_catalogue_and_names() {
    let t = installed();
    assert!(t.missing.is_empty(), "missing inputs: {:?}", t.missing);
    let es = t.entries();
    let monsters = es.iter().filter(|e| e.kind == EntryKind::Monster).count();
    let su = es.iter().filter(|e| e.kind == EntryKind::SuperUnique).count();
    let named = es.iter().filter(|e| Filter::default().matches(e, None)).count();
    println!("entries {} (monstats {monsters}, superuniques {su}), shown by default {named}", es.len());
    assert!(monsters > 700 && su > 50 && named > 300);
    for name in ["Clay Golem", "Blood Golem", "Iron Golem", "Fire Golem"] {
        let id = name.replace(' ', "").to_ascii_lowercase();
        let entry = es.iter().find(|e| e.id == id).unwrap();
        assert_eq!(entry.label(), name);
        assert!(Filter { kind: FilterKind::Named, search: name.into() }.matches(entry, None));
    }
    let sk = es.iter().find(|e| e.id == "skeleton1").unwrap();
    assert_eq!(sk.label(), "Skeleton");
    assert!(sk.acts.contains(&1));
    let info = t.info(sk, &NoEngine);
    assert!(info.type_flags.contains(&"Undead"));
    assert!(info.montype.iter().any(|m| m == "undead"), "{:?}", info.montype);
    assert!(info.skills.iter().any(|s| s.skill == "SkeletonRaise"));
    assert!(info.modes.iter().any(|m| m.token == "A1" && m.clip == "attack1"));
    // Tristram (levels.txt Id 38) lists skeleton2 in the installed table.
    let sk2 = es.iter().find(|e| e.id == "skeleton2").unwrap();
    let i2 = t.info(sk2, &NoEngine);
    assert!(i2.spawns.iter().any(|s| s.level_id == 38 && s.name == "Tristram"), "{:?}", i2.spawns.iter().map(|s| &s.name).collect::<Vec<_>>());
    // A super unique: Bishibosh (class fallenshaman1).
    let b = es.iter().find(|e| e.kind == EntryKind::SuperUnique && e.id == "Bishibosh").unwrap();
    assert_eq!(b.label(), "Bishibosh");
    assert_eq!(t.monstats.get(b.row, "Id"), "fallenshaman1");
}

#[test]
fn installed_overview_resolves_monster_type_from_original_parents() {
    let t = installed();
    let entries = t.entries();
    for (id, label, class) in [
        ("bloodlord1", "Moon Lord", "Demon"),
        ("bloodlord6", "Moon Lord", "Demon"),
        ("frozenhorror2", "Frozen Terror", "-"),
    ] {
        let entry = entries.iter().find(|entry| entry.id == id).unwrap();
        assert_eq!(entry.name.as_deref(), Some(label));
        let info = t.info(entry, &NoEngine);
        let lines = page::lines(t, &info, &page::Inputs::default());
        assert!(lines.iter().any(|line| matches!(line, page::Line::Kv(key, value, _) if key == "Type" && value == class)));
        assert!(lines.iter().all(|line| !matches!(line, page::Line::Kv(key, ..) if matches!(key.as_str(), "Id" | "AI" | "Other categories"))));
        eprintln!("Overview type {label} [{id}] {:?} -> {class}", info.montype);
    }
}

#[test]
fn installed_act_one_preset_placements_appear_on_the_stats_page() {
    use crate::page::{self, Inputs, Line};
    let t = installed();
    let entries = t.entries();
    let row = |id: &str, kind| entries.iter().find(|entry| entry.id.eq_ignore_ascii_case(id) && entry.kind == kind).unwrap();
    let monster = EntryKind::Monster;
    let named = EntryKind::SuperUnique;

    let anda = t.info(row("andariel", monster), &NoEngine);
    let [marker] = anda.preset_placements.as_slice() else { panic!("Andariel: {:?}", anda.preset_placements); };
    assert_eq!(t.levels.int(marker.level_row, "Id"), 37);
    assert_eq!(marker.file, "Act1/Catacomb/Andy3.ds1");
    assert_eq!(marker.positions, [[46, 46]]);
    assert_eq!(marker.difficulties, [true; 3]);

    let lines = page::lines(t, &anda, &Inputs::default());
    let locations = table(&lines, "Spawn locations").unwrap();
    for diff in ["Normal", "Nightmare", "Hell"] {
        assert!(locations.cell("Catacombs Level 4 (preset)", diff).unwrap().parse::<i32>().is_ok());
    }
    assert!(tips(&lines, "Spawn locations").any(|tip| tip.contains("Andy3.ds1 at (46, 46)")));
    let ash = t.info(row("Boneash", named), &NoEngine);
    assert!(ash.preset_placements.iter().any(|p| t.levels.int(p.level_row, "Id") == 33 && p.positions == [[66, 63]]));
    let countess = t.info(row("The Countess", named), &NoEngine);
    assert_eq!(countess.preset_placements.iter().map(|p| (t.levels.int(p.level_row, "Id"), p.positions.as_slice())).collect::<Vec<_>>(),
        [(25, [[21, 70]].as_slice()), (25, [[65, 15]].as_slice())]);
    let griswold = t.info(row("Griswold", named), &NoEngine);
    assert!(griswold.preset_placements.iter().any(|p| t.levels.int(p.level_row, "Id") == 38 && p.positions == [[131, 191]]));
    let original_class = t.info(row("griswold", monster), &NoEngine);
    assert!(original_class.preset_placements.is_empty() && original_class.presets.is_empty());
    let akara = t.info(row("akara", monster), &NoEngine);
    assert_eq!(akara.preset_placements.len(), 4);
    assert!(akara.preset_placements.iter().all(|p| t.levels.int(p.level_row, "Id") == 1 && p.difficulties == [true; 3]));
    assert!(akara.preset_placements.iter().any(|p| p.file.ends_with("TownS1.ds1") && p.positions == [[192, 101]]));

    let skeleton = t.info(row("skeleton2", monster), &NoEngine);
    assert!(skeleton.spawns.iter().any(|spawn| spawn.level_id == 38));
    assert!(skeleton.preset_placements.is_empty());
    let lines = page::lines(&t, &skeleton, &Inputs::default());
    assert!(table(&lines, "Spawn locations").unwrap().cell("Tristram (Act 1)", "Normal").is_some());

    let diablo = t.info(row("diablo", monster), &NoEngine);
    assert!(diablo.preset_placements.is_empty());
    let lines = page::lines(&t, &diablo, &Inputs::default());
    assert!(lines.iter().any(|line| matches!(line, Line::Text(text, _) if text.contains("Exact location unknown"))));
    println!("BE1 preset witnesses: Andariel {:?}; Bone Ash {:?}; Countess {:?}; Griswold {:?}; Akara {:?}",
        anda.preset_placements, ash.preset_placements, countess.preset_placements, griswold.preset_placements, akara.preset_placements);
}

#[test]
fn installed_blood_raven_uses_the_burial_grounds_preset() {
    let t = installed();
    let preset = (0..t.monpreset.len()).filter(|&row| t.monpreset.get(row, "Act") == "1").nth(12).unwrap();
    assert_eq!(t.monpreset.get(preset, "Place"), "place_bloodraven");
    assert_eq!(t.monplace.get(5, "code"), "place_bloodraven");

    let entry = t.entries().into_iter()
        .find(|entry| entry.kind == EntryKind::Monster && entry.id == "bloodraven")
        .expect("Blood Raven catalogue entry");
    assert!(entry.spawns && entry.acts.contains(&1));
    let info = t.info(&entry, &NoEngine);
    assert!(info.spawns.is_empty());
    assert_eq!(info.presets, [1]);
    let [marker] = info.preset_placements.as_slice() else {
        panic!("Blood Raven: {:?}", info.preset_placements);
    };
    assert_eq!(t.levels.int(marker.level_row, "Id"), 17);
    assert_eq!(marker.file, "Act1/Graveyard/gravey.ds1");
    assert_eq!(marker.positions, [[48, 74]]);
    assert_eq!(marker.difficulties, [true; 3]);
    assert!(marker.piece_local);

    let lines = page::lines(t, &info, &page::Inputs::default());
    let locations = table(&lines, "Spawn locations").unwrap();
    for (difficulty, level) in [("Normal", "3"), ("Nightmare", "36"), ("Hell", "80")] {
        assert_eq!(locations.cell("Burial Grounds (preset)", difficulty), Some(level));
    }
    assert!(tips(&lines, "Spawn locations").any(|tip| {
        tip.contains("relative to the piece") && tip.contains("Act1/Graveyard/gravey.ds1 at (48, 74)")
    }));
    println!("Blood Raven preset: Burial Grounds (17), area levels 3/36/80, {marker:?}");
}

#[test]
fn installed_minions_label_shows_the_selected_difficulty_pack_size() {
    let t = installed();
    let entries = t.entries();
    for (id, expected) in [
        ("Ancient Kaa the Soulless", ["3", "4", "5"]),
        ("Frozenstein", ["5-6", "6-7", "7-8"]),
        ("Griswold", ["0", "0", "0"]),
    ] {
        let entry = entries.iter().find(|e| e.kind == EntryKind::SuperUnique && e.id == id).unwrap();
        let info = t.info(entry, &NoEngine);
        for (difficulty, count) in expected.into_iter().enumerate() {
            let lines = page::lines(t, &info, &page::Inputs { difficulty, ..Default::default() });
            let shown = lines.iter().find_map(|line| match line {
                page::Line::Kv(label, value, _) if label == "Minions" => Some(value.as_str()),
                _ => None,
            });
            assert_eq!(shown, Some(count), "{id}, difficulty {difficulty}");
        }
    }
}

#[test]
fn installed_act_two_presets_keep_area_and_room_coordinates_distinct() {
    use crate::page::{self, Inputs, Line};
    let t = installed();
    let entries = t.entries();
    let row = |id: &str, kind| entries.iter().find(|e| e.id.eq_ignore_ascii_case(id) && e.kind == kind).unwrap();
    let info = |id, kind| t.info(row(id, kind), &NoEngine);
    let atma = info("atma", EntryKind::Monster);
    let town = &atma.preset_placements;
    assert_eq!(town.len(), 2, "{town:?}");
    assert!(town.iter().all(|p| t.levels.int(p.level_row, "Id") == 40 && !p.piece_local && p.difficulties == [true; 3]));
    assert!(town[0].file.ends_with("LutW.ds1") && town[1].file.ends_with("LutN.ds1"));
    assert!(town.iter().all(|p| p.positions == [[131, 44]]));
    let summoner = info("summoner", EntryKind::Monster);
    let platform = &summoner.preset_placements;
    assert_eq!(platform.len(), 4, "{platform:?}");
    assert!(platform.iter().all(|p| t.levels.int(p.level_row, "Id") == 74 && p.piece_local && p.difficulties == [true; 3]));
    assert_eq!(platform.iter().map(|p| p.positions[0]).collect::<Vec<_>>(), [[35, 20], [20, 35], [20, 20], [20, 30]]);
    let page = page::lines(&t, &summoner, &Inputs { difficulty: 2, ..Default::default() });
    assert!(tips(&page, "Spawn locations").any(|s| s.contains("positions can vary with the map seed")));
    assert!(tips(&page, "Spawn locations").any(|s| s.contains("Preset piece Act2/Arcane/SummW.ds1 at (35, 20)")));

    let duriel = info("duriel", EntryKind::Monster);
    let [lair] = duriel.preset_placements.as_slice() else { panic!("{:?}", duriel.preset_placements); };
    assert_eq!(t.levels.int(lair.level_row, "Id"), 73);
    assert_eq!(lair.file, "Act2/Tomb/Duriel.ds1");
    assert_eq!(lair.positions, [[135, 218]]);
    assert!(!lair.piece_local && lair.difficulties == [true; 3]);
    for (key, level, first, variants) in [
        ("Radament", 49, [37, 18], 4),
        ("Leatherarm", 59, [61, 60], 4),
        ("Bloodwitch the Wild", 60, [50, 43], 4),
        ("Fangskin", 61, [71, 71], 1),
        ("Coldworm the Burrower", 64, [17, 22], 1),
    ] {
        let placements = info(key, EntryKind::SuperUnique).preset_placements;
        assert_eq!(placements.len(), variants, "{key}");
        assert_eq!(placements[0].positions, [first], "{key}");
        assert!(placements.iter().all(|p| t.levels.int(p.level_row, "Id") == level && p.piece_local), "{key}");
    }
    assert!(info("radament", EntryKind::Monster).preset_placements.is_empty());
    let fire_tower = info("firetower", EntryKind::Monster);
    let [viper_entrance] = fire_tower.preset_placements.as_slice() else {
        panic!("{:?}", fire_tower.preset_placements);
    };
    assert_eq!(t.levels.int(viper_entrance.level_row, "Id"), 45);
    assert_eq!(viper_entrance.file, "Act2/Outdoors/Viper1.ds1");
    assert_eq!(viper_entrance.positions, [[43, 58], [13, 63]]);
    assert!(viper_entrance.piece_local);

    let wraith = info("wraith3", EntryKind::Monster);
    assert!(wraith.spawns.iter().any(|s| s.level_id == 74));
    assert!(wraith.preset_placements.is_empty());
    let kaa = info("Ancient Kaa the Soulless", EntryKind::SuperUnique);
    assert!(kaa.preset_placements.is_empty());
    let page = page::lines(&t, &kaa, &Inputs::default());
    assert!(page.iter().any(|line| matches!(line, Line::Text(text, _) if text.contains("Exact location unknown"))));
    for entry in &entries {
        for p in t.preset_placements.for_entry(entry).iter().filter(|p| t.levels.get(p.level_row, "Act") == "1") {
            println!("Act II authored {} {:?}: level {} {} at {:?}", entry.id, entry.kind, t.levels.get(p.level_row, "Id"), p.file, p.positions);
        }
    }
}

#[test]
fn installed_act_three_presets_follow_layout_and_actor_identity() {
    use crate::page::{self, Inputs};

    let t = installed();
    let entries = t.entries();
    let info = |id: &str, kind| {
        let entry = entries.iter().find(|e| e.kind == kind && e.id.eq_ignore_ascii_case(id))
            .unwrap_or_else(|| panic!("missing catalogue entry {id}"));
        t.info(entry, &NoEngine)
    };

    for (id, kind, area, piece_local, filename, positions) in [
        ("ormus", EntryKind::Monster, 75, false, "DockTown3.ds1", &[[118, 85]][..]),
        ("Stormtree", EntryKind::SuperUnique, 78, true, "TravL.ds1", &[[153, 18], [163, 23]]),
        ("Ismail Vilehand", EntryKind::SuperUnique, 83, true, "TravN.ds1", &[[58, 98]]),
        ("Geleb Flamefinger", EntryKind::SuperUnique, 83, true, "TravN.ds1", &[[62, 94]]),
        ("Toorc Icefist", EntryKind::SuperUnique, 83, true, "TravN.ds1", &[[63, 88]]),
        ("Web Mage the Burning", EntryKind::SuperUnique, 85, true, "LairNWMage.ds1", &[[41, 60], [18, 41], [51, 62]]),
        ("Witch Doctor Endugu", EntryKind::SuperUnique, 91, false, "DungRm1B.ds1", &[[20, 20], [14, 184], [11, 28], [187, 187], [175, 35], [28, 183]]),
        ("Icehawk Riftwing", EntryKind::SuperUnique, 92, true, "SewerWDrain.ds1", &[[30, 13], [35, 50], [13, 35], [50, 30]]),
        ("Sarina the Battlemaid", EntryKind::SuperUnique, 94, false, "Temple0.ds1", &[[50, 55], [55, 50], [80, 90]]),
        ("mephisto", EntryKind::Monster, 102, false, "MephComp.ds1", &[[40, 65]]),
        ("Bremm Sparkfist", EntryKind::SuperUnique, 102, false, "MephComp.ds1", &[[120, 70]]),
        ("Maffer Dragonhand", EntryKind::SuperUnique, 102, false, "MephComp.ds1", &[[103, 123]]),
        ("Wyand Voidfinger", EntryKind::SuperUnique, 102, false, "MephComp.ds1", &[[103, 18]]),
    ] {
        let placements = info(id, kind).preset_placements;
        assert_eq!(placements.len(), positions.len(), "{id}: {placements:?}");
        assert!(placements[0].file.ends_with(filename), "{id}: {placements:?}");
        for (placement, point) in placements.iter().zip(positions) {
            assert_eq!(t.levels.int(placement.level_row, "Id"), area, "{id}");
            assert_eq!(placement.piece_local, piece_local, "{id}");
            assert_eq!(placement.difficulties, [true; 3], "{id}");
            assert_eq!(placement.positions, [*point], "{id}");
        }
    }

    for id in ["natalya", "compellingorb", "hratli", "ubermephisto"] {
        assert!(info(id, EntryKind::Monster).preset_placements.is_empty(), "{id}");
    }
    let stormtree = info("Stormtree", EntryKind::SuperUnique);
    let lines = page::lines(&t, &stormtree, &Inputs { difficulty: 1, ..Default::default() });
    assert!(tips(&lines, "Spawn locations").any(|s| s.contains("Preset piece Act3/Jungle/TravL.ds1 at (153, 18)")));
    let mephisto = info("mephisto", EntryKind::Monster);
    let lines = page::lines(&t, &mephisto, &Inputs { difficulty: 2, ..Default::default() });
    assert!(tips(&lines, "Spawn locations").any(|s| s.contains("\nAct3/Travincal/MephComp.ds1 at (40, 65)")));

    for entry in &entries {
        for p in t.preset_placements.for_entry(entry).iter().filter(|p| t.levels.get(p.level_row, "Act") == "2") {
            println!("Act III authored {} {:?}: level {} {} count {}", entry.id, entry.kind, t.levels.int(p.level_row, "Id"), p.file, p.positions.len());
        }
    }
}

#[test]
fn installed_act_four_presets_keep_quest_spawns_unresolved() {
    use crate::page::{self, Inputs, Line};

    let t = installed();
    let entries = t.entries();
    let info = |id: &str, kind| {
        let row = entries.iter().find(|e| e.kind == kind && e.id.eq_ignore_ascii_case(id))
            .unwrap_or_else(|| panic!("missing catalogue entry {id}"));
        t.info(row, &NoEngine)
    };
    let monster = |id| info(id, EntryKind::Monster);
    for (id, point) in [
        ("jamella", [83, 58]),
        ("cain4", [21, 28]),
        ("halbu", [83, 23]),
        ("tyrael2", [20, 20]),
    ] {
        let placements = monster(id).preset_placements;
        let [p] = placements.as_slice() else { panic!("{id}: {placements:?}") };
        assert_eq!(t.levels.int(p.level_row, "Id"), 103, "{id}");
        assert_eq!(p.file, "Act4/Fort/Fortress.ds1", "{id}");
        assert_eq!(p.positions, [point], "{id}");
        assert!(!p.piece_local && p.difficulties == [true; 3], "{id}");
    }
    let izual = monster("izual");
    let [p] = izual.preset_placements.as_slice() else { panic!("{:?}", izual.preset_placements) };
    assert_eq!(t.levels.int(p.level_row, "Id"), 105);
    assert_eq!(p.file, "Act4/Mesa/Mid08X08Izual.ds1");
    assert_eq!(p.positions, [[18, 18]]);
    assert!(p.piece_local && p.difficulties == [true; 3]);
    let page = page::lines(&t, &izual, &Inputs { difficulty: 1, ..Default::default() });
    assert!(tips(&page, "Spawn locations").any(|s| s.contains("Preset piece Act4/Mesa/Mid08X08Izual.ds1 at (18, 18)")));

    let hephasto = info("The Feature Creep", EntryKind::SuperUnique);
    let [west, east] = hephasto.preset_placements.as_slice() else { panic!("{:?}", hephasto.preset_placements) };
    for (p, file, pos) in [(west, "ForgeW.ds1", [48, 58]), (east, "ForgeE.ds1", [65, 60])] {
        assert_eq!(t.levels.int(p.level_row, "Id"), 107);
        assert!(p.file.ends_with(file), "{:?}", p.file);
        assert_eq!(p.positions, [pos]);
        assert!(p.piece_local && p.difficulties == [true; 3]);
    }
    let maw = monster("regurgitator3");
    assert_eq!(maw.preset_placements.len(), 2);
    assert_eq!(maw.preset_placements[0].positions, [[33, 33], [53, 23], [43, 53]]);
    assert!(maw.preset_placements.iter().all(|p| p.piece_local && t.levels.int(p.level_row, "Id") == 106));
    assert!(maw.spawns.iter().any(|s| !s.lists.is_empty()));

    for id in ["izualghost", "uberizual", "diablo"] {
        assert!(monster(id).preset_placements.is_empty(), "{id}");
    }
    for id in ["Infector of Souls", "Lord De Seis", "Grand Vizier of Chaos"] {
        assert!(info(id, EntryKind::SuperUnique).preset_placements.is_empty(), "{id}");
    }
    let diablo = monster("diablo");
    let page = page::lines(&t, &diablo, &Inputs::default());
    assert!(page.iter().any(|line| matches!(line, Line::Text(text, _) if text.contains("Exact location unknown"))));

    for entry in &entries {
        for p in t.preset_placements.for_entry(entry).iter().filter(|p| t.levels.get(p.level_row, "Act") == "3") {
            println!("Act IV authored {} {:?}: level {} {} count {}", entry.id, entry.kind, t.levels.int(p.level_row, "Id"), p.file, p.positions.len());
        }
    }
}

#[test]
fn installed_act_five_presets_keep_forms_and_layout_variants_separate() {
    use crate::page::{self, Inputs};
    use std::collections::BTreeSet;

    let t = installed();
    let entries = t.entries();
    let info = |id: &str, kind| {
        let entry = entries.iter().find(|e| e.kind == kind && e.id.eq_ignore_ascii_case(id))
            .unwrap_or_else(|| panic!("missing catalogue entry {id}"));
        t.info(entry, &NoEngine)
    };
    let monster = |id| info(id, EntryKind::Monster);
    let unique = |id| info(id, EntryKind::SuperUnique);
    let area_id = |row| t.levels.int(row, "Id");

    for (id, kind, area, room, filename, point) in [
        ("malah", EntryKind::Monster, 109, false, "townWest.ds1", [82, 30]),
        ("Siege Boss", EntryKind::SuperUnique, 110, true, "strip13.ds1", [26, 114]),
        ("Dac Farren", EntryKind::SuperUnique, 110, true, "strip06.ds1", [56, 102]),
        ("Megaflow Rectifier", EntryKind::SuperUnique, 111, true, "siege2barricade.ds1", [9, 59]),
        ("Eyeback Unleashed", EntryKind::SuperUnique, 111, true, "Brdr32x16top.ds1", [72, 26]),
        ("Sharp Tooth Sayer", EntryKind::SuperUnique, 111, true, "SharpToothAA.ds1", [45, 47]),
        ("Threash Socket", EntryKind::SuperUnique, 112, true, "NorthEntrance_Dirt.ds1", [93, 55]),
        ("Frozenstein", EntryKind::SuperUnique, 114, true, "RiverIce01.ds1", [63, 267]),
        ("Bonesaw Breaker", EntryKind::SuperUnique, 115, true, "IceWtheme.ds1", [46, 15]),
        ("Snapchip Shatter", EntryKind::SuperUnique, 119, true, "poolroom01.ds1", [145, 134]),
        ("Pindleskin", EntryKind::SuperUnique, 121, false, "tempEnter.ds1", [58, 35]),
        ("baalthrone", EntryKind::Monster, 131, false, "wthrone.ds1", [90, 11]),
        ("baalcrab", EntryKind::Monster, 132, false, "wstone01.ds1", [135, 160]),
    ] {
        let placements = info(id, kind).preset_placements;
        assert!(!placements.is_empty(), "{id}");
        assert!(placements.iter().any(|p| p.file.ends_with(filename) && p.positions.contains(&point)), "{id}: {placements:?}");
        assert!(placements.iter().all(|p|
            area_id(p.level_row) == area && p.piece_local == room && p.difficulties == [true; 3]
        ), "{id}: {placements:?}");
    }
    assert_eq!(unique("Frozenstein").preset_placements.len(), 8);
    assert_eq!(unique("Snapchip Shatter").preset_placements.len(), 6);
    assert_eq!(unique("Sharp Tooth Sayer").preset_placements.len(), 8);
    let taunt = monster("baaltaunt");
    assert_eq!(taunt.preset_placements.len(), 24);
    assert!(taunt.preset_placements.iter().all(|p| p.piece_local));
    assert_eq!(taunt.preset_placements.iter().map(|p| area_id(p.level_row)).collect::<BTreeSet<_>>(), BTreeSet::from([128, 129, 130]));
    let spotters = monster("catapultspotter1").preset_placements;
    assert!(spotters.iter().any(|p| area_id(p.level_row) == 117 && p.file.ends_with("snowbarrAA1.ds1")));
    assert!(spotters.iter().all(|p| !p.file.ends_with("barrAA2.ds1") && !p.file.ends_with("barrBB3.ds1")));

    for id in ["nihlathak", "nihlathakboss", "ancientstatue1", "ancientstatue2", "ancientstatue3",
        "ancientbarb1", "ancientbarb2", "ancientbarb3", "uberbaal"] {
        assert!(monster(id).preset_placements.is_empty(), "{id}");
    }
    for id in ["Baal Subject 5", "Blaze Ripper"] {
        assert!(unique(id).preset_placements.is_empty(), "{id}");
    }
    let shenk = unique("Siege Boss");
    let lines = page::lines(&t, &shenk, &Inputs { difficulty: 2, ..Default::default() });
    assert!(tips(&lines, "Spawn locations").any(|s| s.contains("Preset piece Expansion/Siege/strip13.ds1 at (26, 114)")));

    for entry in &entries {
        for p in t.preset_placements.for_entry(entry).iter().filter(|p| t.levels.get(p.level_row, "Act") == "4") {
            println!("Act V authored {} {:?}: level {} {} count {}", entry.id, entry.kind, area_id(p.level_row), p.file, p.positions.len());
        }
    }
}

#[test]
fn installed_terror_zone_rules() {
    let t = installed();
    let tz = t.terror.as_ref().expect("desecratedzones.json");
    let h = tz.host();
    let b: Vec<[i32; 4]> = h.iter().map(|r| r.map(|r| [r.min, r.max, r.boost_level, r.boost_experience_percent]).unwrap()).collect();
    println!("terror rules (expansion): {b:?}; zones {}", tz.zones.len());
    println!("difficulty_scale: {:?}", h.iter().map(|r| r.and_then(|r| r.difficulty_scale)).collect::<Vec<_>>());
    assert_eq!(b, vec![[3, 45, 2, 25], [40, 71, 2, 25], [70, 96, 2, 25]]);
    assert_eq!(tz.slider_range(), Some([3, 96]));
    assert!(tz.is_zone_level(3), "Cold Plains is a zone level");
    assert_eq!(tz.level_in(2, 69), None);
    assert_eq!(tz.level_in(2, 70), Some(70));
}

/// The storage check reaches the exact installed enemy and town definitions.
#[test]
fn installed_storage_probe() {
    let t = installed();
    let g = d2r_assets::gamefiles::require();
    let probe = StorageProbe(|p: &str| g.contains(p));
    let entries = t.entries();
    for id in ["fallen1", "akara"] {
        let e = entries.iter().find(|e| e.id == id).unwrap();
        let info = t.info(e, &probe);
        let model = info.support.checks.iter().find(|c| c.name == "model data").unwrap();
        assert_eq!(model.pass, Some(true), "{id}: {model:?}");
    }
}

#[test]
fn page_lines_and_picks() {
    use crate::page::{anim_picks, lines, pick_index, shown_level, weapon_picks, Inputs, Line};
    let t = synthetic_with(&[(tables::LEVELS, "Name\tId\tAct\tLevelName\tMonLvl\tMonLvlEx(N)\tMonLvlEx(H)\tmon1\tnmon1\tumon1\nX\t7\t1\tLevel Seven\t2\t31\t61\ta1\ta1\ta1\n")]);
    let es = t.entries();
    let info = t.info(&es[0], &NoEngine);
    // animation list: two groups, dividers first, the skill mode names its skill
    let a = anim_picks(&info, &t);
    let labels: Vec<(&str, bool)> = a.iter().map(|p| (p.label.as_str(), p.key.is_none())).collect();
    assert_eq!(labels[0], ("Animations", true));
    assert!(a.iter().any(|p| p.key.is_none() && p.label == "Attacks and skills"));
    let s1 = a.iter().find(|p| p.key.as_deref() == Some("S1")).unwrap();
    assert!(s1.label.ends_with(": Sk"), "{}", s1.label);
    assert_eq!(pick_index(&a, "NU"), Some(1));
    assert_eq!(pick_index(&a, "XX"), Some(1), "unknown key: first choice");
    // weapons: one divider + 2 choices
    let w = weapon_picks(&info);
    assert_eq!(w.len(), 3);
    assert_eq!((w[0].key.as_ref(), w[1].key.as_deref()), (None, Some("RH:0")));
    // shown level: Normal monstats level, Nightmare the spawn's area level, terror the slider
    assert_eq!(shown_level(&t, &info, 0, None).0, 2);
    assert_eq!(shown_level(&t, &info, 1, None).0, 31);
    // terror (STATIC rule): max(untouched, min, min(zone, max)); Normal bounds 1-2, Nightmare has no rule
    assert_eq!(shown_level(&t, &info, 0, Some(1)).0, 2, "the untouched level is a floor");
    assert_eq!(shown_level(&t, &info, 1, Some(2)).0, 31, "no Nightmare rule: untouched");
    let r = crate::terror::DiffRule { min: 70, max: 96, boost_level: 2, boost_experience_percent: 25, difficulty_scale: None };
    assert_eq!((r.monster_level(61, 80), r.monster_level(61, 99), r.monster_level(61, 3), r.monster_level(98, 80)), (80, 96, 70, 98));
    assert_eq!(crate::terror::player_bonus(1), (0, 0));
    assert_eq!(crate::terror::player_bonus(3), (100, 100));
    assert_eq!(crate::terror::player_bonus(10), (400, 360));
    // never terrorized: Align 1
    assert!(crate::page::never_terrorized(&t.info(&es[1], &NoEngine)).unwrap().contains("Align is 1"));
    assert!(crate::page::never_terrorized(&info).is_none());
    let l = lines(&t, &info, &Inputs { players: 1, ..Default::default() });
    let kv = |k: &str| l.iter().find_map(|x| match x { Line::Kv(a, b, _) if a == k => Some(b.clone()), _ => None });
    let cell = |l: &[Line], title: &str, row: &str, col: &str| {
        l.iter().find_map(|x| match x { Line::Table(t) if t.title.starts_with(title) => t.cell(row, col).map(str::to_owned), _ => None })
    };
    assert_eq!(cell(&l, "Life and experience", "Normal", "Life").as_deref(), Some("20-40"));
    assert_eq!(cell(&l, "Attacks", "Attack 1", "Damage components").as_deref(), Some("Physical 10–18"));
    // the stats block is marked for the UI (inputs beside it), tables inside it
    let b0 = l.iter().position(|x| matches!(x, Line::StatsBegin)).unwrap();
    let b1 = l.iter().position(|x| matches!(x, Line::StatsEnd)).unwrap();
    assert!(b0 < b1 && l[b0..b1].iter().any(|x| matches!(x, Line::Table(_))));
    assert!(!l[b0..b1].iter().any(|x| matches!(x, Line::Kv(..))), "no free label / value lines for stats");
    for (difficulty, level) in [("Normal", "2"), ("Nightmare", "31"), ("Hell", "61")] {
        assert_eq!(cell(&l, "Spawn locations", "The Seventh (Act 2)", difficulty).as_deref(), Some(level));
    }
    assert!(table(&l, "Terror Zones").is_some());
    assert!(kv("Other categories").is_none());
    assert!(matches!(l.last(), Some(Line::Kv(label, ..)) if label == "Model path"));
    let tl = lines(&t, &info, &Inputs { terror: Some(2), players: 1, ..Default::default() });
    let tz_tip = crate::page::terror_tip(&t, &info, 0, 2, true);
    assert!(tz_tip.contains("Normal limits it to 1-2"));
    assert!(tz_tip.contains("Base experience gains 25%"));
    assert!(tz_tip.contains("Player count floor: 3"));
    assert!(tl.iter().any(|x| matches!(x, Line::Text(s, _) if s.contains("Terror Zone drops are unsupported"))));
    assert!(!l.iter().any(|x| matches!(x, Line::Text(s, _) if s.contains("Terror Zone drops are unsupported"))));
    assert!(!tl.iter().any(|x| matches!(x, Line::Text(s, _) if s.starts_with("Inputs:") || s.starts_with("Values:") || s.starts_with("Rank"))));
    assert!(tl.iter().any(|x| matches!(x, Line::Head(s) if s == "Normal - level 2 (terrorized)")));
    let tkv = |k: &str| tl.iter().find_map(|x| match x { Line::Kv(a, b, _) if a == k => Some(b.clone()), _ => None });
    // Exp 40 at monlvl XP 300 %: 120 untouched; terror (40 + 40 * 25 / 100) * 300 % = 150, then the
    // difficulty_scale floor of 3 players (+100 %) = 300
    assert_eq!(cell(&l, "Life and experience", "Normal", "Experience").as_deref(), Some("120"));
    assert_eq!(cell(&tl, "Life and experience", "Normal", "Experience").as_deref(), Some("300"));
    assert!(tips(&tl, "Life and experience").any(|s| s.contains("3 players: life +100%, experience +100%. One-player life 20-40, experience 150.")));
    // rank (STATIC order; synthetic monumod constants row 4 = 50 %, row 7 = 80 %, row 1 = 20 %): life after the
    // player count floor (40-80), experience 300 x3 / x5
    let rk = |r: &str, c: &str| cell(&tl, "Life and experience", r, c);
    assert_eq!((rk("Champion", "Level"), rk("Champion", "Life"), rk("Champion", "Life bonus"), rk("Champion", "Experience")), (Some("4".into()), Some("60-120".into()), Some("+50 %".into()), Some("900".into())));
    assert_eq!((rk("Unique", "Level"), rk("Unique", "Life"), rk("Unique", "Experience")), (Some("5".into()), Some("72-144".into()), Some("1500".into())));
    assert_eq!(rk("Minion of unique", "Life").as_deref(), Some("48-96"));
    assert!(tkv("Level per rank").is_none());
    // players as an input: Life 20-40 one player -> +100 % at 3 players
    let pl = lines(&t, &info, &Inputs { players: 3, ..Default::default() });
    assert_eq!(cell(&pl, "Life and experience", "Normal", "Life").as_deref(), Some("40-80"));
    // not hostile (Align 1): no player bonus
    let bl = lines(&t, &t.info(&es[1], &NoEngine), &Inputs { players: 3, ..Default::default() });
    assert!(tips(&bl, "Life and experience").any(|s| s.contains("Player bonuses apply to hostile monsters")));
    // noRatio (b1): the table values at any level
    assert_eq!(t.stats_at(es[1].row, 0, 2, false).hp, [100, 100]);
    assert_eq!(t.stats_at(es[1].row, 0, 1, true).hp, [100, 100]);
    // .build.info: the Version of the active row
    let bi = "Branch!STRING:0|Active!DEC:1|Version!STRING:0\nus|0|1.0.1\neu|1|3.3.93847\n";
    assert_eq!(crate::page::parse_build_info(bi).as_deref(), Some("3.3.93847"));
    assert!(tl.iter().any(|x| matches!(x, Line::Table(t) if t.title == "Resistances" && t.header.len() == 6)));
    assert_eq!(cell(&l, "Defense", "30", "Block").as_deref(), Some("0 %"), "defense 30 at monlvl AC 100 %");
    assert_eq!(cell(&l, "Resistances", "0 %", "Fire").as_deref(), Some("0 %"), "Normal fire 0");
}

/// User research 2026-11-22 section 4 (COMMUNITY worked example, Blizzard forum): fallen1 on Hell at
/// level 67 and 96 with the `L-` monlvl columns. The expected results are the forum's; the inputs come
/// from the installed tables (skipped without an install). The plain family is printed beside it.
#[test]
fn installed_fallen_worked_example() {
    let t = installed();
    let row = (0..t.monstats.len()).find(|&r| t.monstats.get(r, "Id") == "fallen1").expect("fallen1");
    for (level, hp, a1) in [(67, [1028, 2261], [34, 68]), (96, [1861, 4095], [49, 98])] {
        let l = t.stats_at(row, 2, level, true);
        let p = t.stats_at(row, 2, level, false);
        println!("fallen1 Hell level {level}: L- hp {:?} attacks {:?}; plain hp {:?} attacks {:?}", l.hp, l.attacks, p.hp, p.attacks);
        assert_eq!(l.hp, hp, "L- HP at level {level}");
        assert_eq!([l.attacks[0].min, l.attacks[0].max], a1, "L- A1 damage at level {level}");
    }
}

#[test]
fn installed_movement_and_defense_follow_the_authored_fields() {
    let t = installed();
    let entries = t.entries();
    for (id, raw, hd, run, regen) in [
        ("fallen1", ["5", "5"], ["11.72", "11.72"], "Unavailable", true),
        ("bloodraven", ["6", "8"], ["14.06", "18.75"], "Available", false),
    ] {
        let entry = entries.iter().find(|e| e.id.eq_ignore_ascii_case(id)).unwrap();
        let info = t.info(entry, &NoEngine);
        for (difficulty, (drain, chill)) in [("100 %", "-50 %"), ("85 %", "-40 %"), ("75 %", "-33 %")].into_iter().enumerate() {
            let lines = page::lines(t, &info, &page::Inputs { difficulty, ..Default::default() });
            let movement = table(&lines, "Movement").unwrap();
            for (i, mode) in ["Walk", "Run"].into_iter().enumerate() {
                assert_eq!(movement.cell(mode, "Base stat"), Some(raw[i]));
                assert_eq!(movement.cell(mode, "Base HD units/s"), Some(hd[i]));
            }
            assert_eq!(movement.cell("Walk", "Animation mode"), Some("Available"));
            assert_eq!(movement.cell("Run", "Animation mode"), Some(run));
            let defense = table(&lines, "Defense").unwrap();
            assert_eq!(defense.rows[0].0[2], drain);
            assert_eq!(defense.rows[0].0[3], chill);
            assert_eq!(defense.header.contains(&"Life regeneration".to_owned()), regen);
            assert!(lines.windows(2).any(|pair| matches!(&pair, [page::Line::Table(r), page::Line::Table(m)] if r.title == "Resistances" && m.title == "Movement")));
        }
    }
}

#[test]
fn installed_overview_projects_the_selected_rank_and_labels_bow_damage() {
    use crate::modifiers::{ModifierId, Rank};
    let t = installed();
    let entries = t.entries();
    let info = |id: &str| t.info(entries.iter().find(|e| e.id.eq_ignore_ascii_case(id)).unwrap(), &NoEngine);
    let fallen = info("fallen1");
    let lines = |rank, modifiers| page::lines(t, &fallen, &page::Inputs {
        difficulty: 1, players: 3, rank, modifiers, l_columns: true, ..Default::default()
    });
    let normal = lines(None, vec![]);
    let stone = lines(Some(Rank::Unique), vec![ModifierId(28)]);
    let normal_defense: i32 = table(&normal, "Defense").unwrap().rows[0].0[0].parse().unwrap();
    assert_eq!(table(&stone, "Defense").unwrap().rows[0].0[0], (normal_defense * 2).to_string());
    assert_eq!(table(&stone, "Resistances").unwrap().rows[0].0[0], "50 %");
    assert_eq!(table(&stone, "Defense").unwrap().rows[0].0[4], "Suppressed");
    let possessed = lines(Some(Rank::Champion), vec![ModifierId(38)]);
    let rank = table(&possessed, "Life and experience").unwrap();
    assert_eq!(rank.cell("Champion", "Life bonus"), Some("+400 %"));
    assert!(table(&possessed, "Modifier effects").unwrap().rows.iter().any(|(cells, _)| cells[0].contains("Curse immune")));

    let raven = info("bloodraven");
    for (difficulty, (components, total)) in [("Physical 1–3 · Fire 5–11", "6–14"), ("Physical 19–21 · Fire 41–47", "60–68"), ("Physical 43–45 · Fire 89–95", "132–140")].into_iter().enumerate() {
        let page = page::lines(t, &raven, &page::Inputs { difficulty, l_columns: true, ..Default::default() });
        let attacks = table(&page, "Attacks").unwrap();
        assert_eq!(attacks.cell("Attack 1", "Damage components"), Some("Physical 1–4 (base)"));
        assert_eq!(attacks.cell("Attack 1", "Total"), Some("-"));
        let skills = table(&page, "Skills").unwrap();
        let missile = "Fire Arrow (missile reference)";
        assert_eq!(skills.cell(missile, "Damage components"), Some(components));
        assert_eq!(skills.cell(missile, "Total"), Some(total));
        assert!(skills.row_tips.values().any(|tip| tip.contains("firing route in the installed game is unresolved")));
        assert!(skills.row_tips.values().any(|tip| tip.contains("Rare affixes")));
        assert!(attacks.row_tips.values().any(|tip| tip.contains("Short Bow base damage")));
    }
}

/// Herald tiers: whatever the installed desecratedzones.json holds (version-agnostic); printed.
#[test]
fn installed_herald_tiers() {
    let t = installed();
    let tz = t.terror.as_ref().expect("desecratedzones.json");
    for h in &tz.heralds {
        println!("heralds {} difficulty {}: max_herald_tiers {}, {} tier(s): {:?}", h.version, h.difficulty, h.max_tiers, h.tiers.len(), h.tiers.iter().map(|x| (x.herald_health, x.herald_damage)).collect::<Vec<_>>());
    }
    if let Some(h) = tz.herald_set(2) {
        assert_eq!(h.tiers.len() as i32, h.max_tiers, "max_herald_tiers names the tier count");
        assert!(h.tiers.windows(2).all(|w| w[1].herald_health > w[0].herald_health), "tiers grow");
    }
}

#[test]
fn synthetic_special_sounds() {
    use crate::page::{lines, Inputs, Line};
    // monsounds row "snd" with every special column; sounds.txt with a Redirect to a 2-row group, an IsLocal
    // row, a silent placeholder and a looping row (shape only, no game values)
    let t = synthetic_with(&[
        (tables::MONSOUNDS, "Id\tAttack1\tDeathSound\tNeutral\tNeuTime\tTaunt\tFlee\tInit\nsnd\tatk\t\tneu\t150\ttau\tfl\tini\n"),
        (
            tables::SOUNDS,
            "Sound\tFileName\tRedirect\tIsLocal\tGroup Size\tLoop\n\
atk\tmonster\\a\\atk.flac\t\t0\t0\t0\n\
neu\tmonster\\a\\neu1.flac\tneu_hd\t0\t0\t0\n\
neu_hd\tmonster\\a\\neuhd1.flac\t\t0\t2\t0\n\
neu_hd2\tmonster\\a\\neuhd2.flac\t\t0\t0\t0\n\
tau\tact1\\taunt.flac\t\t1\t0\t0\n\
fl\tnone.flac\t\t0\t0\t0\n\
ini\tmonster\\a\\loop.flac\t\t0\t0\t1\n\
monster_diablo_taunt_1\tmonster\\a\\arrive.flac\t\t1\t0\t0\n",
        ),
    ]);
    let es = t.entries();
    let info = t.info(&es[0], &NoEngine);
    let g = &info.special_sounds;
    assert_eq!(g.iter().map(|x| x.column).collect::<Vec<_>>(), vec!["Neutral", "Taunt", "Flee", "Init"]);
    // Redirect followed, then Group Size rows of the target
    assert_eq!(g[0].entries.iter().map(|e| e.play.as_str()).collect::<Vec<_>>(), vec!["neu_hd", "neu_hd2"]);
    assert!(g[0].rule.contains("NeuTime 150 = 6 s at 25 frames per second (PUBLIC") && g[0].rule.contains("1 in 15"), "{}", g[0].rule);
    assert_eq!(g[0].link, "monstats MonSound snd -> monsounds Neutral -> sounds.txt neu (DATA)");
    assert!(g[1].entries[0].row.local, "IsLocal row kept as a locale voice file");
    assert!(g[1].rule.contains("player target within 20") && g[1].rule.contains("HYPOTHESIS"));
    assert!(g[2].entries.is_empty(), "none.flac is silent");
    assert!(g[2].rule.contains("1 in 20"));
    assert!(g[3].rule.contains("loops"), "{}", g[3].rule);
    // drop-down: a divider per group with playable entries, keys = sounds.txt rows; no boss: no Scripted divider
    let picks = crate::page::sound_picks(&info);
    let shown: Vec<(String, Option<String>)> = picks.iter().map(|p| (p.label.clone(), p.key.clone())).collect();
    assert_eq!(
        shown,
        vec![
            ("Ambient (random while idle)".to_string(), None),
            ("neuhd1".to_string(), Some("neu_hd".to_string())),
            ("neuhd2".to_string(), Some("neu_hd2".to_string())),
            ("On first sight / taunt".to_string(), None),
            ("taunt".to_string(), Some("tau".to_string())),
            ("On spawn / appear (Init)".to_string(), None),
            ("loop (loops: not played here)".to_string(), None),
        ]
    );
    // Sound choices and their triggers are exposed by the selector only.
    let l = lines(&t, &info, &Inputs { players: 1, ..Default::default() });
    let kv = |k: &str| l.iter().find_map(|x| match x { Line::Kv(a, b, _) if a == k => Some(b.clone()), _ => None });
    assert!(kv("Ambient (random while idle)").is_none());
    assert!(kv("On fleeing").is_none());
    // a monster without special sounds: no drop-down
    assert!(crate::page::sound_picks(&t.info(&es[1], &NoEngine)).is_empty());
    // the plain synthetic tables (no special columns) give none either
    // scripted groups come from the static rule table by monstats Id (row present -> playable)
    let tok = crate::sounds::tokens(&["diablo"]);
    let sg = crate::sounds::special_sounds(&t, "", "monstats MonSound", "", "diablo", &tok);
    assert_eq!(sg.len(), 1, "the scripted row is not listed again as a name match");
    assert_eq!((sg[0].column, sg[0].trigger.as_str(), sg[0].entries.len()), ("Scripted", "Scripted: arrival", 1));
    assert!(crate::sounds::special_sounds(&t, "", "monstats MonSound", "", "baalthrone", &[])[0].entries.is_empty(), "row absent: nothing to play");
    // last resort: a row no table links whose name carries the token -> "Matched by name"
    let nm = crate::sounds::special_sounds(&t, "", "monstats MonSound", "", "other", &tok);
    assert_eq!((nm.len(), nm[0].column, nm[0].entries[0].play.as_str()), (1, "Name", "monster_diablo_taunt_1"));
    assert!(nm[0].link.contains("matched by name: 'diablo'"), "{}", nm[0].link);
    // linked rows (monsounds cells, their Redirect and group rows) never match by name
    assert!(crate::sounds::special_sounds(&t, "", "monstats MonSound", "", "other", &crate::sounds::tokens(&["neu", "neu_hd2", "atk"])).is_empty());
    assert_eq!(crate::sounds::tokens(&["fallen1", "ab"]), vec!["fallen1".to_string(), "fallen".to_string()]);
    assert!(crate::sounds::hd_only("diablo_walk_step_hd1") && crate::sounds::hd_only("deathhit_hd") && !crate::sounds::hd_only("monster_hdx_taunt"));
    let tips = crate::page::sound_tips(&info);
    assert_eq!(tips.len(), picks.len());
    assert!(tips[1].starts_with("Trigger: ") && tips[1].contains("NeuTime"), "{}", tips[1]);
    assert!(tips[4].contains("taunt event"), "{}", tips[4]);
    assert!(tips[0].is_empty() && tips[3].is_empty() && tips[6].is_empty());
    assert!(kv("Attack1").is_none() && kv("Neutral").is_none());
    let mut unknown = info.clone();
    unknown.special_sounds = nm;
    assert_eq!(crate::page::sound_tips(&unknown), ["", "Trigger: unknown"]);
    let plain = synthetic();
    assert!(plain.info(&plain.entries()[0], &NoEngine).special_sounds.is_empty());
}

#[test]
fn installed_special_sound_groups() {
    let t = installed();
    let es = t.entries();
    let find = |id: &str| es.iter().find(|e| e.id.eq_ignore_ascii_case(id) && e.su_row.is_none());
    for id in ["andariel", "fallen1", "cow", "baalthrone", "baalcrab", "diablo", "izual", "mephisto", "bat1", "zombie1"] {
        let Some(e) = find(id) else {
            eprintln!("sounds {id}: no entry");
            continue;
        };
        let info = t.info(e, &NoEngine);
        for g in &info.special_sounds {
            eprintln!("sounds {id}: [{}] {} <- {} : {:?}", g.column, g.trigger, g.link, g.entries.iter().map(|x| x.play.as_str()).collect::<Vec<_>>());
        }
        if id == "baalcrab" {
            assert!(info.special_sounds.iter().any(|g| g.column == "Taunt" && g.source == "monster_baal_taunt_3"));
        }
        if id == "andariel" {
            let g = info.special_sounds.iter().find(|g| g.column == "Taunt").expect("andariel taunt");
            assert!(g.entries.len() >= 2 && g.entries.iter().all(|x| x.row.local), "{:?}", g.entries);
        }
    }
}

#[test]
fn strings_lookup_prefers_exact_and_falls_back_case_insensitively() {
    let mut strings = tables::Strings::default();
    strings
        .parse_into(br#"[{"Key":"WarGoatman","enUS":"Goatman"},{"Key":"wargoatman","enUS":"Lower Goatman"}]"#)
        .unwrap();
    assert_eq!(strings.get("WarGoatman"), Some("Goatman"));
    assert_eq!(strings.get("wargoatman"), Some("Lower Goatman"));
    assert!(matches!(strings.get("WARGOATMAN"), Some("Goatman" | "Lower Goatman")));
    assert_eq!(strings.get(""), None);
    assert_eq!(strings.get("absent"), None);
}

#[test]
fn filter_rules_normalize_whitespace_and_cover_categories() {
    let t = synthetic_with(&[
        (
            tables::MONSTATS,
            "Id\tNameStr\tMonStatsEx\tMonType\tenabled\tnpc\tboss\tprimeevil\tkillable\tAlign\n\
             claygolem\tClayGolem\tclaygolem\tgolem\t1\t\t\t\t1\t1\n\
             townnpc\tTownNpc\ttownnpc\thuman\t1\t1\t\t\t\t1\n\
             actboss\tActBoss\tactboss\tdemon\t1\t\t1\t1\t1\t0\n",
        ),
        (
            tables::SUPERUNIQUES,
            "Superunique\tName\tClass\tMod1\n\
             SuperBoss\tSuperBossName\tactboss\t5\n",
        ),
        (
            tables::STR_MONSTERS,
            r#"[{"Key":"ClayGolem","enUS":"Clay Golem"},{"Key":"TownNpc","enUS":"Deckard Cain"},{"Key":"ActBoss","enUS":"Lord of Terror"},{"Key":"SuperBossName","enUS":"Bishibosh"}]"#,
        ),
    ]);
    let es = t.entries();
    let golem = es.iter().find(|e| e.id == "claygolem").unwrap();
    let npc = es.iter().find(|e| e.id == "townnpc").unwrap();
    let boss = es.iter().find(|e| e.id == "actboss").unwrap();
    let su = es.iter().find(|e| e.kind == EntryKind::SuperUnique && e.id == "SuperBoss").unwrap();

    // Whitespace normalization + case insensitivity.
    assert!(Filter { kind: FilterKind::Named, search: "  CLAY   golem ".into() }.matches(golem, None));
    assert!(Filter { kind: FilterKind::Named, search: "lord   of  terror".into() }.matches(boss, None));
    assert!(!Filter { kind: FilterKind::Named, search: "clay".into() }.matches(npc, None));

    // Category filters.
    assert!(Filter { kind: FilterKind::Npcs, search: "cain".into() }.matches(npc, None));
    assert!(!Filter { kind: FilterKind::Npcs, search: String::new() }.matches(golem, None));
    assert!(Filter { kind: FilterKind::Bosses, search: String::new() }.matches(boss, None));
    assert!(Filter { kind: FilterKind::Bosses, search: String::new() }.matches(su, None));
    assert!(!Filter { kind: FilterKind::Bosses, search: String::new() }.matches(golem, None));
    assert!(Filter { kind: FilterKind::SuperUniques, search: "bishi".into() }.matches(su, None));
    assert!(!Filter { kind: FilterKind::SuperUniques, search: String::new() }.matches(boss, None));
}

#[test]
fn palette_and_modifiers_fallback_to_id_when_monstatsex_empty() {
    let t = synthetic_with(&[
        (
            tables::MONSTATS,
            "Id\t*hcIdx\tBaseId\tNameStr\tMonStatsEx\tMonType\tenabled\tkillable\tisSpawn\tRarity\tTransLvl\tVelocity\tAlign\n\
             bare\t42\tbare\tNameA\t\tdemon\t1\t1\t1\t2\t1\t6\t0\n",
        ),
        (tables::MONSTATS2, "Id\tmNU\tmWL\tmA1\tUtrans\nbare\t1\t1\t1\t0\n"),
        (tables::LEVELS, "Name\tId\tAct\tLevelName\tMonLvl\tmon1\tumon1\tnmon1\nX\t1\t0\tLevel\t1\tbare\tbare\tbare\n"),
        (
            tables::MONUMOD,
            "uniquemod\tid\tconstants\tenabled\tchampion\tfPick\tcpick\tcpick (N)\tcpick (H)\tupick\tupick (N)\tupick (H)\n\
             extrafast\t6\t0\t1\t0\t3\t0\t0\t0\t1\t1\t1\n\
             teleport\t26\t0\t1\t0\t1\t0\t0\t0\t1\t1\t1\n",
        ),
    ]);
    let entry = t.entries().into_iter().find(|e| e.id == "bare").unwrap();
    let palette = crate::palette::select_encounter(&t, "bare", crate::modifiers::Rank::Normal, 0, None, None);
    assert_eq!(palette, Some(crate::palette::Selection { selector: 3, random_default: None }));

    let profile = crate::modifiers::profile(&t, &entry, 0);
    let candidates = profile.candidates(crate::modifiers::Rank::Unique, &[]);
    assert!(candidates.iter().all(|c| c.unavailable.is_none()), "{candidates:?}");
}

#[test]
fn modes_lookup_by_monmode_code_when_reordered() {
    let t = synthetic_with(&[
        (tables::MONMODE, "name\ttoken\tcode\nattack1\tA1\tA1\nneutral\tNU\tNU\nwalk\tWL\tWL\nskill1\tS1\tS1\n"),
    ]);
    let entry = &t.entries()[0];
    let info = t.info(entry, &NoEngine);
    let pairs: Vec<(&str, &str)> = info.modes.iter().map(|m| (m.token, m.clip.as_str())).collect();
    assert_eq!(pairs, vec![("NU", "neutral"), ("WL", "walk"), ("A1", "attack1"), ("S1", "skill1")]);
}

#[test]
fn installed_catalogue_warlock_demons_bosses_and_ubers() {
    let t = installed();
    let entries = t.entries();
    let find = |id: &str| {
        entries
            .iter()
            .find(|e| e.kind == EntryKind::Monster && e.id.eq_ignore_ascii_case(id))
            .unwrap_or_else(|| panic!("missing monstats entry {id}"))
    };

    // Warlock Demons: enabled, localized, non-NPC summons with Demon type and valid NU mode.
    for id in ["wargoatman", "warbighead", "warputriddefiler"] {
        let entry = find(id);
        assert!(entry.enabled, "{id} should be enabled");
        assert!(!entry.npc, "{id} is a Warlock summon, not an NPC");
        assert!(entry.name.as_deref().is_some_and(|n| !n.is_empty()), "{id} missing localized name");
        assert!(Filter::default().matches(entry, None), "{id} should appear in default monster filter");
        let info = t.info(entry, &NoEngine);
        assert!(info.type_flags.contains(&"Demon"), "{id} type_flags {:?}", info.type_flags);
        assert!(info.hd_dir.is_some(), "{id} missing hd_dir");
        assert!(info.modes.iter().any(|m| m.token == "NU" && m.clip == "neutral"), "{id} missing NU mode");
        let stats = t.base_stats(entry, true);
        assert!(stats.iter().all(|s| s.hp[0] > 0 && s.hp[1] >= s.hp[0]), "{id} stats {stats:?}");
    }

    // Act Bosses and Uber Bosses: localized, Bosses filter, valid NU mode and stats across difficulties.
    for id in [
        "andariel", "duriel", "mephisto", "diablo", "baalcrab",
        "uberandariel", "uberduriel", "uberizual", "ubermephisto", "uberdiablo", "uberbaal", "diabloclone",
        "colossal1", "colossal2", "colossal3",
    ] {
        let entry = find(id);
        assert!(entry.enabled, "{id} should be enabled");
        assert!(entry.boss || entry.prime_evil, "{id} should be flagged boss/prime_evil");
        assert!(entry.name.as_deref().is_some_and(|n| !n.is_empty()), "{id} missing localized name");
        assert!(Filter { kind: FilterKind::Bosses, search: String::new() }.matches(entry, None), "{id} in Bosses filter");
        let info = t.info(entry, &NoEngine);
        assert!(info.hd_dir.is_some(), "{id} missing hd_dir");
        assert!(info.modes.iter().any(|m| m.token == "NU" && !m.clip.is_empty()), "{id} missing NU mode");
        let stats = t.base_stats(entry, true);
        assert!(stats.iter().all(|s| s.level > 0 && s.hp[0] > 0), "{id} stats {stats:?}");
    }

    // Colossal encounter spirits added alongside the Colossal Ancients.
    for id in ["colbarbwhirl", "colbarbthrow", "colbarbfrenzy"] {
        let entry = find(id);
        assert!(entry.enabled, "{id} should be enabled");
        assert!(entry.name.as_deref().is_some_and(|n| !n.is_empty()), "{id} missing localized name");
        let info = t.info(entry, &NoEngine);
        assert!(info.hd_dir.is_some(), "{id} missing hd_dir");
        assert!(info.modes.iter().any(|m| m.token == "NU" && !m.clip.is_empty()), "{id} missing NU mode");
    }
}
