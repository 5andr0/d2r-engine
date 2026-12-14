//! 908 end-to-end window producer: seed 151 -> windows 224-16, 272-32, 288-16 from
//! Rust upstream products only (layout, assembly, floors, stamps, ring packet, window
//! data). The only region-5 intermediate read by the producer is the retained
//! original terrain compute output (ring-X-Z/gpu/u4..u7, `RetainedRingFiles`,
//! served by packet SHA-256). Region-5 files are read here only as oracles.
//! Reads from the main repo (env `D2R_WINDOW_FIXTURE_ROOT`); skips if absent. CPU only.
use d2r_map::{
    authority::{Authority, Domain, SnapshotStore, parse_sha},
    cache,
    encoded::{LocalResolver, Reference, VerifiedWorld, WindowValidator},
    generation::{
        stamps,
        stream_source::{GeneratedDriver, GeneratedWorld, WindowDriver, WindowKey, content_label, prepared_fingerprint},
        terrain_cache::RingPacket,
        window_packets::{WindowScene, legacy_grass_input},
        window_producer::{EngineConfig, RetainedRingFiles, ProducerConfig, ProducerInputs, WindowEngine, WindowOutcome, WindowProducer, WindowState, relabel_runtime_grass},
        world::WorldConfig,
    },
    renderer_prep::RendererPrepared,
    streaming::Priority,
    streaming_runtime::{self as rt, Event, Limits, RequestedWindow},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

type Any = Box<dyn std::error::Error>;
const OWNER: &str = "artifacts/blood-moor-endless151/service52/native-host17/actual02/owner.json";

fn root() -> PathBuf {
    let r = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../..").into()));
    let need = ["artifacts/blood-moor-endless151/pipeline17/region-5/terrain/stream-manifest.json", OWNER, "artifacts/blood-moor-map-worker/region24/cache-packet.bin"];
    if let Some(p) = need.iter().find(|p| !r.join(p).exists()) {
        panic!("missing private input {p} under {}", r.display());
    }
    r
}
fn region(r: &Path) -> PathBuf {
    r.join("artifacts/blood-moor-endless151/pipeline17/region-5")
}
fn read(p: impl AsRef<Path>) -> Result<Value, Any> {
    let p = p.as_ref();
    Ok(serde_json::from_slice(&std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?)?)
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}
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
/// (working set, peak working set) bytes.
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
fn gb(b: usize) -> f64 {
    b as f64 / (1u64 << 30) as f64
}

/// Streams the packet against an oracle file: first differing byte and SHA-256.
fn compare_packet(packet: &RingPacket, oracle: &Path) -> (Option<u64>, String) {
    struct C {
        f: std::io::BufReader<std::fs::File>,
        pos: u64,
        diff: Option<u64>,
        h: Sha256,
        buf: Vec<u8>,
    }
    impl Write for C {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.h.update(b);
            self.buf.resize(b.len(), 0);
            let mut got = 0;
            while got < b.len() {
                let n = self.f.read(&mut self.buf[got..])?;
                if n == 0 {
                    break;
                }
                got += n;
            }
            if self.diff.is_none() {
                if let Some(i) = (0..b.len()).find(|&i| i >= got || self.buf[i] != b[i]) {
                    self.diff = Some(self.pos + i as u64);
                }
            }
            self.pos += b.len() as u64;
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let file = std::fs::File::open(oracle).unwrap();
    let len = file.metadata().unwrap().len();
    let mut c = C { f: std::io::BufReader::with_capacity(1 << 20, file), pos: 0, diff: None, h: Sha256::new(), buf: vec![] };
    packet.write_to(&mut c).unwrap();
    let diff = c.diff.or((c.pos != len).then_some(c.pos.min(len)));
    (diff, hex(&c.h.finalize()))
}

/// Region-5 oracle (path, sha, bytes) per role in stream-manifest order; windows not
/// in the manifest (288-16) are hashed from the region-5 files on disk.
fn oracle_roles(r: &Path, manifest: &Value, key: &str) -> Result<Vec<(String, String, u64)>, Any> {
    if let Some(files) = manifest["windows"][key]["files"].as_array() {
        return Ok(files
            .iter()
            .map(|f| (f["path"].as_str().unwrap().to_owned(), f["sha256"].as_str().unwrap().to_owned(), f["bytes"].as_u64().unwrap()))
            .collect());
    }
    let t = "artifacts/blood-moor-endless151/pipeline17/region-5/terrain";
    [
        format!("{t}/draw-{key}/packet.bin"),
        format!("{t}/foliage/draw-{key}/packet.bin"),
        format!("{t}/grass-height-{key}/runtime-grass.d12"),
        format!("{t}/grass-height-{key}/input.d12"),
        format!("{t}/grass-height-{key}/source-wind.d12"),
    ]
    .into_iter()
    .map(|p| {
        let b = std::fs::read(r.join(&p))?;
        Ok((p, hex(&Sha256::digest(&b)), b.len() as u64))
    })
    .collect()
}

fn limits() -> Limits {
    Limits { windows: 8, completed: 8, total_row_bytes: 4 * 1024 * 1024, source_fact_cache_bytes: 32 * 1024 * 1024 }
}
fn fresh(p: &Path, v: &Value) -> Result<(), Any> {
    std::fs::create_dir_all(p.parent().ok_or("parent")?)?;
    std::fs::OpenOptions::new().write(true).create_new(true).open(p)?.write_all(&serde_json::to_vec(v)?)?;
    Ok(())
}
fn reference(p: &Path) -> Result<Value, Any> {
    let b = std::fs::read(p)?;
    Ok(json!({"path":p.canonicalize()?,"bytes":b.len(),"sha256":format!("{:x}",Sha256::digest(&b))}))
}
fn prepared(d: &mut dyn WindowDriver, timeout: Duration) -> Result<(RendererPrepared, Duration), Any> {
    let end = Instant::now() + timeout;
    loop {
        if let Some(e) = d.poll()? {
            return match e {
                Event::Prepared(h) => {
                    let wall = h.preparation_wall();
                    Ok((h.into_inputs()?, wall))
                }
                Event::Failed { key, error } => Err(format!("{key} failed: {error}").into()),
                Event::Stale { key } => Err(format!("{key} stale").into()),
            };
        }
        if Instant::now() >= end {
            return Err("prepare timeout".into());
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}
/// Pinned-path fingerprints (viewer/827 recipe over an isolated fresh manifest copy)
/// for the given pinned keys.
fn pinned_fingerprints(r: &Path, keys: &[&str]) -> Result<Vec<(String, Value, f64)>, Any> {
    let owner = read(r.join(OWNER))?;
    let mut active = owner["active"].clone();
    let base = read(active["runtimeStorage"]["manifest"]["path"].as_str().ok_or("manifest")?)?;
    let mut rows: Vec<(String, Value)> = base["windows"].as_object().ok_or("rows")?.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    for k in ["272-16", "272-32"] {
        rows.push((k.into(), read(r.join(OWNER).parent().unwrap().join(format!("{k}-row.json")))?));
    }
    let out = std::env::temp_dir().join(format!("d2r-908-window-producer-{}-{}", std::process::id(), Instant::now().elapsed().as_nanos()));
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
    let mut fps = Vec::new();
    for (i, key) in keys.iter().enumerate() {
        let row = rows.iter().find(|(k, _)| k == key).ok_or("pinned row")?.1.clone();
        pinned.publish_ranked(i as u64 + 1, vec![(RequestedWindow { key: key.to_string(), row: row.into(), priority: Priority::Current }, 0)])?;
        let (p, wall) = prepared(pinned.as_mut(), Duration::from_secs(600))?;
        fps.push((key.to_string(), prepared_fingerprint(&p)?, ms(wall)));
    }
    pinned.shutdown()?;
    let _ = std::fs::remove_dir_all(&out);
    Ok(fps)
}

/// bank_template: the region-5 oracles were written by the producer rules of their time, so this
/// test runs the producer under those rules and stays a byte-exact regression check:
/// - model variation children omitted (variant later made `Original` the default; at
///   224-16 it adds 133 wall-variant draws);
/// - per-mesh part admission `D2R_PART_ADMISSION=mesh` (parts later made per-section the
///   default; it admits 60 of those 133);
/// - the folder catalogue (GameFiles inactive: the test never initialises it). The GameFiles
///   import keeps every topology group of a mesh name (33 more draws at 224-16, the folder rule
///   keeps the first per name) and gates slot-12 ORM by the original scalar block (3 more).
/// With all three, the 107 region-5 draws are byte-equal in every route. Evidence:
/// `wiki/Technical/Bank45 template and IBL globals.md` ("224-16 bank pin").
/// - no stride-20 foliage draws `D2R_FOLIAGE20=0` (parts de528d9d made them the default; the
///   region-5 reference predates them: 224/240/272-32 foliage gain appended raw20 draws and a
///   new draw count at header +24, the raw24 draws stay byte-equal).
/// - no HD special-tile preset draws: the region-5 assembly predates stone, which adds the
///   boulder03 draw to the 224-16 bank.
/// - zero foliage PS b4.x: the region-5 packet predates the bush opaque foliage threshold.
fn region5_rules() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        d2r_map::generation::window_producer::set_variation_choice(d2r_map::generation::window_producer::VariationChoice::Omit);
        // SAFETY: runs once, before any engine (and its worker threads) exists; the only
        // concurrent environment readers are std calls, which take std's environment lock.
        unsafe { std::env::set_var("D2R_PART_ADMISSION", "mesh") };
        // SAFETY: as above.
        unsafe { std::env::set_var("D2R_FOLIAGE20", "0") };
        // SAFETY: as above. Select the historical assembly and foliage packet rules.
        unsafe {
            std::env::set_var("D2R_SPECIAL_TILES", "0");
            std::env::set_var("D2R_FOLIAGE_OPAQUE", "0");
        }
        // bank_template A5: the region-5 grass inputs are the uploaded (window-origin) form; the
        // ring-resident default has no t35/t36 texels. SAFETY: as above.
        unsafe { std::env::set_var("D2R_GRASS_RING_RESIDENT", "0") };
    });
}

fn engine(r: &Path) -> Result<Arc<WindowEngine>, Any> {
    region5_rules();
    let compute = Arc::new(RetainedRingFiles::region5(r)?);
    eprintln!("terrain compute: Pipeline17RingFiles covering {:?}", compute.keys());
    let inputs = ProducerInputs::from_window_sources(r, WorldConfig::default(), compute)?;
    Ok(Arc::new(WindowEngine::new(inputs, EngineConfig::default())))
}

#[test]
#[ignore = "reads the retained region-5 capture, pinned owner and base packet outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn seed_windows_equal_region5_and_pinned_preparation() -> Result<(), Any> {
    // The from_window_sources stamp windows were made with the forward visit order.
    d2r_map::generation::stamp_order::pin_forward();
    let r = root();
    let started = Instant::now();
    let t = Instant::now();
    let engine = engine(&r)?;
    eprintln!("908WP inputs loaded in {:.0} ms; memory {:.2} GB", ms(t.elapsed()), gb(memory().0));

    // Piece identities (Rust layout generator) equal from_window_sources chunks.
    for i in 2..5i64 {
        let t = Instant::now();
        let p = engine.piece(i)?;
        let chunk = read(r.join(format!("artifacts/blood-moor-endless151/pipeline17/source-world/pieces/chunk-{i}.json")))?;
        assert_eq!(Some(p.record.layout_sha256.as_str()), chunk["layoutSHA256"].as_str(), "piece {i} layout identity");
        eprintln!(
            "908WP piece {i}: seed {} attempt {}, layout {:.1} ms, assembly {:.0} ms, floors {} records ({} unresolved) {:.1} ms, wall {:.0} ms",
            p.record.layout_seed, p.record.attempt, ms(p.record.layout_time), ms(p.record.assembly_time),
            p.floor_records, p.floor_unresolved, ms(p.floors_time), ms(t.elapsed())
        );
    }

    // Intermediate: the 288-16 BMTC1101 compute input is byte-equal to region-5.
    let key288 = WindowKey::parse("288-16")?;
    let t = Instant::now();
    let staged = engine.stage(key288)?.ok_or("288-16 outside")?;
    let stage_ms = ms(t.elapsed());
    let proof = read(region(&r).join("terrain/ring-288-16/proof.json"))?;
    let (diff, sha) = compare_packet(&staged.packet, &region(&r).join("terrain/ring-288-16/packet.bin"));
    assert_eq!(diff, None, "288-16 ring packet first differing byte");
    assert_eq!(sha, proof["packetSHA256"].as_str().unwrap());
    let used: Vec<u64> = stamps::used_ranks(&staged.stamp_block).iter().map(|&x| x as u64).collect();
    eprintln!(
        "908WP 288-16 ring packet byte-equal region-5 ({} B, SHA {}..), {} masks, neighbourhood pieces {:?}, {} local stamps used (ranks {:?}..), stage {:.0} ms",
        staged.packet.byte_len(), &sha[..16], staged.packet.masks.paths.len(),
        staged.neighbourhood.pieces.iter().map(|p| p.0).collect::<Vec<_>>(), used.len(), &used[..used.len().min(4)], stage_ms
    );
    drop(staged);

    // Neighbour-piece dependence near piece borders (informational, reported).
    for (x, z) in [(192i64, 16i64), (240, 16), (256, 16), (304, 16), (304, 32)] {
        let p = x.div_euclid(64);
        let own = engine.piece(p)?;
        let hood = engine.neighbourhood(p)?;
        let a = own.record.assembly.as_deref().unwrap();
        let alone = WindowScene::from_pieces(engine.inputs().window.catalog.clone(), &[a])?;
        let scene = hood.scene.as_ref().map_err(|e| e.clone())?;
        let (t1, t3) = (alone.terrain([x as i32, z as i32]), scene.terrain([x as i32, z as i32]));
        let same_terrain = t1.vertices == t3.vertices && t1.indices == t3.indices;
        let set1 = stamps::StampSet::from_pieces(&[a], [1024, 1024], engine.inputs().anchor, 0)?;
        let c1 = stamps::tile_counts(&set1.window_records([x, z]));
        let c3 = stamps::tile_counts(&hood.stamps.window_records([x, z]));
        eprintln!(
            "908WP border {x}-{z} (piece {p}): terrain own-piece-only {} tris vs neighbourhood {} tris -> {}; stamp tile counts {}",
            t1.indices.len() / 3, t3.indices.len() / 3, if same_terrain { "same" } else { "NEIGHBOUR CONTRIBUTES" },
            if c1 == c3 { "same" } else { "NEIGHBOUR CONTRIBUTES" }
        );
    }

    // Pieces p-2 / p+2 never contribute: five-piece scene/stamps vs the neighbourhood of 3.
    {
        let docs: Vec<Arc<_>> = (1..6i64).map(|i| engine.piece(i)).collect::<Result<_, _>>()?;
        let refs: Vec<&d2r_map::generation::assembled::AssembledPiece> = docs.iter().map(|p| p.record.assembly.as_deref().unwrap()).collect();
        let wide = WindowScene::from_pieces(engine.inputs().window.catalog.clone(), &refs)?;
        let wide_stamps = stamps::StampSet::from_pieces(&refs, [1024, 1024], engine.inputs().anchor, 0)?;
        let hood = engine.neighbourhood(3)?;
        let scene = hood.scene.as_ref().map_err(|e| e.clone())?;
        for x in (192..256).step_by(16) {
            for z in [0i64, 16, 32, 48] {
                let (a, b) = (wide.terrain([x as i32, z as i32]), scene.terrain([x as i32, z as i32]));
                assert!(a.vertices == b.vertices && a.indices == b.indices, "{x}-{z}: pieces 1..5 terrain != neighbourhood");
                let (sa, sb) = (wide_stamps.window_records([x, z]), hood.stamps.window_records([x, z]));
                assert_eq!(stamps::tile_counts(&sa), stamps::tile_counts(&sb), "{x}-{z} stamp tiles");
                let mask = |set: &stamps::StampSet, blk: &[u8]| -> Vec<String> {
                    stamps::used_ranks(blk).iter().map(|&r| set.stamps[r as usize].mask.clone()).collect()
                };
                assert_eq!(mask(&wide_stamps, &sa), mask(&hood.stamps, &sb), "{x}-{z} used stamp masks");
            }
        }
        eprintln!("908WP piece 3 windows (16): pieces 1..5 terrain + stamp tiles/masks == neighbourhood 2..4");
    }

    // Background producer: 2 threads, byte-budgeted LRU.
    let manifest = read(region(&r).join("terrain/stream-manifest.json"))?;
    let repo_text = r.to_string_lossy().replace('/', "\\");
    let producer = WindowProducer::start(engine.clone(), ProducerConfig { workers: 2, window_budget_bytes: 2 << 30 });
    let world = GeneratedWorld::new(&json!({"worldSeed":151,"producer":"908 window_producer test"}))?;
    let mut generated: Box<dyn WindowDriver> = Box::new(GeneratedDriver::start(&world, 1, limits())?);
    // D2R_WP_KEYS (comma list) overrides the windows checked (all must be pinned rows or 288-16).
    let env_keys: Option<Vec<String>> = std::env::var("D2R_WP_KEYS").ok().map(|v| v.split(',').map(str::to_owned).collect());
    let pinned_owned: Vec<String> = env_keys.clone().unwrap_or_else(|| vec!["224-16".into(), "272-32".into()]).into_iter().filter(|k| k != "288-16").collect();
    let pinned_keys: Vec<&str> = pinned_owned.iter().map(String::as_str).collect();
    let pinned = pinned_fingerprints(&r, &pinned_keys)?;
    eprintln!("908WP pinned fingerprints ready; memory {:.2} GB", gb(memory().0));

    let mut report = Vec::new();
    let mut seq = 0u64;
    let batches: Vec<Vec<String>> = match &env_keys { Some(k) => k.iter().map(|x| vec![x.clone()]).collect(), None => vec![vec!["224-16".into(), "272-32".into()], vec!["288-16".into()]] };
    for batch in batches {
        let keys: Vec<WindowKey> = batch.iter().map(|k| WindowKey::parse(k).unwrap()).collect();
        let t_batch = Instant::now();
        producer.demand(keys.clone());
        for key in keys {
            let k = key.to_string();
            let w = match producer.wait(key, Duration::from_secs(1200)) {
                WindowState::Ready(w) => w,
                WindowState::Failed(e) => return Err(format!("{k}: {e}").into()),
                WindowState::ComputeUnavailable(c) => return Err(format!("{k}: {}", c.reason).into()),
                WindowState::Outside => return Err(format!("{k}: outside").into()),
                WindowState::Pending => return Err(format!("{k}: timeout").into()),
            };
            let wall_since_demand = ms(t_batch.elapsed());
            let g = &w.window;
            // Runtime grass names its input by content.
            let input_sha: [u8; 32] = Sha256::digest(&g.grass_input).into();
            let label = content_label(&input_sha);
            assert_eq!(g.grass_runtime.input_label()?, label, "{k} runtime grass content label");
            let mut runtime = Vec::with_capacity(g.grass_runtime.len());
            for chunk in g.grass_runtime.chunks() {
                runtime.extend_from_slice(chunk);
            }
            assert_eq!(<[u8; 32]>::from(Sha256::digest(&runtime)), g.grass_runtime.sha256());
            let restored = relabel_runtime_grass(&runtime, &format!(
                "{repo_text}\\artifacts\\blood-moor-endless\\pipeline17\\region-5\\terrain\\grass-height-{k}\\input.d12"))?;
            let oracle = oracle_roles(&r, &manifest, &k)?;
            // bank_template A5: t41 is R32Float in the container; compare the from_window_sources form.
            let legacy_input = legacy_grass_input(&g.grass_input)?;
            let roles: [(&str, &[u8]); 5] = [("bank", &g.bank), ("foliage", &g.foliage), ("runtime-grass(pipeline17 label)", &restored),
                ("grass-input", &legacy_input), ("source-wind", &g.source_wind)];
            let mut equal = Vec::new();
            for ((role, bytes), (path, want, n)) in roles.iter().zip(&oracle) {
                let got = hex(&Sha256::digest(bytes));
                let ok = got == *want && bytes.len() as u64 == *n;
                if !ok {
                    let reference = std::fs::read(r.join(path))?;
                    let at = bytes.iter().zip(&reference).position(|(a, b)| a != b);
                    if let Ok(dir) = std::env::var("D2R_WP_DUMP") {
                        let _ = std::fs::write(Path::new(&dir).join(format!("{k}-{}.bin", role.split('(').next().unwrap_or(role))), bytes);
                    }
                    return Err(format!("{k} {role}: got {got} ({} B) want {want} ({n} B), first diff {at:?}", bytes.len()).into());
                }
                equal.push(*role);
            }
            // loadhash: the window packet is named by source identity (`tcpk-`), not by its SHA-256; the
            // from_window_sources reference compute still finds the packet by its real SHA-256 (proof.json packetSHA256).
            let proof = read(region(&r).join(format!("terrain/ring-{k}/proof.json")))?;
            let proof_sha = proof["packetSHA256"].as_str().unwrap();
            assert!(w.packet_sha256 == proof_sha || w.packet_sha256.starts_with("tcpk-"), "{k}: packet name {}", w.packet_sha256);
            // Bank draw receipts == from_window_sources preparation receipts (source, entity, part, world).
            let prep = region(&r).join(format!("terrain/draw-{k}/preparation.json"));
            if prep.exists() {
                let want = read(&prep)?["draws"].as_array().cloned().unwrap_or_default();
                let got = w.window.provenance["bankDraws"].as_array().cloned().unwrap_or_default();
                assert_eq!(got.len(), want.len(), "{k}: bank draw receipts count");
                let mut max_dw = 0f64;
                for (i, (g, e)) in got.iter().zip(&want).enumerate() {
                    for f in ["source", "entity", "part"] {
                        assert_eq!(g[f], e[f], "{k}: draw {i} {f}");
                    }
                    assert!(g["shadowMask"].is_u64(), "{k}: draw {i} shadowMask");
                    for a in 0..4 {
                        for b in 0..4 {
                            max_dw = max_dw.max((g["world"][a][b].as_f64().unwrap() - e["world"][a][b].as_f64().unwrap()).abs());
                        }
                    }
                }
                assert!(max_dw <= 1e-6, "{k}: draw world max diff {max_dw}");
                eprintln!("908WP {k}: {} bank draw receipts equal preparation.json (world max diff {max_dw:e})", got.len());
            }
            let (ws, peak) = memory();
            eprintln!(
                "908WP {k}: 5/5 roles byte-equal region-5 ({} B); packet {} B; timing ms: hood {:.0} floors {:.1} stamps {:.1} packet {:.0} serialize {:.0} compute {:.0} bank {:.0} foliage {:.0} grass {:.0} label {:.0} total {:.0} (wall since demand {:.0}); memory ws {:.2} GB peak {:.2} GB",
                w.bytes(), w.packet_bytes, ms(w.timing.neighbourhood), ms(w.timing.floors), ms(w.timing.stamps), ms(w.timing.packet),
                ms(w.timing.serialize), ms(w.timing.compute), ms(w.timing.bank), ms(w.timing.foliage), ms(w.timing.grass), ms(w.timing.label),
                ms(w.timing.total), wall_since_demand, gb(ws), gb(peak)
            );

            // Through the generated streamer source into RendererPrepared.
            let t = Instant::now();
            let (gkey, row) = world.add_window(w.generated())?;
            let add_ms = ms(t.elapsed());
            seq += 1;
            generated.publish_ranked(seq, vec![(RequestedWindow { key: gkey.clone(), row: row.into(), priority: Priority::Current }, 0)])?;
            let (prep, prep_wall) = prepared(generated.as_mut(), Duration::from_secs(600))?;
            assert_eq!(prep.key(), k);
            let fp = prepared_fingerprint(&prep)?;
            drop(prep);
            let pinned_equal = match pinned.iter().find(|(pk, _, _)| *pk == k) {
                Some((_, pfp, _)) => {
                    assert_eq!(&fp, pfp, "{k}: generated RendererPrepared fingerprint differs from the pinned path");
                    Some(true)
                }
                None => None,
            };
            eprintln!("908WP {k}: add_window {add_ms:.0} ms, generated prepare {:.0} ms, pinned fingerprint equal: {pinned_equal:?}", ms(prep_wall));
            assert!(world.remove_window(&k)?);
            producer.release(key);
            report.push(json!({"window":k,"rolesEqual":equal,"bytes":w.bytes(),"packetBytes":w.packet_bytes,"totalMs":ms(w.timing.total),
                "addMs":add_ms,"prepareMs":ms(prep_wall),"pinnedFingerprintEqual":pinned_equal,"wsGB":gb(ws),"peakGB":gb(peak)}));
        }
    }
    let stats = producer.stats();
    let (pieces, hoods, pe, he) = engine.residency();
    eprintln!(
        "908WP producer: produced {} evicted {} peak resident {:.2} GB; engine resident pieces {pieces:?} neighbourhoods {hoods:?} (evicted {pe}/{he})",
        stats.produced, stats.evicted, stats.peak_resident_bytes as f64 / (1u64 << 30) as f64
    );
    drop(producer);
    generated.shutdown()?;
    assert_eq!(world.content().stats()?, (0, 0));
    eprintln!("908WP RESULT {}", json!({"windows":report,"totalMs":ms(started.elapsed()),"peakWorkingSetGB":gb(memory().1)}));
    Ok(())
}

