//! Original mesh-local skin slots and material groups. Source vertex scale applied once.
pub use crate::vertex::{RawVertexField, RawVertexStream};
use crate::{
    Result,
    gr2::{Field, Node, Reader},
    require,
};
use std::collections::BTreeMap;
pub type TextureMaps = BTreeMap<String, String>;
#[derive(Clone, Debug)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub joints: [u32; 4],
    pub weights: [f32; 4],
}
#[derive(Clone, Debug)]
pub struct TopologyGroup {
    pub first_index: u32,
    pub index_count: u32,
    pub material: u32,
    pub material_name: String,
    pub texture_maps: TextureMaps,
    /// Original material `ExtendedData.technique` (e.g. `StandardMaterial`, `GrungeMaterial`, `TerrainMaterial`).
    pub technique: Option<String>,
}
#[derive(Clone, Debug)]
pub struct Mesh {
    pub name: String,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub vertex_scale: f32,
    pub skinned: bool,
    pub bone_names: Vec<String>,
    /// clientportal round 1319: the one `BoneBindings` bone of a rigid (not skinned) mesh. SOURCE: the gr2 mesh
    /// binds every vertex to that bone (HD doors: `main_geoShape` -> `main_bind_jnt`), so the bone's skin matrix
    /// moves the whole mesh. `None` for skinned meshes (see `bone_names`) and rigid meshes without exactly one.
    pub rigid_bone: Option<String>,
    pub groups: Vec<TopologyGroup>,
    pub render_layer: u32,
    /// Exact declared source rows; positions here have NOT had vertex_scale applied.
    pub raw_vertices: RawVertexStream,
}
#[derive(Clone, Debug)]
pub struct Model {
    pub meshes: Vec<Mesh>,
}
fn object(r: &mut Reader, n: Node, name: &str) -> Result<Node> {
    let f = r.find(n, name)?;
    r.object(f)
}
fn array(r: &mut Reader, n: Node, name: &str) -> Result<Vec<Node>> {
    let f = r.find(n, name)?;
    r.array(f)
}
fn number(r: &mut Reader, n: Node, name: &str) -> Result<f32> {
    let f = r.find(n, name)?;
    r.number(f, 0)
}
fn string(r: &mut Reader, n: Node, name: &str) -> Result<String> {
    let f = r.find(n, name)?;
    r.string(f)
}
fn unsigned(r: &mut Reader, n: Node, name: &str) -> Result<u32> {
    let v = number(r, n, name)?;
    require(
        v >= 0. && (v as f64) <= u32::MAX as f64 && v == v.floor(),
        "Invalid original unsigned field",
    )?;
    Ok(v as u32)
}
pub fn material_maps(
    r: &mut Reader,
    node: Node,
    maps: &mut TextureMaps,
    usage: &str,
    depth: u32,
) -> Result<()> {
    require(depth < 12, "Cyclic/deep GR2 material graph")?;
    if !node.data.valid() || !node.type_ref.valid() {
        return Ok(());
    }
    if r.has(node, "Texture")? {
        let texture = object(r, node, "Texture")?;
        if texture.data.valid() && texture.type_ref.valid() && r.has(texture, "FromFileName")? {
            let path = string(r, texture, "FromFileName")?;
            if !path.is_empty() {
                maps.insert(usage.into(), path);
            }
        }
    }
    if r.has(node, "Maps")? {
        for map in array(r, node, "Maps")? {
            let label = string(r, map, "Usage")?;
            let child = object(r, map, "Map")?;
            material_maps(r, child, maps, &label, depth + 1)?;
        }
    }
    Ok(())
}
fn values<const N: usize>(r: &mut Reader, f: Field) -> Result<[f32; N]> {
    let mut v = [0.; N];
    for (i, out) in v.iter_mut().enumerate() {
        *out = r.number(f.clone(), i as u32)?;
    }
    Ok(v)
}

