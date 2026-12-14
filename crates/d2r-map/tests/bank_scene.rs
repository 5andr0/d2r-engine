//! Actual original-source tests are explicit/ignored, never silently fixture-skipped.
use d2r_assets::source::AssetBytes;
use d2r_map::{
    authority::*,
    bank::*,
    bank_scene::*,
    encoded::{LocalResolver, Reference, Resolver},
    snapshot::Snapshot,
    terrain::{CatalogInput, SceneInput},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

fn snapshot(bytes: Vec<u8>) -> Snapshot {
    let a = AssetBytes::new("explicit CPU adversary", bytes);
    Snapshot::admit(&a, a.bytes().len() as u64, a.sha256()).unwrap()
}
fn json_file(p: &Path) -> Value {
    serde_json::from_slice(&fs::read(p).unwrap()).unwrap()
}
fn reference(v: &Value) -> Snapshot {
    LocalResolver
        .resolve(&Reference::parse(v).unwrap())
        .unwrap()
}
fn source(p: &Path, sha: &str) -> Snapshot {
    let a = AssetBytes::new(p.display().to_string(), fs::read(p).unwrap());
    Snapshot::admit(&a, a.bytes().len() as u64, parse_sha(sha).unwrap()).unwrap()
}
#[test]
fn arbitrary_snapshot_is_not_original_lod_authority() {
    assert!(JoinSources::new(snapshot(vec![0; 24]), BTreeMap::new()).is_err());
    assert!(JoinSources::new(snapshot(vec![0; 5_554_500]), BTreeMap::new()).is_err());
}

struct Fixture {
    input: SceneInput,
    originals: OriginalInputs,
    table: Snapshot,
    presets: BTreeMap<String, Snapshot>,
}
impl Fixture {
    fn load(root: &Path) -> Self {
        let config =
            json_file(&root.join("artifacts/rust-migration192/map/slice08/oracle01/input.json"));
        let scene_snapshot = reference(&config["sceneInput"]);
        let v = serde_json::from_slice::<Value>(scene_snapshot.bytes()).unwrap();
        let input = SceneInput {
            assembly: reference(&v["assembly"]),
            anchor: reference(&v["anchor"]),
            catalogs: v["catalogs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| CatalogInput {
                    assets: reference(&c["assets"]),
                    mesh: reference(&c["mesh"]),
                    materials: reference(&c["materials"]),
                })
                .collect(),
        };
        let assembly = serde_json::from_slice::<Value>(input.assembly.bytes()).unwrap();
        let mut presets = BTreeMap::new();
        for name in [
            "data/hd/env/preset/act1/outdoors/arrow.json",
            "data/hd/env/preset/act1/caves/denent2.json",
        ] {
            let r = &assembly["sources"][name];
            presets.insert(
                name.into(),
                source(
                    Path::new(r["path"].as_str().unwrap()),
                    r["sha256"].as_str().unwrap(),
                ),
            );
        }
        let originals = OriginalInputs {
            models: config["models"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), reference(&v["reference"])))
                .collect(),
            textures: config["textures"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), reference(&v["reference"])))
                .collect(),
        };
        let table = source(
            &root.join(
                "artifacts/ice-blast-worker/model-lod-source01/source/data/hd/model_lod_desc.bin",
            ),
            ORIGINAL_LOD_TABLE_SHA,
        );
        Self {
            input,
            originals,
            table,
            presets,
        }
    }
    fn joins(&self) -> JoinSources {
        JoinSources::new(self.table.clone(), self.presets.clone()).unwrap()
    }
    fn producer(&self, a: &Authority, store: &SnapshotStore) -> BankProducer {
        BankProducer::new(
            a.source(),
            store.clone(),
            StagingBudget::new(MAX_STAGING_BYTES).unwrap(),
            self.input.clone(),
            self.originals.clone(),
        )
        .unwrap()
    }
}
fn requests() -> Vec<DrawRequest> {
    vec![
        DrawRequest {
            placement_index: 5724,
            part: "rock_small04Shape".into(),
        },
        DrawRequest {
            placement_index: 5724,
            part: "boulder04Shape".into(),
        },
        DrawRequest {
            placement_index: 5894,
            part: "boulder04".into(),
        },
    ]
}
fn check(n: &mut usize, v: bool, name: &str) {
    assert!(v, "{name}");
    *n += 1;
    println!("PASS {name}");
}
fn sha_hex(bytes: impl AsRef<[u8]>) -> String {
    Sha256::digest(bytes.as_ref())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
#[ignore = "requires D2R_MAP_WORKSPACE and exact original region5 corpus; no GPU"]
fn actual_region5_bank_scene_source_and_lifetime() {
    let root = PathBuf::from(
        std::env::var_os("D2R_MAP_WORKSPACE").expect("explicit D2R_MAP_WORKSPACE required"),
    );
    let f = Fixture::load(&root);
    let domain = Domain::new();
    let store = SnapshotStore::new(domain.clone()).unwrap();
    let mut n = 0;
    {
        let a = Authority::from_snapshots(
            domain.clone(),
            f.input.assembly.sha256(),
            vec![f.input.assembly.clone()],
        )
        .unwrap();
        let producer = f.producer(&a, &store);
        let plan = producer.plan(208, 16).unwrap();
        let key = plan.key().to_string();
        let content = plan.content();
        let demand = BTreeMap::from([(key.clone(), content)]);
        a.publish(1, demand.clone()).unwrap();
        let ticket = a.ticket(&key).unwrap();
        let product = Arc::new(producer.prepare(plan, ticket.clone()).unwrap());
        let before = domain.stats().unwrap();
        let scene =
            BankSceneSource::admit(product.clone(), f.joins(), requests(), &a.source(), &ticket)
                .unwrap();
        check(
            &mut n,
            scene.len() == 3 && product.draws().unwrap().len() == 99,
            "explicit three-draw subset of real99, no full scene claim",
        );
        check(
            &mut n,
            domain.stats().unwrap().bytes == before.bytes,
            "scene retains same Domain allocations without second admission",
        );
        let first = scene.draw(0).unwrap();
        let second = scene.draw(1).unwrap();
        let boulder = scene.draw(2).unwrap();
        check(
            &mut n,
            first.identity().unwrap().stable_entity() == second.identity().unwrap().stable_entity()
                && first.identity().unwrap().stable_draw()
                    != second.identity().unwrap().stable_draw(),
            "same original entity parts keep separate draw identities",
        );
        let geom = boulder.geometry().unwrap();
        check(
            &mut n,
            geom.source_indices().unwrap().len() == 1695 && geom.indices().unwrap().len() == 1125,
            "whole1695 topology retained separately from first",
        );
        check(
            &mut n,
            geom.raw().unwrap().stride() == 20 && geom.topology_group() == [0, 1125, 0],
            "raw20 original declaration and exact group",
        );
        let original = product
            .draws()
            .unwrap()
            .iter()
            .find(|d| d.instance == 5894 && d.part == "boulder04")
            .unwrap();
        check(
            &mut n,
            geom.same_allocation(original.geometry()),
            "same original geometry allocation",
        );
        check(
            &mut n,
            boulder.world().unwrap() == original.world
                && boulder.normal().unwrap() == original.normal,
            "world and normal bits not recomputed by bridge",
        );
        let pin = scene.pin().unwrap();
        check(&mut n, pin.same_domain(&domain), "actual same-domain pin");
        for binding in boulder.materials().unwrap() {
            let image = binding.image();
            let original_image = original
                .materials()
                .iter()
                .find(|v| v.slot == binding.slot)
                .unwrap()
                .image();
            assert!(image.same_allocation(original_image));
            for mip in 0..image.mip_count() {
                assert!(std::ptr::eq(
                    image.mip(mip).unwrap(),
                    original_image.mip(mip).unwrap()
                ));
            }
        }
        check(
            &mut n,
            boulder.materials().unwrap().len() == 3,
            "all original material mips share exact existing views",
        );
        check(
            &mut n,
            first.identity().unwrap().model_component()["filename"]
                == "data/hd/env/model/act1/outdoors/act1_outdoors_stones/fieldstone06.model"
                && first.identity().unwrap().lod0().available_mask & 2 != 0,
            "original canonical declaration and actual LOD table join",
        );
        check(
            &mut n,
            !first
                .identity()
                .unwrap()
                .material_records()
                .as_array()
                .unwrap()
                .is_empty()
                && !scene.missing_render_requirements().is_empty(),
            "source records retained without invented render readiness",
        );
        let foreign = Authority::from_snapshots(
            domain.clone(),
            f.input.assembly.sha256(),
            vec![f.input.assembly.clone()],
        )
        .unwrap();
        foreign.publish(1, demand.clone()).unwrap();
        let ft = foreign.ticket(&key).unwrap();
        check(
            &mut n,
            BankSceneSource::admit(
                product.clone(),
                f.joins(),
                requests(),
                &foreign.source(),
                &ft,
            )
            .is_err(),
            "same identity Domain/content foreign epoch rejected",
        );
        check(
            &mut n,
            BankSceneSource::admit(product.clone(), f.joins(), requests(), &a.source(), &ft)
                .is_err(),
            "foreign ticket rejected independently of expected source",
        );
        let mut duplicate = requests();
        duplicate.push(duplicate[0].clone());
        check(
            &mut n,
            BankSceneSource::admit(product.clone(), f.joins(), duplicate, &a.source(), &ticket)
                .is_err(),
            "duplicate asked draw rejected",
        );
        let mut missing = requests();
        missing[0].placement_index = u32::MAX;
        check(
            &mut n,
            BankSceneSource::admit(product.clone(), f.joins(), missing, &a.source(), &ticket)
                .is_err(),
            "missing requested draw fails closed",
        );
        let mut missing = f.presets.clone();
        missing.remove("data/hd/env/preset/act1/outdoors/arrow.json");
        check(
            &mut n,
            BankSceneSource::admit(
                product.clone(),
                JoinSources::new(f.table.clone(), missing).unwrap(),
                requests(),
                &a.source(),
                &ticket,
            )
            .is_err(),
            "missing asked original preset fails closed",
        );
        let mut corrupted = f.presets.clone();
        corrupted.insert(
            "data/hd/env/preset/act1/outdoors/arrow.json".into(),
            snapshot(b"{}".to_vec()),
        );
        check(
            &mut n,
            BankSceneSource::admit(
                product.clone(),
                JoinSources::new(f.table.clone(), corrupted).unwrap(),
                requests(),
                &a.source(),
                &ticket,
            )
            .is_err(),
            "preset corruption cannot pass assembly hash join",
        );
        let tiny = BankProducer::new(
            a.source(),
            store.clone(),
            StagingBudget::new(0).unwrap(),
            f.input.clone(),
            f.originals.clone(),
        )
        .unwrap();
        let tiny_plan = tiny.plan(208, 16).unwrap();
        check(
            &mut n,
            tiny.prepare(tiny_plan, ticket.clone()).is_err()
                && scene.check().is_ok()
                && domain.stats().unwrap().bytes == before.bytes,
            "staging refusal preserves existing scene and pin budget",
        );
        a.publish(2, demand.clone()).unwrap();
        check(
            &mut n,
            scene.check().is_ok() && scene.ticket().unwrap().sequence() == 2,
            "same immutable content continues across newer demand sequence",
        );
        let next_plan = producer.plan(288, 16).unwrap();
        let next_key = next_plan.key().to_string();
        let mut union = demand.clone();
        union.insert(next_key.clone(), next_plan.content());
        a.publish(3, union).unwrap();
        let next_ticket = a.ticket(&next_key).unwrap();
        let next_product = Arc::new(producer.prepare(next_plan, next_ticket.clone()).unwrap());
        let next_scene = BankSceneSource::admit(
            next_product.clone(),
            f.joins(),
            vec![DrawRequest {
                placement_index: 7572,
                part: "boulder04".into(),
            }],
            &a.source(),
            &next_ticket,
        )
        .unwrap();
        let next = next_scene.draw(0).unwrap();
        check(
            &mut n,
            scene.check().is_ok()
                && next.identity().unwrap().original_entity()["id"]
                    == boulder.identity().unwrap().original_entity()["id"]
                && next.identity().unwrap().stable_entity()
                    != boulder.identity().unwrap().stable_entity(),
            "actual repeated original entity across pieces has distinct stable identity; old scene remains live",
        );
        check(
            &mut n,
            next.geometry().unwrap().id() == geom.id(),
            "same original full geometry content identity across actual windows",
        );
        let next_pin = next_scene.pin().unwrap();
        for binding in next.materials().unwrap() {
            let id = binding.image().id();
            assert!(
                pin.snapshot(id)
                    .unwrap()
                    .same_allocation(next_pin.snapshot(id).unwrap())
            );
        }
        check(
            &mut n,
            true,
            "actual windows share immutable physical texture snapshots in SAME Store/Domain",
        );
        let combined = domain.stats().unwrap().bytes;
        a.publish(4, demand.clone()).unwrap();
        check(
            &mut n,
            next_scene.check().is_err()
                && scene.check().is_ok()
                && domain.stats().unwrap().bytes == combined,
            "withdrawing candidate preserves old scene and held candidate pins",
        );
        drop(next);
        drop(next_scene);
        drop(next_product);
        drop(next_pin);
        check(
            &mut n,
            domain.stats().unwrap().bytes == before.bytes,
            "candidate retirement returns exactly old source budget",
        );
        let held_bytes = domain.stats().unwrap().bytes;
        a.publish(5, BTreeMap::new()).unwrap();
        check(
            &mut n,
            scene.check().is_err() && first.world().is_err() && geom.raw().is_err(),
            "withdrawal revokes scene and cloned payload access",
        );
        check(
            &mut n,
            domain.stats().unwrap().bytes == held_bytes && pin.check().is_ok(),
            "withdrawal preserves physical pins for in-flight retirement",
        );
        a.publish(6, demand).unwrap();
        check(
            &mut n,
            scene.check().is_err(),
            "same-key reintroduction does not resurrect old scene",
        );
        check(
            &mut n,
            BankSceneSource::admit(
                product.clone(),
                f.joins(),
                requests(),
                &a.source(),
                &a.ticket(&key).unwrap(),
            )
            .is_err(),
            "new ticket cannot refresh revoked old product",
        );
        drop(first);
        drop(second);
        drop(boulder);
        drop(geom);
        drop(scene);
        drop(product);
        check(
            &mut n,
            domain.stats().unwrap().bytes == held_bytes,
            "explicit retained pin keeps ownership after views drop",
        );
        drop(pin);
        check(
            &mut n,
            domain.stats().unwrap().bytes == 0,
            "final explicit pin retirement releases assets",
        );
        let fresh = Arc::new(
            producer
                .prepare(producer.plan(208, 16).unwrap(), a.ticket(&key).unwrap())
                .unwrap(),
        );
        let fresh_scene = BankSceneSource::admit(
            fresh.clone(),
            f.joins(),
            requests(),
            &a.source(),
            &a.ticket(&key).unwrap(),
        )
        .unwrap();
        a.close();
        check(
            &mut n,
            fresh_scene.check().is_err() && fresh_scene.draw(0).is_err(),
            "closed canonical source rejects new scene access",
        );
        drop(fresh_scene);
        drop(fresh);
    }
    check(
        &mut n,
        domain.stats().unwrap().bytes == 0,
        "all source/scene owners retired to zero",
    );
    println!("BANK_SCENE_ACTUAL_CONTROLS={n}");
}

#[test]
#[ignore = "requires D2R_MAP_WORKSPACE; explicitly mutated source-admission adversaries, no GPU"]
fn actual_original_component_association_cannot_be_relabelled() {
    let root = PathBuf::from(
        std::env::var_os("D2R_MAP_WORKSPACE").expect("explicit D2R_MAP_WORKSPACE required"),
    );
    let f = Fixture::load(&root);
    for (instance, inverse) in [(5724, false), (5724, true), (5903, false)] {
        let mut input = f.input.clone();
        let mut a = serde_json::from_slice::<Value>(input.assembly.bytes()).unwrap();
        // Preserve actual original geometry/preset snapshots. Alter one declared
        // association in a NEW explicit adversarial assembly/owner, never disk.
        if inverse {
            a["placements"][instance]["resolvedModel"] =
                json!("data/hd/env/model/act1/outdoors/act1_outdoors_stones/boulder04_lod0.model");
        } else {
            a["placements"][instance]["model"]["filename"] =
                json!("data/hd/env/model/act1/outdoors/act1_outdoors_stones/boulder04.model");
        }
        let mut presets = f.presets.clone();
        if instance == 5903 {
            for link in a["placements"][instance]["transformChain"]
                .as_array()
                .unwrap()
            {
                let name = link["source"].as_str().unwrap();
                let r = &a["sources"][name];
                presets.insert(
                    name.into(),
                    source(
                        Path::new(r["path"].as_str().unwrap()),
                        r["sha256"].as_str().unwrap(),
                    ),
                );
            }
        }
        input.assembly = snapshot(serde_json::to_vec(&a).unwrap());
        drop(a);
        let d = Domain::new();
        let store = SnapshotStore::new(d.clone()).unwrap();
        let owner = Authority::from_snapshots(
            d.clone(),
            input.assembly.sha256(),
            vec![input.assembly.clone()],
        )
        .unwrap();
        let p = BankProducer::new(
            owner.source(),
            store,
            StagingBudget::new(MAX_STAGING_BYTES).unwrap(),
            input,
            f.originals.clone(),
        )
        .unwrap();
        let plan = p.plan(208, 16).unwrap();
        let key = plan.key().to_string();
        owner
            .publish(1, BTreeMap::from([(key.clone(), plan.content())]))
            .unwrap();
        let ticket = owner.ticket(&key).unwrap();
        let product = Arc::new(p.prepare(plan, ticket.clone()).unwrap());
        let request = DrawRequest {
            placement_index: instance as u32,
            part: if instance == 5903 {
                "stone01Shape"
            } else if inverse {
                "boulder04"
            } else {
                "rock_small04Shape"
            }
            .into(),
        };
        for mode in [0, 1, 2] {
            if instance == 5903 && mode != 2 {
                continue;
            }
            let joins = if mode == 2 {
                JoinSources::from_original_catalog_prefabs(f.table.clone(), presets.clone())
                    .unwrap()
            } else if mode == 1 {
                JoinSources::from_original_catalog(f.table.clone(), f.presets.clone()).unwrap()
            } else {
                f.joins()
            };
            let error = BankSceneSource::admit(
                product.clone(),
                joins,
                vec![request.clone()],
                &owner.source(),
                &ticket,
            )
            .err()
            .expect("relabel must reject")
            .to_string();
            assert!(
                error.contains(if inverse {
                    "declared model to physical LOD0 association"
                } else {
                    "exact original component join"
                }),
                "{error}"
            );
            println!(
                "PASS original association relabel instance={instance} inverse={inverse} mode={mode}: {error}"
            );
        }
        drop(product);
        assert_eq!(d.stats().unwrap().bytes, 0);
    }
}

#[test]
#[ignore = "requires D2R_MAP_WORKSPACE; actual330 original direct joins, explicit4 nested Unsupported; no GPU"]
fn actual_original_catalog_330_joins_preserve_source_and_pins() {
    catalog_joins(false);
}

#[test]
#[ignore = "requires D2R_MAP_WORKSPACE; actual334 direct/two-node original joins, no GPU"]
fn actual_original_prefabs_334_joins_preserve_source_and_pins() {
    catalog_joins(true);
}

fn catalog_joins(prefabs: bool) {
    let root = PathBuf::from(
        std::env::var_os("D2R_MAP_WORKSPACE").expect("explicit D2R_MAP_WORKSPACE required"),
    );
    let f = Fixture::load(&root);
    let assembly = serde_json::from_slice::<Value>(f.input.assembly.bytes()).unwrap();
    let windows = [(288, 16, 112, 109), (208, 16, 99, 98), (208, 32, 123, 123)];
    let mut oracle = Vec::new();
    let mut presets = BTreeMap::new();
    for (x, z, _, _) in windows {
        let comparison = json_file(&root.join(format!(
            "artifacts/rust-migration192/map/slice08/actual06/{x}-{z}-comparison.json"
        )));
        for d in comparison["draws"].as_array().unwrap() {
            let p = &assembly["placements"][d["instance"].as_u64().unwrap() as usize];
            let chain = p["transformChain"].as_array().unwrap();
            if chain.len() != 1 && !prefabs {
                continue;
            }
            for link in chain {
                let name = link["source"].as_str().unwrap();
                if !presets.contains_key(name) {
                    let r = &assembly["sources"][name];
                    presets.insert(
                        name.to_string(),
                        source(
                            Path::new(r["path"].as_str().unwrap()),
                            r["sha256"].as_str().unwrap(),
                        ),
                    );
                }
            }
        }
        oracle.push(comparison);
    }
    let domain = Domain::new();
    let store = SnapshotStore::new(domain.clone()).unwrap();
    let a = Authority::from_snapshots(
        domain.clone(),
        f.input.assembly.sha256(),
        vec![f.input.assembly.clone()],
    )
    .unwrap();
    let producer = f.producer(&a, &store);
    let plans = windows
        .iter()
        .map(|(x, z, _, _)| producer.plan(*x, *z).unwrap())
        .collect::<Vec<_>>();
    let demand = plans
        .iter()
        .map(|p| (p.key().to_string(), p.content()))
        .collect::<BTreeMap<_, _>>();
    a.publish(1, demand.clone()).unwrap();
    let foreign = Authority::from_snapshots(
        domain.clone(),
        f.input.assembly.sha256(),
        vec![f.input.assembly.clone()],
    )
    .unwrap();
    foreign.publish(1, demand.clone()).unwrap();
    let mut n = 0;
    let mut joined = 0;
    let mut nested_count = 0;
    let mut models = std::collections::BTreeSet::new();
    let mut categories = BTreeMap::<String, usize>::new();
    let mut entity_pieces = BTreeMap::<([u8; 32], u64), Vec<(Value, [u8; 32])>>::new();
    let mut cluster_repeated_distinct = 0;
    let mut scenes = Vec::new();
    let mut products = Vec::new();
    for ((plan, expected), (x, z, total, accepted)) in plans.into_iter().zip(oracle).zip(windows) {
        let ticket = a.ticket(plan.key()).unwrap();
        let product = Arc::new(producer.prepare(plan, ticket.clone()).unwrap());
        check(
            &mut n,
            product.draws().unwrap().len() == total,
            "complete original BankProduct count",
        );
        let mut requests = Vec::new();
        let mut nested = Vec::new();
        let mut expected_rows = Vec::new();
        for row in expected["draws"].as_array().unwrap() {
            let instance = row["instance"].as_u64().unwrap() as u32;
            let request = DrawRequest {
                placement_index: instance,
                part: row["part"].as_str().unwrap().into(),
            };
            if assembly["placements"][instance as usize]["transformChain"]
                .as_array()
                .unwrap()
                .len()
                != 1
            {
                nested.push(request.clone());
                if !prefabs {
                    continue;
                }
            }
            requests.push(request);
            expected_rows.push(row);
        }
        let requested_count = if prefabs { total } else { accepted };
        assert_eq!(requests.len(), requested_count);
        let make_sources = || {
            if prefabs {
                JoinSources::from_original_catalog_prefabs(f.table.clone(), presets.clone())
                    .unwrap()
            } else {
                JoinSources::from_original_catalog(f.table.clone(), presets.clone()).unwrap()
            }
        };
        check(
            &mut n,
            BankSceneSource::admit(
                product.clone(),
                make_sources(),
                requests.clone(),
                &foreign.source(),
                &foreign.ticket(ticket.key()).unwrap(),
            )
            .is_err(),
            "generic mode rejects same-identity foreign epoch",
        );
        let before = domain.stats().unwrap().bytes;
        let scene = BankSceneSource::admit(
            product.clone(),
            make_sources(),
            requests.clone(),
            &a.source(),
            &ticket,
        )
        .unwrap();
        check(
            &mut n,
            scene.len() == requested_count
                && scene.resolution_profile()
                    == if prefabs {
                        "original-lod0-two-node-prefab24/v1"
                    } else {
                        "original-lod0-verified-product-catalog24/v1"
                    },
            "explicit generic profile admits exact requested direct subset",
        );
        check(
            &mut n,
            domain.stats().unwrap().bytes == before,
            "generic join retains existing product pins without allocating second pool",
        );
        if prefabs && !nested.is_empty() {
            let request = nested[0].clone();
            let child = assembly["placements"][request.placement_index as usize]["transformChain"]
                [1]["source"]
                .as_str()
                .unwrap();
            for corrupt in [false, true] {
                let mut bad = presets.clone();
                if corrupt {
                    bad.insert(child.into(), snapshot(vec![1]));
                } else {
                    bad.remove(child);
                }
                check(
                    &mut n,
                    BankSceneSource::admit(
                        product.clone(),
                        JoinSources::from_original_catalog_prefabs(f.table.clone(), bad).unwrap(),
                        vec![request.clone()],
                        &a.source(),
                        &ticket,
                    )
                    .is_err(),
                    "nested missing/corrupt child snapshot rejects without dropping old pins",
                );
                assert_eq!(domain.stats().unwrap().bytes, before);
            }
            check(
                &mut n,
                BankSceneSource::admit(
                    product.clone(),
                    make_sources(),
                    vec![request.clone(), request],
                    &a.source(),
                    &ticket,
                )
                .is_err(),
                "duplicate asked nested piece rejected",
            );
        }
        let direct_requests = requests
            .iter()
            .filter(|r| !nested.contains(r))
            .cloned()
            .collect::<Vec<_>>();
        let direct_scene = BankSceneSource::admit(
            product.clone(),
            JoinSources::from_original_catalog(f.table.clone(), presets.clone()).unwrap(),
            direct_requests.clone(),
            &a.source(),
            &ticket,
        )
        .unwrap();
        for (i, e) in expected_rows.iter().enumerate() {
            let view = scene.draw(i).unwrap();
            let identity = view.identity().unwrap();
            if let Some(at) = direct_requests.iter().position(|r| r == identity.request()) {
                let old = direct_scene.draw(at).unwrap();
                let old = old.identity().unwrap();
                assert_eq!(identity.stable_entity(), old.stable_entity());
                assert_eq!(identity.stable_draw(), old.stable_draw());
            } else {
                assert!(prefabs);
                assert_eq!(identity.original_nodes().as_array().unwrap().len(), 2);
                assert_eq!(
                    identity.original_nodes()[0]["prefabComponent"]["prefab"],
                    identity.transform_chain()[1]["source"]
                );
                assert_eq!(
                    identity.original_nodes()[1]["entity"],
                    *identity.original_entity()
                );
            }
            let kind = identity.placement()["kind"].as_str().unwrap();
            *categories.entry(kind.to_string()).or_default() += 1;
            let key = (
                identity.preset_sha256(),
                identity.original_entity()["id"].as_u64().unwrap(),
            );
            let previous = entity_pieces.entry(key).or_default();
            for (placement, stable) in previous.iter() {
                if placement == identity.placement() {
                    assert_eq!(*stable, identity.stable_entity());
                } else {
                    assert_ne!(
                        *stable,
                        identity.stable_entity(),
                        "repeated original ID cannot collapse distinct placement"
                    );
                    if kind == "cluster" {
                        cluster_repeated_distinct += 1;
                    }
                }
            }
            previous.push((identity.placement().clone(), identity.stable_entity()));
            let g = view.geometry().unwrap();
            models.insert(identity.physical_model().to_owned());
            assert_eq!(
                sha_hex(g.raw().unwrap().bytes()),
                e["rawVertexSHA256"].as_str().unwrap()
            );
            let indices = g
                .indices()
                .unwrap()
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect::<Vec<_>>();
            assert_eq!(sha_hex(indices), e["indicesSHA256"].as_str().unwrap());
            assert_eq!(
                g.source_indices().unwrap().len() as u64,
                e["sourceIndices"].as_u64().unwrap()
            );
            assert_eq!(
                serde_json::to_value(g.topology_group()).unwrap(),
                e["selectedGroup"]
            );
            let world = view
                .world()
                .unwrap()
                .into_iter()
                .flatten()
                .flat_map(|v| (v as f32).to_le_bytes())
                .collect::<Vec<_>>();
            assert_eq!(sha_hex(world), e["worldSHA256"].as_str().unwrap());
            let original = product
                .draws()
                .unwrap()
                .iter()
                .find(|d| {
                    d.instance == identity.request().placement_index
                        && d.part == identity.request().part
                })
                .unwrap();
            assert!(g.same_allocation(original.geometry()));
            assert_eq!(
                view.world().unwrap().map(|r| r.map(f64::to_bits)),
                original.world.map(|r| r.map(f64::to_bits))
            );
            assert_eq!(
                view.normal().unwrap().map(|r| r.map(f64::to_bits)),
                original.normal.map(|r| r.map(f64::to_bits))
            );
            for b in view.materials().unwrap() {
                let other = original
                    .materials()
                    .iter()
                    .find(|o| o.slot == b.slot)
                    .unwrap()
                    .image();
                assert!(b.image().same_allocation(other));
                for level in 0..b.image().mip_count() {
                    assert!(std::ptr::eq(
                        b.image().mip(level).unwrap(),
                        other.mip(level).unwrap()
                    ));
                }
            }
            joined += 1;
        }
        check(
            &mut n,
            true,
            "every direct draw rawVB selectedIB fullIBcount group world and mip allocation exact",
        );
        drop(direct_scene);
        for request in &nested {
            let error = BankSceneSource::admit(
                product.clone(),
                JoinSources::from_original_catalog(f.table.clone(), presets.clone()).unwrap(),
                vec![request.clone()],
                &a.source(),
                &ticket,
            )
            .err()
            .expect("nested must be Unsupported")
            .to_string();
            assert!(
                error.contains("nested scene chain not yet supported"),
                "{error}"
            );
            nested_count += 1;
        }
        check(
            &mut n,
            BankSceneSource::admit(product.clone(), f.joins(), requests, &a.source(), &ticket)
                .is_err(),
            "old two-URI profile is not silently widened",
        );
        println!(
            "CATALOG_WINDOW x={x} z={z} product={total} requested={requested_count} admitted={} old_profile_unsupported_nested={}",
            scene.len(),
            nested.len()
        );
        scenes.push(scene);
        products.push(product);
    }
    check(
        &mut n,
        joined == (if prefabs { 334 } else { 330 }) && nested_count == 4 && models.len() == 35,
        "complete requested source joins; old profile four nested exclusions preserved",
    );
    check(
        &mut n,
        categories.get("preset") == Some(&if prefabs { 59 } else { 57 })
            && categories.get("cluster") == Some(&if prefabs { 275 } else { 273 }),
        "retained preset versus authored cluster placements recorded separately",
    );
    check(
        &mut n,
        cluster_repeated_distinct > 0,
        "repeated original cluster entity IDs remain distinct across actual placements",
    );
    println!(
        "PLACEMENT_CATEGORIES={categories:?}; CLUSTER_REPEATED_DISTINCT_COMPARISONS={cluster_repeated_distinct}"
    );
    a.publish(2, demand).unwrap();
    check(
        &mut n,
        scenes.iter().all(|s| s.check().is_ok()),
        "complete same-content union continues all old window scenes",
    );
    let view = scenes[0].draw(0).unwrap();
    let geometry = view.geometry().unwrap();
    let pin = scenes[0].pin().unwrap();
    let held = domain.stats().unwrap().bytes;
    a.publish(3, BTreeMap::new()).unwrap();
    check(
        &mut n,
        scenes.iter().all(|s| s.check().is_err())
            && geometry.raw().is_err()
            && domain.stats().unwrap().bytes == held,
        "withdrawal blocks every generic view but retains physical owners",
    );
    drop(geometry);
    drop(view);
    drop(scenes);
    drop(products);
    check(
        &mut n,
        domain.stats().unwrap().bytes > 0 && pin.check().is_ok(),
        "explicit final pin survives generic source-view retirement",
    );
    drop(pin);
    check(
        &mut n,
        domain.stats().unwrap().bytes == 0,
        "final generic scene pin retirement zero",
    );
    println!(
        "BANK_SCENE_CATALOG_CONTROLS={n}; TOTAL_JOINS={joined}; OLD_DIRECT_PROFILE_NESTED_UNSUPPORTED={nested_count}; ORIGINAL_MODELS={}",
        models.len()
    );
}
