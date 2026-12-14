//! coldplains, memory B3/B4 (CPU only): the resident ring records and the per-room
//! entry points against the whole-plan results.
//!
//! * `ring_records_equal_the_window_records` (GameFiles, ignored): seed 3101, camp+moor and
//!   five Act I levels. `PlanRingRecords::ring_block(origin, None)` equals
//!   `StampSet::window_records_biomes` byte for byte at every 16-tile window key and at odd
//!   ring origins; `ring_block(origin, Some(default))` equals `window_records_with` under the
//!   effective biome (room, else the current default; HYPOTHESIS reading). The tile query
//!   agrees with the engine's biomes and floor lookup. Prints the build time, the ring block
//!   time and the number of tiles whose stamps change under the default reading.
//! * `rooms_equal_the_whole_plan` (GameFiles, ignored): `assemble_room` and `room_floors` of
//!   every plan cell together equal `assemble_typed` and `piece_floors` of the whole plan:
//!   placements, entities and ground rows per cell in whole-plan order (JSON bytes), floor
//!   records and tile biomes by tile. Prints per-room CPU times.
//!
//! Run: `cargo test --profile iter -p d2r-map --test resident_ring -- --ignored --nocapture
//! --test-threads 1` with D2R_WINDOW_FIXTURE_ROOT, D2R_GAME_FILES and D2R_CASCLIB set.
use d2r_map::generation::assembly::{assemble_room, assemble_typed, join_piece, python_sha256, substitution_cell, AssemblyInputs, DefinitionReader, ExpansionCache};
use d2r_map::generation::floors::{join_floor_layout, piece_floors, room_floors, FloorReader, FloorRecord};
use d2r_map::generation::ring_records::{PlanRingRecords, RingLevel};
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{level_refs, JoinedPlan, PlanOptions, SeedGenerator};
use d2r_map::generation::stamps::{tile_ranks, StampSet, GRID, TILE_RECORD_BYTES};
use d2r_map::generation::window_producer::{variation_factory, EngineConfig, RetainedRingFiles, PieceData, ProducerInputs, WindowEngine};
use d2r_map::generation::world::{WorldConfig, ORIGIN_TILE};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

type R<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const SEED: u32 = 3101;
const PLANS: [&str; 2] = [
    "rogue-encampment+blood-moor",
    "rogue-encampment+blood-moor+cold-plains+stony-field+burial-grounds",
];

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

