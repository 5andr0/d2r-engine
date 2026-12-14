//! Original material scalar and animation bindings of the Bestiary actor.

use d2r_map::generation::model_import::import_model;
use serde_json::Value;
use std::collections::BTreeMap;

type MaterialKey = (usize, u32, u32, u32);

pub fn material_blocks(
    path: &str,
    bytes: &[u8],
) -> Result<BTreeMap<MaterialKey, [u32; 4]>, String> {
    let model = import_model(path, bytes).map_err(|error| error.to_string())?;
    Ok(model.parts.iter().filter_map(|part| {
        let (material, first_triangle, triangles) = part.group;
        let key = (part.raw_mesh, u32::try_from(material).ok()?,
            u32::try_from(first_triangle.checked_mul(3)?).ok()?,
            u32::try_from(triangles.checked_mul(3)?).ok()?);
        Some((key, model.materials.get(part.material_row?)?.scalar_block))
    }).collect())
}

#[derive(Clone, Copy)]
struct Key {
    at: f32,
    duration: f32,
    start: f32,
    end: f32,
}

#[derive(Clone, Default)] // Clone (ActorSet::with_clips)
pub struct Animation {
    clips: BTreeMap<String, BTreeMap<usize, Vec<Key>>>,
    pub draws: Vec<usize>,
}

impl Animation {
    pub fn read(input: &Value, groups: &[(String, usize)]) -> Self {
        let mut result = Self::default();
        for (clip, timeline) in input["timelines"].as_object().into_iter().flatten() {
            for event in timeline["animationEvents"].as_array().into_iter().flatten() {
                if event["type"] != "AnimateMaterialProperty" {
                    continue;
                }
                let parameter = |name: &str| event["eventParams"].as_array().into_iter().flatten()
                    .find(|p| p["parameterName"] == name).map(|p| &p["value"]).unwrap_or(&Value::Null);
                if parameter("materialProperty").as_u64() != Some(2) {
                    continue;
                }
                let number = |v: &Value| v.as_f64().map(|n| n as f32).filter(|x| x.is_finite());
                let (Some(mesh), Some(group), Some(at), Some(duration), Some(start), Some(end)) = (
                    parameter("subMeshName").as_str(), parameter("materialGroupIndex").as_u64(),
                    number(&event["eventTimestamp"]), number(&event["duration"]),
                    number(parameter("startValue")), number(parameter("endValue")),
                ) else { continue };
                // The original linear mode and constant keys need no interpolation adapter.
                if start != end && parameter("easingFunction").as_u64() != Some(0) {
                    println!("906 Bestiary emissive timeline {clip}/{mesh}: unsupported source easing");
                    continue;
                }
                for (draw, _) in groups.iter().enumerate().filter(|(_, (name, index))| {
                    name == mesh && *index as u64 == group
                }) {
                    result.clips.entry(clip.to_owned()).or_default().entry(draw).or_default()
                        .push(Key { at, duration, start, end });
                    result.draws.push(draw);
                }
            }
        }
        for tracks in result.clips.values_mut() {
            for keys in tracks.values_mut() {
                keys.sort_by(|a, b| a.at.total_cmp(&b.at));
            }
        }
        result.draws.sort_unstable();
        result.draws.dedup();
        result
    }

    pub fn value(&self, clip: &str, draw: usize, seconds: f32) -> Option<f32> {
        let key = self.clips.get(clip)?.get(&draw)?.iter().rev().find(|key| key.at <= seconds)?;
        Some(if key.duration > 0. {
            let weight = ((seconds - key.at) / key.duration).clamp(0., 1.);
            key.start + weight * (key.end - key.start)
        } else { key.end })
    }
}

pub fn sample_seconds(clip: &str, pose_seconds: f32, elapsed: f64) -> f32 {
    // The Dead pose holds. A material key at its last frame must still fire
    // on the state clock, even while the preview repeats the static pose.
    if clip == "dead" {
        elapsed as f32
    } else {
        pose_seconds
    }
}
