//! water_materials (B3): placements and original section data of the forward-material
//! models (WaterMaterial now; GlassMaterial may join the same list later).
//!
//! The window admission ([`super::instance_generation::resolve`]) keeps only the Standard /
//! Foliage families: a WaterMaterial part is skipped there and reaches no draw. This
//! module lists the placements whose model binds a forward technique (from the same
//! catalog material records) and reads the original `.model` sections of that
//! technique: raw vertex rows, indices, the first 27 WaterMaterial words and the
//! original map paths. Nothing is substituted: a section that does not match the
//! original water profile (raw20 declaration, field types, maps) is WITHHELD with
//! its reason, never drawn with an invented value.
//!
//! STATIC: the WaterMaterial field order of `crate::water` (first 27 words; row 6.w and
//! rows 7/8 stay UNRESOLVED there and here). The flow map is `WaterFlowTexture` when the
//! material sets `UseFlowTexture`, else the installed default ([`crate::water::FLOW`]).
use super::scene::WindowScene;
use super::{Result, WindowError};
use d2r_assets::gr2::{Node, Reader};
use d2r_assets::model;

pub const WATER: &str = "WaterMaterial";
/// The camp lanterns' glass, the next forward technique of pass key 0x400000.
pub const GLASS: &str = "GlassMaterial";

/// The original WaterMaterial fields of the first 27 words (`crate::water` order).
pub const WORD_FIELDS: [(&str, u32); 21] = [
    ("ShallowAlbedo", 3),
    ("ShallowAlpha", 1),
    ("DeepAlbedo", 3),
    ("DeepAlpha", 1),
    ("WaterTransmissionDistanceMax", 1),
    ("SimulationNormalIntensity", 1),
    ("SimulationFlowSpeed", 1),
    ("SimulationTextureScale", 1),
    ("SimulationDisplacementScale", 1),
    ("WaterFlowNormalIntensity", 1),
    ("WaterFlowNormalSpeed", 1),
    ("WaterFlowNormalTextureScale", 1),
    ("WaterFlowNormalDetailTextureScale", 1),
    ("WaterFlowNormalDetailIntensity", 1),
    ("WaterFlowDirection", 1),
    ("WaterFlowIntensity", 1),
    ("FoamAlbedo", 3),
    ("ShoreFoamDepth", 1),
    ("ShoreFoamAnimationSpeed", 1),
    ("ShoreFoamTextureScale", 1),
    ("Roughness", 1),
];
/// Pixel map order of the original water program (t10, t11, t12; t13 = flow).
pub const PIXEL_MAPS: [&str; 3] = ["NormalTexture", "DetailNormalTexture", "FoamMaskTexture"];
pub const FLOW_MAP: &str = "WaterFlowTexture";
/// The original raw20 water vertex declaration (name, kind, lanes, offset, bytes).
pub const RAW20: [(&str, u32, u32, u32, u32); 4] = [
    ("Position", 17, 4, 0, 8),
    ("Normal", 13, 4, 8, 4),
    ("Tangent", 13, 4, 12, 4),
    ("TextureCoordinates0", 21, 2, 16, 4),
];

/// One placement whose model binds `technique`.
#[derive(Clone, Debug)]
pub struct ForwardPlace {
    /// Installed model game path (catalog key).
    pub model: String,
    /// World matrix, row-vector convention (translation in row 3).
    pub world: [[f64; 4]; 4],
    pub visible: u32,
    pub entity: String,
    /// Owner window (tiles).
    pub window: [i32; 2],
}

/// Placements of `windows` (tiles) whose catalog material record names `technique`,
/// in window order then scene order. Models without a record are not listed (the
/// scene build already failed for them).
pub fn forward_places(scene: &WindowScene, windows: impl IntoIterator<Item = [i32; 2]>, technique: &str) -> Vec<ForwardPlace> {
    let mut out = Vec::new();
    let mut admitted = std::collections::HashMap::new();
    for key in windows {
        for p in scene.owned(key) {
            let matches = admitted.entry(p.model.as_ref()).or_insert_with(|| {
                // A negative binding index avoids importing geometry the pass cannot draw.
                // Confirm possible matches and unreadable indices through the original catalogue.
                scene.catalog.may_bind_technique(&p.model, technique).unwrap_or(true)
                    && scene.catalog.record(&p.model).is_some_and(|r| r.materials.iter().any(|(_, t)| t.as_deref() == Some(technique)))
            });
            if *matches {
                out.push(ForwardPlace { model: p.model.to_string(), world: p.world, visible: p.visible, entity: p.entity.to_string(), window: key });
            }
        }
    }
    out
}

