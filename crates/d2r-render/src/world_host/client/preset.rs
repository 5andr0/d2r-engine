//! receives_decals (diagnostics): resident preset decal translations for aiming test views.
use super::WorldScene;

impl WorldScene {
    /// (entity, drawn world translation) of every resident preset `DecalDefinitionComponent` decal.
    pub fn preset_decal_points(&self) -> Vec<(String, [f32; 3])> {
        self.scene.generated.as_ref().map_or_else(Vec::new, |g| {
            g.scene.piece_decals().map(|d| (d.entity.clone(), [d.world[3][0] as f32, d.world[3][1] as f32, d.world[3][2] as f32])).collect()
        })
    }
}
