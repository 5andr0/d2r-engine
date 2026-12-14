//! stone order 2: on the zip -21 camp + Blood Moor plan (levels [1, 2], seed 3101) the user's stone tile,
//! joined tile (74, 52) = `circle.ds1` (lvlprest Def 29) preset-local tile (2, 4), gets a
//! `specialTilePicks` entry, the picked special preset is placed there and the gate cells of the tile are
//! known (the picked DT1 tile's own flags). The pick is the 1.14d PickTile rule on the room seed, a
//! HYPOTHESIS for D2R. Also prints, for the report: the flags of the ten Stones.dt1 (0, 24, 0) candidates
//! and of the invariant stone tiles of circle.ds1, and how many of the variant-dependent preset tiles open
//! and draw on [1, 2] and [1, 2, 3]. GameFiles test (fails without D2R_GAME_FILES), CPU only.
use d2r_map::generation::collision::{CollisionReader, CollisionTables, PieceCollision, Provenance, Status, parse_dt1_collision, piece_collision};
use d2r_map::generation::floors::{FloorReader, piece_floors};
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use d2r_map::generation::special_tiles::{BorderPolicy, PickReader, PickTables, annotate_layout};
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine, variation_factory};
use d2r_map::generation::world::{ORIGIN_TILE, WorldConfig};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;

type R<T> = Result<T, Box<dyn std::error::Error>>;
const STONES: &str = "data/global/tiles/act1/outdoors/stones.dt1";

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

fn bits(f: &[u8; 25]) -> String {
    let u = f.iter().fold(0u8, |a, &b| a | b);
    let rows: Vec<String> = (0..5).map(|z| (0..5).map(|x| format!("{:02x}", f[z * 5 + x])).collect::<Vec<_>>().join(" ")).collect();
    format!("union {u:#04x}, blocked (0x9) {} of 25, missile barrier (0x4) {} of 25, rows [{}]", f.iter().filter(|&&b| b & 0x9 != 0).count(), f.iter().filter(|&&b| b & 0x4 != 0).count(), rows.join(" | "))
}

fn strip(layout: &Value) -> Value {
    let mut l = layout.clone();
    for t in l["tiles"].as_array_mut().into_iter().flatten() {
        if let Some(o) = t.as_object_mut() {
            o.remove("specialTilePicks");
        }
    }
    l
}

fn collision(engine: &WindowEngine, layout: &Value) -> R<PieceCollision> {
    let mut src = (engine.inputs().source)()?;
    let tables = CollisionTables::load(&mut *src).map_err(|e| e.0)?;
    let floors = piece_floors(layout, 0, ORIGIN_TILE, &engine.inputs().floors, &mut FloorReader::new(&mut *src)).map_err(|e| e.to_string())?;
    Ok(piece_collision(layout, 0, &floors, &tables, &mut CollisionReader::new(&mut *src)).map_err(|e| e.0)?)
}

/// Variant-dependent preset floor records of `c` (tile, source).
fn variant_preset_tiles(c: &PieceCollision) -> Vec<([i64; 2], String)> {
    c.records
        .iter()
        .filter(|r| r.kind == 0 && r.status == Status::VariantDependent)
        .filter_map(|r| match &r.provenance {
            Provenance::Preset { source, .. } => Some((r.tile, source.clone())),
            _ => None,
        })
        .collect()
}

fn engine_for(levels: &[i32], seed: u32) -> R<WindowEngine> {
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(seed), 0, levels, &opts)?;
    Ok(WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default()))
}

