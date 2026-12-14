//! stream-row-limit 1210 (CPU, installed tables): demand row sizes per connected plan.
//!
//! For each plan (`levels@seed`, the `world connected geometry` plan and map seed of a client log) it produces
//! every window of the joined seed plan on the window producer's stream path (`produce_for_stream`, as the connected
//! client), admits it into a `GeneratedWorld` (`add_stream_window_arc`, as the client) and measures the row:
//! its serialized length (what `GeneratedDriver::publish_ranked` charged per row before 1210), the provenance share
//! and the bank/foliage draw counts. Per plan it prints the largest rows and the worst demand of 64 windows (the
//! client's `GENERATED_DEMAND`: the sum of the 64 largest rows, an upper bound of any one demand snapshot) against
//! the 16 MiB `total_row_bytes` of the client, before 1210 (full rows) and after (catalogued rows charged at
//! `demand_reference_bytes`). It then publishes that worst demand through a real `GeneratedDriver` with the
//! client's limits and reports the outcome and the driver's charged bytes.
//!
//! Terrain compute: a resident stub (ring headers only, COUNT ONLY). The bank and foliage draws, and so the
//! provenance, do not depend on the ring bytes.
//!
//! Usage: stream_rows [--threads 8] [--top 5] [--json out.json] PLAN...
//!        PLAN = 103+104+105+106@0x7039f25e (levels.txt ids or names joined by `+`, map seed decimal or 0x hex)
//! Env: D2R_WINDOW_FIXTURE_ROOT (default `.`), D2R_GAME_FILES.
use d2r_map::generation::seed_pairing::UserSeed;
use d2r_map::generation::seed_world::{PlanOptions, SeedGenerator, level_refs};
use d2r_map::generation::stream_source::{GeneratedDriver, GeneratedWorld, WindowKey, demand_reference_bytes};
use d2r_map::generation::window_packets::RingOutputs;
use d2r_map::generation::window_packets::packet::RING_MAGIC_RGBA8;
use d2r_map::generation::window_producer::{
    EngineConfig, MixedInput, ProducerError, ProducerInputs, TerrainCompute, WindowEngine, WindowOutcome, variation_factory,
};
use d2r_map::generation::world::WorldConfig;
use d2r_map::streaming::Priority;
use d2r_map::streaming_runtime::{Limits, RequestedWindow};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The connected client's generated-driver limits (d2r-render world_host/source.rs `finish_generated`).
const CLIENT_LIMITS: Limits = Limits { windows: 64, completed: 8, total_row_bytes: 16 * 1024 * 1024, source_fact_cache_bytes: 32 * 1024 * 1024 };

// GeneratedWorld hashes this descriptor as part of the window source identity.
fn world_descriptor(spec: &str) -> Value {
    json!({"stream_rows": spec})
}

