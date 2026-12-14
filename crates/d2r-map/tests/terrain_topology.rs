//! RetainedTerrainComparison only. No ReadyWindow, world, Domain/cycle or GPU proof.
use d2r_assets::{
    gr2::{Node, Reader},
    model,
    source::AssetBytes,
};
use d2r_map::{authority::parse_sha, snapshot::Snapshot};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const INVENTORY_SHA: &str = "7592c1b920b4aa37a895a92bb548618b71210e3237192ee61b3ed40e18138725";
const MODEL_SHA: &str = "707c0006f09921f4b800e38678a0b76af884380712699b033196a4e7a443c01a";
const PACKET_SHA: &str = "d218af725c1803b13cf40770b3be513eecb9be3896e09556ad8f6abfe55f7d54";
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn snapshot(path: &Path, sha: &str) -> Snapshot {
    let a = AssetBytes::new(path.display().to_string(), std::fs::read(path).unwrap());
    Snapshot::admit(&a, a.bytes().len() as u64, parse_sha(sha).unwrap()).unwrap()
}
fn array(r: &mut Reader, n: Node, name: &str) -> Vec<Node> {
    let f = r.find(n, name).unwrap();
    r.array(f).unwrap()
}
fn object(r: &mut Reader, n: Node, name: &str) -> Node {
    let f = r.find(n, name).unwrap();
    r.object(f).unwrap()
}
fn text(r: &mut Reader, n: Node, name: &str) -> String {
    let f = r.find(n, name).unwrap();
    r.string(f).unwrap()
}
fn field_record(r: &mut Reader, n: Node, name: &str) -> Value {
    let f = r.find(n, name).unwrap();
    json!({"name":f.member.name,"kind":f.member.kind,"array":f.member.array,"offset":f.member.offset,
        "bytes":f.member.size,"storage":{"section":f.data.section,"offset":f.data.offset},
        "hex":r.bytes(f.data,f.member.size as usize).unwrap().iter().map(|x|format!("{x:02x}")).collect::<String>()})
}
fn exact_u32(r: &mut Reader, n: Node, name: &str) -> u32 {
    let f = r.find(n, name).unwrap();
    assert!([19, 20].contains(&f.member.kind));
    assert_eq!(f.member.array, 0);
    assert_eq!(f.member.size, 4);
    let v = r.int(f.data).unwrap();
    if f.member.kind == 19 {
        assert!(v <= i32::MAX as u32);
    }
    v
}
fn range<'a>(bytes: &'a [u8], r: &Value) -> &'a [u8] {
    let start = r["offset"].as_u64().unwrap() as usize;
    let len = r["bytes"].as_u64().unwrap() as usize;
    let value = &bytes[start..start.checked_add(len).unwrap()];
    assert_eq!(hash(value), r["sha256"].as_str().unwrap());
    value
}
fn f32_bytes(values: impl IntoIterator<Item = f32>) -> Vec<u8> {
    values.into_iter().flat_map(f32::to_le_bytes).collect()
}
fn unhex(s: &str) -> Vec<u8> {
    assert!(s.is_ascii() && s.len().is_multiple_of(2));
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}
fn words(bytes: &[u8]) -> Vec<u32> {
    assert_eq!(bytes.len() % 4, 0);
    bytes
        .chunks_exact(4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        .collect()
}
fn comparison(a: &[u8], b: &[u8]) -> Value {
    assert_eq!(a.len(), b.len());
    let a = words(a);
    let b = words(b);
    let mut diffs = Vec::new();
    let mut max = 0f64;
    for (i, (&a, &b)) in a.iter().zip(&b).enumerate() {
        let af = f32::from_bits(a);
        let bf = f32::from_bits(b);
        assert!(af.is_finite() && bf.is_finite());
        if a != b {
            let delta = (af as f64 - bf as f64).abs();
            max = max.max(delta);
            diffs.push(json!({"word":i,"decodedBits":a,"retainedBits":b,"absoluteDifference":delta,"signedZeroOnly":af==0.&&bf==0.}));
        }
    }
    json!({"words":a.len(),"differentWords":diffs.len(),"maxAbsoluteDifference":max,"differences":diffs,"byteExact":a==b})
}

#[test]
#[ignore = "requires exact D2R_MAP_WORKSPACE native08/source terrain fixtures and fresh D2R_TERRAIN_TOPOLOGY_OUTPUT; CPU only"]
fn inspect_original_terrain_topology_and_host_expansion() {
    let root = PathBuf::from(
        std::env::var_os("D2R_MAP_WORKSPACE").expect("explicit original fixture root"),
    );
    let out = PathBuf::from(
        std::env::var_os("D2R_TERRAIN_TOPOLOGY_OUTPUT").expect("fresh diagnostic output"),
    );
    assert!(!out.exists(), "output must be fresh");
    std::fs::create_dir_all(&out).unwrap();
    let inv = snapshot(
        &root.join(
            "artifacts/rust-migration192/map/terrain27-inputs/RetainedTerrainComparison.json",
        ),
        INVENTORY_SHA,
    );
    let inventory: Value = serde_json::from_slice(inv.bytes()).unwrap();
    let p = &inventory["primary"];
    let raw_ref = inventory["references"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| {
            r["path"].as_str().unwrap().ends_with(
                "artifacts/blood-moor-map-worker/assets07/raw-vertices/a714c89b02ccbcec.json",
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(raw_ref.len(), 1);
    let raw_audit = snapshot(
        Path::new(raw_ref[0]["path"].as_str().unwrap()),
        raw_ref[0]["sha256"].as_str().unwrap(),
    );
    let raw_oracle: Value = serde_json::from_slice(raw_audit.bytes()).unwrap();
    assert_eq!(p["source_model"]["sha256"], MODEL_SHA);
    assert_eq!(p["packet"]["sha256"], PACKET_SHA);
    let source = snapshot(
        Path::new(p["source_model"]["path"].as_str().unwrap()),
        MODEL_SHA,
    );
    let packet = snapshot(Path::new(p["packet"]["path"].as_str().unwrap()), PACKET_SHA);
    assert_eq!(&packet.bytes()[..8], b"TRNP0801");
    let retained_vb = range(packet.bytes(), &p["raw28"]);
    let retained_ib = range(packet.bytes(), &p["indices"]);
    for bank in p["banks"].as_array().unwrap() {
        range(packet.bytes(), bank);
    }
    let mut reader = Reader::new(source.bytes()).unwrap();
    let decoded = model::read_model(&mut reader).unwrap(); // Existing decoder, exactly once, unchanged.
    let root_node = reader.root();
    let original_meshes = array(&mut reader, root_node, "Meshes");
    assert_eq!(decoded.meshes.len(), original_meshes.len());
    let mut model_bindings = Vec::new();
    for n in array(&mut reader, root_node, "Models") {
        let name = text(&mut reader, n, "Name");
        let initial = field_record(&mut reader, n, "InitialPlacement");
        let mut indices = Vec::new();
        for b in array(&mut reader, n, "MeshBindings") {
            let mesh = object(&mut reader, b, "Mesh");
            let matches = original_meshes
                .iter()
                .enumerate()
                .filter(|(_, v)| v.type_ref == mesh.type_ref && v.data == mesh.data)
                .map(|(i, _)| i)
                .collect::<Vec<_>>();
            assert_eq!(
                matches.len(),
                1,
                "original model binding must point to exact mesh node"
            );
            indices.push(matches[0]);
        }
        model_bindings.push(json!({"name":name,"meshIndices":indices,"initialPlacementRaw":initial,"placementAppliedByDiagnostic":false}));
    }
    let mut mesh_records = Vec::new();
    let mut selected = None;
    for (i, (mesh, n)) in decoded.meshes.iter().zip(&original_meshes).enumerate() {
        assert_eq!(mesh.name, text(&mut reader, *n, "Name"));
        let topology = object(&mut reader, *n, "PrimaryTopology");
        let indices32 = if reader.has(topology, "Indices").unwrap() {
            array(&mut reader, topology, "Indices")
        } else {
            Vec::new()
        };
        let indices16 = if reader.has(topology, "Indices16").unwrap() {
            array(&mut reader, topology, "Indices16")
        } else {
            Vec::new()
        };
        let (index_nodes, selected_index_field) = if !indices32.is_empty() {
            (&indices32, "Indices")
        } else {
            (&indices16, "Indices16")
        };
        assert!(!index_nodes.is_empty());
        let original_indices = index_nodes
            .iter()
            .map(|v| reader.index(*v).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            mesh.indices, original_indices,
            "complete decoder topology must match original selected source array"
        );
        let full_ib = mesh
            .indices
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>();
        let bindings = array(&mut reader, *n, "MaterialBindings");
        let mut material_records = Vec::new();
        for (j, b) in bindings.iter().enumerate() {
            let material = object(&mut reader, *b, "Material");
            let name = text(&mut reader, material, "Name");
            let ext = object(&mut reader, material, "ExtendedData");
            let technique = text(&mut reader, ext, "technique");
            let mut maps = BTreeMap::new();
            model::material_maps(&mut reader, material, &mut maps, "", 0).unwrap();
            material_records.push(
                json!({"index":j,"name":name,"technique":technique,"maps":maps,
                "originalNode":{"section":material.data.section,"offset":material.data.offset},
                "techniqueField":field_record(&mut reader,ext,"technique")}),
            );
        }
        // Never infer original groups from the decoder's missing-group fallback.
        assert!(
            reader.has(topology, "Groups").unwrap(),
            "original group declaration unavailable"
        );
        let original_groups = array(&mut reader, topology, "Groups");
        assert!(
            !original_groups.is_empty(),
            "original groups absent; decoder fallback is not source proof"
        );
        assert_eq!(original_groups.len(), mesh.groups.len());
        let mut groups = Vec::new();
        for (j, (g, ng)) in mesh.groups.iter().zip(&original_groups).enumerate() {
            let material = exact_u32(&mut reader, *ng, "MaterialIndex");
            let first = exact_u32(&mut reader, *ng, "TriFirst");
            let count = exact_u32(&mut reader, *ng, "TriCount");
            assert_eq!(
                [g.material, g.first_index, g.index_count],
                [
                    material,
                    first.checked_mul(3).unwrap(),
                    count.checked_mul(3).unwrap()
                ]
            );
            assert!((material as usize) < material_records.len());
            assert_eq!(
                serde_json::to_value(&g.texture_maps).unwrap(),
                material_records[material as usize]["maps"]
            );
            let bytes =
                &full_ib[g.first_index as usize * 4..(g.first_index + g.index_count) as usize * 4];
            groups.push(json!({"ordinal":j,"materialIndex":material,"firstIndex":g.first_index,"indexCount":g.index_count,
                "sourceFields":[field_record(&mut reader,*ng,"MaterialIndex"),field_record(&mut reader,*ng,"TriFirst"),field_record(&mut reader,*ng,"TriCount")],
                "uint32IndexSHA256":hash(bytes),"matchesRetainedPARTBytes":bytes==retained_ib}));
        }
        let ext = object(&mut reader, *n, "ExtendedData");
        let scale_field = reader.find(ext, "VertexScale").unwrap();
        assert_eq!(scale_field.member.kind, 10);
        assert_eq!(scale_field.member.array, 0);
        let scale_bits = reader.int(scale_field.data).unwrap();
        assert_eq!(mesh.vertex_scale.to_bits(), scale_bits);
        let fields=mesh.raw_vertices.fields().iter().map(|f|json!({"name":f.name,"kind":f.original_kind,"array":f.array_len,"offset":f.offset,"bytes":f.byte_size})).collect::<Vec<_>>();
        let raw = mesh.raw_vertices.bytes();
        let record = json!({"index":i,"name":mesh.name,"vertices":mesh.vertices.len(),"rawStride":mesh.raw_vertices.stride(),"rawDeclaration":fields,
            "rawVertexSHA256":hash(raw),"sourceIndexArray":selected_index_field,"sourceIndices32Count":indices32.len(),"sourceIndices16Count":indices16.len(),
            "wholeIndexCount":mesh.indices.len(),"wholeUint32IndexSHA256":hash(&full_ib),"wholeIndices":mesh.indices,
            "groups":groups,"materials":material_records,"vertexScaleBits":scale_bits,"vertexScaleField":field_record(&mut reader,ext,"VertexScale"),
            "wholeIBMatchesRetainedPARTBytes":full_ib==retained_ib});
        if mesh.name == p["source_part"]["name"].as_str().unwrap() {
            assert!(
                selected.replace(i).is_none(),
                "retained part name ambiguous inside authenticated source model"
            );
            assert_eq!(hash(raw), p["original_raw20_sha256"]);
            assert_eq!(mesh.raw_vertices.stride(), 20);
            let old_raw = &raw_oracle[0]["PrimaryVertexData"]["Vertices"];
            assert_eq!(raw, unhex(old_raw["bytes"].as_str().unwrap()));
            assert_eq!(
                mesh.raw_vertices.count() as u64,
                old_raw["count"].as_u64().unwrap()
            );
            assert_eq!(
                mesh.raw_vertices.fields().len(),
                old_raw["fields"].as_array().unwrap().len()
            );
            for (a, b) in mesh
                .raw_vertices
                .fields()
                .iter()
                .zip(old_raw["fields"].as_array().unwrap())
            {
                assert_eq!(a.name, b["name"].as_str().unwrap());
                assert_eq!(a.scalar_kind_name(), b["type"].as_str());
                assert_eq!(a.array_len as u64, b["arraySize"].as_u64().unwrap());
                assert_eq!(a.offset as u64, b["offset"].as_u64().unwrap());
                assert_eq!(a.byte_size as u64, b["size"].as_u64().unwrap());
            }
            let positions = f32_bytes(mesh.vertices.iter().flat_map(|v| v.position));
            let normals = f32_bytes(mesh.vertices.iter().flat_map(|v| v.normal));
            let expanded = mesh
                .vertices
                .iter()
                .flat_map(|v| v.position.into_iter().chain([0.0f32]).chain(v.normal))
                .flat_map(f32::to_le_bytes)
                .collect::<Vec<_>>();
            assert_eq!(expanded.len(), retained_vb.len());
            let legacy_positions = retained_vb
                .chunks_exact(28)
                .flat_map(|v| v[..12].iter().copied())
                .collect::<Vec<_>>();
            let legacy_normals = retained_vb
                .chunks_exact(28)
                .flat_map(|v| v[16..28].iter().copied())
                .collect::<Vec<_>>();
            assert!(
                retained_vb
                    .chunks_exact(28)
                    .all(|v| v[12..16] == [0, 0, 0, 0])
            );
            std::fs::write(out.join("original.raw20"), raw).unwrap();
            std::fs::write(out.join("whole-original.u32"), &full_ib).unwrap();
            std::fs::write(out.join("decoded-authored-w0.raw28"), &expanded).unwrap();
            std::fs::write(out.join("expansion-comparison.json"),serde_json::to_vec_pretty(&json!({
                "profile":"unchanged Rust read_model position/normal; authored positive-zero w; no model InitialPlacement applied",
                "positions":comparison(&positions,&legacy_positions),"normals":comparison(&normals,&legacy_normals),
                "raw28":comparison(&expanded,retained_vb),"originalRaw20SHA256":hash(raw),"decodedRaw28SHA256":hash(&expanded),
                "retainedRaw28SHA256":hash(retained_vb),"wPositiveZero":true})).unwrap()).unwrap();
            let expected_maps = &p["source_part"]["materialMaps"];
            let matches = record["groups"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|g| g["matchesRetainedPARTBytes"] == true)
                .collect::<Vec<_>>();
            assert_eq!(
                matches.len(),
                1,
                "retained PART must join one unambiguous original group by complete index bytes"
            );
            let selected_material =
                &record["materials"][matches[0]["materialIndex"].as_u64().unwrap() as usize];
            assert_eq!(
                selected_material["maps"], *expected_maps,
                "actual selected group material maps"
            );
            assert_eq!(
                selected_material["technique"], "TerrainMaterial",
                "actual selected group technique"
            );
        }
        mesh_records.push(record);
    }
    let selected = selected.expect("authenticated source contains retained part");
    let selected_record = &mesh_records[selected];
    let matching_groups = selected_record["groups"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|g| g["matchesRetainedPARTBytes"] == true)
        .count();
    let expansion: Value =
        serde_json::from_slice(&std::fs::read(out.join("expansion-comparison.json")).unwrap())
            .unwrap();
    let whole_model_topology_exact = mesh_records.len() == 1
        && selected_record["wholeIBMatchesRetainedPARTBytes"] == true
        && matching_groups == 1
        && selected_record["groups"].as_array().unwrap().len() == 1
        && selected_record["groups"][0]["firstIndex"] == 0
        && selected_record["groups"][0]["indexCount"] == selected_record["wholeIndexCount"];
    let result = json!({"status":"CPU_DIAGNOSTIC_COMPLETE_READ_EQUALITY_FIELDS_NOT_EXIT_ONLY","sourceModelSHA256":MODEL_SHA,"packetSHA256":PACKET_SHA,
        "inventorySHA256":INVENTORY_SHA,"originalModels":model_bindings,"allOriginalMeshes":mesh_records,"selectedMesh":selected,
        "matchingSourceGroupCount":matching_groups,"wholeModelTopologyMatchesRetainedPART":whole_model_topology_exact,
        "raw28ByteExact":expansion["raw28"]["byteExact"],"originalPacked20Exact":true,"full28BanksUnchanged":true,
        "normalizationOrZeroTuning":false,"initialPlacementApplied":false,
        "limits":["historical host raw28 expansion is not original stored vertex format","source full topology is not live ReadyWindow/world or allocator authority",
            "no native Domain bits/cycle/precision policy/PS/resource or Metal admission","no source rewrite or new geometry defaults; authored w0 is retained comparison only"]});
    std::fs::write(
        out.join("RESULT.json"),
        serde_json::to_vec_pretty(&result).unwrap(),
    )
    .unwrap();
    println!(
        "TERRAIN_TOPOLOGY meshes={} matching_groups={} whole_model_part_equal={} raw28_byte_exact={}",
        decoded.meshes.len(),
        matching_groups,
        whole_model_topology_exact,
        expansion["raw28"]["byteExact"]
    );
}
