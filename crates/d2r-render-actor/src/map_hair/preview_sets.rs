//! Original mesh material-set ranges and clip-local switches used by the monster preview.
use super::{Reader, Result, Value, bad, need};
use std::collections::BTreeMap;
use std::ops::Range;

const ENTITY: &str = "data/hd/character/enemy/andariel.json";

pub(crate) fn supported(entity: &str) -> bool {
    entity.eq_ignore_ascii_case(ENTITY)
}

fn name_hash(name: &str) -> u32 {
    name.bytes().fold(0x811c9dc5, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x01000193)
    })
}

// Clone for ActorSet::with_clips (a set that adds clips shares its meshes)
#[derive(Clone)]
pub(crate) struct MaterialSets {
    pieces: Vec<(u32, Range<usize>)>,
    switches: BTreeMap<String, Vec<(f32, usize)>>,
}

impl MaterialSets {
    pub(crate) fn read(
        reader: &mut Reader,
        mesh_index: usize,
        group_count: usize,
    ) -> Result<Option<Self>> {
        let meshes = reader.find(reader.root(), "Meshes")?;
        let mesh = reader
            .array(meshes)?
            .get(mesh_index)
            .copied()
            .ok_or_else(|| bad("hair mesh index"))?;
        let extended = reader.find(mesh, "ExtendedData")?;
        let extended = reader.object(extended)?;
        if !reader.has(extended, "MaterialSets")? {
            return Ok(None);
        }
        let field = reader.find(extended, "MaterialSets")?;
        let nodes = reader.array(field)?;
        if nodes.is_empty() {
            return Ok(None);
        }
        let mut pieces = Vec::with_capacity(nodes.len());
        for node in nodes {
            // The constructor consumes three raw words: first group, group count and FNV-1a name.
            let members = reader.members(node)?;
            need(
                members.len() == 3
                    && members
                        .iter()
                        .zip([19, 19, 20])
                        .enumerate()
                        .all(|(i, (m, kind))| {
                            m.offset == i as u32 * 4 && m.kind == kind && m.size == 4
                        }),
                "mesh material-set record layout",
            )?;
            let bytes = reader.bytes(node.data, 12)?;
            let word =
                |offset: usize| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
            let first = word(0) as usize;
            let end = first
                .checked_add(word(4) as usize)
                .ok_or_else(|| bad("mesh material-set group overflow"))?;
            need(end <= group_count, "mesh material-set group range")?;
            pieces.push((word(8), first..end));
        }
        Ok(Some(Self {
            pieces,
            switches: BTreeMap::new(),
        }))
    }

    pub(crate) fn read_switches(&mut self, mesh: &str, timelines: &Value) -> Result<()> {
        let clips = timelines["timelines"]
            .as_object()
            .ok_or_else(|| bad("mesh material-set timelines"))?;
        for (clip, timeline) in clips {
            for event in timeline["animationEvents"].as_array().into_iter().flatten() {
                if event["type"] != "SwitchSubMeshMaterialSet" {
                    continue;
                }
                let param = |key: &str| {
                    event["eventParams"]
                        .as_array()?
                        .iter()
                        .find(|p| p["parameterName"] == key)?["value"]
                        .as_str()
                };
                if param("subMeshName") != Some(mesh) {
                    continue;
                }
                let name = param("materialSetName").ok_or_else(|| bad("material set name"))?;
                let piece = self
                    .pieces
                    .iter()
                    .position(|(hash, _)| *hash == name_hash(name))
                    .ok_or_else(|| bad(format!("material set {name} absent from {mesh}")))?;
                let time = event["eventTimestamp"]
                    .as_f64()
                    .ok_or_else(|| bad("material switch time"))? as f32;
                need(time.is_finite() && time >= 0., "material switch time")?;
                self.switches
                    .entry(clip.clone())
                    .or_default()
                    .push((time, piece));
            }
        }
        for events in self.switches.values_mut() {
            events.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        Ok(())
    }

    // Re-evaluate against the posed clip so entering Dead, seeking and restarting work identically.
    pub(crate) fn active(&self, clip: &str, seconds: f32) -> &(u32, Range<usize>) {
        let piece = self
            .switches
            .get(clip)
            .and_then(|events| events.iter().rev().find(|(time, _)| *time <= seconds))
            .map_or(0, |&(_, piece)| piece);
        &self.pieces[piece]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "reads installed Bestiary monster material sets and animation timelines"]
    fn andariel_hair_sets_follow_the_posed_clip() {
        let game = d2r_assets::gamefiles::require();
        let model = game
            .read("data/hd/character/enemy/andariel/torso_lod0.model")
            .unwrap();
        let timeline = game
            .read("data/hd/character/enemy/andariel/animation/combined.timelines")
            .unwrap();
        let timeline = serde_json::from_slice(&timeline).unwrap();
        let mut reader = Reader::new(&model).unwrap();
        let meshes = d2r_assets::model::read_model(&mut reader).unwrap().meshes;
        let marker = 0.4_f32;
        let mut checked = 0;
        for (i, mesh) in meshes.iter().enumerate() {
            let scalp = mesh.name == "materialset_hair_burnedShape";
            if !scalp && mesh.name != "materialset_eyelashes_burnedShape" {
                continue;
            }
            let mut sets = MaterialSets::read(&mut reader, i, mesh.groups.len())
                .unwrap()
                .unwrap();
            sets.read_switches(&mesh.name, &timeline).unwrap();
            assert_eq!(mesh.groups[0].first_index, mesh.groups[1].first_index);
            assert_eq!(mesh.groups[0].index_count, mesh.groups[1].index_count);
            assert_eq!(sets.pieces[0], (name_hash("default"), 0..1));
            assert_eq!(
                sets.pieces[1],
                (
                    name_hash(if scalp {
                        "hair_burned"
                    } else {
                        "eyelashes_burned"
                    }),
                    1..2
                )
            );
            for (clip, seconds, burned) in [
                ("neutral", 0.0, false),
                ("dead", 0.0, true),
                ("neutral", 0.25, false),
                ("death", f32::from_bits(marker.to_bits() - 1), false),
                ("death", marker, true),
                ("death", f32::from_bits(marker.to_bits() + 1), true),
                ("death", 2.4, true),
                ("death", 0.0, false),
                ("dead", 0.2, true),
                ("attack1", 0.5, false),
            ] {
                let active = sets.active(clip, seconds);
                let burned = burned && scalp;
                assert_eq!(active.1.len(), 1);
                let group = &mesh.groups[active.1.start];
                let albedo = &group.texture_maps["AlbedoTexture"];
                let material =
                    crate::map_hair::hair_material(&model, &mesh.name, group.material)
                        .unwrap()
                        .unwrap();
                assert!(
                    albedo.ends_with(if burned {
                        "andariel_hair_death_ALB.texture"
                    } else {
                        "andariel_hair_ALB.texture"
                    }),
                    "{clip} {seconds} {albedo}"
                );
                assert!(
                    material.reflectance.ends_with(if burned {
                        "hair_8507361245077006969.dds"
                    } else {
                        "hair_1882276351563510983.dds"
                    }),
                    "{clip} {seconds} {}",
                    material.reflectance
                );
            }
            checked += 1;
        }
        assert_eq!(checked, 2);
    }
}
