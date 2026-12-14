//! The summon spawn retry on square rings around a blocked destination.
//!
//! Source: D2MOO `D2GAME_SummonPet` (source/D2Game/src/SKILLS/Skills.cpp, 2d43228, legacy code
//! reconstruction) spawns at the target point with `nMaxSearchRings` -1 (the exact sub-tile only). When that fails
//! and the summon flags lack bit 4, it retries with `nMaxSearchRings` 4. `D2GAME_SpawnNormalMonster`
//! (MONSTER/MonsterSpawn.cpp) then tests square rings of radius 3, 6, 9 and 12 sub-tiles. Each ring is entered at
//! a seeded random spot and walked clockwise for 8·r steps. The first cell where the monster's size pattern is
//! free of the collision mask wins (`COLLISION_CheckMaskWithSize`). Every Druid summon (SrvDo114 Raven, 115 vines,
//! 119 wolves / grizzly, the spirits) passes flags 0, so all of them retry. Before this hook our roster refused any
//! blocked cursor point ("summon destination is blocked").
//!
//! HOST POLICY: the room seed is not modelled; the entry rolls come from a seed of the roster seed and the target
//! cell, so admission and the later spawn pick the same cell. The active room's sub-tile box and the spawner-exit
//! test are not applied (the whole collision grid is the area). Sub-tile x / y map to our cell x / z (HYPOTHESIS
//! for the walk direction). Off switch: `D2R_SUMMON_RINGS=0` (exact point only).
use crate::map_units::D2Seed;
use d2r_game::path::{self as nav, Cell, PathGrid, UnitSize};

pub fn on() -> bool {
    std::env::var("D2R_SUMMON_RINGS").map_or(true, |v| v.trim() != "0")
}

/// The source ring walk: the first free cell on the rings of radius 3, 6, ..., 3·`rings` around `centre`.
pub fn search(grid: &impl PathGrid, centre: Cell, size: UnitSize, mask: u16, rings: i32, seed: &mut D2Seed) -> Option<Cell> {
    let mut radius = 3;
    while radius <= 3 * rings {
        let (mut ox, mut oy, mut sx, mut sy);
        if seed.roll() as u32 & 1 != 0 {
            ox = radius;
            oy = seed.roll_limited(radius) as i32;
            (sx, sy) = (0, 1);
        } else {
            ox = seed.roll_limited(radius) as i32;
            oy = radius;
            (sx, sy) = (1, 0);
        }
        if seed.roll() as u32 & 1 != 0 {
            ox = -ox;
        }
        if seed.roll() as u32 & 1 != 0 {
            oy = -oy;
        }
        let (mut x, mut y) = (centre[0] + ox, centre[1] + oy);
        let (min_x, max_x) = (centre[0] - radius, centre[0] + radius);
        let (min_y, max_y) = (centre[1] - radius, centre[1] + radius);
        for _ in 0..8 * radius {
            if x == min_x && y == min_y {
                (sx, sy) = (1, 0);
            }
            if x == max_x {
                if y == min_y {
                    (sx, sy) = (0, 1);
                }
                if y == max_y {
                    (sx, sy) = (-1, 0);
                }
            }
            if x == min_x && y == max_y {
                (sx, sy) = (0, -1);
            }
            x += sx;
            y += sy;
            if !nav::blocked(grid, [x, y], size, mask) {
                return Some([x, y]);
            }
        }
        radius += 3;
    }
    None
}

/// The retry of a blocked summon destination `at` (world): the found cell's centre at `at`'s height.
pub fn retry(grid: &impl PathGrid, roster_seed: u64, at: [f32; 3], size: UnitSize, mask: u16) -> Option<[f32; 3]> {
    if !on() || !at.iter().all(|p| p.is_finite()) {
        return None;
    }
    let centre = nav::cell_of([at[0], at[2]]);
    let key = ((centre[0] as u32 as u64) << 32) | centre[1] as u32 as u64;
    let mut seed = D2Seed::for_unit(roster_seed ^ 0x1300_5EED, key);
    let c = search(grid, centre, size, mask, 4, &mut seed)?;
    let w = nav::centre_of(c);
    Some([w[0], at[1], w[1]])
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Grid(Box<dyn Fn(Cell) -> u16>);
    impl PathGrid for Grid {
        fn mask(&self, c: Cell) -> u16 {
            (self.0)(c)
        }
    }

    /// A blocked 5x5 block around the target: the walk leaves the block on ring 3 (never ring 0), stays on the
    /// ring, is deterministic for one seed, and fails when every ring is blocked.
    #[test]
    fn summon_rings_walk_the_source_square_rings() {
        let wall = nav::mask::MONSTER_PATH;
        let grid = Grid(Box::new(move |c: Cell| if c[0].abs() <= 2 && c[1].abs() <= 2 { wall } else { 0 }));
        let mut a = D2Seed::for_unit(7, 1);
        let mut b = D2Seed::for_unit(7, 1);
        let found = search(&grid, [0, 0], UnitSize::None, wall, 4, &mut a).unwrap();
        assert_eq!(found, search(&grid, [0, 0], UnitSize::None, wall, 4, &mut b).unwrap());
        assert_eq!(found[0].abs().max(found[1].abs()), 3, "{found:?}");
        // Size Small needs its plus pattern clear: ring 3 cells next to the block fail on their inner arm.
        let small = search(&grid, [0, 0], UnitSize::Small, wall, 4, &mut D2Seed::for_unit(7, 1)).unwrap();
        assert!(!nav::blocked(&grid, small, UnitSize::Small, wall));
        let all = Grid(Box::new(move |_| wall));
        assert_eq!(search(&all, [0, 0], UnitSize::None, wall, 4, &mut D2Seed::for_unit(7, 1)), None);
        // Ring 13+ is out of reach with 4 rings.
        let far = Grid(Box::new(move |c: Cell| if c[0].abs() <= 12 && c[1].abs() <= 12 { wall } else { 0 }));
        assert_eq!(search(&far, [0, 0], UnitSize::None, wall, 4, &mut D2Seed::for_unit(7, 1)), None);
    }
}
