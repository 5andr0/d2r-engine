//! Packed DS1 bit 16 (`bFillLOS`) -> missile barrier 0x4 and bit 17
//! (`bUnwalkable`) -> wall 0x1 on all 25 sub-tiles (SOURCE classic InitTileData; that D2R keeps it is a
//! HYPOTHESIS). Camp + Blood Moor (+ Cold Plains), seed 3101: the ON path (default) against the OFF path
//! (`D2R_UNWALKABLE_WALL=0`, the from_window_sources rule: bit-17 records unknown). Every cell the ON path makes known
//! carries the wall bit, and the walkable cell count does not change (unknown and 0x1 are both closed for the
//! walk). Missiles: under the default `UnknownPolicy::Block` (missile_collision, AUTHORED) a mask without 0x1
//! (CollideType 3: 0x184) already tested an unknown cell's flags, so the verdict changes only where the cell gains
//! the missile barrier 0x4 (from the now-known record's DT1 flags or bit 16): CollideType 3 missiles newly stop
//! there. Under the old `BlockAll` rule every newly known cell without 0x4 would be a cell they no longer stop on.
//! GameFiles test (fails without D2R_GAME_FILES), CPU only.
use d2r_map::generation::collision::{CollisionReader, CollisionTables, FILL_LOS_BIT, FILL_LOS_FLAGS, GATE_REJECT_BIT, PieceGate, UNWALKABLE_FLAGS, piece_collision, piece_gate};
use d2r_map::generation::floors::{FloorReader, piece_floors};
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine, variation_factory};
use d2r_map::generation::world::{ORIGIN_TILE, WorldConfig};
use std::path::PathBuf;
use std::sync::Arc;

type R<T> = Result<T, Box<dyn std::error::Error>>;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

fn walkable(g: &PieceGate) -> usize {
    g.known.iter().zip(&g.flags).filter(|(k, f)| **k == 1 && **f & 0x9 == 0).count()
}

#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn bit16_bit17_on_against_off() -> R<()> {
    let endless = root().join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain");
    assert!(endless.is_dir(), "missing private input: pipeline17 terrain {}", endless.display());
    d2r_assets::gamefiles::require();
    let root = root();
    for levels in [&[1, 2][..], &[1, 2, 3][..]] {
        let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
        let mut g = SeedGenerator::open(&root)?;
        let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
        let j = g.joined_plan(UserSeed::CommandLine(3101), 0, levels, &opts)?;
        let engine = WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default());
        let layout = engine.piece(0)?.record.layout.clone();
        let mut src = (engine.inputs().source)()?;
        let tables = CollisionTables::load(&mut *src).map_err(|e| e.0)?;
        let floors = piece_floors(&layout, 0, ORIGIN_TILE, &engine.inputs().floors, &mut FloorReader::new(&mut *src)).map_err(|e| e.to_string())?;
        let c = piece_collision(&layout, 0, &floors, &tables, &mut CollisionReader::new(&mut *src)).map_err(|e| e.0)?;
        let off = piece_gate(&c, 0, &layout, false).map_err(|e| e.0)?;
        let on = piece_gate(&c, 0, &layout, true).map_err(|e| e.0)?;
        let bit16 = c.records.iter().filter(|r| r.packed & FILL_LOS_BIT != 0).count();
        let bit17 = c.records.iter().filter(|r| r.packed & GATE_REJECT_BIT != 0).count();
        let (mut newly, mut with4, mut ct3) = (0usize, 0usize, 0usize);
        let mut gain4 = 0usize;
        for k in 0..on.known.len() {
            if off.known[k] == 0 && on.known[k] == 1 {
                assert_eq!(on.flags[k] & UNWALKABLE_FLAGS, UNWALKABLE_FLAGS, "{levels:?} cell {k}: newly known without the wall bit");
                newly += 1;
                gain4 += usize::from(off.flags[k] & FILL_LOS_FLAGS == 0 && on.flags[k] & FILL_LOS_FLAGS != 0);
                if on.flags[k] & FILL_LOS_FLAGS != 0 {
                    with4 += 1;
                } else {
                    ct3 += 1;
                }
            }
        }
        println!(
            "bmcol seed 3101 {levels:?}: {bit16} bit-16 records, {bit17} bit-17 records; known {} -> {}; newly known {newly} (all 0x1), {with4} also 0x4 ({gain4} gain 0x4: CollideType 3 missiles newly stop there under UnknownPolicy::Block; {ct3} without 0x4 would be newly passable only under the old BlockAll rule); walkable {} -> {}",
            off.known_count(),
            on.known_count(),
            walkable(&off),
            walkable(&on)
        );
        assert_eq!(walkable(&off), walkable(&on), "{levels:?}: the bit-17 rule must not open a walkable cell");
        assert_eq!(on.known_count() - off.known_count(), newly);
        assert!(bit17 == 0 || newly > 0, "{levels:?}: bit-17 records but no newly known cell");
        // OR only adds bits: no cell loses 0x4 (no missile verdict opens under UnknownPolicy::Block).
        assert!(off.flags.iter().zip(&on.flags).all(|(a, b)| a & !b == 0));
    }
    Ok(())
}
