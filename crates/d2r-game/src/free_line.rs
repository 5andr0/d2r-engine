//! The free-line test between two units (collision mask 0x804: missile barrier and door).
//!
//! SOURCE (redivivus 44edd320, a legacy code reconstruction of 1.14d; D2R parity is a HYPOTHESIS until a retail
//! capture checks it):
//! - `D2Common/Collisn/Collisn.cpp` `Collision::TestCollision(room, from, to, mask)`: a cell walk from `from` to
//!   `to`, both inclusive. A straight line tests every cell on it. Otherwise the longer axis advances one cell per
//!   step, the error grows by the shorter delta and the shorter axis advances when the error reaches the longer
//!   delta (the error starts at 0, so the first cross step comes late; this is not the midpoint line). A cell
//!   without a room counts as a hit.
//! - `D2Common/Units/Units.cpp` `Units::TestCollision` (the static one with two sizes): sizes of 3 or more count
//!   as 2. The sum of the axis distances below the sum of the sizes: free. Else each end is pulled toward the
//!   other by its own unit's size: on x when the x distance is the longer one, on y when the y distance is the
//!   longer one, on both when they are equal. Then the cell walk above.
//! - `Units::TestCollisionWithUnit(a, b, mask)` (melee, `IsInMeleeRange`) tests the grid as it is.
//!   `Units::TestCollisionBetweenInteractingUnits(a, b, mask)` (interactions) first removes the collision of each
//!   unit whose collision type meets the mask (an object with `BlockMissile`, a door) and puts it back after the
//!   test.
//!
//! Port: [`ray_blocked`] is the cell walk, [`units_blocked`] the test with the two sizes. The removal
//! of a unit's own collision is an [`OwnCollision`]: the cells of its footprint are read without its mask
//! bits (`UNITS_FreeCollisionPath` clears the bits of shared cells too; the same is read here).
//! The walk reads one merged grid, not rooms; a cell outside the grid or unknown counts as a hit.

use crate::objcol;
use crate::path::Cell;
use crate::walkability::CollisionGrid;

/// `COLLIDE_MASK_PLAYER_FLYING`: missile barrier and door, the mask of the melee and interaction line tests.
pub const LINE_MASK: u16 = 0x0804;

/// A unit whose own collision is taken out of the grid for one test (an object's footprint).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnCollision {
    /// Grid cell of the unit.
    pub center: [i64; 2],
    /// objects.txt `SizeX` / `SizeY`.
    pub size: [u32; 2],
    /// The unit's collision mask (`UNITS_GetCollisionMask`).
    pub mask: u16,
}

/// The collision flags of `cell`; None outside the grid or unknown (no room).
fn flags(grid: &CollisionGrid, cell: Cell, own: Option<&OwnCollision>) -> Option<u16> {
    if cell[0] < 0 || cell[1] < 0 || cell[0] >= grid.width as i32 || cell[1] >= grid.height as i32 {
        return None;
    }
    let i = cell[1] as usize * grid.width as usize + cell[0] as usize;
    if grid.known[i] == 0 {
        return None;
    }
    let mut bits = grid.flags[i];
    if let Some(own) = own {
        let (lo, hi) = objcol::bounding_box(own.center, own.size);
        let (x, y) = (i64::from(cell[0]), i64::from(cell[1]));
        if own.size[0] != 0 && own.size[1] != 0 && (lo[0]..=hi[0]).contains(&x) && (lo[1]..=hi[1]).contains(&y) {
            bits &= !own.mask;
        }
    }
    Some(bits)
}

/// The grid knows `cell` (inside it, with a room).
pub fn known(grid: &CollisionGrid, cell: Cell) -> bool {
    flags(grid, cell, None).is_some()
}

/// `Collision::TestCollision`: the first cell on the walk from `from` to `to` that meets `mask` (module note).
pub fn ray_hit(grid: &CollisionGrid, from: Cell, to: Cell, mask: u16, own: Option<&OwnCollision>) -> Option<Cell> {
    let hit = |c: Cell| flags(grid, c, own).is_none_or(|bits| bits & mask != 0);
    let (dx, dy) = ((to[0] - from[0]).abs(), (to[1] - from[1]).abs());
    let (sx, sy) = (if to[0] < from[0] { -1 } else { 1 }, if to[1] < from[1] { -1 } else { 1 });
    let (mut x, mut y, mut error) = (from[0], from[1], 0);
    if dx == 0 || dy == 0 {
        for _ in 0..=dx.max(dy) {
            if hit([x, y]) {
                return Some([x, y]);
            }
            if dx != 0 {
                x += sx;
            } else {
                y += sy;
            }
        }
        return None;
    }
    loop {
        if hit([x, y]) {
            return Some([x, y]);
        }
        if dx >= dy {
            error += dy;
            x += sx;
            if error >= dx {
                error -= dx;
                y += sy;
            }
            if x == to[0] + sx {
                return None;
            }
        } else {
            y += sy;
            error += dx;
            if error >= dy {
                error -= dy;
                x += sx;
            }
            if y == to[1] + sy {
                return None;
            }
        }
    }
}

