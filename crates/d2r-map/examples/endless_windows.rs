//! 908 end-to-end window production along +x (CPU throughput report).
//!
//! Seed -> pieces -> floors -> stamps -> BMTC1101 compute input -> terrain compute ->
//! window data -> `GeneratedWindow`. The terrain compute is `RetainedRingFiles`
//! (retained original outputs, region-5 packets only); for every other window the
//! GPU stage is SKIPPED and reported as UNRESOLVED with the CPU stage timings, and
//! the window data stage does not run (it needs the compute outputs).
//!
//! cargo run --profile iter -p d2r-map --example endless_windows -- \
//!   [--start-x TILES] [--z TILES] [--count N] [--workers N] [--budget-gb G] [--out report.json]
use d2r_map::generation::stream_source::WindowKey;
use d2r_map::generation::window_producer::{
    EngineConfig, RetainedRingFiles, ProducerConfig, ProducerInputs, WindowEngine, WindowProducer, WindowState,
};
use d2r_map::generation::world::WorldConfig;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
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
fn memory() -> (usize, usize) {
    #[cfg(windows)]
    {
        let mut c = Pmc { cb: std::mem::size_of::<Pmc>() as u32, ..Default::default() };
        // SAFETY: documented Win32 call writing into a correctly sized struct.
        unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
        (c.ws, c.peak_ws)
    }
    #[cfg(not(windows))]
    (0, 0)
}
fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}
fn gb(b: u64) -> f64 {
    b as f64 / (1u64 << 30) as f64
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (mut start_x, mut z, mut count, mut workers, mut budget_gb, mut out) = (224i64, 16i64, 8usize, 2usize, 3.0f64, None);
    while let Some(a) = args.next() {
        let mut v = || args.next().ok_or(format!("{a}: value required"));
        match a.as_str() {
            "--start-x" => start_x = v()?.parse()?,
            "--z" => z = v()?.parse()?,
            "--count" => count = v()?.parse()?,
            "--workers" => workers = v()?.parse()?,
            "--budget-gb" => budget_gb = v()?.parse()?,
            "--out" => out = Some(PathBuf::from(v()?)),
            _ => return Err(format!("unknown argument {a}").into()),
        }
    }
    let root = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    let started = Instant::now();
    let compute = Arc::new(RetainedRingFiles::region5(&root)?);
    let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), compute)?;
    let engine = Arc::new(WindowEngine::new(inputs, EngineConfig::default()));
    let load_ms = ms(started.elapsed());
    println!("908WIN inputs {load_ms:.0} ms; windows {count} from {start_x}-{z} along +x; workers {workers}; budget {budget_gb} GB");
    let producer = WindowProducer::start(
        engine.clone(),
        ProducerConfig { workers, window_budget_bytes: (budget_gb * (1u64 << 30) as f64) as u64 },
    );
    let keys: Vec<WindowKey> = (0..count as i64).map(|i| WindowKey::new(start_x + 16 * i, z)).collect::<Result<_, _>>()?;
    let mut rows = Vec::new();
    let mut peak_ws = 0usize;
    let (mut ready, mut skipped, mut cpu_ms_total) = (0, 0, 0.0);
    let run = Instant::now();
    for (i, key) in keys.iter().enumerate() {
        // Sliding demand: the current window plus lookahead per worker (traversal order).
        producer.demand(keys[i..(i + workers + 1).min(keys.len())].to_vec());
        let t = Instant::now();
        let state = producer.wait(*key, Duration::from_secs(1800));
        let waited = ms(t.elapsed());
        let (ws, _) = memory();
        peak_ws = peak_ws.max(ws);
        let row = match state {
            WindowState::Ready(w) => {
                ready += 1;
                let tm = &w.timing;
                let cpu = ms(tm.total) - ms(tm.compute);
                cpu_ms_total += cpu;
                println!(
                    "908WIN {key}: READY piece {} roles {:.2} GB packet {:.0} MB; ms hood {:.0} floors {:.1} stamps {:.1} packet {:.0} serialize {:.0} compute(retained files) {:.0} bank {:.0} foliage {:.0} grass {:.0} label {:.0} total {:.0}; waited {waited:.0}; ws {:.2} GB",
                    w.piece, gb(w.bytes()), w.packet_bytes as f64 / 1e6, ms(tm.neighbourhood), ms(tm.floors), ms(tm.stamps), ms(tm.packet),
                    ms(tm.serialize), ms(tm.compute), ms(tm.bank), ms(tm.foliage), ms(tm.grass), ms(tm.label), ms(tm.total), gb(ws as u64)
                );
                let r = json!({"window":key.to_string(),"outcome":"ready","piece":w.piece,"bytes":w.bytes(),"packetBytes":w.packet_bytes,
                    "packetSHA256":w.packet_sha256,"ms":{"neighbourhood":ms(tm.neighbourhood),"floors":ms(tm.floors),"stamps":ms(tm.stamps),
                    "packet":ms(tm.packet),"serialize":ms(tm.serialize),"compute":ms(tm.compute),"bank":ms(tm.bank),"foliage":ms(tm.foliage),
                    "grass":ms(tm.grass),"label":ms(tm.label),"total":ms(tm.total),"cpu":cpu},"waitedMs":waited,"wsBytes":ws});
                producer.release(*key);
                r
            }
            WindowState::ComputeUnavailable(c) => {
                skipped += 1;
                let tm = &c.timing;
                let cpu = ms(tm.total) - ms(tm.compute);
                cpu_ms_total += cpu;
                println!(
                    "908WIN {key}: GPU STAGE SKIPPED (UNRESOLVED terrain compute; window data not produced) piece {} packet {:.0} MB {}..; CPU ms hood {:.0} floors {:.1} stamps {:.1} packet {:.0} serialize {:.0} = {cpu:.0}; scene {}; waited {waited:.0}; ws {:.2} GB",
                    c.piece, c.packet_bytes as f64 / 1e6, &c.packet_sha256[..16], ms(tm.neighbourhood), ms(tm.floors), ms(tm.stamps),
                    ms(tm.packet), ms(tm.serialize), c.scene_error.as_deref().unwrap_or("ok"), gb(ws as u64)
                );
                json!({"window":key.to_string(),"outcome":"gpu-stage-skipped-unresolved","reason":c.reason,"sceneError":c.scene_error,
                    "piece":c.piece,"packetBytes":c.packet_bytes,"packetSHA256":c.packet_sha256,
                    "ms":{"neighbourhood":ms(tm.neighbourhood),"floors":ms(tm.floors),"stamps":ms(tm.stamps),"packet":ms(tm.packet),
                    "serialize":ms(tm.serialize),"cpu":cpu},"waitedMs":waited,"wsBytes":ws})
            }
            WindowState::Outside => json!({"window":key.to_string(),"outcome":"outside"}),
            WindowState::Failed(e) => {
                println!("908WIN {key}: FAILED {e}");
                json!({"window":key.to_string(),"outcome":"failed","error":e})
            }
            WindowState::Pending => json!({"window":key.to_string(),"outcome":"timeout"}),
        };
        rows.push(row);
    }
    let wall = run.elapsed();
    let stats = producer.stats();
    let (pieces, hoods, pe, he) = engine.residency();
    drop(producer);
    let (_, peak) = memory();
    let summary = json!({
        "windows": count, "ready": ready, "gpuStageSkipped": skipped, "inputsMs": load_ms, "wallMs": ms(wall),
        "windowsPerSecond": count as f64 / wall.as_secs_f64(), "hdPerSecond": (count as f64 * 160.0) / wall.as_secs_f64(),
        "cpuMsPerWindowMean": cpu_ms_total / (ready + skipped).max(1) as f64,
        "producerPeakResidentBytes": stats.peak_resident_bytes, "evicted": stats.evicted,
        "residentPieces": pieces, "residentNeighbourhoods": hoods, "pieceEvictions": pe, "neighbourhoodEvictions": he,
        "workingSetMaxSampledBytes": peak_ws, "workingSetPeakBytes": peak,
    });
    println!("908WIN SUMMARY {summary}");
    if let Some(p) = out {
        std::fs::write(p, serde_json::to_vec_pretty(&json!({"summary":summary,"windows":rows}))?)?;
    }
    Ok(())
}
