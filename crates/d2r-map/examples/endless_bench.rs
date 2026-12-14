//! 928 endless generator throughput benchmark (CPU; no GPU needed).
//!
//! Flies the producer through the corridor in traversal order (column by column
//! along +x, the 4 rows z = 0, 16, 32, 48 of each column) with N worker threads, each
//! running `WindowEngine::produce` + `GeneratedWorld::add_window` (the viewer's
//! producer callback and admission), keeping the newest `--catalogue` windows
//! admitted. Reports windows/s, the implied flight speed (corridor of 4 rows, 160 HD
//! per window column: 1 window/s = 40 HD/s), per-stage means and process memory.
//!
//! Terrain compute:
//! * `ring-files`: the retained original outputs (region-5 packets only; any other
//!   window fails) - byte-real windows;
//! * `stub` (default): region-5 packets get their retained outputs; every other packet
//!   gets a fresh copy of the outputs of window 224-16 (into a `buffers::take_arc` buffer, as the GPU readback). TIMING ONLY: those windows'
//!   bytes are not results and are never compared (the GPU stage is measured in the
//!   viewer receipts).
//!
//! cargo run --profile iter -p d2r-map --example endless_bench -- \
//!   [--start-x TILES] [--columns N] [--workers N] [--catalogue N] [--compute stub|ring-files] [--out report.json]
use d2r_map::generation::stream_source::{GeneratedWorld, WindowKey};
use d2r_map::generation::window_packets::{RingOutputs, retained_ring_dir};
use d2r_map::generation::window_producer::{
    EngineConfig, RetainedRingFiles, ProducerError, ProducerInputs, TerrainCompute, WindowEngine, WindowOutcome,
};
use d2r_map::generation::world::WorldConfig;
use serde_json::json;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[repr(C)]
#[derive(Default)]
struct Pmc {
    cb: u32,
    page_faults: u32,
    peak_ws: usize,
    ws: usize,
    qpp: usize,
    qp: usize,
    qnpp: usize,
    qnp: usize,
    pagefile: usize,
    peak_pagefile: usize,
}
#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> isize;
    fn K32GetProcessMemoryInfo(p: isize, c: *mut Pmc, cb: u32) -> i32;
}
/// (working set, peak working set, commit, peak commit) bytes.
fn memory() -> [usize; 4] {
    #[cfg(windows)]
    {
        let mut c = Pmc { cb: std::mem::size_of::<Pmc>() as u32, ..Default::default() };
        // SAFETY: documented Win32 call writing into a correctly sized struct.
        unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
        [c.ws, c.peak_ws, c.pagefile, c.peak_pagefile]
    }
    #[cfg(not(windows))]
    [0; 4]
}
fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}
fn gib(b: usize) -> f64 {
    b as f64 / (1u64 << 30) as f64
}

/// Retained outputs for region-5 packets; otherwise (stub) a fresh copy of 224-16's.
struct Bench {
    real: RetainedRingFiles,
    stub: Option<[Arc<[u8]>; 4]>,
    stubbed: AtomicUsize,
}
impl TerrainCompute for Bench {
    fn compute(&self, packet: &[u8]) -> d2r_map::generation::window_producer::Result<RingOutputs> {
        match (self.real.compute(packet), &self.stub) {
            (Err(ProducerError::Unresolved(_)), Some(s)) => {
                self.stubbed.fetch_add(1, Ordering::Relaxed);
                // Models the GPU readback into a pooled output buffer (terrain_cache_compute).
                let c = |b: &Arc<[u8]>| {
                    let mut a = d2r_map::generation::buffers::take_arc(b.len());
                    Arc::get_mut(&mut a).expect("pooled output is unique").copy_from_slice(b);
                    a
                };
                RingOutputs::new(c(&s[0]), c(&s[1]), c(&s[2]), c(&s[3])).map_err(|e| ProducerError::Failed(e.to_string()))
            }
            (r, _) => r,
        }
    }
    fn label(&self) -> String {
        "endless bench (region-5 retained outputs; stub copies of 224-16 elsewhere, TIMING ONLY)".into()
    }
}

