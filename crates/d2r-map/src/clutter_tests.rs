use super::*;
use crate::authority::{Authority, Domain};
use serde_json::json;
fn snapshot(v: Value) -> Snapshot {
    let b = AssetBytes::new("test", serde_json::to_vec(&v).unwrap());
    Snapshot::admit(&b, b.bytes().len() as u64, b.sha256()).unwrap()
}
#[test]
fn declaration_and_physical_both_required() {
    let mut r = supported_models();
    assert!(validate_requests(&r, &[]).is_ok());
    r[0].physical = r[1].physical.clone();
    assert!(validate_requests(&r, &[]).is_err());
    r = supported_models();
    r[0].declared = "data/unrelated.model".into();
    assert!(validate_requests(&r, &[]).is_err());
}
#[test]
fn explicit_subsets_and_qualities_no_default() {
    let r = supported_models();
    assert!(validate_requests(&r[..1], &[]).is_ok());
    assert!(validate_requests(&[], &[]).is_err());
    assert!(validate_requests(&[r[0].clone(), r[0].clone()], &[]).is_err());
    assert!(validate_requests(&r, &[Quality::Ultra, Quality::Ultra]).is_err());
}
#[test]
fn missing_backscatter_rule_only_exact_grass() {
    let p = &profile::MODELS[2];
    let m = &p.meshes[0];
    let mut maps = model::TextureMaps::new();
    for (n, v, f) in m.maps {
        if !f {
            maps.insert(n.to_string(), v.to_string());
        }
    }
    let out = map_requests(p, m, &maps).unwrap();
    assert_eq!(out[3].2, MapOrigin::ProvenGrassMissingBackscatter);
    assert!(map_requests(&profile::MODELS[0], m, &maps).is_err());
    maps.insert("BackscatterTexture".into(), "data/unknown.texture".into());
    assert!(map_requests(p, m, &maps).is_err());
}
#[test]
fn ordinary_map_missing_or_relabel_rejects() {
    let p = &profile::MODELS[0];
    let m = &p.meshes[0];
    let mut maps = model::TextureMaps::new();
    assert!(map_requests(p, m, &maps).is_err());
    for (n, v, _) in m.maps {
        maps.insert(n.to_string(), v.to_string());
    }
    assert!(map_requests(p, m, &maps).is_ok());
    maps.insert("NormalTexture".into(), m.maps[0].1.into());
    assert!(map_requests(p, m, &maps).is_err());
}
#[test]
fn descriptive_branches_do_not_select_mode() {
    let f = MaterialFields {
        alpha_threshold_enabled: Some(SourceScalar {
            original_kind: 19,
            bits: 1,
        }),
        alpha_threshold: None,
        is_double_sided: None,
    };
    let a = alternatives(&f, true).unwrap();
    assert_eq!(a[0].pixel_family, "alpha_threshold_velocity_p");
    assert_eq!(a[1].pixel_family, "foliage_p");
    assert_eq!(a[1].pixel_options, [(30, 0), (32, 1)]);
    let f = MaterialFields {
        alpha_threshold_enabled: Some(SourceScalar {
            original_kind: 19,
            bits: 0,
        }),
        ..f
    };
    let a = alternatives(&f, false).unwrap();
    assert_eq!(a[0].pixel_family, "models_p");
    assert_eq!(a[0].vertex_options, [(12, 0)]);
}
#[test]
fn threshold_missing_invalid_not_default() {
    for field in [
        None,
        Some(SourceScalar {
            original_kind: 10,
            bits: 1,
        }),
        Some(SourceScalar {
            original_kind: 19,
            bits: 2,
        }),
    ] {
        let f = MaterialFields {
            alpha_threshold_enabled: field,
            alpha_threshold: None,
            is_double_sided: None,
        };
        assert!(alternatives(&f, false).is_err());
    }
}
#[test]
fn biome_metadata_requires_fields_and_explicit_quality() {
    let r = &supported_models()[..1];
    let c = json!({"type":"Clutter","ModelFilename":r[0].declared,"Density":0,"RotationMax":180,"Scale":{"x":1,"y":2},"Sink":{"x":0,"y":1},"IsFloorModel":true});
    let mut v = json!({"terrainDataLow":{"terrainLayers":[{"name":"test","ClutterDensity":0.5,"Clutter":[c]}]}});
    let b = snapshot(v.clone());
    assert!(biome_rows(&b, r, &[]).unwrap().is_empty());
    assert_eq!(
        biome_rows(&b, r, &[Quality::Low]).unwrap()[0].component["Density"],
        0
    );
    assert!(biome_rows(&b, r, &[Quality::Ultra]).is_err());
    v["terrainDataLow"]["terrainLayers"][0]["Clutter"][0]
        .as_object_mut()
        .unwrap()
        .remove("ModelFilename");
    assert!(biome_rows(&snapshot(v), r, &[Quality::Low]).is_err());
}
#[test]
fn current_authority_not_content_hash() {
    let b = snapshot(json!({}));
    let d = Domain::new();
    let a = Authority::from_snapshots(d.clone(), b.sha256(), vec![b.clone()]).unwrap();
    let foreign = Authority::from_snapshots(d.clone(), b.sha256(), vec![b.clone()]).unwrap();
    let p = Arc::new(Producer {
        source: a.source(),
        store: SnapshotStore::new(d).unwrap(),
        scratch: StagingBudget::new(1).unwrap(),
        original: OriginalInputs {
            models: BTreeMap::new(),
            textures: BTreeMap::new(),
        },
        biome: b,
    });
    let plan = ClutterPlan {
        inner: Arc::new(Plan {
            producer: p,
            requested: vec![],
            rows: vec![],
            content: [4; 32],
        }),
    };
    let demand = BTreeMap::from([(plan.key().into(), plan.content())]);
    a.publish(1, demand.clone()).unwrap();
    foreign.publish(1, demand).unwrap();
    let t = a.ticket(plan.key()).unwrap();
    assert!(plan.check(&t).is_ok());
    assert!(plan.check(&foreign.ticket(plan.key()).unwrap()).is_err());
    a.publish(2, BTreeMap::new()).unwrap();
    assert!(plan.check(&t).is_err());
    a.publish(3, BTreeMap::from([(plan.key().into(), plan.content())]))
        .unwrap();
    assert!(plan.check(&t).is_err());
    a.close();
    assert!(plan.check(&foreign.ticket(plan.key()).unwrap()).is_err());
}

#[test]
fn threshold_raw20_has_no_source_vertex_color_option() {
    let f = MaterialFields {
        alpha_threshold_enabled: Some(SourceScalar {
            original_kind: 19,
            bits: 1,
        }),
        alpha_threshold: None,
        is_double_sided: None,
    };
    let a = alternatives(&f, false).unwrap();
    assert_eq!(a[0].vertex_options, [(12, 0)]);
    assert_eq!(a[1].vertex_options, [(12, 0)]);
    assert_eq!(a[0].pixel_options, [(30, 1)]);
    assert_eq!(a[1].pixel_options, [(30, 0), (32, 1)]);
}
