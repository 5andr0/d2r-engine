//! 908 generated-world streamer source. CPU only (no GPU/device).
//! Disk tests read the pinned native-host17 windows from the main repo
//! (env `D2R_WINDOW_FIXTURE_ROOT`, default: two levels above the crate manifest) only to obtain
//! produced bytes; everything after that runs from memory. Skips if absent.
use d2r_map::{
    authority::{Authority, Domain, SnapshotStore, parse_sha},
    cache,
    encoded::{LocalResolver, Reference, VerifiedWorld, WindowValidator},
    generation::stream_source::{ContentStore, GeneratedDriver, GeneratedWindow, GeneratedWorld, GrassRuntimePacket, PacketKind, WindowDriver, WindowKey, content_label, convert_packet, prepared_fingerprint, runtime_grass_input_label},
    renderer_prep::RendererPrepared,
    streaming::Priority,
    streaming_runtime::{self as rt, Event, Limits, RequestedWindow},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
type Any = Box<dyn std::error::Error>;
const OWNER: &str = "artifacts/blood-moor-endless151/service52/native-host17/actual02/owner.json";
static DISK: Mutex<()> = Mutex::new(());

fn root() -> PathBuf {
    let r = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or(concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    assert!(r.join(OWNER).exists(), "missing private input: pinned owner {OWNER} under {r:?}");
    r
}
fn read(p: impl AsRef<Path>) -> Result<Value, Any> {
    Ok(serde_json::from_slice(&std::fs::read(p)?)?)
}
fn reference(p: &Path) -> Result<Value, Any> {
    let b = std::fs::read(p)?;
    Ok(json!({"path":p.canonicalize()?,"bytes":b.len(),"sha256":format!("{:x}",Sha256::digest(&b))}))
}
fn fresh(p: &Path, v: &Value) -> Result<(), Any> {
    use std::io::Write;
    std::fs::create_dir_all(p.parent().ok_or("parent")?)?;
    std::fs::OpenOptions::new().write(true).create_new(true).open(p)?.write_all(&serde_json::to_vec(v)?)?;
    Ok(())
}
fn limits() -> Limits {
    Limits { windows: 8, completed: 8, total_row_bytes: 4 * 1024 * 1024, source_fact_cache_bytes: 32 * 1024 * 1024 }
}
/// The 8 pinned windows: 6 base manifest rows + the two append rows.
fn pinned_rows(root: &Path) -> Result<(Value, Vec<(String, Value)>), Any> {
    let owner = read(root.join(OWNER))?;
    let base = read(owner["active"]["runtimeStorage"]["manifest"]["path"].as_str().ok_or("manifest")?)?;
    let mut rows: Vec<(String, Value)> = base["windows"].as_object().ok_or("rows")?.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    for k in ["272-16", "272-32"] {
        rows.push((k.into(), read(root.join(OWNER).parent().unwrap().join(format!("{k}-row.json")))?));
    }
    Ok((owner, rows))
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
        provenance: json!({"test":"908 stream source: pinned region-5 bytes fed through memory","window":key}),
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
fn prepared(d: &mut dyn WindowDriver, timeout: Duration) -> Result<(RendererPrepared, Duration, Duration), Any> {
    match wait(d, timeout)? {
        Event::Prepared(h) => Ok((h.preparation_wall(), h.journal_wall(), h.into_inputs()?)).map(|(a, b, c)| (c, a, b)),
        Event::Failed { key, error } => Err(format!("{key} failed: {error}").into()),
        Event::Stale { key } => Err(format!("{key} stale").into()),
    }
}
fn first_difference(a: &Value, b: &Value, path: String) -> Option<String> {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().chain(y.keys()) {
                if x.get(k) != y.get(k) {
                    return first_difference(x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null), format!("{path}.{k}"));
                }
            }
            None
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            x.iter().zip(y).enumerate().find_map(|(i, (p, q))| (p != q).then(|| first_difference(p, q, format!("{path}[{i}]"))).flatten())
        }
        _ if a == b => None,
        _ => Some(format!("{path}: {} != {}", short(a), short(b))),
    }
}
fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 200 { format!("{}...", &s[..200]) } else { s }
}
fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}
/// Generated packet metadata vs the pinned offline converter's packet.json,
/// excluding path labels and the qualification text.
fn metadata_equal(world: &GeneratedWorld, generated: &Value, pinned: &Value) -> Result<(), Any> {
    for role in [0usize, 1] {
        let g = &generated["inputs"][role];
        let sha = parse_sha(g["reference"]["sha256"].as_str().ok_or("sha")?)?;
        let gm: Value = serde_json::from_slice(world.content().get(&sha)?.ok_or("metadata absent")?.bytes())?;
        let pm = read(pinned["inputs"][role]["reference"]["path"].as_str().ok_or("pinned metadata")?)?;
        for f in ["assets", "spans", "textureUses"] {
            if let Some(d) = first_difference(&gm[f], &pm[f], f.into()) {
                return Err(format!("role {role} converter metadata differs: {d}").into());
            }
        }
        for f in ["legacy", "thin"] {
            assert_eq!((&gm[f]["sha256"], &gm[f]["bytes"]), (&pm[f]["sha256"], &pm[f]["bytes"]), "role {role} {f}");
        }
    }
    Ok(())
}

