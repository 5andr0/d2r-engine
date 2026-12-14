use d2r_map::{authority::*, grass, inputs};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Cursor;
fn declaration(bytes: u64, tag: u8) -> Value {
    let (w, h) = if bytes == 16 { (1, 1) } else { (4096, 4096) };
    let shape = json!({"kind":2,"width":w,"height":h,"layers":1,"mips":1,"format":2,"resourceDimension":"texture2d","sampleCount":1,"sampleQuality":0,"resourceFlags":0,"viewDimension":"texture2d","componentMapping":"D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING","mostDetailedMip":0,"firstArraySlice":0,"arraySize":1,"planeSlice":0,"minLODClamp":0});
    let payload = format!("{tag:02x}").repeat(32);
    let lengths = json!([bytes]);
    let identity = json!({"shape":shape,"lengths":lengths,"payloadSHA256":payload});
    let mut hash = Sha256::new();
    hash.update(b"d2rvs/texture-asset49/v1\0");
    hash.update(serde_json::to_vec(&identity).unwrap());
    let id: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    json!({"id":id,"path":format!("assets/{}/{}.bin",&id[..2],id),"shape":shape,"lengths":lengths,"payloadSHA256":payload,"bytes":bytes})
}
#[test]
fn exact_typed_prefix_and_view() {
    let v = declaration(16, 1);
    assert!(AssetSpec::from_declaration(&v).is_ok());
    let mut alias = v.clone();
    alias["shape"]["viewDimension"] = json!("texture2darray");
    assert!(AssetSpec::from_declaration(&alias).is_err());
}
#[test]
fn unsupported_format_rejects() {
    let mut v = declaration(16, 1);
    v["shape"]["format"] = json!(999);
    assert!(AssetSpec::from_declaration(&v).is_err());
}
#[test]
fn resource_flags_reject() {
    let mut v = declaration(16, 1);
    v["shape"]["resourceFlags"] = json!(1);
    assert!(AssetSpec::from_declaration(&v).is_err());
}
#[test]
fn path_escape_reject() {
    let mut v = declaration(16, 1);
    v["path"] = json!("../asset.bin");
    assert!(AssetSpec::from_declaration(&v).is_err());
}
#[test]
fn extra_fields_reject() {
    let mut v = declaration(16, 1);
    v["newflag"] = json!(true);
    assert!(AssetSpec::from_declaration(&v).is_err());
}
#[test]
fn subresource_footprint_reject() {
    let mut v = declaration(16, 1);
    v["lengths"] = json!([15]);
    assert!(AssetSpec::from_declaration(&v).is_err());
}
#[test]
fn invalid_hash_reject() {
    let mut v = declaration(16, 1);
    v["payloadSHA256"] = json!("00");
    assert!(AssetSpec::from_declaration(&v).is_err());
}
#[test]
fn packet_magic_and_truncation() {
    for n in 0..16 {
        assert!(inputs::composite(&mut Cursor::new(vec![0; n])).is_err());
        assert!(inputs::grass(&mut Cursor::new(vec![0; n])).is_err());
    }
}
#[test]
fn dephase_rejects_wrong_extent() {
    assert!(
        inputs::dephase_row(
            &mut Cursor::new(vec![0; 16]),
            [208, 16],
            0,
            &mut vec![0; 2304 * 16]
        )
        .is_err()
    );
}
#[test]
fn dephase_rejects_output_bounds() {
    assert!(inputs::dephase_row(&mut Cursor::new(vec![0; 16]), [208, 16], 2304, &mut []).is_err());
}
#[test]
fn malformed_biome_rejects() {
    assert!(grass::tables(&json!({}), [208, 16]).is_err());
    assert!(grass::tables(&json!([{"GrassDensity":"one"}]), [208, 16]).is_err());
}
#[test]
fn oversized_biome_rejects() {
    assert!(grass::tables(&Value::Array(vec![json!({}); 41]), [208, 16]).is_err());
}
#[test]
fn fractional_atlas_rejects() {
    assert!(grass::tables(&json!([{"GrassAtlas":{"x":0.5}}]), [208, 16]).is_err());
}

