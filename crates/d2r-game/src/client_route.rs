//! The connected client's route to a target behind a wall (`NET.client-movement.pathfind`). Pure CPU.
//!
//! The server paths every client move itself: a 0x03 run to a point gets the player's source path type STRAIGHT
//! ([`crate::path::player_path`]: Toward, then A* only within 18 sub-tiles, 200 nodes). A target farther than
//! 18 sub-tiles straight across a wall therefore ends at the wall face (clientload live runs 18 and 18b: the cast
//! script's run to the Act I town waypoint stood at (4872, 5644) and (5163, 4220) for its whole route timeout).
//!
//! The route here keeps every run the client sends one that the server's own path completes:
//! 1. **Direct (SOURCE).** When the source player path from the player's cell reaches the target (or the target the
//!    source moves a blocked click to), the target itself is the run: a retail click.
//! 2. **Global route (HOST POLICY, not from the source).** Otherwise an A* over the cells the player's pattern may
//!    stand on (SMALL pattern, `COLLIDE_MASK_PLAYER_PATH` 0x1c09; 8 neighbours, each tested with the pattern only as
//!    the source A*; `D2R_ROUTE_DIAGONAL_PATTERN=0`: a diagonal only past two free sides) from the player to the target, inside the two ends' box widened by [`ROUTE_MARGIN`]. An unreachable or
//!    blocked target gives the reached cell nearest it. No player route planner of this kind is known from the
//!    source: the classic client sends the end of its local STRAIGHT path for the click (`crate::click_path`), and the
//!    server computes the same path again.
//! 3. **Leg (SOURCE check).** The run target is the farthest route cell, at most [`leg_reach`] sub-tiles away on
//!    each axis (the connected client's command reach, inside the walk receiver's refusal range [`LEG_AXIS_MAX`]),
//!    that the source player path from the player's cell reaches.
//!    The caller sends it, and plans again from the player's next confirmed cell, so every leg is checked from where
//!    the server starts it.
//!
//! What the server's grid has and this one lacks (other units, doors opened since, objects the plan collision does
//! not stamp) can still stop a leg; the caller plans again from the stop cell.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::path::{self, Cell, PlayerRoute, mask, PathGrid};

/// The search box margin around the two ends (sub-tiles). The Rogue Encampment spans about 280 x 200 sub-tiles.
pub const ROUTE_MARGIN: i32 = 200;
/// The longest leg on an axis (sub-tiles): the walk receiver refuses a point more than 50 sub-tiles away on either axis
/// (D2MOO 2eef3a65 `PlrMsg.cpp`, public legacy-code reconstruction; `wiki/Technical/Connected movement and keepalive.md`).
pub const LEG_AXIS_MAX: i32 = 50;
/// stall (HOST POLICY, release gate z49b `rogue.roof1`): the farthest a leg or a direct target may lie on an
/// axis. The connected client's movement lane pulls every point request back along its line to the command reach
/// less its verify tolerance (d2r-client `play::movement::server_range_target`: `ROOM_REACH` 40, the
/// server's near-room rule, less 7 for a run plus one per 128 ms of ping), before it computes the server's path. A
/// leg beyond that reach was cut short on its straight line: on map seed 1296143810 the leg [5816, 5739] from
/// (5855, 5735), 39 sub-tiles west around the end of the stone wall beside Charsi, became (5822, 5738) behind the
/// wall, the source path to it stops at the wall face, and the script repeated the leg until its stall timeout.
/// 30 keeps every leg whole up to 461 ms of ping (tolerance 10). `D2R_ROUTE_LEG_REACH=0`: [`LEG_AXIS_MAX`] as before.
pub const LEG_REACH: i32 = 30;

/// The leg reach in use ([`LEG_REACH`], or [`LEG_AXIS_MAX`] with `D2R_ROUTE_LEG_REACH=0`). Read per call.
pub fn leg_reach() -> i32 {
    if std::env::var("D2R_ROUTE_LEG_REACH").is_ok_and(|v| v.trim() == "0") { LEG_AXIS_MAX } else { LEG_REACH }
}

/// How far (Chebyshev) the search start may move to the nearest free cell: the server's player sub-tile can lie on a
/// cell the plan collision's pattern refuses (beside an object).
pub const START_REACH: i32 = 4;

