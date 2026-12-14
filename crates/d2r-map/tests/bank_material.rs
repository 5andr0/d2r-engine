use d2r_map::{
    authority::*,
    bank::*,
    bank_geometry::*,
    bank_material::*,
    encoded::{LocalResolver, Reference, Resolver},
    snapshot::Snapshot,
    terrain::{CatalogInput, SceneInput},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
fn read(p: impl AsRef<Path>) -> Value {
    serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()
}
fn source(v: &Value) -> Snapshot {
    LocalResolver
        .resolve(&Reference::parse(v).unwrap())
        .unwrap()
}
fn audit(root: &Path, v: &Value) -> Snapshot {
    let path = root.join(v["path"].as_str().unwrap());
    let a = d2r_assets::source::AssetBytes::new(
        path.display().to_string(),
        std::fs::read(&path).unwrap(),
    );
    Snapshot::admit(
        &a,
        a.bytes().len() as u64,
        parse_sha(v["sha256"].as_str().unwrap()).unwrap(),
    )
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

fn bytes(s: &str) -> Vec<u8> {
    assert!(s.len().is_multiple_of(2));
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}
fn compare_fields(actual: &ExtendedFacts, expected: &Value, counts: &mut [usize; 3]) {
    assert!(actual.present() && !actual.is_null());
    let expected = expected.as_array().unwrap();
    assert_eq!(actual.fields().len(), expected.len());
    for (a, b) in actual.fields().iter().zip(expected) {
        assert_eq!(a.name(), b["name"].as_str().unwrap());
        assert_eq!(a.array_count() as u64, b["arraySize"].as_u64().unwrap());
        let kind = match b["type"].as_str().unwrap() {
            "Int32" => 19,
            "UInt32" => 20,
            "Real32" => 10,
            "String" => 8,
            "Reference" => 2,
            "ReferenceToArray" => 3,
            x => panic!("unqualified oracle kind {x}"),
        };
        assert_eq!(a.kind(), kind);
        let old = bytes(b["bytes"].as_str().unwrap());
        assert_eq!(a.bytes().len(), old.len());
        // The retained .NET oracle relocated pointer words into its flattened stream.
        // Compare every NON-pointer source byte; record pointer relocation as a separate representation.
        for i in 0..old.len() {
            if !a
                .pointers()
                .iter()
                .any(|p| i >= p.storage_offset as usize && i < p.storage_offset as usize + 8)
            {
                assert_eq!(a.bytes()[i], old[i], "{} byte {i}", a.name());
                counts[0] += 1;
            }
        }
        if a.kind() == 8 && a.array_count() == 0 {
            assert_eq!(a.text(), b["value"].as_str());
            counts[1] += 1;
        }
        counts[2] += a.pointers().len();
    }
}
#[test]
#[ignore = "requires D2R_MAP_WORKSPACE original 35-model/36-binding/334-draw corpus; CPU only"]
fn actual_ordered_material_facts_and_shared_authority() {
    let root = PathBuf::from(std::env::var_os("D2R_MAP_WORKSPACE").unwrap());
    let (input, original) = fixture(&root);
    let mut catalog = BTreeMap::new();
    for c in &input.catalogs {
        let v: Value = serde_json::from_slice(c.materials.bytes()).unwrap();
        for r in v["records"].as_array().unwrap() {
            catalog
                .entry(r["source"].as_str().unwrap().to_owned())
                .or_insert_with(|| r.clone());
        }
    }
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
    let plans = [(288, 16), (208, 16), (208, 32)].map(|(x, z)| producer.plan(x, z).unwrap());
    let demands = plans
        .iter()
        .map(|p| (p.key().to_string(), p.content()))
        .collect::<BTreeMap<_, _>>();
    owner.publish(1, demands.clone()).unwrap();
    let products = plans
        .iter()
        .map(|p| {
            producer
                .prepare(p.clone(), owner.ticket(p.key()).unwrap())
                .unwrap()
        })
        .collect::<Vec<_>>();
    let mut models = BTreeMap::<String, MaterialFactsView>::new();
    let mut selected = BTreeSet::new();
    let mut counts = [0usize; 3];
    let mut draws = 0;
    let mut type32 = 0;
    let mut type2 = 0;
    let mut duplicates = 0;
    let mut rows = Vec::new();
    for (product, expected_count) in products.iter().zip([112, 99, 123]) {
        assert_eq!(product.draws().unwrap().len(), expected_count);
        for d in product.draws().unwrap() {
            let f = d.geometry().material_facts().unwrap();
            let m = f.model().unwrap();
            let rec = &catalog[&d.source];
            let expected: Value =
                serde_json::from_slice(audit(&root, &rec["material-audit"]).bytes()).unwrap();
            let mesh = &expected["meshes"][f.mesh_index()];
            assert_eq!(mesh["name"], d.part);
            let em = &mesh["materials"][f.material_index() as usize];
            assert_eq!(f.selected().unwrap().name, em["name"]);
            let key = (d.source.clone(), d.part.clone(), f.material_index());
            if selected.insert(key) {
                compare_fields(
                    &f.selected().unwrap().extended,
                    &em["extendedData"],
                    &mut counts,
                );
            }
            match m.root.u32("modelType").unwrap().unwrap() {
                32 => type32 += 1,
                2 => type2 += 1,
                x => panic!("unexpected original model type {x}"),
            };
            if let Some(old) = models.get(&d.source) {
                assert!(f.same_model_allocation(old));
                assert!(std::ptr::eq(m, old.model().unwrap()));
            } else {
                let layout: Value =
                    serde_json::from_slice(audit(&root, &rec["layout-audit"]).bytes()).unwrap();
                compare_fields(&m.root, &layout["rootExtendedData"], &mut counts);
                // All original bound materials stay inventoried, not only the selected draw.
                for (i, mesh) in m.meshes.iter().enumerate() {
                    assert_eq!(mesh.name, expected["meshes"][i]["name"]);
                    assert_eq!(
                        mesh.bindings.len(),
                        expected["meshes"][i]["materials"].as_array().unwrap().len()
                    );
                    for (j, id) in mesh.bindings.iter().enumerate() {
                        let n = &m.materials[id.unwrap()];
                        assert_eq!(n.name, expected["meshes"][i]["materials"][j]["name"]);
                        compare_fields(
                            &n.extended,
                            &expected["meshes"][i]["materials"][j]["extendedData"],
                            &mut counts,
                        );
                        if n.extended
                            .fields()
                            .iter()
                            .filter(|x| x.name() == "nodeState")
                            .count()
                            > 1
                        {
                            assert!(n.extended.unique("nodeState").is_err());
                            duplicates += 1;
                        }
                    }
                }
                models.insert(d.source.clone(), f.clone());
            }
            rows.push(json!({"source":d.source,"part":d.part,"instance":d.instance,"source_sha":hash(original.models[&d.source].bytes()),"mesh_index":f.mesh_index(),"material_index":f.material_index(),"material":f.selected().unwrap().name,"model_type":m.root.u32("modelType").unwrap()}));
            draws += 1;
        }
    }
    assert_eq!(
        (draws, models.len(), selected.len(), type32, type2),
        (334, 35, 36, 27, 307)
    );
    assert!(duplicates > 0);
    let stats = pool.stats().unwrap();
    assert_eq!(stats.decodes_started, 35);
    assert_eq!(stats.live_models, 35);
    assert!(stats.material_fact_bytes > 0);
    println!("MATERIAL_STATS={}", serde_json::to_string(&stats).unwrap());
    println!(
        "MATERIAL_ORACLE={}",
        json!({"draws":draws,"models":models.len(),"selected_bindings":selected.len(),"scalar_bytes_compared":counts[0],"strings_compared":counts[1],"relocated_pointer_slots_separate":counts[2],"duplicate_name_materials":duplicates,"rows":rows})
    );
    let old = products[0].draws().unwrap()[0]
        .geometry()
        .material_facts()
        .unwrap();
    let removed = products[1].draws().unwrap()[0]
        .geometry()
        .material_facts()
        .unwrap();
    let mut next = demands;
    next.remove(plans[1].key());
    owner.publish(2, next).unwrap();
    assert!(old.model().is_ok());
    assert!(removed.model().is_err());
    assert!(removed.selected().is_err());
    assert_eq!(pool.stats().unwrap().retained_bytes, stats.retained_bytes);
    let fresh = Authority::from_snapshots(
        domain.clone(),
        input.assembly.sha256(),
        vec![input.assembly.clone()],
    )
    .unwrap();
    let fresh_producer = BankProducer::with_geometry_store(
        fresh.source(),
        store.clone(),
        StagingBudget::new(MAX_STAGING_BYTES).unwrap(),
        input.clone(),
        original,
        pool.clone(),
    )
    .unwrap();
    let p = fresh_producer.plan(208, 16).unwrap();
    fresh
        .publish(1, BTreeMap::from([(p.key().to_string(), p.content())]))
        .unwrap();
    assert!(
        producer
            .prepare(plans[1].clone(), fresh.ticket(p.key()).unwrap())
            .is_err()
    );
    let fresh_product = fresh_producer
        .prepare(p.clone(), fresh.ticket(p.key()).unwrap())
        .unwrap();
    for d in fresh_product.draws().unwrap() {
        let f = d.geometry().material_facts().unwrap();
        assert!(f.same_model_allocation(&models[&d.source]));
    }
    assert_eq!(pool.stats().unwrap().decodes_started, 35);
    drop(products);
    drop(fresh_product);
    assert!(pool.stats().unwrap().retained_bytes > 0);
    fresh.close();
    owner.close();
    assert!(old.model().is_err());
    assert!(models.values().all(|v| v.model().is_err()));
    drop(old);
    drop(removed);
    drop(models);
    let end = pool.stats().unwrap();
    assert_eq!(
        (
            end.retained_bytes,
            end.material_fact_bytes,
            end.live_models,
            end.weak_entries
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(domain.stats().unwrap().bytes, 0);
    println!("MATERIAL_FINAL={}", serde_json::to_string(&end).unwrap());
}
fn snapshot_json(v: &Value) -> Snapshot {
    let a = d2r_assets::source::AssetBytes::new(
        "explicit material-catalog adversary",
        serde_json::to_vec(v).unwrap(),
    );
    Snapshot::admit(&a, a.bytes().len() as u64, a.sha256()).unwrap()
}
#[test]
#[ignore = "requires D2R_MAP_WORKSPACE original materials; CPU only"]
fn actual_catalog_material_and_type_mismatch_rejected() {
    let root = PathBuf::from(std::env::var_os("D2R_MAP_WORKSPACE").unwrap());
    let (input, original) = fixture(&root);
    for mode in 0..2 {
        let mut changed = input.clone();
        for c in &mut changed.catalogs {
            let mut v: Value = serde_json::from_slice(c.materials.bytes()).unwrap();
            for r in v["records"].as_array_mut().unwrap() {
                if mode == 0 {
                    r["modelType"] = json!(0xffff_ffffu32);
                } else {
                    for m in r["materials"].as_array_mut().unwrap() {
                        if mode == 1 {
                            m["material"] = json!("not the original material");
                        } else {
                            m["technique"] = json!("StandardMaterial");
                        }
                    }
                }
            }
            c.materials = snapshot_json(&v);
        }
        let domain = Domain::new();
        let store = SnapshotStore::new(domain.clone()).unwrap();
        let owner = Authority::from_snapshots(
            domain.clone(),
            changed.assembly.sha256(),
            vec![changed.assembly.clone()],
        )
        .unwrap();
        let pool = BankGeometryStore::new(store.clone(), GeometryLimits::default()).unwrap();
        let producer = BankProducer::with_geometry_store(
            owner.source(),
            store,
            StagingBudget::new(MAX_STAGING_BYTES).unwrap(),
            changed,
            original.clone(),
            pool.clone(),
        )
        .unwrap();
        let plan = producer.plan(288, 16).unwrap();
        owner
            .publish(1, BTreeMap::from([(plan.key().into(), plan.content())]))
            .unwrap();
        let err = producer
            .prepare(plan.clone(), owner.ticket(plan.key()).unwrap())
            .err()
            .expect("mismatched source catalog rejected");
        assert!(err.to_string().contains(if mode == 0 {
            "root modelType/catalog join"
        } else {
            "selected material/catalog join"
        }));
        assert_eq!(pool.stats().unwrap().retained_bytes, 0);
        assert_eq!(domain.stats().unwrap().bytes, 0);
    }
}
