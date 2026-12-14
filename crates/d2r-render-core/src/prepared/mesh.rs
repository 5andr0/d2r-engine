//! Particle mesh parts as the 862 builder's `mesh()` step reads them (tools/Importer recipe ->
//! `ModelReader.Load` -> asset.json/mesh.bin): one part per (GR2 mesh with vertices, topology group), each
//! part carrying the whole mesh's positions (x VertexScale), normals and TextureCoordinates0 and the
//! group's index range. Read with the Rust GR2 reader (`d2r_assets::model`), no granny2.dll.
use d2r_assets::{Error, Result};

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: String,
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub uvs: Vec<f32>,
    pub indices: Vec<u32>,
    /// Original `DiffuseColor0` (u8 RGBA per vertex) when the mesh vertex type declares it.
    pub colors: Option<Vec<[u8; 4]>>,
}

/// owned_builder `mesh('quad')`.
pub fn quad() -> Vec<Part> {
    vec![Part {
        name: "renderer quad".into(),
        positions: vec![-0.5, -0.5, 0., 0.5, -0.5, 0., 0.5, 0.5, 0., -0.5, 0.5, 0.],
        normals: [0., 0., -1.].repeat(4),
        uvs: vec![0., 1., 1., 1., 1., 0., 0., 0.],
        indices: vec![0, 1, 2, 2, 3, 0],
        colors: None,
    }]
}

/// Parts of an original `.model` (GR2).
pub fn parts(bytes: &[u8]) -> Result<Vec<Part>> {
    let mut r = d2r_assets::gr2::Reader::new(bytes)?;
    let model = d2r_assets::model::read_model(&mut r)?;
    let mut out = Vec::new();
    for m in &model.meshes {
        let positions: Vec<f32> = m.vertices.iter().flat_map(|v| v.position).collect();
        let normals: Vec<f32> = m.vertices.iter().flat_map(|v| v.normal).collect();
        let uvs: Vec<f32> = m.vertices.iter().flat_map(|v| v.uv).collect();
        if !positions.iter().chain(&normals).chain(&uvs).all(|x| x.is_finite()) {
            return Err(Error(format!("prepared mesh: non-finite vertex data in {}", m.name)));
        }
        let raw = &m.raw_vertices;
        let colors = match raw.field("DiffuseColor0") {
            Ok(f) if f.byte_size == 4 => Some((0..raw.count()).map(|i| raw.attribute_bytes(i, "DiffuseColor0").map(|b| [b[0], b[1], b[2], b[3]])).collect::<Result<Vec<_>>>()?),
            _ => None,
        };
        for g in &m.groups {
            let (a, n) = (g.first_index as usize, g.index_count as usize);
            out.push(Part { name: m.name.clone(), positions: positions.clone(), normals: normals.clone(), uvs: uvs.clone(), indices: m.indices[a..a + n].to_vec(), colors: colors.clone() });
        }
    }
    if out.is_empty() {
        return Err(Error("prepared mesh: no renderable meshes".into()));
    }
    Ok(out)
}