/// One route answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientRoute {
    /// The cell asked for.
    pub target: Cell,
    /// Where the route ends: the target, the source's moved target of a blocked click (direct), or the reached cell
    /// nearest the target.
    pub end: Cell,
    /// True when `end` is the target or the source's moved target.
    pub reached: bool,
    /// The source player path from the start reaches `end` itself: `leg == end`, no global route was searched.
    pub direct: bool,
    /// The first run: the farthest route cell the source player path from the start reaches, with the branch the
    /// source takes (Toward or A*). None when no free cell is near the start.
    pub leg: Option<(Cell, PlayerRoute)>,
    /// The global route, start to `end` (one cell per step; `[start, end]` when direct).
    pub cells: Vec<Cell>,
    /// A* nodes of the global search.
    pub nodes: u32,
}

fn free(grid: &(impl PathGrid + ?Sized), c: Cell) -> bool {
    !path::blocked(grid, c, path::PLAYER_SIZE, mask::PLAYER_PATH)
}

fn cheb(a: Cell, b: Cell) -> i32 {
    (a[0] - b[0]).abs().max((a[1] - b[1]).abs())
}

/// The route from the player's cell `from` toward `target` (module note).
pub fn client_route(grid: &(impl PathGrid + ?Sized), from: Cell, target: Cell) -> ClientRoute {
    let source = path::player_path(grid, from, target);
    if source.reached && cheb(from, source.target) <= leg_reach() {
        let end = source.target;
        return ClientRoute { target, end, reached: true, direct: true, leg: Some((end, source.route)), cells: vec![from, end], nodes: 0 };
    }
    let (cells, reached, nodes) = global_route(grid, from, target);
    let end = cells.last().copied().unwrap_or(from);
    let leg = first_leg(grid, from, &cells);
    ClientRoute { target, end, reached, direct: false, leg, cells, nodes }
}

/// The farthest cell of `cells` (after the first) within [`leg_reach`] of `from` that the source player path from
/// `from` reaches exactly. Else the first free route cell within 18 sub-tiles (the start moved off a refused cell).
pub fn first_leg(grid: &(impl PathGrid + ?Sized), from: Cell, cells: &[Cell]) -> Option<(Cell, PlayerRoute)> {
    let reach = leg_reach();
    for &c in cells.iter().skip(1).rev() {
        if c == from || cheb(from, c) > reach {
            continue;
        }
        let p = path::player_path(grid, from, c);
        if p.reached && p.target == c {
            return Some((c, p.route));
        }
    }
    cells.iter().skip(1).find(|c| cheb(from, **c) <= path::PLAYER_ASTAR_RADIUS).map(|&c| (c, PlayerRoute::AStar))
}

