//! Source-free authority and malformed-selection controls, not original geometry.
use super::*;
use crate::authority::{Authority, Domain};
use serde_json::json;
fn snap(v: Value) -> Snapshot {
    let a = AssetBytes::new("grunge-test", serde_json::to_vec(&v).unwrap());
    Snapshot::admit(&a, a.bytes().len() as u64, a.sha256()).unwrap()
}
fn row() -> Value {
    json!({"kind":"preset","source":PRESET,"resolvedModel":MODEL,"offset":[400,0,160],"model":{"type":"ModelDefinitionComponent","filename":DECLARED_MODEL,"visibleLayers":1},"transformChain":[{"source":PRESET,"id":42,"entity":"test","transform":null}]})
}
fn preset() -> Value {
    json!({"entities":[{"id":42,"name":"test","components":[null,{"type":"ModelDefinitionComponent","filename":DECLARED_MODEL,"visibleLayers":1}]}]})
}
// Real source transforms cannot be null. For planning arithmetic, use an explicit
// identity component and the same object in fixture origin and fixture selection.
fn fixture() -> (Value, Value) {
    let t = json!({"type":"TransformDefinitionComponent","position":{"x":0,"y":0,"z":0},"orientation":{"x":0,"y":0,"z":0,"w":1},"scale":{"x":1,"y":1,"z":1}});
    let mut r = row();
    r["transformChain"][0]["transform"] = t.clone();
    let mut p = preset();
    p["entities"][0]["components"][0] = t;
    (r, p)
}
fn producer(r: Value, p: Value, loaded: bool) -> (Authority, GrungeProducer) {
    let s = snap(json!({"regionMapOrigin":REGION_ORIGIN,"placements":[r]}));
    let domain = Domain::new();
    let a = Authority::from_snapshots(domain.clone(), s.sha256(), vec![s.clone()]).unwrap();
    let producer = GrungeProducer {
        inner: Arc::new(Producer {
            source: a.source(),
            store: SnapshotStore::new(domain).unwrap(),
            scratch: StagingBudget::new(1).unwrap(),
            selection: s.clone(),
            preset: snap(p),
            original: OriginalInputs {
                models: if loaded {
                    BTreeMap::from([(MODEL.into(), s.clone())])
                } else {
                    BTreeMap::new()
                },
                textures: BTreeMap::new(),
            },
            shaders: ShaderInputs {
                vertex: s.clone(),
                pixel: s,
            },
            facts: [3; 32],
        }),
    };
    (a, producer)
}
#[test]
fn original_chain_and_fixture_anchor_are_distinct() {
    let (r, p) = fixture();
    let (_a, p) = producer(r.clone(), p, true);
    let plan = p.plan().unwrap();
    assert_eq!(plan.inner.selected[0].record, r);
    assert_eq!(
        plan.inner.selected[0].world[3],
        [80. + PRESET_ANCHOR[0], 0., -80. + PRESET_ANCHOR[2], 1.]
    );
}
#[test]
fn missing_known_model_is_not_an_empty_subset() {
    let (r, p) = fixture();
    let (_a, p) = producer(r, p, false);
    assert!(matches!(
        p.plan(),
        Err(Error::Invalid("missing requested original Grunge model"))
    ));
}
#[test]
fn altered_or_missing_original_components_reject() {
    for mode in 0..6 {
        let (mut r, mut p) = fixture();
        match mode {
            0 => {
                r["transformChain"][0]["id"] = json!(99);
            }
            1 => {
                r["model"]["visibleLayers"] = json!(3);
            }
            2 => {
                r["transformChain"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("transform");
            }
            3 => {
                r["transformChain"][0]["transform"] = Value::Null;
            }
            4 => {
                let e = p["entities"][0].clone();
                p["entities"].as_array_mut().unwrap().push(e);
            }
            _ => {
                r["kind"] = json!("generated");
            }
        }
        assert!(validate_chain(&r, &p).is_err());
    }
}
#[test]
fn actual_component_transform_does_not_default_missing_values() {
    let (mut r, p) = fixture();
    r["transformChain"][0]["transform"]
        .as_object_mut()
        .unwrap()
        .remove("position");
    assert!(validate_chain(&r, &p).is_err());
}
#[test]
fn finite_inputs_that_overflow_consumer_reject() {
    let (mut r, p) = fixture();
    r["offset"] = json!([f64::MAX, 0., 0.]);
    let (_a, p) = producer(r, p, true);
    assert!(p.plan().is_err());
}
#[test]
fn same_domain_identity_foreign_epoch_rejects() {
    let (r, p) = fixture();
    let (a, p) = producer(r, p, true);
    let plan = p.plan().unwrap();
    let b = Authority::from_snapshots(
        a.source().domain(),
        a.source().identity(),
        vec![p.inner.selection.clone()],
    )
    .unwrap();
    b.publish(1, BTreeMap::from([(plan.key().into(), plan.content())]))
        .unwrap();
    let t = b.ticket(plan.key()).unwrap();
    assert!(plan.check(&t).is_err());
    a.close();
    assert!(plan.check(&t).is_err());
}
#[test]
fn withdrawn_ticket_never_revives() {
    let (r, p) = fixture();
    let (a, p) = producer(r, p, true);
    let plan = p.plan().unwrap();
    a.publish(1, BTreeMap::from([(plan.key().into(), plan.content())]))
        .unwrap();
    let t = a.ticket(plan.key()).unwrap();
    a.publish(2, BTreeMap::new()).unwrap();
    a.publish(3, BTreeMap::from([(plan.key().into(), plan.content())]))
        .unwrap();
    assert!(plan.check(&t).is_err());
}
#[test]
fn shader_filename_never_authorizes_wrong_bytes() {
    let s = snap(json!("DXBC"));
    assert!(
        ShaderInputs {
            vertex: s.clone(),
            pixel: s
        }
        .check()
        .is_err()
    );
}

#[test]
fn authenticated_other_model_cannot_be_relabelled_as_grunge() {
    let (mut r, mut p) = fixture();
    let other =
        "data/hd/env/model/act1/outdoors/act1_outdoors_rivers/act1_outdoors_river_half02.model";
    r["model"]["filename"] = json!(other);
    p["entities"][0]["components"][1]["filename"] = json!(other);
    // Both authenticated components still match. Only the missing resource join
    // distinguished the original failure from a valid source chain.
    assert!(matches!(
        validate_chain(&r, &p),
        Err(Error::Invalid(
            "exact declared Grunge model to LOD0 resource association"
        ))
    ));
}

#[test]
fn full_canonical_path_is_required_not_basename_or_any_lod() {
    for path in [
        "data/other/grunge_act3_mud01_100.model",
        MODEL,
        "data/hd/env/model/global/grunge/dirt/grunge_act3_mud01_100_lod4.model",
    ] {
        let (mut r, mut p) = fixture();
        r["model"]["filename"] = json!(path);
        p["entities"][0]["components"][1]["filename"] = json!(path);
        assert!(validate_chain(&r, &p).is_err());
    }
    let (r, p) = fixture();
    assert!(validate_chain(&r, &p).is_ok());
}

#[test]
fn declared_known_profile_cannot_be_resolved_away_and_skipped() {
    let (mut r, p) = fixture();
    r["resolvedModel"] = json!("data/unrelated.model");
    let (_a, p) = producer(r, p, true);
    assert!(matches!(
        p.plan(),
        Err(Error::Invalid(
            "exact declared Grunge model to LOD0 resource association"
        ))
    ));
}
