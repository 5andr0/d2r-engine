use super::*;
use std::time::Instant;

const POND: SourcePlane = SourcePlane { position: [45.000004, 0., 44.999996], normal: [0., 1., 0.], size: [90.00001, 0., 90.00001] };

fn entity(record: &str, t: [f32; 3], planes: Vec<SourcePlane>) -> PlacedPlanes {
    PlacedPlanes { record: record.into(), model: "m".into(), translation: t, scale: [1.; 3], planes }
}
fn f(v: f64) -> f32 {
    v as f32
}

// The five original collector controls (EMULATED on the original source arrays).
#[test]
fn reproduces_collector_reference_controls() {
    let one = collect([&entity("pond1", [0.; 3], vec![POND])], |_| true).unwrap();
    assert_eq!(one.records.len(), 1);
    let r = one.records[0];
    assert_eq!(r.basis, RESET_BASIS);
    assert_eq!(r.origin, [f(45.000003814697266), f(0.15000000596046448), f(44.999996185302734), 0.]);
    assert_eq!(r.extent, [f(90.00000762939453), f(90.00000762939453), 0., 0.]);
    assert!(collect([&entity("pond1", [0.; 3], vec![POND])], |_| false).unwrap().records.is_empty());
    let dup = collect([&entity("dup", [0.; 3], vec![POND, POND])], |_| true).unwrap();
    assert_eq!((dup.records.len(), dup.merged), (1, 1));
    assert_eq!(dup.records[0].origin, [f(45.000003814697266), f(0.15000000596046448), f(44.999996185302734), 1.]);
    assert_eq!(dup.records[0].extent, [f(90.00000762939453), f(90.00000762939453), 0., 0.]);
    let mut high = POND;
    high.position[1] = 4.;
    let two = collect([&entity("two", [0.; 3], vec![POND, high])], |_| true).unwrap();
    assert_eq!(two.records.len(), 2);
    assert_eq!(two.records[1].origin[1], f(4.150000095367432));
}

#[test]
fn same_height_entities_merge_into_union_and_capacity_clamps() {
    let a = entity("a", [2320., 0., 80.], vec![POND]);
    let b = entity("b", [2880., 0., 80.], vec![POND]);
    let c = collect([&a, &b], |_| true).unwrap();
    assert_eq!((c.records.len(), c.merged), (1, 1));
    let r = c.records[0];
    assert!((r.origin[0] - 2645.).abs() < 1e-3 && (r.extent[0] - 650.).abs() < 1e-3 && (r.extent[1] - 90.).abs() < 1e-3, "{r:?}");
    let many: Vec<_> = (0..17)
        .map(|i| {
            let mut p = POND;
            p.position[1] = i as f32;
            entity("h", [0.; 3], vec![p])
        })
        .collect();
    let c = collect(many.iter(), |_| true).unwrap();
    assert_eq!((c.records.len(), c.overflow), (CAPACITY, 2));
    let b = cb13_bytes(&c);
    assert_eq!(b.len(), CB13_BYTES);
    assert_eq!(i32::from_le_bytes(b[1440..1444].try_into().unwrap()), 15);
    let empty = cb13_bytes(&collect(std::iter::empty(), |_| true).unwrap());
    // Inactive slot = original reset rows: basis, zero origin, extent (100, 100).
    assert_eq!(f32::from_le_bytes(empty[80..84].try_into().unwrap()), 100.);
    assert_eq!(f32::from_le_bytes(empty[8..12].try_into().unwrap()), 0.);
    assert_eq!(f32::from_le_bytes(empty[24..28].try_into().unwrap()), 1.);
    assert_eq!(i32::from_le_bytes(empty[1440..1444].try_into().unwrap()), 0);
}

#[test]
fn rotated_placements_report_unsupported_transform() {
    let asm = serde_json::json!({"placements":[{"resolvedModel":"m","offsetWorld":[0,0,0],"transformChain":[{"transform":{"position":{"x":0.,"y":0.,"z":0.},"orientation":{"x":0.,"y":0.7071,"z":0.,"w":0.7071},"scale":{"x":1.,"y":1.,"z":1.}}}]}],"roomGround":[]});
    let e = PlaneCensus::classify(&serde_json::to_vec(&asm).unwrap(), |_| Ok(vec![POND])).unwrap_err();
    assert!(matches!(e, Error::UnsupportedPlacementTransform), "{e}");
}