/// HOST POLICY global A* (module note, step 2): (cells start to end, end is the target, nodes).
fn global_route(grid: &(impl PathGrid + ?Sized), from: Cell, target: Cell) -> (Vec<Cell>, bool, u32) {
    let start = (0..=START_REACH)
        .find_map(|r| {
            let ring = (-r..=r).flat_map(move |dx| (-r..=r).map(move |dz| [from[0] + dx, from[1] + dz]));
            ring.filter(|c| free(grid, *c)).min_by_key(|c| (c[0] - from[0]).pow(2) + (c[1] - from[1]).pow(2))
        })
        .unwrap_or(from);
    let lo = [start[0].min(target[0]) - ROUTE_MARGIN, start[1].min(target[1]) - ROUTE_MARGIN];
    let hi = [start[0].max(target[0]) + ROUTE_MARGIN, start[1].max(target[1]) + ROUTE_MARGIN];
    let w = (hi[0] - lo[0] + 1) as usize;
    let h = (hi[1] - lo[1] + 1) as usize;
    let index = |c: Cell| (c[1] - lo[1]) as usize * w + (c[0] - lo[0]) as usize;
    let inside = |c: Cell| c[0] >= lo[0] && c[1] >= lo[1] && c[0] <= hi[0] && c[1] <= hi[1];
    let open = |c: Cell| inside(c) && free(grid, c);
    // Octile costs (10 orthogonal, 14 diagonal) and heuristic.
    let heuristic = |c: Cell| {
        let (dx, dz) = ((c[0] - target[0]).abs() as u32, (c[1] - target[1]).abs() as u32);
        10 * dx.max(dz) + 4 * dx.min(dz)
    };
    let gap = |c: Cell| ((c[0] - target[0]) as i64).pow(2) + ((c[1] - target[1]) as i64).pow(2);
    // A diagonal neighbour is tested with the player's pattern only, as the source A*
    // (`path::find_path_masked`: the SMALL pattern covers the corner cells of a diagonal step). The walkway joints
    // of the Arcane Sanctuary (level 74) are one pattern-free cell wide on a diagonal staircase whose orthogonal
    // neighbours are free of collision bits but not of the pattern; the two-free-sides rule cut the route there
    // (b29: the route from the Sanctuary centre ended at (25512, 5449), a pad landing reached 15 cells).
    let corner = !diagonal_pattern_on();
    let mut cost = vec![u32::MAX; w * h];
    let mut parent = vec![u32::MAX; w * h];
    let mut heap = BinaryHeap::new();
    cost[index(start)] = 0;
    parent[index(start)] = index(start) as u32;
    heap.push(Reverse((heuristic(start), 0u32, start)));
    let mut best = (gap(start), 0u32, start);
    let mut nodes = 0u32;
    while let Some(Reverse((_, g, c))) = heap.pop() {
        if g > cost[index(c)] {
            continue;
        }
        nodes += 1;
        if (gap(c), g) < (best.0, best.1) {
            best = (gap(c), g, c);
        }
        if c == target {
            break;
        }
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let n = [c[0] + dx, c[1] + dz];
            if !open(n) {
                continue;
            }
            let diagonal = dx != 0 && dz != 0;
            if diagonal && corner && !(open([c[0] + dx, c[1]]) && open([c[0], c[1] + dz])) {
                continue;
            }
            let ng = g + if diagonal { 14 } else { 10 };
            if ng < cost[index(n)] {
                cost[index(n)] = ng;
                parent[index(n)] = index(c) as u32;
                heap.push(Reverse((ng + heuristic(n), ng, n)));
            }
        }
    }
    let end = best.2;
    let mut cells = vec![end];
    let mut i = index(end);
    while parent[i] as usize != i {
        i = parent[i] as usize;
        cells.push([lo[0] + (i % w) as i32, lo[1] + (i / w) as i32]);
    }
    if start != from {
        cells.push(from);
    }
    cells.reverse();
    (cells, end == target, nodes)
}

/// The chain of legs from `from` along `route.cells` as the caller would send them if every leg arrived: each leg
/// checked from the end of the one before (logs and tests; the caller plans again from each confirmed cell).
pub fn route_legs(grid: &(impl PathGrid + ?Sized), route: &ClientRoute) -> Vec<Cell> {
    let mut legs = Vec::new();
    let mut at = route.cells.first().copied().unwrap_or(route.end);
    let mut rest: &[Cell] = &route.cells;
    while at != route.end && legs.len() < 64 {
        let Some((leg, _)) = first_leg(grid, at, rest) else { break };
        legs.push(leg);
        let k = rest.iter().position(|c| *c == leg).unwrap_or(0);
        rest = &rest[k..];
        at = leg;
    }
    legs
}

/// Off switch: `D2R_ROUTE_DIAGONAL_PATTERN=0` restores the global route's two-free-sides rule for a diagonal
/// step (a HOST POLICY of the first version, not from the source).
pub fn diagonal_pattern_on() -> bool {
    std::env::var("D2R_ROUTE_DIAGONAL_PATTERN").map_or(true, |v| v.trim() != "0")
}

