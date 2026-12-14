use d2r_assets::source::AssetBytes;
use d2r_map::{authority::*, snapshot::Snapshot, terrain::*};
use serde_json::{Value, json};
use std::collections::BTreeMap;
fn snap(b: Vec<u8>) -> Snapshot {
    let a = AssetBytes::new("logical-source-fixture", b);
    Snapshot::admit(&a, a.bytes().len() as u64, a.sha256()).unwrap()
}
fn js(v: &Value) -> Snapshot {
    snap(serde_json::to_vec(v).unwrap())
}
struct Fixture {
    assembly: Value,
    asset: Value,
    material: Value,
    anchor: Value,
    mesh: Vec<u8>,
}
fn transform(x: f64) -> Value {
    json!({"position":{"x":x,"y":0,"z":0},"orientation":{"x":0,"y":0,"z":0,"w":1},"scale":{"x":1,"y":1,"z":1},"inheritOnlyPosition":false})
}
fn fixture() -> Fixture {
    let mut mesh = Vec::new();
    for v in [
        0f32, 0., 0., 2., 0., 0., 0., 0., 2., 0., 1., 0., 0., 1., 0., 0., 1., 0.,
    ] {
        mesh.extend(v.to_le_bytes())
    }
    for i in [0u32, 1, 2] {
        mesh.extend(i.to_le_bytes())
    }
    Fixture {
        assembly: json!({"placements":[{"resolvedModel":"data/model","model":{"visibleLayers":1},"transformChain":[{"transform":transform(0.)}],"offsetWorld":[0,0,0],"placement":{"kind":"tile"}}],"roomGround":[]}),
        asset: json!({"parts":[{"source":"data/model","name":"part","renderLayer":1,"positions":{"offset":0,"count":9,"type":"float32"},"normals":{"offset":36,"count":9,"type":"float32"},"indices":{"offset":72,"count":3,"type":"uint32"}}]}),
        material: json!({"records":[{"source":"data/model","sourceSHA256":"00".repeat(32),"materials":[{"mesh":"part","technique":"TerrainMaterial"}]}]}),
        anchor: json!({"anchor":[3,0,3,0]}),
        mesh,
    }
}
impl Fixture {
    fn input(&self) -> SceneInput {
        SceneInput {
            assembly: js(&self.assembly),
            anchor: js(&self.anchor),
            catalogs: vec![CatalogInput {
                assets: js(&self.asset),
                mesh: snap(self.mesh.clone()),
                materials: js(&self.material),
            }],
        }
    }
}
fn open(input: SceneInput) -> (Authority, Result<TerrainScene>) {
    let a = Authority::from_snapshots(
        Domain::new(),
        input.assembly.sha256(),
        vec![input.assembly.clone()],
    )
    .unwrap();
    let s = TerrainScene::new(a.source(), input);
    (a, s)
}
fn bounds() -> Bounds {
    Bounds {
        min_x: -100.,
        max_x: 100.,
        min_z: -100.,
        max_z: 100.,
    }
}
fn output(a: &Authority, s: &TerrainScene, b: Bounds) -> TerrainGeometry {
    a.publish(
        1,
        BTreeMap::from([("fixture".into(), s.demand_content(b).unwrap())]),
    )
    .unwrap();
    s.prepare(a.ticket("fixture").unwrap(), b).unwrap()
}
#[test]
fn source_triangle_exact() {
    let (a, s) = open(fixture().input());
    let g = output(&a, &s.unwrap(), bounds());
    assert_eq!(g.indices().unwrap(), [0, 1, 2]);
    assert_eq!(g.vertices().unwrap()[1], [2., 0., 0., 0., 0., 1., 0.]);
}
#[test]
fn reverse_chain_offset_anchor_once() {
    let mut f = fixture();
    f.assembly["placements"][0]["transformChain"] =
        json!([{"transform":transform(1.)},{"transform":transform(2.)}]);
    f.assembly["placements"][0]["offsetWorld"] = json!([10, 0, 0]);
    f.assembly["placements"][0]["placement"]["kind"] = json!("preset");
    let (a, s) = open(f.input());
    let g = output(&a, &s.unwrap(), bounds());
    assert_eq!(&g.vertices().unwrap()[0][..3], &[16., 0., 3.]);
}
#[test]
fn nonuniform_normal_uses_inverse_transpose() {
    let mut f = fixture();
    f.assembly["placements"][0]["transformChain"][0]["transform"]["scale"]["x"] = json!(2);
    for at in [36usize, 48, 60] {
        f.mesh[at..at + 4].copy_from_slice(&1f32.to_le_bytes());
    }
    let (a, s) = open(f.input());
    let g = output(&a, &s.unwrap(), bounds());
    assert_eq!(
        &g.vertices().unwrap()[0][4..],
        &[(1f64 / 5f64.sqrt()) as f32, (2f64 / 5f64.sqrt()) as f32, 0.]
    );
}
#[test]
fn hidden_layer_is_inventoried_not_drawn() {
    let mut f = fixture();
    f.assembly["placements"][0]["model"]["visibleLayers"] = json!(2);
    let (a, s) = open(f.input());
    let s = s.unwrap();
    assert_eq!(s.inventory().visible_parts, 0);
    assert!(output(&a, &s, bounds()).vertices().unwrap().is_empty());
}
#[test]
fn missing_source_model_rejects_even_hidden() {
    let mut f = fixture();
    f.asset["parts"] = json!([]);
    f.assembly["placements"][0]["model"]["visibleLayers"] = json!(0);
    assert!(open(f.input()).1.is_err());
}
#[test]
fn missing_material_inventory_rejects() {
    let mut f = fixture();
    f.material["records"] = json!([]);
    assert!(open(f.input()).1.is_err());
}
#[test]
fn index_outside_source_rejects() {
    let mut f = fixture();
    f.mesh[72..76].copy_from_slice(&3u32.to_le_bytes());
    assert!(open(f.input()).1.is_err());
}
#[test]
fn unsupported_position_type_rejects() {
    let mut f = fixture();
    f.asset["parts"][0]["positions"]["type"] = json!("packed-unknown");
    assert!(open(f.input()).1.is_err());
}
#[test]
fn source_span_overflow_rejects() {
    let mut f = fixture();
    f.asset["parts"][0]["positions"]["offset"] = json!(u64::MAX);
    assert!(open(f.input()).1.is_err());
}
#[test]
fn zero_normal_rejects() {
    let mut f = fixture();
    f.mesh[36..72].fill(0);
    assert!(open(f.input()).1.is_err());
}
#[test]
fn singular_transform_rejects() {
    let mut f = fixture();
    f.assembly["placements"][0]["transformChain"][0]["transform"]["scale"]["y"] = json!(0);
    assert!(open(f.input()).1.is_err());
}
/// An inheritOnlyPosition link is composed when the links outside it have an
/// identity 3x3 part (full and position-only inheritance agree), and refused under a rotating or scaling parent.
#[test]
fn inherit_mode_exact_only_under_a_translating_parent() {
    let mut f = fixture();
    f.assembly["placements"][0]["transformChain"][0]["transform"]["inheritOnlyPosition"] =
        json!(true);
    assert!(open(f.input()).1.is_ok(), "outermost link: the parent is the placement");
    let mut f = fixture();
    let mut leaf = transform(1.);
    leaf["inheritOnlyPosition"] = json!(true);
    f.assembly["placements"][0]["transformChain"] = json!([{"transform": transform(3.)}, {"transform": leaf.clone()}]);
    assert!(open(f.input()).1.is_ok(), "translating parent");
    let mut f = fixture();
    let mut parent = transform(3.);
    parent["scale"]["x"] = json!(2);
    f.assembly["placements"][0]["transformChain"] = json!([{"transform": parent}, {"transform": leaf}]);
    assert!(open(f.input()).1.is_err(), "scaling parent: semantics unresolved");
}
#[test]
fn invalid_bounds_reject() {
    let (_, s) = open(fixture().input());
    assert!(
        s.unwrap()
            .demand_content(Bounds {
                min_x: f64::NAN,
                ..bounds()
            })
            .is_err()
    );
}
#[test]
fn changed_source_mesh_cannot_use_old_content_ticket() {
    let mut f = fixture();
    let input = f.input();
    let (a, s) = open(input.clone());
    let s = s.unwrap();
    a.publish(
        1,
        BTreeMap::from([("fixture".into(), s.demand_content(bounds()).unwrap())]),
    )
    .unwrap();
    f.mesh[12..16].copy_from_slice(&3f32.to_le_bytes());
    let newer = TerrainScene::new(a.source(), f.input()).unwrap();
    assert!(
        newer
            .prepare(a.ticket("fixture").unwrap(), bounds())
            .is_err()
    );
}
#[test]
fn first_source_part_wins() {
    let f = fixture();
    let mut input = f.input();
    let mut duplicate = input.catalogs[0].clone();
    duplicate.mesh = snap(vec![0; 1]);
    input.catalogs.push(duplicate);
    let (a, s) = open(input);
    assert_eq!(
        output(&a, &s.unwrap(), bounds()).vertices().unwrap()[1][0],
        2.
    );
}
#[test]
fn null_material_family_stays_separate() {
    let mut f = fixture();
    f.material["records"][0]["materials"][0]["technique"] = Value::Null;
    let (a, s) = open(f.input());
    let s = s.unwrap();
    assert_eq!(s.inventory().families["null"], 1);
    assert!(output(&a, &s, bounds()).vertices().unwrap().is_empty());
}
#[test]
fn flat_room_scale_offset_no_preset_anchor() {
    let mut f = fixture();
    f.assembly["placements"] = json!([]);
    f.assembly["roomGround"] =
        json!([{"model":"data/model","scale":[2,1,3],"offsetWorld":[10,0,20]}]);
    let (a, s) = open(f.input());
    let g = output(&a, &s.unwrap(), bounds());
    assert_eq!(&g.vertices().unwrap()[1][..3], &[14., 0., 20.]);
}
#[test]
fn closed_source_cannot_construct_scene() {
    let input = fixture().input();
    let a = Authority::from_snapshots(
        Domain::new(),
        input.assembly.sha256(),
        vec![input.assembly.clone()],
    )
    .unwrap();
    a.close();
    assert!(TerrainScene::new(a.source(), input).is_err());
}
#[test]
fn assembly_hash_does_not_authorize_other_input() {
    let input = fixture().input();
    let other = snap(vec![1, 2, 3]);
    let a = Authority::from_snapshots(Domain::new(), other.sha256(), vec![other]).unwrap();
    assert!(TerrainScene::new(a.source(), input).is_err());
}
#[test]
fn clipped_polygon_preserves_fan_winding() {
    let (a, s) = open(fixture().input());
    let g = output(
        &a,
        &s.unwrap(),
        Bounds {
            min_x: 0.5,
            max_x: 2.,
            min_z: 0.,
            max_z: 2.,
        },
    );
    assert_eq!(g.vertices().unwrap().len(), 3);
    assert_eq!(g.indices().unwrap(), [0, 1, 2]);
    assert_eq!(&g.vertices().unwrap()[0][..3], &[0.5, 0., 0.]);
    assert_eq!(&g.vertices().unwrap()[2][..3], &[0.5, 0., 1.5]);
}

