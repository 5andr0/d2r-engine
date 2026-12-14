//! bank_template A5 CPU test: the two new D2GRASS1 container forms go through the stream source and
//! renderer preparation. Uses the pinned native-host17 bytes of window 224-16 only as produced
//! bytes (as bank_release; env `D2R_WINDOW_FIXTURE_ROOT`, outside git: the tests are ignored).
//! - t41 as R32Float (4 B/texel): prepared as DXGI 41 / `TextureFormat::R32Float`, holding the
//!   `.x` of every old RGBA32F texel; `legacy_grass_input` gives back the pinned bytes exactly;
//! - ring-resident t35/t36 (headers with 0 bytes): prepared as zero-length declarations with
//!   the ring extent; t10/t41 keep their texels.
//! - fp: `prepared_fingerprint` of the R32Float form equals that of the pinned RGBA32F form
//!   (t41 is fingerprinted as `(x, 0, 0, 0)`).
use d2r_map::{
    generation::{
        stream_source::{GeneratedDriver, GeneratedWindow, GeneratedWorld, WindowDriver, WindowKey, content_label, prepared_fingerprint, runtime_grass_input_label},
        window_packets::legacy_grass_input,
        window_producer::relabel_runtime_grass,
    },
    renderer_prep::{RendererPrepared, TextureFormat},
    streaming::Priority,
    streaming_runtime::{Event, Limits, RequestedWindow},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
type Any = Box<dyn std::error::Error>;
const OWNER: &str = "artifacts/blood-moor-endless151/service52/native-host17/actual02/owner.json";
const CONSTANT_BYTES: usize = 928 + 400 + 56336 + 64;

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
/// Produced bytes of the pinned row with `grass_input` replaced by `convert(pinned input)`; the
/// runtime grass is relabelled to the converted content.
fn window_bytes(row: &Value, convert: &dyn Fn(&[u8]) -> Vec<u8>) -> Result<(GeneratedWindow, Vec<u8>), Any> {
    let item = |role: &str| row["inputs"].as_array().unwrap().iter().find(|i| i["role"] == role).cloned().ok_or("role");
    let packet = |role: &str| -> Result<Arc<[u8]>, Any> { Ok(std::fs::read(item(role)?["provenance"]["sourcePacket"]["path"].as_str().ok_or("path")?)?.into()) };
    let original = |role: &str| -> Result<Arc<[u8]>, Any> { Ok(std::fs::read(item(role)?["reference"]["path"].as_str().ok_or("path")?)?.into()) };
    let pinned = original("grass-input")?;
    let input = convert(&pinned);
    let label = content_label(&Sha256::digest(&input).into());
    let grass_runtime = relabel_runtime_grass(&original("grass-runtime")?, &label)?;
    assert_eq!(runtime_grass_input_label(&grass_runtime)?, label);
    Ok((
        GeneratedWindow {
            key: WindowKey::parse("224-16")?,
            bank: packet("bank")?,
            foliage: packet("foliage")?,
            grass_input_label: Some(label),
            grass_runtime: grass_runtime.into(),
            grass_input: input.into(),
            source_wind: original("source-wind")?,
            provenance: json!({"test":"bank A5 container forms (pinned 224-16 bytes, converted grass input)"}),
        },
        pinned.to_vec(),
    ))
}
/// Rewrites each texture entry of a D2GRASS1 input with `f(slot, texels, data) -> new data`.
fn rewrite(b: &[u8], f: &dyn Fn(u32, u64, &[u8]) -> Vec<u8>) -> Vec<u8> {
    let u = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let mut at = 20 + CONSTANT_BYTES;
    assert_eq!(u(at), 4);
    at += 4;
    let mut out = b[..at].to_vec();
    for _ in 0..4 {
        let (slot, texels, n) = (u(at), u64::from(u(at + 4)) * u64::from(u(at + 8)) * u64::from(u(at + 12)), u(at + 20) as usize);
        let data = f(slot, texels, &b[at + 24..at + 24 + n]);
        out.extend_from_slice(&b[at..at + 20]);
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        at += 24 + n;
    }
    assert_eq!(at, b.len());
    out
}
fn t41_r32(b: &[u8]) -> Vec<u8> {
    rewrite(b, &|slot, texels, d| {
        if slot != 41 {
            return d.to_vec();
        }
        assert_eq!(d.len() as u64, texels * 16);
        assert!(d.chunks_exact(16).all(|c| c[4..] == [0; 12]), "pinned t41 carries only .x");
        d.chunks_exact(16).flat_map(|c| c[..4].to_vec()).collect()
    })
}
fn ring_resident(b: &[u8]) -> Vec<u8> {
    rewrite(&t41_r32(b), &|slot, _, d| if matches!(slot, 35 | 36) { Vec::new() } else { d.to_vec() })
}
fn prepared(d: &mut dyn WindowDriver, timeout: Duration) -> Result<RendererPrepared, Any> {
    let end = Instant::now() + timeout;
    loop {
        match d.poll()? {
            Some(Event::Prepared(h)) => return Ok(h.into_inputs()?),
            Some(Event::Failed { key, error }) => return Err(format!("{key} failed: {error}").into()),
            Some(Event::Stale { key }) => return Err(format!("{key} stale").into()),
            None if Instant::now() >= end => return Err("source worker result timeout".into()),
            None => std::thread::sleep(Duration::from_millis(2)),
        }
    }
}
/// The prepared window, its input and the pinned input; the world and driver stay alive (the
/// preparation's authority ends with them).
fn prepare(row: &Value, convert: &dyn Fn(&[u8]) -> Vec<u8>) -> Result<(RendererPrepared, Vec<u8>, Vec<u8>, GeneratedWorld, GeneratedDriver), Any> {
    let limits = Limits { windows: 8, completed: 8, total_row_bytes: 4 * 1024 * 1024, source_fact_cache_bytes: 32 * 1024 * 1024 };
    let world = GeneratedWorld::new(&json!({"test":"bank A5 forms"}))?;
    let (w, pinned) = window_bytes(row, convert)?;
    let input = w.grass_input.to_vec();
    let (key, row) = world.add_window(w)?;
    let mut d = GeneratedDriver::start(&world, 2, limits)?;
    d.publish(1, vec![RequestedWindow { key, row: row.into(), priority: Priority::Current }])?;
    let p = prepared(&mut d, Duration::from_secs(600))?;
    Ok((p, input, pinned, world, d))
}
fn texels(p: &RendererPrepared, slot: u32) -> Result<(TextureFormat, [u32; 2], Vec<u8>), Any> {
    let g = p.grass()?;
    let b = g.inputs().iter().find(|b| b.slot() == slot).ok_or("slot")?;
    let d = b.texture().descriptor();
    let mut out = Vec::new();
    for s in b.texture().subresources() {
        let mut v = vec![0u8; s.len() as usize];
        s.read_exact_at(0, &mut v)?;
        out.extend_from_slice(&v);
    }
    Ok((d.format, [d.width, d.height], out))
}

#[test]
#[ignore = "reads the pinned native-host owner rows outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn grass_container_forms_prepare() -> Result<(), Any> {
    let root = root();
    let row = row_224_16(&root)?;

    // t41 as R32Float.
    let (p, input, pinned, _world, d) = prepare(&row, &t41_r32)?;
    assert_eq!(legacy_grass_input(&input)?, pinned, "legacy form = pinned bytes");
    assert_eq!(pinned.len() - input.len(), 2304 * 2304 * 12);
    let (f, ext, t41) = texels(&p, 41)?;
    assert_eq!((f, ext, t41.len()), (TextureFormat::R32Float, [2304, 2304], 2304 * 2304 * 4));
    let (_, _, ring35) = texels(&p, 35)?;
    assert_eq!(ring35.len(), 2304 * 2304 * 16, "t35 keeps its RGBA32F texels in this form");
    println!("A5 t41 R32Float: grass input {} -> {} B", pinned.len(), input.len());

    // The pinned (RGBA32F t41) form prepares to the same fingerprint.
    let t = Instant::now();
    let (p0, _, _, _world0, d0) = prepare(&row, &|b: &[u8]| b.to_vec())?;
    assert_eq!(texels(&p0, 41)?.0, TextureFormat::Rgba32Float);
    let (f0, f1) = (prepared_fingerprint(&p0)?, prepared_fingerprint(&p)?);
    assert_eq!(f1["grass"]["input_textures"], f0["grass"]["input_textures"], "t41 fingerprinted in its RGBA32F form");
    assert_eq!(f1, f0, "R32Float form fingerprint = pinned form fingerprint");
    println!("fp: R32Float and pinned forms fingerprint equal ({:.1} s)", t.elapsed().as_secs_f64());
    drop(p0);
    d0.shutdown()?;

    // Ring-resident t35/t36 on top.
    let (p2, input2, _, _world2, d2) = prepare(&row, &ring_resident)?;
    for slot in [35, 36] {
        let (f, ext, t) = texels(&p2, slot)?;
        assert_eq!((ext, t.len()), ([2304, 2304], 0), "t{slot} ring-resident");
        assert_eq!(f, TextureFormat::Rgba8Unorm, "t{slot} declares the game's ring form");
    }
    assert_eq!(texels(&p2, 41)?.2, t41, "t41 unchanged by the ring form");
    assert_eq!(texels(&p2, 10)?.2, texels(&p, 10)?.2);
    println!("A5 ring-resident: grass input {} -> {} B", pinned.len(), input2.len());
    drop((p, p2));
    d.shutdown()?;
    d2.shutdown()?;
    Ok(())
}