#[test]
fn window_keys_are_unbounded_and_canonical() {
    for (s, x, z) in [("-16-0", -16, 0), ("224-16", 224, 16), ("-16--32", -16, -32), ("0-0", 0, 0), ("16--16", 16, -16)] {
        let k = WindowKey::parse(s).unwrap();
        assert_eq!((k.x, k.z, k.to_string()), (x, z, s.to_string()));
    }
    assert_eq!(WindowKey::parse("-16-0").unwrap().bounds(), [-160, 0, 0, 160]);
    for bad in ["16-1", "-0-0", "+16-0", "016-0", "16", "16-", "-16", "a-0", "16-0 ", "--16-0", "16---16"] {
        assert!(WindowKey::parse(bad).is_err(), "{bad}");
    }
}

/// Synthetic grammar fixture (no game data): terrain + one inline 4x4 RGBA8
/// texture + one back reference + one model; converter split must reconstruct.
#[test]
fn converter_round_trip_synthetic_packet() {
    let mut p = Vec::new();
    let u = |p: &mut Vec<u8>, v: u32| p.extend_from_slice(&v.to_le_bytes());
    p.extend_from_slice(b"BMMP2101");
    for v in [16, 16, 3, 3, 1] { u(&mut p, v); }
    p.extend(std::iter::repeat_n(7u8, 28 * 1536 + 3 * 28));
    for i in 0..3 { u(&mut p, i); }
    u(&mut p, 2);
    for v in [1, 3, 2, 4, 4, 1, 1, 28] { u(&mut p, v); }
    p.extend_from_slice(&64u64.to_le_bytes());
    p.extend((0..64u8).map(|i| i.wrapping_mul(37)));
    for v in [1, 4, 0, 0, 0, 0, 0, 0] { u(&mut p, v); }
    u(&mut p, 3); u(&mut p, 3);
    p.extend(std::iter::repeat_n(9u8, 28 * 1536 + 3 * 20));
    for i in 0..3 { u(&mut p, i); }
    u(&mut p, 0); u(&mut p, 0);
    let logical = ContentStore::admit("synthetic", p.clone()).unwrap();
    let c = convert_packet(&logical, PacketKind::Bank, &|_| false).unwrap();
    assert_eq!(c.payloads.len(), 1);
    let payload = c.payloads[0].1.clone().unwrap();
    let mut rebuilt = Vec::new();
    for s in c.metadata["spans"].as_array().unwrap() {
        let (o, n) = (s["offset"].as_u64().unwrap() as usize, s["length"].as_u64().unwrap() as usize);
        let src = if s["source"] == "thin" { c.thin.bytes() } else { payload.bytes() };
        rebuilt.extend_from_slice(&src[o..o + n]);
    }
    assert_eq!(rebuilt, p);
    assert_eq!(c.metadata["textureUses"][0]["logicalHeaderOffset"], json!(28 + 28 * 1536 + 3 * 28 + 12 + 4));
    assert_eq!(c.thin.len() + 64, p.len() as u64);
}