const STAGES: [&str; 12] = ["hood", "floors", "stamps", "packet", "serialize", "compute", "bank", "foliage", "grass", "label", "total", "add"];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (mut start_x, mut columns, mut workers, mut catalogue, mut stub, mut out) = (192i64, 8i64, 4usize, 8usize, true, None);
    while let Some(a) = args.next() {
        let mut v = || args.next().ok_or(format!("{a}: value required"));
        match a.as_str() {
            "--start-x" => start_x = v()?.parse()?,
            "--columns" => columns = v()?.parse()?,
            "--workers" => workers = v()?.parse()?,
            "--catalogue" => catalogue = v()?.parse()?,
            "--compute" => stub = v()? == "stub",
            "--out" => out = Some(PathBuf::from(v()?)),
            _ => return Err(format!("unknown argument {a}").into()),
        }
    }
    let root = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    let t = Instant::now();
    let read = |k: &str| -> Result<Arc<[u8]>, Box<dyn std::error::Error>> { Ok(std::fs::read(retained_ring_dir(&root, [224, 16]).join(k))?.into()) };
    let compute = Arc::new(Bench {
        real: RetainedRingFiles::region5(&root)?,
        stub: if stub { Some([read("u4.d12")?, read("u5.d12")?, read("u6.d12")?, read("u7.d12")?]) } else { None },
        stubbed: AtomicUsize::new(0),
    });
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), compute.clone())?;
    let engine = Arc::new(WindowEngine::new(inputs, EngineConfig { max_pieces: 8, max_neighbourhoods: 3 }));
    let world = GeneratedWorld::with_pin_budget(&json!({"test":"endless bench"}), 8 << 30)?;
    let load_ms = ms(t.elapsed());
    let commit_inputs = memory()[2];
    let keys: VecDeque<WindowKey> =
        (0..columns).flat_map(|c| [0, 16, 32, 48].map(|z| WindowKey::new(start_x + 16 * c, z))).collect::<Result<_, _>>()?;
    let n = keys.len();
    println!("928BENCH inputs {load_ms:.0} ms; {n} windows ({columns} columns from x {start_x}); workers {workers}; catalogue {catalogue}; compute {}", if stub { "stub" } else { "ring-files" });
    let queue = Mutex::new(keys);
    let admitted: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
    let samples: Mutex<Vec<(String, [f64; 12])>> = Mutex::new(vec![]);
    let failures: Mutex<Vec<String>> = Mutex::new(vec![]);
    let done = AtomicBool::new(false);
    let peak = Mutex::new([0usize; 4]);
    let run = Instant::now();
    std::thread::scope(|s| {
        s.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                let m = memory();
                let mut p = peak.lock().unwrap();
                for i in 0..4 {
                    p[i] = p[i].max(m[i]);
                }
                drop(p);
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let jobs: Vec<_> = (0..workers)
            .map(|_| {
                s.spawn(|| loop {
                    let Some(key) = queue.lock().unwrap().pop_front() else { return };
                    match engine.produce(key) {
                        Ok(WindowOutcome::Ready(w)) => {
                            let tm = w.timing.clone();
                            let t = Instant::now();
                            let r = world.add_window(w.window);
                            let add = ms(t.elapsed());
                            if let Err(e) = r {
                                failures.lock().unwrap().push(format!("{key}: add_window {e}"));
                                continue;
                            }
                            let st = [ms(tm.neighbourhood), ms(tm.floors), ms(tm.stamps), ms(tm.packet), ms(tm.serialize), ms(tm.compute),
                                ms(tm.bank), ms(tm.foliage), ms(tm.grass), ms(tm.label), ms(tm.total), add];
                            println!("928BENCH {key}: {}", STAGES.iter().zip(st).map(|(n, v)| format!("{n} {v:.0}")).collect::<Vec<_>>().join(" "));
                            samples.lock().unwrap().push((key.to_string(), st));
                            let old = {
                                let mut a = admitted.lock().unwrap();
                                a.push_back(key.to_string());
                                if a.len() > catalogue { a.pop_front() } else { None }
                            };
                            if let Some(o) = old {
                                let _ = world.remove_window(&o);
                            }
                        }
                        Ok(_) => failures.lock().unwrap().push(format!("{key}: not ready")),
                        Err(e) => failures.lock().unwrap().push(format!("{key}: {e}")),
                    }
                })
            })
            .collect();
        for j in jobs {
            let _ = j.join();
        }
        done.store(true, Ordering::Relaxed);
    });
    let wall = run.elapsed().as_secs_f64();
    let (pieces, hoods, _, _) = engine.residency();
    let mut piece_ms = vec![];
    for i in pieces {
        if let Ok(p) = engine.piece(i) {
            // Legacy JSON size (the former in-memory form, for comparison) and the bytes the typed piece owns.
            let abytes = p.record.assembly.as_ref().map_or(0, |a| serde_json::to_vec(&a.to_json()).map_or(0, |v| v.len()));
            let owned = p.record.assembly.as_ref().map_or(0, |a| a.owned_bytes());
            piece_ms.push(json!({"piece":i,"layoutMs":ms(p.record.layout_time),"assemblyMs":ms(p.record.assembly_time),"floorsMs":ms(p.floors_time),
                "assemblyJsonMiB":abytes as f64 / 1048576.0,"assemblyOwnedMiB":owned as f64 / 1048576.0,
                "placements":p.record.assembly.as_ref().map_or(0, |a| a.placements.len()),"entities":p.record.assembly.as_ref().map_or(0, |a| a.entities.len()),"layoutJsonMiB":serde_json::to_vec(&p.record.layout).map_or(0, |v| v.len()) as f64 / 1048576.0,
                "floorTiles":p.floors.len()}));
        }
    }
    for c in hoods {
        if let Ok(h) = engine.neighbourhood(c) {
            piece_ms.push(json!({"hood":c,"buildMs":ms(h.build_time),"placements":h.scene.as_ref().map_or(0, |s| s.placements()),"stamps":h.stamps.stamps.len()}));
        }
    }
    println!("928BENCH PIECES {}", json!(piece_ms));
    let expansion_bytes = engine.expansion_bytes();
    let samples = samples.into_inner().unwrap();
    let failures = failures.into_inner().unwrap();
    let k = samples.len().max(1) as f64;
    let mean: serde_json::Map<String, serde_json::Value> =
        STAGES.iter().enumerate().map(|(i, s)| (s.to_string(), json!((samples.iter().map(|x| x.1[i]).sum::<f64>() / k * 10.).round() / 10.))).collect();
    let wps = samples.len() as f64 / wall;
    let p = *peak.lock().unwrap();
    // Host memory after the run: inputs + engine caches + content of the admitted windows + idle pools.
    let (content_bytes, content_entries) = world.content().stats().unwrap_or((0, 0));
    let held = world.len();
    let arc_idle = d2r_map::generation::buffers::idle_bytes();
    let commit_end = memory()[2];
    let mem = json!({"commitAfterInputsGiB":gib(commit_inputs),"commitEndGiB":gib(commit_end),"catalogued":held,
        "contentGiB":gib(content_bytes as usize),"contentEntries":content_entries,"contentGiBPerWindow":gib(content_bytes as usize) / held.max(1) as f64,
        "idlePoolGiB":gib(arc_idle as usize),"expansionCacheGiB":gib(expansion_bytes),
        "engineCachesGiB":(gib(commit_end) - gib(commit_inputs) - gib(content_bytes as usize)).max(0.0),
        "inFlightPeakGiBPerWorker":(gib(p[3]) - gib(commit_end)).max(0.0) / workers as f64});
    println!("928BENCH MEMORY {mem}");
    let summary = json!({"windows":n,"ready":samples.len(),"failures":failures,"stubbedCompute":compute.stubbed.load(Ordering::Relaxed),
        "workers":workers,"catalogue":catalogue,"inputsMs":load_ms,"wallS":wall,"windowsPerSecond":wps,"impliedFlightHdPerS":wps * 40.0,
        "meanMs":mean,"memory":mem,"peakWorkingSetGiB":gib(p[1]),"peakCommitGiB":gib(p[3]),"sampledMaxCommitGiB":gib(p[2])});
    println!("928BENCH SUMMARY {summary}");
    // Engine caches measured by release: drop the catalogued windows, then the engine.
    drop(world);
    let commit_no_world = memory()[2];
    drop(engine);
    let commit_no_engine = memory()[2];
    println!("928BENCH RELEASE {}", json!({"commitWithoutWindowsGiB":gib(commit_no_world),"commitWithoutEngineGiB":gib(commit_no_engine),
        "engineReleasedGiB":gib(commit_no_world) - gib(commit_no_engine)}));
    if let Some(o) = out {
        std::fs::write(o, serde_json::to_vec_pretty(&json!({"summary":summary,"windows":samples}))?)?;
    }
    Ok(())
}
