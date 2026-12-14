//! The original unit ground ray for the connected client's units.
//!
//! The server owns a unit's logical ground position (act subtiles; plan HD here). The original client draws the
//! unit where the ray through that point, along the camera's view direction, meets the floor: X and Z advance by
//! `612.37244 / 499.99994` HD per HD of height (d2r-map [`UNIT_GROUND_SHEAR`], the ray's two symmetric endpoints;
//! wiki "Connected Harrogath floor projection"). The shipped
//! gameplay camera looks along the same direction (forward `(-0.61237, -0.5, -0.61237)`), so a raised unit keeps the
//! screen position of its logical ground point: the 2D placement the server's collision describes.
//!
//! Before this, the client host drew every unit straight above its logical point at the planar floor height. On
//! Harrogath's arrival deck (Y 13.2) that put the Barbarian 16.2 HD back along both axes (about 240 px up at
//! 2800x1575): the user's marked screenshot, the hireling standing in the wall, and the stair-wall crossings.
//!
//! - [`feet`]: the drawn foot of a logical point at a unit-ray height; [`plan`]: the inverse of a drawn point.
//! - [`FloorMap::unit_height`](crate::map_viewer::FloorMap::unit_height) gives that height (the highest floor
//!   along the ray, i.e. the first floor the ray meets coming from the camera).
//! - The switch is per process. Only the client's world host turns it on ([`host`]); the ES viewer keeps its planar
//!   draw (its River of Flame stair support shears on its own). `D2R_UNIT_RAY=0` keeps the planar placement.

use std::sync::atomic::{AtomicBool, Ordering};

/// Horizontal displacement per HD of height along the original unit ground ray (both X and Z).
pub const SHEAR: f32 = d2r_map::generation::ground::UNIT_GROUND_SHEAR as f32;

static HOSTED: AtomicBool = AtomicBool::new(false);

/// The client world host takes the unit ray (once at open). Off: `D2R_UNIT_RAY=0`.
pub fn host() -> bool {
    let on = std::env::var("D2R_UNIT_RAY").map_or(true, |v| v != "0");
    HOSTED.store(on, Ordering::Relaxed);
    on
}

/// Headless batches only: switch the unit ray within one launch (the before/after frames of one scene).
pub fn set_batch(on: bool) {
    HOSTED.store(on, Ordering::Relaxed);
}

/// Whether this process draws units on the unit ray.
pub fn on() -> bool {
    HOSTED.load(Ordering::Relaxed)
}

/// The drawn foot of the logical point `[x, z]` whose unit-ray floor height is `y`.
pub fn feet([x, z]: [f32; 2], y: f32) -> [f32; 3] {
    if on() { shear([x, z], y) } else { [x, y, z] }
}

/// The logical point of a drawn floor point (the inverse of [`feet`]).
pub fn plan(p: [f32; 3]) -> [f32; 2] {
    if on() { unshear(p) } else { [p[0], p[2]] }
}

/// [`plan`] without the process switch: back along the unit ray to height 0.
pub fn unshear([x, y, z]: [f32; 3]) -> [f32; 2] {
    [x - SHEAR * y, z - SHEAR * y]
}

