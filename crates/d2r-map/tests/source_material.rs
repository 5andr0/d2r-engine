//! Provider33 uses the established Request29 fixture setup; no second decoder or device run.
use d2r_assets::source::AssetBytes;
use d2r_map::{
    authority::*,
    bank::*,
    bank_geometry::*,
    bank_scene::*,
    encoded::{LocalResolver, Reference, Resolver},
    snapshot::Snapshot,
    source_material::*,
    source_request::*,
    terrain::{CatalogInput, SceneInput},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

fn read(p: impl AsRef<Path>) -> Value {
    serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()
}
fn reference(v: &Value) -> Snapshot {
    LocalResolver
        .resolve(&Reference::parse(v).unwrap())
        .unwrap()
}
fn pinned(p: &Path, sha: &str) -> Snapshot {
    let a = AssetBytes::new(p.display().to_string(), std::fs::read(p).unwrap());
    Snapshot::admit(&a, a.bytes().len() as u64, parse_sha(sha).unwrap()).unwrap()
}
fn evidence(root: &Path) -> RequestEvidence {
    let c = root.join("artifacts/rust-migration192/shader/material-request29-consult");
    let p = root.join("artifacts/synchronous-water/props20");
    RequestEvidence {
        approval: pinned(&c.join("APPROVAL29.json"), APPROVAL_SHA),
        exact_inputs: pinned(&c.join("EXACT-INPUTS29.json"), EXACT_INPUTS_SHA),
        proof: pinned(&p.join("request-proof.json"), PROOF_SHA),
        source_audit: pinned(&p.join("source-audit.json"), AUDIT_SHA),
        layouts: [
            "fieldstone06_lod0.json",
            "rock_river01_lod0.json",
            "stone01_lod0.json",
        ]
        .into_iter()
        .zip(LAYOUT_SHAS)
        .map(|(n, h)| pinned(&p.join("layout-audit").join(n), h))
        .collect::<Vec<_>>()
        .try_into()
        .unwrap(),
    }
}
fn fixture(root: &Path) -> (SceneInput, OriginalInputs, Snapshot) {
    let c = read(root.join("artifacts/rust-migration192/map/slice08/oracle01/input.json"));
    let s: Value = serde_json::from_slice(reference(&c["sceneInput"]).bytes()).unwrap();
    (
        SceneInput {
            assembly: reference(&s["assembly"]),
            anchor: reference(&s["anchor"]),
            catalogs: s["catalogs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| CatalogInput {
                    assets: reference(&c["assets"]),
                    mesh: reference(&c["mesh"]),
                    materials: reference(&c["materials"]),
                })
                .collect(),
        },
        OriginalInputs {
            models: c["models"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), reference(&v["reference"])))
                .collect(),
            textures: c["textures"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), reference(&v["reference"])))
                .collect(),
        },
        pinned(
            &root.join(
                "artifacts/ice-blast-worker/model-lod-source01/source/data/hd/model_lod_desc.bin",
            ),
            ORIGINAL_LOD_TABLE_SHA,
        ),
    )
}
fn sha(v: &Value) -> String {
    format!("{:x}", Sha256::digest(serde_json::to_vec(v).unwrap()))
}