/// `Collision::TestCollision` as its callers read it.
pub fn ray_blocked(grid: &CollisionGrid, from: Cell, to: Cell, mask: u16, own: Option<&OwnCollision>) -> bool {
    ray_hit(grid, from, to, mask, own).is_some()
}

/// The two ends of the cell walk between a unit of `GetUnitSizeX` `from_size` on `from` and one of `to_size` on
/// `to`; None: the units are closer than their sizes (free without a walk).
pub fn unit_ends(from: Cell, from_size: i32, to: Cell, to_size: i32) -> Option<(Cell, Cell)> {
    let (s1, s2) = (from_size.min(2), to_size.min(2));
    let (dx, dy) = ((to[0] - from[0]).abs(), (to[1] - from[1]).abs());
    if dx + dy < s1 + s2 {
        return None;
    }
    let (mut a, mut b) = (from, to);
    if s1 != 0 || s2 != 0 {
        if dy <= dx {
            if to[0] > from[0] {
                a[0] += s1;
                b[0] -= s2;
            } else {
                a[0] -= s1;
                b[0] += s2;
            }
        }
        if dy >= dx {
            if to[1] > from[1] {
                a[1] += s1;
                b[1] -= s2;
            } else {
                a[1] -= s1;
                b[1] += s2;
            }
        }
    }
    Some((a, b))
}

/// `Units::TestCollision` with the two sizes: the first cell that blocks the line between the two units.
pub fn units_hit(grid: &CollisionGrid, from: Cell, from_size: i32, to: Cell, to_size: i32, mask: u16, own: Option<&OwnCollision>) -> Option<Cell> {
    let (a, b) = unit_ends(from, from_size, to, to_size)?;
    ray_hit(grid, a, b, mask, own)
}

