//! The floor writer input on the viewer's own plan route (seed 3101, levels [1, 2], variation factory,
//! plan piece layout with special tile picks), switch off and on, at the camp exit plan tiles (69, 40) / (69, 41).
//! GameFiles test (fails without D2R_GAME_FILES), CPU only.
use d2r_map::generation::floor_writer_room::FLOOR_WRITER_ENV;
use d2r_map::generation::floors::{FloorReader, piece_floors};
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator};
use d2r_map::generation::special_tiles::{BorderPolicy, PickReader, PickTables, annotate_layout};
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, PieceProvider, ProducerInputs, WindowEngine, variation_factory};
use d2r_map::generation::world::{ORIGIN_TILE, WorldConfig};
use std::path::PathBuf;
use std::sync::Arc;

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn viewer_plan_floor_writer_input() -> Result<(), Box<dyn std::error::Error>> {
    let endless = root().join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain");
    assert!(endless.is_dir(), "missing private input: pipeline17 terrain {}", endless.display());
    d2r_assets::gamefiles::require();
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(3101), 0, &[1, 2], &opts)?;
    let engine = WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default());
    let PieceProvider::Plan(p) = &engine.inputs().pieces else { return Err("no plan".into()) };
    let mut layout = p.layout.clone();
    let mut src = (engine.inputs().source)()?;
    let tables = PickTables::load(&mut *src).map_err(|e| e.0)?;
    annotate_layout(&mut layout, &tables, &engine.inputs().assembly.presets, &mut PickReader::default(), &mut *src, BorderPolicy::default()).map_err(|e| e.0)?;
    for on in [false, true] {
        // SAFETY: this test binary runs this one test.
        unsafe { std::env::set_var(FLOOR_WRITER_ENV, if on { "1" } else { "0" }) };
        let f = piece_floors(&layout, 0, ORIGIN_TILE, &engine.inputs().floors, &mut FloorReader::new(&mut *src)).map_err(|e| e.to_string())?;
        let w: Vec<_> = f.unresolved.iter().filter(|u| u["reason"].as_str().is_some_and(|s| s.starts_with("floor writer"))).collect();
        eprintln!("switch {}: {} records, writer UNRESOLVED {}", on as u8, f.combined.len(), w.len());
        for u in w.iter().take(10) {
            eprintln!("  {u}");
        }
        for t in [[69, 40], [69, 41]] {
            eprintln!("  tile {t:?}: {:?}", f.combined.iter().find(|c| c.tile == t).map(|c| c.record));
        }
    }
    // The viewer's own piece step (special picks + assembly + floors), one engine per switch state.
    for on in [false, true] {
        unsafe { std::env::set_var(FLOOR_WRITER_ENV, if on { "1" } else { "0" }) };
        let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
        let e = WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default());
        let p = e.piece(0).map_err(|e| format!("{e:?}"))?;
        eprintln!("engine piece switch {}: {} records, unresolved {}, presetRooms {} (plan layout {})", on as u8, p.floor_records, p.floor_unresolved,
            p.record.layout["presetRooms"].as_array().map_or(0, |a| a.len()), layout["presetRooms"].as_array().map_or(0, |a| a.len()));
        for t in [[69, 40], [69, 41]] {
            eprintln!("  engine tile {t:?}: {:?}", p.floors.get(&t));
        }
        let f = piece_floors(&p.record.layout, 0, ORIGIN_TILE, &e.inputs().floors, &mut FloorReader::new(&mut *src)).map_err(|e| e.to_string())?;
        let w: Vec<_> = f.unresolved.iter().filter(|u| u["reason"].as_str().is_some_and(|s| s.starts_with("floor writer"))).collect();
        eprintln!("  on the engine record layout: writer UNRESOLVED {}, tile [69, 40] {:?}", w.len(), f.combined.iter().find(|c| c.tile == [69, 40]).map(|c| c.record));
        for u in w.iter().take(6) {
            eprintln!("    {u}");
        }
    }
    Ok(())
}