// ---- Genuine region fixture (original data on this machine; ignored by default) ----
// D2R_REFLECTIVE_PLANES_SOURCE_ROOTS=root1;root2;...  D2R_REFLECTIVE_PLANES_ASSEMBLY=<region assembly.json>
// D2R_REFLECTIVE_PLANES_WINDOWS=id:x0,z0,x1,z1;...  optional D2R_REFLECTIVE_PLANES_OUTPUT=<json>
#[test]
#[ignore = "needs the original region assembly and extracted original models"]
fn genuine_region_plane_census() {
    let roots: Vec<String> = std::env::var("D2R_REFLECTIVE_PLANES_SOURCE_ROOTS").unwrap().split(';').filter(|s| !s.is_empty()).map(str::to_owned).collect();
    let read = |m: &str| -> Result<Vec<u8>> {
        for r in &roots {
            if let Ok(b) = std::fs::read(std::path::Path::new(r).join(m)) {
                return Ok(b);
            }
        }
        Err(Error::Model { path: m.into(), message: "absent from every source root".into() })
    };
    // Positive control: the pond1 terrain plane of the reflection-worker inventory.
    let pond = read("data/hd/env/preset/act1/outdoors/pond1/terrain_lod0.model").unwrap();
    assert_eq!(model_planes(&pond).unwrap(), vec![POND]);
    let bytes = std::fs::read(std::env::var("D2R_REFLECTIVE_PLANES_ASSEMBLY").unwrap()).unwrap();
    let t0 = Instant::now();
    let mut model_sha = BTreeMap::new();
    let census = PlaneCensus::classify(&bytes, |m| {
        let b = read(m)?;
        model_sha.insert(m.to_owned(), format!("{:x}", Sha256::digest(&b)));
        Ok(model_planes(&b)?)
    })
    .unwrap();
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    let mut windows = serde_json::Map::new();
    for w in std::env::var("D2R_REFLECTIVE_PLANES_WINDOWS").unwrap().split(';').filter(|s| !s.is_empty()) {
        let (id, b) = w.split_once(':').unwrap();
        let v: Vec<f32> = b.split(',').map(|x| x.parse().unwrap()).collect();
        let hits = census.in_bounds([v[0], v[1], v[2], v[3]]);
        let c = collect(hits.iter().copied(), |_| true).unwrap();
        windows.insert(
            id.into(),
            serde_json::json!({"bounds":v,"placements":hits.iter().map(|p|serde_json::json!({"record":p.record,"model":p.model,"translation":p.translation,"scale":p.scale})).collect::<Vec<_>>(),
            "records_if_all_visible":c.records.iter().map(|r|serde_json::json!({"origin":r.origin,"extent":r.extent})).collect::<Vec<_>>(),"merged":c.merged}),
        );
    }
    let out = serde_json::json!({
        "visibility":"private","publish":false,"draft":true,"owner":893,"kind":"CPU test (original data), not a GPU result",
        "assembly_sha256": census.assembly_sha256.iter().map(|b| format!("{b:02x}")).collect::<String>(),
        "models": census.models, "instances": census.instances, "classify_ms": ms,
        "plane_models": census.plane_models.iter().map(|(k,v)|(k.clone(),serde_json::json!(v.iter().map(|p|serde_json::json!({"position":p.position,"normal":p.normal,"size":p.size})).collect::<Vec<_>>()))).collect::<serde_json::Map<_,_>>(),
        "placed": census.placed.iter().map(|p| serde_json::json!({"record":p.record,"model":p.model,"translation":p.translation,"scale":p.scale})).collect::<Vec<_>>(),
        "windows": windows, "modelSHA256": model_sha,
    });
    eprintln!("{}", serde_json::to_string_pretty(&out["plane_models"]).unwrap());
    eprintln!("placed {} windows {}", census.placed.len(), serde_json::to_string(&out["windows"]).unwrap());
    if let Ok(p) = std::env::var("D2R_REFLECTIVE_PLANES_OUTPUT") {
        std::fs::write(p, serde_json::to_vec_pretty(&out).unwrap()).unwrap();
    }
}