#[test]
#[ignore = "reads the pinned native-host owner rows outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn generated_preparation_equals_pinned_for_eight_windows() -> Result<(), Any> {
    let root = root();
    let _disk = DISK.lock().unwrap_or_else(|p| p.into_inner());
    let started = Instant::now();
    let (owner, rows) = pinned_rows(&root)?;
    // Pinned path: exactly the viewer/827 recipe over an isolated fresh copy.
    let out = std::env::temp_dir().join(format!("d2r-908-stream-source-{}-{}", std::process::id(), started.elapsed().as_nanos()));
    let mut active = owner["active"].clone();
    let base = read(active["runtimeStorage"]["manifest"]["path"].as_str().ok_or("manifest")?)?;
    let manifest = out.join("active/stream-manifest50.json");
    fresh(&manifest, &base)?;
    let mut txn = read(active["runtimeStorage"]["transaction"]["path"].as_str().ok_or("txn")?)?;
    active["runtimeStorage"]["manifest"] = reference(&manifest)?;
    txn["files"]["manifest"] = active["runtimeStorage"]["manifest"].clone();
    let txn_path = out.join("active/transaction50.json");
    fresh(&txn_path, &txn)?;
    active["runtimeStorage"]["transaction"] = reference(&txn_path)?;
    let world_p = VerifiedWorld::load(&mut LocalResolver, &active, &Reference::parse(&owner["originalCatalog"])?)?;
    let domain = Domain::new();
    let authority = Arc::new(Authority::from_snapshots(domain.clone(), parse_sha(active["logical"]["assemblySHA256"].as_str().ok_or("assembly")?)?, world_p.facts())?);
    let store_root = PathBuf::from(base["windows"].as_object().ok_or("w")?.values().next().ok_or("w")?["inputs"][0]["storeRoot"].as_str().ok_or("root")?);
    let validator = WindowValidator::new(authority.source(), SnapshotStore::new(domain.clone())?, store_root, PathBuf::from(owner["inputRoot"].as_str().ok_or("input")?), world_p)?;
    let baseline = validator.pin_base(&mut LocalResolver)?;
    let config = cache::Config { active, directory: out.clone(), active_revision: owner["activeRevision"].as_u64().ok_or("rev")?, world_seed: 151 };
    let mut pinned: Box<dyn WindowDriver> = Box::new(rt::Driver::start(authority, validator, baseline, config, LocalResolver, true, limits())?);
    println!("908SS pinned source ready {:.0} ms", ms(started.elapsed()));

    let world = GeneratedWorld::new(&json!({"test":"908 stream source equality","source":"pipeline17 region-5 pinned windows"}))?;
    let mut generated: Box<dyn WindowDriver> = Box::new(GeneratedDriver::start(&world, 1, limits())?);
    let mut report = Vec::new();
    for (i, (key, row)) in rows.iter().enumerate() {
        let seq = i as u64 + 1;
        pinned.publish_ranked(seq, vec![(RequestedWindow { key: key.clone(), row: row.clone().into(), priority: Priority::Current }, 0)])?;
        let (p, p_wall, _) = prepared(pinned.as_mut(), Duration::from_secs(600))?;
        let fp_pinned = prepared_fingerprint(&p)?;
        drop(p);

        let t_read = Instant::now();
        let w = window_bytes(key, row)?;
        let read_ms = ms(t_read.elapsed());
        let t_add = Instant::now();
        let (gkey, grow) = world.add_window(w)?;
        let add_ms = ms(t_add.elapsed());
        assert_eq!(&gkey, key);
        metadata_equal(&world, &grow, row)?;
        generated.publish_ranked(seq, vec![(RequestedWindow { key: gkey.clone(), row: grow.into(), priority: Priority::Current }, 0)])?;
        let (g, g_wall, g_validate) = prepared(generated.as_mut(), Duration::from_secs(600))?;
        assert_eq!(g.key(), key);
        let fp_generated = prepared_fingerprint(&g)?;
        drop(g);
        if let Some(d) = first_difference(&fp_generated, &fp_pinned, "prepared".into()) {
            return Err(format!("{key}: generated != pinned at {d}").into());
        }
        assert!(world.remove_window(key)?);
        let line = json!({"window":key,"equal":true,"models":[fp_pinned["bank"]["models"].as_array().map(Vec::len),fp_pinned["foliage"]["models"].as_array().map(Vec::len)],
            "pinned_prepare_ms":ms(p_wall),"read_ms":read_ms,"produce_add_ms":add_ms,"generated_prepare_ms":ms(g_wall),"generated_validate_ms":ms(g_validate)});
        println!("908SS {line}");
        report.push(line);
    }
    pinned.shutdown()?;
    generated.shutdown()?;
    assert_eq!(world.content().stats()?, (0, 0), "content store released after removal");
    assert_eq!(world.domain().stats()?.bytes, 0, "generated pins released");
    let _ = std::fs::remove_dir_all(&out);
    println!("908SS RESULT {}", json!({"windows":report.len(),"all_equal":true,"total_ms":ms(started.elapsed()),"rows":report}));
    Ok(())
}