/// `Units::TestCollisionWithUnit` (`own` None) / `TestCollisionBetweenInteractingUnits` (`own` the unit whose
/// collision type meets the mask).
pub fn units_blocked(grid: &CollisionGrid, from: Cell, from_size: i32, to: Cell, to_size: i32, mask: u16, own: Option<&OwnCollision>) -> bool {
    units_hit(grid, from, from_size, to, to_size, mask, own).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path::mask;

    fn grid(width: u32, height: u32, cells: &[([i32; 2], u16)]) -> CollisionGrid {
        let mut g = CollisionGrid { width, height, flags: vec![0; (width * height) as usize], known: vec![1; (width * height) as usize], sha256: String::new() };
        for &(c, bits) in cells {
            g.flags[(c[1] as u32 * width + c[0] as u32) as usize] |= bits;
        }
        g
    }

    /// The cells the walk visits, read back with a barrier on each cell in turn.
    fn visited(from: Cell, to: Cell) -> Vec<Cell> {
        let mut cells = vec![];
        for y in 0..24 {
            for x in 0..24 {
                if ray_hit(&grid(24, 24, &[([x, y], mask::MISSILE_BARRIER)]), from, to, LINE_MASK, None) == Some([x, y]) {
                    cells.push([x, y]);
                }
            }
        }
        cells
    }

    #[test]
    fn the_walk_is_the_sources_late_cross_step_line() {
        // straight lines: both ends inclusive
        assert_eq!(visited([2, 5], [5, 5]), vec![[2, 5], [3, 5], [4, 5], [5, 5]]);
        assert_eq!(visited([5, 6], [5, 4]), vec![[5, 4], [5, 5], [5, 6]]);
        assert_eq!(visited([7, 7], [7, 7]), vec![[7, 7]]);
        // x the longer axis, dx 4, dy 1: the error reaches 4 on the fourth step, the cross step comes with it
        assert_eq!(visited([2, 2], [6, 3]), vec![[2, 2], [3, 2], [4, 2], [5, 2], [6, 3]]);
        // y the longer axis, dx 1, dy 3: the same rule on the other axis
        assert_eq!(visited([2, 2], [3, 5]), vec![[2, 2], [2, 3], [2, 4], [3, 5]]);
        // the diagonal steps both axes each time
        assert_eq!(visited([5, 5], [3, 3]), vec![[3, 3], [4, 4], [5, 5]]);
        // dx 5, dy 2: cross steps on the third and fifth step
        assert_eq!(visited([2, 2], [7, 4]), vec![[2, 2], [3, 2], [4, 2], [5, 3], [6, 3], [7, 4]]);
    }

    #[test]
    fn only_the_masks_bits_and_missing_cells_block() {
        let g = grid(16, 16, &[([5, 5], mask::WALL | mask::OBJECT | mask::MONSTER | mask::PLAYER), ([5, 8], mask::DOOR), ([5, 11], mask::MISSILE_BARRIER)]);
        assert!(!ray_blocked(&g, [2, 5], [9, 5], LINE_MASK, None), "a wall you can shoot over, an object and units do not block");
        assert_eq!(ray_hit(&g, [2, 8], [9, 8], LINE_MASK, None), Some([5, 8]));
        assert_eq!(ray_hit(&g, [9, 11], [2, 11], LINE_MASK, None), Some([5, 11]));
        assert_eq!(ray_hit(&g, [13, 2], [18, 2], LINE_MASK, None), Some([16, 2]), "outside the grid");
        let mut unknown = grid(16, 16, &[]);
        unknown.known[(3 * 16 + 4) as usize] = 0;
        assert_eq!(ray_hit(&unknown, [2, 3], [9, 3], LINE_MASK, None), Some([4, 3]), "a cell without a room");
    }

    #[test]
    fn each_end_is_pulled_in_by_its_units_size() {
        // closer than the two sizes: free without a walk
        assert_eq!(unit_ends([10, 10], 2, [12, 11], 2), None);
        // x longer: the ends move on x only; sizes of 3 or more count as 2
        assert_eq!(unit_ends([10, 10], 2, [20, 13], 3), Some(([12, 10], [18, 13])));
        assert_eq!(unit_ends([20, 13], 3, [10, 10], 2), Some(([18, 13], [12, 10])));
        // y longer: on y only
        assert_eq!(unit_ends([10, 10], 2, [12, 4], 1), Some(([10, 8], [12, 5])));
        // equal: on both
        assert_eq!(unit_ends([10, 10], 2, [15, 15], 1), Some(([12, 12], [14, 14])));
        assert_eq!(unit_ends([10, 10], 2, [5, 15], 0), Some(([8, 12], [5, 15])));
        // two points: the line itself
        assert_eq!(unit_ends([10, 10], 0, [10, 10], 0), Some(([10, 10], [10, 10])));
        // a barrier inside the hero's own size is not on the walk, one between the ends is
        let near = grid(32, 32, &[([11, 10], mask::MISSILE_BARRIER)]);
        assert!(!units_blocked(&near, [10, 10], 2, [20, 10], 2, LINE_MASK, None));
        let between = grid(32, 32, &[([15, 10], mask::MISSILE_BARRIER)]);
        assert_eq!(units_hit(&between, [10, 10], 2, [20, 10], 2, LINE_MASK, None), Some([15, 10]));
    }

    #[test]
    fn an_interacting_units_own_footprint_does_not_block() {
        // an object of 3 x 3 with a missile-blocking footprint around (20, 10), and a wall barrier in front of it
        let own = OwnCollision { center: [20, 10], size: [3, 3], mask: LINE_MASK };
        let (lo, hi) = objcol::bounding_box(own.center, own.size);
        let mut cells = vec![];
        for y in lo[1]..=hi[1] {
            for x in lo[0]..=hi[0] {
                cells.push(([x as i32, y as i32], LINE_MASK | mask::OBJECT));
            }
        }
        let alone = grid(32, 32, &cells);
        // a size of 0 at the object's end makes the walk end on the object's own cell
        assert!(units_blocked(&alone, [10, 10], 2, [20, 10], 0, LINE_MASK, None), "its own footprint blocks while it is in the grid");
        assert!(!units_blocked(&alone, [10, 10], 2, [20, 10], 0, LINE_MASK, Some(&own)));
        cells.push(([15, 10], mask::MISSILE_BARRIER));
        let walled = grid(32, 32, &cells);
        assert_eq!(units_hit(&walled, [10, 10], 2, [20, 10], 0, LINE_MASK, Some(&own)), Some([15, 10]), "a wall between still blocks");
        // an object whose collision type does not meet the mask is not taken out (the caller passes None) and
        // its object bit does not block
        let plain = grid(32, 32, &[([20, 10], mask::OBJECT)]);
        assert!(!units_blocked(&plain, [10, 10], 2, [20, 10], 0, LINE_MASK, None));
    }
}