/// One WaterMaterial topology group of an original mesh.
#[derive(Clone, Debug)]
pub struct WaterSection {
    pub first_index: u32,
    pub index_count: u32,
    /// The first 27 original material words (f32 bits, [`WORD_FIELDS`] order).
    pub words: [u32; 27],
    /// Lower-case paths of [`PIXEL_MAPS`].
    pub maps: [String; 3],
    /// Lower-case flow map path (`WaterFlowTexture`, else the installed default).
    pub flow: String,
    pub use_flow: bool,
}

/// One original mesh with at least one WaterMaterial section.
#[derive(Clone, Debug)]
pub struct WaterMesh {
    pub name: String,
    pub render_layer: u32,
    pub vertex_scale: f32,
    pub stride: u32,
    pub vertex_count: u32,
    /// Exact original raw rows (raw20).
    pub raw: Vec<u8>,
    pub indices: Vec<u32>,
    pub sections: Vec<WaterSection>,
}

#[derive(Clone, Debug, Default)]
pub struct WaterModel {
    pub meshes: Vec<WaterMesh>,
    /// WITHHELD sections (`mesh/group: reason`).
    pub withheld: Vec<String>,
}

fn err<T>(s: impl Into<String>) -> Result<T> {
    Err(WindowError(s.into()))
}
fn gr2<T>(r: d2r_assets::Result<T>) -> Result<T> {
    r.map_err(|e| WindowError(format!("water GR2: {}", e.0)))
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
/// The 27 original words and `UseFlowTexture` of a WaterMaterial ExtendedData.
fn water_words(r: &mut Reader, ext: Node) -> Result<([u32; 27], bool)> {
    let f = gr2(r.find(ext, "UseFlowTexture"))?;
    if f.member.kind != 19 || f.member.array != 0 {
        return err("UseFlowTexture type");
    }
    let use_flow = gr2(r.number(f, 0))? != 0.;
    let mut words = [0; 27];
    let mut at = 0;
    for (name, count) in WORD_FIELDS {
        let f = gr2(r.find(ext, name))?;
        if f.member.kind != 10 || f.member.array != if count == 1 { 0 } else { count } {
            return err(format!("{name}: original field type/array"));
        }
        for i in 0..count {
            let v = gr2(r.number(f.clone(), i))?;
            if !v.is_finite() {
                return err(format!("{name}: not finite"));
            }
            words[at] = v.to_bits();
            at += 1;
        }
    }
    Ok((words, use_flow))
}
fn norm(p: &str) -> String {
    p.replace('\\', "/").to_ascii_lowercase()
}

/// The WaterMaterial sections of one original `.model` (`path` for messages only).
pub fn read_water_model(path: &str, bytes: &[u8]) -> Result<WaterModel> {
    let mut r = gr2(Reader::new(bytes))?;
    let m = gr2(model::read_model(&mut r))?;
    let root = r.root();
    let nodes = array(&mut r, root, "Meshes")?;
    if nodes.len() != m.meshes.len() {
        return err(format!("{path}: GR2 Meshes {} != model meshes {}", nodes.len(), m.meshes.len()));
    }
    let mut out = WaterModel::default();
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
            if technique(&mut r, ext)?.as_deref() != Some(WATER) {
                continue;
            }
            let at = format!("{path} mesh {mi} '{}' group {gi}", mesh.name);
            let section = (|| -> std::result::Result<WaterSection, String> {
                let raw = &mesh.raw_vertices;
                let f = raw.fields();
                let raw20 = !mesh.skinned
                    && raw.stride() == 20
                    && f.len() == RAW20.len()
                    && f.iter().zip(RAW20).all(|(f, (n, k, a, o, b))| f.name == n && f.original_kind == k && f.array_len == a && f.offset == o && f.byte_size == b);
                if !raw20 {
                    return Err("vertex declaration is not the original raw20 water declaration".into());
                }
                if g.index_count == 0 || g.index_count % 3 != 0 || g.first_index as usize + g.index_count as usize > mesh.indices.len() {
                    return Err("group index range".into());
                }
                if mesh.indices[g.first_index as usize..][..g.index_count as usize].iter().any(|&i| i >= raw.count()) {
                    return Err("index beyond the vertex rows".into());
                }
                let (words, use_flow) = water_words(&mut r, ext).map_err(|e| e.0)?;
                let map = |k: &str| g.texture_maps.get(k).map(|s| norm(s)).filter(|s| !s.is_empty());
                let mut maps: [String; 3] = Default::default();
                for (i, k) in PIXEL_MAPS.iter().enumerate() {
                    maps[i] = map(k).ok_or_else(|| format!("material map {k} missing"))?;
                }
                let flow = if use_flow { map(FLOW_MAP).ok_or("UseFlowTexture set but WaterFlowTexture missing")? } else { crate::water::FLOW.to_owned() };
                Ok(WaterSection { first_index: g.first_index, index_count: g.index_count, words, maps, flow, use_flow })
            })();
            match section {
                Ok(s) => sections.push(s),
                Err(e) => out.withheld.push(format!("{at}: {e}")),
            }
        }
        if !sections.is_empty() {
            let raw = &mesh.raw_vertices;
            out.meshes.push(WaterMesh {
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

#[cfg(test)]
mod forward_index_tests {
    use super::*;
    use crate::generation::{
        seed_pairing::UserSeed, seed_world::{level_refs, PlanOptions, SeedGenerator},
        window_producer::{variation_factory, EngineConfig, RetainedRingFiles, ProducerInputs, WindowEngine},
        world::WorldConfig,
    };
    use std::{path::PathBuf, sync::Arc};

    #[test]
    #[ignore = "requires installed game files and the private region5 compute fixture"]
    fn indexed_forward_placements_match_original_material_records() -> std::result::Result<(), Box<dyn std::error::Error>> {
        d2r_assets::gamefiles::init_from_env()?.ok_or("set D2R_GAME_FILES to the installed game cache")?;
        let root = PathBuf::from(std::env::var("D2R_WINDOW_FIXTURE_ROOT")?);
        let compute = Arc::new(RetainedRingFiles::region5(&root)?);
        for level in ["river-of-flame", "chaos-sanctuary", "rogue-encampment+blood-moor"] {
            let inputs = ProducerInputs::from_window_sources(&root, WorldConfig::default(), compute.clone())?;
            let opts = PlanOptions { variation: variation_factory(inputs.source.clone()) };
            let plan = SeedGenerator::open(&root)?.joined_plan(UserSeed::CommandLine(3101), 0, &level_refs(level).ok_or("level names")?, &opts)?.plan;
            let tiles = plan.size_cells.map(|x| x as i32 * 8);
            let engine = WindowEngine::new(inputs.with_plan(plan)?, EngineConfig::default());
            let hood = engine.neighbourhood(0)?;
            let scene = hood.scene.as_ref().map_err(|e| e.clone())?;
            let keys: Vec<_> = (0..tiles[1]).step_by(16).flat_map(|z| (0..tiles[0]).step_by(16).map(move |x| [x, z])).collect();
            let techniques = ["LavaMaterial", WATER, GLASS];
            let results = techniques.map(|tech| forward_places(scene, keys.iter().copied(), tech));
            for (tech, indexed) in techniques.iter().zip(&results) {
                let mut expected = Vec::new();
                for &key in &keys {
                    for p in scene.owned(key) {
                        if scene.catalog.record(&p.model).is_some_and(|r| r.materials.iter().any(|(_, t)| t.as_deref() == Some(*tech))) {
                            expected.push((p, key));
                        }
                    }
                }
                println!("{level} {tech}: {} exact placements", expected.len());
                assert_eq!(indexed.len(), expected.len());
                for (a, (b, key)) in indexed.iter().zip(expected) {
                    assert_eq!((a.model.as_str(), a.entity.as_str(), a.visible, a.window, a.world), (b.model.as_ref(), b.entity.as_ref(), b.visible, key, b.world));
                }
            }
        }
        Ok(())
    }
}
