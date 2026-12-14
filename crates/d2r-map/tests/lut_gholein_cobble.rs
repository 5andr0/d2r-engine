//! lut_gholein_cobble: Lut Gholein cobble floors against the sand. Prints the floor mask
//! records of the Act II town plan (seed 688935003) as a grid, and the unresolved floor entries,
//! so the edge tiles (`act2/town/ground.dt1` sequences 18..25, 33..36 -> masks 47..58) can be
//! checked. Reads the installed game storage: run alone with `D2R_GAME_FILES` (`--ignored`).
use d2r_map::generation::assembly::Roots;
use d2r_map::generation::floors::{FloorReader, FloorTables, piece_floors};
use d2r_map::generation::layout::LayoutTables;
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

#[test]
#[ignore = "report only; needs D2R_GAME_FILES"]
fn lut_gholein_floor_records_report() {
    d2r_assets::gamefiles::require();
    let r = root();
    let mut g = SeedGenerator::open(&r).expect("layout roots");
    let mut roots = Roots::from_window_sources(&r).expect("roots");
    let tables = FloorTables::load(&mut roots).expect("floor tables");
    let layout_tables = LayoutTables::load(&mut Roots::layout(&r).unwrap()).unwrap();
    let mut reader = FloorReader::new(&mut roots);
    let seed: u32 = std::env::var("COBBLE_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(688935003);
    let lid: i32 = std::env::var("COBBLE_LEVEL").ok().and_then(|s| s.parse().ok()).unwrap_or(40);
    let sp = g.level_plan(UserSeed::CommandLine(seed), 0, lid, &PlanOptions::default()).unwrap_or_else(|e| panic!("level {lid}: {e}"));
    let layout = serde_json::to_value(sp.plan.to_layout(&layout_tables).unwrap()).unwrap();
    eprintln!("layout keys: {:?}", layout.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()));
    eprintln!("tiles: {}", serde_json::to_string(&layout["tiles"]).unwrap().chars().take(600).collect::<String>());
    let f = piece_floors(&layout, 0, [1024, 1024], &tables, &mut reader).expect("floors");
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    for u in &f.unresolved {
        *reasons.entry(u["reason"].as_str().unwrap_or("?").chars().take(90).collect()).or_default() += 1;
    }
    eprintln!("combined {} records, unresolved {} by reason {reasons:#?}", f.combined.len(), f.unresolved.len());
    let mut masks: BTreeMap<u32, usize> = BTreeMap::new();
    for c in &f.combined {
        *masks.entry(c.record[1] * 100 + c.record[2]).or_default() += 1;
    }
    eprintln!("mask*100+role counts: {masks:?}");
    let at: HashMap<[i64; 2], [u32; 4]> = f.combined.iter().map(|c| (c.tile, c.record)).collect();
    let unres: HashMap<[i64; 2], String> = f
        .unresolved
        .iter()
        .filter_map(|u| {
            let c = u["cell"].as_array()?;
            let t = u["tile"].as_array()?;
            Some(([c[0].as_i64()? * 8 + t[0].as_i64()?, c[1].as_i64()? * 8 + t[1].as_i64()?], u.to_string()))
        })
        .collect();
    for (i, (k, v)) in unres.iter().enumerate().take(12) {
        eprintln!("unresolved {k:?}: {}", v.chars().take(400).collect::<String>());
        let _ = i;
    }
    let (x0, x1) = (at.keys().map(|k| k[0]).min().unwrap_or(0), at.keys().map(|k| k[0]).max().unwrap_or(0));
    let (z0, z1) = (at.keys().map(|k| k[1]).min().unwrap_or(0), at.keys().map(|k| k[1]).max().unwrap_or(0));
    eprintln!("grid x {x0}..={x1} z {z0}..={z1} ('..' none, '##' mask 1, 'uu' unresolved, else mask id)");
    for z in z0..=z1 {
        let mut s = format!("{z:4} ");
        for x in x0..=x1 {
            s += &match (at.get(&[x, z]), unres.contains_key(&[x, z])) {
                (Some(r), _) if r[0] == 1 && r[1] == 1 => "##".into(),
                (Some(r), _) if r[0] == 1 => format!("{:02}", r[1] % 100),
                (Some(_), true) => "u0".into(),
                (None, true) => "uu".into(),
                (Some(_), false) => "00".into(),
                _ => "..".into(),
            };
        }
        eprintln!("{s}");
    }
}