/// Resolve an independent one-bone rig through the original model-to-mesh pointer.
/// Some animated-unit model archives package rigid decorations with their own rigs.
pub fn embedded_rigid_binding(
    r: &mut Reader,
    mesh_index: usize,
) -> Result<(crate::skeleton::Bone, crate::skeleton::Transform)> {
    let root = r.root();
    let meshes = array(r, root, "Meshes")?;
    let mesh = meshes.get(mesh_index).ok_or_else(|| crate::Error("Missing source mesh".into()))?;
    let mut binding = None;
    for model in array(r, root, "Models")? {
        let matches = array(r, model, "MeshBindings")?.into_iter().try_fold(false, |matched, node| {
            Ok::<_, crate::Error>(matched || object(r, node, "Mesh")?.data == mesh.data)
        })?;
        if !matches { continue; }
        require(binding.is_none(), "Multiple original models bind this mesh")?;
        let skeleton = object(r, model, "Skeleton")?;
        require(skeleton.data.valid(), "Original model has no embedded skeleton")?;
        let mut skeleton = crate::skeleton::read_skeleton_node(r, skeleton)?;
        require(skeleton.bones.len() == 1, "Embedded model rig is not rigid")?;
        let bone = skeleton.bones.pop().unwrap();
        let field = r.find(model, "InitialPlacement")?;
        let placement = crate::skeleton::read_transform(r, field)?;
        binding = Some((bone, placement));
    }
    binding.ok_or_else(|| crate::Error("No original model binds this mesh".into()))
}

