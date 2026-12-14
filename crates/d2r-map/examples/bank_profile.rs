//! bank_template: window production profile on the viewer's plan path (CPU; no GPU needed).
//!
//! Builds the producer the way `map-viewer --seed N --level L` does (seed plan, GameFiles
//! when `D2R_GAME_FILES` is set), then produces the stamped plan windows nearest the play start
//! one after another (or with `--workers N`), each followed by `GeneratedWorld::add_window` like
//! the viewer callback. Prints per-window stage times and the SHA-256 of every produced byte
//! stream; `--out FILE` writes them as JSON for a before/after byte-equality check.
//!
//! Terrain compute: retained region-5 outputs where they exist, else a copy of window 224-16's
//! outputs (TIMING ONLY for the ring bytes, as endless_bench; the GPU stage is measured in
//! the viewer). Both runs of a comparison use the same stub, so their bytes are comparable.
//!
//! cargo run --profile iter -p d2r-map --example bank_profile -- \
//!   [--seed 3101] [--level 2] [--windows 6] [--workers 1] [--unique-ring] [--keep N] [--release] [--out report.json]
//! `--release`: windows beyond `--keep N` have their payloads released (`release_payloads`, rows
//! stay catalogued) instead of being removed; afterwards every released window is produced
//! again and re-admitted (`add_window` accepts only the identical row), its streams compared.
use d2r_map::generation::stream_source::{GeneratedWorld, WindowKey};
use d2r_map::generation::window_packets::{RingOutputs, retained_ring_dir};
use d2r_map::generation::window_producer::{
    EngineConfig, RetainedRingFiles, PieceProvider, ProducerError, ProducerInputs, TerrainCompute, WindowEngine, WindowOutcome,
};
use d2r_map::generation::world::WorldConfig;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Stub {
    real: RetainedRingFiles,
    stub: [Arc<[u8]>; 4],
    /// `--unique-ring`: stamp the packet's SHA into the stub outputs so every window carries
    /// new ring textures like the real compute (the viewer's add_window admits them per window).
    unique: bool,
}
impl TerrainCompute for Stub {
    fn compute(&self, packet: &[u8]) -> d2r_map::generation::window_producer::Result<RingOutputs> {
        match self.real.compute(packet) {
            Err(ProducerError::Unresolved(_)) => {
                let tag: [u8; 32] = Sha256::digest(packet).into();
                let c = |b: &Arc<[u8]>| {
                    let mut a = d2r_map::generation::buffers::take_arc(b.len());
                    let m = Arc::get_mut(&mut a).expect("pooled output is unique");
                    m.copy_from_slice(b);
                    if self.unique {
                        m[16..48].copy_from_slice(&tag);
                    }
                    a
                };
                RingOutputs::new(c(&self.stub[0]), c(&self.stub[1]), c(&self.stub[2]), c(&self.stub[3])).map_err(|e| ProducerError::Failed(e.to_string()))
            }
            r => r,
        }
    }
    fn label(&self) -> String {
        "bank profile (region-5 retained outputs; copies of 224-16 elsewhere, TIMING ONLY)".into()
    }
}

