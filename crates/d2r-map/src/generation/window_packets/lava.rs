//! rof (lava pass, CPU side): the original LavaMaterial sections of a placed `.model`.
//!
//! The window admission ([`super::instance_generation::resolve`]) keeps only the Standard / Foliage
//! families, so a LavaMaterial part (the River of Flame flow surfaces, e.g.
//! `act4_lava_river_flow/lava_lavan_lod0.model`) reaches no draw. This module reads, from the
//! original model only: the raw20 vertex rows and indices, the `LavaConstants` (12 fields) and the
//! three `LavaLayerConstants` (10 fields each) of the material's ExtendedData, and the 13 map paths
//! (flow + 3 layers x Albedo / Normal / ORM / Mask). Placements come from
//! [`super::water_materials::forward_places`] with technique [`LAVA`].
//!
//! The material constant block of the original lava program (`ps_lava_p`, CB4[20]) is packed by
//! [`material_rows`]; the row/lane meaning is read from the program's own code (shader-code
//! reading, see wiki "River of Flame start" § Lava): grades per lane in [`material_rows`].
//! Nothing is substituted: a section that does not match is WITHHELD with its reason.
use super::{Result, WindowError};
use d2r_assets::gr2::{Node, Reader};
use d2r_assets::model;

pub const LAVA: &str = "LavaMaterial";

/// `LavaConstants` fields in the original file order.
pub const CONSTANT_FIELDS: [&str; 12] = [
    "SimulationNormalIntensity",
    "SimulationFlowSpeed",
    "SimulationTextureScale",
    "SimulationDisplacementScale",
    "LavaFlowNormalIntensity",
    "LavaFlowNormalSpeed",
    "LavaFlowTextureScale",
    "LavaFlowIntensity",
    "LavaFlowDirection",
    "LavaEmissiveIntensity",
    "LavaShorelineThresholdHard",
    "LavaShorelineThresholdSoft",
];
/// `LavaLayerConstants[k]` fields in the original file order (`IsNoiseInverted` is the bool).
pub const LAYER_FIELDS: [&str; 10] = [
    "IsNoiseInverted",
    "HeightBlendThreshold",
    "NoiseScale",
    "NoiseTilingOffset",
    "HeightBias",
    "NormalIntensity",
    "EmissiveIntensity",
    "FlowIntensity",
    "FlowSpeed",
    "TextureScale",
];
pub const LAYERS: usize = 3;
pub const FLOW_MAP: &str = "LavaFlowTexture";
/// Per-layer map keys: layer 0 no suffix, layer 1 suffix `2`, layer 2 suffix `Top`.
pub const LAYER_SUFFIX: [&str; LAYERS] = ["", "2", "Top"];
pub const LAYER_MAPS: [&str; 4] = ["AlbedoTexture", "NormalTexture", "ORMTexture", "MaskTexture"];
/// The original raw20 declaration (the same as the water surfaces).
pub use super::water_materials::RAW20;
/// CB4 of `ps_lava_p`: 20 rows of 4 words.
pub const CB4_ROWS: usize = 20;

/// One LavaMaterial topology group of an original mesh.
#[derive(Clone, Debug)]
pub struct LavaSection {
    pub first_index: u32,
    pub index_count: u32,
    /// `LavaConstants` (f32 bits, [`CONSTANT_FIELDS`] order).
    pub constants: [u32; 12],
    /// `LavaLayerConstants` (f32 bits; `IsNoiseInverted` as 0 / 1 integer bits, [`LAYER_FIELDS`] order).
    pub layers: [[u32; 10]; LAYERS],
    /// Lower-case flow map path.
    pub flow: String,
    /// Lower-case paths, `[layer][Albedo, Normal, ORM, Mask]`.
    pub maps: [[String; 4]; LAYERS],
}

#[derive(Clone, Debug)]
pub struct LavaMesh {
    pub name: String,
    pub render_layer: u32,
    pub vertex_scale: f32,
    pub stride: u32,
    pub vertex_count: u32,
    pub raw: Vec<u8>,
    pub indices: Vec<u32>,
    pub sections: Vec<LavaSection>,
}

#[derive(Clone, Debug, Default)]
pub struct LavaModel {
    pub meshes: Vec<LavaMesh>,
    pub withheld: Vec<String>,
}

