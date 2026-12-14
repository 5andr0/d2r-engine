//! variant: a variant-dependent floor tile without a pick is known on the
//! sub-tiles where all its DT1 candidates agree (`open_agreed_cells`); the other sub-tiles stay closed.
//! Camp + Blood Moor (+ Cold Plains), seed 3101:
//! - generated-room tiles (10, 52) and (14, 67), Stones.dt1 key (0, 24, 0), ten candidates: 14 of 25 sub-tiles agree
//!   (all 0x00), 11 depend on the pick;
//! - on [1, 2, 3]: the two generated-room tiles and the three `xrock.ds1` tiles (the joined plan shifts the tile
//!   coordinates), the same key and candidates. pick: the xrock tiles get a collision-only pick
//!   (`variantTilePicks1150`) and are no longer variant-dependent; `D2R_VARIANT_PICKS=0` keeps all five.
//! - genpick: with the generator hook (`tileBuildSeed`, `dt1Mask` on the out rooms) the generated-room tiles get
//!   collision-only picks from their room's tile build and leave the count.
//!
//! `piece_collision` alone keeps the from_window_sources gate (all 25 unknown). GameFiles test (fails without
//! D2R_GAME_FILES), CPU only.
use d2r_map::generation::collision::{CollisionReader, CollisionTables, PieceCollision, PieceGate, Provenance, Status, agreed_cells_on, open_agreed_cells, piece_collision};
use d2r_map::generation::floors::{FloorReader, piece_floors};
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::special_tiles::variant_picks_on;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine, variation_factory};
use d2r_map::generation::world::{ORIGIN_TILE, WorldConfig};
use std::path::PathBuf;
use std::sync::Arc;

type R<T> = Result<T, Box<dyn std::error::Error>>;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

fn engine_for(levels: &[i32], seed: u32) -> R<WindowEngine> {
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(seed), 0, levels, &opts)?;
    Ok(WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default()))
}

fn collision(engine: &WindowEngine) -> R<(PieceCollision, serde_json::Value)> {
    let p = engine.piece(0)?;
    let layout = p.record.layout.clone();
    let mut src = (engine.inputs().source)()?;
    let tables = CollisionTables::load(&mut *src).map_err(|e| e.0)?;
    let floors = piece_floors(&layout, 0, ORIGIN_TILE, &engine.inputs().floors, &mut FloorReader::new(&mut *src)).map_err(|e| e.to_string())?;
    let c = piece_collision(&layout, 0, &floors, &tables, &mut CollisionReader::new(&mut *src)).map_err(|e| e.0)?;
    Ok((c, layout))
}

/// (known, flags) of the 25 sub-tiles of joined tile `t`.
fn tile_cells(g: &PieceGate, t: [i64; 2]) -> Vec<(u8, u8)> {
    let w = g.width as i64;
    (0..25)
        .map(|k| {
            let (x, z) = (t[0] * 5 + k % 5 - g.origin[0], t[1] * 5 + k / 5 - g.origin[1]);
            let i = (z * w + x) as usize;
            (g.known[i], g.flags[i])
        })
        .collect()
}

