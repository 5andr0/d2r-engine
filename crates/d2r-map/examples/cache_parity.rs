//! Local original-data CPU harness. Not a runtime scheduler or fixture generator.
use d2r_assets::source::AssetBytes;
use d2r_map::{
    authority::*,
    cache::{self, Action, Outcome, Stage},
    encoded::{self, LocalResolver, Reference, Resolver, VerifiedWorld, WindowValidator},
    snapshot::Snapshot,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};
type Any = Box<dyn std::error::Error>;
fn hex(b: impl AsRef<[u8]>) -> String {
    b.as_ref().iter().map(|x| format!("{x:02x}")).collect()
}
fn ref_of(path: &Path) -> Result<Value, Any> {
    let b = fs::read(path)?;
    Ok(json!({"path":path.canonicalize()?,"bytes":b.len(),"sha256":hex(Sha256::digest(b))}))
}
fn read(path: &Path) -> Result<Value, Any> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}
fn fresh(path: &Path, v: &Value) -> Result<(), Any> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?;
    }
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    f.write_all(&serde_json::to_vec(v)?)?;
    Ok(())
}
#[derive(Default)]
struct Inputs {
    cache: BTreeMap<String, Snapshot>,
    refs: BTreeMap<String, Reference>,
    reads: u64,
    bytes: u64,
    corrupt: Option<String>,
    on_resolve: Option<Box<dyn FnMut(&Reference)>>,
}
impl Resolver for Inputs {
    fn resolve(&mut self, r: &Reference) -> encoded::Result<Snapshot> {
        if let Some(h) = self.on_resolve.as_mut() {
            h(r);
        }
        if self.corrupt.as_deref() == Some(&r.path) {
            let a = AssetBytes::new("adversarial-resolver", vec![1u8; 8]);
            return Ok(Snapshot::admit(&a, 8, Sha256::digest(a.bytes()).into())?);
        }
        let key = format!("{}:{}:{}", r.path, r.sha256, r.bytes);
        if let Some(s) = self.cache.get(&key) {
            return Ok(s.clone());
        }
        let s = LocalResolver.resolve(r)?;
        self.reads += 1;
        self.bytes += r.bytes;
        self.refs.insert(key.clone(), r.clone());
        self.cache.insert(key, s.clone());
        Ok(s)
    }
}
fn check(out: &mut Vec<String>, ok: bool, name: &str) -> Result<(), Any> {
    if !ok {
        return Err(format!("FAIL {name}").into());
    }
    println!("PASS {name}");
    out.push(name.into());
    Ok(())
}
fn ready(o: Outcome) -> Result<cache::ReadyWindow, Any> {
    if let Outcome::Ready(r) = o {
        Ok(r)
    } else {
        Err("expected ready".into())
    }
}
fn clone_active(active: &Value, root: &Path) -> Result<Value, Any> {
    let mut a = active.clone();
    let b = read(Path::new(
        a["runtimeStorage"]["manifest"]["path"].as_str().unwrap(),
    ))?;
    let p = root.join("active/stream-manifest50.json");
    fresh(&p, &b)?;
    a["runtimeStorage"]["manifest"] = ref_of(&p)?;
    let mut t = read(Path::new(
        a["runtimeStorage"]["transaction"]["path"].as_str().unwrap(),
    ))?;
    t["files"]["manifest"] = a["runtimeStorage"]["manifest"].clone();
    let p = root.join("active/transaction50.json");
    fresh(&p, &t)?;
    a["runtimeStorage"]["transaction"] = ref_of(&p)?;
    Ok(a)
}
fn capacity_spec() -> Result<AssetSpec, Any> {
    let shape = json!({"kind":2,"width":4096,"height":2048,"layers":1,"mips":1,"format":2,"resourceDimension":"texture2d","sampleCount":1,"sampleQuality":0,"resourceFlags":0,"viewDimension":"texture2d","componentMapping":"D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING","mostDetailedMip":0,"firstArraySlice":0,"arraySize":1,"planeSlice":0,"minLODClamp":0});
    let lengths = json!([134217728]);
    let payload = "0".repeat(64);
    let identity = json!({"shape":shape,"lengths":lengths,"payloadSHA256":payload});
    let mut h = Sha256::new();
    h.update(b"d2rvs/texture-asset49/v1\0");
    h.update(serde_json::to_vec(&identity)?);
    let id = hex(h.finalize());
    Ok(AssetSpec::from_declaration(
        &json!({"id":id,"path":format!("assets/{}/{}.bin",&id[..2],id),"shape":shape,"lengths":lengths,"payloadSHA256":payload,"bytes":134217728}),
    )?)
}
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
fn run() -> Result<(), Any> {
    let args: Vec<_> = std::env::args_os().collect();
    if args.get(1).is_some_and(|s| s == "lock-probe") {
        let p = PathBuf::from(&args[2]);
        return if cache::WriterLock::acquire(&p).is_err() {
            Ok(())
        } else {
            Err("writer lock unexpectedly acquired".into())
        };
    }
    #[cfg(windows)]
    if args.get(1).is_some_and(|s| s == "byte-lock-probe") {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        #[repr(C)]
        struct Overlapped {
            internal: usize,
            internal_high: usize,
            offset: u32,
            offset_high: u32,
            event: *mut std::ffi::c_void,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn LockFileEx(
                h: *mut std::ffi::c_void,
                flags: u32,
                reserved: u32,
                low: u32,
                high: u32,
                o: *mut Overlapped,
            ) -> i32;
        }
        let f = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(3)
            .open(&args[2])?;
        let mut o = Overlapped {
            internal: 0,
            internal_high: 0,
            offset: 0,
            offset_high: 0,
            event: std::ptr::null_mut(),
        };
        return if unsafe { LockFileEx(f.as_raw_handle(), 3, 0, 1, 0, &mut o) } == 0 {
            Ok(())
        } else {
            Err("native17 byte-zero lock unexpectedly acquired".into())
        };
    }
    let input = PathBuf::from(args.get(1).ok_or("input owner.json")?);
    let output = PathBuf::from(args.get(2).ok_or("fresh output")?);
    if output.exists() {
        return Err("fresh output required".into());
    }
    fs::create_dir_all(&output)?;
    let output = output.canonicalize()?;
    let start = Instant::now();
    let original = read(&input)?;
    let mut active = original["active"].clone();
    // A new metadata-only storage identity. Original payloads/store stay read-only.
    let base_path = output.join("active/stream-manifest50.json");
    let base = read(Path::new(
        active["runtimeStorage"]["manifest"]["path"]
            .as_str()
            .ok_or("base path")?,
    ))?;
    fresh(&base_path, &base)?;
    let mut txn = read(Path::new(
        active["runtimeStorage"]["transaction"]["path"]
            .as_str()
            .ok_or("transaction path")?,
    ))?;
    active["runtimeStorage"]["manifest"] = ref_of(&base_path)?;
    txn["files"]["manifest"] = active["runtimeStorage"]["manifest"].clone();
    let txnpath = output.join("active/transaction50.json");
    fresh(&txnpath, &txn)?;
    active["runtimeStorage"]["transaction"] = ref_of(&txnpath)?;
    let original_ref = Reference::parse(&original["originalCatalog"])?;
    let mut inputs = Inputs::default();
    let world = VerifiedWorld::load(&mut inputs, &active, &original_ref)?;
    let domain = Domain::new();
    let store = SnapshotStore::new(domain.clone())?;
    let authority = Arc::new(Authority::from_snapshots(
        domain.clone(),
        parse_sha(active["logical"]["assemblySHA256"].as_str().unwrap())?,
        world.facts(),
    )?);
    let storepath = PathBuf::from(
        base["windows"]
            .as_object()
            .unwrap()
            .values()
            .next()
            .unwrap()["inputs"][0]["storeRoot"]
            .as_str()
            .unwrap(),
    );
    let validator = WindowValidator::new(
        authority.source(),
        store.clone(),
        storepath.clone(),
        PathBuf::from(original["inputRoot"].as_str().unwrap()),
        world.clone(),
    )?;
    let config = || cache::Config {
        directory: output.clone(),
        active: active.clone(),
        active_revision: 9,
        world_seed: 151,
    };
    fresh(
        &output.join("input.json"),
        &json!({"sourceOwner":ref_of(&input)?,"active":active,"originalCatalog":original_ref,"storeRoot":storepath,"schema":"rust-map-cache192-cpu/v1"}),
    )?;
    let mut checks = Vec::new();
    let owners = validator.pin_base(&mut inputs)?;
    check(
        &mut checks,
        owners.len() == 6 && domain.stats()?.bytes == 1_542_637_856,
        "six actual base graphs share original typed asset budget",
    )?;
    let wrong_store = WindowValidator::new(
        authority.source(),
        SnapshotStore::new(domain.clone())?,
        storepath.clone(),
        PathBuf::from(original["inputRoot"].as_str().unwrap()),
        world.clone(),
    )?;
    check(
        &mut checks,
        cache::CacheJournal::open(
            config(),
            authority.clone(),
            wrong_store,
            owners.clone(),
            true,
        )
        .is_err(),
        "baseline ownership cannot transfer to a different Store incarnation",
    )?;
    let mut journal = cache::CacheJournal::open(
        config(),
        authority.clone(),
        validator.clone(),
        owners.clone(),
        true,
    )?;
    for p in [
        output.join("journal/writer52.lock"),
        output.join("active/catalog-writer50.lock"),
    ] {
        let status = std::process::Command::new(std::env::current_exe()?)
            .arg("lock-probe")
            .arg(p)
            .status()?;
        check(
            &mut checks,
            status.success(),
            "separate process writer exclusion",
        )?;
    }
    #[cfg(windows)]
    for p in [
        output.join("journal/writer52.lock"),
        output.join("active/catalog-writer50.lock"),
    ] {
        let status = std::process::Command::new(std::env::current_exe()?)
            .arg("byte-lock-probe")
            .arg(p)
            .status()?;
        check(
            &mut checks,
            status.success(),
            "retained native byte-zero lock protocol excluded",
        )?;
    }
    let row = read(&input.parent().unwrap().join("272-16-row.json"))?;
    let row32 = read(&input.parent().unwrap().join("272-32-row.json"))?;
    let content = validator.demand_content("272-16", &row)?;
    authority.publish(1, BTreeMap::from([("272-16".into(), content)]))?;
    let ticket = authority.ticket("272-16")?;
    let before = inputs.reads;
    let prep_start = Instant::now();
    let first = ready(
        journal.append(&mut inputs, "272-16", &row, &ticket, &mut |_| {
            Action::Continue
        })?,
    )?;
    let first_seconds = prep_start.elapsed().as_secs_f64();
    check(
        &mut checks,
        first.catalog_sequence() == 1 && first.for_demand(&ticket).is_ok(),
        "actual five-role intent append ACK yields typed ready",
    )?;
    check(
        &mut checks,
        journal.state()["catalogs"][active["runtimeStorage"]["manifest"]["sha256"]
            .as_str()
            .unwrap()]["pending"]
            .is_null(),
        "ACK clears exact durable pending",
    )?;
    let mut reconstruction = Vec::new();
    for i in 0..2 {
        let packet = first.graph()?.packet(i)?;
        let mut h = Sha256::new();
        let mut at = 0;
        let mut b = vec![0; 1024 * 1024];
        while at < packet.len() {
            let n = b.len().min((packet.len() - at) as usize);
            packet.read_exact_at(at, &mut b[..n])?;
            h.update(&b[..n]);
            at += n as u64;
        }
        let s: [u8; 32] = h.finalize().into();
        check(
            &mut checks,
            s == packet.logical_sha256(),
            "independent streamed full logical reconstruction",
        )?;
        reconstruction.push(json!({"role":i,"bytes":at,"sha256":hex(s)}));
    }
    let read_after_first = inputs.reads;
    let writes = journal.metrics().writes;
    let repeat = ready(
        journal.append(&mut inputs, "272-16", &row, &ticket, &mut |_| {
            Action::Continue
        })?,
    )?;
    check(
        &mut checks,
        inputs.reads == read_after_first
            && journal.metrics().writes == writes
            && repeat.catalog_sequence() == 1,
        "unchanged verified source reuse and no double ACK",
    )?;
    drop(repeat);
    check(
        &mut checks,
        matches!(
            journal.recover(&mut inputs, &mut |_| Action::Continue)?,
            Outcome::NoPending
        ),
        "no pending recovery is idempotent",
    )?;
    authority.publish(2, BTreeMap::new())?;
    check(
        &mut checks,
        first.for_demand(&ticket).is_err() && first.check().is_ok(),
        "removed demand revokes use but retains immutable disk fact",
    )?;
    let mut bad = row32.clone();
    bad["inputs"].as_array_mut().unwrap().pop();
    check(
        &mut checks,
        validator
            .validate(&mut inputs, "272-32", &bad, None)
            .is_err(),
        "missing fifth role cannot become prepared",
    )?;
    bad = row32.clone();
    bad["provenance"]["legacyRowSHA256"] = json!("0".repeat(64));
    check(
        &mut checks,
        validator
            .validate(&mut inputs, "272-32", &bad, None)
            .is_err(),
        "rebound original row rejected",
    )?;
    for which in [
        "shape",
        "header",
        "span",
        "escape",
        "logical",
        "duplicate-role",
    ] {
        let mut bad = row32.clone();
        let mut packet = read(Path::new(
            bad["inputs"][0]["reference"]["path"].as_str().unwrap(),
        ))?;
        match which {
            "shape" => {
                let id = packet["assets"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .next()
                    .unwrap()
                    .clone();
                packet["assets"][&id]["shape"]["resourceFlags"] = json!(4);
            }
            "header" => packet["textureUses"][0]["header"][1] = json!(63),
            "span" => packet["spans"][0]["length"] = json!(1),
            "escape" => packet["thin"]["path"] = json!("../escape.bin"),
            "logical" => packet["legacy"]["sha256"] = json!("0".repeat(64)),
            _ => bad["inputs"][1]["role"] = json!("bank"),
        }
        let p = output.join(format!("adversaries/{which}.json"));
        fresh(&p, &packet)?;
        bad["inputs"][0]["reference"] = ref_of(&p)?;
        let before = domain.stats()?.bytes;
        check(
            &mut checks,
            validator
                .validate(&mut inputs, "272-32", &bad, None)
                .is_err()
                && domain.stats()?.bytes == before,
            &format!("actual graph adversary {which} rejects without losing pins"),
        )?;
    }
    let other = Authority::from_snapshots(
        domain.clone(),
        parse_sha(active["logical"]["assemblySHA256"].as_str().unwrap())?,
        world.facts(),
    )?;
    other.publish(1, BTreeMap::from([("272-16".into(), content)]))?;
    check(
        &mut checks,
        validator
            .validate(&mut inputs, "272-16", &row, Some(&other.ticket("272-16")?))
            .is_err(),
        "same Domain identity content foreign live source epoch rejects",
    )?;
    other.close();
    let mut altered = active.clone();
    altered["logical"]["pieces"][0]["worldOrigin"][0] = json!(1);
    check(
        &mut checks,
        VerifiedWorld::load(&mut inputs, &altered, &original_ref).is_err(),
        "source topology provenance mismatch rejects",
    )?;
    let key = "272-32";
    let content32 = validator.demand_content(key, &row32)?;
    authority.publish(3, BTreeMap::from([(key.into(), content32)]))?;
    let t32 = authority.ticket(key)?;
    let snapshot = journal.state().clone();
    let a = authority.clone();
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let worker_barrier = barrier.clone();
    let worker = std::thread::spawn(move || {
        worker_barrier.wait();
        a.publish(4, BTreeMap::new()).unwrap();
        worker_barrier.wait();
    });
    let mut once = false;
    inputs.on_resolve = Some(Box::new(move |_| {
        if !once {
            once = true;
            barrier.wait();
            barrier.wait();
        }
    }));
    check(
        &mut checks,
        journal
            .append(&mut inputs, key, &row32, &t32, &mut |_| Action::Continue)
            .is_err()
            && journal.state() == &snapshot,
        "complete demand publication proceeds during blocked resolver and cancels pre-intent",
    )?;
    worker.join().map_err(|_| "publication worker panic")?;
    inputs.on_resolve = None;
    authority.publish(5, BTreeMap::from([(key.into(), content32)]))?;
    let t32 = authority.ticket(key)?;
    let a = authority.clone();
    check(
        &mut checks,
        journal
            .append(&mut inputs, key, &row32, &t32, &mut |stage| {
                if stage == Stage::BeforeClaim {
                    a.publish(6, BTreeMap::new()).unwrap();
                }
                Action::Continue
            })
            .is_err()
            && journal.state() == &snapshot,
        "cancel before commit claim preserves journal and old owners",
    )?;
    authority.publish(7, BTreeMap::from([(key.into(), content32)]))?;
    let t32 = authority.ticket(key)?;
    let a = authority.clone();
    let outcome = journal.append(&mut inputs, key, &row32, &t32, &mut |stage| {
        if stage == Stage::AfterIntent {
            a.publish(8, BTreeMap::new()).unwrap();
        }
        Action::Continue
    })?;
    check(
        &mut checks,
        matches!(outcome, Outcome::AppliedStale),
        "cancel after durable intent leaves reconcilable fact without admission",
    )?;
    let pending = journal.state().clone();
    drop(journal);
    authority.close();
    check(
        &mut checks,
        first.check().is_err() && domain.stats()?.bytes > 0,
        "revoked epoch cannot use old ready while retained pins remain",
    )?;
    let next = Arc::new(Authority::from_snapshots(
        domain.clone(),
        parse_sha(active["logical"]["assemblySHA256"].as_str().unwrap())?,
        world.facts(),
    )?);
    let nextv = WindowValidator::new(
        next.source(),
        store.clone(),
        storepath.clone(),
        PathBuf::from(original["inputRoot"].as_str().unwrap()),
        world.clone(),
    )?;
    let mut journal =
        cache::CacheJournal::open(config(), next.clone(), nextv.clone(), owners.clone(), false)?;
    check(
        &mut checks,
        journal.state() == &pending,
        "reopen exact pending with new producer and withdrawn demand",
    )?;
    inputs.corrupt = Some(
        row32["inputs"][4]["reference"]["path"]
            .as_str()
            .unwrap()
            .into(),
    );
    check(
        &mut checks,
        journal
            .recover(&mut inputs, &mut |_| Action::Continue)
            .is_err()
            && journal.state() == &pending,
        "recovery validates source bytes before ACK and preserves pending",
    )?;
    inputs.corrupt = None;
    check(
        &mut checks,
        journal
            .recover(&mut inputs, &mut |_| Action::Continue)
            .is_err(),
        "repair alone does not hot-loop rejected pending",
    )?;
    drop(journal);
    let mut journal =
        cache::CacheJournal::open(config(), next.clone(), nextv.clone(), owners.clone(), false)?;
    let recovered = ready(journal.recover(&mut inputs, &mut |_| Action::Continue)?)?;
    check(
        &mut checks,
        recovered.catalog_sequence() == 2 && recovered.check().is_ok() && next.ticket(key).is_err(),
        "recovery finishes disk readiness without creating a demand or membership",
    )?;
    check(
        &mut checks,
        recovered.for_demand(&t32).is_err(),
        "same identity foreign epoch ticket rejected",
    )?;
    let metrics = journal.metrics();
    drop(journal);
    drop(recovered);
    drop(first);
    next.close();
    authority.close();
    // Retain six original owners while controlled interrupted writers reopen in
    // distinct new namespaces. Test hooks are not a power-loss experiment.
    for stage in [
        Stage::AfterTempSync,
        Stage::AfterIntent,
        Stage::AfterCatalog,
        Stage::AfterAck,
    ] {
        let root = output.join(format!("fault-{stage:?}"));
        let a = clone_active(&active, &root)?;
        let w = VerifiedWorld::load(&mut inputs, &a, &original_ref)?;
        let owner = Arc::new(Authority::from_snapshots(
            domain.clone(),
            parse_sha(a["logical"]["assemblySHA256"].as_str().unwrap())?,
            w.facts(),
        )?);
        let v = WindowValidator::new(
            owner.source(),
            store.clone(),
            storepath.clone(),
            PathBuf::from(original["inputRoot"].as_str().unwrap()),
            w.clone(),
        )?;
        let cfg = || cache::Config {
            directory: root.clone(),
            active: a.clone(),
            active_revision: 9,
            world_seed: 151,
        };
        let mut j =
            cache::CacheJournal::open(cfg(), owner.clone(), v.clone(), owners.clone(), true)?;
        owner.publish(
            1,
            BTreeMap::from([(key.into(), v.demand_content(key, &row32)?)]),
        )?;
        let t = owner.ticket(key)?;
        let err = j.append(&mut inputs, key, &row32, &t, &mut |at| {
            if at == stage {
                Action::Interrupt
            } else {
                Action::Continue
            }
        });
        check(
            &mut checks,
            matches!(err,Err(cache::Error::Interrupted(s))if s==stage),
            &format!("controlled durable interruption {stage:?}"),
        )?;
        check(
            &mut checks,
            j.recover(&mut inputs, &mut |_| Action::Continue).is_err(),
            "uncertain writer requires reopen",
        )?;
        drop(j);
        owner.close();
        let owner2 = Arc::new(Authority::from_snapshots(
            domain.clone(),
            parse_sha(a["logical"]["assemblySHA256"].as_str().unwrap())?,
            w.facts(),
        )?);
        let v2 = WindowValidator::new(
            owner2.source(),
            store.clone(),
            storepath.clone(),
            PathBuf::from(original["inputRoot"].as_str().unwrap()),
            w,
        )?;
        let mut j =
            cache::CacheJournal::open(cfg(), owner2.clone(), v2.clone(), owners.clone(), false)?;
        if stage == Stage::AfterCatalog {
            let pending = j.state().clone();
            inputs.corrupt = Some(
                row32["inputs"][4]["reference"]["path"]
                    .as_str()
                    .unwrap()
                    .into(),
            );
            check(
                &mut checks,
                j.recover(&mut inputs, &mut |_| Action::Continue).is_err() && j.state() == &pending,
                "already-written catalog still requires fresh payload validation",
            )?;
            inputs.corrupt = None;
            drop(j);
            j = cache::CacheJournal::open(
                cfg(),
                owner2.clone(),
                v2.clone(),
                owners.clone(),
                false,
            )?;
            let spec = capacity_spec()?;
            let mut reservations = Vec::new();
            for _ in 0..3 {
                reservations.push(
                    SnapshotStore::new(domain.clone())?.reserve(std::slice::from_ref(&spec))?,
                );
            }
            let before = domain.stats()?;
            check(
                &mut checks,
                j.recover(&mut inputs, &mut |_| Action::Continue).is_err()
                    && j.state() == &pending
                    && domain.stats()?.bytes == before.bytes,
                "recovery current pinned budget rejects without ACK or dropping old owners",
            )?;
            drop(reservations);
            drop(j);
            j = cache::CacheJournal::open(
                cfg(),
                owner2.clone(),
                v2.clone(),
                owners.clone(),
                false,
            )?;
        }
        let outcome = j.recover(&mut inputs, &mut |_| Action::Continue)?;
        if matches!(stage, Stage::AfterIntent | Stage::AfterCatalog) {
            let r = ready(outcome)?;
            check(
                &mut checks,
                r.catalog_sequence() == 1 && owner2.ticket(key).is_err(),
                "interrupted durable pending recovered without live demand",
            )?;
            drop(r);
        } else {
            check(
                &mut checks,
                matches!(outcome, Outcome::NoPending),
                "pre-intent or post-ACK reopen has no pending work",
            )?;
        }
        check(
            &mut checks,
            matches!(
                j.recover(&mut inputs, &mut |_| Action::Continue)?,
                Outcome::NoPending
            ),
            "second recovery cannot ACK twice",
        )?;
        let accepted = j.state().clone();
        drop(j);
        if stage == Stage::AfterAck {
            fresh(
                &root.join("accepted-before-state-adversaries.json"),
                &accepted,
            )?;
            let path = root.join("journal/pipeline52.json");
            for field in ["session", "offers", "pending"] {
                let mut bad = accepted.clone();
                bad[field] = if field == "offers" {
                    json!([{}])
                } else {
                    json!("not-cache-only")
                };
                fs::write(&path, serde_json::to_vec(&bad)?)?;
                check(
                    &mut checks,
                    cache::CacheJournal::open(
                        cfg(),
                        owner2.clone(),
                        v2.clone(),
                        owners.clone(),
                        false,
                    )
                    .is_err(),
                    &format!("whole-world {field} state explicitly unsupported"),
                )?;
            }
            fs::write(&path, serde_json::to_vec(&accepted)?)?;
            let cat = root.join("active/cache-catalog50.json");
            let mut c = read(&cat)?;
            fresh(&root.join("catalog-before-rewrite.json"), &c)?;
            c["windows"]["272-32"]["bounds"][0] = json!(0);
            fs::write(&cat, serde_json::to_vec(&c)?)?;
            check(
                &mut checks,
                cache::CacheJournal::open(cfg(), owner2.clone(), v2.clone(), owners.clone(), false)
                    .is_err(),
                "unjournaled catalog rewrite rejects",
            )?;
        }
        owner2.close();
    }
    drop(owners);
    check(
        &mut checks,
        domain.stats()?.bytes == 0 && domain.stats()?.assets == 0,
        "final source owners release all same-domain pins",
    )?;
    fresh(
        &output.join("input-references.json"),
        &json!(inputs.refs.values().collect::<Vec<_>>()),
    )?;
    let receipt = json!({"schema":"rust-map-cache192-actual/v1","checks":checks,"count":checks.len(),"reconstruction":reconstruction,"firstNewReads":read_after_first-before,"inputReads":inputs.reads,"inputReadBytes":inputs.bytes,"firstAppendSeconds":first_seconds,"wallSeconds":start.elapsed().as_secs_f64(),"domainPeakBytes":domain.stats()?.peak_bytes,"domainClosedBytes":domain.stats()?.bytes,"lastWriterMetrics":{"writes":metrics.writes,"syncs":metrics.syncs,"bytes":metrics.written_bytes},"gpu":false,"worldMembership":false,"qualification":"Retained original source graph; immutable snapshots and cache-only disk readiness. No cold source generation, power-loss proof, live renderer or Mac execution."});
    fresh(&output.join("receipt.json"), &receipt)?;
    println!("{}", serde_json::to_string(&receipt)?);
    Ok(())
}
