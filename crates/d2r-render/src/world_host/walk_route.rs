//! The connected cast script (`d2r-client`'s `cast_script`) follows a walkable route over the plan's
//! player collision grid. A straight run from camp toward the nearest Moor room can hit the Rogue Encampment
//! palisade. This route guides the test driver only.
//! The server still computes the path and confirms every run step.
//!
//! The route is a breadth-first search over the cells [`CollisionGrid::player_walkable_cell`] admits (8 neighbours, a
//! diagonal only when both of its sides are walkable), inside the box of the two ends widened by [`ROUTE_MARGIN`]
//! cells. An unreachable or unwalkable target gives the route to the reached cell nearest it.

use std::collections::VecDeque;

/// The search box margin around the two ends (subtiles).
pub const ROUTE_MARGIN: i64 = 300;

/// How far (subtiles, Chebyshev) the start may move to the nearest walkable cell: the server's player subtile can lie
/// on a cell the plan collision's player footprint refuses (beside an object).
pub const START_REACH: i64 = 4;

/// The cells of a route from `from` to `to` (both included; `to` replaced by the reached cell nearest it), or None
/// when no walkable cell lies within [`START_REACH`] of `from`. `walkable(x, z)` is the player collision test of a
/// cell.
pub fn route_cells(walkable: impl Fn(i64, i64) -> bool, from: [i64; 2], to: [i64; 2], margin: i64) -> Option<Vec<[i64; 2]>> {
    let from = (0..=START_REACH).find_map(|r| {
        let ring = (-r..=r).flat_map(move |dx| (-r..=r).map(move |dz| [from[0] + dx, from[1] + dz]));
        ring.filter(|c| walkable(c[0], c[1])).min_by_key(|c| (c[0] - from[0]).pow(2) + (c[1] - from[1]).pow(2))
    })?;
    let lo = [from[0].min(to[0]) - margin, from[1].min(to[1]) - margin];
    let hi = [from[0].max(to[0]) + margin, from[1].max(to[1]) + margin];
    let w = (hi[0] - lo[0] + 1) as usize;
    let h = (hi[1] - lo[1] + 1) as usize;
    let index = |c: [i64; 2]| (c[1] - lo[1]) as usize * w + (c[0] - lo[0]) as usize;
    let inside = |c: [i64; 2]| c[0] >= lo[0] && c[1] >= lo[1] && c[0] <= hi[0] && c[1] <= hi[1];
    let open = |c: [i64; 2]| inside(c) && walkable(c[0], c[1]);
    // The parent of every reached cell (u32::MAX: not reached; the start is its own parent).
    let mut parent = vec![u32::MAX; w * h];
    parent[index(from)] = index(from) as u32;
    let mut queue = VecDeque::from([from]);
    let gap = |c: [i64; 2]| (c[0] - to[0]).pow(2) + (c[1] - to[1]).pow(2);
    let mut best = (gap(from), from);
    while let Some(c) = queue.pop_front() {
        let g = gap(c);
        if g < best.0 {
            best = (g, c);
        }
        if g == 0 {
            break;
        }
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let n = [c[0] + dx, c[1] + dz];
            if !open(n) || parent[index(n)] != u32::MAX {
                continue;
            }
            if dx != 0 && dz != 0 && !(open([c[0] + dx, c[1]]) && open([c[0], c[1] + dz])) {
                continue;
            }
            parent[index(n)] = index(c) as u32;
            queue.push_back(n);
        }
    }
    let mut cells = vec![best.1];
    let mut i = index(best.1);
    while parent[i] as usize != i {
        i = parent[i] as usize;
        cells.push([lo[0] + (i % w) as i64, lo[1] + (i / w) as i64]);
    }
    cells.reverse();
    Some(cells)
}

/// Every `step`-th cell of a route and its last one: the points a run step can follow.
pub fn route_points(cells: &[[i64; 2]], step: usize) -> Vec<[i64; 2]> {
    let step = step.max(1);
    let mut points: Vec<_> = cells.iter().copied().skip(step).step_by(step).collect();
    if let Some(&last) = cells.last() {
        if points.last() != Some(&last) {
            points.push(last);
        }
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A palisade at x = 10 with one gate at z 20..=24: the straight line from (5, 5) to (15, 5) is blocked; the route
    /// goes through the gate. A target inside the wall gives the reached cell nearest it.
    #[test]
    fn the_route_goes_through_the_gate_of_a_wall() {
        let walkable = |x: i64, z: i64| (0..=30).contains(&x) && (0..=30).contains(&z) && (x != 10 || (20..=24).contains(&z));
        let cells = route_cells(walkable, [5, 5], [15, 5], 20).unwrap();
        assert_eq!(cells.first(), Some(&[5, 5]));
        assert_eq!(cells.last(), Some(&[15, 5]));
        assert!(cells.iter().any(|c| c[0] == 10 && (20..=24).contains(&c[1])), "through the gate");
        assert!(cells.iter().all(|c| walkable(c[0], c[1])));
        assert!(cells.windows(2).all(|p| (p[0][0] - p[1][0]).abs() <= 1 && (p[0][1] - p[1][1]).abs() <= 1), "neighbour steps");
        let near = route_cells(walkable, [5, 5], [10, 5], 20).unwrap();
        assert_eq!(near.last(), Some(&[9, 5]), "the reached cell nearest the wall target");
        assert_eq!(route_cells(walkable, [10, 5], [15, 5], 20).unwrap()[0], [9, 5], "an unwalkable start moves to the nearest open cell");
        assert_eq!(route_cells(walkable, [50, 50], [15, 5], 20), None, "no open cell near the start");
        let points = route_points(&cells, 6);
        assert_eq!(points.last(), cells.last());
        assert_eq!(points[0], cells[6]);
    }
}
