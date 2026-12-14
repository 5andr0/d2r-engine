//! The classic server's walk along a computed path, frame by frame, with its per-step collision stop.
//!
//! SOURCE (legacy code reconstruction of the 1.14d game, `D2Common/Path/Step.cpp`: the per-frame advance, the
//! movement step, the collision trace, the waypoint advance and the direction vector): the path algorithm returns
//! waypoints, and the unit then moves along them in 16.16 fixed point. Each game frame the unit adds its velocity
//! vector; when that changes the sub-tile, the new sub-tile is tested with the unit's footprint and move-test mask.
//! A closed sub-tile stops a player on the centre of the sub-tile it stands on and ends the path. The straight ray
//! of the path algorithm does not test every sub-tile it enters (see `path::ray_trace`), and the unit moves
//! along a direction quantised to 128 steps per octant instead of along the ray's sub-tiles, so a path the
//! algorithm accepted can still stop early. The classic client runs the same code and stops at the same place.
//!
//! MEASURED on a 1.14d server: see the wiki page "Connected movement and keepalive", section "Walk step stop".
//! D2R parity of this classic rule is a HYPOTHESIS.

use crate::path::{blocked, Cell, PathGrid, UnitSize};

/// Direction vectors of one octant: `[minor, major]` in 1/4096 for the ratio index `minor * 127 / major`.
/// SOURCE: the table of the direction vector function; it equals `trunc(4096 * sin / cos(atan(i / 127)))`.
#[rustfmt::skip]
const DIRECTION: [[i32; 2]; 128] = [
    [0, 4096], [32, 4095], [64, 4095], [96, 4094], [128, 4093], [161, 4092], [193, 4091], [225, 4089],
    [257, 4087], [289, 4085], [321, 4083], [353, 4080], [385, 4077], [417, 4074], [448, 4071], [480, 4067],
    [511, 4063], [543, 4059], [574, 4055], [606, 4050], [637, 4046], [668, 4041], [699, 4035], [729, 4030],
    [760, 4024], [791, 4018], [821, 4012], [851, 4006], [881, 3999], [911, 3993], [941, 3986], [971, 3979],
    [1000, 3971], [1030, 3964], [1059, 3956], [1088, 3948], [1117, 3940], [1145, 3932], [1174, 3924], [1202, 3915],
    [1230, 3906], [1258, 3897], [1286, 3888], [1313, 3879], [1340, 3870], [1368, 3860], [1394, 3851], [1421, 3841],
    [1448, 3831], [1474, 3821], [1500, 3811], [1526, 3800], [1552, 3790], [1577, 3780], [1602, 3769], [1627, 3758],
    [1652, 3747], [1677, 3736], [1701, 3725], [1725, 3714], [1749, 3703], [1773, 3692], [1796, 3680], [1820, 3669],
    [1843, 3657], [1866, 3646], [1888, 3634], [1911, 3622], [1933, 3610], [1955, 3599], [1977, 3587], [1998, 3575],
    [2020, 3563], [2041, 3551], [2062, 3539], [2082, 3526], [2103, 3514], [2123, 3502], [2143, 3490], [2163, 3478],
    [2183, 3465], [2202, 3453], [2221, 3441], [2240, 3428], [2259, 3416], [2278, 3403], [2296, 3391], [2314, 3379],
    [2332, 3366], [2350, 3354], [2368, 3341], [2385, 3329], [2402, 3317], [2419, 3304], [2436, 3292], [2453, 3279],
    [2469, 3267], [2486, 3255], [2502, 3242], [2518, 3230], [2533, 3218], [2549, 3205], [2564, 3193], [2580, 3181],
    [2595, 3169], [2609, 3156], [2624, 3144], [2639, 3132], [2653, 3120], [2667, 3108], [2681, 3096], [2695, 3084],
    [2709, 3072], [2722, 3060], [2736, 3048], [2749, 3036], [2762, 3024], [2775, 3012], [2788, 3000], [2800, 2988],
    [2813, 2977], [2825, 2965], [2837, 2953], [2849, 2942], [2861, 2930], [2873, 2919], [2884, 2907], [2896, 2896],
];

/// A 16.16 fixed point position in sub-tiles.
pub type Fixed = [i64; 2];

const ONE: i64 = 0x10000;
const HALF: i64 = 0x8000;

/// The centre of a sub-tile in fixed point.
pub fn centre(c: Cell) -> Fixed {
    [i64::from(c[0]) * ONE + HALF, i64::from(c[1]) * ONE + HALF]
}

/// The sub-tile of a fixed point position.
pub fn cell(p: Fixed) -> Cell {
    [(p[0] >> 16) as i32, (p[1] >> 16) as i32]
}

