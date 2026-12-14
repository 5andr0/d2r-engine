//! The Rogue Encampment, the Blood Moor and the Cold Plains as
//! one walkable plan for a seed (`SeedGenerator::joined_plan(.., &[1, 2, 3], ..)`).
//!
//! The level positions are the act link builder's level rects (`act_create`, the game data's
//! level connections); `join_plans` only moves every level by its rect origin minus the
//! levels' common top-left corner. Nothing here places a level by hand.
//!
//! Per seed (3101, 12345, 1), CPU only:
//! - connection positions: each level's plan offset (pinned) and the shared border segments
//!   (camp-moor, moor-Cold Plains) of the rects;
//! - no overlap: the rects are disjoint and the joined plan validates;
//! - collision: the static walk gate of the joined plan (the window engine's `piece_gate`)
//!   has one main walkable component that holds the camp start, reaches every level and
//!   crosses each shared border through walkable subtile pairs.
//!
//! GameFiles test (fails without `D2R_GAME_FILES`).
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{JoinedLevel, PlanOptions, SeedGenerator};
use d2r_map::generation::window_producer::{EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine, variation_factory};
use d2r_map::generation::world::WorldConfig;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;

/// The two tests open the CASC storage; opened from two threads at once, the second
/// `CascOpenStorage` fails, so they run one after the other.
static STORAGE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}

/// Plan tile rect [x0, z0, x1, z1) of a level.
fn rect(l: &JoinedLevel) -> [i32; 4] {
    [l.offset_tiles[0], l.offset_tiles[1], l.offset_tiles[0] + l.size_tiles[0], l.offset_tiles[1] + l.size_tiles[1]]
}

/// Length in tiles of the edge two disjoint rects share (0 if they only touch at a corner or not at all).
fn shared_border(a: [i32; 4], b: [i32; 4]) -> i32 {
    let span = |lo0: i32, hi0: i32, lo1: i32, hi1: i32| (hi0.min(hi1) - lo0.max(lo1)).max(0);
    if a[2] == b[0] || b[2] == a[0] {
        span(a[1], a[3], b[1], b[3])
    } else if a[3] == b[1] || b[3] == a[1] {
        span(a[0], a[2], b[0], b[2])
    } else {
        0
    }
}