/// Producer and disk-seeded bridge equivalence independently of the bank and foliage packet formats.
#[test]
#[ignore = "reads the retained region-5 capture, pinned owner and base packet outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn generated_grass_matches_the_pinned_packet_and_disk_label() -> Result<(), Any> {
    use d2r_map::generation::stream_source::{GrassRuntimePacket, runtime_grass_input_label};
    d2r_map::generation::stamp_order::pin_forward();
    let r = root();
    let engine = engine(&r)?;
    for key in ["224-16", "272-32", "288-16"] {
        let WindowOutcome::Ready(generated) = engine.produce(WindowKey::parse(key)?)? else {
            return Err(format!("{key} produced no window").into());
        };
        let window = &generated.window;
        let path = region(&r).join(format!("terrain/grass-height-{key}/runtime-grass.d12"));
        let raw: Arc<[u8]> = std::fs::read(path)?.into();
        let label = runtime_grass_input_label(&raw)?;
        let disk = GrassRuntimePacket::from(raw.clone());
        assert_eq!(disk.input_label()?, label);
        assert_eq!(disk.len(), raw.len());
        assert!(std::ptr::eq(disk.bytes(), raw.as_ref()));

        let expected_label = content_label(&Sha256::digest(&window.grass_input).into());
        let expected = relabel_runtime_grass(&raw, &expected_label)?;
        let packet = &window.grass_runtime;
        assert_eq!(packet.input_label()?, expected_label);
        assert_eq!(packet.len(), expected.len());
        assert_eq!(packet.sha256(), <[u8; 32]>::from(Sha256::digest(&expected)));
        let mut offset = 0;
        for span in packet.chunks() {
            assert!(span == &expected[offset..offset + span.len()], "{key}: original grass bytes");
            offset += span.len();
        }
        assert_eq!(offset, expected.len());
        eprintln!("{key}: {} disk bytes with original label, {} generated bytes with verified content label", disk.len(), packet.len());
    }
    Ok(())
}