#[test]
fn projected_overflow_rejects_instead_of_silently_culling() {
    let mut f = fixture();
    f.assembly["placements"][0]["offsetWorld"] = json!([0, 1.7e308, 0]);
    assert!(open(f.input()).1.is_err());
}
#[test]
fn missing_transform_rejects_instead_of_identity() {
    let mut f = fixture();
    f.assembly["placements"][0]["transformChain"][0]
        .as_object_mut()
        .unwrap()
        .remove("transform");
    assert!(open(f.input()).1.is_err());
}
#[test]
fn explicit_null_transform_keeps_identity_and_preset_anchor() {
    let mut f = fixture();
    f.assembly["placements"][0]["transformChain"][0]["transform"] = Value::Null;
    f.assembly["placements"][0]["placement"]["kind"] = json!("preset");
    let (a, s) = open(f.input());
    let g = output(&a, &s.unwrap(), bounds());
    assert_eq!(&g.vertices().unwrap()[0][..3], &[3., 0., 3.]);
}
#[test]
fn wrong_transform_container_rejects() {
    for value in [json!([]), json!(1), json!("identity"), json!(false)] {
        let mut f = fixture();
        f.assembly["placements"][0]["transformChain"][0]["transform"] = value;
        assert!(open(f.input()).1.is_err());
    }
}
#[test]
fn missing_technique_rejects_instead_of_empty_geometry() {
    let mut f = fixture();
    f.material["records"][0]["materials"][0]
        .as_object_mut()
        .unwrap()
        .remove("technique");
    assert!(open(f.input()).1.is_err());
}
#[test]
fn wrong_technique_type_rejects() {
    for value in [json!([]), json!({}), json!(1), json!(false)] {
        let mut f = fixture();
        f.material["records"][0]["materials"][0]["technique"] = value;
        assert!(open(f.input()).1.is_err());
    }
}
#[test]
fn missing_placement_kind_rejects_instead_of_dropping_anchor() {
    let mut f = fixture();
    f.assembly["placements"][0]["placement"]
        .as_object_mut()
        .unwrap()
        .remove("kind");
    assert!(open(f.input()).1.is_err());
}
#[test]
fn explicit_null_placement_kind_is_nonpreset() {
    let mut f = fixture();
    f.assembly["placements"][0]["placement"]["kind"] = Value::Null;
    let (a, s) = open(f.input());
    let g = output(&a, &s.unwrap(), bounds());
    assert_eq!(&g.vertices().unwrap()[0][..3], &[0., 0., 0.]);
}
#[test]
fn missing_or_wrong_placement_container_rejects() {
    let mut f = fixture();
    f.assembly["placements"][0]
        .as_object_mut()
        .unwrap()
        .remove("placement");
    assert!(open(f.input()).1.is_err());
    for value in [Value::Null, json!([]), json!("preset")] {
        let mut f = fixture();
        f.assembly["placements"][0]["placement"] = value;
        assert!(open(f.input()).1.is_err());
    }
}
#[test]
fn wrong_placement_kind_type_rejects() {
    for value in [json!([]), json!({}), json!(1), json!(false)] {
        let mut f = fixture();
        f.assembly["placements"][0]["placement"]["kind"] = value;
        assert!(open(f.input()).1.is_err());
    }
}
#[test]
fn missing_material_mesh_rejects_instead_of_filtering_row() {
    let mut f = fixture();
    f.material["records"][0]["materials"][0]
        .as_object_mut()
        .unwrap()
        .remove("mesh");
    assert!(open(f.input()).1.is_err());
}