#[cfg(windows)]
mod physical {
    use super::*;
    use d2r_map::lease::*;
    use std::{
        collections::BTreeMap,
        path::PathBuf,
        sync::{
            Arc, Barrier,
            atomic::{AtomicU64, Ordering},
        },
    };
    static NEXT: AtomicU64 = AtomicU64::new(0);
    fn root() -> PathBuf {
        let base = std::env::var_os("D2R_MAP_TEST_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let p = base.join(format!(
            "map-controls-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }
    fn file(root: &std::path::Path) -> VerifiedFile {
        let p = root.join("source.bin");
        std::fs::write(&p, b"source test fixture").unwrap();
        VerifiedFile::open(&p, 19, Sha256::digest(b"source test fixture").into()).unwrap()
    }
    fn specs(root: &std::path::Path, decls: Vec<Value>) -> (StoreLease, Vec<AssetSpec>) {
        let specs: Vec<_> = decls
            .iter()
            .map(|v| AssetSpec::from_declaration(v).unwrap())
            .collect();
        let store = StoreLease::open(root).unwrap();
        for s in &specs {
            std::fs::create_dir_all(store.asset_path(s.id()).parent().unwrap()).unwrap();
        }
        (store, specs)
    }
    fn demands(content: u8) -> BTreeMap<String, [u8; 32]> {
        BTreeMap::from([("208-16".into(), [content; 32])])
    }
    #[test]
    fn old_owner_preserved_on_budget_reject() {
        let root = root();
        let (store, specs) = specs(
            &root,
            (0..9).map(|n| declaration(256 * 1024 * 1024, n)).collect(),
        );
        let d = Domain::new();
        let old = d.reserve(&store, &specs[..1]).unwrap();
        let stats = d.stats().unwrap();
        assert!(matches!(
            d.reserve(&store, &specs[1..]),
            Err(d2r_map::authority::Error::Budget)
        ));
        assert_eq!(d.stats().unwrap(), stats);
        drop(old);
        assert_eq!(d.stats().unwrap().bytes, 0);
    }
    #[test]
    fn duplicate_resources_fail_atomically() {
        let root = root();
        let (store, s) = specs(&root, vec![declaration(16, 1)]);
        let d = Domain::new();
        assert!(d.reserve(&store, &[s[0].clone(), s[0].clone()]).is_err());
        assert_eq!(d.stats().unwrap().bytes, 0);
    }
    #[test]
    fn last_clone_can_retire_on_other_thread() {
        let root = root();
        let (store, s) = specs(&root, vec![declaration(16, 1)]);
        let d = Domain::new();
        let pin = d.reserve(&store, &s).unwrap();
        let p = pin.clone();
        drop(pin);
        assert_eq!(d.stats().unwrap().bytes, 16);
        std::thread::spawn(move || drop(p)).join().unwrap();
        assert_eq!(d.stats().unwrap().bytes, 0);
    }
    #[test]
    fn closed_domain_keeps_pins_until_drop() {
        let root = root();
        let (store, s) = specs(&root, vec![declaration(16, 1)]);
        let d = Domain::new();
        let pin = d.reserve(&store, &s).unwrap();
        d.close();
        assert!(pin.check().is_err());
        assert_eq!(d.stats().unwrap().bytes, 16);
        drop(pin);
        assert_eq!(d.stats().unwrap().bytes, 0);
    }
    #[test]
    fn source_write_open_denied_until_last_lease() {
        let root = root();
        let f = file(&root);
        let clone = f.clone();
        let path = f.path().to_owned();
        drop(f);
        assert!(std::fs::OpenOptions::new().write(true).open(&path).is_err());
        drop(clone);
        assert!(std::fs::OpenOptions::new().write(true).open(path).is_ok());
    }
    #[test]
    fn wrong_sha_does_not_produce_lease() {
        let root = root();
        let f = file(&root);
        assert!(VerifiedFile::open(f.path(), f.len(), [0; 32]).is_err());
    }
    #[test]
    fn independent_read_cursors() {
        let root = root();
        let f = file(&root);
        let mut a = f.reader();
        let mut b = f.reader();
        use std::io::{Read, Seek, SeekFrom};
        a.seek(SeekFrom::Start(7)).unwrap();
        let mut tail = [0; 4];
        a.read_exact(&mut tail).unwrap();
        let mut head = [0; 6];
        b.read_exact(&mut head).unwrap();
        assert_eq!(&head, b"source");
        assert_eq!(&tail, b"test");
    }
    #[test]
    fn exact_epoch_negative_before_and_after_close() {
        let root = root();
        let f = file(&root);
        let d = Domain::new();
        let a = Authority::new(d.clone(), f.sha256(), vec![f.clone()]).unwrap();
        let b = Authority::new(d, f.sha256(), vec![f]).unwrap();
        b.publish(1, demands(1)).unwrap();
        let tb = b.ticket("208-16").unwrap();
        assert_eq!(
            a.source().check_ticket(&tb),
            Err(d2r_map::authority::Error::ForeignEpoch)
        );
        a.close();
        assert_eq!(
            a.source().check_ticket(&tb),
            Err(d2r_map::authority::Error::Revoked)
        );
        assert!(b.source().check_ticket(&tb).is_ok());
    }
    #[test]
    fn complete_snapshot_retains_and_revokes() {
        let root = root();
        let f = file(&root);
        let a = Authority::new(Domain::new(), f.sha256(), vec![f]).unwrap();
        a.publish(1, demands(1)).unwrap();
        let t = a.ticket("208-16").unwrap();
        a.publish(2, demands(1)).unwrap();
        assert_eq!(t.sequence(), 2);
        assert!(a.source().check_ticket(&t).is_ok());
        a.publish(3, BTreeMap::new()).unwrap();
        assert!(a.source().check_ticket(&t).is_err());
        assert!(a.claim(&t).is_err());
    }
    #[test]
    fn demand_revokes_while_worker_retains_source() {
        let root = root();
        let f = file(&root);
        let a = Arc::new(Authority::new(Domain::new(), f.sha256(), vec![f]).unwrap());
        a.publish(1, demands(1)).unwrap();
        let t = a.ticket("208-16").unwrap();
        let source = a.source();
        let barrier = Arc::new(Barrier::new(2));
        let worker_barrier = barrier.clone();
        let worker = std::thread::spawn(move || {
            worker_barrier.wait();
            worker_barrier.wait();
            source.check_ticket(&t)
        });
        barrier.wait();
        a.publish(2, BTreeMap::new()).unwrap();
        barrier.wait();
        assert!(worker.join().unwrap().is_err());
    }
    #[test]
    fn forged_prepared_missing_payload_rejected() {
        let root = root();
        let f = file(&root);
        let (store, s) = specs(&root, vec![declaration(16, 1)]);
        let d = Domain::new();
        let a = Authority::new(d.clone(), f.sha256(), vec![f.clone()]).unwrap();
        a.publish(1, demands(1)).unwrap();
        let pin = d.reserve(&store, &s).unwrap();
        assert!(
            PreparedInputs::new(a.source(), a.ticket("208-16").unwrap(), pin, vec![f]).is_err()
        );
        assert_eq!(d.stats().unwrap().bytes, 0);
    }
}
