use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Weak};

use d2r_map::generation::assembled::{AssembledPiece, Entity, Placement};
use d2r_map::generation::ground::{GroundShared, planar_fixture_transform, unit_floor_physics};
use d2r_map::generation::model_import::ModelRoots;
use serde_json::Value;

use crate::map_standard::standard_program_draw;
use crate::map_viewer::{FloorMap, HeightField};

use super::super::floor_physics::{self, Lookup};
use super::super::scene::Scene;
use super::super::source::Source;

const PLATFORM_ENTITY: &str = "expansion_town_structures_structure09_platform_base_01";
const PLATFORM_MODEL: &str = concat!(
    "data/hd/env/model/expansion/town/expansion_town_structures/",
    "expansion_town_structure09/structure09_platform_base_lod0.model"
);

/// Harrogath's original arrival platform uses a Standard model and a static floor
/// fixture. Its upper deck is outside the TerrainMaterial triangle field.
pub(super) struct HarrogathPlatform {
    floor: Arc<HeightField>,
    unit: Option<Arc<HeightField>>,
    world: [[f64; 4]; 4],
}

impl HarrogathPlatform {
    pub(super) fn load(root: &Path, lookup: &Lookup, observe_local_body: bool) -> Result<Option<Self>, String> {
        if !floor_physics::enabled() {
            return Ok(None);
        }
        let Some(assembly) = lookup(0)? else {
            return Ok(None);
        };
        let mut placements = assembly.placements.iter().filter(|p| {
            &*p.row.resolved_model == PLATFORM_MODEL
                && p.row
                    .chain
                    .last()
                    .is_some_and(|link| link["entity"] == PLATFORM_ENTITY)
        });
        let Some(placement) = placements.next() else {
            return Ok(None);
        };
        if placements.next().is_some() {
            return Err("multiple Harrogath arrival platforms in the plan".into());
        }
        let mut entities = assembly.entities.iter().filter(|e| {
            e.row.chain == placement.row.chain
                && e.offset == placement.offset
                && e.placement.value == placement.placement.value
        });
        let Some(entity) = entities.next() else {
            return Ok(None);
        };
        if entities.next().is_some() {
            return Err("multiple Harrogath arrival platform floor owners".into());
        }
        let anchor = floor_physics::anchor(root)?;
        let world = planar_fixture_transform(entity, anchor).map_err(|e| e.to_string())?;
        let piece = AssembledPiece {
            entities: vec![entity.clone()],
            ..AssembledPiece::default()
        };
        let shared = GroundShared::new(anchor);
        let roots = ModelRoots::endless(root);
        let Some(floor) = floor_physics::piece_field(&piece, &shared, &roots)? else {
            return Ok(None);
        };
        let unit = if observe_local_body {
            unit_floor_physics(&piece, &shared, &mut floor_physics::Roots(&roots))
                .ok().filter(|s| {
                    s.unsupported_fixtures == 0 && matches!(s.receipts.as_slice(), [one]
                        if one.source == concat!("data/hd/env/model/expansion/town/expansion_town_structures/",
                            "expansion_town_structure09/structure09_platform_collision.physics")
                        && one.count > 0 && one.count == s.triangles.len())
                }).and_then(|s| HeightField::from_triangles(s.triangles).ok()).map(Arc::new)
        } else {
            None
        };
        Ok(Some(Self {
            floor: Arc::new(floor),
            world,
            unit,
        }))
    }

    /// Camera and unit placement use the loaded source floor. Admission below
    /// independently verifies that the authored model was drawn this frame.
    pub(super) fn add_to_source(&self, floor: &mut FloorMap) {
        floor
            .fields
            .insert("harrogath-arrival-platform".into(), self.floor.clone());
    }

    pub(super) fn planar_field(&self) -> &Arc<HeightField> {
        &self.floor
    }

    pub(super) fn fields(&self) -> Option<(Arc<HeightField>, Arc<HeightField>)> {
        Some((self.unit.clone()?, self.floor.clone()))
    }

    pub(super) fn forecast(
        &self, source: &Source, scene: &mut Scene, ordinal: u64,
        eye_xz: [f32; 2], draw_test: &dyn Fn(&[f32; 4]) -> bool,
    ) -> Option<super::super::scene::support_forecast::Forecast> {
        super::super::scene::support_forecast::Forecast::freeze(
            scene, source, ordinal, eye_xz, draw_test, self.fields(), |draw| matches_platform(draw, &self.world),
        )
    }