/// Peak and current commit (PROCESS_MEMORY_COUNTERS PeakPagefileUsage / PagefileUsage), bytes.
#[cfg(windows)]
fn commit() -> (u64, u64) {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        page_faults: u32,
        peak_ws: usize,
        ws: usize,
        peak_paged_pool: usize,
        paged_pool: usize,
        peak_nonpaged_pool: usize,
        nonpaged_pool: usize,
        pagefile: usize,
        peak_pagefile: usize,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, cb: u32) -> i32;
    }
    let mut c = Counters { cb: std::mem::size_of::<Counters>() as u32, ..Default::default() };
    // SAFETY: documented Win32 call with a correctly sized PROCESS_MEMORY_COUNTERS.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    (c.peak_pagefile as u64, c.pagefile as u64)
}
#[cfg(not(windows))]
fn commit() -> (u64, u64) {
    (0, 0)
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}
fn sha(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
fn sha_hex(digest: [u8; 32]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    let (mut seed, mut level, mut windows, mut workers, mut out, mut unique, mut keep) = (3101u32, "2".to_string(), 6usize, 1usize, None, false, usize::MAX);
    let mut release = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut v = || args.next().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--seed" => seed = v()?.parse()?,
            "--level" => level = v()?,
            "--windows" => windows = v()?.parse()?,
            "--workers" => workers = v()?.parse()?,
            "--out" => out = Some(PathBuf::from(v()?)),
            "--unique-ring" => unique = true,
            "--keep" => keep = v()?.parse()?,
            "--release" => release = true,
            x => return Err(format!("unknown argument {x}").into()),
        }
    }
    let gf = d2r_assets::gamefiles::init_from_env()?;
    println!("1133PROF GameFiles {}", gf.is_some());
    let t = Instant::now();
    let dir = retained_ring_dir(&root, [224, 16]);
    let read = |n: &str| -> Result<Arc<[u8]>, std::io::Error> { Ok(std::fs::read(dir.join(n))?.into()) };
    let compute = Arc::new(Stub { real: RetainedRingFiles::region5(&root)?, stub: [read("u4.d12")?, read("u5.d12")?, read("u6.d12")?, read("u7.d12")?], unique });
    let mut inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), compute)?;
    let inputs_ms = ms(t.elapsed());
    let t = Instant::now();
    use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator, level_ref};
    let id = level_ref(&level).ok_or("unknown level")?;
    let mut g = SeedGenerator::open(&root)?;
    let opts = PlanOptions { variation: d2r_map::generation::window_producer::variation_factory(inputs.source.clone()) };
    let p = g.act1_level_plan(d2r_map::generation::seed_pairing::UserSeed::CommandLine(seed), 0, id, &opts)?;
    inputs = inputs.with_plan(p.plan)?;
    let PieceProvider::Plan(pp) = &inputs.pieces else { return Err("no plan".into()) };
    let tiles = pp.tiles;
    d2r_map::generation::world::set_plan_tiles(tiles)?;
    let plan_ms = ms(t.elapsed());
    let engine = Arc::new(WindowEngine::new(inputs, EngineConfig { max_pieces: 8, max_neighbourhoods: 3 }));

    // Stamped windows nearest the plan centre (the viewer's play start for one level).
    let t = Instant::now();
    let (piece, hood) = (engine.piece(0)?, engine.neighbourhood(0)?);
    let mut keys = vec![];
    for z in (0..tiles[1]).step_by(16) {
        for x in (0..tiles[0]).step_by(16) {
            let block = hood.stamps.window_records_biomes([x, z], &piece.biomes);
            if !d2r_map::generation::stamps::used_ranks(&block).is_empty() {
                keys.push(WindowKey::new(x, z)?);
            }
        }
    }
    let near = [tiles[0] as f32 * 5., tiles[1] as f32 * 5.];
    let d = |k: &WindowKey| ((k.x as f32 + 8.) * 10. - near[0]).powi(2) + ((k.z as f32 + 8.) * 10. - near[1]).powi(2);
    keys.sort_by(|a, b| d(a).total_cmp(&d(b)));
    keys.truncate(windows);
    println!("1133PROF inputs {inputs_ms:.0} ms, plan {plan_ms:.0} ms, piece+hood {:.0} ms; plan tiles {tiles:?}; windows {}", ms(t.elapsed()),
        keys.iter().map(|k| k.to_string()).collect::<Vec<_>>().join(" "));

    let world = GeneratedWorld::with_pin_budget(&json!({"test":"bank profile"}), 16 << 30)?;
    let queue = Mutex::new(std::collections::VecDeque::from(keys));
    // `--keep N`: retire the oldest catalogued windows beyond N (the viewer's catalogue cap).
    let held = Mutex::new(std::collections::VecDeque::new());
    let rows = Mutex::new(vec![]);
    let run = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| loop {
                let Some(key) = queue.lock().unwrap().pop_front() else { return };
                let t0 = Instant::now();
                let r = engine.produce(key);
                let produce = ms(t0.elapsed());
                let w = match r {
                    Ok(WindowOutcome::Ready(w)) => w,
                    Ok(_) => {
                        println!("1133PROF {key}: not ready");
                        continue;
                    }
                    Err(e) => {
                        println!("1133PROF {key}: error {e}");
                        continue;
                    }
                };
                let tm = w.timing.clone();
                let g = &w.window;
                let ts = Instant::now();
                let _ = sha(&g.bank);
                let sha_bank = ms(ts.elapsed());
                let hashes = json!({"bank": sha(&g.bank), "foliage": sha(&g.foliage), "grassRuntime": sha_hex(g.grass_runtime.sha256()),
                    "grassInput": sha(&g.grass_input), "sourceWind": sha(&g.source_wind), "provenance": sha(g.provenance.to_string().as_bytes()),
                    "bankBytes": g.bank.len(), "foliageBytes": g.foliage.len(), "grassRuntimeBytes": g.grass_runtime.len(), "grassInputBytes": g.grass_input.len(), "sourceWindBytes": g.source_wind.len()});
                let t = Instant::now();
                let added = world.add_window(w.window);
                let add = ms(t.elapsed());
                let mut sizes = json!(null);
                if let Ok((_, row)) = &added {
                    let mut v = vec![];
                    for i in row["inputs"].as_array().into_iter().flatten().filter(|i| i["encoding"] == "texture-reference-v1") {
                        let sha: Vec<u8> = (0..32).map(|k| u8::from_str_radix(&i["reference"]["sha256"].as_str().unwrap()[2 * k..2 * k + 2], 16).unwrap()).collect();
                        let meta = world.content().get(&sha.try_into().unwrap()).ok().flatten().map(|s| serde_json::from_slice::<serde_json::Value>(s.bytes()).unwrap());
                        if let Some(m) = meta {
                            let assets: Vec<_> = m["assets"].as_object().unwrap().values().map(|a| json!([a["payloadSHA256"].as_str().unwrap()[..12], a["bytes"], a["shape"]["width"], a["shape"]["format"]])).collect();
                            v.push(json!({"role": i["role"], "thin": m["thin"]["bytes"], "assets": assets}));
                        }
                    }
                    sizes = json!(v);
                }
                let row_sha = added.as_ref().map(|(_, r)| sha(&serde_json::to_vec(r).unwrap())).unwrap_or_default();
                let st = json!({"hood": ms(tm.neighbourhood), "packet": ms(tm.packet), "serialize": ms(tm.serialize), "compute": ms(tm.compute),
                    "bank": ms(tm.bank), "foliage": ms(tm.foliage), "grass": ms(tm.grass), "label": ms(tm.label), "total": ms(tm.total), "produce": produce, "add": add,
                    "addOk": added.is_ok(), "shaBank": sha_bank,
                    "store": world.content().stats().map(|(b, n)| json!([b, n])).unwrap_or_default()});
                println!("1133PROF {key}: {st} {hashes}");
                rows.lock().unwrap().push(json!({"window": key.to_string(), "stages": st, "hashes": hashes, "row": row_sha, "sizes": sizes}));
                let mut h = held.lock().unwrap();
                h.push_back(key.to_string());
                if release {
                    let kept: Vec<String> = h.iter().rev().take(keep).cloned().collect();
                    let before = world.content().stats().map(|s| s.0).unwrap_or(0);
                    match world.release_payloads(&|k| kept.contains(&k.to_string())) {
                        Ok((n, b)) => println!("1133PROF release after {key}: {n} windows, {b} B (store {before} -> {} B)", world.content().stats().map(|s| s.0).unwrap_or(0)),
                        Err(e) => println!("1133PROF release FAILED: {e}"),
                    }
                } else {
                    while h.len() > keep {
                        let old = h.pop_front().unwrap();
                        let _ = world.remove_window(&old);
                    }
                }
            });
        }
    });
    let rows = rows.into_inner().unwrap();
    // `--release`: produce every released window again and re-admit it.
    let mut again = vec![];
    if release {
        let kept: Vec<String> = held.lock().unwrap().iter().rev().take(keep).cloned().collect();
        for r in &rows {
            let k = r["window"].as_str().unwrap().to_string();
            let released = world.is_released(&k).unwrap_or(false);
            if kept.contains(&k) || !released {
                println!("1133PROF again {k}: kept {} released {released}", kept.contains(&k));
                continue;
            }
            let store_before = world.content().stats().map(|s| s.0).unwrap_or(0);
            let t0 = Instant::now();
            let Ok(WindowOutcome::Ready(w)) = engine.produce(WindowKey::parse(&k)?) else {
                println!("1133PROF again {k}: produce failed");
                again.push(json!({"window": k, "produced": false}));
                continue;
            };
            let produce = ms(t0.elapsed());
            let g = &w.window;
            let hashes = json!({"bank": sha(&g.bank), "foliage": sha(&g.foliage), "grassRuntime": sha_hex(g.grass_runtime.sha256()),
                "grassInput": sha(&g.grass_input), "sourceWind": sha(&g.source_wind), "provenance": sha(g.provenance.to_string().as_bytes())});
            let same_streams = ["bank", "foliage", "grassRuntime", "grassInput", "sourceWind", "provenance"].iter().all(|f| hashes[f] == r["hashes"][f]);
            let t = Instant::now();
            let added = world.add_window(w.window);
            let add = ms(t.elapsed());
            let row_sha = added.as_ref().map(|(_, r)| sha(&serde_json::to_vec(r).unwrap())).unwrap_or_default();
            let sequence_kept = world.row(&k).ok().flatten().map(|(_, s)| s);
            let store_after = world.content().stats().map(|s| s.0).unwrap_or(0);
            let ok = same_streams && added.is_ok() && json!(row_sha) == r["row"] && !world.is_released(&k).unwrap_or(true);
            println!("1133PROF again {k}: streams identical {same_streams}, add {:?}, row identical {}, store {store_before} -> {store_after} B, produce {produce:.0} ms add {add:.0} ms => {}",
                added.as_ref().err().map(|e| e.to_string()), json!(row_sha) == r["row"], if ok { "IDENTICAL" } else { "DIFFER" });
            again.push(json!({"window": k, "produced": true, "streamsIdentical": same_streams, "addOk": added.is_ok(), "rowIdentical": json!(row_sha) == r["row"],
                "sequence": sequence_kept, "storeBefore": store_before, "storeAfter": store_after, "produce": produce, "add": add, "ok": ok}));
            // Release it again (the store keeps only the kept windows).
            let _ = world.release_payloads(&|k| kept.contains(&k.to_string()));
        }
        let n = again.iter().filter(|a| a["ok"] == true).count();
        println!("1133PROF again: {n}/{} released windows re-produced and re-admitted identical", again.len());
    }
    let (peak, now) = commit();
    println!("1133PROF {} windows in {:.0} ms with {workers} workers; commit peak {:.2} GiB, at end {:.2} GiB", rows.len(), ms(run.elapsed()), peak as f64 / (1u64 << 30) as f64, now as f64 / (1u64 << 30) as f64);
    if let Some(o) = out {
        std::fs::write(o, serde_json::to_vec_pretty(&json!({"seed": seed, "level": level, "workers": workers, "uniqueRing": unique, "keep": keep.min(1 << 20), "commitPeak": peak, "commitEnd": now, "wallMs": ms(run.elapsed()), "windows": rows, "again": again}))?)?;
    }
    Ok(())
}
