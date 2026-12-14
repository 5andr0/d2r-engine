//! DT1 special tiles of
//! the Act I stone fill preset `circle.ds1` (lvlprest Def 29, File1). Its floor cell at preset-local
//! tile (2, 4) is Stones.dt1 key (0, 24, 0): ten DT1 tiles (29-33, 36-40) of rarity 2, each with
//! its own collision and its own HD special preset (`circle.json` `specialTiles`). The static gate
//! closes the whole tile (variant-dependent = unknown) and the assembly draws nothing there. With
//! a generator pick (`specialTilePicks`) the gate takes the picked tile's flags and the assembly
//! places the picked tile's special preset. The pick here is a TEST FIXTURE (tile 29), not a rule:
//! the game's variant draw for preset floors is UNRESOLVED. Installed files under D2R_ROOT.
use d2r_map::generation::assembly::*;
use d2r_map::generation::collision::*;
use d2r_map::generation::floors::PieceFloors;
use serde_json::{Value, json};
use std::path::PathBuf;

const CIRCLE_HD: &str = "data/hd/env/preset/act1/outdoors/circle.json";
const STONES: &str = "data/global/tiles/act1/outdoors/stones.dt1";

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

fn layout(pick: bool) -> Value {
    let mut t = json!({"def": 29, "fileIndex": 0, "x": 0, "y": 0});
    if pick {
        t["specialTilePicks"] = json!([{"tile": [2, 4], "dt1": STONES, "index": 29}]);
    }
    json!({"seed": 1, "gridWidth": 1, "gridHeight": 1, "interiorRooms": [], "tiles": [t]})
}

#[test]
fn circle_stone_tile_gate_and_special_preset() {
    let r = root();
    let game = d2r_assets::gamefiles::require();
    let catalog = InstalledCatalog::from_paths(game.paths().map(str::to_owned));
    let presets = PresetFiles::from_lvlprest_txt(&String::from_utf8(game.read_io("data/global/excel/lvlprest.txt").unwrap()).unwrap()).unwrap();
    assert_eq!(presets.hd_preset(29, 0).as_deref(), Some(CIRCLE_HD));

    // SOURCE: circle.json lists a special preset for each of the ten (0, 24, 0) tiles.
    let mut roots = Roots::layout(&r).unwrap();
    let circle: Value = {
        use d2r_assets::source::AssetSource;
        serde_json::from_slice(roots.read(CIRCLE_HD).unwrap().bytes()).unwrap()
    };
    let listed: Vec<i64> = (0..64).filter(|&i| special_tile_preset(&circle, r"data\global\tiles\Act1\Outdoors\Stones.dt1", i).is_some()).collect();
    assert_eq!(listed, vec![29, 30, 31, 32, 33, 36, 37, 38, 39, 40]);
    assert_eq!(special_tile_preset(&circle, STONES, 29).as_deref(), Some("data/hd/env/special/act1/outdoors/stones_29_235614.json"));

    // Gate: without a pick the tile is variant-dependent and all 25 cells are unknown.
    let tables = CollisionTables::load(&mut roots).unwrap();
    let floors = PieceFloors::default();
    let gate = |pick: bool, roots: &mut Roots| {
        let mut reader = CollisionReader::new(roots);
        piece_collision(&layout(pick), 0, &floors, &tables, &mut reader).unwrap()
    };
    let cell = |g: &PieceGate, x: i64, z: i64| {
        let i = (z * g.width as i64 + x) as usize;
        (g.known[i], g.flags[i])
    };
    let before = gate(false, &mut roots);
    let rec = before.records.iter().find(|r| r.tile == [2, 4] && r.kind == 0).expect("floor record at (2, 4)");
    assert_eq!((rec.status, rec.style, rec.sequence, rec.candidates.len()), (Status::VariantDependent, 24, 0, 10));
    let g0 = before.gate.as_ref().unwrap();
    assert!((0..5).all(|z| (0..5).all(|x| cell(g0, 10 + x, 20 + z).0 == 0)), "unpicked tile closed as unknown");

    // With the fixture pick (tile 29): the record takes tile 29's own flags; 8 of 25 cells block.
    let after = gate(true, &mut roots);
    assert!(after.gaps.is_empty(), "{:?}", after.gaps);
    let rec = after.records.iter().find(|r| r.tile == [2, 4] && r.kind == 0).unwrap();
    assert_eq!(rec.status, Status::Invariant);
    assert_eq!(rec.candidates, vec![(STONES.to_string(), 29)]);
    let g1 = after.gate.as_ref().unwrap();
    let mut blocked = 0;
    for z in 0..5 {
        for x in 0..5 {
            let (k, f) = cell(g1, 10 + x, 20 + z);
            assert_eq!(k, 1, "picked tile known at ({x}, {z})");
            blocked += (f & 9 != 0) as usize;
        }
    }
    assert_eq!(blocked, 8, "Stones.dt1 tile 29 blocks 8 sub-tiles");
    // Every other record of the preset is unchanged.
    assert_eq!(before.records.len(), after.records.len());
    for (a, b) in before.records.iter().zip(&after.records) {
        if a.tile != [2, 4] || a.kind != 0 {
            assert_eq!(a, b);
        }
    }

    // Assembly: nothing at the tile without a pick; the picked special preset at 10 * (2, 4) with it.
    let ai = AssemblyInputs { catalog: &catalog, presets: &presets };
    let special = |a: &AssembledPiece| -> Vec<(String, Offset)> {
        a.placements
            .iter()
            .filter(|p| p.placement.value["kind"] == "specialTile")
            .map(|p| (p.row.resolved_model.to_string(), p.offset.clone()))
            .collect()
    };
    let mut reader = DefinitionReader::new(&mut roots);
    let a0 = assemble_typed(&layout(false), [1024, 1024], &ai, &mut reader).unwrap();
    assert!(special(&a0).is_empty());
    let a1 = assemble_typed(&layout(true), [1024, 1024], &ai, &mut reader).unwrap();
    let s = special(&a1);
    eprintln!("special tile placements: {s:?}");
    assert!(s.iter().any(|(m, _)| m.ends_with("rock_river05_lod0.model") || m.ends_with("rock_river05.model")), "stones_29 rock drawn");
    assert!(s.iter().all(|(_, o)| matches!(o, Offset::Int([20, 0, 40]))));
    assert!(!a1.issues().any(|i| i["reason"] == "special tile preset absent"));
    // The circle's own placements are the same with and without the pick.
    assert_eq!(a0.placements.len() + s.len(), a1.placements.len());
}
