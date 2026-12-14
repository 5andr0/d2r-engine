//! The skinned dropped-item meshes of the other ground kinds. The installed
//! dropped-item models (leather boots, sash, quilted / leather armor, the arrow quiver, the bows with their skinned
//! string, the flail chain, the pelts, the opened books, ...) hold meshes skinned to their entity's dropped-item rig,
//! as the Cap's squash mesh (`cap_ground`) and the gold piles (`gold_ground`) are. A rigid load refused them
//! ("static mesh"), so nothing was drawn in the connected client (move r30/r31b).
//!
//! - SOURCE: the entity's own skeleton and state machine; Ground mode 3 binds its flip clip (`mode_clip`, read with
//!   the same `ground_clip` as the Cap and the gold piles). A skinned mesh blends its palette (`bone_palette`); a
//!   rigid mesh of the same model follows its one bone (`rigid_bone`, one full weight, as `object_anim` poses
//!   rigid object meshes); a mesh without a bone binding keeps its rows. Every bound mesh is posed on the CPU at
//!   [`DROP_STEPS`] + 1 even times of the clip; the last pose is the settled item.
//! - Admitted when the entity lists one model and that model holds a skinned mesh. Several models, no Ground clip,
//!   or a palette the skeleton does not hold keep the refusal with its reason (no substitute).
//! - HYPOTHESIS (as `cap_ground` / `gold_ground`): the posed rows carry the whole bone motion, the COG included, so
//!   the instance matrix holds no separate cog pose (`Appearance::local` starts at identity). A mesh without a bone
//!   binding is drawn at its bind rows (UNRESOLVED whether the original moves it with the COG).

use super::{Error, ground_clip, skin_scale};
use crate::ground_actors::DROP_STEPS;
use crate::map_actor::{ModelInstances, Posed};
use d2r_assets::{actor::bone_palette, gr2::Reader, model::read_model, source::AssetSource};
use d2r_map::generation::object_pose::{raw_block, skin_rows};

/// The entity's one model holds a skinned mesh (the shape this loader admits).
pub(super) fn applies(src: &mut dyn AssetSource, paths: &[&str]) -> Result<bool, Error> {
    let [path] = paths else { return Ok(false) };
    let model = src.read(path)?;
    let model = read_model(&mut Reader::new(model.bytes())?)?;
    Ok(model.meshes.iter().any(|m| m.skinned))
}

enum Bind {
    Skinned(Vec<u32>),
    Rigid(usize),
}

pub(super) fn load(
    src: &mut dyn AssetSource,
    rig: (&str, &str),
    paths: &[&str],
    layers: &[(&str, u32)],
) -> Result<(ModelInstances, f32), Error> {
    let [path] = paths else { return Err(format!("skinned ground item: {} models, not one", paths.len()).into()) };
    let model = src.read(path)?;
    let model = read_model(&mut Reader::new(model.bytes())?)?;
    let states = src.read(rig.1)?;
    let (binding, file) = super::ground_mode_clip(&serde_json::from_slice(states.bytes())?)?;
    let bundle = src.read(&d2r_map::generation::object_pose::bundle_path(&file))?;
    let skeleton = src.read(rig.0)?;
    let (skeleton, clip) = ground_clip(skeleton.bytes(), bundle.bytes(), &binding, Some(&file))?;
    // (source mesh index, name, binding, raw rows, weights, vertex scale) of every bound mesh.
    let mut bound = Vec::new();
    for (index, mesh) in model.meshes.iter().enumerate() {
        let bind = if mesh.skinned {
            Bind::Skinned(bone_palette(mesh, &skeleton).map_err(|e| format!("{path} {}: {e}", mesh.name))?)
        } else if let Some(bone) = mesh.rigid_bone.as_deref().and_then(|b| skeleton.bones.iter().position(|s| s.name == b)) {
            Bind::Rigid(bone)
        } else {
            continue;
        };
        let weights: Vec<_> = mesh.vertices.iter().map(|vertex| (vertex.joints, vertex.weights)).collect();
        bound.push((index, mesh.name.clone(), bind, raw_block(&mesh.raw_vertices)?, weights, mesh.vertex_scale));
    }
    let rows = |frame: usize| -> Result<Vec<(String, Vec<u8>)>, Error> {
        // The last step is the clip end exactly (f32 rounding past it is clamped, as `gold_ground`).
        let t = (clip.duration * frame as f32 / DROP_STEPS as f32).min(clip.duration);
        let pose = d2r_animation::pose_original(&skeleton, &clip, t)?;
        let mut out = Vec::with_capacity(bound.len());
        for (_, name, bind, raw, weights, scale) in &bound {
            let scale = skin_scale(*scale);
            let posed = match bind {
                Bind::Skinned(palette) => {
                    let skins: Vec<_> = palette.iter().map(|&bone| pose.skin[bone as usize]).collect();
                    skin_rows(raw, weights, &skins, scale)
                }
                Bind::Rigid(bone) => {
                    let one = vec![([0u32; 4], [1., 0., 0., 0.]); weights.len()];
                    skin_rows(raw, &one, &[pose.skin[*bone]], scale)
                }
            }
            .map_err(|e| format!("{path} {name}: {e}"))?;
            out.push((name.clone(), posed.bytes));
        }
        Ok(out)
    };
    let first = rows(0)?;
    // The skinned meshes need their rows at load (by source mesh index); the rigid ones are replaced by name after.
    let posed: Posed = bound.iter().zip(&first)
        .filter(|((.., bind, _, _, _), _)| matches!(bind, Bind::Skinned(_)))
        .map(|((index, ..), (_, r))| (((*path).to_owned(), *index), r.clone()))
        .collect();
    let mut models = ModelInstances::load_layers(src, paths, &[], &posed, layers)?;
    models.set_named_pose(&first)?;
    for frame in 1..=DROP_STEPS {
        models.append_named_pose(&rows(frame)?)?;
    }
    Ok((models, clip.duration))
}
