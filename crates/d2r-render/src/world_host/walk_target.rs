//! Ground target for the ordinary connected Walk click.

use d2r_game::units::HD_UNITS_PER_SUBTILE;
use d2r_game::walkability::CollisionGrid;
use d2r_map::generation::collision::SUBTILES_PER_TILE;

#[path = "walk_pick_trace.rs"]
pub(super) mod trace;

use crate::map_shadows::inverse;
use crate::map_viewer::transform;

pub(super) fn screen_ray(
    pixel: [f32; 2],
    extent: [u32; 2],
    view_projection: &[f32; 16],
) -> Option<([f32; 3], [f32; 3])> {
    let [width, height] = extent.map(|n| n as f32);
    if !(0.0..width).contains(&pixel[0]) || !(0.0..height).contains(&pixel[1]) {
        return None;
    }
    let inv = inverse(view_projection)?;
    let x = 2.0 * pixel[0] / width - 1.0;
    let y = 1.0 - 2.0 * pixel[1] / height;
    let unproject = |depth| {
        let [x, y, z, w] = transform([x, y, depth, 1.0], &inv);
        let point = [x / w, y / w, z / w];
        point.iter().all(|v| v.is_finite()).then_some(point)
    };
    // The on-foot camera is reversed-Z with an infinite far plane. Two finite
    // depths define the ray without dividing the far point by zero.
    let near = unproject(1.0)?;
    let further = unproject(0.5)?;
    let ray = std::array::from_fn(|i| further[i] - near[i]);
    (ray[1] < 0.0).then_some((near, ray))
}

/// Hand a known terrain cell to the enabled click solver, including a blocked
/// destination. The source path adjusts blocked targets before choosing what to send
/// (`d2r_game::click_path`). Without that solver, keep the direct walk gate.
pub(super) fn walk_subtile(
    hit: [f32; 2],
    origin_tiles: [i32; 2],
    collision: &CollisionGrid,
    solve_path: bool,
) -> Option<[u16; 2]> {
    let [x, z] = terrain_cell(hit)?;
    let admitted = if solve_path {
        collision.bits(x, z).is_some_and(|_| collision.known[z as usize * collision.width as usize + x as usize] != 0)
    } else {
        collision.player_walkable_cell(x, z)
    };
    if !admitted {
        return None;
    }
    act_subtile([x, z], origin_tiles)
}

/// An unavailable solver start may still use the existing raw-click fallback
/// for an open destination. A blocked or unknown destination needs a valid path.
pub(super) fn unresolved_walk_click(collision: &CollisionGrid, [x, z]: [i32; 2]) -> Option<Option<[u16; 2]>> {
    (!collision.player_walkable_cell(i64::from(x), i64::from(z))).then_some(None)
}

pub(super) fn ground_subtile(hit: [f32; 2], origin_tiles: [i32; 2]) -> Option<[u16; 2]> {
    act_subtile(terrain_cell(hit)?, origin_tiles)
}

fn act_subtile([x, z]: [i64; 2], origin_tiles: [i32; 2]) -> Option<[u16; 2]> {
    let to_act = |subtile: i64, origin: i32| {
        u16::try_from(subtile.checked_add(i64::from(origin) * SUBTILES_PER_TILE)?).ok()
    };
    Some([to_act(x, origin_tiles[0])?, to_act(z, origin_tiles[1])?])
}

fn terrain_cell(hit: [f32; 2]) -> Option<[i64; 2]> {
    hit.iter().all(|axis| axis.is_finite() && *axis >= 0.0)
        .then(|| hit.map(|axis| (axis / HD_UNITS_PER_SUBTILE).floor() as i64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_viewer::{DepthConvention, ORIGINAL_VFOV_DEG, look_to_original, mul, perspective};

    #[test]
    fn connected_click_ray_round_trips_with_original_reversed_z() {
        let view = look_to_original([48.0, 64.0, 96.0], [1.0, -1.0, 1.0]);
        let projection = perspective(ORIGINAL_VFOV_DEG, DepthConvention::ReversedInfinite);
        let vp = mul(&view, &projection);
        let world = [105.0, 7.0, 155.0, 1.0];
        let [x, y, _, w] = transform(world, &vp);
        let pixel = [(x / w + 1.0) * 960.0, (1.0 - y / w) * 540.0];
        let (near, ray) = screen_ray(pixel, [1920, 1080], &vp).unwrap();
        let t = (world[1] - near[1]) / ray[1];
        assert!((near[0] + t * ray[0] - world[0]).abs() < 0.001);
        assert!((near[2] + t * ray[2] - world[2]).abs() < 0.001);
        assert_eq!(screen_ray([1920.0, 5.0], [1920, 1080], &vp), None);
        assert_eq!(screen_ray([5.0, f32::NAN], [1920, 1080], &vp), None);
        assert_eq!(screen_ray(pixel, [1920, 1080], &[0.0; 16]), None);
    }

    #[test]
    fn connected_click_targets_use_known_original_player_collision_and_act_origin() {
        let origin = [848, 1064];
        let mut grid = CollisionGrid {
            width: 400,
            height: 400,
            flags: vec![0; 160_000],
            known: vec![1; 160_000],
            sha256: String::new(),
        };
        let camp = [360.25, 600.75];
        let moor = [594.25, 674.75];
        assert_eq!(walk_subtile(camp, origin, &grid, false), Some([4420, 5620]));
        assert_eq!(walk_subtile(moor, origin, &grid, false), Some([4537, 5657]));
        grid.or_bits(298, 337, 0x0800);
        assert_eq!(walk_subtile(moor, origin, &grid, false), None);
        assert_eq!(walk_subtile(moor, origin, &grid, true), Some([4537, 5657]));
        assert_eq!(unresolved_walk_click(&grid, [297, 337]), Some(None));
        assert_eq!(unresolved_walk_click(&grid, [297, 330]), None);
        assert_eq!(ground_subtile(moor, origin), Some([4537, 5657]));
        grid.clear_bits(298, 337, 0x0800);
        grid.known[337 * 400 + 298] = 0;
        assert_eq!(walk_subtile(moor, origin, &grid, false), None);
        grid.known[337 * 400 + 297] = 0;
        assert_eq!(walk_subtile(moor, origin, &grid, false), None);
        assert_eq!(walk_subtile(moor, origin, &grid, true), None);
        assert_eq!(walk_subtile([900., 900.], origin, &grid, true), None);
        assert_eq!(walk_subtile(camp, [-1000, 1064], &grid, false), None);
        assert_eq!(walk_subtile([f32::NAN, 600.0], origin, &grid, false), None);
    }
}