/// The terrain stamps of window 64-32 around the camp exit (plan tiles 64..81 x 32..49): which stamp
/// entities and masks paint the composite there (CB7 rows 9..23). CPU only, a listing for the G1/G2 bare-area question.
#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn viewer_camp_exit_stamps() -> Result<(), Box<dyn std::error::Error>> {
    let endless = root().join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain");
    assert!(endless.is_dir(), "missing private input: pipeline17 terrain {}", endless.display());
    d2r_assets::gamefiles::require();
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(3101), 0, &[1, 2], &opts)?;
    let e = WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default());
    // `D2R_STAMPS_WINDOW=x,z` picks another window (default 64,32, the camp exit).
    let wk: Vec<i64> = std::env::var("D2R_STAMPS_WINDOW").unwrap_or_else(|_| "64,32".into()).split(',').map(|v| v.trim().parse().unwrap()).collect();
    let (wx, wz) = (wk[0], wk[1]);
    let s = e.stage(d2r_map::generation::stream_source::WindowKey { x: wx as _, z: wz as _ }).map_err(|e| format!("{e:?}"))?.ok_or("outside")?;
    let set = &s.neighbourhood.stamps;
    eprintln!("neighbourhood stamps {}", set.stamps.len());
    let mut seen = std::collections::BTreeMap::new();
    for z in wz..wz + 18 {
        let mut row = String::new();
        for x in wx..wx + 18 {
            let k = ((x - wx) + (z - wz) * 18) as usize;
            let rec = &s.stamp_block[k * 240..(k + 1) * 240];
            let n = u32::from_le_bytes(rec[0..4].try_into()?);
            row.push_str(&format!("{n}"));
            for j in 0..n as usize {
                // Rank of the stamp: the first texture handle / 3 (AUTHORED handles 3r..3r+2).
                let h = u32::from_le_bytes(rec[16 + j * 112..20 + j * 112].try_into()?);
                let f = |row: usize, c: usize| f32::from_le_bytes(rec[16 + j * 112 + (row - 10) * 16 + c..20 + j * 112 + (row - 10) * 16 + c].try_into().unwrap());
                let rows: Vec<[f32; 4]> = (10..17).map(|r| [f(r, 0), f(r, 4), f(r, 8), f(r, 12)]).collect();
                let ids: Vec<u32> = (0..4).map(|c| u32::from_le_bytes(rec[16 + j * 112 + c * 4..20 + j * 112 + c * 4].try_into().unwrap())).collect();
                let e = seen.entry(h / 3).or_insert_with(Vec::new);
                if e.is_empty() {
                    eprintln!("STAMPREC rank {} tile [{x}, {z}] row10 ids {ids:?} rows11..16 {:?}", h / 3, &rows[1..]);
                }
                e.push([x, z]);
            }
        }
        eprintln!("z {z:3}: {row}   (x {wx}..{})", wx + 17);
    }
    for (r, tiles) in &seen {
        let st = &set.stamps[*r as usize];
        eprintln!("rank {r}: entity {} mask {} layers {:?} biome {} tiles {} first {:?}", st.entity, st.mask, st.layers, st.biome, tiles.len(), tiles[0]);
    }
    Ok(())
}

/// Where does the stamp visit order change a tile record? Stages a grid of windows with the default
/// order (reverse), then pins forward and stages them again; prints every tile whose 240-byte stamp record differs.
/// Those tiles are where a game capture can test the order (`D2R_CONTENTION_WINDOWS=x0,x1,z0,z1`, tile units,
/// window stride 16).
#[test]
#[ignore]
fn viewer_stamp_order_contention() -> Result<(), Box<dyn std::error::Error>> {
    d2r_assets::gamefiles::require();
    let w: Vec<i64> = std::env::var("D2R_CONTENTION_WINDOWS").unwrap_or_else(|_| "0,128,0,96".into()).split(',').map(|v| v.trim().parse().unwrap()).collect();
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(3101), 0, &[1, 2], &opts)?;
    let keys: Vec<(i64, i64)> = (w[0]..=w[1]).step_by(16).flat_map(|x| (w[2]..=w[3]).step_by(16).map(move |z| (x, z))).collect();
    let run = || -> Result<Vec<Option<Vec<u8>>>, Box<dyn std::error::Error>> {
        let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
        let e = WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default());
        let mut out = Vec::new();
        for &(x, z) in &keys {
            match e.stage(d2r_map::generation::stream_source::WindowKey { x: x as _, z: z as _ }) {
                Ok(s) => out.push(s.map(|s| s.stamp_block.to_vec())),
                Err(err) => {
                    eprintln!("window {x},{z}: skipped ({err:?})");
                    out.push(None);
                }
            }
        }
        Ok(out)
    };
    assert!(d2r_map::generation::stamp_order::reverse(), "run without D2R_STAMP_ORDER");
    let rev = run()?;
    d2r_map::generation::stamp_order::pin_forward();
    let fwd = run()?;
    let mut tiles = std::collections::BTreeSet::new();
    for (i, &(x, z)) in keys.iter().enumerate() {
        let (Some(a), Some(b)) = (&rev[i], &fwd[i]) else { continue };
        let n = a.len() / 240;
        let side = (n as f64).sqrt() as i64;
        let mut changed = 0;
        for k in 0..n {
            if a[k * 240..(k + 1) * 240] != b[k * 240..(k + 1) * 240] {
                changed += 1;
                tiles.insert((x + k as i64 % side, z + k as i64 / side));
            }
        }
        eprintln!("window {x},{z}: tiles {n} changed {changed}");
    }
    for (x, z) in &tiles {
        eprintln!("CONTENTION tile {x},{z} world {},{}", x * 10 + 5, z * 10 + 5);
    }
    eprintln!("CONTENTION total {}", tiles.len());
    Ok(())
}

/// The viewer engine's floor records (CB7 row 1 input) over a tile rectangle
/// (`D2R_FLOORGRID=x0,x1,z0,z1`, plan tiles, default the camp centre 62..74 x 20..32), switch at its default.
#[test]
#[ignore]
fn viewer_floor_grid() -> Result<(), Box<dyn std::error::Error>> {
    d2r_assets::gamefiles::require();
    let w: Vec<i64> = std::env::var("D2R_FLOORGRID").unwrap_or_else(|_| "62,74,20,32".into()).split(',').map(|v| v.trim().parse().unwrap()).collect();
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let j = g.joined_plan(UserSeed::CommandLine(3101), 0, &[1, 2], &opts)?;
    let e = WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default());
    let p = e.piece(0).map_err(|e| format!("{e:?}"))?;
    for z in w[2]..=w[3] {
        for x in w[0]..=w[1] {
            eprintln!("FLOOR [{x}, {z}] {:?}", p.floors.get(&[x as _, z as _]));
        }
    }
    Ok(())
}