#[test]
#[ignore = "requires exact D2R_MAP_WORKSPACE source334 corpus and pinned Props20 evidence; CPU only"]
fn actual_334_initial_material_scalars_and_lifetimes() {
    let root =
        PathBuf::from(std::env::var_os("D2R_MAP_WORKSPACE").expect("explicit fixture workspace"));
    let scalar_dir = root.join("artifacts/rust-migration192/review/material-bank32");
    let scalar_evidence = InitialScalarEvidence {
        scalar_manifest_snapshot: pinned(&scalar_dir.join("FROZEN-SOURCE32.json"), SCALAR_MANIFEST_SHA),
        scalar_checks_snapshot: pinned(&scalar_dir.join("CHECK32.json"), SCALAR_CHECKS_SHA),
        scalar_result_snapshot: pinned(&scalar_dir.join("RESULT32.json"), SCALAR_RESULT_SHA),
    };
    let scalar_checks: Value =
        serde_json::from_slice(scalar_evidence.scalar_checks_snapshot.bytes()).unwrap();
    let scalar_profile = RetainedStandardFreshInitial16::load(scalar_evidence.clone()).unwrap();
    assert_eq!(scalar_profile.payload_bytes(), 64);
    let wrong = AssetBytes::new("changed scalar evidence", b"{}".to_vec());
    let wrong = Snapshot::admit(&wrong, 2, wrong.sha256()).unwrap();
    for i in 0..3 {
        let mut e = scalar_evidence.clone();
        match i {
            0 => e.scalar_manifest_snapshot = wrong.clone(),
            1 => e.scalar_checks_snapshot = wrong.clone(),
            _ => e.scalar_result_snapshot = wrong.clone(),
        };
        assert!(RetainedStandardFreshInitial16::load(e).is_err());
    }
    let e = evidence(&root);
    let proof: Value = serde_json::from_slice(e.proof.bytes()).unwrap();
    let approval: Value = serde_json::from_slice(e.approval.bytes()).unwrap();
    let profile = RetainedSplitPrefixV1::load(e.clone()).unwrap();
    assert_eq!(profile.proof_sha256(), parse_sha(PROOF_SHA).unwrap());
    assert_eq!(
        profile.settings_context(),
        &approval["known_harness_inputs"]
    );
    assert_eq!(profile.proof_limits(), &proof["limits"]);
    // Every evidence input is independently pinned, not just the outer approval.
    let a = AssetBytes::new("explicit changed evidence", b"{}".to_vec());
    let bad = Snapshot::admit(&a, 2, a.sha256()).unwrap();
    for i in 0..7 {
        let mut changed = e.clone();
        match i {
            0 => changed.approval = bad.clone(),
            1 => changed.exact_inputs = bad.clone(),
            2 => changed.proof = bad.clone(),
            3 => changed.source_audit = bad.clone(),
            n => changed.layouts[n - 4] = bad.clone(),
        }
        assert!(RetainedSplitPrefixV1::load(changed).is_err());
    }
    let (input, originals, table) = fixture(&root);
    let assembly: Value = serde_json::from_slice(input.assembly.bytes()).unwrap();
    let windows = [(288, 16, 112), (208, 16, 99), (208, 32, 123)];
    let oracles = windows.map(|(x, z, _)| {
        read(root.join(format!(
            "artifacts/rust-migration192/map/slice08/actual06/{x}-{z}-comparison.json"
        )))
    });
    let mut presets = BTreeMap::new();
    for oracle in &oracles {
        for row in oracle["draws"].as_array().unwrap() {
            for link in
                assembly["placements"][row["instance"].as_u64().unwrap() as usize]["transformChain"]
                    .as_array()
                    .unwrap()
            {
                let name = link["source"].as_str().unwrap();
                presets.entry(name.to_string()).or_insert_with(|| {
                    let r = &assembly["sources"][name];
                    pinned(
                        Path::new(r["path"].as_str().unwrap()),
                        r["sha256"].as_str().unwrap(),
                    )
                });
            }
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
        originals.clone(),
        pool.clone(),
    )
    .unwrap();
    let plans = windows.map(|(x, z, _)| producer.plan(x, z).unwrap());
    let demands = plans
        .iter()
        .map(|p| (p.key().to_string(), p.content()))
        .collect::<BTreeMap<_, _>>();
    owner.publish(1, demands.clone()).unwrap();
    let products = plans
        .iter()
        .map(|p| {
            Arc::new(
                producer
                    .prepare(p.clone(), owner.ticket(p.key()).unwrap())
                    .unwrap(),
            )
        })
        .collect::<Vec<_>>();
    let baseline = pool.stats().unwrap();
    let bytes = domain.stats().unwrap().bytes;
    let mut associations = Vec::new();
    let mut scalars = Vec::new();
    let mut first_scalar = BTreeMap::<usize, InitialScalarView>::new();
    let mut shared_scalar_views = 0usize;
    let mut scenes = Vec::new();
    let mut counts = BTreeMap::new();
    let mut report = Vec::new();
    let mut first_by_case = BTreeMap::<usize, RequestWitness>::new();
    let mut shared_cases = 0;
    for ((product, plan), ((x, z, total), oracle)) in products
        .iter()
        .zip(&plans)
        .zip(windows.into_iter().zip(&oracles))
    {
        assert_eq!(product.draws().unwrap().len(), total);
        let requests = oracle["draws"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| DrawRequest {
                placement_index: r["instance"].as_u64().unwrap() as u32,
                part: r["part"].as_str().unwrap().into(),
            })
            .collect();
        let ticket = owner.ticket(plan.key()).unwrap();
        let scene = BankSceneSource::admit(
            product.clone(),
            JoinSources::from_original_catalog_prefabs(table.clone(), presets.clone()).unwrap(),
            requests,
            &owner.source(),
            &ticket,
        )
        .unwrap();
        for n in 0..scene.len() {
            let request = SourceRequestInput::from_draw(scene.draw(n).unwrap()).unwrap();
            let id = request.identity().unwrap();
            let expected = approval["rows"].as_array().unwrap().iter().find(|r| {
                r["source_uri"].as_str() == Some(id.physical_model())
                    && r["source_mesh_name"].as_str() == Some(id.request().part.as_str())
            });
            let association = profile
                .clone()
                .associate(&request, RequestSettings::RetainedSplitPrefixV1)
                .unwrap();
            association.require_input(&request.clone()).unwrap();
            let scalar = scalar_profile.clone().derive(&association).unwrap();
            scalar.require_input(&request).unwrap();
            match (&scalar, &association) {
                (ScalarAssociation::Supported(v), Association::Matched(w)) => {
                    assert_eq!(v.witness().record().unwrap(), w.record().unwrap());
                    assert_eq!(v.case_ordinal(), w.case_ordinal());
                    assert_eq!(v.profile_id(), SCALAR_PROFILE);
                    assert_eq!(v.source_proof_sha256(), parse_sha(SCALAR_MANIFEST_SHA).unwrap());
                    let observed = v
                        .bytes()
                        .unwrap()
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>();
                    assert_eq!(
                        observed,
                        scalar_checks["cases"][w.case_ordinal() - 4]["fresh_construction_scalar_block_hex"]
                    );
                    let metadata = v.upload_evidence().unwrap();
                    assert_eq!(metadata.copy_bytes(), 16);
                    assert_eq!(metadata.original_allocation_alignment(), 256);
                    assert!(metadata.conditional_mapping().contains("ONLY"));
                    assert!(metadata.scope().contains("no helper success"));
                    if let Some(first) = first_scalar.get(&v.case_ordinal()) {
                        assert!(v.same_payload_allocation(first));
                        assert!(std::ptr::eq(v.bytes().unwrap(), first.bytes().unwrap()));
                        shared_scalar_views += 1;
                    } else {
                        first_scalar.insert(v.case_ordinal(), v.clone());
                    }
                }
                (ScalarAssociation::Unsupported(v), Association::Unsupported(u)) => {
                    assert_eq!(v.reason(), u.reason())
                }
                _ => panic!("initial scalar complete row accounting changed"),
            }
            // Equal source/draw bytes are insufficient to transfer an input capture.
            let separate = SourceRequestInput::from_draw(scene.draw(n).unwrap()).unwrap();
            assert!(association.require_input(&separate).is_err());
            assert!(scalar.require_input(&separate).is_err());
            if let ScalarAssociation::Supported(v) = &scalar {
                assert!(v.require_input(&separate).is_err());
            }
            match (&association, expected) {
                (Association::Matched(w), Some(expected)) => {
                    let ordinal = expected["proof_case_zero_based"].as_u64().unwrap() as usize;
                    assert_eq!(w.case_ordinal(), ordinal);
                    assert_eq!(w.record().unwrap(), &proof["cases"][ordinal]);
                    assert_eq!(w.requests().unwrap(), &proof["cases"][ordinal]["requests"]);
                    assert_eq!(
                        w.resolver_results().unwrap(),
                        &proof["cases"][ordinal]["resolved"]
                    );
                    assert_eq!(w.settings_id(), PROFILE);
                    *counts.entry(ordinal).or_insert(0usize) += 1;
                    if let Some(first) = first_by_case.get(&ordinal) {
                        assert!(w.same_case_allocation(first));
                        shared_cases += 1;
                    } else {
                        first_by_case.insert(ordinal, w.clone());
                    }
                    for setting in [
                        RequestSettings::Unavailable,
                        RequestSettings::DiagnosticModelTypeOverride(0),
                        RequestSettings::DiagnosticModelTypeOverride(32),
                    ] {
                        match profile.associate(&request, setting).unwrap() {
                            Association::Unsupported(u) => {
                                assert_eq!(u.reason(), UnsupportedReason::SettingsNotProved);
                                u.check().unwrap();
                                let unknown = profile.associate(&request, setting).unwrap();
                                assert!(matches!(
                                    scalar_profile.derive(&unknown).unwrap(),
                                    ScalarAssociation::Unsupported(_)
                                ));
                            }
                            _ => panic!("unknown or override setting matched"),
                        }
                    }
                    report.push(json!({"window":[x,z],"instance":id.request().placement_index,"part":id.request().part,
                        "case":ordinal,"source":id.physical_model(),"recordSHA256":sha(w.record().unwrap()),
                        "scalar16Hex":match &scalar{ScalarAssociation::Supported(v)=>v.bytes().unwrap().iter().map(|b|format!("{b:02x}")).collect::<String>(),_=>unreachable!()},
                        "source32SHA256":SCALAR_MANIFEST_SHA,"scope":"conditional fresh initial scalar substage"}));
                }
                (Association::Unsupported(u), None) => {
                    assert_eq!(u.reason(), UnsupportedReason::SourceCaseNotRetained);
                    u.check().unwrap();
                }
                _ => panic!("request complete reporting differs from exact source oracle"),
            }
            scalars.push(scalar);
            associations.push(association);
        }
        scenes.push(scene);
    }
    assert_eq!(counts, BTreeMap::from([(4, 1), (5, 1), (6, 29), (7, 13)]));
    assert_eq!(associations.len(), 334);
    assert_eq!(
        associations
            .iter()
            .filter(|a| matches!(a, Association::Unsupported(_)))
            .count(),
        290
    );
    assert_eq!(shared_cases, 40);
    assert_eq!(shared_scalar_views, 40);
    assert_eq!(first_scalar.len(), 4);
    assert_eq!(scalars.len(), 334);
    assert_eq!(
        scalars
            .iter()
            .filter(|v| matches!(v, ScalarAssociation::Unsupported(_)))
            .count(),
        290
    );
    assert_eq!(
        pool.stats().unwrap().decodes_started,
        baseline.decodes_started
    );
    assert_eq!(
        pool.stats().unwrap().retained_bytes,
        baseline.retained_bytes
    );
    assert_eq!(domain.stats().unwrap().bytes, bytes);
    // Separate same-identity source epoch reuses physical storage, never witness authority.
    let foreign = Authority::from_snapshots(
        domain.clone(),
        input.assembly.sha256(),
        vec![input.assembly.clone()],
    )
    .unwrap();
    foreign.publish(1, demands.clone()).unwrap();
    let fp = BankProducer::with_geometry_store(
        foreign.source(),
        store.clone(),
        StagingBudget::new(MAX_STAGING_BYTES).unwrap(),
        input,
        originals,
        pool.clone(),
    )
    .unwrap();
    let p = fp.plan(288, 16).unwrap();
    let ft = foreign.ticket(p.key()).unwrap();
    let prod = Arc::new(fp.prepare(p, ft.clone()).unwrap());
    let original = associations[..112]
        .iter()
        .find(|a| {
            matches!(a, Association::Matched(_))
                && a.input().identity().unwrap().assembly_sha256() == owner.source().identity()
        })
        .unwrap();
    // Pick the corresponding request from the first window, whose identity remains current.
    let req = original.input().identity().unwrap().request().clone();
    let fs = BankSceneSource::admit(
        prod,
        JoinSources::from_original_catalog_prefabs(table, presets).unwrap(),
        vec![req],
        &foreign.source(),
        &ft,
    )
    .unwrap();
    let fi = SourceRequestInput::from_draw(fs.draw(0).unwrap()).unwrap();
    assert!(original.require_input(&fi).is_err());
    let old_scalar = scalars
        .iter()
        .find(|v| matches!(v, ScalarAssociation::Supported(_)))
        .unwrap();
    assert!(old_scalar.require_input(&fi).is_err());
    let fa = profile
        .associate(&fi, RequestSettings::RetainedSplitPrefixV1)
        .unwrap();
    fa.check().unwrap();
    let foreign_scalar = scalar_profile.derive(&fa).unwrap();
    foreign_scalar.check_current().unwrap();
    assert!(foreign_scalar.require_input(original.input()).is_err());
    foreign.close();
    assert!(foreign_scalar.check_current().is_err());
    assert!(scalar_profile.derive(&fa).is_err());
    old_scalar.check_current().unwrap();
    assert!(fa.check().is_err());
    original.check().unwrap();
    assert_eq!(
        pool.stats().unwrap().decodes_started,
        baseline.decodes_started
    );
    drop((foreign_scalar, fa, fi, fs, fp, foreign));
    let mut reduced = demands;
    reduced.remove(plans[0].key());
    owner.publish(2, reduced).unwrap();
    assert!(associations[..112].iter().all(|a| a.check().is_err()));
    assert!(associations[112..].iter().all(|a| a.check().is_ok()));
    assert!(scalars[..112].iter().all(|a| a.check_current().is_err()));
    assert!(scalars[112..].iter().all(|a| a.check_current().is_ok()));
    for a in &associations[..112] {
        assert!(scalar_profile.derive(a).is_err());
    }
    drop((
        products,
        scenes,
        producer,
        first_by_case,
        first_scalar,
        scalar_profile,
    ));
    assert!(pool.stats().unwrap().retained_bytes > 0);
    owner.close();
    assert!(associations.iter().all(|a| a.check().is_err()));
    assert!(scalars.iter().all(|a| a.check_current().is_err()));
    for s in &scalars {
        if let ScalarAssociation::Supported(v) = s {
            assert!(v.bytes().is_err());
            assert!(v.upload_evidence().is_err());
        }
    }
    drop(associations);
    assert!(
        pool.stats().unwrap().retained_bytes > 0,
        "scalar views retain physical owners after request bundle drop"
    );
    assert!(domain.stats().unwrap().bytes > 0);
    drop(scalars);
    assert_eq!(pool.stats().unwrap().retained_bytes, 0);
    assert_eq!(domain.stats().unwrap().bytes, 0);
    println!(
        "SOURCE_MATERIAL334 scalar16=exact shared_payload_bytes=64 matched=44 cases=4 unsupported=290 shared_case_views=40 decodes={} final_physical_bytes=0 final_domain_bytes=0",
        baseline.decodes_started
    );
    if let Some(path) = std::env::var_os("D2R_MAP_MATERIAL_OUTPUT") {
        assert!(!Path::new(&path).exists(), "fresh scalar receipt path");
        std::fs::write(
            path,
            serde_json::to_vec_pretty(
                &json!({"matched":44,"unsupported":290,"caseCounts":counts,"draws":report,
            "profile":SCALAR_PROFILE,"requestProofSHA256":PROOF_SHA,"source32SHA256":SCALAR_MANIFEST_SHA,
                "sharedPayloadBytes":64,"sharedPayloadViews":shared_scalar_views,"decodeBaseline":baseline.decodes_started,
                "noAdditionalModelDecode":true,"finalPhysicalBytes":0,"finalDomainBytes":0,"conditionalInitialSubstageOnly":true,
                "noHelperSuccessCurrentStateFullBankShaderOrReadyAuthority":true}),
            )
            .unwrap(),
        )
        .unwrap();
    }
}
