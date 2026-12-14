//! The tile build of the generated (out) rooms
//! (`special_tiles::annotate_generated_rooms`): the room seed after the out-room prepare, the wall pass, then
//! the floor pass, PickTile on the room's create-time DT1 list (STATIC, D2R).
//! Camp + Blood Moor + Cold Plains, seed 3101: every out room of the joined plan carries `tileBuildSeed` and
//! `dt1Mask` (generator hook), every build runs (no UNRESOLVED draw), and the floor cells whose candidates differ
//! in their sub-tile flags get a collision-only pick. Both border policies are printed: which neighbours are built (the
//! room activation order) is the open question. GameFiles test (fails without D2R_GAME_FILES), CPU only.
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use d2r_map::generation::special_tiles::{BorderPolicy, PickReader, PickReport, PickTables, annotate_generated_rooms, variant_picks_on};
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine, variation_factory};
use d2r_map::generation::world::WorldConfig;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

type R<T> = Result<T, Box<dyn std::error::Error>>;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

/// (room, room-local tile) -> (dt1, index, draws before, via) of every generated-room pick.
type Picks = BTreeMap<([i64; 2], [i64; 2]), (String, u64, u64, String)>;

fn picks(layout: &Value) -> Picks {
    let mut out = Picks::new();
    for r in layout["interiorRooms"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
        let room = [r["x"].as_i64().unwrap_or(0), r["y"].as_i64().unwrap_or(0)];
        for pk in r.get("variantTilePicks1150").and_then(Value::as_array).map(|a| a.as_slice()).unwrap_or(&[]) {
            let tile = [pk["tile"][0].as_i64().unwrap_or(-1), pk["tile"][1].as_i64().unwrap_or(-1)];
            let dt1 = pk["dt1"].as_str().unwrap_or("").rsplit('/').next().unwrap_or("").to_string();
            out.insert((room, tile), (dt1, pk["index"].as_u64().unwrap_or(0), pk["drawsBefore"].as_u64().unwrap_or(0), pk["via"].as_str().unwrap_or("").to_string()));
        }
    }
    out
}

#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn generated_room_tile_build_picks() -> R<()> {
    let endless = root().join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain");
    assert!(endless.is_dir(), "missing private input: pipeline17 terrain {}", endless.display());
    d2r_assets::gamefiles::require();
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(3101), 0, &[1, 2, 3], &opts)?;
    let engine = WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default());
    let base = engine.piece(0)?.record.layout.clone();
    let rooms = base["interiorRooms"].as_array().map(|a| a.len()).unwrap_or(0);
    let hooked = base["interiorRooms"].as_array().map(|a| a.iter().filter(|r| r.get("tileBuildSeed").is_some() && r.get("dt1Mask").is_some()).count()).unwrap_or(0);
    println!("genpick seed 3101 [1, 2, 3]: {rooms} out rooms, {hooked} with tileBuildSeed and dt1Mask");
    assert!(rooms > 0);
    assert_eq!(hooked, rooms, "generator hook (tileBuildSeed, dt1Mask) not applied");
    let mut src = (engine.inputs().source)()?;
    let tables = PickTables::load(&mut *src).map_err(|e| e.0)?;
    let mut run = |policy: BorderPolicy| -> R<(PickReport, Picks)> {
        let mut layout = base.clone();
        let mut rep = PickReport::default();
        annotate_generated_rooms(&mut layout, &tables, &mut PickReader::default(), &mut *src, policy, &mut rep).map_err(|e| e.0)?;
        Ok((rep, picks(&layout)))
    };
    let (rep, def) = run(BorderPolicy::NoNeighbourBuilt)?;
    let (alt_rep, alt) = run(BorderPolicy::NeighbourBuilt)?;
    for r in &rep.skipped {
        println!("genpick skipped {r}");
    }
    println!(
        "genpick NoNeighbourBuilt: {} rooms built, {} draws, {} picks; NeighbourBuilt: {} rooms built, {} draws, {} picks",
        rep.generated_rooms, rep.draws, def.len(), alt_rep.generated_rooms, alt_rep.draws, alt.len()
    );
    assert!(rep.skipped.is_empty(), "every out-room build runs: {:?}", rep.skipped);
    assert_eq!(rep.generated_rooms, rooms);
    // MEASURED (seed 3101): with the static-RE merge rule (one seed step per merged floor or shadow border cell) both
    // policies build every room with the same draws and picks, so the room activation order does not change them.
    assert!(alt_rep.skipped.is_empty(), "NeighbourBuilt skipped rooms: {:?}", alt_rep.skipped);
    assert_eq!(alt_rep.draws, rep.draws, "border policies differ in draws");
    assert_eq!(alt, def, "border policies differ in picks");
    // NeighbourBuilt: the merge makes one seed step on the room (STATIC); a wall merge that can add an
    // orientation 3 entry is UNRESOLVED, so such rooms are skipped under that policy.
    println!("genpick NeighbourBuilt: {} rooms skipped", alt_rep.skipped.len());
    for r in alt_rep.skipped.iter().take(3) {
        println!("genpick NeighbourBuilt skipped {r}");
    }
    for (k, v) in &def {
        let other = alt.get(k);
        println!(
            "genpick room {:?} tile {:?} (layout tile [{}, {}]): {} #{} after {} draws via {}; NeighbourBuilt: {}",
            k.0,
            k.1,
            k.0[0] * 8 + k.1[0],
            k.0[1] * 8 + k.1[1],
            v.0,
            v.1,
            v.2,
            v.3,
            other.map_or("none".to_string(), |o| format!("{} #{} after {} draws{}", o.0, o.1, o.2, if (&o.0, o.1) == (&v.0, v.1) { " (same tile)" } else { "" }))
        );
    }
    if variant_picks_on() {
        // The two generated-room Stones.dt1 (0, 24, 0) tiles of the variant census; the joined plan [1, 2, 3] puts the
        // Blood Moor rooms [1, 6] and [1, 8] of plan [1, 2] at [11, 6] and [11, 8] (layout tiles (90, 52), (94, 67)).
        assert_eq!(def.len(), 2, "generated-room picks");
        for (room, tile) in [([11, 6], [2, 4]), ([11, 8], [6, 3])] {
            let v = def.get(&(room, tile)).ok_or_else(|| format!("no pick for room {room:?} tile {tile:?}"))?;
            assert_eq!(v.0, "stones.dt1", "room {room:?} tile {tile:?}");
        }
    } else {
        assert!(def.is_empty());
    }
    Ok(())
}
