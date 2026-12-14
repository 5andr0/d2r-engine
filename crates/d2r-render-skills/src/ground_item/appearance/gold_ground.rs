//! The four gold pile ground meshes (`gold_ground`). Each pile model holds one skinned mesh whose
//! coin bones (15, 25, 43 and 81 for small .. xlarge, wiki "Items/Gold piles") the Ground-mode flip clip moves, as the
//! Cap's squash palette (`cap_ground`). The mesh is skinned on the CPU at [`DROP_STEPS`] + 1 even times of the
//! clip, and the last pose is the settled pile.
//!
//! - The rig and the clip come from the entity itself (its skeleton and state machine, Ground mode 3 binds
//!   `gold_<size>_flip001`, wiki). The entity must be one of the four pile entities with one model and one skinned
//!   mesh, else the kind is refused with the reason.
//! - HYPOTHESIS (as `cap_ground`): the skin palette carries the whole bone motion, the COG included, so the instance
//!   matrix holds no separate cog pose (`Appearance::local` starts at identity).

use super::{Error, ground_clip, skin_scale};
use crate::ground_actors::DROP_STEPS;
use crate::map_actor::{ModelInstances, Posed};
use d2r_assets::{actor::bone_palette, gr2::Reader, model::read_model, source::AssetSource};
use d2r_map::generation::object_pose::{raw_block, skin_rows};

/// The four pile entities (`gold_ground::GOLD_ASSETS` under the misc folder).
pub(super) const ENTITIES: [&str; 4] = [
    "data/hd/items/misc/gold/gold_small.json",
    "data/hd/items/misc/gold/gold_medium.json",
    "data/hd/items/misc/gold/gold_large.json",
    "data/hd/items/misc/gold/gold_xlarge.json",
];

pub(super) fn load(
    src: &mut dyn AssetSource,
    rig: (&str, &str),
    paths: &[&str],
    layers: &[(&str, u32)],
) -> Result<(ModelInstances, f32), Error> {
    let [path] = paths else { return Err(format!("gold pile: {} models, not one", paths.len()).into()) };
    let model = src.read(path)?;
    let model = read_model(&mut Reader::new(model.bytes())?)?;
    let [mesh] = model.meshes.as_slice() else { return Err(format!("gold pile {path}: not one mesh").into()) };
    if !mesh.skinned {
        return Err(format!("gold pile {path} {}: not skinned", mesh.name).into());
    }
    let states = src.read(rig.1)?;
    let (binding, file) = d2r_map::generation::object_pose::mode_clip(&serde_json::from_slice(states.bytes())?, 3)?;
    let bundle = src.read(&d2r_map::generation::object_pose::bundle_path(&file))?;
    let skeleton = src.read(rig.0)?;
    let (skeleton, clip) = ground_clip(skeleton.bytes(), bundle.bytes(), &binding, Some(&file))?;
    let palette = bone_palette(mesh, &skeleton)?;
    let weights: Vec<_> = mesh.vertices.iter().map(|vertex| (vertex.joints, vertex.weights)).collect();
    let raw = raw_block(&mesh.raw_vertices)?;
    let rows = |frame| -> Result<Vec<u8>, Error> {
        // The last step is the clip end exactly (0.9333334 x 100 / 100 rounds past it in f32).
        let t = (clip.duration * frame as f32 / DROP_STEPS as f32).min(clip.duration);
        let pose = d2r_animation::pose_original(&skeleton, &clip, t)?;
        let skins: Vec<_> = palette.iter().map(|&bone| pose.skin[bone as usize]).collect();
        Ok(skin_rows(&raw, &weights, &skins, skin_scale(mesh.vertex_scale))?.bytes)
    };
    let first = Posed::from([(((*path).to_owned(), 0), rows(0)?)]);
    let mut models = ModelInstances::load_layers(src, paths, &[], &first, layers)?;
    for frame in 1..=DROP_STEPS {
        models.append_single_mesh_pose(rows(frame)?)?;
    }
    Ok((models, clip.duration))
}