/// Counts for one plan: variant-dependent preset tiles before, how many of them got a pick (open) and how
/// many of the picks draw a special preset.
fn counts(engine: &WindowEngine, label: &str) -> R<(usize, usize, usize)> {
    let p = engine.piece(0)?;
    let before = collision(engine, &strip(&p.record.layout))?;
    let after = collision(engine, &p.record.layout)?;
    let vb = variant_preset_tiles(&before);
    let va = variant_preset_tiles(&after);
    assert!(after.gaps.iter().all(|g| !g["reason"].as_str().unwrap_or("").starts_with("special tile pick")), "{:?}", after.gaps);
    let opened = vb.len() - va.len();
    let a = p.record.assembly.as_deref().ok_or("no assembly")?;
    let drawn: std::collections::BTreeSet<(i64, i64, i64)> = a
        .placements
        .iter()
        .filter(|q| q.placement.value["kind"] == "specialTile")
        .map(|q| {
            let v = &q.placement.value;
            (v["def"].as_i64().unwrap_or(-1) * 1_000_000 + v["cell"][0].as_i64().unwrap_or(0) * 1000 + v["cell"][1].as_i64().unwrap_or(0), v["tile"][0].as_i64().unwrap_or(0), v["tile"][1].as_i64().unwrap_or(0))
        })
        .collect();
    eprintln!("{label}: {} variant-dependent preset floor tiles without picks; {opened} opened by a pick ({} left: {:?}); {} special-tile placements at {} tiles", vb.len(), va.len(), va, a.placements.iter().filter(|q| q.placement.value["kind"] == "specialTile").count(), drawn.len());
    Ok((vb.len(), opened, drawn.len()))
}

#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn plan_12_seed3101_stone_tile_is_picked_drawn_and_known() -> R<()> {
    let endless = root().join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain");
    assert!(endless.is_dir(), "missing private input: pipeline17 terrain {}", endless.display());
    d2r_assets::gamefiles::require();
    if !d2r_map::generation::special_tiles::enabled() {
        eprintln!("skipped: D2R_SPECIAL_TILES=0");
        return Ok(());
    }
    let engine = engine_for(&[1, 2], 3101)?;
    let p = engine.piece(0)?;
    // The circle instance whose origin is tile (72, 48).
    let tiles = p.record.layout["tiles"].as_array().ok_or("tiles")?;
    let circle = tiles
        .iter()
        .find(|t| t["def"] == 29 && d2r_map::generation::layout::layout_tile_origin(t) == Some([72, 48]))
        .ok_or("no circle.ds1 instance at tile (72, 48)")?;
    let picks = circle["specialTilePicks"].as_array().ok_or("circle has no specialTilePicks")?;
    eprintln!("circle (72, 48) picks: {}", serde_json::to_string(picks)?);
    let pick = picks.iter().find(|k| k["tile"] == serde_json::json!([2, 4])).ok_or("no pick at preset-local (2, 4)")?;
    assert_eq!(pick["dt1"], STONES);
    let index = pick["index"].as_i64().ok_or("index")?;
    assert!([29, 30, 31, 32, 33, 36, 37, 38, 39, 40].contains(&index), "{pick}");

    // The same pick under the other border hypothesis (a built neighbour takes the border draws).
    {
        let mut src = (engine.inputs().source)()?;
        let tables = PickTables::load(&mut *src)?;
        let mut alt = strip(&p.record.layout);
        let mut pr = PickReader::default();
        annotate_layout(&mut alt, &tables, &engine.inputs().assembly.presets, &mut pr, &mut *src, BorderPolicy::NeighbourBuilt)?;
        let alt_pick = alt["tiles"]
            .as_array()
            .and_then(|a| a.iter().find(|t| t["def"] == 29 && d2r_map::generation::layout::layout_tile_origin(t) == Some([72, 48])))
            .and_then(|t| t["specialTilePicks"].as_array()?.iter().find(|k| k["tile"] == serde_json::json!([2, 4])).cloned());
        eprintln!("(74, 52) pick: default policy (no neighbour built) {pick}; NeighbourBuilt {alt_pick:?}");
    }

    // Drawn: the picked tile's special preset at 10 * (origin + tile) = HD (740, 0, 520).
    let a = p.record.assembly.as_deref().ok_or("no assembly")?;
    let placed: Vec<(String, Value)> = a
        .placements
        .iter()
        .filter(|q| q.placement.value["kind"] == "specialTile" && q.placement.value["def"] == 29 && q.placement.value["tile"] == serde_json::json!([2, 4]))
        .map(|q| (q.row.resolved_model.to_string(), q.offset.to_value()))
        .collect();
    eprintln!("(74, 52) special preset placements: {placed:?}");
    assert!(!placed.is_empty(), "the picked special preset is placed");
    assert!(placed.iter().any(|(m, _)| m.contains("/act1_outdoors_rocks/") || m.contains("boulder") || m.contains("fieldstone")), "a stone model is placed");

    // Known: the gate the viewer reads (piece_gate) has the 25 cells of tile (74, 52) known.
    let gate = engine.piece_gate(0)?;
    let mut rows = Vec::new();
    for z in 260..265 {
        let mut row = String::new();
        for x in 370..375 {
            let i = (z * gate.width as i64 + x) as usize;
            assert_eq!(gate.known[i], 1, "cell ({x}, {z}) known");
            row.push_str(&format!("{:02x} ", gate.flags[i]));
        }
        rows.push(row);
    }
    eprintln!("(74, 52) gate flags after the pick (Stones.dt1 tile {index}): {}", rows.join("| "));

    // Point 2 of the root addition: flags of the ten candidates and of circle.ds1's invariant stones.
    let mut src = (engine.inputs().source)()?;
    let lib = parse_dt1_collision(src.read(STONES)?.bytes()).map_err(|e| e.0)?;
    for t in lib.iter().filter(|t| (t.kind, t.style, t.sequence) == (0, 24, 0)) {
        eprintln!("Stones.dt1 (0,24,0) tile {:2} rarity {}: {}", t.index, t.rarity, bits(&t.flags));
    }
    let c = collision(&engine, &p.record.layout)?;
    for r in c.records.iter().filter(|r| (72..81).contains(&r.tile[0]) && (48..57).contains(&r.tile[1])) {
        if let (Status::Invariant, Some(f), Provenance::Preset { source, layer, .. }) = (r.status, r.flags.as_ref(), &r.provenance) {
            if source.ends_with("circle.ds1") && f.iter().any(|&b| b != 0) {
                eprintln!("circle.ds1 {layer} tile {:?} key ({},{},{}) {:?}: {}", r.tile, r.kind, r.style, r.sequence, r.candidates, bits(f));
            }
        }
    }

    // Counts (14 / 31 variant-dependent preset tiles of the census).
    let (v12, o12, d12) = counts(&engine, "plan [1, 2]")?;
    let e3 = engine_for(&[1, 2, 3], 3101)?;
    let (v123, o123, d123) = counts(&e3, "plan [1, 2, 3]")?;
    eprintln!("COUNTS [1,2]: {o12}/{v12} opened, {d12} drawn; [1,2,3]: {o123}/{v123} opened, {d123} drawn");
    // Census of the finding report: 14 / 31 Stones.dt1 (0,24,0) preset tiles with special presets; on
    // [1, 2, 3] the xrock tiles (no special preset) stay variant-dependent.
    assert_eq!((v12, o12), (14, 14));
    assert_eq!(o123, 31);
    Ok(())
}