/// [`feet`] without the process switch.
pub fn shear([x, z]: [f32; 2], y: f32) -> [f32; 3] {
    let d = SHEAR * y;
    [x + d, y, z + d]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_viewer::{FloorMap, HeightField};
    use std::sync::Arc;

    fn deck(y: f32, x0: f32, z0: f32, size: f32) -> Arc<HeightField> {
        let (x1, z1) = (x0 + size, z0 + size);
        Arc::new(HeightField::from_triangles(vec![[[x0, y, z0], [x1, y, z0], [x0, y, z1]], [[x1, y, z0], [x1, y, z1], [x0, y, z1]]]).unwrap())
    }

    /// The shear is the original endpoint ratio and the camera direction (camera forward -0.612372 / -0.5).
    #[test]
    fn shear_matches_the_camera_direction() {
        assert!((SHEAR - 0.612_372_4 / 0.5).abs() < 1e-5, "{SHEAR}");
        let [x, y, z] = shear([10., 20.], 13.217218);
        assert!((x - 10. - 16.1877).abs() < 1e-3 && (z - 20. - 16.1877).abs() < 1e-3 && y == 13.217218);
    }

    /// Harrogath's arrival: a deck at Y 13.217218. The logical point under the deck's sheared footprint stands on the
    /// deck 16.19 HD further along both axes; beside it the unit stands on the ground; the inverse returns the point.
    #[test]
    fn a_raised_deck_takes_the_unit_along_the_ray() {
        let mut floor = FloorMap::default();
        floor.fields.insert("ground".into(), deck(0., -200., -200., 600.));
        floor.fields.insert("physics:0".into(), deck(13.217218, 100., 100., 60.));
        // Logical (90, 90): the ray reaches X/Z 106.19 at the deck height, inside the deck.
        let y = floor.unit_ray_height(90., 90.).unwrap();
        assert!((y - 13.217218).abs() < 1e-4, "{y}");
        // The planar query at the logical point misses the deck (it starts at 100).
        assert_eq!(floor.sample(90., 90.), Some(0.));
        let f = shear([90., 90.], y);
        assert!((f[0] - 106.1877).abs() < 1e-3 && (f[2] - 106.1877).abs() < 1e-3);
        let back = [f[0] - SHEAR * f[1], f[2] - SHEAR * f[1]];
        assert!((back[0] - 90.).abs() < 1e-3 && (back[1] - 90.).abs() < 1e-3);
        // Far from the deck: the ground.
        assert_eq!(floor.unit_ray_height(-100., -100.), Some(0.));
        // Logical (160, 160): planar on the deck (inside 100..160), but the ray passes beyond its far edge.
        assert_eq!(floor.unit_ray_height(150., 150.), Some(0.));
        assert_eq!(floor.sample(150., 150.), Some(13.217218));
    }

    /// drharro round 2: the original ray tests floor physics only. Where it meets the collision deck
    /// (Y 13.217218), a higher visual floor model over the same spot (Y 13.3418, the Harrogath arrival) is not used;
    /// away from the collision the visual fields still answer.
    #[test]
    fn collision_floor_wins_over_a_visual_floor_model() {
        let mut floor = FloorMap::default();
        floor.fields.insert("ground".into(), deck(0., -200., -200., 600.));
        floor.fields.insert("model:deck".into(), deck(13.3418, 95., 95., 70.));
        floor.fields.insert("harrogath-arrival-platform".into(), deck(13.217218, 100., 100., 60.));
        let y = floor.unit_ray_height(90., 90.).unwrap();
        assert!((y - 13.217218).abs() < 1e-4, "{y}");
        // Only the visual model under the ray (its 95..100 rim): the visual height.
        let y = floor.unit_ray_height(80., 80.).unwrap();
        assert!((y - 13.3418).abs() < 1e-4, "{y}");
        assert_eq!(floor.unit_ray_height(-100., -100.), Some(0.));
        assert!(FloorMap::is_collision_field("physics:7") && !FloorMap::is_collision_field("0_0"));
    }

    /// The cursor: a camera ray (the shipped gameplay forward) hitting the deck at Y 13.2 goes back to the logical point
    /// where the same ray crosses height 0, so the clicked subtile is the one whose unit stands under the cursor.
    #[test]
    fn a_cursor_hit_goes_back_to_its_logical_point() {
        let dir = [-0.612_372_4_f32, -0.5, -0.612_372_4];
        let near = [500., 400., 600.];
        let hit = |y: f32| -> [f32; 3] {
            let t = (y - near[1]) / dir[1];
            std::array::from_fn(|i| near[i] + t * dir[i])
        };
        let ground = hit(0.);
        let deck = hit(13.217218);
        let back = unshear(deck);
        assert!((back[0] - ground[0]).abs() < 1e-3 && (back[1] - ground[2]).abs() < 1e-3, "{back:?} vs {ground:?}");
        // And the unit drawn there stands at the deck hit.
        let f = shear(back, 13.217218);
        assert!((0..3).all(|i| (f[i] - deck[i]).abs() < 1e-3));
    }

    /// A slope: the height the ray meets solves y = f(x + s y, z + s y).
    #[test]
    fn a_slope_is_met_where_the_ray_crosses_it() {
        // y = 0.25 * x over x in [0, 100].
        let f = Arc::new(HeightField::from_triangles(vec![[[0., 0., 0.], [100., 25., 0.], [0., 0., 100.]], [[100., 25., 0.], [100., 25., 100.], [0., 0., 100.]]]).unwrap());
        let mut floor = FloorMap::default();
        floor.fields.insert("slope".into(), f);
        let y = floor.unit_ray_height(40., 40.).unwrap();
        // y = 0.25 (40 + s y) -> y = 10 / (1 - 0.25 s)
        let want = 10. / (1. - 0.25 * SHEAR);
        assert!((y - want).abs() < 1e-3, "{y} vs {want}");
    }
}