/// The direction vector from `from` to `to` (SOURCE: the direction vector function): the ratio of the minor to the
/// major axis distance picks one of 128 table vectors of the octant; signs follow the axis directions.
pub fn direction(from: Fixed, to: Fixed) -> [i32; 2] {
    let (dx, dy) = ((to[0] - from[0]).abs(), (to[1] - from[1]).abs());
    // The source takes the Y axis as major when both distances are equal.
    let y_major = dx <= dy;
    let (minor, major) = if y_major { (dx, dy) } else { (dy, dx) };
    let index = if major == 0 { 0 } else { (minor * 0x7f / major) as usize };
    let [small, large] = DIRECTION[index.min(127)];
    let (mut x, mut y) = if y_major { (small, large) } else { (large, small) };
    if to[1] < from[1] {
        y = -y;
    }
    if from[0] > to[0] {
        x = -x;
    }
    [x, y]
}

/// How the walk along a path ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkEnd {
    /// The unit reached the last waypoint.
    Arrived,
    /// A closed sub-tile stopped the unit; `at` is the closed sub-tile it would have entered.
    Stopped { at: Cell },
    /// The path's target unit came within the path's range before a frame's step ([`walk_to`]).
    InRange,
    /// The path was empty or the frame limit ran out (never the case on a valid path).
    None,
}

/// The server's walk along `points` from `from`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Walk {
    /// The sub-tile the unit stands on at the end.
    pub end: Cell,
    pub how: WalkEnd,
    /// Game frames (25 Hz) the walk took.
    pub frames: u32,
    /// The waypoints reached before the end.
    pub reached: usize,
}

/// The trace of one walk for callers that draw or log it: the fixed point position after each frame.
pub type Trace = Vec<Fixed>;

/// Walks `points` (the waypoints of the path algorithm, act or grid sub-tiles like `grid`) from the centre of
/// `from` at `path_velocity` (the velocity value of the unit's path: charstats velocity `<< 8` times the velocity
/// percent / 100) and returns where the server's unit ends. `trace` receives the position after every frame.
pub fn walk(grid: &(impl PathGrid + ?Sized), from: Cell, points: &[Cell], size: UnitSize, move_mask: u16, path_velocity: i32, trace: Option<&mut Trace>) -> Walk {
    walk_to(grid, from, points, size, move_mask, path_velocity, trace, None)
}

/// [`walk`] for a path with a target unit. SOURCE (redivivus `D2Common/Path/Step.cpp` `PATH_AdvanceUnitAlongPath`
/// and `PATH_CheckIfTargetReached`, legacy code reconstruction of 1.14d; D2R parity a HYPOTHESIS): every frame,
/// before the step, a path with a target unit ends when the unit distance (`Collision::GetDistanceBetweenUnits`) is
/// at most the path's step number (0 for a player's walk to a unit). `in_range` is that test for the sub-tile the
/// walking unit stands on.
#[allow(clippy::too_many_arguments)]
pub fn walk_to(grid: &(impl PathGrid + ?Sized), from: Cell, points: &[Cell], size: UnitSize, move_mask: u16, path_velocity: i32, mut trace: Option<&mut Trace>, in_range: Option<&dyn Fn(Cell) -> bool>) -> Walk {
    let mut pos = centre(from);
    if in_range.is_some_and(|f| f(from)) {
        return Walk { end: from, how: WalkEnd::InRange, frames: 0, reached: 0 };
    }
    if points.is_empty() || path_velocity <= 0 {
        return Walk { end: from, how: WalkEnd::None, frames: 0, reached: 0 };
    }
    let mut index = 0usize;
    let scaled = i64::from(path_velocity) * 0x400 >> 6;
    // The waypoint advance of the path calculation: skip waypoints the unit already stands on.
    let Some(mut dir) = advance(pos, points, &mut index) else {
        return Walk { end: from, how: WalkEnd::Arrived, frames: 0, reached: points.len() };
    };
    // Far above any valid path: 78 waypoints of at most 100 sub-tiles at the lowest velocity.
    const FRAME_LIMIT: u32 = 200_000;
    let mut frames = 0u32;
    while frames < FRAME_LIMIT {
        if in_range.is_some_and(|f| f(cell(pos))) {
            return Walk { end: cell(pos), how: WalkEnd::InRange, frames, reached: index };
        }
        frames += 1;
        let mut vel = [i64::from(dir[0]) * scaled >> 12, i64::from(dir[1]) * scaled >> 12];
        if vel == [0, 0] {
            break;
        }
        // The movement vector: the rest to the waypoint when both axes are within the larger velocity component.
        let target = centre(points[index]);
        let delta = [target[0] - pos[0], target[1] - pos[1]];
        let largest = vel[0].abs().max(vel[1].abs());
        let at_waypoint = delta[0].abs() <= largest && delta[1].abs() <= largest;
        if at_waypoint {
            vel = delta;
        }
        let new = [pos[0] + vel[0], pos[1] + vel[1]];
        if cell(new) != cell(pos) {
            if let Some((stand, closed)) = trace_collision(grid, pos, vel, size, move_mask) {
                let stand = centre(cell(stand));
                if let Some(t) = trace.as_deref_mut() {
                    t.push(stand);
                }
                return Walk { end: cell(stand), how: WalkEnd::Stopped { at: closed }, frames, reached: index };
            }
        }
        pos = new;
        if let Some(t) = trace.as_deref_mut() {
            t.push(pos);
        }
        if at_waypoint {
            index += 1;
        }
        if index >= points.len() {
            return Walk { end: cell(pos), how: WalkEnd::Arrived, frames, reached: points.len() };
        }
        match advance(pos, points, &mut index) {
            Some(d) => dir = d,
            None => return Walk { end: cell(pos), how: WalkEnd::Arrived, frames, reached: points.len() },
        }
    }
    Walk { end: cell(pos), how: WalkEnd::None, frames, reached: index }
}