    pub(super) fn recorded_floor(
        &self,
        source: &Source,
        scene: &Scene,
        drawn: &[String],
        focus: [f32; 2],
    ) -> Option<Arc<HeightField>> {
        if crate::unit_ray::on() {
            self.floor
                .unit_ray_height(focus[0], focus[1], crate::unit_ray::SHEAR)
                .or_else(|| self.floor.sample(focus[0], focus[1]))?;
        } else {
            self.floor.sample(focus[0], focus[1])?;
        }
        drawn
            .iter()
            .any(|key| {
                let Some(current) = source.prepared.get(key) else {
                    return false;
                };
                let Some(terrain) = scene.bound.get(key) else {
                    return false;
                };
                let Some(standard) = scene.bound_models.get(key) else {
                    return false;
                };
                if terrain.window() != &current.window
                    || standard.window() != &current.window
                    || !source.floor.fields.contains_key(key)
                {
                    return false;
                }
                let Some(draws) = source
                    .rows
                    .get(key)
                    .and_then(|row| row["provenance"]["bankDraws"].as_array())
                else {
                    return false;
                };
                let facts = standard.facts();
                let mut platform_parts = draws
                    .iter()
                    .enumerate()
                    .filter(|(_, draw)| matches_platform(draw, &self.world))
                    .peekable();
                platform_parts.peek().is_some()
                    && platform_parts.all(|(index, _)| {
                        let mesh = index + 1;
                        standard_program_draw(mesh, facts.alpha_threshold_first)
                            && facts.models.iter().any(|model| model.mesh == mesh)
                    })
            })
            .then(|| self.floor.clone())
    }
}

fn matches_platform(draw: &Value, world: &[[f64; 4]; 4]) -> bool {
    draw["source"] == PLATFORM_MODEL
        && draw["entity"] == PLATFORM_ENTITY
        && draw["technique"] == "StandardMaterial"
        && serde_json::from_value::<[[f64; 4]; 4]>(draw["world"].clone())
            .is_ok_and(|rows| &rows == world)
}

const WAYPOINT_ENTITY: &str = "waypoint01_01";
const WAYPOINT_MODEL: &str =
    "data/hd/env/model/expansion/town/expansion_town_details/waypoint01_lod0.model";
const TOWNWEST: &str = "data/hd/env/preset/expansion/town/townwest.json";
// TerrainFrame collects this prefix after evaluating drawn terrain readiness.
const WAYPOINT_KEY: &str = "physics:harrogath-waypoint";

pub(super) fn town_support(level: &str, hybrid: bool) -> bool {
    !hybrid && d2r_map::generation::seed_world::level_ref(level) == Some(109)
}

fn placed_entity<'a>(
    assembly: &'a AssembledPiece,
    model: &str,
    name: &str,
) -> Result<Option<(&'a Placement, &'a Entity)>, String> {
    let mut placements = assembly.placements.iter().filter(|p| {
        &*p.row.resolved_model == model
            && p.row
                .chain
                .last()
                .is_some_and(|link| link["entity"] == name)
    });
    let Some(placement) = placements.next() else {
        return Ok(None);
    };
    if placements.next().is_some() {
        return Err(format!("multiple {name} placements in the plan"));
    }
    let mut owners = assembly.entities.iter().filter(|e| {
        e.row.chain == placement.row.chain
            && e.offset == placement.offset
            && e.placement.value == placement.placement.value
    });
    let Some(owner) = owners.next() else {
        return Ok(None);
    };
    if owners.next().is_some() {
        return Err(format!("multiple {name} floor owners"));
    }
    Ok(Some((placement, owner)))
}

struct PlacedFloor {
    floor: Arc<HeightField>,
    world: [[f64; 4]; 4],
}

impl PlacedFloor {
    fn from_owner(root: &Path, entity: &Entity) -> Result<Option<Self>, String> {
        let anchor = floor_physics::anchor(root)?;
        let world = planar_fixture_transform(entity, anchor).map_err(|e| e.to_string())?;
        let piece = AssembledPiece {
            entities: vec![entity.clone()],
            ..AssembledPiece::default()
        };
        let shared = GroundShared::new(anchor);
        let roots = ModelRoots::endless(root);
        Ok(
            floor_physics::piece_field(&piece, &shared, &roots)?.map(|floor| Self {
                floor: Arc::new(floor),
                world,
            }),
        )
    }
}

/// Original (mesh, material binding) to index count for the installed visible groups.
type ModelGroups = BTreeMap<(u64, u64), u32>;

struct WindowParts {
    row: Weak<Value>,
    // Demand content identity and the one-based packet meshes for the complete model.
    matches: Option<([u8; 32], Vec<(usize, u32)>)>,
}

pub(super) struct HarrogathWaypoint {
    support: PlacedFloor,
    groups: ModelGroups,
    windows: BTreeMap<String, WindowParts>,
    last_drawn: Option<String>,
}