fn check(levels: &[i32], expect: usize, picked: usize) -> R<()> {
    let engine = engine_for(levels, 3101)?;
    let (mut c, layout) = collision(&engine)?;
    // pick: the collision-only picks of variant cells without an HD special preset (xrock).
    let mut n_picks = 0;
    for t in layout["tiles"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
        for pk in t.get("variantTilePicks1150").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]) {
            n_picks += 1;
            println!("pick {levels:?} {} {}: {}", t["source"], pk["tile"], pk);
            let r = c.records.iter().find(|r| r.candidates.len() == 1 && r.candidates[0].0.ends_with(pk["dt1"].as_str().unwrap_or("?").rsplit('/').next().unwrap_or("?")) && r.candidates[0].1 as u64 == pk["index"].as_u64().unwrap_or(u64::MAX));
            assert!(r.is_some_and(|r| r.status == Status::Invariant), "{pk}: a picked record");
        }
    }
    assert_eq!(n_picks, picked, "{levels:?}: collision-only picks");
    // Generated-room picks (room-local tiles); each one's record is invariant now.
    let mut gen_picks = 0;
    for r in layout["interiorRooms"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
        for pk in r.get("variantTilePicks1150").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]) {
            gen_picks += 1;
            println!("genpick {levels:?} room [{}, {}] {}: {}", r["x"], r["y"], pk["tile"], pk);
            let tile = [r["x"].as_i64().unwrap_or(0) * 8 + pk["tile"][0].as_i64().unwrap_or(0), r["y"].as_i64().unwrap_or(0) * 8 + pk["tile"][1].as_i64().unwrap_or(0)];
            let rec = c.records.iter().rev().find(|x| x.tile == tile && x.kind == 0 && matches!(x.provenance, Provenance::GeneratedRoom { layer: "floor", .. }));
            assert!(rec.is_some_and(|x| x.status == Status::Invariant && x.candidates.len() == 1), "{pk}: a picked generated-room record at {tile:?}");
        }
    }
    let expect = expect - gen_picks;
    let before = c.gate.clone().ok_or("no gate")?;
    let opened = open_agreed_cells(&mut c, 0, &layout)?;
    let after = c.gate.clone().ok_or("no gate")?;
    let variant = c.records.iter().filter(|r| r.status == Status::VariantDependent).count();
    println!("variant agreed {levels:?}: {variant} variant-dependent records, {opened} sub-tiles opened; known {} -> {}", before.known_count(), after.known_count());
    // Never a closed-before cell that is not agreed, never a changed flag on a cell known before.
    for i in 0..before.known.len() {
        if before.known[i] != 0 {
            assert_eq!((after.known[i], after.flags[i]), (before.known[i], before.flags[i]), "cell {i} known before");
        }
    }
    let records: Vec<_> = c.records.iter().filter(|r| r.status == Status::VariantDependent).collect();
    assert_eq!(records.len(), expect, "{levels:?}: variant-dependent records");
    assert_eq!(opened, 14 * expect, "{levels:?}: 14 sub-tiles per record");
    for r in records {
        let t = r.tile;
        assert_eq!(r.kind, 0, "{t:?} floor");
        assert_eq!((r.style, r.sequence, r.candidates.len()), (24, 0, 10), "{t:?} key (0, 24, 0), ten candidates");
        let agreed = r.agreed.ok_or("no agreement")?;
        let b = tile_cells(&before, t);
        let a = tile_cells(&after, t);
        assert!(b.iter().all(|c| c.0 == 0), "{t:?}: pipeline17 gate keeps all 25 unknown");
        let n = agreed.iter().filter(|v| v.is_some()).count();
        assert_eq!(n, 14, "{t:?}: 14 of 25 sub-tiles agree");
        for k in 0..25 {
            match agreed[k] {
                Some(v) => assert_eq!(a[k], (1, v), "{t:?} sub-tile {k} agreed {v:#04x}"),
                None => assert_eq!(a[k].0, 0, "{t:?} sub-tile {k} depends on the pick, stays closed"),
            }
        }
        assert!(agreed.iter().flatten().all(|&v| v == 0), "{t:?}: the agreed sub-tiles are free");
        println!("variant {levels:?} {t:?} {:?}: 14 free sub-tiles opened, 11 pick-dependent closed", r.provenance);
    }
    Ok(())
}

#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn agreed_cells_of_unpicked_stone_tiles() -> R<()> {
    let endless = root().join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain");
    assert!(endless.is_dir(), "missing private input: pipeline17 terrain {}", endless.display());
    d2r_assets::gamefiles::require();
    if !agreed_cells_on() {
        println!("D2R_AGREED_CELLS=0: skipped");
        return Ok(());
    }
    check(&[1, 2], 2, 0)?;
    if variant_picks_on() {
        check(&[1, 2, 3], 2, 3)?;
    } else {
        check(&[1, 2, 3], 5, 0)?;
    }
    Ok(())
}