/// Unbounded key with COPIED bytes (TEST-ONLY: the 224-16 window's produced
/// bytes re-keyed to -16-0; not a generated window of the real world).
#[test]
#[ignore = "reads the pinned native-host owner rows outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn unbounded_negative_key_with_copied_bytes_test_only() -> Result<(), Any> {
    let root = root();
    let _disk = DISK.lock().unwrap_or_else(|p| p.into_inner());
    let (_, rows) = pinned_rows(&root)?;
    let (src_key, src_row) = rows.iter().find(|(k, _)| k == "224-16").ok_or("224-16")?;
    let world = GeneratedWorld::new(&json!({"test":"908 unbounded key, copied bytes (test-only)"}))?;
    let t = Instant::now();
    let (_, row_a) = world.add_window(window_bytes(src_key, src_row)?)?;
    let after_first = world.content().stats()?;
    let mut copy = window_bytes(src_key, src_row)?;
    copy.key = WindowKey::parse("-16-0")?;
    copy.provenance = json!({"test-only":"bytes copied from 224-16","window":"-16-0"});
    let (key_b, row_b) = world.add_window(copy)?;
    println!("908SS two adds {:.0} ms, content {:?} -> {:?}", ms(t.elapsed()), after_first, world.content().stats()?);
    assert_eq!(key_b, "-16-0");
    assert_eq!(row_b["bounds"], json!([-160, 0, 0, 160]));
    assert_eq!(world.content().stats()?.0, after_first.0, "identical produced bytes share every allocation");
    let empty: Arc<[u8]> = Arc::from(Vec::new());
    let dup = GeneratedWindow { key: WindowKey::parse(src_key)?, bank: empty.clone(), foliage: empty.clone(), grass_runtime: empty.clone().into(),
        grass_input: empty.clone(), source_wind: empty, grass_input_label: None, provenance: Value::Null };
    assert!(world.add_window(dup).is_err(), "catalogued key is immutable");

    let mut d = GeneratedDriver::start(&world, 2, limits())?;
    // Structurally invalid demand (bounds do not match the key) refuses atomically.
    let mut bad = row_b.clone();
    bad["bounds"] = json!([0, 0, 160, 160]);
    assert!(d.publish(1, vec![RequestedWindow { key: "-16-0".into(), row: bad.into(), priority: Priority::Current }]).is_err());
    // Uncatalogued key and a row differing from the catalogue fail, never prepare.
    let mut absent = row_b.clone();
    absent["bounds"] = WindowKey::parse("-32-0")?.bounds_json();
    let mut altered = row_a.clone();
    altered["provenance"] = json!("altered");
    d.publish(2, vec![
        RequestedWindow { key: "-32-0".into(), row: absent.into(), priority: Priority::Current },
        RequestedWindow { key: src_key.clone(), row: altered.into(), priority: Priority::Current },
    ])?;
    for _ in 0..2 {
        match wait(&mut d, Duration::from_secs(60))? {
            Event::Failed { key, error } => println!("908SS refused {key}: {error}"),
            _ => return Err("uncatalogued/altered row prepared".into()),
        }
    }
    d.publish(3, vec![
        RequestedWindow { key: src_key.clone(), row: row_a.into(), priority: Priority::Current },
        RequestedWindow { key: "-16-0".into(), row: row_b.into(), priority: Priority::Forecast },
    ])?;
    let mut got = std::collections::BTreeMap::new();
    for _ in 0..2 {
        let (p, wall, _) = prepared(&mut d, Duration::from_secs(600))?;
        println!("908SS prepared {} in {:.0} ms", p.key(), ms(wall));
        got.insert(p.key().to_string(), p);
    }
    let (a, b) = (&got[src_key.as_str()], &got["-16-0"]);
    assert_eq!(prepared_fingerprint(a)?, prepared_fingerprint(b)?);
    let ta = &a.packet(0)?.terrain().bindings()[0].texture().subresources()[0];
    let tb = &b.packet(0)?.terrain().bindings()[0].texture().subresources()[0];
    assert!(ta.shares_allocation(tb)?, "texture payload shared between window instances");
    assert_eq!(b.ticket()?.key(), "-16-0");
    drop(got);
    d.shutdown()?;
    assert!(world.remove_window("-16-0")? && world.remove_window(src_key)?);
    assert_eq!(world.content().stats()?, (0, 0));
    assert_eq!(world.domain().stats()?.bytes, 0);
    Ok(())
}

