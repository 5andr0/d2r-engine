use super::*;
use d2r_assets::texture::read_texture;
use std::sync::atomic::AtomicUsize;

fn asset(path: &str, value: u8) -> AssetBytes {
    let mut bytes = vec![0; 48];
    for (offset, word) in [(0, 0x2845443cu32), (4, 31), (8, 1), (12, 1), (28, 1), (36, 4), (40, 4)] {
        bytes[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
    }
    bytes[44..].fill(value);
    AssetBytes::new(path, bytes)
}

fn payload(value: u8, reader: Option<Reopen>, release: bool) -> ActorTexturePayload {
    let loaded = LoadedTexture::decode("material slot".into(), &asset("original", value)).unwrap();
    ActorTexturePayload::with_policy(vec![loaded], reader, release)
}

#[test]
fn exact_snapshot_survives_publication_and_reopens_for_a_second_device() {
    let reads = Arc::new(AtomicUsize::new(0));
    let count = reads.clone();
    let set = payload(3, Some(Arc::new(move |path| {
        count.fetch_add(1, Ordering::Relaxed);
        Ok(asset(path, 3))
    })), true);
    let held = set.snapshot().unwrap();
    assert_eq!(set.retained_mip_bytes(), 4);
    set.release_after_publish();
    set.release_after_publish();
    assert_eq!(set.retained_mip_bytes(), 0);
    assert!(Arc::ptr_eq(&set.snapshot().unwrap(), &held));
    assert_eq!(&*held[0].1.mips[0].bytes, &[3; 4]);
    drop(held);
    let second = set.snapshot().unwrap();
    assert_eq!(second[0].0, "material slot");
    assert_eq!(&*second[0].1.mips[0].bytes, &[3; 4]);
    assert!(Arc::ptr_eq(&set.snapshot().unwrap(), &second));
    assert_eq!(reads.load(Ordering::Relaxed), 1);
    assert_eq!(set.metadata()[0].path, second[0].0);
    assert_eq!(set.metadata()[0].mip_count, 1);
    assert_eq!(set.retained_mip_bytes(), 0);
}

#[test]
fn rejects_missing_changed_and_wrong_path_then_retries() {
    let reads = AtomicUsize::new(0);
    let set = payload(1, Some(Arc::new(move |path| match reads.fetch_add(1, Ordering::Relaxed) {
        0 => Err(Error::Invalid("missing".into())),
        1 => Ok(asset(path, 2)),
        2 => Ok(asset("another path", 1)),
        _ => Ok(asset(path, 1)),
    })), true);
    set.release_after_publish();
    for _ in 0..3 {
        assert!(set.snapshot().is_err());
    }
    assert_eq!(&*set.snapshot().unwrap()[0].1.mips[0].bytes, &[1; 4]);
}

#[test]
fn independent_sources_resident_and_disabled_paths() {
    let borrowed = payload(1, None, true);
    let disabled = payload(2, Some(Arc::new(|_| panic!("disabled reopener called"))), false);
    assert_ne!(borrowed.id(), disabled.id());
    for (set, expected) in [(borrowed, 1), (disabled, 2)] {
        let first = set.snapshot().unwrap();
        set.release_after_publish();
        assert_eq!(set.retained_mip_bytes(), 4);
        let next = set.snapshot().unwrap();
        assert!(Arc::ptr_eq(&first, &next));
        assert_eq!(&*next[0].1.mips[0].bytes, &[expected; 4]);
    }
}

#[cfg(feature = "map-traversal")]
#[test]
#[ignore = "requires an arbitrated DX12 GPU"]
fn recreated_device_publishes_its_own_views() {
    use crate::{map_terrain::pollster_block, views_ahead::{AheadViews, for_device}};
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::DX12;
    let instance = wgpu::Instance::new(desc);
    let adapter = pollster_block(instance.request_adapter(&Default::default())).unwrap();
    println!("actor mip device recreation adapter {}", adapter.get_info().name);
    let reads = Arc::new(AtomicUsize::new(0));
    let count = reads.clone();
    let set = Arc::new(payload(5, Some(Arc::new(move |path| {
        count.fetch_add(1, Ordering::Relaxed);
        Ok(asset(path, 5))
    })), true));
    for expected_reads in 0..2 {
        let (device, queue) = pollster_block(adapter.request_device(&Default::default())).unwrap();
        assert!(for_device(&device).is_none());
        let owner = AheadViews::new(&device, &queue);
        let views = owner.get_or_upload("first bind", &set).unwrap();
        let cached = owner.get_or_upload("same payload on this device", &set).unwrap();
        assert_eq!(views[0].1, cached[0].1);
        assert_eq!(set.retained_mip_bytes(), 0);
        assert_eq!(reads.load(Ordering::Relaxed), expected_reads);
        drop(owner);
        assert!(for_device(&device).is_none());
    }
}

// perfb PF3: sets from loaders that declare no session (ReadSource/1151/1121, the camp reader) are
// released only after the background proof shows their originals byte-identical to the session's files.

fn proved(value: u8, reader: Reopen, proof: SessionProof, release: bool) -> ActorTexturePayload {
    let loaded = LoadedTexture::decode("material slot".into(), &asset("original", value)).unwrap();
    ActorTexturePayload::with_proof(vec![loaded], reader, release, proof)
}

fn wait_for(what: &str, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Queues a sentinel behind every earlier proof job and waits until the proof thread reached it.
fn drain_proofs() {
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let sentinel = proved(9, Arc::new(|_| panic!("sentinel reopened")), Arc::new(move |_, _| {
        let _ = tx.lock().unwrap().send(());
        false
    }), true);
    rx.recv_timeout(std::time::Duration::from_secs(20)).expect("proof thread drained");
    drop(sentinel);
}

fn counting_reader(value: u8, reads: &Arc<AtomicUsize>) -> Reopen {
    let count = reads.clone();
    Arc::new(move |path| {
        count.fetch_add(1, Ordering::Relaxed);
        Ok(asset(path, value))
    })
}

#[test]
fn proof_switch_parsing() {
    assert!(proof_switch(None));
    assert!(proof_switch(Some("1")));
    assert!(!proof_switch(Some("0")));
    assert!(!proof_switch(Some(" 0 ")));
}

#[test]
fn undeclared_source_releases_after_its_proof_in_either_order() {
    // Publication first: the proof thread retires the copy when the (gated) proof passes.
    let (gate, gate_rx) = mpsc::channel::<()>();
    let gate_rx = Mutex::new(gate_rx);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let reads = Arc::new(AtomicUsize::new(0));
    let expected = asset("original", 3);
    let set = proved(3, counting_reader(3, &reads), Arc::new(move |path, bytes| {
        gate_rx.lock().unwrap().recv().unwrap();
        log.lock().unwrap().push((path.to_owned(), AssetBytes::new(path, bytes.to_vec()).sha256()));
        true
    }), true);
    let held = set.snapshot().unwrap();
    set.release_after_publish();
    assert_eq!(set.retained_mip_bytes(), 4, "unproven sets stay resident at publication");
    gate.send(()).unwrap();
    wait_for("proof release", || set.retained_mip_bytes() == 0);
    assert_eq!(*seen.lock().unwrap(), vec![("original".to_owned(), expected.sha256())]);
    assert!(Arc::ptr_eq(&set.snapshot().unwrap(), &held), "an in-flight snapshot stays valid");
    drop(held);
    let reopened = set.snapshot().unwrap();
    assert_eq!(&*reopened[0].1.mips[0].bytes, &[3; 4]);
    assert_eq!(reopened[0].0, "material slot");
    assert_eq!(reads.load(Ordering::Relaxed), 1);

    // Proof first: the copy is retired at publication, not before.
    let reads = Arc::new(AtomicUsize::new(0));
    let early = proved(4, counting_reader(4, &reads), Arc::new(|_, _| true), true);
    wait_for("proof", || early.state.lock().unwrap().proven);
    assert_eq!(early.retained_mip_bytes(), 4, "a proof alone never retires an unpublished set");
    early.release_after_publish();
    assert_eq!(early.retained_mip_bytes(), 0);
    assert_eq!(&*early.snapshot().unwrap()[0].1.mips[0].bytes, &[4; 4]);
    assert_eq!(reads.load(Ordering::Relaxed), 1);
}

#[test]
fn mismatched_incomplete_or_disabled_proofs_keep_the_resident_copy() {
    let mismatched = proved(5, Arc::new(|_| panic!("mismatched set reopened")), Arc::new(|_, _| false), true);
    let resident = mismatched.snapshot().unwrap();
    mismatched.release_after_publish();
    drain_proofs();
    assert!(!mismatched.state.lock().unwrap().proven);
    assert_eq!(mismatched.retained_mip_bytes(), 4);
    assert!(Arc::ptr_eq(&mismatched.snapshot().unwrap(), &resident));

    // A transformed entry has no original file: the set is not eligible and no proof runs.
    let decoded = LoadedTexture::decode("material slot".into(), &asset("original", 6)).unwrap();
    let transformed = LoadedTexture::resident("transformed".into(), read_texture(asset("x", 6).bytes()).unwrap());
    let incomplete = ActorTexturePayload::with_proof(vec![decoded, transformed], Arc::new(|_| panic!("incomplete set reopened")), true, Arc::new(|_, _| panic!("incomplete set proved")));
    let disabled = proved(7, Arc::new(|_| panic!("disabled set reopened")), Arc::new(|_, _| panic!("disabled set proved")), false);
    for set in [&incomplete, &disabled] {
        set.release_after_publish();
        drain_proofs();
        assert_eq!(set.retained_mip_bytes(), set.metadata().iter().map(|i| i.bytes).sum::<usize>());
        assert!(set.snapshot().is_ok());
    }
}

#[test]
fn dropped_owner_skips_its_proof() {
    let (gate, gate_rx) = mpsc::channel::<()>();
    let gate_rx = Mutex::new(gate_rx);
    let blocker = proved(1, Arc::new(|path| Ok(asset(path, 1))), Arc::new(move |_, _| { gate_rx.lock().unwrap().recv().unwrap(); true }), true);
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let dropped = proved(2, Arc::new(|path| Ok(asset(path, 2))), Arc::new(move |_, _| { count.fetch_add(1, Ordering::Relaxed); true }), true);
    drop(dropped);
    gate.send(()).unwrap();
    drain_proofs();
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    drop(blocker);
}

#[cfg(feature = "map-traversal")]
#[test]
#[ignore = "requires an arbitrated DX12 GPU"]
fn recreated_device_reopens_a_proved_undeclared_set() {
    use crate::{map_terrain::pollster_block, views_ahead::{AheadViews, for_device}};
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::DX12;
    let instance = wgpu::Instance::new(desc);
    let adapter = pollster_block(instance.request_adapter(&Default::default())).unwrap();
    let reads = Arc::new(AtomicUsize::new(0));
    let set = Arc::new(proved(8, counting_reader(8, &reads), Arc::new(|_, _| true), true));
    for expected_reads in 0..2 {
        let (device, queue) = pollster_block(adapter.request_device(&Default::default())).unwrap();
        assert!(for_device(&device).is_none());
        let owner = AheadViews::new(&device, &queue);
        let views = owner.get_or_upload("first bind", &set).unwrap();
        let cached = owner.get_or_upload("same payload on this device", &set).unwrap();
        assert_eq!(views[0].1, cached[0].1);
        wait_for("proved release", || set.retained_mip_bytes() == 0);
        assert_eq!(reads.load(Ordering::Relaxed), expected_reads);
        drop(owner);
    }
    println!("PF3MIPPROOF recreated device: second device reopened the proved set with {} read(s)", reads.load(Ordering::Relaxed));
}

/// Installed-game control (`D2R_GAME_FILES`): real actor textures read like the undeclared adapters do, the original
/// mips after a release and reopen, and a tampered copy that must stay resident.
#[test]
#[ignore = "requires the installed game (D2R_GAME_FILES)"]
fn installed_undeclared_reader_proves_releases_and_reopens_exact_mips() {
    struct Undeclared(&'static GameFiles);
    impl AssetSource for Undeclared {
        fn read(&mut self, path: &str) -> d2r_assets::Result<AssetBytes> { Ok(AssetBytes::new(path, self.0.read(path)?)) }
    }
    struct Declared(&'static GameFiles);
    impl AssetSource for Declared {
        fn read(&mut self, path: &str) -> d2r_assets::Result<AssetBytes> { Ok(AssetBytes::new(path, self.0.read(path)?)) }
        fn game_files_session(&self) -> Option<&'static GameFiles> { Some(self.0) }
    }
    d2r_assets::gamefiles::require();
    let session = d2r_assets::gamefiles::active().unwrap();
    let mut paths: Vec<&str> = session.paths()
        .filter(|p| p.starts_with("data/hd/character/enemy/cow/") && p.ends_with(".texture")).collect();
    paths.sort();
    paths.truncate(6);
    assert!(!paths.is_empty(), "no installed cow textures");
    let mut src = Undeclared(session);
    let assets: Vec<AssetBytes> = paths.iter().map(|p| src.read(p).unwrap()).collect();
    let entries = |assets: &[AssetBytes]| -> Vec<LoadedTexture> {
        assets.iter().map(|a| LoadedTexture::decode(a.original_path().to_owned(), a).unwrap()).collect()
    };
    let started = std::time::Instant::now();
    let undeclared = Arc::new(ActorTexturePayload::from_source(entries(&assets), &src));
    let declared = ActorTexturePayload::from_source(entries(&assets), &Declared(session));
    let original = declared.snapshot().unwrap();
    let bytes = undeclared.retained_mip_bytes();
    assert!(bytes > 0);
    undeclared.release_after_publish();
    wait_for("installed proof release", || undeclared.retained_mip_bytes() == 0);
    let proof_ms = started.elapsed().as_secs_f64() * 1000.;
    let reopened = undeclared.snapshot().unwrap();
    assert_eq!(reopened.len(), original.len());
    for ((name, t), (oname, o)) in reopened.iter().zip(original.iter()) {
        assert_eq!(name, oname);
        assert_eq!((t.format, t.width, t.height, t.source_format, t.mips.len()), (o.format, o.width, o.height, o.source_format, o.mips.len()), "{name}");
        for (a, b) in t.mips.iter().zip(&o.mips) { assert_eq!(&*a.bytes, &*b.bytes, "{name}"); }
    }
    // Tampered control: the same file with its last byte changed still decodes, but its proof fails.
    let mut changed = assets[0].bytes().to_vec();
    *changed.last_mut().unwrap() ^= 0x5a;
    let tampered_asset = AssetBytes::new(paths[0], changed);
    let tampered = ActorTexturePayload::from_source(entries(std::slice::from_ref(&tampered_asset)), &src);
    tampered.release_after_publish();
    drain_proofs();
    assert_eq!(tampered.retained_mip_bytes(), tampered.metadata()[0].bytes, "a mismatched original must stay resident");
    let encoded: usize = assets.iter().map(|a| a.bytes().len()).sum();
    println!("PF3MIPPROOF installed: {} textures {:?}; mip bytes {bytes} released after proof (encoded {encoded} B; load + proof + release {proof_ms:.1} ms); the reopen equals the declared-session original in format, extent and every mip; the tampered copy stays resident", paths.len(), paths);
}

/// perfb order 11: a 64x64 BC1 chain of 7 levels with distinct bytes per level.
fn bc1_chain(path: &str) -> AssetBytes {
    let levels = 7usize;
    let sizes: Vec<usize> = (0..levels).map(|i| { let side = (64usize >> i).max(1); side.div_ceil(4) * side.div_ceil(4) * 8 }).collect();
    let table = 36 + levels * 8;
    let mut bytes = vec![0u8; table + sizes.iter().sum::<usize>()];
    for (offset, word) in [(0, 0x2845443cu32), (4, 57), (8, 64), (12, 64), (28, levels as u32)] {
        bytes[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
    }
    let mut at = table;
    for (i, &size) in sizes.iter().enumerate() {
        let entry = 36 + i * 8;
        bytes[entry..entry + 4].copy_from_slice(&(size as u32).to_le_bytes());
        bytes[entry + 4..entry + 8].copy_from_slice(&((at as i64 - (entry as i64 + 4)) as i32).to_le_bytes());
        for (k, b) in bytes[at..at + size].iter_mut().enumerate() { *b = (i * 31 + k) as u8; }
        at += size;
    }
    AssetBytes::new(path, bytes)
}

const CHAIN_PATH: &str = "data/hd/character/monsters/test/test_alb.texture";

#[test]
fn hollow_upper_levels_select_the_same_upload_at_every_tier() {
    let file = bc1_chain(CHAIN_PATH);
    let full = read_texture(file.bytes()).unwrap();
    let all: usize = full.mips.iter().map(|m| m.bytes.len()).sum();
    for quality in [TextureQuality::Low, TextureQuality::Medium, TextureQuality::High, TextureQuality::VeryHigh] {
        let hollow = decode_levels(CHAIN_PATH, file.bytes(), quality).unwrap();
        assert_eq!((hollow.width, hollow.height, hollow.mips.len()), (full.width, full.height, full.mips.len()));
        let (a, b) = (quality.image(CHAIN_PATH, &full), quality.image(CHAIN_PATH, &hollow));
        assert_eq!((a.width, a.height, a.mips.len(), a.format, a.source_format), (b.width, b.height, b.mips.len(), b.format, b.source_format));
        for (x, y) in a.mips.iter().zip(&b.mips) {
            assert_eq!((x.width, x.height, &*x.bytes), (y.width, y.height, &*y.bytes), "{quality:?}");
        }
        let first = quality.first_mip(CHAIN_PATH, 64, 64, 7, (4, 4));
        assert!(hollow.mips[..first].iter().all(|m| m.bytes.is_empty()));
        assert!(hollow.mips[first..].iter().all(|m| !m.bytes.is_empty()));
        let kept: usize = hollow.mips.iter().map(|m| m.bytes.len()).sum();
        if quality == TextureQuality::VeryHigh { assert_eq!(kept, all) } else { assert!(kept < all, "{quality:?}") }
    }
    assert_eq!(TextureQuality::Low.first_mip(CHAIN_PATH, 64, 64, 7, (4, 4)), 3);
    // Paths the original predicate excludes keep every level at every tier.
    let vfx = "data/hd/vfx/textures/test.texture";
    assert!(decode_levels(vfx, bc1_chain(vfx).bytes(), TextureQuality::Low).unwrap().mips.iter().all(|m| !m.bytes.is_empty()));
}

#[test]
fn hollow_payload_reports_kept_bytes_and_reopens_the_same_levels() {
    let file = bc1_chain(CHAIN_PATH);
    let loaded = LoadedTexture::decode_at(CHAIN_PATH.into(), &file, TextureQuality::Low).unwrap();
    // 64x64 BC1 at Low keeps 8x8 and below: 32 + 8 + 8 + 8 bytes of 2,744.
    assert_eq!(loaded.info.bytes, 56);
    let reader: Reopen = Arc::new(|path| Ok(bc1_chain(path)));
    let set = ActorTexturePayload::with_policy(vec![loaded], Some(reader), true);
    let held = set.snapshot().unwrap();
    assert_eq!(set.retained_mip_bytes(), 56);
    assert_eq!((set.metadata()[0].width, set.metadata()[0].mip_count), (64, 7));
    set.release_after_publish();
    let kept: Vec<Vec<u8>> = held[0].1.mips.iter().map(|m| m.bytes.to_vec()).collect();
    drop(held);
    let reopened = set.snapshot().unwrap();
    assert_eq!(reopened[0].1.mips.iter().map(|m| m.bytes.to_vec()).collect::<Vec<_>>(), kept);
    assert_eq!(reopened[0].0, CHAIN_PATH);
    let on_path = TextureQuality::Low.image(CHAIN_PATH, &reopened[0].1);
    assert_eq!((on_path.width, on_path.mips.len()), (8, 4));
    // The upload refuses a hollow level; only the tier's selection reaches it.
    #[cfg(feature = "map-shadow")]
    {
        assert!(crate::map_actor::actor_texture_descriptor(&reopened[0].1).is_err());
        assert!(crate::map_actor::actor_texture_descriptor(&on_path).is_ok());
    }
}