pub fn read_model(r: &mut Reader) -> Result<Model> {
    let mut meshes = Vec::new();
    for node in array(r, r.root(), "Meshes")? {
        let name = string(r, node, "Name")?;
        let data = object(r, node, "PrimaryVertexData")?;
        let vertices = array(r, data, "Vertices")?;
        require(!vertices.is_empty(), "Empty source mesh")?;
        let raw_vertices = RawVertexStream::from_nodes(r, &vertices)?;
        let skinned = r.has(vertices[0], "BoneWeights")?;
        let mut scale = 1.;
        let mut render_layer = 1;
        if r.has(node, "ExtendedData")? {
            let ext = object(r, node, "ExtendedData")?;
            if ext.data.valid() && ext.type_ref.valid() {
                if r.has(ext, "VertexScale")? {
                    scale = number(r, ext, "VertexScale")?;
                }
                if r.has(ext, "meshRenderLayer")? {
                    render_layer = unsigned(r, ext, "meshRenderLayer")?;
                }
            }
        }
        require(scale.is_finite() && scale > 0., "Invalid mesh vertex scale")?;
        let mut bone_names = Vec::new();
        if skinned {
            for binding in array(r, node, "BoneBindings")? {
                let name = string(r, binding, "BoneName")?;
                require(!name.is_empty(), "Empty mesh bone binding")?;
                bone_names.push(name);
            }
            require(!bone_names.is_empty(), "Missing mesh bone bindings")?;
        }
        // a rigid mesh's single binding; skinned meshes keep `bone_names` unchanged.
        let mut rigid_bone = None;
        if !skinned && r.has(node, "BoneBindings")? {
            let bindings = array(r, node, "BoneBindings")?;
            if let [binding] = bindings[..] {
                let name = string(r, binding, "BoneName")?;
                rigid_bone = (!name.is_empty()).then_some(name);
            }
        }
        let mut output = Vec::with_capacity(vertices.len());
        for vertex in &vertices {
            let p = r.find(*vertex, "Position")?;
            let mut position = values::<3>(r, p)?;
            for v in &mut position {
                *v *= scale;
                require(v.is_finite(), "Nonfinite scaled mesh position")?;
            }
            let n = r.find(*vertex, "Normal")?;
            let normal = values(r, n)?;
            let uv = r.find(*vertex, "TextureCoordinates0")?;
            let uv = values(r, uv)?;
            let mut joints = [0; 4];
            let mut weights = [1., 0., 0., 0.];
            if skinned {
                let indices = r.find(*vertex, "BoneIndices")?;
                let mut w = r.find(*vertex, "BoneWeights")?;
                require(
                    indices.member.array == 4 && w.member.array == 4,
                    "Expected four original influences",
                )?;
                if w.member.kind == 14 {
                    w.member.kind = 12;
                } else if w.member.kind == 18 {
                    w.member.kind = 16;
                }
                let mut sum = 0.;
                for k in 0..4 {
                    let i = r.number(indices.clone(), k as u32)?;
                    require(
                        i >= 0. && i < bone_names.len() as f32 && i == i.floor(),
                        "Invalid original mesh-local bone slot",
                    )?;
                    joints[k] = i as u32;
                    weights[k] = r.number(w.clone(), k as u32)?;
                    require(weights[k] >= 0., "Negative bone weight")?;
                    sum += weights[k];
                }
                for (k, v) in weights.iter_mut().enumerate() {
                    *v = if sum > 0. {
                        *v / sum
                    } else if k == 0 {
                        1.
                    } else {
                        0.
                    };
                }
            }
            output.push(Vertex {
                position,
                normal,
                uv,
                joints,
                weights,
            });
        }
        let topology = object(r, node, "PrimaryTopology")?;
        let topology_indices = r.topology_indices(topology)?;
        require(
            !topology_indices.is_empty() && topology_indices.len() % 3 == 0,
            "Invalid source triangle array",
        )?;
        require(
            topology_indices.iter().all(|&index| (index as usize) < vertices.len()),
            "Source index outside vertex list",
        )?;
        let mut materials = vec![];
        if r.has(node, "MaterialBindings")? {
            for binding in array(r, node, "MaterialBindings")? {
                let material = object(r, binding, "Material")?;
                let mut material_name = String::new();
                if material.data.valid() && material.type_ref.valid() && r.has(material, "Name")? {
                    material_name = string(r, material, "Name")?;
                }
                let mut maps = TextureMaps::new();
                material_maps(r, material, &mut maps, "", 0)?;
                let mut technique = None;
                if material.data.valid() && material.type_ref.valid() && r.has(material, "ExtendedData")? {
                    let ext = object(r, material, "ExtendedData")?;
                    if ext.data.valid() && ext.type_ref.valid() && r.has(ext, "technique")? {
                        let t = string(r, ext, "technique")?;
                        if !t.is_empty() {
                            technique = Some(t);
                        }
                    }
                }
                materials.push((material_name, maps, technique));
            }
        }
        let mut groups = vec![];
        if r.has(topology, "Groups")? {
            for group in array(r, topology, "Groups")? {
                let material = unsigned(r, group, "MaterialIndex")?;
                let first = unsigned(r, group, "TriFirst")?;
                let count = unsigned(r, group, "TriCount")?;
                require(
                    first as usize <= topology_indices.len() / 3
                        && count as usize <= topology_indices.len() / 3 - first as usize
                        && (material as usize) < materials.len(),
                    "Original group range/material out of bounds",
                )?;
                let (ref material_name, ref maps, ref technique) = materials[material as usize];
                groups.push(TopologyGroup {
                    first_index: first * 3,
                    index_count: count * 3,
                    material,
                    material_name: material_name.clone(),
                    texture_maps: maps.clone(),
                    technique: technique.clone(),
                });
            }
        }
        if groups.is_empty() {
            require(
                !skinned && materials.len() <= 1,
                "Missing topology groups for material splitting",
            )?;
            let (material_name, maps, technique) = materials.first().cloned().unwrap_or_default();
            groups.push(TopologyGroup {
                first_index: 0,
                index_count: topology_indices.len() as u32,
                material: 0,
                material_name,
                texture_maps: maps,
                technique,
            });
        }
        meshes.push(Mesh {
            name,
            vertices: output,
            indices: topology_indices,
            vertex_scale: scale,
            skinned,
            bone_names,
            rigid_bone,
            groups,
            render_layer,
            raw_vertices,
        });
    }
    require(!meshes.is_empty(), "No original GR2 meshes")?;
    Ok(Model { meshes })
}