/// TEST-ONLY rewrite of the D2GRRUN1 grass-input name (pinned packet suffix).
fn relabel(suffix: Arc<[u8]>, label: &str) -> Result<GrassRuntimePacket, Any> {
    let mut v = b"D2GRRUN1".to_vec();
    v.extend_from_slice(&(label.len() as u32).to_le_bytes());
    v.extend_from_slice(label.as_bytes());
    Ok(GrassRuntimePacket::segmented(v.into(), suffix)?)
}
fn sha(b: &[u8]) -> [u8; 32] {
    Sha256::digest(b).into()
}

/// Grass input by content identity (TEST-ONLY copied 224-16 bytes): a content
/// label prepares exactly like the disk-labelled pinned bytes; wrong bytes,
/// wrong size and a label naming other content are refused without preparing.
#[test]
#[ignore = "reads the pinned native-host owner rows outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn grass_input_content_identity_test_only() -> Result<(), Any> {
    let root = root();
    let _disk = DISK.lock().unwrap_or_else(|p| p.into_inner());
    let (_, rows) = pinned_rows(&root)?;
    let (src_key, src_row) = rows.iter().find(|(k, _)| k == "224-16").ok_or("224-16")?;
    let world = GeneratedWorld::new(&json!({"test":"908 grass-input content identity (test-only)"}))?;
    let base = window_bytes(src_key, src_row)?;
    let input_label = content_label(&sha(&base.grass_input));
    let window = |key: &str, input: Arc<[u8]>, runtime: GrassRuntimePacket, label: Option<String>| -> Result<GeneratedWindow, Any> {
        Ok(GeneratedWindow { key: WindowKey::parse(key)?, bank: base.bank.clone(), foliage: base.foliage.clone(), grass_runtime: runtime,
            grass_input: input, source_wind: base.source_wind.clone(), grass_input_label: label,
            provenance: json!({"test-only":"bytes copied from 224-16","window":key}) })
    };
    let runtime = base.grass_runtime.bytes();
    let label_len = u32::from_le_bytes(runtime[8..12].try_into().unwrap()) as usize;
    let suffix: Arc<[u8]> = runtime[12 + label_len..].into();
    let runtime_c = relabel(suffix.clone(), &input_label)?;
    let (_, row_disk) = world.add_window(window(src_key, base.grass_input.clone(), base.grass_runtime.clone(), base.grass_input_label.clone())?)?;
    let (key_c, row_c) = world.add_window(window("-16-0", base.grass_input.clone(), runtime_c.clone(), None)?)?;
    assert_eq!(row_c["inputs"][3]["reference"]["path"], json!(input_label));
    let runtime_ref = &row_c["inputs"][2]["reference"];
    assert_eq!(parse_sha(runtime_ref["sha256"].as_str().unwrap())?, runtime_c.sha256());
    assert_eq!(runtime_ref["bytes"], json!(runtime_c.len()));
    let (count, stats) = (world.len(), world.content().stats()?);

    // In-memory refusals at production: nothing catalogued, nothing retained.
    let mut wrong = base.grass_input.to_vec();
    wrong[1000] ^= 0x5a;
    let refused = [
        ("wrong bytes", window("-32-0", wrong.into(), runtime_c.clone(), None)?),
        ("wrong size", window("-32-0", base.grass_input[..base.grass_input.len() - 1].into(), runtime_c.clone(), None)?),
        ("label names other content", {
            let other = content_label(&sha(&base.source_wind));
            window("-32-0", base.grass_input.clone(), relabel(suffix, &other)?, Some(other))?
        }),
    ];
    for (why, w) in refused {
        match world.add_window(w) {
            Err(e) => println!("908SS add refused ({why}): {e}"),
            Ok(_) => return Err(format!("{why}: mismatched grass input catalogued").into()),
        }
    }
    assert_eq!((world.len(), world.content().stats()?), (count, stats));

    // Forged rows (bypassing the catalogue) are refused by the validator itself.
    let pins = world.domain().stats()?.bytes;
    let v = world.validator();
    let mut content = world.content();
    let wind = &row_c["inputs"][4]["reference"];
    let mut forged = Vec::new();
    let mut r = row_c.clone();
    r["inputs"][3]["reference"]["bytes"] = json!(r["inputs"][3]["reference"]["bytes"].as_u64().unwrap() - 1);
    forged.push(("wrong size", r));
    let mut r = row_c.clone();
    r["inputs"][3]["reference"] = wind.clone();
    forged.push(("wrong bytes", r));
    let mut r = row_c.clone();
    r["inputs"][3]["reference"]["path"] = json!(content_label(&parse_sha(runtime_ref["sha256"].as_str().unwrap())?));
    forged.push(("label names other content", r));
    let mut r = row_c.clone();
    r["inputs"][3]["reference"]["path"] = json!("other-grass-input.d12");
    forged.push(("embedded label mismatch", r));
    let mut r = row_c.clone();
    r["inputs"][2]["reference"]["sha256"] = json!("0".repeat(64));
    forged.push(("runtime SHA mismatch", r));
    for (why, row) in forged {
        match v.validate(&mut content, &key_c, &row, None) {
            Err(e) => println!("908SS validate refused ({why}): {e}"),
            Ok(_) => return Err(format!("{why}: forged grass input validated").into()),
        }
    }
    assert_eq!(world.domain().stats()?.bytes, pins, "refusals retain no pins");

    let mut d = GeneratedDriver::start(&world, 2, limits())?;
    d.publish(1, vec![
        RequestedWindow { key: src_key.clone(), row: row_disk.into(), priority: Priority::Current },
        RequestedWindow { key: key_c.clone(), row: row_c.into(), priority: Priority::Current },
    ])?;
    let mut got = std::collections::BTreeMap::new();
    for _ in 0..2 {
        let (p, wall, _) = prepared(&mut d, Duration::from_secs(600))?;
        println!("908SS prepared {} in {:.0} ms", p.key(), ms(wall));
        got.insert(p.key().to_string(), prepared_fingerprint(&p)?);
    }
    assert_eq!(got[src_key.as_str()], got["-16-0"], "content-labelled window prepares the same inputs");
    let stats = world.content().segmented_stats()?;
    assert_eq!(stats.packets, 1);
    assert_eq!(stats.unique_suffixes, 1);
    assert_eq!(stats.materialized_bytes, 0);
    d.shutdown()?;
    Ok(())
}

