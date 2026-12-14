//! Exact source-byte comparison with immutable accepted177 material inputs.
use d2r_assets::{
    gr2::Reader,
    model::read_model,
    source::{AssetBytes, AssetSource, ExtractedFolder},
};
use serde_json::{Value, json};
use std::path::Path;
fn hex(s: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return Err("Malformed oracle hex".into());
    }
    (0..s.len())
        .step_by(2)
        .map(|i| Ok(u8::from_str_radix(&s[i..i + 2], 16)?))
        .collect()
}
fn evidence(path: &Path) -> Result<(Vec<u8>, Value), Box<dyn std::error::Error>> {
    let bytes = std::fs::read(path)?;
    let parsed = serde_json::from_slice(&bytes)?;
    Ok((bytes, parsed))
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 4 {
        return Err("Usage: raw_vertex_parity extracted-root repo-root output.json".into());
    }
    let repo = Path::new(&args[2]);
    let accepted = repo.join("artifacts/sorc-face-quality177");
    let mut source = ExtractedFolder::new(&args[1])?;
    let mut cases = vec![];
    let mut inputs = vec![];
    let mut models = vec![];
    let mut oracle_refs = vec![];
    for lod in 0..=4 {
        let path = format!("data/hd/character/player/sorceress/head_lod{lod}.model");
        let original = source.read(&path)?;
        inputs.push(
            json!({"path":path,"sha256":original.sha256_hex(),"bytes":original.bytes().len()}),
        );
        let model = read_model(&mut Reader::new(original.bytes())?)?;
        let oracle_path = accepted.join(format!("quality/head-lod{lod}-raw.json"));
        let (oracle_bytes, oracle) = evidence(&oracle_path)?;
        oracle_refs.push(json!({"path":oracle_path.to_string_lossy(),"sha256":AssetBytes::new("oracle",oracle_bytes).sha256_hex()}));
        let oracle = oracle.as_array().ok_or("Raw oracle is not mesh array")?;
        assert_eq!(model.meshes.len(), oracle.len());
        for mesh in &model.meshes {
            let retained = oracle
                .iter()
                .find(|v| v["Name"] == mesh.name)
                .ok_or("Mesh missing from raw original oracle")?;
            let v = &retained["PrimaryVertexData"]["Vertices"];
            let raw = &mesh.raw_vertices;
            assert_eq!(raw.count() as u64, v["count"].as_u64().unwrap());
            assert_eq!(raw.stride() as u64, v["stride"].as_u64().unwrap());
            assert_eq!(raw.bytes(), hex(v["bytes"].as_str().unwrap())?);
            let fields = v["fields"].as_array().unwrap();
            assert_eq!(raw.fields().len(), fields.len());
            for (actual, expected) in raw.fields().iter().zip(fields) {
                assert_eq!(actual.name, expected["name"].as_str().unwrap());
                assert_eq!(
                    actual.scalar_kind_name().unwrap(),
                    expected["type"].as_str().unwrap()
                );
                assert_eq!(
                    actual.array_len as u64,
                    expected["arraySize"].as_u64().unwrap()
                );
                assert_eq!(actual.offset as u64, expected["offset"].as_u64().unwrap());
                assert_eq!(actual.byte_size as u64, expected["size"].as_u64().unwrap());
            }
            let mut tangent_w = std::collections::BTreeMap::<String, u32>::new();
            let mut normal_w = std::collections::BTreeMap::<String, u32>::new();
            for i in 0..raw.count() {
                let p = raw.attribute(i, "Position")?;
                let normal = raw.attribute(i, "Normal")?;
                let tangent = raw.attribute(i, "Tangent")?;
                assert_eq!(normal.len(), 4);
                assert_eq!(tangent.len(), 4);
                for lane in 0..3 {
                    assert_eq!(
                        (p[lane] * mesh.vertex_scale).to_bits(),
                        mesh.vertices[i as usize].position[lane].to_bits()
                    );
                    assert_eq!(
                        normal[lane].to_bits(),
                        mesh.vertices[i as usize].normal[lane].to_bits()
                    );
                }
                // Keep stored lane values as evidence, without assigning handedness semantics.
                *normal_w
                    .entry((raw.attribute_bytes(i, "Normal")?[3] as i8).to_string())
                    .or_default() += 1;
                *tangent_w
                    .entry((raw.attribute_bytes(i, "Tangent")?[3] as i8).to_string())
                    .or_default() += 1;
            }
            cases.push(json!({"lod":lod,"name":mesh.name,"count":raw.count(),"stride":raw.stride(),"bytes":raw.bytes().len(),"sha256":AssetBytes::new("raw",raw.shared_bytes()).sha256_hex(),"raw_bytes_and_declaration_exact":true,"source_contiguous":raw.source_contiguous(),"original_vertex_scale_separate":mesh.vertex_scale,"normal_w_stored_i8":normal_w,"tangent_w_stored_i8":tangent_w}));
        }
        models.push(model);
    }
    let (packet_proof_bytes, proof) = evidence(&accepted.join("hair/packets-proof.json"))?;
    oracle_refs.push(json!({"path":"artifacts/sorc-face-quality177/hair177/packets-proof.json","sha256":AssetBytes::new("oracle",packet_proof_bytes).sha256_hex()}));
    let mut packet_cases = vec![];
    for (index, part) in proof["parts"].as_array().unwrap().iter().enumerate() {
        let name = part["name"].as_str().unwrap();
        let mesh = models[0].meshes.iter().find(|m| m.name == name).unwrap();
        let raw = &mesh.raw_vertices;
        assert_eq!(
            AssetBytes::new("raw", raw.shared_bytes()).sha256_hex(),
            part["rawVertexSHA256"].as_str().unwrap()
        );
        let mut packets = vec![];
        for phase in ["depth", "opaque", "weighted"] {
            let path = accepted.join(format!("hair/scalp-{phase}/part{index}.bin"));
            let packet = std::fs::read(&path)?;
            assert_eq!(&packet[..8], b"D2SMB010");
            assert_eq!(u32::from_le_bytes(packet[16..20].try_into()?), raw.count());
            let offset = 24 + 28 * 1536;
            assert_eq!(raw.bytes(), &packet[offset..offset + raw.bytes().len()]);
            packets.push(json!({"phase":phase,"path":path.to_string_lossy(),"sha256":AssetBytes::new("packet",packet).sha256_hex(),"raw_vertex_bytes_exact":true}));
        }
        packet_cases.push(json!({"mesh":name,"packets":packets}));
    }
    let boulder =
        source.read("data/hd/env/model/act1/outdoors/act1_outdoors_stones/boulder01_lod0.model")?;
    let boulder = read_model(&mut Reader::new(boulder.bytes())?)?;
    let boulder=boulder.meshes.iter().map(|m|json!({"mesh":m.name,"count":m.raw_vertices.count(),"stride":m.raw_vertices.stride(),"fields":m.raw_vertices.fields().iter().map(|f|json!({"name":f.name,"kind":f.original_kind,"array_len":f.array_len,"offset":f.offset,"byte_size":f.byte_size})).collect::<Vec<_>>()})).collect::<Vec<_>>();
    let report = json!({"stage":"assets_raw_vertex_source_parity","platform":std::env::consts::OS,"gpu":false,"source_inputs":inputs,"oracle_refs":oracle_refs,"head_lod_cases":cases,"native_packet_cases":packet_cases,"non_head_declarations":boulder,"limits":["No generated tangents or handedness interpretation","Raw positions have not received source vertexScale","Numeric accessor uses original field-kind normalization only","No material render proof or Rust Apple run"]});
    std::fs::write(&args[3], serde_json::to_vec_pretty(&report)?)?;
    println!(
        "{} raw mesh declarations and {} native packet parts passed",
        report["head_lod_cases"].as_array().unwrap().len(),
        report["native_packet_cases"].as_array().unwrap().len()
    );
    Ok(())
}
