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
    generation::stream_source::{GeneratedDriver, GeneratedWindow, GeneratedWorld, WindowDriver, WindowKey, prepared_fingerprint, runtime_grass_input_label},
    renderer_prep::RendererPrepared,
    streaming::Priority,
    streaming_runtime::{Event, Limits, RequestedWindow},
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
fn wait(d: &mut dyn WindowDriver, timeout: Duration) -> Result<Event, Any> {
    let end = Instant::now() + timeout;
    loop {
        if let Some(e) = d.poll()? {
            return Ok(e);
        }
        if Instant::now() >= end {
            return Err("source worker result timeout".into());
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}
fn prepared(d: &mut dyn WindowDriver, timeout: Duration) -> Result<RendererPrepared, Any> {
    match wait(d, timeout)? {
        Event::Prepared(h) => Ok(h.into_inputs()?),
        Event::Failed { key, error } => Err(format!("{key} failed: {error}").into()),
        Event::Stale { key } => Err(format!("{key} stale").into()),
    }
}

#[test]
#[ignore = "reads the pinned native-host owner rows outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn released_payloads_come_back_only_with_the_identical_row() -> Result<(), Any> {
    let root = root();
    let src = row_224_16(&root)?;
    let limits = Limits { windows: 8, completed: 8, total_row_bytes: 4 * 1024 * 1024, source_fact_cache_bytes: 32 * 1024 * 1024 };
    let world = GeneratedWorld::new(&json!({"test":"bank payload release"}))?;
    let (key, row) = world.add_window(window_bytes("224-16", &src)?)?;
    let full = world.content().stats()?;
    // TEST-ONLY copy under another key: shares every payload allocation except its own row JSON.
    let mut copy = window_bytes("224-16", &src)?;
    copy.key = WindowKey::parse("-16-0")?;
    copy.provenance = json!({"test-only":"bytes copied from 224-16","window":"-16-0"});
    let (copy_key, _) = world.add_window(copy)?;
    let both = world.content().stats()?;
    let seq = world.row(&key)?.ok_or("row")?.1;

    // Fingerprint before any release.
    let mut d = GeneratedDriver::start(&world, 2, limits)?;
    d.publish(1, vec![RequestedWindow { key: key.clone(), row: row.clone().into(), priority: Priority::Current }])?;
    let before = prepared_fingerprint(&prepared(&mut d, Duration::from_secs(600))?)?;

    // A payload shared with a kept window stays: only 224-16's own packet metadata leaves.
    let (n, freed) = world.release_payloads(&|k| k.to_string() == copy_key)?;
    assert_eq!(n, 1);
    assert!(world.is_released(&key)? && !world.is_released(&copy_key)?);
    assert_eq!(freed, both.0 - world.content().stats()?.0);
    assert!(freed < full.0 / 100, "shared payloads stay with the kept window ({freed} of {} B)", full.0);
    // The deferred form frees nothing itself; the store is empty while the caller
    // still holds the returned copies (the viewer drops them on its dropper thread).
    let rel = world.release_payloads_deferred(&|_| false)?;
    assert_eq!(rel.windows, vec![copy_key.clone()], "already released windows are skipped");
    assert_eq!(world.content().stats()?, (0, 0), "every payload released");
    assert!(!rel.snapshots.is_empty());
    assert_eq!(rel.bytes, rel.snapshots.iter().map(|s| s.len()).sum::<u64>());
    assert_eq!(rel.bytes + freed, both.0, "deferred release accounts every remaining store byte");
    drop(rel);
    assert_eq!(world.len(), 2, "rows stay catalogued");
    assert_eq!(world.row(&key)?.ok_or("row")?, (row.clone(), seq));

    // A released window does not prepare (still demanded: asked again, as the viewer does).
    d.request_again(&key)?;
    match wait(&mut d, Duration::from_secs(60))? {
        Event::Failed { key, error } => println!("1133REL released {key} refused: {error}"),
        Event::Prepared(_) => return Err("released window prepared".into()),
        Event::Stale { key } => println!("1133REL released {key} stale"),
    }

    // A different re-produced window is refused and admits nothing.
    let mut other = window_bytes("224-16", &src)?;
    other.provenance = json!({"test-only":"different provenance"});
    let e = world.add_window(other).err().ok_or("different row re-admitted")?;
    assert!(e.to_string().contains("differs from its catalogued row"), "{e}");
    assert!(world.is_released(&key)?);
    assert_eq!(world.content().stats()?, (0, 0));

    // The identical one comes back: same row, same sequence, same content and fingerprint.
    let (k2, row2) = world.add_window(window_bytes("224-16", &src)?)?;
    assert_eq!((k2.as_str(), &row2), (key.as_str(), &row));
    assert_eq!(world.row(&key)?.ok_or("row")?.1, seq);
    assert!(!world.is_released(&key)?);
    assert_eq!(world.content().stats()?, full);
    d.request_again(&key)?;
    assert_eq!(prepared_fingerprint(&prepared(&mut d, Duration::from_secs(600))?)?, before);
    d.shutdown()?;

    assert!(world.remove_window(&copy_key)? && world.remove_window(&key)?);
    assert_eq!(world.content().stats()?, (0, 0));
    Ok(())
}