/// The waypoint advance: skips waypoints whose centre is the position, then the direction to the current one.
/// None: the unit stands on the last waypoint.
fn advance(pos: Fixed, points: &[Cell], index: &mut usize) -> Option<[i32; 2]> {
    while centre(points[*index]) == pos {
        if *index + 1 >= points.len() {
            *index = points.len();
            return None;
        }
        *index += 1;
    }
    Some(direction(pos, centre(points[*index])))
}

/// The collision trace of one movement step from `pos` by `step`: the step is halved until both components are at
/// most one sub-tile, then added until the sub-tile of `pos + step` is reached; every sub-tile change is tested.
/// Some((position before the closed sub-tile, the closed sub-tile)) on a collision.
fn trace_collision(grid: &(impl PathGrid + ?Sized), pos: Fixed, step: [i64; 2], size: UnitSize, move_mask: u16) -> Option<(Fixed, Cell)> {
    let mut norm = step;
    while norm[0].abs() > ONE || norm[1].abs() > ONE {
        norm = [norm[0] >> 1, norm[1] >> 1];
    }
    let goal = cell([pos[0] + step[0], pos[1] + step[1]]);
    let (mut cur, mut cur_cell) = (pos, cell(pos));
    let mut changes = 0;
    while cur_cell != goal {
        let next = [cur[0] + norm[0], cur[1] + norm[1]];
        let next_cell = cell(next);
        if next_cell != cur_cell {
            if blocked(grid, next_cell, size, move_mask) {
                return Some((cur, next_cell));
            }
            changes += 1;
            if changes >= 10 {
                break;
            }
        }
        cur = next;
        cur_cell = next_cell;
    }
    None
}