/// Off switch: `D2R_CLIENT_ROUTE=0` gives the earlier breadth-first route of the cast script (clientsorc
/// `walk_route`).
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_CLIENT_ROUTE").map(|v| v.trim() != "0").unwrap_or(true))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grid of `w` x `h` cells; `wall(x, z)` is blocked.
    struct Grid {
        w: i32,
        h: i32,
        wall: Box<dyn Fn(i32, i32) -> bool>,
    }
    impl PathGrid for Grid {
        fn mask(&self, c: Cell) -> u16 {
            if c[0] < 0 || c[1] < 0 || c[0] >= self.w || c[1] >= self.h || (self.wall)(c[0], c[1]) { mask::WALL } else { 0 }
        }
    }

    /// The server's walk of one 0x03 leg: the source player path and its step collision re-plans
    /// ([`path::PlayerWalk`] without the host far detour). The end cell.
    pub(crate) fn server_walk(grid: &(impl PathGrid + ?Sized), from: Cell, to: Cell) -> Cell {
        let mut w = path::PlayerWalk::plan_with(grid, path::centre_of(from), path::centre_of(to), false);
        let mut pos = path::centre_of(from);
        for _ in 0..100_000 {
            match w.step(grid, pos, 0.5) {
                Some(q) => pos = q,
                None if w.done() => break,
                None => {}
            }
        }
        path::cell_of(pos)
    }

    /// Runs legs as a script would: plan from the confirmed cell, send the leg, the server walks it. The cells visited.
    pub(crate) fn drive(grid: &(impl PathGrid + ?Sized), mut here: Cell, target: Cell, within: i32, max_legs: usize) -> (Cell, usize) {
        for n in 0..max_legs {
            if cheb(here, target) <= within {
                return (here, n);
            }
            let r = client_route(grid, here, target);
            let Some((leg, _)) = r.leg else { return (here, n) };
            let next = server_walk(grid, here, leg);
            if next == here {
                return (here, n);
            }
            here = next;
        }
        (here, max_legs)
    }

    /// A palisade along z = 50 (x 0..200) with one gate at x 150..156; the player inside at (40, 30), the target
    /// outside at (40, 75): a straight run stops at the wall, the route goes through the gate in legs the source path
    /// completes; a near target goes direct.
    #[test]
    fn a_target_behind_the_palisade_routes_through_the_gate() {
        let g = Grid { w: 220, h: 120, wall: Box::new(|x, z| (50..=51).contains(&z) && !(150..=156).contains(&x)) };
        let (from, target) = ([40, 30], [40, 75]);
        assert_ne!(server_walk(&g, from, target), target, "a straight run stops at the wall");
        assert!(server_walk(&g, from, target)[1] < 50);
        let r = client_route(&g, from, target);
        assert!(!r.direct && r.reached && r.end == target, "{:?}", (r.direct, r.reached, r.end));
        assert!(r.cells.iter().any(|c| (150..=156).contains(&c[0]) && (50..=51).contains(&c[1])), "through the gate");
        let (leg, _) = r.leg.unwrap();
        assert!(cheb(from, leg) <= LEG_AXIS_MAX);
        assert_eq!(server_walk(&g, from, leg), leg, "the server completes the first leg");
        let legs = route_legs(&g, &r);
        assert_eq!(legs.last(), Some(&target));
        let (end, n) = drive(&g, from, target, 0, 20);
        assert_eq!(end, target, "arrived after {n} legs");
        assert!(n <= 12, "{n} legs");
        // a near target in the open: direct, the target itself
        let r = client_route(&g, [40, 30], [70, 20]);
        assert!(r.direct && r.leg.map(|l| l.0) == Some([70, 20]) && r.cells.len() == 2);
    }

    /// A wall with no gate: the route ends at the reached cell nearest the target; a blocked target routes to beside it.
    #[test]
    fn an_unreachable_target_gives_the_nearest_reached_cell() {
        let g = Grid { w: 100, h: 100, wall: Box::new(|_, z| (50..=51).contains(&z)) };
        let r = client_route(&g, [20, 20], [20, 80]);
        assert!(!r.reached && !r.direct);
        assert!(r.end[1] < 50 && (r.end[0] - 20).abs() <= 1, "nearest: {:?}", r.end);
        // a 3 x 3 block (a waypoint object) as the target from far away behind a bend
        let g = Grid { w: 100, h: 100, wall: Box::new(|x, z| ((60..=62).contains(&x) && (60..=62).contains(&z)) || (x == 40 && z < 90)) };
        let (end, n) = drive(&g, [20, 70], [61, 61], 4, 20);
        assert!(cheb(end, [61, 61]) <= 4, "beside the object at {end:?} after {n} legs");
    }
}