/// b3ring S1b TEST-ONLY: a packet's ring slots 35/36 rewritten to 0-byte levels (the
/// resident form the producer writes when the ring stays on the GPU; copied pinned bytes).
fn strip_ring(packet: &[u8]) -> Result<(Arc<[u8]>, usize), Any> {
    let pattern = |slot: u32| -> Vec<u8> { [2u32, slot, 2, 2304, 2304, 1, 2].iter().flat_map(|w| w.to_le_bytes()).collect() };
    let pats = [pattern(35), pattern(36)];
    let mut out = Vec::with_capacity(packet.len());
    let (mut at, mut found) = (0usize, 0usize);
    while let Some(n) = packet[at..].windows(28).position(|w| w == &pats[0][..] || w == &pats[1][..]) {
        let h = at + n;
        out.extend_from_slice(&packet[at..h + 32]);
        let mut p = h + 32;
        for _ in 0..2 {
            let len = u64::from_le_bytes(packet[p..p + 8].try_into()?) as usize;
            out.extend_from_slice(&0u64.to_le_bytes());
            p += 8 + len;
        }
        at = p;
        found += 1;
    }
    out.extend_from_slice(&packet[at..]);
    Ok((out.into(), found))
}

/// b3ring S1b (CPU, TEST-ONLY copied bytes): a window whose bank/foliage ring slots are
/// resident (0-byte levels + `note_resident_ring`) admits and prepares; its slot 35/36 textures
/// declare 0 bytes with the ring identities as payload, every other texture is unchanged, and
/// the same 0-byte packets without the resident note are refused.
#[test]
#[ignore = "reads the pinned native-host owner rows outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn resident_ring_slots_test_only() -> Result<(), Any> {
    use d2r_map::generation::stream_source::note_resident_ring;
    let root = root();
    let _disk = DISK.lock().unwrap_or_else(|p| p.into_inner());
    let (_, rows) = pinned_rows(&root)?;
    let (key, row) = rows.iter().find(|(k, _)| k == "224-16").ok_or("224-16")?;
    let ids = [[0xA5u8; 32], [0x5Au8; 32]];
    let hexid = |b: &[u8; 32]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    // Declarations of every other texture use, in packet order.
    let other_textures = |p: &RendererPrepared| -> Result<Vec<Value>, Any> {
        let mut v = Vec::new();
        for i in 0..2 {
            let pk = p.packet(i)?;
            for m in std::iter::once(pk.terrain()).chain(pk.models().iter()) {
                for b in m.bindings() {
                    if !b.header().is_some_and(|h| h[1] == 35 || h[1] == 36) {
                        v.push(b.texture().declaration().clone());
                    }
                }
            }
        }
        Ok(v)
    };
    let ring_textures = |p: &RendererPrepared| -> Result<Vec<(u32, Value, usize, u64)>, Any> {
        let mut v = Vec::new();
        for i in 0..2 {
            let pk = p.packet(i)?;
            for m in std::iter::once(pk.terrain()).chain(pk.models().iter()) {
                for b in m.bindings() {
                    if let Some(h) = b.header().filter(|h| h[1] == 35 || h[1] == 36) {
                        let t = b.texture();
                        v.push((h[1], t.declaration().clone(), t.subresources().len(), t.subresources().iter().map(|s| s.len()).sum()));
                    }
                }
            }
        }
        Ok(v)
    };
    let mut d_ref = None;
    // Reference: the window as produced (uploaded ring levels).
    let world = GeneratedWorld::new(&json!({"test":"b3ring S1b reference (test-only)"}))?;
    let (gkey, grow) = world.add_window(window_bytes(key, row)?)?;
    let mut d = GeneratedDriver::start(&world, 1, limits())?;
    d.publish_ranked(1, vec![(RequestedWindow { key: gkey.clone(), row: grow.into(), priority: Priority::Current }, 0)])?;
    let (p, _, _) = prepared(&mut d, Duration::from_secs(600))?;
    let reference = ring_textures(&p)?;
    let reference_other = other_textures(&p)?;
    let fp_ref = prepared_fingerprint(&p)?;
    drop(p);
    d.shutdown()?;
    assert!(!reference.is_empty() && reference.iter().all(|r| r.3 > 0), "uploaded ring levels");
    d_ref.replace(fp_ref);

    // Same packets, ring levels stripped, no resident note: refused.
    let mut w = window_bytes(key, row)?;
    let (bank, nb) = strip_ring(&w.bank)?;
    let (foliage, nf) = strip_ring(&w.foliage)?;
    println!("S1b stripped ring uses: bank {nb}, foliage {nf}; bytes {} -> {}, {} -> {}", w.bank.len(), bank.len(), w.foliage.len(), foliage.len());
    assert!(nb > 0 && nf > 0);
    w.bank = bank.clone();
    w.foliage = foliage.clone();
    let refused = GeneratedWorld::new(&json!({"test":"b3ring S1b refusal (test-only)"}))?;
    match refused.add_window(w) {
        Err(e) => println!("S1b refused without the resident note: {e}"),
        Ok(_) => return Err("0-byte ring levels admitted without a resident ring".into()),
    }

    // With the note: admitted and prepared, ring textures resident, the rest unchanged.
    note_resident_ring(&bank, ids);
    note_resident_ring(&foliage, ids);
    let mut w = window_bytes(key, row)?;
    w.bank = bank;
    w.foliage = foliage;
    let world = GeneratedWorld::new(&json!({"test":"b3ring S1b resident (test-only)"}))?;
    let (gkey, grow) = world.add_window(w)?;
    let mut d = GeneratedDriver::start(&world, 1, limits())?;
    d.publish_ranked(1, vec![(RequestedWindow { key: gkey.clone(), row: grow.into(), priority: Priority::Current }, 0)])?;
    let (p, _, _) = prepared(&mut d, Duration::from_secs(600))?;
    let resident = ring_textures(&p)?;
    assert_eq!(other_textures(&p)?, reference_other, "every non-ring texture unchanged");
    assert_eq!(resident.len(), reference.len(), "same ring texture uses");
    for ((slot, decl, _, bytes), (rslot, rdecl, _, _)) in resident.iter().zip(&reference) {
        assert_eq!(slot, rslot);
        assert_eq!(*bytes, 0, "resident levels carry no bytes");
        assert_eq!(decl["bytes"], json!(0));
        assert_eq!(decl["payloadSHA256"], json!(hexid(&ids[(*slot - 35) as usize])));
        assert_eq!(decl["shape"], rdecl["shape"]);
    }
    // Every texture other than the ring slots is the reference's (first difference printed).
    let fp = prepared_fingerprint(&p)?;
    let differing = first_difference(&fp, d_ref.as_ref().ok_or("reference")?, "prepared".into());
    println!("S1b first fingerprint difference (expected inside a ring slot texture): {differing:?}");
    drop(p);
    d.shutdown()?;
    println!("S1b {} resident ring texture uses, payload = ring identities", resident.len());
    Ok(())
}