fn err<T>(s: impl Into<String>) -> Result<T> {
    Err(WindowError(s.into()))
}
fn gr2<T>(r: d2r_assets::Result<T>) -> Result<T> {
    r.map_err(|e| WindowError(format!("lava GR2: {}", e.0)))
}
fn object(r: &mut Reader, n: Node, key: &str) -> Result<Node> {
    let f = gr2(r.find(n, key))?;
    gr2(r.object(f))
}
fn array(r: &mut Reader, n: Node, key: &str) -> Result<Vec<Node>> {
    let f = gr2(r.find(n, key))?;
    gr2(r.array(f))
}
fn technique(r: &mut Reader, ext: Node) -> Result<Option<String>> {
    if !gr2(r.has(ext, "technique"))? {
        return Ok(None);
    }
    let f = gr2(r.find(ext, "technique"))?;
    if f.member.kind != 8 {
        return Ok(None);
    }
    Ok(Some(gr2(r.string(f))?))
}
/// One f32 field (kind 10, scalar).
fn real(r: &mut Reader, n: Node, name: &str) -> Result<u32> {
    let f = gr2(r.find(n, name))?;
    if f.member.kind != 10 || f.member.array != 0 {
        return err(format!("{name}: original field type/array"));
    }
    let v = gr2(r.number(f, 0))?;
    if !v.is_finite() {
        return err(format!("{name}: not finite"));
    }
    Ok(v.to_bits())
}
fn words(r: &mut Reader, ext: Node) -> Result<([u32; 12], [[u32; 10]; LAYERS])> {
    let c = object(r, ext, "LavaConstants")?;
    let mut constants = [0; 12];
    for (i, n) in CONSTANT_FIELDS.iter().enumerate() {
        constants[i] = real(r, c, n)?;
    }
    let ls = array(r, ext, "LavaLayerConstants")?;
    if ls.len() != LAYERS {
        return err(format!("LavaLayerConstants: {} layers, the program reads {LAYERS}", ls.len()));
    }
    let mut layers = [[0; 10]; LAYERS];
    for (k, l) in ls.into_iter().enumerate() {
        let f = gr2(r.find(l, LAYER_FIELDS[0]))?;
        if f.member.kind != 19 || f.member.array != 0 {
            return err("IsNoiseInverted: original field type");
        }
        layers[k][0] = (gr2(r.number(f, 0))? != 0.) as u32;
        for (i, n) in LAYER_FIELDS.iter().enumerate().skip(1) {
            layers[k][i] = real(r, l, n)?;
        }
    }
    Ok((constants, layers))
}
fn norm(p: &str) -> String {
    p.replace('\\', "/").to_ascii_lowercase()
}

/// The LavaMaterial sections of one original `.model` (`path` for messages only).
pub fn read_lava_model(path: &str, bytes: &[u8]) -> Result<LavaModel> {
    let mut r = gr2(Reader::new(bytes))?;
    let m = gr2(model::read_model(&mut r))?;
    let root = r.root();
    let nodes = array(&mut r, root, "Meshes")?;
    if nodes.len() != m.meshes.len() {
        return err(format!("{path}: GR2 Meshes {} != model meshes {}", nodes.len(), m.meshes.len()));
    }
    let mut out = LavaModel::default();
    for (mi, mesh) in m.meshes.iter().enumerate() {
        let bindings = array(&mut r, nodes[mi], "MaterialBindings")?;
        let mut sections = Vec::new();
        for (gi, g) in mesh.groups.iter().enumerate() {
            let Some(&binding) = bindings.get(g.material as usize) else { continue };
            let mat = object(&mut r, binding, "Material")?;
            if !gr2(r.has(mat, "ExtendedData"))? {
                continue;
            }
            let ext = object(&mut r, mat, "ExtendedData")?;
            if technique(&mut r, ext)?.as_deref() != Some(LAVA) {
                continue;
            }
            let at = format!("{path} mesh {mi} '{}' group {gi}", mesh.name);
            let section = (|| -> std::result::Result<LavaSection, String> {
                let raw = &mesh.raw_vertices;
                let f = raw.fields();
                let raw20 = !mesh.skinned
                    && raw.stride() == 20
                    && f.len() == RAW20.len()
                    && f.iter().zip(RAW20).all(|(f, (n, k, a, o, b))| f.name == n && f.original_kind == k && f.array_len == a && f.offset == o && f.byte_size == b);
                if !raw20 {
                    return Err("vertex declaration is not the original raw20 declaration".into());
                }
                if g.index_count == 0 || g.index_count % 3 != 0 || g.first_index as usize + g.index_count as usize > mesh.indices.len() {
                    return Err("group index range".into());
                }
                if mesh.indices[g.first_index as usize..][..g.index_count as usize].iter().any(|&i| i >= raw.count()) {
                    return Err("index beyond the vertex rows".into());
                }
                let (constants, layers) = words(&mut r, ext).map_err(|e| e.0)?;
                let map = |k: &str| g.texture_maps.get(k).map(|s| norm(s)).filter(|s| !s.is_empty()).ok_or_else(|| format!("material map {k} missing"));
                let flow = map(FLOW_MAP)?;
                let mut maps: [[String; 4]; LAYERS] = Default::default();
                for (k, suf) in LAYER_SUFFIX.iter().enumerate() {
                    for (i, base) in LAYER_MAPS.iter().enumerate() {
                        maps[k][i] = map(&format!("{base}{suf}"))?;
                    }
                }
                Ok(LavaSection { first_index: g.first_index, index_count: g.index_count, constants, layers, flow, maps })
            })();
            match section {
                Ok(s) => sections.push(s),
                Err(e) => out.withheld.push(format!("{at}: {e}")),
            }
        }
        if !sections.is_empty() {
            let raw = &mesh.raw_vertices;
            out.meshes.push(LavaMesh {
                name: mesh.name.clone(),
                render_layer: mesh.render_layer,
                vertex_scale: mesh.vertex_scale,
                stride: raw.stride(),
                vertex_count: raw.count(),
                raw: raw.bytes().to_vec(),
                indices: mesh.indices.clone(),
                sections,
            });
        }
    }
    Ok(out)
}

