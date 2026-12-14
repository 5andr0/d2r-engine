//! The installed Cap ground mesh uses the seven-bone squash palette below the animated COG.

use super::{ground_clip, skin_scale, Error};
use crate::ground_actors::DROP_STEPS;
use crate::map_actor::{ModelInstances, Posed};
use d2r_assets::{actor::bone_palette, gr2::Reader, model::read_model, source::AssetSource};
use d2r_map::generation::object_pose::{raw_block, skin_rows};

pub(super) const ENTITY: &str = "data/hd/items/armor/helmet/cap_hat.json";
const MODEL: &str = "data/hd/items/dropped_items/cap_hat_lod0.model";
const SKELETON: &str = "data/hd/items/dropped_items/skeleton/dropped_items_helmet.skeleton";
const MACHINE: &str = "data/hd/items/dropped_items/dropped_items_cap_flip_ne.json";
const PALETTE: [&str; 7] = ["squash_cog", "C_squash_01", "R_squash_01", "L_squash_01", "C_squash_02", "L_squash_02", "R_squash_02"];

pub(super) fn load(
    src: &mut dyn AssetSource,
    rig: (&str, &str),
    paths: &[&str],
    layers: &[(&str, u32)],
) -> Result<(ModelInstances, f32), Error> {
    if rig != (SKELETON, MACHINE) || paths != [MODEL] || !layers.iter().any(|&(path, mask)| path == MODEL && mask & 128 != 0) {
        return Err("Cap Ground rig, model or visible layer differs from the installed binding".into());
    }
    let model = src.read(MODEL)?;
    let model = read_model(&mut Reader::new(model.bytes())?)?;
    let [mesh] = model.meshes.as_slice() else { return Err("Cap Ground model does not have one mesh".into()); };
    if mesh.name != "cap_hat_MeshShape" || !mesh.skinned || mesh.render_layer != 128 || mesh.bone_names != PALETTE {
        return Err("Cap Ground squash mesh or palette differs from the installed binding".into());
    }
    let states = src.read(MACHINE)?;
    let (binding, file) = d2r_map::generation::object_pose::mode_clip(&serde_json::from_slice(states.bytes())?, 3)?;
    let bundle = src.read(&d2r_map::generation::object_pose::bundle_path(&file))?;
    let skeleton = src.read(SKELETON)?;
    let (skeleton, clip) = ground_clip(skeleton.bytes(), bundle.bytes(), &binding, Some(&file))?;
    let palette = bone_palette(mesh, &skeleton)?;
    let weights: Vec<_> = mesh.vertices.iter().map(|vertex| (vertex.joints, vertex.weights)).collect();
    let raw = raw_block(&mesh.raw_vertices)?;
    let rows = |frame| -> Result<Vec<u8>, Error> {
        let t = clip.duration * frame as f32 / DROP_STEPS as f32;
        let pose = d2r_animation::pose_original(&skeleton, &clip, t)?;
        let skins: Vec<_> = palette.iter().map(|&bone| pose.skin[bone as usize]).collect();
        Ok(skin_rows(&raw, &weights, &skins, skin_scale(mesh.vertex_scale))?.bytes)
    };
    let first = Posed::from([((MODEL.to_owned(), 0), rows(0)?)]);
    let mut models = ModelInstances::load_layers(src, paths, &[], &first, layers)?;
    for frame in 1..=DROP_STEPS {
        models.append_single_mesh_pose(rows(frame)?)?;
    }
    Ok((models, clip.duration))
}