#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn camp_moor_cold_plains_joined_and_walkable() -> Result<(), Box<dyn std::error::Error>> {
    // The generated host artifact (offline from_window_sources scripts, wiki Technical/Endless map generator) is optional.
    let endless = root().join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain");
    assert!(endless.is_dir(), "missing private input: host artifact blood-moor-endless/pipeline17 missing ({})", endless.display());
    let _storage = STORAGE.lock().unwrap_or_else(|e| e.into_inner());
    d2r_assets::gamefiles::require();
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    // seed, plan offsets of camp / moor / Cold Plains (tiles), shared borders camp-moor and
    // moor-Cold Plains (tiles), walkable subtile pairs of the start component across them.
    for (seed, offsets, borders, crossing) in [
        (3101u32, [[120, 0], [80, 40], [0, 0]], [56, 40], [15, 28]),
        (12345, [[120, 96], [80, 40], [0, 0]], [56, 40], [22, 28]),
        (1, [[56, 128], [0, 80], [16, 0]], [40, 40], [21, 28]),
    ] {
        let j = g.joined_plan(UserSeed::CommandLine(seed), 0, &[1, 2, 3], &opts)?;
        let ids: Vec<i32> = j.levels.iter().map(|l| l.level).collect();
        assert_eq!(ids, [1, 2, 3]);
        let rects: Vec<[i32; 4]> = j.levels.iter().map(rect).collect();
        let got: Vec<[i32; 2]> = j.levels.iter().map(|l| l.offset_tiles).collect();
        // Offsets are the act rect origins minus the common corner (no hand placement).
        for l in &j.levels {
            assert_eq!(l.offset_tiles, [l.origin_tiles[0] - j.plan.origin_tiles[0], l.origin_tiles[1] - j.plan.origin_tiles[1]]);
        }
        let b = [shared_border(rects[0], rects[1]), shared_border(rects[1], rects[2])];
        eprintln!("seed {seed}: offsets {got:?} rects {rects:?} borders camp-moor {} moor-cold {}", b[0], b[1]);
        assert_eq!(got, offsets.to_vec(), "seed {seed}: level offsets");
        assert_eq!(b, borders, "seed {seed}: shared borders");
        assert!(b[0] > 0 && b[1] > 0, "seed {seed}: the levels must share borders, got {b:?}");
        for i in 0..3 {
            for k in i + 1..3 {
                let (p, q) = (rects[i], rects[k]);
                assert!(p[2] <= q[0] || q[2] <= p[0] || p[3] <= q[1] || q[3] <= p[1], "seed {seed}: levels {i} and {k} overlap");
            }
        }
        // The static walk gate of the joined plan.
        let start = j.level_start_hd(1).ok_or("no camp start")?;
        let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
        let engine = WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default());
        let gate = engine.piece_gate(0)?;
        let (w, h) = (gate.width as usize, gate.height as usize);
        let walk = |x: usize, z: usize| x < w && z < h && gate.known[z * w + x] != 0 && gate.flags[z * w + x] & 9 == 0;
        let s = [(start[0] / 2.0) as usize, (start[1] / 2.0) as usize];
        assert!(walk(s[0], s[1]), "seed {seed}: camp start subtile {s:?} not walkable");
        // The component of the camp start.
        let mut comp = vec![false; w * h];
        let mut q = VecDeque::from([s[1] * w + s[0]]);
        comp[s[1] * w + s[0]] = true;
        let mut n = 0usize;
        while let Some(c) = q.pop_front() {
            n += 1;
            let (cx, cz) = (c % w, c / w);
            for (nx, nz) in [(cx.wrapping_sub(1), cz), (cx + 1, cz), (cx, cz.wrapping_sub(1)), (cx, cz + 1)] {
                if nx < w && nz < h && !comp[nz * w + nx] && walk(nx, nz) {
                    comp[nz * w + nx] = true;
                    q.push_back(nz * w + nx);
                }
            }
        }
        let level_of = |x: usize, z: usize| rects.iter().position(|r| (r[0] * 5..r[2] * 5).contains(&(x as i32)) && (r[1] * 5..r[3] * 5).contains(&(z as i32)));
        let mut per_level = [0usize; 3];
        let mut crossings = [0usize; 2];
        for z in 0..h {
            for x in 0..w {
                if !comp[z * w + x] {
                    continue;
                }
                let Some(a) = level_of(x, z) else { continue };
                per_level[a] += 1;
                for (nx, nz) in [(x + 1, z), (x, z + 1)] {
                    if nx < w && nz < h && comp[nz * w + nx] {
                        match (a, level_of(nx, nz)) {
                            (0, Some(1)) | (1, Some(0)) => crossings[0] += 1,
                            (1, Some(2)) | (2, Some(1)) => crossings[1] += 1,
                            _ => {}
                        }
                    }
                }
            }
        }
        eprintln!("seed {seed}: start component {n} subtiles, per level {per_level:?}, border crossings camp-moor {} moor-cold {}", crossings[0], crossings[1]);
        assert!(per_level.iter().all(|&c| c > 10_000), "seed {seed}: the start component must reach every level: {per_level:?}");
        assert_eq!(crossings, crossing, "seed {seed}: walkable border crossings");
    }
    Ok(())
}

/// Level pairs the five-level test checks: camp-moor, moor-Cold Plains, Cold Plains-Stony Field,
/// Cold Plains-Burial Grounds (indices into the `[1, 2, 3, 4, 17]` level list).
const PAIRS5: [(usize, usize); 4] = [(0, 1), (1, 2), (2, 3), (2, 4)];