/// Off switch: with `D2R_SPECIAL_TILES=0` the plan has no picks, the stone tile (74, 52) keeps its 25
/// cells unknown (closed) and nothing is placed there (today's behaviour). Runs only with the switch set.
#[test]
fn off_switch_keeps_the_tile_closed_and_undrawn() -> R<()> {
    if d2r_map::generation::special_tiles::enabled() {
        eprintln!("skipped: needs D2R_SPECIAL_TILES=0");
        return Ok(());
    }
    d2r_assets::gamefiles::require();
    let engine = engine_for(&[1, 2], 3101)?;
    let p = engine.piece(0)?;
    assert!(p.record.layout["tiles"].as_array().ok_or("tiles")?.iter().all(|t| t.get("specialTilePicks").is_none()));
    let a = p.record.assembly.as_deref().ok_or("no assembly")?;
    assert!(a.placements.iter().all(|q| q.placement.value["kind"] != "specialTile"));
    let gate = engine.piece_gate(0)?;
    for z in 260..265i64 {
        for x in 370..375i64 {
            assert_eq!(gate.known[(z * gate.width as i64 + x) as usize], 0, "cell ({x}, {z}) unknown with the switch off");
        }
    }
    eprintln!("off switch: no picks, no special-tile placements, tile (74, 52) closed as unknown");
    Ok(())
}
