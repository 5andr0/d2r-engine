//! Offline oracle verification; never called by production import.
use d2r_assets::{
    gr2::Reader,
    model::{Mesh, read_model},
    skeleton::read_skeleton,
    source::{AssetBytes, AssetSource, ExtractedFolder},
    texture::read_texture,
};
use std::path::Path;
fn put_f32(output: &mut Vec<u8>, v: f32) {
    output.extend_from_slice(&v.to_le_bytes());
}
fn put_u32(output: &mut Vec<u8>, v: u32) {
    output.extend_from_slice(&v.to_le_bytes());
}
fn put_str(output: &mut Vec<u8>, v: &str) {
    put_u32(output, v.len() as u32);
    output.extend_from_slice(v.as_bytes());
}
fn get_u32(bytes: &[u8], at: &mut usize) -> u32 {
    let value = u32::from_le_bytes(bytes[*at..*at + 4].try_into().unwrap());
    *at += 4;
    value
}
fn get_str(bytes: &[u8], at: &mut usize) -> String {
    let length = get_u32(bytes, at) as usize;
    let value = String::from_utf8(bytes[*at..*at + length].to_vec()).unwrap();
    *at += length;
    value
}
fn attributes(output: &mut Vec<u8>, mesh: &Mesh) {
    for v in &mesh.vertices {
        for x in v.position {
            put_f32(output, x);
        }
    }
    for v in &mesh.vertices {
        for x in v.normal {
            put_f32(output, x);
        }
    }
    for v in &mesh.vertices {
        for x in v.uv {
            put_f32(output, x);
        }
    }
}
fn compare(actual: &[u8], path: &Path) -> serde_json::Value {
    let expected = std::fs::read(path).expect("frozen oracle must exist");
    assert_eq!(actual, &expected, "Oracle mismatch {}", path.display());
    serde_json::json!({"oracle":path.to_string_lossy(),"bytes":actual.len(),"byte_identical":true,"sha256":AssetBytes::new("comparison",actual).sha256_hex()})
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 4 {
        return Err("Usage: assets_parity extracted-root repo-root output.json".into());
    }
    let mut source = ExtractedFolder::new(&args[1])?;
    let repo = Path::new(&args[2]);
    let evidence = repo.join("artifacts/macos-port187/raw-gr2-research");
    let mut inputs = vec![];
    let mut load = |name: &str| -> d2r_assets::Result<AssetBytes> {
        let a = source.read(name)?;
        inputs.push(serde_json::json!({"path":a.original_path(),"sha256":a.sha256_hex(),"bytes":a.bytes().len()}));
        Ok(a)
    };
    let boulder =
        load("data/hd/env/model/act1/outdoors/act1_outdoors_stones/boulder01_lod0.model")?;
    let model = read_model(&mut Reader::new(boulder.bytes())?)?;
    assert_eq!(model.meshes.len(), 1);
    let mesh = &model.meshes[0];
    assert_eq!(mesh.vertices.len(), 234);
    assert_eq!(mesh.indices.len(), 1233);
    let mut bytes = vec![];
    attributes(&mut bytes, mesh);
    for i in &mesh.indices {
        put_u32(&mut bytes, *i);
    }
    let boulder_comparison = compare(&bytes, &evidence.join("boulder-native04/mesh-0.bin"));
    let texture = load(
        mesh.groups[0]
            .texture_maps
            .get("AlbedoTexture")
            .ok_or("No exact original albedo binding")?,
    )?;
    let texture = read_texture(texture.bytes())?;
    let rgba = texture.rgba8(0)?;
    let texture_comparison = compare(&rgba, &evidence.join("boulder-albedo.rgba"));
    let head = load("data/hd/character/player/sorceress/head_lod0.model")?;
    let head = read_model(&mut Reader::new(head.bytes())?)?;
    let mut bytes = vec![];
    let mut groups = 0;
    for mesh in &head.meshes {
        for group in &mesh.groups {
            groups += 1;
            put_str(&mut bytes, &mesh.name);
            for name in &mesh.bone_names {
                put_str(&mut bytes, name);
            }
            attributes(&mut bytes, mesh);
            for v in &mesh.vertices {
                for j in v.joints {
                    put_u32(&mut bytes, j);
                }
            }
            for v in &mesh.vertices {
                for w in v.weights {
                    put_f32(&mut bytes, w);
                }
            }
            for index in &mesh.indices
                [group.first_index as usize..(group.first_index + group.index_count) as usize]
            {
                put_u32(&mut bytes, *index);
            }
        }
    }
    let head_comparison = compare(&bytes, &evidence.join("head-skin-oracle01.bin"));
    let skeleton = load("data/hd/character/player/sorceress/skeleton/sorceress.skeleton")?;
    let skeleton = read_skeleton(&mut Reader::new(skeleton.bytes())?)?;
    assert_eq!(skeleton.bones.len(), 181);
    // Frozen fixture uses the retained C++ reader; compare names/parents/inversebinds.
    let fixture = std::fs::read(repo.join("artifacts/bevy191/input01/sorceress-boulder.bin"))?;
    assert_eq!(&fixture[..8], b"D2BV1910");
    let mut at = 24;
    for bone in &skeleton.bones {
        let len = u32::from_le_bytes(fixture[at..at + 4].try_into()?) as usize;
        at += 4;
        assert_eq!(bone.name.as_bytes(), &fixture[at..at + len]);
        at += len;
        assert_eq!(
            bone.parent,
            i32::from_le_bytes(fixture[at..at + 4].try_into()?)
        );
        at += 4;
        for value in bone.inverse {
            assert_eq!(
                value.to_bits(),
                u32::from_le_bytes(fixture[at..at + 4].try_into()?)
            );
            at += 4;
        }
        at += 64;
    }
    let poses = u32::from_le_bytes(fixture[16..20].try_into()?) as usize;
    for _ in 0..poses {
        get_str(&fixture, &mut at);
        at += 4 + skeleton.bones.len() * 192;
    }
    let actor = load("data/hd/character/player/sorceress.json")?;
    let definition = d2r_assets::actor::read_actor_definition(actor.bytes(), "lit")?;
    assert_eq!(definition.models.len(), 7);
    let mut actor_parts = 0;
    let mut actor_vertices = 0;
    let mut original_bytes = 0;
    for component in &definition.models {
        let path = d2r_assets::actor::diagnostic_lod_path(&component.logical_filename, 0)?;
        let model = load(&path)?;
        let model = read_model(&mut Reader::new(model.bytes())?)?;
        for mesh in &model.meshes {
            if mesh.render_layer & component.visible_layers == 0 {
                continue;
            }
            let palette = d2r_assets::actor::bone_palette(mesh, &skeleton)?;
            for group in &mesh.groups {
                actor_parts += 1;
                actor_vertices += mesh.vertices.len();
                assert_eq!(get_str(&fixture, &mut at), mesh.name);
                assert_eq!(get_u32(&fixture, &mut at), mesh.vertex_scale.to_bits());
                assert_eq!(get_u32(&fixture, &mut at), mesh.vertices.len() as u32);
                assert_eq!(get_u32(&fixture, &mut at), group.index_count);
                assert_eq!(get_u32(&fixture, &mut at), palette.len() as u32);
                for index in &palette {
                    assert_eq!(get_u32(&fixture, &mut at), *index);
                }
                for v in &mesh.vertices {
                    let mut vertex = vec![];
                    for x in v.position.into_iter().chain(v.normal).chain(v.uv) {
                        put_f32(&mut vertex, x);
                    }
                    for j in v.joints {
                        put_u32(&mut vertex, j);
                    }
                    for w in v.weights {
                        put_f32(&mut vertex, w);
                    }
                    assert_eq!(&vertex, &fixture[at..at + 64]);
                    original_bytes += 64;
                    at += 64 + poses * 12;
                }
                for index in &mesh.indices
                    [group.first_index as usize..(group.first_index + group.index_count) as usize]
                {
                    assert_eq!(get_u32(&fixture, &mut at), *index);
                    original_bytes += 4;
                }
            }
        }
    }
    assert_eq!(actor_parts, 15);
    let result = serde_json::json!({"stage":"rust_direct_original_asset_import","platform":std::env::consts::OS,"gpu":false,"runtime_exporter":false,"codec":"Rust port of MIT pybg3 BitKnit2; Rust containers/model/skeleton/BC1/BC3/BLTE/TACT","inputs":inputs,"boulder":boulder_comparison,"texture":texture_comparison,"head":head_comparison,"head_groups":groups,"skeleton":{"bones":skeleton.bones.len(),"oracle":"artifacts/bevy191/input01/sorceress-boulder.bin","names_parents_inverse_binds_exact":true},"actor":{"variant":"lit","explicit_diagnostic_lod":0,"selected_material_parts":actor_parts,"vertices_across_parts":actor_vertices,"compared_attribute_index_bytes":original_bytes,"palette_groups_vertex_scale_attributes_indices_exact":true},"limits":["No render/material proof","No Apple compilation","Pool not yet exercised against actual mirror"]});
    std::fs::write(&args[3], serde_json::to_vec_pretty(&result)?)?;
    println!("{}", serde_json::to_string_pretty(&result)?);
    Ok(())
}
