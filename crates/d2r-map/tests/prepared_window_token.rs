//! bank_template P3 S0+S1 CPU test: who keeps a prepared window's payload alive, and the
//! payload-free `PreparedToken`. Uses the pinned native-host17 bytes only as produced bytes
//! (as bank_release; env `D2R_WINDOW_FIXTURE_ROOT`, outside git: the tests are ignored). ONE test in this binary on
//! purpose: a counting global allocator measures live heap, so nothing may run beside it.
//! - S1 parity: `PreparedToken::check` gives the same result and error as
//!   `RendererPrepared::check` while demanded and after the demand is withdrawn;
//! - S0 holder model: after the store releases its entry, one retained `ByteView` keeps the
//!   whole payload alive (dropping every `RendererPrepared` frees almost nothing); dropping the
//!   last view frees at least the bank packet;
//! - S1 payload-free: the token keeps none of it, and still checks Ok while the window stays
//!   demanded, then reports the withdrawal.
use d2r_map::{
    generation::stream_source::{GeneratedDriver, GeneratedWindow, GeneratedWorld, WindowDriver, WindowKey, runtime_grass_input_label},
    renderer_prep::{PreparedToken, RendererPrepared},
    streaming::Priority,
    streaming_runtime::{Event, Limits, RequestedWindow},
};
use serde_json::{Value, json};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicIsize, Ordering},
    },
    time::{Duration, Instant},
};
type Any = Box<dyn std::error::Error>;
const OWNER: &str = "artifacts/blood-moor-endless151/service52/native-host17/actual02/owner.json";

struct Counting;
static LIVE: AtomicIsize = AtomicIsize::new(0);
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
        }
        p
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(l) };
        if !p.is_null() {
            LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        LIVE.fetch_sub(l.size() as isize, Ordering::Relaxed);
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, l, n) };
        if !q.is_null() {
            LIVE.fetch_add(n as isize - l.size() as isize, Ordering::Relaxed);
        }
        q
    }
}
#[global_allocator]
static A: Counting = Counting;
fn live() -> isize {
    LIVE.load(Ordering::Relaxed)
}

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
        provenance: json!({"test":"p3 token: pinned region-5 bytes fed through memory","window":key}),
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
/// Same outcome and the same error text.
fn same(p: &RendererPrepared, t: &PreparedToken) -> Result<bool, Any> {
    let (a, b) = (p.check().map_err(|e| e.to_string()), t.check().map_err(|e| e.to_string()));
    assert_eq!(a, b, "token check differs from the prepared check");
    Ok(a.is_ok())
}
fn request(key: &str, row: &Value) -> RequestedWindow {
    RequestedWindow { key: key.to_owned(), row: row.clone().into(), priority: Priority::Current }
}

#[test]
#[ignore = "reads the pinned native-host owner rows outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn a_token_checks_like_its_window_and_keeps_no_payload() -> Result<(), Any> {
    let root = root();
    let src = row_224_16(&root)?;
    let limits = Limits { windows: 8, completed: 8, total_row_bytes: 4 * 1024 * 1024, source_fact_cache_bytes: 32 * 1024 * 1024 };
    let world = GeneratedWorld::new(&json!({"test":"p3 token"}))?;
    let w = window_bytes("224-16", &src)?;
    let bank_bytes = w.bank.len() as isize;
    let (key, row) = world.add_window(w)?;
    // TEST-ONLY copy under another key (shares every payload allocation): withdrawal parity.
    let mut copy = window_bytes("224-16", &src)?;
    copy.key = WindowKey::parse("-16-0")?;
    copy.provenance = json!({"test-only":"bytes copied from 224-16","window":"-16-0"});
    let (copy_key, copy_row) = world.add_window(copy)?;

    let mut d = GeneratedDriver::start(&world, 2, limits)?;
    d.publish(1, vec![request(&key, &row), request(&copy_key, &copy_row)])?;
    let (mut p, mut c) = (None, None);
    for _ in 0..2 {
        let x = prepared(&mut d, Duration::from_secs(600))?;
        if x.key() == key { p = Some(x) } else { c = Some(x) }
    }
    let (p, c) = (p.ok_or("224-16 not prepared")?, c.ok_or("copy not prepared")?);
    let (t, tc) = (p.token(), c.token());
    assert!(t.is(&p) && !t.is(&c) && tc.is(&c) && t.bundle_alive());
    assert_eq!((t.key(), t.catalog_sequence()), (p.key(), p.catalog_sequence()));
    assert!(t.source()?.same_owner(&p.source()?));
    assert!(same(&p, &t)? && same(&c, &tc)?, "both demanded");

    // Withdrawal parity: the copy leaves the demand, 224-16 stays.
    d.publish(2, vec![request(&key, &row)])?;
    assert!(!same(&c, &tc)?, "withdrawn window must fail");
    assert!(same(&p, &t)?, "still demanded");
    let withdrawn = tc.check().err().ok_or("withdrawn token passed")?.to_string();
    println!("1133TOK withdrawn: {withdrawn}");
    drop((c, tc));
    assert!(world.remove_window(&copy_key)?);

    // The store releases its entry; the bundle and its views still hold the bytes.
    let view = p.packet(0)?.terrain().vertices().clone();
    assert_eq!(world.release_payloads(&|_| false)?.0, 1);
    assert_eq!(world.content().stats()?, (0, 0), "store holds nothing now");
    assert!(same(&p, &t)?, "store release does not revoke the demand");

    let held = live();
    drop(p);
    let after_bundle = live();
    println!("1133TOK live {held} B; every RendererPrepared dropped, one ByteView kept: freed {} B (bank {bank_bytes} B)", held - after_bundle);
    assert!(held - after_bundle < bank_bytes / 100, "a retained ByteView keeps the payload");
    assert!(!t.bundle_alive());
    drop(view);
    let after_view = live();
    println!("1133TOK last ByteView dropped: freed {} B", after_bundle - after_view);
    assert!(after_bundle - after_view >= bank_bytes, "the last view frees at least the bank packet");

    // The token alone: no payload, still a valid demand check, then the withdrawal.
    assert!(t.check().is_ok(), "token checks Ok while demanded, without the payload");
    d.publish(3, vec![])?;
    let e = t.check().err().ok_or("token passed after withdrawal")?;
    println!("1133TOK token after withdrawal: {e}");
    assert_eq!(e.to_string(), withdrawn, "same withdrawal error as a window that still has its payload");
    d.shutdown()?;
    assert!(t.check().is_err());
    Ok(())
}