fn stats(mut v: Vec<f64>) -> String {
    if v.is_empty() {
        return "none".into();
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let p95 = v[((v.len() as f64 * 0.95).ceil() as usize).saturating_sub(1)];
    format!("n {} median {:.2} p95 {:.2} max {:.2} sum {:.0} ms", v.len(), v[v.len() / 2], p95, v[v.len() - 1], v.iter().sum::<f64>())
}

struct Plan {
    joined: JoinedPlan,
    levels: Vec<RingLevel>,
    engine: WindowEngine,
    piece: Arc<PieceData>,
}

fn plan(g: &mut SeedGenerator, levels: &str) -> R<Plan> {
    let user = UserSeed::CommandLine(SEED);
    let ids = level_refs(levels).ok_or("unknown level")?;
    let joined = g.joined_plan(user, 0, &ids, &PlanOptions::default())?;
    let world = g.act1_world(user, 0)?;
    let ring_levels = RingLevel::of_joined(&joined, &world)?;
    let r = root();
    let compute = Arc::new(RetainedRingFiles::region5(&r)?);
    let inputs = ProducerInputs::from_window_sources(&r, WorldConfig::default(), compute)?.with_plan(joined.plan.clone())?;
    let engine = WindowEngine::new(inputs, EngineConfig::default());
    let piece = engine.piece(0)?;
    Ok(Plan { joined, levels: ring_levels, engine, piece })
}

fn ready() -> R<bool> {
    d2r_assets::gamefiles::require();
    Ok(true)
}

#[test]
#[ignore = "needs D2R_GAME_FILES (installed game storage); run alone"]
fn ring_records_equal_the_window_records() -> R<()> {
    if !ready()? {
        return Ok(());
    }
    let mut g = SeedGenerator::open(&root())?;
    for levels in PLANS {
        let p = plan(&mut g, levels)?;
        let doc = p.piece.record.assembly.as_deref().ok_or("assembled")?;
        let set = Arc::new(StampSet::from_pieces(&[doc], ORIGIN_TILE, p.engine.inputs().anchor, 0)?);
        let t = Instant::now();
        let ring = PlanRingRecords::build(&p.levels, &p.piece.biomes, &p.piece.floors, set.clone())?;
        let build = ms(t);
        let defaults: Vec<Arc<str>> = ring.levels.iter().filter_map(|l| l.default_biome.clone()).collect();
        assert!(!defaults.is_empty());
        let default = defaults[0].clone();
        assert!(defaults.iter().all(|d| *d == default), "{levels}: one candidate default for these Act I levels: {defaults:?}");

        // Tile query against the engine's whole-plan lookups.
        for (t, b) in &p.piece.biomes {
            let q = ring.tile(*t);
            assert_eq!(q.biome, Some(&**b), "{levels}: tile {t:?}");
            assert_eq!(q.floor, p.piece.floors.get(t).copied(), "{levels}: tile {t:?}");
            assert!(q.level.is_some());
        }
        for t in p.piece.floors.keys() {
            assert!(p.piece.biomes.contains_key(t), "{levels}: floor tile {t:?} without a room biome");
        }

        let cells = p.joined.plan.size_cells;
        let tiles = [cells[0] as i64 * 8, cells[1] as i64 * 8];
        let mut origins = Vec::new();
        for z in (0..tiles[1]).step_by(16) {
            for x in (0..tiles[0]).step_by(16) {
                origins.push([x, z]);
                origins.push([x + 7, z + 3]);
            }
        }
        origins.push([-9, -9]);
        let (mut times, mut changed_tiles, mut changed_rings, mut position_dependent) = (Vec::new(), 0usize, 0usize, 0usize);
        for &o in &origins {
            let t = Instant::now();
            let got = ring.ring_block(o, None)?;
            times.push(ms(t));
            let want = set.window_records_biomes(o, &p.piece.biomes);
            for k in 0..GRID * GRID {
                let (a, b) = (tile_ranks(&got, k), tile_ranks(&want, k));
                if a != b {
                    let tile = [o[0] + (k % GRID) as i64, o[1] + (k / GRID) as i64];
                    let names = |v: &[u32]| v.iter().map(|&r| set.stamps[r as usize].entity.clone()).collect::<Vec<_>>();
                    panic!(
                        "{levels}: ring {o:?} tile {tile:?} (k {k}): ring {a:?} {:?} vs window {b:?} {:?}; biome {:?}",
                        names(&a),
                        names(&b),
                        p.piece.biomes.get(&tile)
                    );
                }
            }
            assert_eq!(got, want, "{levels}: ring {o:?}, room tiles only");
            // Tiles whose written stamps differ from their first two candidates (the ring's query rejection).
            for k in 0..GRID * GRID {
                let tile = [o[0] + (k % GRID) as i64, o[1] + (k / GRID) as i64];
                let c = ring.tile(tile).stamps;
                position_dependent += (tile_ranks(&got, k) != c[..c.len().min(2)]) as usize;
            }
            let eff = ring.ring_block(o, Some(&default))?;
            let want = set.window_records_with(o, |k| {
                let tile = [o[0] + (k % GRID) as i64, o[1] + (k / GRID) as i64];
                Some(p.piece.biomes.get(&tile).map(|b| &**b).unwrap_or(&*default))
            });
            assert_eq!(eff, want, "{levels}: ring {o:?}, effective biome");
            let n = (0..GRID * GRID)
                .filter(|k| got[k * TILE_RECORD_BYTES..(k + 1) * TILE_RECORD_BYTES] != eff[k * TILE_RECORD_BYTES..(k + 1) * TILE_RECORD_BYTES])
                .count();
            changed_tiles += n;
            changed_rings += (n > 0) as usize;
        }
        let room_hits: usize = ring.levels.iter().map(|l| l.hits.len()).sum();
        let room_entries: usize = ring.levels.iter().map(|l| l.hits.entries()).sum();
        let default_hits = ring.default_hits.get(&default).map_or(0, |h| h.len());
        eprintln!(
            "{levels}: {} stamps; build {build:.1} ms; {} room tiles, {room_hits} with candidate stamps ({room_entries} entries), {default_hits} non-room tiles with stamps under {default}; \
             ~{:.2} MB; ring_block {}; {} rings checked, {changed_rings} change under the default reading ({changed_tiles} tile records); {position_dependent} ring tile records differ from the tile's first two candidates (window query rejection)",
            set.stamps.len(),
            p.piece.biomes.len(),
            ring.approx_bytes() as f64 / 1e6,
            stats(times),
            origins.len(),
        );
    }
    Ok(())
}

/// The layout cell a placement belongs to: a preset's origin tile / 8, a cluster's room.
fn cell_of(prov: &Value) -> [i64; 2] {
    match prov["kind"].as_str() {
        Some("preset") => match prov.get("originTiles") {
            Some(o) => [o[0].as_i64().unwrap().div_euclid(8), o[1].as_i64().unwrap().div_euclid(8)],
            None => [prov["cell"][0].as_i64().unwrap(), prov["cell"][1].as_i64().unwrap()],
        },
        Some("cluster") => substitution_cell(prov, ORIGIN_TILE).unwrap(),
        k => panic!("placement kind {k:?}"),
    }
}

fn by_cell(rows: impl Iterator<Item = (Value, [i64; 2])>) -> HashMap<[i64; 2], Vec<Vec<u8>>> {
    let mut m: HashMap<[i64; 2], Vec<Vec<u8>>> = HashMap::new();
    for (v, c) in rows {
        m.entry(c).or_default().push(serde_json::to_vec(&v).unwrap());
    }
    m
}

fn records(r: &[FloorRecord]) -> HashMap<[i64; 2], [u32; 4]> {
    r.iter().map(|r| (r.tile, r.record)).collect()
}

#[test]
#[ignore = "needs D2R_GAME_FILES (installed game storage); run alone"]
fn rooms_equal_the_whole_plan() -> R<()> {
    if !ready()? {
        return Ok(());
    }
    let mut g = SeedGenerator::open(&root())?;
    for levels in PLANS {
        let p = plan(&mut g, levels)?;
        let inputs = p.engine.inputs();
        let layout = &p.piece.record.layout;
        let ainputs = AssemblyInputs { catalog: &inputs.assembly.catalog, presets: &inputs.assembly.presets };
        let factory = variation_factory(inputs.source.clone());
        let cache = ExpansionCache::default();
        let mut src = (inputs.source)()?;
        let mut fsrc = (inputs.source)()?;

        // Whole plan with this test's readers (equal to the engine's piece 0).
        let joined = join_piece(layout, 0);
        let t = Instant::now();
        let whole = {
            let mut reader = DefinitionReader::with_cache(&mut *src, cache.clone());
            if let Some(f) = &factory {
                reader.set_variation_draw_source(f());
            }
            assemble_typed(&joined, ORIGIN_TILE, &ainputs, &mut reader)?
        };
        let whole_assembly = ms(t);
        let engine_doc = p.piece.record.assembly.as_deref().ok_or("assembled")?;
        assert_eq!(whole.placements.len(), engine_doc.placements.len(), "{levels}: whole assembly vs engine piece 0");
        let t = Instant::now();
        let whole_floors = piece_floors(layout, 0, ORIGIN_TILE, &inputs.floors, &mut FloorReader::new(&mut *src))?;
        let whole_floors_ms = ms(t);
        assert_eq!(records(&whole_floors.combined), p.piece.floors, "{levels}: whole floors vs engine piece 0");

        let want_p = by_cell(whole.placements.iter().map(|x| (x.to_value(), cell_of(&x.placement.value))));
        let want_e = by_cell(whole.entities.iter().map(|x| (x.to_value(), cell_of(&x.placement.value))));
        let want_g = by_cell(whole.room_ground.iter().map(|v| (v.clone(), [v["cell"][0].as_i64().unwrap(), v["cell"][1].as_i64().unwrap()])));

        let t = Instant::now();
        let sha = python_sha256(&joined);
        let sha_ms = ms(t);
        assert_eq!(sha, whole.source_layout_sha256);
        let fjoined = join_floor_layout(layout, 0)?;
        // One floor reader for every room (DT1, DS1 and biome caches resident, as in the whole plan).
        let mut freader = FloorReader::new(&mut *fsrc);
        let t = Instant::now();
        let _ = piece_floors(layout, 0, ORIGIN_TILE, &inputs.floors, &mut freader)?;
        let warm_floors = ms(t);
        let t = Instant::now();
        let _ = piece_floors(layout, 0, ORIGIN_TILE, &inputs.floors, &mut freader)?;
        let warm_floors2 = ms(t);
        let cells = p.joined.plan.size_cells;
        let (mut at, mut ft) = (Vec::new(), Vec::new());
        let (mut n_p, mut n_e, mut n_g) = (0, 0, 0);
        let mut floors_union: HashMap<[i64; 2], [u32; 4]> = HashMap::new();
        let mut biomes_union: HashMap<[i64; 2], Arc<str>> = HashMap::new();
        let mut filled = 0;
        let mut empty_a = Vec::new();
        for cz in 0..cells[1] as i64 {
            for cx in 0..cells[0] as i64 {
                let c = [cx, cz];
                let t = Instant::now();
                let room = {
                    let mut reader = DefinitionReader::with_cache(&mut *src, cache.clone());
                    if let Some(f) = &factory {
                        reader.set_variation_draw_source(f());
                    }
                    assemble_room(&joined, &sha, ORIGIN_TILE, &ainputs, &mut reader, c)?
                };
                let a_ms = ms(t);
                let t = Instant::now();
                let f = room_floors(&fjoined, ORIGIN_TILE, &inputs.floors, &mut freader, c)?;
                let f_ms = ms(t);
                let empty = Vec::new();
                let got_p: Vec<Vec<u8>> = room.placements.iter().map(|x| serde_json::to_vec(&x.to_value()).unwrap()).collect();
                let got_e: Vec<Vec<u8>> = room.entities.iter().map(|x| serde_json::to_vec(&x.to_value()).unwrap()).collect();
                let got_g: Vec<Vec<u8>> = room.room_ground.iter().map(|v| serde_json::to_vec(v).unwrap()).collect();
                assert!(got_p == *want_p.get(&c).unwrap_or(&empty), "{levels}: cell {c:?} placements ({} vs {})", got_p.len(), want_p.get(&c).map_or(0, |v| v.len()));
                assert!(got_e == *want_e.get(&c).unwrap_or(&empty), "{levels}: cell {c:?} entities");
                assert!(got_g == *want_g.get(&c).unwrap_or(&empty), "{levels}: cell {c:?} ground");
                n_p += got_p.len();
                n_e += got_e.len();
                n_g += got_g.len();
                for r in &f.combined {
                    assert!(floors_union.insert(r.tile, r.record).is_none(), "{levels}: floor tile {:?} in two cells", r.tile);
                }
                for (t, b) in &f.tile_biomes {
                    assert_eq!([t[0].div_euclid(8), t[1].div_euclid(8)], c, "{levels}: biome tile {t:?} outside cell {c:?}");
                    biomes_union.insert(*t, b.clone());
                }
                if !got_p.is_empty() || !f.combined.is_empty() || !f.tile_biomes.is_empty() {
                    filled += 1;
                    at.push(a_ms);
                    ft.push(f_ms);
                } else {
                    empty_a.push(a_ms);
                }
            }
        }
        assert_eq!((n_p, n_e, n_g), (whole.placements.len(), whole.entities.len(), whole.room_ground.len()), "{levels}: totals");
        assert_eq!(floors_union, records(&whole_floors.combined), "{levels}: floor records");
        assert_eq!(biomes_union, whole_floors.tile_biomes, "{levels}: tile biomes");
        eprintln!(
            "{levels}: whole plan assembly {whole_assembly:.0} ms ({} placements), floors {whole_floors_ms:.0} ms with a new reader, {warm_floors:.0} / {warm_floors2:.0} ms on the reused reader ({} records); \
             {filled} non-empty cells of {}: per-room assembly {}; per-room floors {}; assembly of an empty cell {}; layout SHA-256 once {sha_ms:.2} ms",
            whole.placements.len(),
            whole_floors.combined.len(),
            cells[0] * cells[1],
            stats(at),
            stats(ft),
            stats(empty_a),
        );
    }
    Ok(())
}