/// The source Models of a GR2 file (name, `isShadowProxy`, `lodLevel`, bound mesh names) against the
/// root `Meshes` names, as the original loader groups them (traverses `Models` and each `MeshBindings`, buckets the
/// proxy models apart; wiki `Roof fade` "Shadow proxies").
#[derive(Clone, Debug, PartialEq)]
pub struct SourceModel {
    pub name: String,
    pub shadow_proxy: Option<f32>,
    pub lod_level: Option<f32>,
    pub meshes: Vec<String>,
}
pub fn source_models(r: &mut Reader) -> Result<(Vec<String>, Vec<SourceModel>)> {
    let root = r.root();
    let mut names = vec![];
    for node in array(r, root, "Meshes")? {
        names.push(string(r, node, "Name")?);
    }
    let mut models = vec![];
    for model in array(r, root, "Models")? {
        let name = string(r, model, "Name")?;
        let (mut shadow_proxy, mut lod_level) = (None, None);
        if r.has(model, "ExtendedData")? {
            let ext = object(r, model, "ExtendedData")?;
            if ext.data.valid() && ext.type_ref.valid() {
                if r.has(ext, "isShadowProxy")? {
                    shadow_proxy = Some(number(r, ext, "isShadowProxy").unwrap_or(f32::NAN));
                }
                if r.has(ext, "lodLevel")? {
                    lod_level = Some(number(r, ext, "lodLevel").unwrap_or(f32::NAN));
                }
            }
        }
        let mut meshes = vec![];
        for binding in array(r, model, "MeshBindings")? {
            let mesh = object(r, binding, "Mesh")?;
            meshes.push(if mesh.data.valid() && mesh.type_ref.valid() { string(r, mesh, "Name")? } else { "<null>".into() });
        }
        models.push(SourceModel { name, shadow_proxy, lod_level, meshes });
    }
    Ok((names, models))
}

#[cfg(test)]
mod proxy_audit {
    use super::*;
    /// The tavern (Lut Gholein `level01` / `level02`) and Act I cottage models: which Models are shadow proxies and
    /// whether their meshes are in the root `Meshes` our loader reads.
    #[test]
    #[ignore = "requires the installed game (D2R_GAME_FILES)"]
    fn installed_shadow_proxy_models() {
        let g = crate::gamefiles::require();
        let required = [
            ("act1_outdoors_cottages/", "/cottage01_lod0.model"),
            ("act2_town_building_tavern/", "/level01_lod0.model"),
            ("act2_town_building_tavern/", "/level02_lod0.model"),
        ];
        let mut picked: Vec<String> = g
            .paths()
            .filter(|p| p.ends_with(".model"))
            .filter(|p| (p.contains("act2") && (p.ends_with("/level01.model") || p.ends_with("/level02.model"))) || (p.contains("act1") && p.contains("cott")))
            .map(str::to_string)
            .collect();
        picked.sort();
        picked.truncate(40);
        // Keep the original exploratory sample, but never let it crowd out a required roof.
        for (folder, suffix) in required {
            let path = g.paths().find(|p| p.contains(folder) && p.ends_with(suffix)).unwrap_or_else(|| panic!("missing {suffix}"));
            if !picked.iter().any(|p| p == path) {
                picked.push(path.to_owned());
            }
        }
        println!("proxy-audit: {} models", picked.len());
        let mut proxies = 0;
        for rel in &picked {
            let roof = required.iter().any(|&(folder, suffix)| rel.contains(folder) && rel.ends_with(suffix));
            let before = proxies;
            let bytes = match g.read(rel) {
                Ok(b) => b,
                Err(e) => {
                    assert!(!roof, "{rel}: read failed {}", e.0);
                    println!("proxy-audit {rel}: read failed {}", e.0);
                    continue;
                }
            };
            let mut r = match Reader::new(&bytes) {
                Ok(r) => r,
                Err(e) => {
                    assert!(!roof, "{rel}: GR2 failed {}", e.0);
                    println!("proxy-audit {rel}: GR2 failed {}", e.0);
                    continue;
                }
            };
            match source_models(&mut r) {
                Ok((meshes, models)) => {
                    println!("proxy-audit {rel}: root Meshes {meshes:?}");
                    for m in &models {
                        let outside: Vec<_> = m.meshes.iter().filter(|n| !meshes.contains(n)).collect();
                        proxies += usize::from(m.shadow_proxy.is_some_and(|v| v.is_finite() && v != 0.));
                        println!("proxy-audit {rel}:   model {:?} isShadowProxy {:?} lodLevel {:?} meshes {:?} outside root {:?}", m.name, m.shadow_proxy, m.lod_level, m.meshes, outside);
                    }
                }
                Err(e) => println!("proxy-audit {rel}: models failed {}", e.0),
            }
            assert!(!roof || proxies > before, "{rel}: no readable shadow proxy");
        }
        println!("proxy-audit: {proxies} shadow-proxy models");
        assert!(!picked.is_empty());
    }
}