impl HarrogathWaypoint {
    pub(super) fn load(root: &Path, lookup: &Lookup) -> Result<Option<Self>, String> {
        if !floor_physics::enabled() {
            return Ok(None);
        }
        let Some(assembly) = lookup(0)? else {
            return Ok(None);
        };
        let Some((placement, entity)) = placed_entity(&assembly, WAYPOINT_MODEL, WAYPOINT_ENTITY)?
        else {
            return Ok(None);
        };
        if &*entity.row.source != TOWNWEST || placement.row.model["floorModel"] != true {
            return Ok(None);
        }
        let Some(support) = PlacedFloor::from_owner(root, entity)? else {
            return Ok(None);
        };
        let visible = placement.row.visible_layers().unwrap_or(0);
        let model = ModelRoots::endless(root)
            .import(WAYPOINT_MODEL)
            .map_err(|e| e.to_string())?;
        let mut groups = ModelGroups::new();
        for part in model
            .parts
            .iter()
            .filter(|p| u64::from(p.render_layer) & visible != 0)
        {
            let material = part.material_row.and_then(|i| model.materials.get(i));
            if material.and_then(|m| m.technique.as_deref()) != Some("StandardMaterial") {
                return Ok(None);
            }
            let id = (part.raw_mesh as u64, part.group.0 as u64);
            let count = u32::try_from(part.indices.len()).map_err(|e| e.to_string())?;
            if count == 0 || groups.insert(id, count).is_some() {
                return Ok(None);
            }
        }
        Ok((!groups.is_empty()).then(|| Self {
            support,
            groups,
            windows: BTreeMap::new(),
            last_drawn: None,
        }))
    }

    fn window_parts(
        &self,
        source: &Source,
        key: &str,
        row: &Value,
    ) -> Option<([u8; 32], Vec<(usize, u32)>)> {
        let draws = row["provenance"]["bankDraws"].as_array()?;
        let mut parts = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for (i, draw) in draws.iter().enumerate() {
            if draw["source"] != WAYPOINT_MODEL || draw["entity"] != WAYPOINT_ENTITY {
                continue;
            }
            if serde_json::from_value::<[[f64; 4]; 4]>(draw["world"].clone()).ok()?
                != self.support.world
            {
                continue;
            }
            let group = (draw["mesh"].as_u64()?, draw["material"].as_u64()?);
            if draw["technique"] != "StandardMaterial" || !seen.insert(group) {
                return None;
            }
            parts.push((i + 1, *self.groups.get(&group)?));
        }
        if parts.len() != self.groups.len() {
            return None;
        }
        let content = source
            .generated
            .as_ref()?
            .world
            .validator()
            .demand_content(key, row)
            .ok()?;
        Some((content, parts))
    }

    fn admitted(&mut self, source: &Source, scene: &Scene, key: &str) -> bool {
        let (Some(row), Some(current), Some(terrain), Some(standard)) = (
            source.rows.get(key),
            source.prepared.get(key),
            scene.bound.get(key),
            scene.bound_models.get(key),
        ) else {
            return false;
        };
        if current.window.key != key
            || terrain.window() != &current.window
            || standard.window() != &current.window
        {
            return false;
        }
        // Inspect each immutable row once, without retaining its payload after eviction.
        if !self
            .windows
            .get(key)
            .is_some_and(|p| p.row.ptr_eq(&Arc::downgrade(row)))
        {
            let matches = self.window_parts(source, key, row);
            self.windows.insert(
                key.to_owned(),
                WindowParts {
                    row: Arc::downgrade(row),
                    matches,
                },
            );
        }
        let Some((content, parts)) = &self.windows[key].matches else {
            return false;
        };
        let facts = standard.facts();
        *content == current.window.content
            && parts.iter().all(|&(mesh, count)| {
                standard_program_draw(mesh, facts.alpha_threshold_first)
                    && facts
                        .models
                        .iter()
                        .any(|m| m.mesh == mesh && m.index_count == count)
            })
    }

    /// Keep a completed frame's proof current at the next unit/camera sample.
    pub(super) fn revalidate(&mut self, source: &mut Source, scene: &Scene) {
        if let Some(key) = self.last_drawn.take() {
            if self.admitted(source, scene, &key) {
                self.last_drawn = Some(key);
            } else {
                source.floor.fields.remove(WAYPOINT_KEY);
            }
        }
    }

    /// An empty draw list also retires the field on a failed or unpresented frame.
    pub(super) fn finish_frame(&mut self, source: &mut Source, scene: &Scene, drawn: &[String]) {
        self.windows
            .retain(|key, _| scene.bound_models.contains_key(key));
        self.last_drawn = drawn
            .iter()
            .find(|key| self.admitted(source, scene, key))
            .cloned();
        if self.last_drawn.is_some() {
            if !source.floor.fields.contains_key(WAYPOINT_KEY) {
                source
                    .floor
                    .fields
                    .insert(WAYPOINT_KEY.into(), self.support.floor.clone());
            }
        } else {
            source.floor.fields.remove(WAYPOINT_KEY);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn arrival_platform_requires_the_original_model_instance_and_standard_draw() {
        let world = [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [400., -0.5, 600., 1.],
        ];
        let recorded = json!({
            "source": PLATFORM_MODEL, "entity": PLATFORM_ENTITY,
            "technique": "StandardMaterial", "world": world
        });
        assert!(matches_platform(&recorded, &world));

        let wrong_world = [[0.0; 4]; 4];
        for (field, replacement) in [
            ("entity", json!("other instance")),
            ("source", json!("another.model")),
            ("technique", json!("AlphaThresholdMaterial")),
            ("world", json!(wrong_world)),
        ] {
            let mut draw = recorded.clone();
            draw[field] = replacement;
            assert!(!matches_platform(&draw, &world), "{field}");
        }
    }
}
