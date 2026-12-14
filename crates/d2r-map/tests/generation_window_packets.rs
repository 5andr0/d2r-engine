//! 908 steps P/R (window packets) vs from_window_sources region-5 `terrain/stream-manifest.json`.
//! Reads original/derived data from the main repo at run time; skips if absent.
//! `D2R_WINDOW_KEYS=224-16,240-16` limits the windows (default: every manifest window).
use d2r_map::generation::window_packets::*;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{path::PathBuf, sync::Arc, time::Instant};

fn root() -> PathBuf {
    PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()))
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn first_difference(got: &[u8], want: &[u8]) -> Option<usize> {
    let n = got.len().min(want.len());
    let chunk = 1 << 16;
    let mut at = 0;
    while at < n {
        let e = (at + chunk).min(n);
        if got[at..e] != want[at..e] {
            return (at..e).find(|&i| got[i] != want[i]);
        }
        at = e;
    }
    (got.len() != want.len()).then_some(n)
}

fn describe_bmmp(b: &[u8], at: usize) -> String {
    let u = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as usize;
    let (nv, ni) = (u(16), u(20));
    let cb = 28;
    let geom = cb + 28 * 1536;
    let globals = geom + nv * 28 + ni * 4;
    if at < cb {
        format!("header +{at}")
    } else if at < geom {
        let r = at - cb;
        format!("root constants block {} row {} col {}", r / 1536, (r % 1536) / 16, (r % 16) / 4)
    } else if at < globals {
        format!("terrain geometry +{} (vertices {nv}, indices {ni})", at - geom)
    } else {
        format!("globals/draws +{}", at - globals)
    }
}

#[test]
#[ignore = "reads the retained region-5 world capture outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn region5_windows_byte_equal() {
    // The from_window_sources stamp windows were made with the forward visit order.
    d2r_map::generation::stamp_order::pin_forward();
    // The region-5 reference has no stride-20 foliage draws: parts de528d9d made them the
    // default (D2R_FOLIAGE20); with them 224/240/272-32 foliage gain appended raw20 draws and a
    // new draw count at header +24 while every raw24 draw stays byte-equal. Pin the reference rule.
    // SAFETY: set before any packet is built in this process; the flag is read once (OnceLock).
    unsafe { std::env::set_var("D2R_FOLIAGE20", "0") };
    // bank_template A5: the region-5 grass inputs are the uploaded (window-origin) form; the
    // ring-resident default has no t35/t36 texels. SAFETY: as above (read once, OnceLock).
    unsafe { std::env::set_var("D2R_GRASS_RING_RESIDENT", "0") };
    let r = root();
    let region = r.join("artifacts/blood-moor-endless151/pipeline17/region-5");
    let manifest_path = region.join("terrain/stream-manifest.json");
    assert!(!(!manifest_path.exists() || !r.join("artifacts/synchronous-water/pond19/base-packet.bin").exists()), "missing private input: pipeline17 region-5 inputs absent");
    let manifest: Value = serde_json::from_slice(&std::fs::read(&manifest_path).unwrap()).unwrap();
    let t = Instant::now();
    let inputs = WindowInputs::retained_region5(&r).unwrap();
    eprintln!("inputs loaded in {:?}", t.elapsed());
    let t = Instant::now();
    let assembly: Value = serde_json::from_slice(&std::fs::read(region.join("assembly.json")).unwrap()).unwrap();
    let scene = WindowScene::new(inputs.catalog.clone(), &[&assembly]).unwrap();
    eprintln!(
        "scene: {} placements, {} terrain surfaces in {:?}",
        scene.placements(),
        scene.terrain_surfaces(),
        t.elapsed()
    );
    let mut keys: Vec<String> = manifest["windows"].as_object().unwrap().keys().cloned().collect();
    keys.sort_by_key(|k| (k != "224-16", k.clone()));
    if let Ok(v) = std::env::var("D2R_WINDOW_KEYS") {
        keys = v.split(',').map(str::to_owned).collect();
    }
    let repo_text = r.to_string_lossy().replace('/', "\\");
    let mut failures = Vec::new();
    for k in &keys {
        let key: Vec<i32> = k.split('-').map(|s| s.parse().unwrap()).collect();
        let key = [key[0], key[1]];
        let t = Instant::now();
        let ring = RingOutputs::load(&retained_ring_dir(&r, key)).unwrap();
        let ring_load = t.elapsed();
        let t = Instant::now();
        let data = prepare_window(&inputs, &scene, key, &ring, &retained_grass_input_path(&repo_text, key)).unwrap();
        let total = t.elapsed();
        eprintln!(
            "window {k}: {} bytes in {:?} (ring load {:?}; terrain {:?} [{} tris], bank {:?} [{} draws, {} skipped, {} textures], foliage {:?} [{} draws, {} skipped, {} textures], grass {:?})",
            data.bytes(),
            total,
            ring_load,
            data.timing.terrain,
            data.terrain_triangles,
            data.timing.bank,
            data.bank_stats.draws,
            data.bank_stats.skipped,
            data.bank_stats.unique_textures,
            data.timing.foliage,
            data.foliage_stats.draws,
            data.foliage_stats.skipped,
            data.foliage_stats.unique_textures,
            data.timing.grass
        );
        // Windows prepared on disk but absent from this manifest compare against the files.
        let disk = || -> Vec<Value> {
            let t = "artifacts/blood-moor-endless151/pipeline17/region-5/terrain";
            [
                format!("{t}/draw-{k}/packet.bin"),
                format!("{t}/foliage/draw-{k}/packet.bin"),
                format!("{t}/grass-height-{k}/runtime-grass.d12"),
                format!("{t}/grass-height-{k}/input.d12"),
                format!("{t}/grass-height-{k}/source-wind.d12"),
            ]
            .into_iter()
            .map(|p| {
                let b = std::fs::read(r.join(&p)).unwrap();
                serde_json::json!({"path": p, "sha256": hex(&Sha256::digest(&b)), "bytes": b.len()})
            })
            .collect()
        };
        let files = match manifest["windows"][k.as_str()]["files"].as_array() {
            Some(f) => f.clone(),
            None => {
                eprintln!("  (not in manifest; comparing against region-5 files on disk)");
                disk()
            }
        };
        // bank_template A5: the grass input carries t41 as R32Float; compare its from_window_sources form.
        let legacy = legacy_grass_input(&data.grass_input).unwrap();
        for ((role, bytes), f) in data.roles().into_iter().zip(&files) {
            let bytes: &[u8] = if role == "grass-input" { &legacy } else { bytes };
            let want = f["sha256"].as_str().unwrap();
            let got = hex(&Sha256::digest(bytes));
            let ok = got == want && bytes.len() as u64 == f["bytes"].as_u64().unwrap();
            eprintln!("  {role:14} {:>10} B  {}", bytes.len(), if ok { "EQUAL" } else { "DIFF" });
            if !ok {
                let path = r.join(f["path"].as_str().unwrap());
                let reference = std::fs::read(&path).unwrap();
                let at = first_difference(bytes, &reference);
                let place = match (role, at) {
                    ("bank" | "foliage", Some(a)) if a < reference.len() => describe_bmmp(&reference, a),
                    _ => String::new(),
                };
                let diff = bytes.iter().zip(&reference).filter(|(a, b)| a != b).count();
                eprintln!(
                    "    got {} want {} (len {} vs {}); first diff {:?} {place}; {diff} differing bytes",
                    got,
                    want,
                    bytes.len(),
                    reference.len(),
                    at
                );
                failures.push(format!("{k} {role}"));
            }
        }
        drop(data);
        drop(ring);
    }
    let _ = Arc::strong_count(&inputs.catalog);
    assert!(failures.is_empty(), "window roles differ: {failures:?}");
}