#[test]
#[ignore = "reads the retained region-5 capture, pinned owner and base packet outside git (D2R_WINDOW_FIXTURE_ROOT)"]
fn outside_and_unresolved_compute() -> Result<(), Any> {
    let r = root();
    let engine = engine(&r)?;
    for k in ["0-64", "-16--16", "32-80"] {
        assert!(matches!(engine.produce(WindowKey::parse(k)?)?, WindowOutcome::Outside(_)), "{k} outside");
    }
    // Negative X: piece -1 is generated; the compute stage is unavailable (not region-5).
    // The CPU stages may also stop on original inputs absent from the extraction roots.
    let key = WindowKey::parse("-16-16")?;
    let t = Instant::now();
    match engine.produce(key) {
        Ok(WindowOutcome::ComputeUnavailable(c)) => {
            assert_eq!(c.piece, -1);
            eprintln!("908WP -16-16: GPU stage skipped; CPU stages {:.0} ms, packet {} B {}..; {}; scene: {:?}", ms(t.elapsed()), c.packet_bytes, &c.packet_sha256[..16], c.reason, c.scene_error);
            // Determinism of the compute input across threads.
            let a = engine.stage(key)?.unwrap();
            let e2 = engine.clone();
            let b = std::thread::spawn(move || e2.stage(key).unwrap().unwrap()).join().unwrap();
            assert_eq!(a.packet.sha256_hex(), b.packet.sha256_hex());
        }
        Ok(WindowOutcome::Ready(_)) => return Err("-16-16 produced without an original compute output".into()),
        Ok(WindowOutcome::Outside(_)) => return Err("-16-16 outside".into()),
        Err(e) => {
            eprintln!("908WP -16-16: CPU stages stopped after {:.0} ms: {e}", ms(t.elapsed()));
            assert!(engine.piece(-1).is_ok(), "piece -1 generated");
        }
    }
    Ok(())
}