/// Joined outdoor plans carry one top-level `level_type` for their wilderness out-rooms, while
/// town and preset-level pieces keep their own `levels.txt` level id and `LevelType`.
/// In Lut Gholein (`Def 301`, `Level 40`, `LevelType 12`), both town wells sit on 2x2 floor
/// patches (`style = 2, seq = 0..3`) owned exclusively by `act2/town/shop.dt1` (`lvltypes.txt`
/// Id 12 bit 7), which `tile_masks.json` maps to `mask_type = 29, 30, 31, 32` (`029_PATH`..`032_PATH`).
#[test]
fn joined_town_presets_keep_own_level_type_and_lut_gholein_well_masks() {
    d2r_assets::gamefiles::require();
    let r = root();
    let mut g = SeedGenerator::open(&r).expect("layout roots");
    let mut roots = Roots::from_window_sources(&r).expect("roots");
    let tables = FloorTables::load(&mut roots).expect("floor tables");
    let pick_tables = d2r_map::generation::special_tiles::PickTables::load(&mut roots).expect("pick tables");
    let layout_tables = LayoutTables::load(&mut Roots::layout(&r).unwrap()).unwrap();
    let mut reader = FloorReader::new(&mut roots);

    // 1. Joined Act II outdoor plan (Lut Gholein 40 + Rocky Waste..Canyon 41..45).
    let act2 = g
        .joined_plan(UserSeed::CommandLine(688935003), 0, &[40, 41, 42, 43, 44, 45], &PlanOptions::default())
        .expect("joined act 2 plan");
    assert_eq!(act2.plan.level, 41);
    assert_eq!(act2.plan.level_type, Some(16));
    let town_lvl = act2.levels.iter().find(|l| l.level == 40).expect("Lut Gholein in joined plan");
    let town_piece = &act2.plan.pieces[town_lvl.pieces.start];
    assert_eq!(town_piece.def, 301);
    assert_eq!(town_piece.level_id, Some(40));
    assert_eq!(town_piece.level_type, Some(12));

    let layout = serde_json::to_value(act2.plan.to_layout(&layout_tables).unwrap()).unwrap();
    let floors = piece_floors(&layout, 0, [1024, 1024], &tables, &mut reader).expect("joined act 2 floors");
    let at: HashMap<[i64; 2], [u32; 4]> = floors.combined.iter().map(|c| (c.tile, c.record)).collect();

    let [ox, oz] = [town_lvl.offset_tiles[0] as i64, town_lvl.offset_tiles[1] as i64];
    let expected_wells = [
        // Plaza well next to Warriv's caravan (lutn.ds1 tiles 30..31, 38..39).
        ([ox + 30, oz + 38], [1, 29, 0, 0]),
        ([ox + 31, oz + 38], [1, 30, 0, 0]),
        ([ox + 30, oz + 39], [1, 31, 0, 0]),
        ([ox + 31, oz + 39], [1, 32, 0, 0]),
        // North town well (lutn.ds1 tiles 26..27, 18..19).
        ([ox + 26, oz + 18], [1, 29, 0, 0]),
        ([ox + 27, oz + 18], [1, 30, 0, 0]),
        ([ox + 26, oz + 19], [1, 31, 0, 0]),
        ([ox + 27, oz + 19], [1, 32, 0, 0]),
    ];
    for (tile, want) in expected_wells {
        assert_eq!(at.get(&tile).copied(), Some(want), "joined Act II Lut Gholein well tile {tile:?}");
    }

    // Also verify legacy layout JSON without per-tile levelId/levelType resolves Def 301 via lvlprest.txt -> levels.txt.
    let mut legacy_layout = layout.clone();
    for t in legacy_layout["tiles"].as_array_mut().unwrap() {
        if let Some(o) = t.as_object_mut() {
            o.remove("levelId");
            o.remove("levelType");
        }
    }
    let legacy_floors = piece_floors(&legacy_layout, 0, [1024, 1024], &tables, &mut reader).expect("legacy joined act 2 floors");
    let legacy_at: HashMap<[i64; 2], [u32; 4]> = legacy_floors.combined.iter().map(|c| (c.tile, c.record)).collect();
    for (tile, want) in expected_wells {
        assert_eq!(legacy_at.get(&tile).copied(), Some(want), "legacy-layout Lut Gholein well tile {tile:?}");
    }

    // 2. Joined Act I (Rogue Encampment 1 + Blood Moor 2): Def 1 keeps LevelType 1 (includes Act1/Town/Objects.dt1)
    //    and emits the campfire objects.dt1 blend masks (23, 27, 17 / 25, 1, 29 / 18, 22, 33).
    let act1 = g
        .joined_plan(UserSeed::CommandLine(3101), 0, &[1, 2], &PlanOptions::default())
        .expect("joined act 1 plan");
    let camp_lvl = act1.levels.iter().find(|l| l.level == 1).expect("Rogue Encampment");
    let camp_piece = &act1.plan.pieces[camp_lvl.pieces.start];
    assert_eq!((camp_piece.def, camp_piece.level_id, camp_piece.level_type), (1, Some(1), Some(1)));
    let camp_dt1s = pick_tables.room_dt1_list(1, 1).expect("Act 1 Town DT1 list");
    assert!(camp_dt1s.iter().any(|p| p.ends_with("act1/town/objects.dt1")), "expected objects.dt1 in {camp_dt1s:?}");
    let act1_layout = serde_json::to_value(act1.plan.to_layout(&layout_tables).unwrap()).unwrap();
    let act1_floors = piece_floors(&act1_layout, 0, [1024, 1024], &tables, &mut reader).expect("joined act 1 floors");
    let act1_at: HashMap<[i64; 2], [u32; 4]> = act1_floors.combined.iter().map(|c| (c.tile, c.record)).collect();
    let [cox, coz] = [camp_lvl.offset_tiles[0] as i64, camp_lvl.offset_tiles[1] as i64];
    for (tile, want_mask) in [
        ([cox + 26, coz + 26], 23),
        ([cox + 27, coz + 26], 27),
        ([cox + 28, coz + 26], 17),
        ([cox + 26, coz + 27], 25),
        ([cox + 27, coz + 27], 1),
        ([cox + 28, coz + 27], 29),
    ] {
        let got = act1_at.get(&tile).copied();
        assert_eq!(got.map(|r| (r[0], r[1])), Some((1, want_mask)), "joined Act I campfire tile {tile:?}: {got:?}");
    }

    // 3. Joined Act IV (Outer Steppes 104 + Pandemonium Fortress 103): Fortress Def 797 keeps LevelType 26
    //    (plaza/interior DT1s) inside a plan whose primary level is Outer Steppes (LevelType 27).
    let act4 = g
        .joined_plan(UserSeed::CommandLine(688935003), 0, &[104, 103], &PlanOptions::default())
        .expect("joined act 4 plan");
    assert_eq!(act4.plan.level_type, Some(27));
    let fort_lvl = act4.levels.iter().find(|l| l.level == 103).expect("Pandemonium Fortress");
    let fort_piece = &act4.plan.pieces[fort_lvl.pieces.start];
    assert_eq!((fort_piece.def, fort_piece.level_id, fort_piece.level_type), (797, Some(103), Some(26)));

    // 4. Joined Act V (Harrogath 109 + Bloody Foothills 110 + Frigid Highlands 111):
    //    Three distinct LevelTypes (29 Town, 30 Siege, 31 Barricade) in one joined outdoor plan.
    //    Frigid Highlands supplies wild rooms (plan LevelType 31), Harrogath Def 863 keeps LevelType 29
    //    (resolving its 20-bit Dt1Mask 0xfffff without "0"-file errors), and Bloody Foothills keeps LevelType 30.
    let act5 = g
        .joined_plan(UserSeed::CommandLine(688935003), 0, &[109, 110, 111], &PlanOptions::default())
        .expect("joined act 5 plan");
    assert_eq!(act5.plan.level_type, Some(31));
    let harro_lvl = act5.levels.iter().find(|l| l.level == 109).expect("Harrogath");
    let harro_piece = &act5.plan.pieces[harro_lvl.pieces.start];
    assert_eq!((harro_piece.def, harro_piece.level_id, harro_piece.level_type), (863, Some(109), Some(29)));
    let foothills_lvl = act5.levels.iter().find(|l| l.level == 110).expect("Bloody Foothills");
    let foothills_piece = &act5.plan.pieces[foothills_lvl.pieces.start];
    assert_eq!((foothills_piece.level_id, foothills_piece.level_type), (Some(110), Some(30)));
    let act5_layout = serde_json::to_value(act5.plan.to_layout(&layout_tables).unwrap()).unwrap();
    let act5_floors = piece_floors(&act5_layout, 0, [1024, 1024], &tables, &mut reader).expect("joined act 5 floors");
    let zero_file_errs: Vec<_> = act5_floors
        .unresolved
        .iter()
        .filter(|u| u["reason"].as_str().is_some_and(|s| s.contains("selects a \"0\" file")))
        .collect();
    assert!(zero_file_errs.is_empty(), "Harrogath Dt1Mask must resolve under LevelType 29, got {zero_file_errs:?}");
}
