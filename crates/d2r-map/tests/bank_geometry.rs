use d2r_map::{
    authority::*,
    bank::*,
    bank_geometry::*,
    encoded::{LocalResolver, Reference, Resolver},
    snapshot::Snapshot,
    terrain::{CatalogInput, SceneInput},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Barrier},
};
fn read(p: impl AsRef<Path>) -> Value {
    serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()
}
fn source(v: &Value) -> Snapshot {
    LocalResolver
        .resolve(&Reference::parse(v).unwrap())
        .unwrap()
}
fn fixture(root: &Path) -> (SceneInput, OriginalInputs) {
    let c = read(root.join("artifacts/rust-migration192/map/slice08/oracle01/input.json"));
    let s: Value = serde_json::from_slice(source(&c["sceneInput"]).bytes()).unwrap();
    (
        SceneInput {
            assembly: source(&s["assembly"]),
            anchor: source(&s["anchor"]),
            catalogs: s["catalogs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| CatalogInput {
                    assets: source(&c["assets"]),
                    mesh: source(&c["mesh"]),
                    materials: source(&c["materials"]),
                })
                .collect(),
        },
        OriginalInputs {
            models: c["models"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), source(&v["reference"])))
                .collect(),
            textures: c["textures"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), source(&v["reference"])))
                .collect(),
        },
    )
}
fn hash(b: impl AsRef<[u8]>) -> String {
    Sha256::digest(b.as_ref())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
#[test]
fn limits_are_explicit_and_store_bound() {
    let d = Domain::new();
    let s = SnapshotStore::new(d).unwrap();
    assert!(
        BankGeometryStore::new(
            s.clone(),
            GeometryLimits {
                retained_bytes: MAX_RETAINED_BYTES + 1,
                max_models: 1
            }
        )
        .is_err()
    );
    assert!(
        BankGeometryStore::new(
            s.clone(),
            GeometryLimits {
                retained_bytes: 1,
                max_models: MAX_MODELS + 1
            }
        )
        .is_err()
    );
    let g = BankGeometryStore::new(
        s,
        GeometryLimits {
            retained_bytes: 0,
            max_models: 0,
        },
    )
    .unwrap();
    assert_eq!(g.stats().unwrap().retained_bytes, 0);
}
#[test]
#[ignore = "requires D2R_MAP_WORKSPACE original334 corpus; CPU only"]
fn actual_cross_window_whole_geometry_and_independent_authority() {
    let root = PathBuf::from(std::env::var_os("D2R_MAP_WORKSPACE").unwrap());
    let (input, original) = fixture(&root);
    let domain = Domain::new();
    let store = SnapshotStore::new(domain.clone()).unwrap();
    let pool = BankGeometryStore::new(store.clone(), GeometryLimits::default()).unwrap();
    let owner = Authority::from_snapshots(
        domain.clone(),
        input.assembly.sha256(),
        vec![input.assembly.clone()],
    )
    .unwrap();
    let producer = BankProducer::with_geometry_store(
        owner.source(),
        store.clone(),
        StagingBudget::new(MAX_STAGING_BYTES).unwrap(),
        input.clone(),
        original.clone(),
        pool.clone(),
    )
    .unwrap();
    let foreign_store = SnapshotStore::new(domain.clone()).unwrap();
    assert!(
        BankProducer::with_geometry_store(
            owner.source(),
            foreign_store,
            StagingBudget::new(MAX_STAGING_BYTES).unwrap(),
            input.clone(),
            original.clone(),
            pool.clone()
        )
        .is_err()
    );
    let windows = [(288, 16, 112), (208, 16, 99), (208, 32, 123)];
    let plans = windows
        .iter()
        .map(|(x, z, _)| producer.plan(*x, *z).unwrap())
        .collect::<Vec<_>>();
    let demands = plans
        .iter()
        .map(|p| (p.key().to_string(), p.content()))
        .collect::<BTreeMap<_, _>>();
    owner.publish(1, demands.clone()).unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let (a, b) = std::thread::scope(|scope| {
        let p = producer.clone();
        let plan = plans[0].clone();
        let ticket = owner.ticket(plan.key()).unwrap();
        let barrier1 = barrier.clone();
        let first = scope.spawn(move || {
            barrier1.wait();
            p.prepare(plan, ticket).unwrap()
        });
        let p = producer.clone();
        let plan = plans[1].clone();
        let ticket = owner.ticket(plan.key()).unwrap();
        let barrier2 = barrier.clone();
        let second = scope.spawn(move || {
            barrier2.wait();
            p.prepare(plan, ticket).unwrap()
        });
        (first.join().unwrap(), second.join().unwrap())
    });
    let c = producer
        .prepare(plans[2].clone(), owner.ticket(plans[2].key()).unwrap())
        .unwrap();
    let products = vec![a, b, c];
    let mut views = BTreeMap::<(String, String), GeometryView>::new();
    let mut models = BTreeSet::new();
    let mut shared = 0;
    let mut total = 0;
    for (product, (x, z, count)) in products.iter().zip(windows) {
        assert_eq!(product.draws().unwrap().len(), count);
        let oracle = read(root.join(format!(
            "artifacts/rust-migration192/map/slice08/actual06/{x}-{z}-comparison.json"
        )));
        for draw in product.draws().unwrap() {
            let g = draw.geometry();
            let expected = oracle["draws"]
                .as_array()
                .unwrap()
                .iter()
                .find(|v| v["instance"] == draw.instance && v["part"] == draw.part)
                .unwrap();
            assert_eq!(
                hash(g.raw().unwrap().bytes()),
                expected["rawVertexSHA256"].as_str().unwrap()
            );
            assert_eq!(
                hash(
                    g.indices()
                        .unwrap()
                        .iter()
                        .flat_map(|x| x.to_le_bytes())
                        .collect::<Vec<_>>()
                ),
                expected["indicesSHA256"].as_str().unwrap()
            );
            assert_eq!(
                g.source_indices().unwrap().len() as u64,
                expected["sourceIndices"].as_u64().unwrap()
            );
            assert_eq!(json!(g.topology_group()), expected["selectedGroup"]);
            assert_eq!(
                hash(
                    draw.world
                        .into_iter()
                        .flatten()
                        .flat_map(|x| (x as f32).to_le_bytes())
                        .collect::<Vec<_>>()
                ),
                expected["worldSHA256"].as_str().unwrap()
            );
            assert!(!g.source_groups().unwrap().is_empty());
            models.insert(g.source_sha256());
            let key = (draw.source.clone(), draw.part.clone());
            if let Some(old) = views.get(&key) {
                assert!(g.same_allocation(old));
                assert_eq!(g.physical_id(), old.physical_id());
                assert!(std::ptr::eq(
                    g.raw().unwrap().bytes(),
                    old.raw().unwrap().bytes()
                ));
                assert!(std::ptr::eq(
                    g.source_indices().unwrap(),
                    old.source_indices().unwrap()
                ));
                shared += 1;
            } else {
                views.insert(key, g.clone());
            }
            total += 1;
        }
    }
    assert_eq!(total, 334);
    assert_eq!(models.len(), 35);
    assert!(shared > 0);
    let live = pool.stats().unwrap();
    assert_eq!(live.models_published, 35);
    assert_eq!(live.decodes_started, 35);
    assert_eq!(live.live_models, 35);
    println!(
        "LIVE_GEOMETRY_STATS={}",
        serde_json::to_string(&live).unwrap()
    );
    println!("ACTUAL_DRAWS={total}; SHARED_GEOMETRY_REFERENCES={shared}");
    let old = products[0].draws().unwrap()[0].geometry().clone();
    let removed = products[1].draws().unwrap()[0].geometry().clone();
    let held = pool.stats().unwrap().retained_bytes;
    let mut next = demands.clone();
    next.remove(plans[1].key());
    owner.publish(2, next).unwrap();
    assert!(old.raw().is_ok());
    assert!(removed.raw().is_err());
    assert_eq!(pool.stats().unwrap().retained_bytes, held);
    let fresh = Authority::from_snapshots(
        domain.clone(),
        input.assembly.sha256(),
        vec![input.assembly.clone()],
    )
    .unwrap();
    let other = BankProducer::with_geometry_store(
        fresh.source(),
        store.clone(),
        StagingBudget::new(MAX_STAGING_BYTES).unwrap(),
        input.clone(),
        original.clone(),
        pool.clone(),
    )
    .unwrap();
    let plan = other.plan(208, 16).unwrap();
    fresh
        .publish(1, BTreeMap::from([(plan.key().to_owned(), plan.content())]))
        .unwrap();
    assert!(
        producer
            .prepare(plans[1].clone(), fresh.ticket(plan.key()).unwrap())
            .is_err()
    );
    let new_product = other
        .prepare(plan.clone(), fresh.ticket(plan.key()).unwrap())
        .unwrap();
    assert!(removed.raw().is_err());
    assert_eq!(pool.stats().unwrap().decodes_started, 35);
    for draw in new_product.draws().unwrap() {
        assert!(
            draw.geometry().same_allocation(
                views
                    .get(&(draw.source.clone(), draw.part.clone()))
                    .unwrap()
            )
        );
    }
    fresh.close();
    assert!(new_product.draws().is_err());
    assert!(old.raw().is_ok());
    drop(new_product);
    drop(removed);
    drop(old);
    drop(products);
    drop(views);
    let end = pool.stats().unwrap();
    assert_eq!(end.retained_bytes, 0);
    assert_eq!(end.live_models, 0);
    assert_eq!(end.weak_entries, 0);
    assert!(!end.decode_in_flight);
    assert_eq!(domain.stats().unwrap().bytes, 0);
    println!(
        "FINAL_GEOMETRY_STATS={}",
        serde_json::to_string(&end).unwrap()
    );
}

#[test]
#[ignore = "requires D2R_MAP_WORKSPACE original source; public export accounting regression, CPU only"]
fn actual_public_raw_exports_retain_charge_and_reuse() {
    let root = PathBuf::from(std::env::var_os("D2R_MAP_WORKSPACE").unwrap());
    let (input, original) = fixture(&root);
    let oracle =
        read(root.join("artifacts/rust-migration192/map/slice08/actual06/208-16-comparison.json"));
    let model_count = oracle["draws"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| original.models[d["source"].as_str().unwrap()].sha256())
        .collect::<BTreeSet<_>>()
        .len();
    let domain = Domain::new();
    let store = SnapshotStore::new(domain.clone()).unwrap();
    let pool = BankGeometryStore::new(
        store.clone(),
        GeometryLimits {
            retained_bytes: MAX_RETAINED_BYTES,
            max_models: model_count,
        },
    )
    .unwrap();
    let owner = Authority::from_snapshots(
        domain.clone(),
        input.assembly.sha256(),
        vec![input.assembly.clone()],
    )
    .unwrap();
    let producer = BankProducer::with_geometry_store(
        owner.source(),
        store,
        StagingBudget::new(MAX_STAGING_BYTES).unwrap(),
        input,
        original,
        pool.clone(),
    )
    .unwrap();
    let plan = producer.plan(208, 16).unwrap();
    let other = producer.plan(288, 16).unwrap();
    let demands = BTreeMap::from([
        (plan.key().to_owned(), plan.content()),
        (other.key().to_owned(), other.content()),
    ]);
    owner.publish(1, demands.clone()).unwrap();
    let product = producer
        .prepare(plan.clone(), owner.ticket(plan.key()).unwrap())
        .unwrap();
    let mut streams = Vec::new();
    let mut exports = Vec::new();
    let mut pointers = Vec::new();
    for draw in product.draws().unwrap() {
        let raw = draw.geometry().raw().unwrap();
        // Both former public escape shapes are now owner-bearing, without copying VB.
        let cloned = raw.clone();
        let exported = raw.shared_bytes();
        assert_eq!(raw.bytes().as_ptr(), exported.as_ptr());
        assert_eq!(raw.bytes().as_ptr(), cloned.bytes().as_ptr());
        pointers.push(raw.bytes().as_ptr() as usize);
        streams.push(cloned);
        exports.push(exported.clone());
    }
    let charged = pool.stats().unwrap();
    assert_eq!(charged.live_models, model_count as u64);
    assert!(charged.retained_bytes > 0);
    drop(product);
    assert_eq!(domain.stats().unwrap().bytes, 0); // Physical facts carry no texture/source permit.
    assert_eq!(pool.stats().unwrap().retained_bytes, charged.retained_bytes);
    assert_eq!(pool.stats().unwrap().live_models, charged.live_models);
    let reloaded = producer
        .prepare(plan.clone(), owner.ticket(plan.key()).unwrap())
        .unwrap();
    assert_eq!(
        pool.stats().unwrap().decodes_started,
        charged.decodes_started
    );
    for (draw, pointer) in reloaded.draws().unwrap().iter().zip(&pointers) {
        assert_eq!(
            draw.geometry().raw().unwrap().bytes().as_ptr() as usize,
            *pointer
        );
    }
    let old_view = reloaded.draws().unwrap()[0].geometry().clone();
    drop(reloaded);
    // All capacity remains charged to exports; a different requested model cannot bypass it.
    assert!(
        producer
            .prepare(other.clone(), owner.ticket(other.key()).unwrap())
            .is_err()
    );
    assert_eq!(pool.stats().unwrap().retained_bytes, charged.retained_bytes);
    assert_eq!(
        pool.stats().unwrap().decodes_started,
        charged.decodes_started
    );
    owner
        .publish(
            2,
            BTreeMap::from([(other.key().to_owned(), other.content())]),
        )
        .unwrap();
    assert!(old_view.raw().is_err());
    assert!(owner.ticket(plan.key()).is_err());
    assert!(!exports[0].is_empty()); // Acquired immutable data, explicitly not live authority.
    drop(old_view);
    drop(streams);
    assert_eq!(pool.stats().unwrap().retained_bytes, charged.retained_bytes);
    drop(exports);
    let released = pool.stats().unwrap();
    assert_eq!(released.retained_bytes, 0);
    assert_eq!(released.live_models, 0);
    assert_eq!(released.weak_entries, 0);
    owner.publish(3, demands).unwrap();
    let fresh = producer
        .prepare(plan.clone(), owner.ticket(plan.key()).unwrap())
        .unwrap();
    assert_eq!(
        pool.stats().unwrap().decodes_started,
        charged.decodes_started * 2
    );
    drop(fresh);
    assert_eq!(pool.stats().unwrap().retained_bytes, 0);
    assert_eq!(pool.stats().unwrap().weak_entries, 0);
    assert_eq!(domain.stats().unwrap().bytes, 0);
    println!(
        "PASS leased raw clone/export, no-copy pointer identity, charged reuse/no decode, capacity, withdrawal, final export zero, legitimate reload; models={model_count} retained_bytes={}",
        charged.retained_bytes
    );
}