/// The Act I outdoor plan behind the closed exits (root task 1139, item 2; CPU only, no runtime
/// change): the camp, Blood Moor, Cold Plains, Stony Field and Burial Grounds at the act link
/// builder's rects. Per seed: plan offsets, shared borders of `PAIRS5`, disjoint rects, the camp
/// start component reaching all five levels, walkable subtile pairs across each pair's border,
/// and no walkable subtile of that component on the plan edge.
#[test]
#[ignore = "reads the generated region-5 pipeline17 terrain outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn act1_five_outdoor_levels_joined_and_walkable() -> Result<(), Box<dyn std::error::Error>> {
    // The generated host artifact (offline from_window_sources scripts, wiki Technical/Endless map generator) is optional.
    let endless = root().join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain");
    assert!(endless.is_dir(), "missing private input: host artifact blood-moor-endless/pipeline17 missing ({})", endless.display());
    let _storage = STORAGE.lock().unwrap_or_else(|e| e.into_inner());
    d2r_assets::gamefiles::require();
    let root = root();
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
    let levels = [1, 2, 3, 4, 17];
    let pins: [(u32, [[i32; 2]; 5], [i32; 4], [usize; 4]); 3] = PINS5;
    for (seed, offsets, borders, crossing) in pins {
        let j = g.joined_plan(UserSeed::CommandLine(seed), 0, &levels, &opts)?;
        assert_eq!(j.levels.iter().map(|l| l.level).collect::<Vec<_>>(), levels);
        let rects: Vec<[i32; 4]> = j.levels.iter().map(rect).collect();
        let got: Vec<[i32; 2]> = j.levels.iter().map(|l| l.offset_tiles).collect();
        for l in &j.levels {
            assert_eq!(l.offset_tiles, [l.origin_tiles[0] - j.plan.origin_tiles[0], l.origin_tiles[1] - j.plan.origin_tiles[1]]);
        }
        let b: Vec<i32> = PAIRS5.iter().map(|&(p, q)| shared_border(rects[p], rects[q])).collect();
        for i in 0..5 {
            for k in i + 1..5 {
                let (p, q) = (rects[i], rects[k]);
                assert!(p[2] <= q[0] || q[2] <= p[0] || p[3] <= q[1] || q[3] <= p[1], "seed {seed}: levels {i} and {k} overlap");
            }
        }
        let start = j.level_start_hd(1).ok_or("no camp start")?;
        let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), Arc::new(RetainedRingFiles::region5(&root)?))?;
        let engine = WindowEngine::new(inputs.with_plan(j.plan.clone())?, EngineConfig::default());
        let gate = engine.piece_gate(0)?;
        let (w, h) = (gate.width as usize, gate.height as usize);
        let walk = |x: usize, z: usize| x < w && z < h && gate.known[z * w + x] != 0 && gate.flags[z * w + x] & 9 == 0;
        let s = [(start[0] / 2.0) as usize, (start[1] / 2.0) as usize];
        assert!(walk(s[0], s[1]), "seed {seed}: camp start subtile {s:?} not walkable");
        let mut comp = vec![false; w * h];
        let mut q = VecDeque::from([s[1] * w + s[0]]);
        comp[s[1] * w + s[0]] = true;
        while let Some(c) = q.pop_front() {
            let (cx, cz) = (c % w, c / w);
            for (nx, nz) in [(cx.wrapping_sub(1), cz), (cx + 1, cz), (cx, cz.wrapping_sub(1)), (cx, cz + 1)] {
                if nx < w && nz < h && !comp[nz * w + nx] && walk(nx, nz) {
                    comp[nz * w + nx] = true;
                    q.push_back(nz * w + nx);
                }
            }
        }
        let level_of = |x: usize, z: usize| rects.iter().position(|r| (r[0] * 5..r[2] * 5).contains(&(x as i32)) && (r[1] * 5..r[3] * 5).contains(&(z as i32)));
        let mut per_level = [0usize; 5];
        let mut cross = [0usize; 4];
        let mut edge = 0usize;
        for z in 0..h {
            for x in 0..w {
                if !comp[z * w + x] {
                    continue;
                }
                edge += (x == 0 || z == 0 || x + 1 == w || z + 1 == h) as usize;
                let Some(a) = level_of(x, z) else { continue };
                per_level[a] += 1;
                for (nx, nz) in [(x + 1, z), (x, z + 1)] {
                    if nx < w && nz < h && comp[nz * w + nx] {
                        if let Some(c) = level_of(nx, nz) {
                            if let Some(k) = PAIRS5.iter().position(|&(p, q)| (p, q) == (a, c) || (q, p) == (a, c)) {
                                cross[k] += 1;
                            }
                        }
                    }
                }
            }
        }
        eprintln!("seed {seed}: offsets {got:?} borders {b:?} per level {per_level:?} crossings {cross:?} edge {edge}");
        assert_eq!(got, offsets.to_vec(), "seed {seed}: level offsets");
        assert_eq!(b, borders.to_vec(), "seed {seed}: shared borders");
        assert!(per_level.iter().all(|&c| c > 5_000), "seed {seed}: the start component must reach every level: {per_level:?}");
        assert_eq!(cross, crossing, "seed {seed}: walkable border crossings");
        assert_eq!(edge, 0, "seed {seed}: the start component touches the plan edge");
    }
    Ok(())
}

/// seed, plan offsets of levels 1, 2, 3, 4, 17 (tiles), shared borders and walkable subtile
/// pairs across them for `PAIRS5`.
const PINS5: [(u32, [[i32; 2]; 5], [i32; 4], [usize; 4]); 3] = [
    (3101, [[136, 80], [96, 120], [16, 80], [32, 0], [0, 160]], [56, 40, 64, 24], [15, 28, 28, 28]),
    (12345, [[136, 176], [96, 120], [16, 80], [32, 0], [0, 160]], [56, 40, 64, 24], [22, 28, 28, 28]),
    (1, [[120, 176], [64, 128], [80, 48], [0, 32], [136, 0]], [40, 40, 64, 24], [21, 28, 28, 28]),
];