/// The CB4[20] rows of `ps_lava_p` for one section (f32 bits; integers as integer bits).
///
/// Layout read from the program's code (`ps_lava_p.bin`, DXBC at offset 236): 5 header rows, then
/// layer `k` at rows `5k + 5 ..= 5k + 9` (the layer loop indexes `cb4[5k + 5..7]`; layer 0 is the
/// unrolled first iteration at rows 5..7). Lane grades:
/// - row 1 `[LavaFlowNormalIntensity, LavaFlowNormalSpeed, LavaFlowDirection, LavaFlowTextureScale]`,
///   row 2 `[LavaFlowIntensity, LavaEmissiveIntensity, LavaShorelineThresholdHard,
///   LavaShorelineThresholdSoft]`: STATIC by use (sincos = direction, x time = speed, x 0.04 x world
///   = texture scale, depth-difference subtract / divide = hard / soft shoreline, final emissive
///   multiply = emissive).
/// - row 0 `[SimulationNormalIntensity, SimulationFlowSpeed, SimulationTextureScale,
///   SimulationDisplacementScale]`: HYPOTHESIS (not read by `ps_lava_p`; `vs_lava_v` writes zero
///   displacement), packed in file order.
/// - layer row +5 `[HeightBlendThreshold, NoiseScale, NoiseTilingOffset, HeightBias]`: .y/.z
///   STATIC (mask uv scale / offset); .x/.w pairing HYPOTHESIS (.x is added to the height before
///   the blend, .w saturating-added to the mask).
/// - layer row +6 `[IsNoiseInverted, NormalIntensity, EmissiveIntensity, TextureScale]`: STATIC by
///   use (movc selector of `1 - mask`, x row1.x, x the emissive channel, uv scale).
/// - layer row +7 `[FlowIntensity, FlowSpeed, flag, 0]`: .x/.y STATIC by use; .z is an INTEGER
///   flag (`1 - flag` scales a per-cell noise phase) with no field in the file: UNRESOLVED, zero.
/// - rows 3, 4, layer rows +8, +9: not read by the program: zero.
pub fn material_rows(s: &LavaSection) -> [[u32; 4]; CB4_ROWS] {
    let c = &s.constants;
    let mut rows = [[0u32; 4]; CB4_ROWS];
    rows[0] = [c[0], c[1], c[2], c[3]];
    rows[1] = [c[4], c[5], c[8], c[6]];
    rows[2] = [c[7], c[9], c[10], c[11]];
    for (k, l) in s.layers.iter().enumerate() {
        let b = 5 * k + 5;
        rows[b] = [l[1], l[2], l[3], l[4]];
        rows[b + 1] = [l[0], l[5], l[6], l[9]];
        rows[b + 2] = [l[7], l[8], 0, 0];
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cb4_rows_follow_the_program_layout() {
        let f = |v: f32| v.to_bits();
        let constants = [5., 1., 1., 1., 1., 0.3, 1., 1., 1.57, 5., 0.1, 2.2].map(f);
        let layer = |inv: u32, e: f32| [inv, f(0.01), f(0.2), f(0.0), f(1.0), f(2.0), f(e), f(1.5), f(3.0), f(1.25)];
        let s = LavaSection { first_index: 0, index_count: 3, constants, layers: [layer(0, 65.), layer(1, 60.), layer(0, 2.)], flow: String::new(), maps: Default::default() };
        let r = material_rows(&s);
        assert_eq!(r[1], [f(1.), f(0.3), f(1.57), f(1.)]);
        assert_eq!(r[2], [f(1.), f(5.), f(0.1), f(2.2)]);
        assert_eq!(r[6], [0, f(2.0), f(65.), f(1.25)]);
        assert_eq!(r[11], [1, f(2.0), f(60.), f(1.25)]);
        assert_eq!(r[17], [f(1.5), f(3.0), 0, 0]);
        assert_eq!((r[3], r[4], r[8], r[9], r[19]), ([0; 4], [0; 4], [0; 4], [0; 4], [0; 4]));
    }
}
