//! perf/bank_template CPU test: generated demand republish cost and the per-row hash memo of
//! `GeneratedDriver::publish_ranked`. Helpers copied from bank_release.rs; original header:
//! bank_template CPU test: store payload release (`GeneratedWorld::release_payloads`) and
//! re-admission of the re-produced window. Uses the pinned native-host17 bytes only as produced
//! bytes (as generation_stream_source; env `D2R_WINDOW_FIXTURE_ROOT`, outside git: the tests are ignored).
//! - a payload shared with a kept window stays; releasing every window empties the store while
//!   the rows stay catalogued (same row, same sequence);
//! - a released window does not prepare (its content is absent); after re-admission the same
//!   demand prepares again through `request_again` (a delivered window is not re-prepared by
//!   re-publishing the same demand);
//! - re-admission refuses a different row (nothing admitted) and takes the identical one back,
//!   after which the window prepares with the same fingerprint as before the release.
use d2r_map::{
    generation::stream_source::{GeneratedDriver, GeneratedWindow, GeneratedWorld, WindowKey, runtime_grass_input_label},

    streaming::Priority,
    streaming_runtime::{Limits, RequestedWindow},
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
type Any = Box<dyn std::error::Error>;
const OWNER: &str = "artifacts/blood-moor-endless151/service52/native-host17/actual02/owner.json";

fn root() -> PathBuf {
    let r = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or(concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    assert!(r.join(OWNER).exists(), "missing private input: pinned owner {OWNER} under {r:?}");
    r
}
fn read(p: impl AsRef<Path>) -> Result<Value, Any> {
    Ok(serde_json::from_slice(&std::fs::read(p)?)?)
}
fn row_224_16(root: &Path) -> Result<Value, Any> {
    let owner = read(root.join(OWNER))?;
    let base = read(owner["active"]["runtimeStorage"]["manifest"]["path"].as_str().ok_or("manifest")?)?;
    Ok(base["windows"]["224-16"].clone())
}
/// Produced bytes of a pinned row (read from disk ONLY here).
fn window_bytes(key: &str, row: &Value) -> Result<GeneratedWindow, Any> {
    let item = |role: &str| row["inputs"].as_array().unwrap().iter().find(|i| i["role"] == role).cloned().ok_or("role");
    let packet = |role: &str| -> Result<Arc<[u8]>, Any> { Ok(std::fs::read(item(role)?["provenance"]["sourcePacket"]["path"].as_str().ok_or("path")?)?.into()) };
    let original = |role: &str| -> Result<Arc<[u8]>, Any> { Ok(std::fs::read(item(role)?["reference"]["path"].as_str().ok_or("path")?)?.into()) };
    let grass_runtime = original("grass-runtime")?;
    Ok(GeneratedWindow {
        key: WindowKey::parse(key)?,
        bank: packet("bank")?,
        foliage: packet("foliage")?,
        grass_input_label: Some(runtime_grass_input_label(&grass_runtime)?),
        grass_runtime: grass_runtime.into(),
        grass_input: original("grass-input")?,
        source_wind: original("source-wind")?,
        provenance: json!({"test":"bank release: pinned region-5 bytes fed through memory","window":key}),
    })
}

#[test]
#[ignore = "reads the pinned native-host owner rows outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn republish_of_equal_rows_reuses_the_demand_hash() -> Result<(), Any> {
    let root = root();
    let src = row_224_16(&root)?;
    let limits = Limits { windows: 64, completed: 8, total_row_bytes: 16 * 1024 * 1024, source_fact_cache_bytes: 32 * 1024 * 1024 };
    let world = GeneratedWorld::new(&json!({"test":"perf publish cost"}))?;
    // TEST-ONLY copies of one window's bytes under 8 keys (distinct rows, shared payloads).
    let keys = ["224-16", "-16-0", "0-0", "16-0", "32-0", "0-16", "16-16", "32-16"];
    let mut rows = vec![];
    for k in keys {
        let mut w = window_bytes("224-16", &src)?;
        w.key = WindowKey::parse(k)?;
        w.provenance = json!({"test-only":"bytes copied from 224-16","window":k});
        rows.push(world.add_window(w)?);
    }
    let row_bytes: Vec<usize> = rows.iter().map(|(_, r)| serde_json::to_vec(r).map(|v| v.len())).collect::<Result<_, _>>()?;
    let req = || rows.iter().map(|(k, r)| (RequestedWindow { key: k.clone(), row: r.clone().into(), priority: Priority::Safety }, 0u64)).collect::<Vec<_>>();
    let mut d = GeneratedDriver::start(&world, 1, limits)?;
    // Cold publish: every row serialized and hashed. Then equal republishes: memo hits.
    let t = Instant::now();
    d.publish_ranked(1, req())?;
    let cold = t.elapsed();
    // bank_template pubwait: the timing split counts every row as hashed on the cold publish.
    let tc = d.last_publish_timing().expect("generated driver measures its publish");
    assert_eq!((tc.rows, tc.hashed), (8, 8));
    assert!(tc.hash_ms >= 0.0 && tc.lock_wait_ms >= 0.0 && tc.locked_ms >= tc.authority_ms);
    let first = d.desired()?;
    let mut warm = Duration::ZERO;
    for s in 2..12 {
        let r = req();
        let t = Instant::now();
        d.publish_ranked(s, r)?;
        warm += t.elapsed();
    }
    let warm = warm / 10;
    assert_eq!(d.last_publish_timing().map(|t| (t.rows, t.hashed)), Some((8, 0)));
    // Hashes identical with the memo.
    let key_content = |v: &[(d2r_map::streaming::Window, Priority)]| v.iter().map(|(w, _)| (w.key.clone(), w.content)).collect::<Vec<_>>();
    assert_eq!(key_content(&d.desired()?), key_content(&first));
    // A changed row (new demand set) is hashed again: drop one window, then bring it back.
    d.publish_ranked(12, req().into_iter().skip(1).collect())?;
    // bank_template: the TSC rate for run_ms is known 100 ms after the driver started.
    std::thread::sleep(Duration::from_millis(150));
    d.publish_ranked(13, req())?;
    assert_eq!(key_content(&d.desired()?), key_content(&first));
    assert_eq!(d.last_publish_timing().map(|t| (t.rows, t.hashed)), Some((8, 1)));
    let tl = d.last_publish_timing().unwrap_or_default();
    println!("1133WAIT last publish: hash {:.3} ms ({} rows hashed), lock wait {:.3} ms, locked {:.3} ms (authority {:.3}), thread ran {:?} ms", tl.hash_ms, tl.hashed, tl.lock_wait_ms, tl.locked_ms, tl.authority_ms, tl.run_ms);
    // bank_template: the thread's own run time is known once the TSC rate is calibrated (>= 100 ms
    // after the first publish) and cannot exceed the call's wall time (5% + 0.5 ms rate slack).
    if cfg!(all(windows, target_arch = "x86_64")) {
        let run = tl.run_ms.expect("thread run time after calibration");
        let wall = tl.hash_ms + tl.lock_wait_ms + tl.locked_ms;
        assert!(run >= 0.0 && run <= wall * 1.05 + 0.5, "run {run} ms vs wall {wall} ms");
    }
    // Raw per-row cost (what every republish paid before the memo): to_vec + clone + to_vec + SHA.
    let t = Instant::now();
    for _ in 0..10 {
        for (k, r) in &rows {
            let n = serde_json::to_vec(r)?.len();
            let j = json!({"schema":"x","key":k,"row":r});
            std::hint::black_box((n, sha2_len(&serde_json::to_vec(&j)?)));
        }
    }
    let per_row = t.elapsed() / (10 * rows.len() as u32);
    println!("1142PUB rows {} row JSON bytes {:?} | cold publish {:.2} ms | equal republish (memo) {:.3} ms | raw serialize+hash per row {:.3} ms", rows.len(), row_bytes, cold.as_secs_f64() * 1e3, warm.as_secs_f64() * 1e3, per_row.as_secs_f64() * 1e3);
    d.shutdown()?;
    Ok(())
}
fn sha2_len(b: &[u8]) -> usize {
    use sha2::Digest;
    sha2::Sha256::digest(b).len()
}
