//! Exact ExactCaseAliases/anchor27 original-data CPU comparison, never a GPU test.
use d2r_assets::source::AssetBytes;
use d2r_map::{
    authority::*,
    bank::*,
    bank_geometry::*,
    encoded::{LocalResolver, Reference, Resolver},
    foliage::ShaderInputs,
    riverbank_scene::*,
    snapshot::Snapshot,
    terrain::CatalogInput,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
fn reference(v: &Value) -> Snapshot {
    LocalResolver
        .resolve(&Reference::parse(v).unwrap())
        .unwrap()
}
fn read(p: impl AsRef<Path>) -> Value {
    serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()
}
fn fixture(v: &Value) -> RiverbankInputs {
    RiverbankInputs::load(
        reference(&v["selection"]),
        reference(&v["anchor"]),
        v["catalogs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| CatalogInput {
                assets: reference(&c["assets"]),
                mesh: reference(&c["mesh"]),
                materials: reference(&c["materials"]),
            })
            .collect(),
        reference(&v["lod"]),
        v["documents"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(n, r)| (n.clone(), reference(r)))
            .collect(),
    )
    .unwrap()
}
fn originals(v: &Value) -> OriginalInputs {
    OriginalInputs {
        models: v["models"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(n, r)| (n.clone(), reference(r)))
            .collect(),
        textures: v["textures"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(n, r)| (n.clone(), reference(r)))
            .collect(),
    }
}
fn shaders(v: &Value) -> ShaderInputs {
    let c: Value = serde_json::from_slice(reference(&v["foliageConfig"]).bytes()).unwrap();
    ShaderInputs {
        vertex: reference(&c["shaders"]["vertex"]),
        pixel: reference(&c["shaders"]["pixel"]),
    }
}
fn hex(b: impl AsRef<[u8]>) -> String {
    b.as_ref().iter().map(|v| format!("{v:02x}")).collect()
}
fn terrain_oracle(v: &Value) -> (Vec<u32>, Vec<u32>) {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(v["path"].as_str().unwrap()).unwrap();
    assert_eq!(file.metadata().unwrap().len(), v["bytes"].as_u64().unwrap());
    let mut h = Sha256::new();
    let mut chunk = [0u8; 65536];
    loop {
        let n = file.read(&mut chunk).unwrap();
        if n == 0 {
            break;
        }
        h.update(&chunk[..n]);
    }
    assert_eq!(hex(h.finalize()), v["sha256"].as_str().unwrap());
    file.seek(SeekFrom::Start(0)).unwrap();
    // BMMP2101 adds drawCount after width/height/terrain counts (five words).
    let mut head = [0u8; 28];
    file.read_exact(&mut head).unwrap();
    assert_eq!(&head[..8], b"BMMP2101");
    let word = |at| u32::from_le_bytes(head[at..at + 4].try_into().unwrap()) as usize;
    assert_eq!((word(8), word(12)), (1920, 1080));
    let (nv, ni) = (word(16), word(20));
    file.seek(SeekFrom::Start(28 + 28 * 1536)).unwrap();
    let mut bytes = vec![0u8; nv * 28 + ni * 4];
    file.read_exact(&mut bytes).unwrap();
    let words: Vec<u32> = bytes
        .chunks_exact(4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        .collect();
    (words[..nv * 7].to_vec(), words[nv * 7..].to_vec())
}
#[test]
fn arbitrary_selection_is_not_the_retained_profile() {
    let a = AssetBytes::new("explicit invalid input", b"{}".to_vec());
    let s = Snapshot::admit(&a, 2, a.sha256()).unwrap();
    assert!(RiverbankInputs::load(s.clone(), s.clone(), vec![], s, BTreeMap::new()).is_err());
}
#[test]
#[ignore = "requires D2R_MAP_WORKSPACE and fresh D2R_RIVERBANK_OUTPUT; original sources, no GPU"]
fn original_riverbank_scene_and_lifetime() {
    let root = PathBuf::from(std::env::var_os("D2R_MAP_WORKSPACE").unwrap());
    let out = PathBuf::from(std::env::var_os("D2R_RIVERBANK_OUTPUT").unwrap());
    assert!(!out.exists());
    let config = read(root.join("artifacts/rust-migration192/map/riverbank37/fixture01.json"));
    let inputs = fixture(&config);
    assert_eq!(inputs.placements().len(), 1019);
    let original_selection: Value = serde_json::from_slice(inputs.selection().bytes()).unwrap();
    let normalized: Value = serde_json::from_slice(inputs.assembly().bytes()).unwrap();
    for i in [0usize, 194, 240, 434, 480, 674] {
        assert_eq!(
            inputs.placements()[i].original_record()["model"],
            original_selection["placements"][i]["model"]
        );
        assert_eq!(
            normalized["placements"][i]["model"],
            original_selection["placements"][i]["model"]
        );
    }

    let ids = inputs
        .placements()
        .iter()
        .map(Placement::identity)
        .collect::<BTreeSet<_>>();
    assert_eq!(ids.len(), 1019);
    let mut kinds = BTreeMap::new();
    for p in inputs.placements() {
        *kinds
            .entry(p.original_record()["kind"].as_str().unwrap().to_owned())
            .or_insert(0usize) += 1;
    }
    assert_eq!(
        kinds,
        BTreeMap::from([
            ("preset".into(), 720),
            ("cluster".into(), 296),
            ("original-room-ground".into(), 3)
        ])
    );
    let row = &inputs.placements()[88];
    assert_eq!(
        row.original_record()["transformChain"][0]["id"],
        json!(500304132)
    );
    assert_eq!(row.window(), [32, 16]);
    assert_ne!(
        inputs.placements()[88].identity(),
        inputs.placements()[328].identity()
    );
    assert_eq!(
        inputs.placements()[88].original_model_sha256(),
        inputs.placements()[328].original_model_sha256()
    );
    let domain = Domain::new();
    let store = SnapshotStore::new(domain.clone()).unwrap();
    let geometry = BankGeometryStore::new(store.clone(), GeometryLimits::default()).unwrap();
    let owner = Authority::from_snapshots(
        domain.clone(),
        inputs.assembly().sha256(),
        vec![inputs.assembly().clone()],
    )
    .unwrap();
    let original = originals(&config);
    let sh = shaders(&config);
    let mut missing = original.clone();
    missing
        .models
        .remove(row.original_record()["resolvedModel"].as_str().unwrap());
    assert!(
        inputs
            .producers(
                owner.source(),
                store.clone(),
                StagingBudget::new(MAX_STAGING_BYTES).unwrap(),
                missing,
                sh.clone(),
                geometry.clone()
            )
            .is_err()
    );
    let producer = inputs
        .producers(
            owner.source(),
            store.clone(),
            StagingBudget::new(MAX_STAGING_BYTES).unwrap(),
            original.clone(),
            sh.clone(),
            geometry.clone(),
        )
        .unwrap();
    let terrain = inputs.terrain(owner.source()).unwrap();
    assert_eq!(terrain.inventory().placements, 1019);
    assert_eq!(terrain.inventory().terrain_surfaces, 18);
    assert_eq!(
        terrain.inventory().families.get("StandardMaterial"),
        Some(&417)
    );
    assert_eq!(
        terrain.inventory().families.get("FoliageMaterial"),
        Some(&1016)
    );
    let banks = WINDOWS.map(|w| producer.bank_plan(w).unwrap());
    let foliage = WINDOWS.map(|w| producer.foliage_plan(w).unwrap());
    let mut demands = BTreeMap::new();
    for p in &banks {
        demands.insert(p.key().to_owned(), p.content());
    }
    for p in &foliage {
        demands.insert(p.key().to_owned(), p.content());
    }
    for (i, v) in config["terrainOracles"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        let b = v["bounds"].as_array().unwrap();
        let bounds = d2r_map::terrain::Bounds {
            min_x: b[0].as_f64().unwrap(),
            max_x: b[1].as_f64().unwrap(),
            min_z: b[2].as_f64().unwrap(),
            max_z: b[3].as_f64().unwrap(),
        };
        demands.insert(
            format!("riverbank-terrain-{i}"),
            terrain.demand_content(bounds).unwrap(),
        );
    }
    owner.publish(1, demands.clone()).unwrap();
    let foreign = Authority::from_snapshots(
        domain.clone(),
        inputs.assembly().sha256(),
        vec![inputs.assembly().clone()],
    )
    .unwrap();
    foreign.publish(1, demands.clone()).unwrap();
    assert!(
        producer
            .prepare_bank(banks[0].clone(), foreign.ticket(banks[0].key()).unwrap())
            .is_err()
    );
    let mut terrain_comparisons = Vec::new();
    for (i, v) in config["terrainOracles"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        let b = v["bounds"].as_array().unwrap();
        let bounds = d2r_map::terrain::Bounds {
            min_x: b[0].as_f64().unwrap(),
            max_x: b[1].as_f64().unwrap(),
            min_z: b[2].as_f64().unwrap(),
            max_z: b[3].as_f64().unwrap(),
        };
        let product = terrain
            .prepare(
                owner.ticket(&format!("riverbank-terrain-{i}")).unwrap(),
                bounds,
            )
            .unwrap();
        let (expected, indices) = terrain_oracle(&v["reference"]);
        assert_eq!(product.indices().unwrap(), indices);
        let actual: Vec<u32> = product
            .vertices()
            .unwrap()
            .iter()
            .flatten()
            .map(|x| x.to_bits())
            .collect();
        assert_eq!(actual.len(), expected.len());
        let mut changed = 0usize;
        let mut signed_zero = 0usize;
        let mut max_abs = 0f64;
        for (a, b) in actual.iter().zip(&expected) {
            assert!(f32::from_bits(*a).is_finite() && f32::from_bits(*b).is_finite());
            if a != b {
                changed += 1;
                if (*a & 0x7fff_ffff) == 0 && (*b & 0x7fff_ffff) == 0 {
                    signed_zero += 1;
                }
                max_abs =
                    max_abs.max((f32::from_bits(*a) as f64 - f32::from_bits(*b) as f64).abs());
            }
        }
        assert_eq!(changed, 0, "exact retained terrain vertex words, window {:?}", v["window"]);
        terrain_comparisons.push(json!({"window":v["window"],"vertices":actual.len()/7,"indices":indices.len(),"indicesExact":true,"changedWords":changed,"signedZeroOnlyWords":signed_zero,"maxAbsolute":max_abs,"byteExact":changed==0}));
    }
    let mut products = Vec::new();
    let mut receipts = Vec::new();
    let mut shared: BTreeMap<[u8; 32], GeometryView> = BTreeMap::new();
    let mut all_draw_ids = BTreeSet::new();
    let mut shared_hits = 0usize;
    for (window_index, window) in WINDOWS.iter().enumerate() {
        for family in ["bank", "foliage"] {
            let product = if family == "bank" {
                producer
                    .prepare_bank(
                        banks[window_index].clone(),
                        owner.ticket(banks[window_index].key()).unwrap(),
                    )
                    .unwrap()
            } else {
                producer
                    .prepare_foliage(
                        foliage[window_index].clone(),
                        owner.ticket(foliage[window_index].key()).unwrap(),
                    )
                    .unwrap()
            };
            let oracle = config["oracles"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["profile"] == family && x["window"] == json!(window))
                .unwrap();
            let oracle: Value =
                serde_json::from_slice(reference(&oracle["reference"]).bytes()).unwrap();
            let expected = oracle["draws"].as_array().unwrap();
            let draws = product.draws().unwrap();
            assert_eq!(draws.len(), expected.len(), "{family} {window:?}");
            let mut rows = Vec::new();
            for (d, e) in draws.iter().zip(expected) {
                let v = d.draw().unwrap();
                let p = d.placement().unwrap();
                assert_eq!(v.entity, e["entity"].as_str().unwrap());
                assert_eq!(v.source, e["source"].as_str().unwrap());
                assert_eq!(v.part, e["part"].as_str().unwrap());
                assert_eq!(p.window(), *window);
                assert_eq!(
                    v.geometry().raw().unwrap().count() as u64,
                    e["vertexCount"].as_u64().unwrap()
                );
                assert_eq!(
                    v.geometry().indices().unwrap().len() as u64,
                    e["indexCount"].as_u64().unwrap()
                );
                for i in 0..4 {
                    for j in 0..4 {
                        assert_eq!(
                            (v.world[i][j] as f32).to_bits(),
                            (e["world"][i][j].as_f64().unwrap() as f32).to_bits(),
                            "{family} row{} world{i},{j}",
                            v.instance
                        );
                    }
                }
                let full = v.geometry().source_indices().unwrap();
                let group = v.geometry().topology_group();
                assert_eq!(
                    &full[group[0] as usize..(group[0] + group[1]) as usize],
                    v.geometry().indices().unwrap()
                );
                assert_eq!(
                    v.geometry().material_facts().unwrap().source_sha256(),
                    p.original_model_sha256()
                );
                let physical = v.geometry().physical_id();
                if let Some(old) = shared.get(&physical) {
                    assert!(old.same_allocation(v.geometry()));
                    shared_hits += 1;
                } else {
                    shared.insert(physical, v.geometry().clone());
                }
                let id = d.stable_draw_identity().unwrap();
                assert!(all_draw_ids.insert(id));
                let mut ib = Sha256::new();
                for x in full {
                    ib.update(x.to_le_bytes());
                }
                rows.push(json!({"instance":v.instance,"identity":hex(id),"source":v.source,"part":v.part,"physical":hex(physical),"rawSha256":hex(Sha256::digest(v.geometry().raw().unwrap().bytes())),"fullIBSha256":hex(ib.finalize()),"group":group,"worldF32":v.world.map(|r|r.map(|x|(x as f32).to_bits())),"materialSourceSha256":hex(p.original_model_sha256())}));
            }
            receipts.push(json!({"profile":family,"window":window,"draws":rows,"excluded":product.exclusions().unwrap()}));
            products.push(product);
        }
    }
    assert_eq!(all_draw_ids.len(), 1433);
    assert!(shared_hits > 1000);
    let before = geometry.stats().unwrap();
    let repeated = producer
        .prepare_bank(banks[0].clone(), owner.ticket(banks[0].key()).unwrap())
        .unwrap();
    assert_eq!(
        geometry.stats().unwrap().decodes_started,
        before.decodes_started
    );
    let held = products[0].draws().unwrap().remove(0);
    let raw = held.draw().unwrap().geometry().raw().unwrap();
    let held_bytes = raw.bytes().len();
    drop(repeated);
    drop(shared);
    drop(products);
    assert!(held.draw().is_ok());
    owner.publish(2, BTreeMap::new()).unwrap();
    assert!(held.draw().is_err());
    assert_eq!(raw.bytes().len(), held_bytes);
    assert!(
        producer
            .prepare_bank(
                banks[0].clone(),
                owner
                    .ticket(banks[0].key())
                    .unwrap_or_else(|_| foreign.ticket(banks[0].key()).unwrap())
            )
            .is_err()
    );
    drop(held);
    assert_eq!(domain.stats().unwrap().bytes, 0);
    assert!(geometry.stats().unwrap().retained_bytes > 0);
    drop(raw);
    assert_eq!(geometry.stats().unwrap().retained_bytes, 0);
    owner.close();
    assert!(inputs.terrain(owner.source()).is_err());
    let result = json!({"profile":PROFILE,"selectionSha256":SELECTION_SHA,"assemblySha256":hex(inputs.assembly().sha256()),"placements":1019,"kinds":kinds,"terrain":terrain.inventory(),"terrainComparisons":terrain_comparisons,"drawCount":1433,"physicalMeshes":before.live_meshes,"decodedModels":before.decodes_started,"retainedPhysicalBytes":before.retained_bytes,"sharedHits":shared_hits,"records":receipts,"finalPhysicalBytes":0,"finalDomainBytes":0,"qualifications":["original model/placement facts; authored selection/rebase/anchor","normal cofactor versus retained NumPy signed-zero qualification unchanged","no source frame/full banks/shader/world/GPU readiness"]});
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(
        out.join("result.json"),
        serde_json::to_vec_pretty(&result).unwrap(),
    )
    .unwrap();
    println!(
        "PASS Selection29/anchor27 1019 placements, 417 Standard +1016 Foliage source draws, shared physical owners, current ticket and final release"
    );
}