/// The switch of the lane's use of this walk (ON by default; `D2R_WALK_STEP_STOP=0` turns it off).
pub fn walk_step_stop_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_WALK_STEP_STOP").map_or(true, |v| v.trim() != "0"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path::mask;

    struct Open(Vec<Cell>);
    impl PathGrid for Open {
        fn mask(&self, c: Cell) -> u16 {
            if self.0.contains(&c) { mask::WALL } else { 0 }
        }
    }

    const RUN: i32 = 150 * (6 << 8) / 100;

    #[test]
    fn the_direction_vector_follows_the_axis_signs_and_the_ratio_table() {
        let o = centre([10, 10]);
        assert_eq!(direction(o, centre([20, 10])), [4096, 0]);
        assert_eq!(direction(o, centre([0, 10])), [-4096, 0]);
        assert_eq!(direction(o, centre([10, 20])), [0, 4096]);
        assert_eq!(direction(o, centre([10, 0])), [0, -4096]);
        assert_eq!(direction(o, centre([20, 20])), [2896, 2896]);
        assert_eq!(direction(o, centre([0, 0])), [-2896, -2896]);
        // 5 : 13, Y major: index 5 * 127 / 13 = 48
        assert_eq!(direction(o, centre([15, 23])), [1448, 3831]);
        assert_eq!(direction(o, centre([23, 5])), [3831, -1448]);
    }

    #[test]
    fn an_open_walk_arrives_on_the_last_waypoint() {
        let g = Open(vec![]);
        for to in [[30, 10], [10, 31], [25, 26], [3, 17], [17, 2], [11, 10]] {
            let w = walk(&g, [10, 10], &[to], UnitSize::Small, mask::PLAYER_PATH, RUN, None);
            assert_eq!((w.end, w.how), (to, WalkEnd::Arrived), "to {to:?}");
        }
        let w = walk(&g, [10, 10], &[[14, 14], [14, 20], [20, 20]], UnitSize::Small, mask::PLAYER_PATH, RUN, None);
        assert_eq!((w.end, w.how, w.reached), ([20, 20], WalkEnd::Arrived, 3));
        // run: 2304 * 4096 >> 8 = 36864 / 65536 sub-tiles per frame; 20 sub-tiles take 36 frames
        let w = walk(&g, [10, 10], &[[30, 10]], UnitSize::Small, mask::PLAYER_PATH, RUN, None);
        assert_eq!(w.frames, 36);
    }

    #[test]
    fn a_closed_sub_tile_on_the_way_stops_the_unit_on_its_own_sub_tile() {
        // a wall bit at (15, 10): the SMALL footprint closes (14, 10) for the unit's centre
        let g = Open(vec![[15, 10]]);
        let w = walk(&g, [10, 10], &[[30, 10]], UnitSize::Small, mask::PLAYER_PATH, RUN, None);
        assert_eq!((w.end, w.how), ([13, 10], WalkEnd::Stopped { at: [14, 10] }));
        // a waypoint beside the start whose sub-tile is closed: the unit does not move
        let g = Open(vec![[11, 12]]);
        let w = walk(&g, [10, 10], &[[11, 11], [11, 20]], UnitSize::Small, mask::PLAYER_PATH, RUN, None);
        assert_eq!((w.end, w.how, w.frames), ([10, 10], WalkEnd::Stopped { at: [11, 11] }, 2));
    }

    /// The straight ray of the player path accepts a line whose minor-axis step enters a closed sub-tile; the walk
    /// along it stops in front of that sub-tile.
    #[test]
    fn a_walk_to_a_unit_ends_on_the_first_frame_in_range() {
        let g = Open(vec![]);
        // in range: within 2 sub-tiles on both axes of (0, 10)
        let near = |c: Cell| (c[0]).abs() <= 2 && (c[1] - 10).abs() <= 2;
        let w = walk_to(&g, [10, 10], &[[0, 10]], UnitSize::Small, mask::PLAYER_PATH, RUN, None, Some(&near));
        assert_eq!((w.end, w.how, w.reached), ([2, 10], WalkEnd::InRange, 0));
        let whole = walk(&g, [10, 10], &[[0, 10]], UnitSize::Small, mask::PLAYER_PATH, RUN, None);
        assert_eq!(whole.end, [0, 10]);
        assert!(w.frames < whole.frames && w.frames > 0);
        // already in range: no frame
        let w = walk_to(&g, [1, 9], &[[0, 10]], UnitSize::Small, mask::PLAYER_PATH, RUN, None, Some(&near));
        assert_eq!((w.end, w.how, w.frames), ([1, 9], WalkEnd::InRange, 0));
    }

    #[test]
    fn a_path_the_ray_accepted_can_stop_on_the_way() {
        use crate::path::{player_path_masked, PlayerRoute};
        // the wall bit at (7, 8) closes (7, 9) for the SMALL footprint
        let g = Open(vec![[7, 8]]);
        let p = player_path_masked(&g, [10, 10], [-2, 8], UnitSize::Small, mask::PLAYER_PATH);
        assert_eq!((p.route, p.points.as_slice()), (PlayerRoute::Toward, &[[-2, 8]][..]), "the ray reaches the target");
        let w = walk(&g, [10, 10], &p.points, UnitSize::Small, mask::PLAYER_PATH, RUN, None);
        assert_eq!((w.end, w.how, w.frames, w.reached), ([7, 10], WalkEnd::Stopped { at: [7, 9] }, 6, 0));
        // without the wall the same walk arrives
        let w = walk(&Open(vec![]), [10, 10], &p.points, UnitSize::Small, mask::PLAYER_PATH, RUN, None);
        assert_eq!((w.end, w.how), ([-2, 8], WalkEnd::Arrived));
    }

    #[test]
    fn a_waypoint_on_the_start_is_skipped() {
        let g = Open(vec![]);
        let w = walk(&g, [10, 10], &[[10, 10], [12, 10]], UnitSize::Small, mask::PLAYER_PATH, RUN, None);
        assert_eq!((w.end, w.how), ([12, 10], WalkEnd::Arrived));
        let w = walk(&g, [10, 10], &[[10, 10]], UnitSize::Small, mask::PLAYER_PATH, RUN, None);
        assert_eq!((w.end, w.how, w.frames), ([10, 10], WalkEnd::Arrived, 0));
    }
}