#[test]
#[ignore = "reads the retained region-5 world capture outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn camera_fixture_matches_region5_constants() {
    let r = root();
    let p = r.join("artifacts/blood-moor-endless151/pipeline17/region-5/terrain/draw-224-16/packet.bin");
    assert!(p.exists(), "missing private input: {} absent", p.display());
    use std::io::Read;
    let mut head = vec![0u8; 28 + 28 * 1536];
    std::fs::File::open(&p).unwrap().read_exact(&mut head).unwrap();
    let cam = Camera::source_fixture();
    let cb = &head[28..];
    let rows = |at: usize, m: &[[f64; 4]; 4]| {
        (0..4).all(|i| (0..4).all(|j| cb[at + i * 16 + j * 4..at + i * 16 + j * 4 + 4] == (m[i][j] as f32).to_le_bytes()))
    };
    for stage in 0..2 {
        let blk = (stage * 14 + 3) * 1536;
        assert!(rows(blk + 5 * 16, &cam.view), "view stage {stage}");
        assert!(rows(blk + 9 * 16, &cam.inverse_view), "inverse view stage {stage}");
        assert!(rows(blk + 21 * 16, &cam.view_projection), "view@proj stage {stage}");
    }
    eprintln!("camera-dependent root-constant ranges:");
    for (o, n, what) in packet::CAMERA_DEPENDENT_CB {
        eprintln!("  packet offset {} len {n}: {what}", 28 + o);
    }
}

#[test]
fn shared_inputs_are_thread_safe() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<WindowInputs>();
    send_sync::<WindowScene>();
    send_sync::<RingOutputs>();
    send_sync::<WindowData>();
}