#[test]
fn stream_row_descriptor_keeps_source_identity() {
    assert_eq!(serde_json::to_string(&world_descriptor("1@42")).unwrap(), r#"{"stream_rows":"1@42"}"#);
}

struct ResidentStub;
fn header(size: u32) -> Arc<[u8]> {
    let mut v = RING_MAGIC_RGBA8.to_vec();
    v.extend_from_slice(&size.to_le_bytes());
    v.extend_from_slice(&size.to_le_bytes());
    v.into()
}
impl ResidentStub {
    fn named(&self, name: &[u8]) -> d2r_map::generation::window_producer::Result<RingOutputs> {
        let a: [u8; 32] = Sha256::digest(name).into();
        let mut b = a;
        b[31] ^= 1;
        RingOutputs::resident(header(2304), header(2304), header(1152), header(1152), [a, b]).map_err(|e| ProducerError::Failed(e.to_string()))
    }
}
impl TerrainCompute for ResidentStub {
    fn compute(&self, packet: &[u8]) -> d2r_map::generation::window_producer::Result<RingOutputs> {
        self.named(packet)
    }
    fn compute_named(&self, _packet: &[u8], sha: &str) -> d2r_map::generation::window_producer::Result<RingOutputs> {
        self.named(sha.as_bytes())
    }
    fn compute_mixed(&self, _packet: &[u8], name: &str, _parts: &[MixedInput<'_>]) -> d2r_map::generation::window_producer::Result<RingOutputs> {
        self.named(name.as_bytes())
    }
    fn label(&self) -> String {
        "stream_rows resident stub (ring headers only, COUNT ONLY)".into()
    }
}

fn json_len(v: &Value) -> usize {
    serde_json::to_vec(v).map(|b| b.len()).unwrap_or(0)
}

struct Row {
    key: String,
    row: Arc<Value>,
    bytes: usize,
    provenance: usize,
    bank_draws: usize,
    foliage_draws: usize,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let mut threads = 8usize;
    let mut top = 5usize;
    let mut json_out = None;
    let mut plans = Vec::new();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--threads" => { threads = args[i + 1].parse()?; i += 1; }
            "--top" => { top = args[i + 1].parse()?; i += 1; }
            "--json" => { json_out = Some(PathBuf::from(&args[i + 1])); i += 1; }
            p => plans.push(p.to_string()),
        }
        i += 1;
    }
    if plans.is_empty() {
        return Err("usage: stream_rows [--threads N] [--top N] [--json out.json] levels@seed ...".into());
    }
    let root = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| ".".into()));
    d2r_assets::gamefiles::init_from_env()?;
    let compute: Arc<dyn TerrainCompute> = Arc::new(ResidentStub);
    let mut report = Vec::new();
    let mut overall_max_row = (0usize, String::new());
    for spec in &plans {
        let t0 = Instant::now();
        let (levels, seed) = spec.split_once('@').ok_or("plan levels@seed")?;
        let seed: u32 = match seed.strip_prefix("0x") { Some(h) => u32::from_str_radix(h, 16)?, None => seed.parse()? };
        let ids = level_refs(levels).ok_or("unknown level")?;
        let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), compute.clone())?;
        let mut g = SeedGenerator::open(&root)?;
        let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
        let user = UserSeed::CommandLine(seed);
        let plan = if let [l] = ids[..] { g.level_plan(user, 0, l, &opts)?.plan } else { g.joined_plan(user, 0, &ids, &opts)?.plan };
        let [w, h] = [plan.size_cells[0] as i64 * 8, plan.size_cells[1] as i64 * 8];
        let engine = Arc::new(WindowEngine::new(inputs.with_plan(plan)?, EngineConfig::default()));
        let world = GeneratedWorld::new(&world_descriptor(spec))?;
        let keys: Vec<WindowKey> = (0..(h + 15) / 16).flat_map(|z| (0..(w + 15) / 16).map(move |x| (x * 16, z * 16)))
            .map(|(x, z)| WindowKey::new(x, z)).collect::<Result<_, _>>()?;
        let next = Mutex::new(keys.into_iter());
        let rows = Mutex::new(Vec::<Row>::new());
        let failures = Mutex::new(Vec::<String>::new());
        let outside = Mutex::new(0usize);
        std::thread::scope(|s| {
            for _ in 0..threads.max(1) {
                s.spawn(|| loop {
                    let Some(key) = next.lock().unwrap().next() else { break };
                    match engine.produce_for_stream(key) {
                        Ok(WindowOutcome::Ready(p)) => {
                            let bank = p.window.provenance["bankDraws"].as_array().map_or(0, |a| a.len());
                            let foliage = p.window.provenance["foliageDraws"].as_array().map_or(0, |a| a.len());
                            let provenance = json_len(&p.window.provenance);
                            match world.add_stream_window_arc(p.window) {
                                Ok((k, row)) => {
                                    let bytes = json_len(&row);
                                    rows.lock().unwrap().push(Row { key: k, row, bytes, provenance, bank_draws: bank, foliage_draws: foliage });
                                }
                                Err(e) => failures.lock().unwrap().push(format!("{key}: admission {e}")),
                            }
                        }
                        Ok(WindowOutcome::Outside(_)) => *outside.lock().unwrap() += 1,
                        Ok(WindowOutcome::ComputeUnavailable(c)) => failures.lock().unwrap().push(format!("{key}: compute unavailable {}", c.reason)),
                        Err(e) => failures.lock().unwrap().push(format!("{key}: {e}")),
                    }
                });
            }
        });
        let mut rows = rows.into_inner().unwrap();
        let failures = failures.into_inner().unwrap();
        rows.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.key.cmp(&b.key)));
        let n = rows.len();
        let total: usize = rows.iter().map(|r| r.bytes).sum();
        let worst: Vec<&Row> = rows.iter().take(CLIENT_LIMITS.windows).collect();
        let before: usize = worst.iter().map(|r| r.bytes).sum();
        let after: usize = worst.iter().map(|r| demand_reference_bytes(r.key.len())).sum();
        let max = rows.first().map_or(0, |r| r.bytes);
        if max > overall_max_row.0 {
            overall_max_row = (max, format!("{spec} {}", rows[0].key));
        }
        // The worst demand through a real driver with the client's limits (catalogued rows, the same Arcs).
        let driver_result = (|| -> Result<(usize, usize), String> {
            let mut d = GeneratedDriver::start(&world, 1, CLIENT_LIMITS).map_err(|e| e.to_string())?;
            let req = worst.iter().map(|r| (RequestedWindow { key: r.key.clone(), row: r.row.clone(), priority: Priority::Safety }, 0)).collect();
            let mut stale = Vec::new();
            let r = d.publish_ranked_deferred(1, req, &mut stale).map_err(|e| e.to_string());
            let t = d.last_publish_timing();
            drop(stale);
            let _ = d.shutdown();
            r?;
            let t = t.ok_or("no timing")?;
            Ok((t.charged_bytes, t.catalogued_bytes))
        })();
        println!("stream_rows plan {spec}: {n} windows produced ({} outside, {} failed) in {:.1} s, plan {w}x{h} tiles",
            outside.into_inner().unwrap(), failures.len(), t0.elapsed().as_secs_f64());
        println!("  rows: total {:.2} MiB, mean {:.1} KiB, max {:.1} KiB", total as f64 / 1048576.0, if n > 0 { total as f64 / n as f64 / 1024.0 } else { 0.0 }, max as f64 / 1024.0);
        for r in rows.iter().take(top) {
            println!("  row {:>8}: {:>8.1} KiB (provenance {:>8.1} KiB), {} bank draws, {} foliage draws", r.key, r.bytes as f64 / 1024.0, r.provenance as f64 / 1024.0, r.bank_draws, r.foliage_draws);
        }
        println!("  worst {}-window demand: before 1210 {:.2} MiB charged ({}), after 1210 {} bytes charged; limit {} MiB",
            worst.len(), before as f64 / 1048576.0, if before > CLIENT_LIMITS.total_row_bytes { "OVER the bound: frame fails" } else { "fits" }, after, CLIENT_LIMITS.total_row_bytes >> 20);
        match &driver_result {
            Ok((charged, catalogued)) => println!("  driver publish of the worst demand: OK, charged {charged} bytes, catalogued rows {:.2} MiB", *catalogued as f64 / 1048576.0),
            Err(e) => println!("  driver publish of the worst demand: FAILED {e}"),
        }
        for f in failures.iter().take(10) {
            println!("  failure {f}");
        }
        report.push(json!({"plan": spec, "windows": n, "failed": failures.len(), "totalBytes": total, "maxRowBytes": max,
            "top": rows.iter().take(top).map(|r| json!({"key": r.key, "bytes": r.bytes, "provenanceBytes": r.provenance, "bankDraws": r.bank_draws, "foliageDraws": r.foliage_draws})).collect::<Vec<_>>(),
            "worstDemandWindows": worst.len(), "worstDemandBytesBefore": before, "worstDemandBytesAfter": after,
            "driver": match &driver_result { Ok((c, k)) => json!({"ok": true, "charged": c, "catalogued": k}), Err(e) => json!({"ok": false, "error": e}) }}));
    }
    println!("stream_rows largest row: {:.1} KiB ({})", overall_max_row.0 as f64 / 1024.0, overall_max_row.1);
    if let Some(p) = json_out {
        std::fs::write(&p, serde_json::to_vec_pretty(&json!({"limits": {"windows": CLIENT_LIMITS.windows, "totalRowBytes": CLIENT_LIMITS.total_row_bytes}, "plans": report}))?)?;
    }
    Ok(())
}
