use d2r_assets::source::{AssetBytes, AssetSource, ExtractedFolder};
use d2r_map::{authority::*, snapshot::Snapshot};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc, Barrier,
        atomic::{AtomicU64, Ordering},
    },
};
fn snap(bytes: &[u8]) -> Snapshot {
    let asset = AssetBytes::new("fixture/source", bytes.to_vec());
    Snapshot::admit(&asset, bytes.len() as u64, asset.sha256()).unwrap()
}
fn spec(snapshot: &Snapshot, width: u32, height: u32) -> AssetSpec {
    let payload: String = snapshot
        .sha256()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let shape = json!({"kind":2,"width":width,"height":height,"layers":1,"mips":1,"format":2,"resourceDimension":"texture2d","sampleCount":1,"sampleQuality":0,"resourceFlags":0,"viewDimension":"texture2d","componentMapping":"D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING","mostDetailedMip":0,"firstArraySlice":0,"arraySize":1,"planeSlice":0,"minLODClamp":0});
    let lengths = json!([snapshot.len()]);
    let identity = json!({"shape":shape,"lengths":lengths,"payloadSHA256":payload});
    let mut h = Sha256::new();
    h.update(b"d2rvs/texture-asset49/v1\0");
    h.update(serde_json::to_vec(&identity).unwrap());
    let id: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    let declaration: Value = json!({"id":id,"path":format!("assets/{}/{}.bin",&id[..2],id),"shape":shape,"lengths":lengths,"payloadSHA256":payload,"bytes":snapshot.len()});
    AssetSpec::from_declaration(&declaration).unwrap()
}
fn demand(content: u8) -> BTreeMap<String, [u8; 32]> {
    BTreeMap::from([("208-16".into(), [content; 32])])
}
static ID: AtomicU64 = AtomicU64::new(0);
fn root() -> PathBuf {
    let root = std::env::var_os("D2R_MAP_TEST_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!(
            "snapshots-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
    std::fs::create_dir_all(root.join("data")).unwrap();
    root
}
#[test]
fn expected_hash_is_required() {
    let a = AssetBytes::new("label", vec![1; 16]);
    assert!(Snapshot::admit(&a, 16, [0; 32]).is_err());
    assert!(Snapshot::admit(&a, 15, a.sha256()).is_err());
}

#[test]
fn pending_reservation_has_no_payload_and_drops_atomically() {
    let d = Domain::new();
    let store = SnapshotStore::new(d.clone()).unwrap();
    let bytes = snap(&[7; 16]);
    let declaration = spec(&bytes, 1, 1);
    let reserved = store.reserve(std::slice::from_ref(&declaration)).unwrap();
    assert_eq!(d.stats().unwrap().bytes, 16);
    assert!(reserved.cached(declaration.id()).unwrap().is_none());
    assert!(reserved.complete(&[]).is_err());
    assert_eq!(d.stats().unwrap().bytes, 0);
}

#[test]
fn closed_pending_reservation_cannot_become_owner() {
    let d = Domain::new();
    let store = SnapshotStore::new(d.clone()).unwrap();
    let bytes = snap(&[7; 16]);
    let declaration = spec(&bytes, 1, 1);
    let reserved = store.reserve(std::slice::from_ref(&declaration)).unwrap();
    d.close();
    assert!(reserved.complete(&[(declaration, bytes)]).is_err());
    assert_eq!(d.stats().unwrap().bytes, 0);
}

#[test]
fn concurrent_reservations_complete_to_same_allocation() {
    let d = Domain::new();
    let store = SnapshotStore::new(d.clone()).unwrap();
    let one = snap(&[7; 16]);
    let two = snap(&[7; 16]);
    let declaration = spec(&one, 1, 1);
    let r1 = store.reserve(std::slice::from_ref(&declaration)).unwrap();
    let r2 = store.reserve(std::slice::from_ref(&declaration)).unwrap();
    let other = declaration.clone();
    let worker = std::thread::spawn(move || r1.complete(&[(other, one)]).unwrap());
    let second = r2.complete(&[(declaration.clone(), two)]).unwrap();
    let first = worker.join().unwrap();
    assert!(
        first
            .snapshot(declaration.id())
            .unwrap()
            .same_allocation(second.snapshot(declaration.id()).unwrap())
    );
    assert_eq!(d.stats().unwrap().bytes, 16);
    drop(first);
    drop(second);
    assert_eq!(d.stats().unwrap().bytes, 0);
}
#[test]
fn admitted_snapshot_shares_assets_allocation() {
    let a = AssetBytes::new("label", vec![1; 16]);
    let s = Snapshot::admit(&a, 16, a.sha256()).unwrap();
    assert_eq!(s.bytes().as_ptr(), a.bytes().as_ptr());
}
#[test]
fn writable_arc_alias_cannot_change_snapshot() {
    let a = AssetBytes::new("label", vec![1; 16]);
    let s = Snapshot::admit(&a, 16, a.sha256()).unwrap();
    let mut alias = a.shared_bytes();
    Arc::make_mut(&mut alias)[0] = 9;
    assert_eq!(s.bytes()[0], 1);
}
#[test]
fn same_store_interns_equal_typed_asset() {
    let d = Domain::new();
    let store = SnapshotStore::new(d.clone()).unwrap();
    let a = snap(&[1; 16]);
    let b = snap(&[1; 16]);
    assert!(!a.same_allocation(&b));
    let spec = spec(&a, 1, 1);
    let p = store.admit(&[(spec.clone(), a.clone())]).unwrap();
    let q = store.admit(&[(spec.clone(), b)]).unwrap();
    assert!(
        p.snapshot(spec.id())
            .unwrap()
            .same_allocation(q.snapshot(spec.id()).unwrap())
    );
    assert_eq!(d.stats().unwrap().bytes, 16);
    drop(p);
    assert_eq!(d.stats().unwrap().bytes, 16);
    drop(q);
    assert_eq!(d.stats().unwrap().bytes, 0);
}
#[test]
fn distinct_store_counts_separately() {
    let d = Domain::new();
    let a = snap(&[1; 16]);
    let s = spec(&a, 1, 1);
    let p = SnapshotStore::new(d.clone())
        .unwrap()
        .admit(&[(s.clone(), a.clone())])
        .unwrap();
    let q = SnapshotStore::new(d.clone())
        .unwrap()
        .admit(&[(s, a)])
        .unwrap();
    assert_eq!(d.stats().unwrap().bytes, 32);
    drop((p, q));
    assert_eq!(d.stats().unwrap().bytes, 0);
}
#[test]
fn typed_payload_mismatch_rejects_without_reservation() {
    let d = Domain::new();
    let store = SnapshotStore::new(d.clone()).unwrap();
    let a = snap(&[1; 16]);
    let b = snap(&[2; 16]);
    assert!(store.admit(&[(spec(&a, 1, 1), b)]).is_err());
    assert_eq!(d.stats().unwrap().bytes, 0);
}
#[test]
fn duplicate_batch_rejects_without_partial_effect() {
    let d = Domain::new();
    let store = SnapshotStore::new(d.clone()).unwrap();
    let a = snap(&[1; 16]);
    let pair = (spec(&a, 1, 1), a);
    assert!(store.admit(&[pair.clone(), pair]).is_err());
    assert_eq!(d.stats().unwrap().bytes, 0);
}
#[test]
fn foreign_epoch_rejected_despite_identical_snapshot() {
    let d = Domain::new();
    let s = snap(b"source");
    let a = Authority::from_snapshots(d.clone(), s.sha256(), vec![s.clone()]).unwrap();
    let b = Authority::from_snapshots(d, s.sha256(), vec![s]).unwrap();
    b.publish(1, demand(1)).unwrap();
    let t = b.ticket("208-16").unwrap();
    assert_eq!(a.source().check_ticket(&t), Err(Error::ForeignEpoch));
    a.close();
    assert_eq!(a.source().check_ticket(&t), Err(Error::Revoked));
    assert!(b.source().check_ticket(&t).is_ok());
}
#[test]
fn snapshot_source_hash_mismatch_rejects() {
    assert!(Authority::from_snapshots(Domain::new(), [0; 32], vec![snap(b"source")]).is_err());
}
#[test]
fn source_close_retains_payload_until_last_renderer_pin() {
    let d = Domain::new();
    let s = snap(b"source");
    let a = Authority::from_snapshots(d.clone(), s.sha256(), vec![s.clone()]).unwrap();
    a.publish(1, demand(1)).unwrap();
    let payload = snap(&[1; 16]);
    let asset = spec(&payload, 1, 1);
    let pin = SnapshotStore::new(d.clone())
        .unwrap()
        .admit(&[(asset.clone(), payload)])
        .unwrap();
    let prepared =
        PreparedInputs::from_snapshots(a.source(), a.ticket("208-16").unwrap(), pin, vec![s])
            .unwrap();
    let renderer = prepared.pin().unwrap();
    a.close();
    assert!(prepared.snapshot_payload(asset.id()).is_err());
    drop(prepared);
    assert_eq!(d.stats().unwrap().bytes, 16);
    std::thread::spawn(move || drop(renderer)).join().unwrap();
    assert_eq!(d.stats().unwrap().bytes, 0);
}
#[test]
fn portable_owner_ignores_later_disk_mutation() {
    let root = root();
    let path = root.join("data/source.bin");
    std::fs::write(&path, vec![1; 65536]).unwrap();
    let expected: [u8; 32] = Sha256::digest(vec![1; 65536]).into();
    let mut source = ExtractedFolder::new(&root).unwrap();
    let asset = source.read("data/source.bin").unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let worker_barrier = barrier.clone();
    let worker = std::thread::spawn(move || {
        worker_barrier.wait();
        std::fs::write(path, vec![2; 65536]).unwrap();
    });
    barrier.wait();
    worker.join().unwrap();
    let admitted = Snapshot::admit(&asset, 65536, expected).unwrap();
    assert!(admitted.bytes().iter().all(|b| *b == 1));
    let changed = source.read("data/source.bin").unwrap();
    assert!(Snapshot::admit(&changed, 65536, expected).is_err());
}
#[test]
fn mixed_concurrent_acquisition_rejects_expected_reference() {
    let root = root();
    let path = root.join("data/source.bin");
    let original = vec![1; 1024 * 1024];
    std::fs::write(&path, &original).unwrap();
    let expected: [u8; 32] = Sha256::digest(&original).into();
    let barrier = Arc::new(Barrier::new(2));
    let worker_barrier = barrier.clone();
    let worker = std::thread::spawn(move || {
        use std::io::{Seek, SeekFrom, Write};
        let mut f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        f.write_all(&[9]).unwrap();
        f.flush().unwrap();
        worker_barrier.wait();
        f.seek(SeekFrom::Start(512 * 1024)).unwrap();
        f.write_all(&vec![2; 512 * 1024]).unwrap();
    });
    barrier.wait();
    let mut source = ExtractedFolder::new(root).unwrap();
    let acquired = source.read("data/source.bin").unwrap();
    worker.join().unwrap();
    assert!(Snapshot::admit(&acquired, 1024 * 1024, expected).is_err());
}
#[test]
fn snapshot_read_and_revocation_have_no_file_cursor() {
    let d = Domain::new();
    let s = snap(b"source");
    let a = Arc::new(Authority::from_snapshots(d, s.sha256(), vec![s]).unwrap());
    a.publish(1, demand(1)).unwrap();
    let t = a.ticket("208-16").unwrap();
    let capability = a.source();
    let barrier = Arc::new(Barrier::new(2));
    let wb = barrier.clone();
    let worker = std::thread::spawn(move || {
        wb.wait();
        wb.wait();
        capability.check_ticket(&t)
    });
    barrier.wait();
    a.publish(2, BTreeMap::new()).unwrap();
    barrier.wait();
    assert_eq!(worker.join().unwrap(), Err(Error::Revoked));
}
#[test]
fn full_budget_rejects_new_store_preserving_all_pins() {
    let bytes = vec![0; 256 * 1024 * 1024];
    let a = AssetBytes::new("large controlled fixture", bytes);
    let snapshot = Snapshot::admit(&a, a.bytes().len() as u64, a.sha256()).unwrap();
    let spec = spec(&snapshot, 4096, 4096);
    let d = Domain::new();
    let mut pins = Vec::new();
    for _ in 0..8 {
        pins.push(
            SnapshotStore::new(d.clone())
                .unwrap()
                .admit(&[(spec.clone(), snapshot.clone())])
                .unwrap(),
        );
    }
    assert_eq!(d.stats().unwrap().bytes, MAX_BYTES);
    let before = d.stats().unwrap();
    let ninth = SnapshotStore::new(d.clone()).unwrap();
    assert!(matches!(
        ninth.admit(&[(spec, snapshot)]),
        Err(Error::Budget)
    ));
    assert_eq!(d.stats().unwrap(), before);
    drop(pins);
    assert_eq!(d.stats().unwrap().bytes, 0);
}

#[cfg(windows)]
#[test]
fn physical_and_snapshot_pins_use_one_budget() {
    use d2r_map::lease::StoreLease;
    let root = root();
    let d = Domain::new();
    let memory = snap(&[1; 16]);
    let typed = spec(&memory, 1, 1);
    let physical_store = StoreLease::open(&root).unwrap();
    std::fs::create_dir_all(physical_store.asset_path(typed.id()).parent().unwrap()).unwrap();
    let physical = d.reserve(&physical_store, &[typed.clone()]).unwrap();
    let portable = SnapshotStore::new(d.clone())
        .unwrap()
        .admit(&[(typed, memory)])
        .unwrap();
    assert_eq!(d.stats().unwrap().bytes, 32);
    assert!(portable.same_domain(&d) && physical.same_domain(&d));
    drop(physical);
    assert_eq!(d.stats().unwrap().bytes, 16);
    drop(portable);
    assert_eq!(d.stats().unwrap().bytes, 0);
}
