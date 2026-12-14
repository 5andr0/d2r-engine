use super::super::{terrain::TerrainFrame, walk_grid_observation::GridEvidence};
use super::{act_subtile, terrain_cell};
use d2r_game::walkability::CollisionGrid;
use serde_json::{Value, json};

pub(in super::super) struct Scene {
    pub(in super::super) open_level: String,
    pub(in super::super) plan: String,
    pub(in super::super) seed: u32,
    pub(in super::super) difficulty: usize,
}

#[derive(Default)]
pub(in super::super) struct Pick {
    pub(in super::super) ray: Option<([f32; 3], [f32; 3])>,
    pub(in super::super) hit: Option<[f32; 2]>,
    pub(in super::super) solve: Option<bool>,
}

// Same order for all four crosses. An out-of-bounds sample is null, an
// in-bounds unknown cell retains its raw known byte and flags.
fn cross(cell: [i64; 2], grid: &CollisionGrid, before: Option<&GridEvidence>) -> Value {
    let offsets = [[0, 0], [-1, 0], [1, 0], [0, -1], [0, 1]];
    let samples = offsets.map(|[dx, dz]| {
        let x = cell[0].checked_add(dx)?;
        let z = cell[1].checked_add(dz)?;
        let flags = grid.bits(x, z)?;
        let i = z as usize * grid.width as usize + x as usize;
        let n = grid.known.len();
        let pre = before.map(|b| {
            [
                b.before_bmcol[16 + n + i] as u16,
                b.before_bmcol[16 + i] as u16,
            ]
        });
        Some(json!({"before": pre, "after": [grid.known[i] as u16, flags]}))
    });
    json!({"cell": cell, "samples": samples})
}

impl Pick {
    pub(in super::super) fn row(
        &self,
        scene: &Scene,
        frame: u64,
        pixel: [f32; 2],
        extent: [u32; 2],
        host_extent: [u32; 2],
        terrain: &TerrainFrame,
        origin: [i32; 2],
        focus_hd: [f32; 2],
        grid: Option<&CollisionGrid>,
        evidence: Option<&GridEvidence>,
        target: Option<[u16; 2]>,
    ) -> Value {
        let cell = self.hit.and_then(terrain_cell);
        let wire_cell = cell.and_then(|c| act_subtile(c, origin));
        let result = if extent != host_extent {
            "extent-mismatch"
        } else if self.ray.is_none() {
            "no-screen-ray"
        } else if !terrain.resident() {
            if terrain.visible_holes.is_some_and(|n| n > 0) {
                "nonresident-visible-holes"
            } else {
                "nonresident"
            }
        } else if self.hit.is_none() {
            "no-intersection"
        } else if grid.is_none() {
            "collision-unavailable"
        } else if target.is_some() {
            "admitted"
        } else if let (Some([x, z]), Some(grid)) = (cell, grid) {
            if grid.bits(x, z).is_none() {
                "outside-grid"
            } else if grid.known[z as usize * grid.width as usize + x as usize] == 0 {
                "unknown-center"
            } else if self.solve == Some(false) && !grid.player_walkable_cell(x, z) {
                "direct-footprint-refused"
            } else {
                "act-subtile-unrepresentable"
            }
        } else {
            "invalid-terrain-cell"
        };
        let press = super::super::walk_pick_context::current();
        let as_local = |p: [u16; 2]| {
            [
                i64::from(p[0]) - i64::from(origin[0]) * 5,
                i64::from(p[1]) - i64::from(origin[1]) * 5,
            ]
        };
        json!({
            "press": press, "result": result, "renderer_frame": frame, "render_pixel": pixel,
            "render_pixel_bits": pixel.map(f32::to_bits), "requested_extent": extent, "host_extent": host_extent,
            "open_level": scene.open_level, "plan": scene.plan, "seed": scene.seed, "difficulty": scene.difficulty,
            "origin_tiles": origin, "visible_holes": terrain.visible_holes, "resident": terrain.resident(),
            "focus_supported": terrain.may_present(false), "ray": self.ray, "hit_hd": self.hit, "local_cell": cell,
            "act_cell": wire_cell, "target": target, "solve": self.solve, "renderer_focus_hd": focus_hd,
            "grid": grid.map(|g| json!({
                "dimensions": [g.width, g.height], "decoded_input_sha256": g.sha256,
                "post_bmcw_sha256": evidence.map(|e| &e.after_bmcw_sha256),
                "object_stamp": evidence.map(|e| e.stamp),
                "agreement_option_at_load": evidence.map(|e| e.agreed_option_at_load),
                "confirmed_origin": press.and_then(|p| p.confirmed_origin_act).map(|p| cross(as_local(p), g, evidence)),
                "route_origin": press.and_then(|p| p.route_origin_act).map(|p| cross(as_local(p), g, evidence)),
                "renderer_focus": terrain_cell(focus_hd).map(|c| cross(c, g, evidence)),
                "destination": cell.map(|c| cross(c, g, evidence)),
            }))
        })
    }
}
