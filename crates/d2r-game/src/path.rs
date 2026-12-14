//! Unit pathing on the sub-tile collision grid . Pure CPU, no rendering.
//!
//! Wiki: `wiki/Technical/Unit pathing.md` (source facts, NEW WORK / AUTHORED parts, tests).
//!
//! Coordinates: one [`Cell`] is one sub-tile `[x, z]` of [`crate::walkability::CollisionGrid`]
//! (origin world (0,0), 2 HD units per cell). World positions are HD units `[x, z]`; a world point
//! lies in cell `(floor(x/2), floor(z/2))`.
//!
//! API (stable for monster):
//! - [`PathGrid`]: collision bits per cell; implemented for `CollisionGrid` and for
//!   [`WithUnits`] (static grid plus other units' footprints).
//! - [`blocked`] / [`walkable`]: the source pattern test (`COLLISION_CheckAnyCollisionWithPattern`).
//! - [`find_path`]: one path search, bounded by a node budget.
//! - [`Chaser::next_step`]: per-unit cached path toward a moving goal, bounded cost per call
//!   through a shared [`FrameBudget`].

use crate::walkability::CollisionGrid;

/// Sub-tile cell `[x, z]`.
pub type Cell = [i32; 2];

/// Source collision mask bits (D2MOO `D2Collision.h`, `D2C_CollisionMaskFlags`).
pub mod mask {
    pub const WALL: u16 = 0x0001;
    pub const VISIBLE: u16 = 0x0002;
    pub const MISSILE_BARRIER: u16 = 0x0004;
    pub const NOPLAYER: u16 = 0x0008;
    pub const PRESET: u16 = 0x0010;
    pub const BLANK: u16 = 0x0020;
    pub const MISSILE: u16 = 0x0040;
    pub const PLAYER: u16 = 0x0080;
    pub const MONSTER: u16 = 0x0100;
    pub const ITEM: u16 = 0x0200;
    pub const OBJECT: u16 = 0x0400;
    pub const DOOR: u16 = 0x0800;
    pub const NO_PATH: u16 = 0x1000;
    pub const PET: u16 = 0x2000;
    pub const CORPSE: u16 = 0x8000;
    /// `COLLIDE_MASK_PLAYER_PATH` = 0x1c09.
    pub const PLAYER_PATH: u16 = WALL | NOPLAYER | OBJECT | DOOR | NO_PATH;
    /// `COLLIDE_MASK_MONSTER_THAT_CAN_OPEN_DOORS` = 0x3401.
    pub const MONSTER_OPEN_DOORS: u16 = WALL | OBJECT | NO_PATH | PET;
    /// `COLLIDE_MASK_MONSTER_PATH` = 0x3c01: the move-test mask of a walking monster
    /// (`PATH_AllocDynamicPath`, monsters without the `opendoors` flag).
    pub const MONSTER_PATH: u16 = MONSTER_OPEN_DOORS | DOOR;
    /// `COLLIDE_MASK_FLYING_UNIT` = 0x1804.
    pub const FLYING_UNIT: u16 = MISSILE_BARRIER | DOOR | NO_PATH;
}

/// Unit size in sub-tiles (`D2C_CollisionUnitSize`; monstats2 `SizeX`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnitSize {
    /// Size 0: pattern NONE, the centre cell only.
    None = 0,
    /// Size 1: SMALL pattern (centre plus four cardinal cells).
    Point = 1,
    /// Size 2: SMALL pattern (centre plus four cardinal cells).
    Small = 2,
    /// Size 3: BIG pattern (3x3 box).
    Big = 3,
}

impl UnitSize {
    /// From a monstats2 `SizeX` value; out of range gives `Small` (source fallback
    /// `COLLISION_PATTERN_SMALL_UNIT_PRESENCE` in `D2Common_11281_CollisionPatternFromSize`).
    pub fn from_size_x(n: i32) -> Self {
        match n {
            0 => UnitSize::None,
            1 => UnitSize::Point,
            2 => UnitSize::Small,
            3 => UnitSize::Big,
            _ => UnitSize::Small,
        }
    }
}

/// Collision bits of a grid cell.
pub trait PathGrid {
    /// The 16-bit collision mask of `cell`. Cells outside the map or unknown return
    /// `BLANK | WALL` (source: a cell with no room or no grid counts as a collision).
    fn mask(&self, cell: Cell) -> u16;
}

impl PathGrid for CollisionGrid {
    fn mask(&self, c: Cell) -> u16 {
        if c[0] < 0 || c[1] < 0 || c[0] >= self.width as i32 || c[1] >= self.height as i32 {
            return mask::BLANK | mask::WALL;
        }
        let i = c[1] as usize * self.width as usize + c[0] as usize;
        if self.known[i] == 0 {
            return mask::BLANK | mask::WALL;
        }
        self.flags[i]
    }
}

impl<G: PathGrid + ?Sized> PathGrid for &G {
    fn mask(&self, c: Cell) -> u16 {
        (**self).mask(c)
    }
}

/// Footprints of other units laid over a static grid (dynamic blockers).
#[derive(Clone, Debug, Default)]
pub struct Occupancy {
    cells: std::collections::HashMap<Cell, u16>,
}

impl Occupancy {
    pub fn clear(&mut self) {
        self.cells.clear();
    }
    /// ORs `bits` (e.g. `mask::MONSTER`) into the footprint of a unit of `size` at `centre`
    /// (`PATH_AddCollisionFootprintForUnit` with the unit's pattern).
    pub fn add_unit(&mut self, centre: Cell, size: UnitSize, bits: u16) {
        for c in pattern_cells(centre, size) {
            *self.cells.entry(c).or_insert(0) |= bits;
        }
    }
    pub fn bits(&self, c: Cell) -> u16 {
        self.cells.get(&c).copied().unwrap_or(0)
    }
}

/// A static grid plus unit footprints; `ignore` is a footprint left out (the moving unit itself).
pub struct WithUnits<'a, G: PathGrid + ?Sized> {
    pub base: &'a G,
    pub units: &'a Occupancy,
    pub ignore: Option<(Cell, UnitSize)>,
}

impl<G: PathGrid + ?Sized> PathGrid for WithUnits<'_, G> {
    fn mask(&self, c: Cell) -> u16 {
        let own = match self.ignore {
            Some((centre, size)) if pattern_cells(centre, size).any(|p| p == c) => true,
            _ => false,
        };
        self.base.mask(c) | if own { 0 } else { self.units.bits(c) }
    }
}

/// The cells a unit of `size` centred on `c` covers (source collision patterns).
pub fn pattern_cells(c: Cell, size: UnitSize) -> impl Iterator<Item = Cell> {
    const NONE: &[[i32; 2]] = &[[0, 0]];
    const SMALL: &[[i32; 2]] = &[[0, 0], [-1, 0], [1, 0], [0, -1], [0, 1]];
    const BIG: &[[i32; 2]] = &[[-1, -1], [0, -1], [1, -1], [-1, 0], [0, 0], [1, 0], [-1, 1], [0, 1], [1, 1]];
    let offs = match size {
        UnitSize::None => NONE,
        UnitSize::Point | UnitSize::Small => SMALL,
        UnitSize::Big => BIG,
    };
    offs.iter().map(move |o| [c[0] + o[0], c[1] + o[1]])
}

/// True when any cell of the unit's pattern at `c` has a bit of `move_mask`
/// (`COLLISION_CheckAnyCollisionWithPattern`).
pub fn blocked(grid: &(impl PathGrid + ?Sized), c: Cell, size: UnitSize, move_mask: u16) -> bool {
    pattern_cells(c, size).any(|p| grid.mask(p) & move_mask != 0)
}

/// Walkability of `c` for a walking monster of `size` (mask [`mask::MONSTER_PATH`]).
pub fn walkable(grid: &(impl PathGrid + ?Sized), c: Cell, size: UnitSize) -> bool {
    !blocked(grid, c, size, mask::MONSTER_PATH)
}

/// Cell of an HD world point.
pub fn cell_of(p: [f32; 2]) -> Cell {
    [(p[0] / 2.0).floor() as i32, (p[1] / 2.0).floor() as i32]
}

/// HD world centre of a cell.
pub fn centre_of(c: Cell) -> [f32; 2] {
    [c[0] as f32 * 2.0 + 1.0, c[1] as f32 * 2.0 + 1.0]
}

/// Result of one search.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PathResult {
    /// Waypoints after the start cell, ending with the last cell of the path. Only cells where the
    /// direction changes are kept (source `PATH_AStar_FlushNodeToDynamicPath`). Empty when no step
    /// was found.
    pub points: Vec<Cell>,
    /// True when the last point is the goal cell.
    pub reached: bool,
    /// Cost of the call: A* nodes allocated (the source node storage), Toward / ray: pattern tests.
    pub expanded: u32,
}

/// Node storage of the source A* (`D2PathFoWallContextStrc::STORAGE_SIZE`).
pub const SOURCE_ASTAR_NODES: u32 = 200;
/// Source `nDistMax` of a monster path (`PATH_AllocDynamicPath`): greedy steps of one Toward call.
pub const SOURCE_TOWARD_DIST_MAX: u32 = 14;
/// Source `PATH_UpdateTargetUnit` result for a player or monster target: the Toward path stops at
/// the ray end when that is within this source distance of the target.
pub const SOURCE_TOWARD_NEAR_UNIT: i32 = 1;

/// Source direction offsets (`gatDirectionToOffset`): 0 = +x, 2 = +z, 4 = -x, 6 = -z.
const DIR_OFFSET: [[i32; 2]; 8] = [[1, 0], [1, 1], [0, 1], [-1, 1], [-1, 0], [-1, -1], [0, -1], [1, -1]];

/// D2MOO Toward step direction table, indexed by [`dir_index`].
const TOWARD_DIRS: [[u8; 3]; 25] = [
    [5, 4, 6], [4, 5, 6], [4, 3, 5], [4, 3, 2], [3, 4, 2],
    [6, 5, 4], [5, 4, 6], [4, 3, 5], [3, 4, 2], [2, 3, 4],
    [6, 7, 5], [6, 7, 5], [6, 7, 5], [2, 1, 3], [2, 1, 3],
    [6, 7, 0], [7, 0, 6], [0, 1, 7], [1, 0, 2], [2, 1, 0],
    [7, 0, 6], [0, 7, 6], [0, 1, 7], [0, 1, 2], [1, 0, 2],
];

/// Source direction class of the vector `a -> b`, 0..25 = (dx+2)*5 + (dz+2) with
/// clamped and folded deltas. As in the D2MOO reconstruction, including the `&= 1` folds.
fn dir_index(a: Cell, b: Cell) -> usize {
    let (mut dx, mut dy) = (b[0] - a[0], b[1] - a[1]);
    let (ax, ay) = (dx.abs(), dy.abs());
    if ax < 2 * ay {
        if ay >= 2 * ax {
            if dx < 0 {
                if dy < -1 {
                    return 5;
                }
                if dy > 1 {
                    dy = 2;
                }
                return (dy + 7) as usize;
            }
            dx &= 1;
        }
    } else if dy >= 0 {
        dy &= 1;
    } else {
        dy = -1;
    }
    dx = dx.clamp(-2, 2);
    if dy < -1 {
        return (5 * dx + 10) as usize;
    }
    if dy > 1 {
        dy = 2;
    }
    (dy + 5 * dx + 12) as usize
}

/// D2MOO subtile distance estimate.
pub fn source_distance(a: Cell, b: Cell) -> i32 {
    const T: [i8; 64] = [
        -1, -1, -1, 0, 2, 4, 6, 8, //
        -1, -1, 0, 1, 2, 4, 6, 8, //
        -1, 0, 0, 2, 3, 5, 7, 8, //
        0, 1, 2, 2, 4, 5, 7, 8, //
        2, 2, 3, 4, 5, 6, 7, 9, //
        4, 4, 5, 5, 6, 7, 8, 9, //
        6, 6, 7, 7, 7, 8, 10, 10, //
        8, 8, 8, 8, 9, 9, 10, 11,
    ];
    let (dx, dy) = ((a[0] - b[0]).abs(), (a[1] - b[1]).abs());
    if dx >= 8 || dy >= 8 {
        return if dx <= dy { dx + 2 * dy } else { dy + 2 * dx };
    }
    let r = T[(dx + 8 * dy) as usize] as i32;
    if r >= 0 { r + 1 } else { 0 }
}

/// Counts pattern tests (the cost unit of Toward and the ray).
struct Tester<'a, G: PathGrid + ?Sized> {
    grid: &'a G,
    size: UnitSize,
    mask: u16,
    tests: std::cell::Cell<u32>,
}

impl<G: PathGrid + ?Sized> Tester<'_, G> {
    fn hit(&self, c: Cell) -> bool {
        self.tests.set(self.tests.get() + 1);
        blocked(self.grid, c, self.size, self.mask)
    }
}

/// Straight line test (`PATH_RayTrace`): `(true, goal)` when the line is free, else
/// `(false, last free point)`. As in the D2MOO reconstruction: the cell entered by a minor-axis step is only
/// tested when the error term stays positive, so the goal cell itself is not always tested.
pub fn ray_trace(grid: &(impl PathGrid + ?Sized), from: Cell, goal: Cell, size: UnitSize, move_mask: u16) -> (bool, Cell) {
    let t = Tester { grid, size, mask: move_mask, tests: 0.into() };
    ray(&t, from, goal)
}

fn ray<G: PathGrid + ?Sized>(t: &Tester<'_, G>, from: Cell, goal: Cell) -> (bool, Cell) {
    let (dx, dy) = (goal[0] - from[0], goal[1] - from[1]);
    let (px, py) = (dx.abs() + 1, dy.abs() + 1);
    let xi = if dx >= 0 { 1 } else { -1 };
    let yi = if dy >= 0 { 1 } else { -1 };
    let (mut last, mut cur) = (from, from);
    if px > py {
        let mut yoff = py;
        loop {
            cur[0] += xi;
            if t.hit(cur) {
                return (false, last);
            }
            yoff += py;
            if yoff >= px {
                yoff -= px;
                cur[1] += yi;
                if yoff > 0 && t.hit(cur) {
                    return (false, last);
                }
            }
            last = cur;
            if cur[0] == goal[0] {
                return (true, goal);
            }
        }
    }
    if px == py {
        while cur[0] != goal[0] {
            cur[0] += xi;
            cur[1] += yi;
            if t.hit(cur) {
                return (false, last);
            }
            last = cur;
        }
        return (true, goal);
    }
    let mut xoff = px;
    while cur[1] != goal[1] {
        cur[1] += yi;
        if t.hit(cur) {
            return (false, last);
        }
        xoff += px;
        if xoff >= py {
            xoff -= py;
            cur[0] += xi;
            if xoff > 0 && t.hit(cur) {
                return (false, last);
            }
        }
        last = cur;
    }
    (true, goal)
}

/// Source monster path (`PATH_Toward`, path type TOWARD, the default of every walking
/// monster): a straight ray to the goal; when it stops more than `near` (source distance) short,
/// greedy steps from the ray end, each trying the three source test directions toward the goal,
/// up to `dist_max` steps (source 14), stopping on a 180-degree turn or when all three are blocked.
/// No search: a concave obstacle stops it (the source AI then wanders or idles, see the wiki page).
pub fn toward_path(grid: &(impl PathGrid + ?Sized), from: Cell, goal: Cell, size: UnitSize, move_mask: u16, dist_max: u32, near: i32) -> PathResult {
    let t = Tester { grid, size, mask: move_mask, tests: 0.into() };
    if from == goal {
        return PathResult { points: vec![], reached: true, expanded: 0 };
    }
    let (clear, stop) = ray(&t, from, goal);
    let mut pts = Vec::new();
    if clear || source_distance(stop, goal) <= near {
        if stop != from {
            pts.push(stop);
        }
    } else {
        let (mut tpoint, mut cur) = (from, from);
        if stop != from {
            pts.push(stop);
            tpoint = stop;
            cur = stop;
        }
        let mut prev: Option<u8> = None;
        let mut not_straight = false;
        let mut dist = 0u32;
        while dist < dist_max {
            if cur == goal {
                break;
            }
            not_straight = false;
            let dirs = TOWARD_DIRS[dir_index(tpoint, goal)];
            let Some(d) = dirs.iter().copied().find(|&d| {
                let o = DIR_OFFSET[d as usize];
                !t.hit([tpoint[0] + o[0], tpoint[1] + o[1]])
            }) else {
                break;
            };
            if prev == Some((d + 4) & 7) {
                break;
            }
            let o = DIR_OFFSET[d as usize];
            cur = [cur[0] + o[0], cur[1] + o[1]];
            if Some(d) != prev {
                if tpoint != from {
                    pts.push(tpoint);
                }
                not_straight = true;
            }
            tpoint = cur;
            prev = Some(d);
            dist += 1;
        }
        if !not_straight && dist > 0 {
            pts.push(tpoint);
        }
        // The source can repeat the ray end (pushed once as the ray point, once as the first
        // segment start); a zero-length segment, dropped here.
        pts.dedup();
    }
    let reached = pts.last() == Some(&goal);
    PathResult { points: pts, reached, expanded: t.tests.get() }
}

/// Search the path from `from` to `goal` for a unit of `size` with the monster move mask.
/// `budget` is the node storage of the search (source A*: 200 nodes, [`SOURCE_ASTAR_NODES`]).
pub fn find_path(grid: &(impl PathGrid + ?Sized), from: Cell, goal: Cell, size: UnitSize, budget: u32) -> PathResult {
    find_path_masked(grid, from, goal, size, mask::MONSTER_PATH, budget)
}

const NONE: u32 = u32::MAX;

struct Node {
    p: Cell,
    g: i32,
    h: i32,
    f: i32,
    parent: u32,
    children: [u32; 8],
    next_sorted: u32,
}

/// Source octile heuristic (`PATH_AStar_Heuristic`): 2 per straight step, 3 per diagonal.
fn heuristic(a: Cell, b: Cell) -> i32 {
    let (dx, dy) = ((a[0] - b[0]).abs(), (a[1] - b[1]).abs());
    if dx < dy { dx + 2 * dy } else { dy + 2 * dx }
}

/// The source A* (`PATH_AStar_ComputePath`) with the node storage `budget` instead of the fixed
/// 200: candidates in one list sorted by f (a new node goes before the first node of equal or
/// higher f; a node whose f drops while pending keeps its place), the 8 neighbours in the source
/// order, cost 2 straight / 3 diagonal, a better route to a visited node propagated to its children,
/// stop at the goal or when the storage is full, and the path to the best node (smallest heuristic;
/// on a tie a node more than 5 farther from the start) so an unreachable goal still gives the
/// closest approach. Neighbours are tested with the unit's collision pattern only (no separate
/// corner test: the SMALL and BIG patterns cover the corner cells of a diagonal step).
pub fn find_path_masked(grid: &(impl PathGrid + ?Sized), from: Cell, goal: Cell, size: UnitSize, move_mask: u16, budget: u32) -> PathResult {
    let budget = budget.max(1) as usize;
    let mut nodes: Vec<Node> = Vec::with_capacity(budget.min(4096));
    // Cell -> (node, visited).
    let mut index: std::collections::HashMap<Cell, (u32, bool)> = std::collections::HashMap::new();
    let mut head = NONE;
    let h0 = heuristic(goal, from);
    nodes.push(Node { p: from, g: 0, h: h0, f: h0, parent: NONE, children: [NONE; 8], next_sorted: NONE });
    index.insert(from, (0, false));
    insert_sorted(&mut nodes, &mut head, 0);
    let mut best = NONE;
    const OFFS: [[i32; 2]; 8] = [[-1, -1], [-1, 1], [1, -1], [1, 1], [-1, 0], [0, -1], [1, 0], [0, 1]];
    let mut stack: Vec<u32> = Vec::new();
    while head != NONE {
        let cur = head;
        head = nodes[cur as usize].next_sorted;
        index.insert(nodes[cur as usize].p, (cur, true));
        let c = &nodes[cur as usize];
        if best == NONE || c.h < nodes[best as usize].h || (c.h == nodes[best as usize].h && c.g > nodes[best as usize].g + 5) {
            best = cur;
        }
        if nodes[cur as usize].h == 0 {
            break;
        }
        let mut full = false;
        for o in OFFS {
            let cp = nodes[cur as usize].p;
            let np = [cp[0] + o[0], cp[1] + o[1]];
            if blocked(grid, np, size, move_mask) {
                continue;
            }
            let step = if o[0] == 0 || o[1] == 0 { 2 } else { 3 };
            let ng = nodes[cur as usize].g + step;
            match index.get(&np).copied() {
                Some((n, visited)) => {
                    add_child(&mut nodes[cur as usize], n);
                    let nn = &mut nodes[n as usize];
                    if ng < nn.g {
                        nn.parent = cur;
                        nn.g = ng;
                        nn.f = ng + nn.h;
                        if visited {
                            propagate(&mut nodes, &mut stack, n);
                        }
                    }
                }
                None => {
                    if nodes.len() >= budget {
                        full = true;
                        break;
                    }
                    let n = nodes.len() as u32;
                    let h = heuristic(np, goal);
                    nodes.push(Node { p: np, g: ng, h, f: ng + h, parent: cur, children: [NONE; 8], next_sorted: NONE });
                    add_child(&mut nodes[cur as usize], n);
                    index.insert(np, (n, false));
                    insert_sorted(&mut nodes, &mut head, n);
                }
            }
        }
        if full {
            break;
        }
    }
    let mut pts = Vec::new();
    let (mut prev_d, mut n) = ([i32::MIN; 2], best);
    while n != NONE && nodes[n as usize].parent != NONE {
        let p = nodes[n as usize].parent;
        let d = [nodes[n as usize].p[0] - nodes[p as usize].p[0], nodes[n as usize].p[1] - nodes[p as usize].p[1]];
        if d != prev_d {
            pts.push(nodes[n as usize].p);
            prev_d = d;
        }
        n = p;
    }
    pts.reverse();
    let reached = best != NONE && nodes[best as usize].h == 0 && !pts.is_empty();
    PathResult { points: pts, reached: reached || from == goal, expanded: nodes.len() as u32 }
}

fn insert_sorted(nodes: &mut [Node], head: &mut u32, n: u32) {
    let f = nodes[n as usize].f;
    let mut at = NONE;
    let mut c = *head;
    while c != NONE && nodes[c as usize].f < f {
        at = c;
        c = nodes[c as usize].next_sorted;
    }
    if at == NONE {
        nodes[n as usize].next_sorted = *head;
        *head = n;
    } else {
        nodes[n as usize].next_sorted = nodes[at as usize].next_sorted;
        nodes[at as usize].next_sorted = n;
    }
}

fn add_child(node: &mut Node, child: u32) {
    if let Some(s) = node.children.iter_mut().find(|s| **s == NONE) {
        *s = child;
    }
}

/// `PATH_AStar_PropagateNewFScoreToChildren`.
fn propagate(nodes: &mut [Node], stack: &mut Vec<u32>, start: u32) {
    stack.clear();
    stack.push(start);
    while let Some(c) = stack.pop() {
        let (cp, cg, kids) = (nodes[c as usize].p, nodes[c as usize].g, nodes[c as usize].children);
        for k in kids {
            if k == NONE {
                break;
            }
            let kp = nodes[k as usize].p;
            let step = if kp[0] == cp[0] || kp[1] == cp[1] { 2 } else { 3 };
            let ng = cg + step;
            if ng < nodes[k as usize].g {
                let kn = &mut nodes[k as usize];
                kn.parent = c;
                kn.g = ng;
                kn.f = ng + kn.h;
                stack.push(k);
            }
        }
    }
}

/// Node expansions all chasers may spend in one frame (shared, refilled by the caller each frame).
/// AUTHORED host limit; [`FrameBudget::DEFAULT_NODES`] is the suggested refill.
#[derive(Clone, Copy, Debug)]
pub struct FrameBudget {
    pub nodes_left: u32,
}

impl FrameBudget {
    /// AUTHORED: four full chaser searches ([`Chaser::DEFAULT_ASTAR_NODES`]) per frame.
    pub const DEFAULT_NODES: u32 = 4 * Chaser::DEFAULT_ASTAR_NODES;
    pub fn new(nodes: u32) -> Self {
        Self { nodes_left: nodes }
    }
}

impl Default for FrameBudget {
    fn default() -> Self {
        Self::new(Self::DEFAULT_NODES)
    }
}

/// One movement step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    /// New HD world position `[x, z]`.
    pub pos: [f32; 2],
    /// Facing angle in radians, `atan2(dz, dx)` of the motion (unchanged when not moving; toward
    /// the goal when arrived).
    pub facing: f32,
    /// True when the unit moved this call.
    pub moved: bool,
    /// True when the unit is within `arrive_hd` of the goal (melee range reached).
    pub arrived: bool,
    /// True when the last search found no step at all (the source AI then wanders near or idles,
    /// `AITACTICS_MoveToTarget` flag 2). The chaser retries after `repath_s`.
    pub stuck: bool,
}

/// How a chaser computes its path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathPolicy {
    /// Source: Toward only ([`toward_path`], `nDistMax` 14). Gets stuck behind concave obstacles.
    SourceToward,
    /// AUTHORED (default): the source ray when the line is free, else the source A* with the
    /// chaser's node budget (closest approach when the goal is not reached), Toward as last resort.
    TowardThenAStar,
}

/// Per-unit chase state with a cached path.
#[derive(Clone, Debug)]
pub struct Chaser {
    pub size: UnitSize,
    pub move_mask: u16,
    /// Stop distance to the goal in HD units (e.g. melee reach). Default 0.
    pub arrive_hd: f32,
    pub facing: f32,
    pub policy: PathPolicy,
    /// A* node storage per search (AUTHORED default [`Chaser::DEFAULT_ASTAR_NODES`]; source 200).
    pub astar_nodes: u32,
    /// Toward steps per search (source 14).
    pub dist_max: u32,
    /// Seconds between searches while chasing (source-derived default 0.6 s: AI think delay
    /// `aidel` 15 frames at 25 Hz of the Hell Bovine row).
    pub repath_s: f32,
    /// Goal movement in cells (Chebyshev) that forces a new search before `repath_s` (AUTHORED, 2).
    pub goal_slack_cells: i32,
    path: Vec<Cell>,
    next: usize,
    goal_cell: Option<Cell>,
    reached: bool,
    recentred: bool,
    repath_in: f32,
    stuck: bool,
}

impl Chaser {
    /// AUTHORED host limit: node storage of one chaser search (source A*: 200).
    pub const DEFAULT_ASTAR_NODES: u32 = 1500;
    /// Source-derived: Hell Bovine `aidel` 15 frames at 25 Hz.
    pub const DEFAULT_REPATH_S: f32 = 0.6;

    pub fn new(size: UnitSize) -> Self {
        Self {
            size,
            move_mask: mask::MONSTER_PATH,
            arrive_hd: 0.0,
            facing: 0.0,
            policy: PathPolicy::TowardThenAStar,
            astar_nodes: Self::DEFAULT_ASTAR_NODES,
            dist_max: SOURCE_TOWARD_DIST_MAX,
            repath_s: Self::DEFAULT_REPATH_S,
            goal_slack_cells: 2,
            path: Vec::new(),
            next: 0,
            goal_cell: None,
            reached: false,
            recentred: false,
            repath_in: 0.0,
            stuck: false,
        }
    }

    /// AUTHORED stagger: offsets the periodic re-search of unit `index` by `index % 8` eighths of
    /// `repath_s`, so a pack does not search in the same frame.
    pub fn stagger(&mut self, index: u32) {
        self.repath_in = self.repath_s * (index % 8) as f32 / 8.0;
    }

    /// The remaining waypoints (cells) of the cached path.
    pub fn waypoints(&self) -> &[Cell] {
        &self.path[self.next.min(self.path.len())..]
    }

    /// Drop the cached path (e.g. after a teleport or knockback); the next call searches again.
    pub fn reset(&mut self) {
        self.path.clear();
        self.next = 0;
        self.goal_cell = None;
    }

    fn plan(&mut self, grid: &(impl PathGrid + ?Sized), fc: Cell, gc: Cell, budget: &mut FrameBudget) -> bool {
        let r = match self.policy {
            PathPolicy::SourceToward => toward_path(grid, fc, gc, self.size, self.move_mask, self.dist_max, SOURCE_TOWARD_NEAR_UNIT),
            PathPolicy::TowardThenAStar => {
                let t = Tester { grid, size: self.size, mask: self.move_mask, tests: 0.into() };
                let (clear, _) = ray(&t, fc, gc);
                let tests = t.tests.get();
                if clear {
                    PathResult { points: if fc == gc { vec![] } else { vec![gc] }, reached: true, expanded: tests }
                } else if budget.nodes_left < self.astar_nodes.saturating_add(tests) {
                    // Deferred to a later frame: keep the old path (if any).
                    budget.nodes_left = budget.nodes_left.saturating_sub(tests);
                    return false;
                } else {
                    let mut a = find_path_masked(grid, fc, gc, self.size, self.move_mask, self.astar_nodes);
                    a.expanded += tests;
                    if a.points.is_empty() {
                        let mut tw = toward_path(grid, fc, gc, self.size, self.move_mask, self.dist_max, SOURCE_TOWARD_NEAR_UNIT);
                        tw.expanded += a.expanded;
                        tw
                    } else {
                        a
                    }
                }
            }
        };
        budget.nodes_left = budget.nodes_left.saturating_sub(r.expanded.max(1));
        self.stuck = r.points.is_empty() && fc != gc;
        self.path = r.points;
        self.next = 0;
        self.goal_cell = Some(gc);
        self.reached = r.reached;
        self.recentred = false;
        self.repath_in = self.repath_s;
        true
    }

    /// Advance a unit at HD `from` toward HD `goal` at `speed_hd_s` for `dt` seconds.
    ///
    /// Searches again when the cached path is used up, after `repath_s`, when the goal cell moved
    /// more than `goal_slack_cells`, or after a blocked step; a search that does not fit into
    /// `budget` is deferred (the unit keeps walking its old path). Motion follows the waypoints in
    /// sub-steps of at most 1 HD unit; entering a cell blocked for the unit's pattern stops the
    /// unit (source: a collided step ends the path) and forces a new search.
    pub fn next_step(&mut self, grid: &(impl PathGrid + ?Sized), from: [f32; 2], goal: [f32; 2], speed_hd_s: f32, dt: f32, budget: &mut FrameBudget) -> Step {
        // Distances compare squared (tests/no_square_root.rs, the user's gameplay efficiency rule).
        let dist2 = |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2);
        let arrive2 = self.arrive_hd * self.arrive_hd;
        let face = |a: [f32; 2], b: [f32; 2], f: f32| if dist2(a, b) > 1e-8 { (b[1] - a[1]).atan2(b[0] - a[0]) } else { f };
        if dist2(from, goal) <= arrive2 {
            self.facing = face(from, goal, self.facing);
            self.path.clear();
            self.next = 0;
            return Step { pos: from, facing: self.facing, moved: false, arrived: true, stuck: false };
        }
        let (fc, gc) = (cell_of(from), cell_of(goal));
        self.repath_in -= dt;
        let goal_moved = self.goal_cell.is_none_or(|g| (g[0] - gc[0]).abs().max((g[1] - gc[1]).abs()) > self.goal_slack_cells);
        if (self.next >= self.path.len() || self.repath_in <= 0.0 || goal_moved) && budget.nodes_left > 0 {
            self.plan(grid, fc, gc, budget);
        }
        let mut pos = from;
        let mut left = (speed_hd_s * dt).max(0.0);
        let mut moved = false;
        while left > 1e-5 && self.next < self.path.len() {
            let wp = self.path[self.next];
            let last = self.next + 1 == self.path.len();
            // The final waypoint of a path that reached the goal aims at the live goal position.
            let aim = if last && self.reached && self.goal_cell.is_some_and(|g| (g[0] - gc[0]).abs().max((g[1] - gc[1]).abs()) <= self.goal_slack_cells) {
                goal
            } else {
                centre_of(wp)
            };
            let (dx, dz) = (aim[0] - pos[0], aim[1] - pos[1]);
            if dx * dx + dz * dz < 1e-8 {
                self.next += 1;
                continue;
            }
            // The step direction is the facing angle (needed anyway); the length of (dx, dz) is its
            // projection on its own unit direction, so no root is taken.
            let heading = dz.atan2(dx);
            let (sin, cos) = heading.sin_cos();
            let d = dx * cos + dz * sin;
            let s = left.min(d).min(1.0);
            let np = [pos[0] + cos * s, pos[1] + sin * s];
            let (oc, nc) = (cell_of(pos), cell_of(np));
            if nc != oc && blocked(grid, nc, self.size, self.move_mask) {
                if !self.recentred {
                    // Off-centre start: walk to the centre of the current cell first, then on.
                    self.path.insert(self.next, oc);
                    self.recentred = true;
                    continue;
                }
                self.path.clear();
                self.next = 0;
                self.repath_in = 0.0;
                break;
            }
            self.facing = heading;
            pos = np;
            moved = true;
            left -= s;
            if s >= d {
                self.next += 1;
            }
            if dist2(pos, goal) <= arrive2 {
                break;
            }
        }
        let arrived = dist2(pos, goal) <= arrive2;
        if arrived {
            self.facing = face(pos, goal, self.facing);
        }
        Step { pos, facing: self.facing, moved, arrived, stuck: self.stuck && !moved }
    }
}

// ---------------------------------------------------------------------------------------------
// path order 2 (user TODO 2026-11-21 04:00): the player's click path, source path type STRAIGHT.
// ---------------------------------------------------------------------------------------------

/// Source `nDistMax` of a player path (`PATH_AllocDynamicPath`, `UNIT_PLAYER`): greedy Toward steps.
pub const PLAYER_DIST_MAX: u32 = 73;
/// Source `PATH_Straight_Compute`: A* is tried only when start and target are at most this many
/// sub-tiles apart (Euclidean, compared squared).
pub const PLAYER_ASTAR_RADIUS: i32 = 18;
/// Source `D2Common_10142`: no path when the target is more than this many sub-tiles away on an axis.
pub const PATH_MAX_AXIS_DELTA: i32 = 100;
/// Source `D2DynamicPathStrc::MAXPATHLEN`: an A* path of this many points or more is dropped
/// (`PATH_AStar_FlushNodeToDynamicPath` returns 0).
pub const MAXPATHLEN: usize = 78;
/// Source `PATH_UpdateTargetUnit` without a target unit (a click on the ground): 1.
pub const SOURCE_TOWARD_NEAR_GROUND: i32 = 1;
/// Source player unit size: the SMALL pattern (centre plus the four cardinal cells).
pub const PLAYER_SIZE: UnitSize = UnitSize::Small;

const DIR_NULL: u8 = 255;
/// D2MOO blocked-target search directions, indexed by [`dir_index`]
/// from the target toward the start.
const PREPARE_DIRS: [[u8; 3]; 25] = [
    [4, 6, DIR_NULL], [4, 6, DIR_NULL], [4, 2, 6], [4, 2, DIR_NULL], [4, 2, DIR_NULL],
    [6, 4, DIR_NULL], [4, 6, DIR_NULL], [4, 2, 6], [4, 2, DIR_NULL], [2, 4, DIR_NULL],
    [6, 0, 4], [6, 0, 4], [6, 0, 4], [2, 0, 4], [2, 0, 4],
    [6, 0, DIR_NULL], [0, 6, DIR_NULL], [0, 2, 6], [2, 0, DIR_NULL], [2, 0, DIR_NULL],
    [0, 6, DIR_NULL], [0, 6, DIR_NULL], [0, 2, 6], [0, 2, DIR_NULL], [0, 2, DIR_NULL],
];
/// Source `gaOffsetsForSnappingToCardinalDirection` (`[dy + 4][dx + 4]` gives the x offset,
/// `[dx + 4][dy + 4]` the y offset).
const SNAP: [[i32; 9]; 9] = [
    [-1, 0, 0, 0, 0, 0, 0, 0, 1],
    [-1, -1, 0, 0, 0, 0, 0, 1, 1],
    [-1, -1, -1, 0, 0, 0, 1, 1, 1],
    [-1, -1, -1, -1, 0, 1, 1, 1, 1],
    [-1, -1, -1, -1, 0, 1, 1, 1, 1],
    [-1, -1, -1, -1, 0, 1, 1, 1, 1],
    [-1, -1, -1, 0, 0, 0, 1, 1, 1],
    [-1, -1, 0, 0, 0, 0, 0, 1, 1],
    [-1, 0, 0, 0, 0, 0, 0, 0, 1],
];

/// Source `PATH_PreparePathTargetForPathUpdate` (path flag 0x1000 of STRAIGHT, called when the target
/// cell is blocked for the unit's pattern): three probes start on the target and step with the source
/// test directions from the target toward the start (the first probe's direction is re-read every
/// round, the other two keep theirs, as in the D2MOO reconstruction); the first free probe becomes the target. `None`
/// when the first probe reaches the start (no path). For a player the free target is then pushed
/// outward by [`snap_target_outward`].
pub fn prepare_blocked_target(grid: &(impl PathGrid + ?Sized), start: Cell, target: Cell, size: UnitSize, move_mask: u16) -> Option<Cell> {
    let free = first_free_target(grid, start, target, size, move_mask)?;
    Some(snap_target_outward(grid, start, free, size, move_mask))
}

/// First free probe of the blocked-target search, before the player's outward snap.
pub(crate) fn first_free_target(grid: &(impl PathGrid + ?Sized), start: Cell, target: Cell, size: UnitSize, move_mask: u16) -> Option<Cell> {
    let mut pts = [target; 3];
    let mut dirs = PREPARE_DIRS[dir_index(target, start)];
    // AUTHORED guard only (not reached on a valid grid: the first probe walks onto the start).
    let guard = 4 * ((target[0] - start[0]).abs() + (target[1] - start[1]).abs()) + 16;
    for _ in 0..guard {
        if pts[0] == start {
            return None;
        }
        let mut free = None;
        for k in 0..3 {
            if dirs[k] == DIR_NULL {
                break;
            }
            let o = DIR_OFFSET[dirs[k] as usize];
            pts[k] = [pts[k][0] + o[0], pts[k][1] + o[1]];
            if !blocked(grid, pts[k], size, move_mask) {
                free = Some(pts[k]);
                break;
            }
        }
        if let Some(t) = free {
            if t == start {
                return None;
            }
            return Some(t);
        }
        dirs[0] = PREPARE_DIRS[dir_index(pts[0], start)][0];
    }
    None
}

/// Source `PATH_FindValidTargetCoordsByMovingOrthogonally` (players only): a target closer than 5
/// sub-tiles on both axes is moved away from the start, one source snap offset per step, while the
/// pattern stays free, up to a Chebyshev distance of 5.
pub fn snap_target_outward(grid: &(impl PathGrid + ?Sized), start: Cell, target: Cell, size: UnitSize, move_mask: u16) -> Cell {
    let (dx, dy) = (target[0] - start[0], target[1] - start[1]);
    if dx.abs() >= 5 || dy.abs() >= 5 || (dx == 0 && dy == 0) {
        return target;
    }
    let (ox, oy) = (SNAP[(dy + 4) as usize][(dx + 4) as usize], SNAP[(dx + 4) as usize][(dy + 4) as usize]);
    let (mut c, mut out) = (target, target);
    let mut cheb = dx.abs().max(dy.abs());
    while cheb < 5 {
        c = [c[0] + ox, c[1] + oy];
        if blocked(grid, c, size, move_mask) {
            break;
        }
        cheb += 1;
        out = c;
    }
    out
}

/// Which source branch produced a player path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerRoute {
    /// No path: the player stands (source `PLRMODE_StartMovement` with 0 points goes neutral).
    NoPath(&'static str),
    /// `PATH_Toward` (ray, then greedy steps).
    Toward,
    /// `PATH_AStar_ComputePath` (200 nodes; closest approach when the target is not reached).
    AStar,
}

/// One player click path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerPath {
    /// Target cell after the blocked-target rule (the clicked cell when it is free).
    pub target: Cell,
    /// Waypoints after the start cell (see [`PathResult::points`]).
    pub points: Vec<Cell>,
    pub route: PlayerRoute,
    /// True when the last point is the (adjusted) target.
    pub reached: bool,
    /// Pattern tests and A* nodes spent.
    pub expanded: u32,
}

/// The player's path for a click from `from` to `click` (source path type STRAIGHT: `D2Common_10142`
/// with `PATH_Straight_Compute`, player mask `COLLIDE_MASK_PLAYER_PATH` 0x1c09, SMALL pattern):
/// 1. no path for the start cell itself or a target more than 100 sub-tiles away on an axis;
/// 2. a blocked target cell is moved by [`prepare_blocked_target`];
/// 3. Toward (73 steps); when it ends within source distance 1 of the target and moved, done;
/// 4. else, within 18 sub-tiles, A* (200 nodes, closest approach; 78 points or more give none);
/// 5. else (or when A* gave nothing) the Toward result.
pub fn player_path(grid: &(impl PathGrid + ?Sized), from: Cell, click: Cell) -> PlayerPath {
    player_path_masked(grid, from, click, PLAYER_SIZE, mask::PLAYER_PATH)
}

/// [`player_path`] with an explicit pattern and move mask.
pub fn player_path_masked(grid: &(impl PathGrid + ?Sized), from: Cell, click: Cell, size: UnitSize, move_mask: u16) -> PlayerPath {
    player_path_with_blocked_target(grid, from, click, size, move_mask, || {
        prepare_blocked_target(grid, from, click, size, move_mask)
    })
}

/// Run the player solver with the caller's target preparation for a blocked click.
pub(crate) fn player_path_with_blocked_target(
    grid: &(impl PathGrid + ?Sized), from: Cell, click: Cell, size: UnitSize, move_mask: u16,
    prepare: impl FnOnce() -> Option<Cell>,
) -> PlayerPath {
    let none = |target: Cell, why: &'static str| PlayerPath { target, points: vec![], route: PlayerRoute::NoPath(why), reached: false, expanded: 0 };
    if from == click {
        return none(click, "target is the start cell");
    }
    if (click[0] - from[0]).abs() > PATH_MAX_AXIS_DELTA || (click[1] - from[1]).abs() > PATH_MAX_AXIS_DELTA {
        return none(click, "target more than 100 sub-tiles away on an axis");
    }
    let mut target = click;
    if blocked(grid, click, size, move_mask) {
        match prepare() {
            Some(t) => target = t,
            None => return none(click, "blocked target: no free cell between target and start"),
        }
    }
    let toward = toward_path(grid, from, target, size, move_mask, PLAYER_DIST_MAX, SOURCE_TOWARD_NEAR_GROUND);
    let mut expanded = toward.expanded;
    let result = |r: PathResult, route: PlayerRoute, expanded: u32| {
        if r.points.is_empty() {
            return PlayerPath { target, points: vec![], route: PlayerRoute::NoPath("no free step"), reached: false, expanded };
        }
        let reached = r.points.last() == Some(&target);
        PlayerPath { target, points: r.points, route, reached, expanded }
    };
    if let Some(&last) = toward.points.last() {
        if source_distance(last, target) <= SOURCE_TOWARD_NEAR_GROUND && last != from {
            return result(toward, PlayerRoute::Toward, expanded);
        }
    }
    let (dx, dy) = (from[0] - target[0], from[1] - target[1]);
    if dx * dx + dy * dy <= PLAYER_ASTAR_RADIUS * PLAYER_ASTAR_RADIUS {
        let a = find_path_masked(grid, from, target, size, move_mask, SOURCE_ASTAR_NODES);
        expanded += a.expanded;
        if !a.points.is_empty() && a.points.len() < MAXPATHLEN {
            return result(a, PlayerRoute::AStar, expanded);
        }
    }
    result(toward, PlayerRoute::Toward, expanded)
}

/// Source path type 1 (`PATHTYPE_ASTAR`, e.g. `SKILLS_SrvDo103_DiabRun`) through the generic compute (`D2Common_10142`):
/// 1. no path for the start cell itself or a target more than 100 sub-tiles away on an axis;
/// 2. a blocked target cell is moved by [`prepare_blocked_target`] only when `prepare_blocked` (source path flag
///    0x1000; which units set it is UNRESOLVED), else the search runs to the blocked cell (closest approach);
/// 3. `PATH_AStar_ComputePath` alone (no Toward, no 18 sub-tile radius): 200 nodes, closest approach, a path of
///    [`MAXPATHLEN`] points or more is dropped.
/// The caller removes the target unit's footprint from `grid` itself when it wants source path flag 0x800.
pub fn astar_path(grid: &(impl PathGrid + ?Sized), from: Cell, target: Cell, size: UnitSize, move_mask: u16, prepare_blocked: bool) -> PlayerPath {
    let none = |target: Cell, why: &'static str| PlayerPath { target, points: vec![], route: PlayerRoute::NoPath(why), reached: false, expanded: 0 };
    if from == target {
        return none(target, "target is the start cell");
    }
    if (target[0] - from[0]).abs() > PATH_MAX_AXIS_DELTA || (target[1] - from[1]).abs() > PATH_MAX_AXIS_DELTA {
        return none(target, "target more than 100 sub-tiles away on an axis");
    }
    let mut goal = target;
    if prepare_blocked && blocked(grid, target, size, move_mask) {
        match prepare_blocked_target(grid, from, target, size, move_mask) {
            Some(t) => goal = t,
            None => return none(target, "blocked target: no free cell between target and start"),
        }
    }
    let a = find_path_masked(grid, from, goal, size, move_mask, SOURCE_ASTAR_NODES);
    if a.points.is_empty() || a.points.len() >= MAXPATHLEN {
        return PlayerPath { target: goal, points: vec![], route: PlayerRoute::NoPath("no A* path"), reached: false, expanded: a.expanded };
    }
    let reached = a.points.last() == Some(&goal);
    PlayerPath { target: goal, points: a.points, route: PlayerRoute::AStar, reached, expanded: a.expanded }
}

/// Off switch of the player click path (`D2R_PLAYER_PATH=0`: the earlier straight-line walk).
pub fn player_path_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_PLAYER_PATH").map(|v| v.trim() != "0").unwrap_or(true))
}

/// HOST POLICY switch (not from the source), ON by default (standing rule: a running feature ships
/// ON); `D2R_PLAYER_FAR_DETOUR=0` gives the source path alone. [`PlayerWalk`] legs
/// toward the click when the source path ends short (see [`PlayerWalk`]). Prints one console line
/// at the first use.
pub fn player_far_detour_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("D2R_PLAYER_FAR_DETOUR").map(|v| v.trim() != "0").unwrap_or(true);
        eprintln!(
            "path player far detour: {} (HOST POLICY, not from the source; D2R_PLAYER_FAR_DETOUR=0 gives the source path alone)",
            if on { "ON" } else { "OFF" }
        );
        on
    })
}

/// The play layer's walk along one [`PlayerPath`] in HD world units. AUTHORED movement: straight
/// segments through the waypoint cell centres at the caller's speed.
///
/// Step collision, SOURCE (D2MOO `Step.cpp`, the path step of a non-missile unit): each sub-tile the
/// unit enters is tested with its pattern; on a hit the unit stands at the centre of its last free
/// sub-tile and the current point index is set to the point count. The port tests the sub-tile under
/// the walker every 0.5 HD (AUTHORED sampling of the fixed-point step).
///
/// Re-plan after it, SOURCE (`D2Common_10226` -> path update helper -> `D2Common_10236` ->
/// `D2Common_10142`, path type STRAIGHT): a path without a target unit whose points are used up while
/// the unit is not on the final target cell is computed again from the unit's cell. For a server unit
/// (path flag 0x10 clear) `D2Common_10142` has replaced the path target by the path's last point, so
/// the new path goes from the stop cell to the old path's last point: after a step collision it can
/// go around (A* within 18 sub-tiles); after a walk that ended on its last point it is empty and the
/// unit stands. A re-plan that would start from the same point as the leg that collided (the
/// centre of the stop sub-tile), or more than 32 in one walk, ends the walk (AUTHORED guard: the
/// source retries every update without moving). A leg that starts off the centre of its cell and
/// collides inside it is re-planned once from the centre.
///
/// Far detour, HOST POLICY (not from the source; ON by default, `D2R_PLAYER_FAR_DETOUR=0` off): when a leg ends short of the
/// click target, the source path to the click target is planned again from there (as a repeated
/// click); when that gets no closer and the target is more than 18 sub-tiles away, one A* leg
/// (200 nodes) toward the point 18 sub-tiles along the line to the target (moved off a blocked cell
/// by the source target preparation). A leg is taken only when its planned end is closer to the
/// target than the planned end of every leg before and the walker's cell, so the walk ends.
#[derive(Clone, Debug)]
pub struct PlayerWalk {
    pub path: PlayerPath,
    pts: Vec<[f32; 2]>,
    next: usize,
    /// True when the walk ended on a step collision that the source re-plan could not continue.
    pub stopped: bool,
    /// Source re-plans taken after step collisions.
    pub replans: u32,
    /// Host-policy legs taken (repeated source paths and far detour legs).
    pub detours: u32,
    /// The click target of the walk (after the source target preparation).
    pub click_target: Cell,
    far_detour: bool,
    /// The world point the current leg started from (the walker's position when it was planned).
    leg_from: [f32; 2],
    best_d2: i64,
    /// Step test pattern and mask (the player's: SMALL, `PLAYER_PATH`).
    size: UnitSize,
    move_mask: u16,
    /// A blocked step ends the walk (no re-plan): [`PlayerWalk::astar_stop`].
    stop_on_block: bool,
}

/// Motion between two step tests of [`PlayerWalk`] (HD; a sub-tile is 2 HD).
const WALK_TEST_HD: f32 = 0.5;
/// AUTHORED guard: source re-plans after step collisions in one walk.
const MAX_REPLANS: u32 = 32;

fn d2(a: Cell, b: Cell) -> i64 {
    let (dx, dz) = ((a[0] - b[0]) as i64, (a[1] - b[1]) as i64);
    dx * dx + dz * dz
}

impl PlayerWalk {
    /// Plan from the world point `from` to the clicked world point `click` (far detour by the switch).
    pub fn plan(grid: &(impl PathGrid + ?Sized), from: [f32; 2], click: [f32; 2]) -> Self {
        Self::plan_with(grid, from, click, player_far_detour_enabled())
    }
    /// [`PlayerWalk::plan`] with the far detour host policy given explicitly.
    pub fn plan_with(grid: &(impl PathGrid + ?Sized), from: [f32; 2], click: [f32; 2], far_detour: bool) -> Self {
        let start = cell_of(from);
        let mut w = Self::along(player_path(grid, start, cell_of(click)));
        w.leg_from = from;
        w.best_d2 = d2(start, w.click_target);
        w.far_detour = far_detour;
        w
    }
    /// A walk along a given path (cell waypoints), no far detour.
    pub fn along(path: PlayerPath) -> Self {
        let pts = path.points.iter().map(|&c| centre_of(c)).collect();
        let click_target = path.target;
        let leg_from = [f32::INFINITY; 2];
        Self { path, pts, next: 0, stopped: false, replans: 0, detours: 0, click_target, far_detour: false, leg_from, best_d2: i64::MAX, size: PLAYER_SIZE, move_mask: mask::PLAYER_PATH, stop_on_block: false }
    }
    /// A walk along an [`astar_path`] for a unit of `size` with `move_mask`: a blocked step stops the unit at the centre
    /// of its last free sub-tile and ends the walk ([`PlayerWalk::stopped`]), SOURCE for a monster path without path
    /// flag 0x10 (the step test of the path step); a path with flag 0x10 re-plans instead (which units set it is
    /// UNRESOLVED). The end of the walk is the source path end (e.g. DiabRun skill flag 2).
    pub fn astar_stop(path: PlayerPath, size: UnitSize, move_mask: u16) -> Self {
        let mut w = Self::along(path);
        w.size = size;
        w.move_mask = move_mask;
        w.stop_on_block = true;
        w
    }
    fn set_leg(&mut self, from: [f32; 2], path: PlayerPath) {
        self.pts = path.points.iter().map(|&c| centre_of(c)).collect();
        self.path = path;
        self.next = 0;
        self.leg_from = from;
    }
    /// True when nothing is left to walk (no path, the last waypoint reached, or stopped).
    pub fn done(&self) -> bool {
        self.next >= self.pts.len()
    }
    /// The waypoint walked to now.
    pub fn current(&self) -> Option<[f32; 2]> {
        self.pts.get(self.next).copied()
    }
    /// Host policy: a far detour leg from `at` (see the type); true when one was set.
    fn far_leg(&mut self, grid: &(impl PathGrid + ?Sized), from: [f32; 2]) -> bool {
        let at = cell_of(from);
        let t = self.click_target;
        if !self.far_detour || at == t || d2(at, t) <= (PLAYER_ASTAR_RADIUS * PLAYER_ASTAR_RADIUS) as i64
            || (t[0] - at[0]).abs() > PATH_MAX_AXIS_DELTA || (t[1] - at[1]).abs() > PATH_MAX_AXIS_DELTA
        {
            return false;
        }
        // The leg end lies PLAYER_ASTAR_RADIUS cells along the heading to the click target; the
        // unit direction comes from the heading angle, so no root is taken (tests/no_square_root.rs).
        let (sin, cos) = ((t[1] - at[1]) as f64).atan2((t[0] - at[0]) as f64).sin_cos();
        let r = PLAYER_ASTAR_RADIUS as f64;
        let mut g = [at[0] + (r * cos).trunc() as i32, at[1] + (r * sin).trunc() as i32];
        if blocked(grid, g, PLAYER_SIZE, mask::PLAYER_PATH) {
            match prepare_blocked_target(grid, at, g, PLAYER_SIZE, mask::PLAYER_PATH) {
                Some(c) => g = c,
                None => return false,
            }
        }
        let r = find_path_masked(grid, at, g, PLAYER_SIZE, mask::PLAYER_PATH, SOURCE_ASTAR_NODES);
        let Some(&end) = r.points.last() else { return false };
        if r.points.len() >= MAXPATHLEN || d2(end, t) >= self.best_d2 {
            return false;
        }
        self.best_d2 = d2(end, t);
        self.detours += 1;
        let reached = end == g;
        self.set_leg(from, PlayerPath { target: g, points: r.points, route: PlayerRoute::AStar, reached, expanded: r.expanded });
        true
    }
    /// At the end of a leg short of the click target, host policy: the source path to the click
    /// target again from here (as a repeated click), else a far detour leg; each new leg must end
    /// closer to the target than every leg end before (so the walk ends).
    fn next_leg(&mut self, grid: &(impl PathGrid + ?Sized), from: [f32; 2]) -> bool {
        let at = cell_of(from);
        if !self.far_detour || at == self.click_target {
            return false;
        }
        self.best_d2 = self.best_d2.min(d2(at, self.click_target));
        let p = player_path(grid, at, self.click_target);
        if let Some(&e) = p.points.last().filter(|&&e| d2(e, self.click_target) < self.best_d2) {
            // The planned end becomes the bar for the next leg (strictly decreasing: the walk ends).
            self.best_d2 = d2(e, self.click_target);
            self.set_leg(from, p);
            self.detours += 1;
            return true;
        }
        self.far_leg(grid, from)
    }
    /// Move `step` HD from `pos` along the remaining waypoints (several in one call when they are
    /// short); `None` when nothing is left. See the type for the step collision and the re-plans.
    pub fn step(&mut self, grid: &(impl PathGrid + ?Sized), pos: [f32; 2], step: f32) -> Option<[f32; 2]> {
        let (mut p, mut left) = (pos, step.max(0.0));
        let mut moved = false;
        if self.done() && !self.stopped && !self.next_leg(grid, pos) {
            return None;
        }
        while let Some(t) = self.current() {
            if left <= 0.0 {
                break;
            }
            // As in Chaser::next_step: the step direction is the heading angle, and the length to the
            // waypoint is the projection of (dx, dz) on its own unit direction, so no root is taken.
            let (dx, dz) = (t[0] - p[0], t[1] - p[1]);
            let (sin, cos) = if dx * dx + dz * dz < 1e-12 { (0.0, 0.0) } else { dz.atan2(dx).sin_cos() };
            let l = (dx * cos + dz * sin).max(0.0);
            let h = l.min(left).min(WALK_TEST_HD);
            let q = if l <= h { t } else { [p[0] + cos * h, p[1] + sin * h] };
            let (cp, cq) = (cell_of(p), cell_of(q));
            if cq != cp && blocked(grid, cq, self.size, self.move_mask) {
                if self.stop_on_block {
                    let c = centre_of(cp);
                    self.stopped = true;
                    self.next = self.pts.len();
                    return (c != pos || moved).then_some(c);
                }
                // SOURCE step collision, then the SOURCE re-plan to the old path's last point.
                // The unit stands at the centre of its last free sub-tile, and the re-plan starts there.
                // The guard compares that point with the point the leg started from, not the cells: a
                // leg that starts off the centre of its cell and collides inside it is re-planned from
                // the centre, as in the source (collide report 2026-11-21 part B, leg 3, seed 3129).
                let c = centre_of(cp);
                let last = self.path.points.last().copied().unwrap_or(cp);
                let again = player_path(grid, cp, last);
                if c != self.leg_from && self.replans < MAX_REPLANS && !again.points.is_empty() {
                    self.replans += 1;
                    self.set_leg(c, again);
                } else if !self.next_leg(grid, c) {
                    self.stopped = true;
                    self.next = self.pts.len();
                }
                return (c != pos || moved).then_some(c);
            }
            p = q;
            left -= h;
            moved = true;
            if l <= h {
                self.next += 1;
                if self.done() && !self.next_leg(grid, p) {
                    break;
                }
            }
        }
        moved.then_some(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Test grid from ASCII rows (z = row, x = column): `#` wall (bit 0x1), `.` open.
    struct Ascii {
        w: i32,
        h: i32,
        cells: Vec<u16>,
    }

    impl Ascii {
        fn new(rows: &[&str]) -> Self {
            let h = rows.len() as i32;
            let w = rows[0].len() as i32;
            let cells = rows.iter().flat_map(|r| r.bytes().map(|b| if b == b'#' { mask::WALL } else { 0 })).collect();
            Self { w, h, cells }
        }
        fn open(w: i32, h: i32) -> Self {
            Self { w, h, cells: vec![0; (w * h) as usize] }
        }
        fn wall(&mut self, c: Cell) {
            self.cells[(c[1] * self.w + c[0]) as usize] = mask::WALL;
        }
    }

    impl PathGrid for Ascii {
        fn mask(&self, c: Cell) -> u16 {
            if c[0] < 0 || c[1] < 0 || c[0] >= self.w || c[1] >= self.h {
                return mask::BLANK | mask::WALL;
            }
            self.cells[(c[1] * self.w + c[0]) as usize]
        }
    }

    /// Path type 1: A* alone (also beyond the 18 sub-tile radius of the STRAIGHT type), the 100 axis limit, the
    /// optional blocked-target rule and the closest approach.
    #[test]
    fn astar_path_type_one() {
        let mut g = Ascii::open(60, 30);
        for z in 0..8 {
            g.wall([30, z]);
        }
        let p = astar_path(&g, [25, 3], [35, 3], UnitSize::Small, mask::MONSTER_PATH, false);
        assert_eq!(p.route, PlayerRoute::AStar);
        assert!(p.reached, "{p:?}");
        assert!(p.points.iter().any(|c| c[1] >= 8), "around the wall end: {p:?}");
        assert_walkable_runs(&g, [25, 3], &p.points, UnitSize::Small);
        assert!(matches!(astar_path(&g, [5, 5], [5, 5], UnitSize::Small, mask::MONSTER_PATH, false).route, PlayerRoute::NoPath(_)));
        assert!(matches!(astar_path(&g, [0, 0], [101, 0], UnitSize::Small, mask::MONSTER_PATH, false).route, PlayerRoute::NoPath(_)));
        // A blocked target: without the rule the search ends next to it (closest approach); with it the target moves.
        let q = astar_path(&g, [27, 3], [30, 3], UnitSize::Small, mask::MONSTER_PATH, false);
        assert!(!q.reached && q.target == [30, 3] && !q.points.is_empty(), "{q:?}");
        let r = astar_path(&g, [27, 3], [30, 3], UnitSize::Small, mask::MONSTER_PATH, true);
        assert!(r.target != [30, 3] && !blocked(&g, r.target, UnitSize::Small, mask::MONSTER_PATH), "{r:?}");
        // The walk along it ends at the path end; a wall dropped onto the route stops it (no re-plan).
        let mut w = PlayerWalk::astar_stop(p.clone(), UnitSize::Small, mask::MONSTER_PATH);
        let mut pos = centre_of([25, 3]);
        let mut visited = vec![];
        for _ in 0..2000 {
            match w.step(&g, pos, 0.4) {
                Some(q) => {
                    pos = q;
                    visited.push(cell_of(q));
                }
                None => break,
            }
        }
        assert!(w.done() && !w.stopped && cell_of(pos) == [35, 3], "{pos:?}");
        // Wall off a cell the first walk passed (after the wall end), then walk again: it stops there.
        let mut g2 = Ascii::open(60, 30);
        for z in 0..8 {
            g2.wall([30, z]);
        }
        let mid = visited[visited.len() * 2 / 3];
        for dz in -1..=1 {
            for dx in -1..=1 {
                g2.wall([mid[0] + dx, mid[1] + dz]);
            }
        }
        let mut w = PlayerWalk::astar_stop(p, UnitSize::Small, mask::MONSTER_PATH);
        let mut pos = centre_of([25, 3]);
        for _ in 0..2000 {
            match w.step(&g2, pos, 0.4) {
                Some(q) => pos = q,
                None => break,
            }
        }
        assert!(w.done() && w.stopped && w.replans == 0, "{pos:?}");
        assert!(cell_of(pos) != [35, 3] && !blocked(&g2, cell_of(pos), UnitSize::Small, mask::MONSTER_PATH), "{pos:?}");
    }

    /// Every straight 8-direction run between consecutive points (A* waypoints) is walkable.
    fn assert_walkable_runs(g: &Ascii, from: Cell, pts: &[Cell], size: UnitSize) {
        let mut c = from;
        for &p in pts {
            let (dx, dz) = (p[0] - c[0], p[1] - c[1]);
            assert!(dx == 0 || dz == 0 || dx.abs() == dz.abs(), "run {c:?} -> {p:?} is not an 8-direction line");
            let n = dx.abs().max(dz.abs());
            for i in 1..=n {
                let q = [c[0] + dx.signum() * i, c[1] + dz.signum() * i];
                assert!(walkable(g, q, size), "cell {q:?} on run {c:?} -> {p:?} is blocked");
            }
            c = p;
        }
    }

    #[test]
    fn dir_index_main_directions() {
        // Main test direction of the source table for the 8 compass vectors.
        let main = |d: Cell| TOWARD_DIRS[dir_index([0, 0], d)][0];
        assert_eq!(main([10, 0]), 0);
        assert_eq!(main([10, 10]), 1);
        assert_eq!(main([0, 10]), 2);
        assert_eq!(main([-10, 10]), 3);
        assert_eq!(main([-10, 0]), 4);
        assert_eq!(main([-10, -10]), 5);
        assert_eq!(main([0, -10]), 6);
        assert_eq!(main([10, -10]), 7);
    }

    #[test]
    fn source_distance_table_and_far() {
        assert_eq!(source_distance([0, 0], [0, 0]), 0);
        assert_eq!(source_distance([0, 0], [3, 0]), 1);
        assert_eq!(source_distance([0, 0], [10, 2]), 22);
    }

    #[test]
    fn ray_free_and_blocked() {
        let mut g = Ascii::open(20, 20);
        assert_eq!(ray_trace(&g, [2, 2], [15, 7], UnitSize::Small, mask::MONSTER_PATH), (true, [15, 7]));
        for z in 0..20 {
            g.wall([10, z]);
        }
        let (clear, stop) = ray_trace(&g, [2, 5], [15, 5], UnitSize::Small, mask::MONSTER_PATH);
        assert!(!clear);
        assert_eq!(stop, [8, 5], "SMALL pattern stops with its +x arm one cell before the wall");
    }

    #[test]
    fn toward_straight_and_convex_obstacle() {
        let g = Ascii::new(&[
            "....................",
            "....................",
            "....................",
            "..........#.........",
            "..........#.........",
            "....................",
            "....................",
            "....................",
            "....................",
        ]);
        let open = toward_path(&g, [1, 4], [5, 4], UnitSize::Point, mask::MONSTER_PATH, 14, 1);
        assert_eq!(open.points, vec![[5, 4]]);
        assert!(open.reached);
        // A short wall (2 cells) in front: the source test directions (main, then the two
        // neighbours) step diagonally past its end. A flat 3-cell wall would stop it (no test
        // direction is perpendicular).
        let r = toward_path(&g, [2, 4], [18, 4], UnitSize::None, mask::MONSTER_PATH, 14, 1);
        assert!(!r.points.is_empty(), "{r:?}");
        let end = *r.points.last().unwrap();
        assert!(end[0] > 10, "Toward passes the wall end: {r:?}");
    }

    #[test]
    fn toward_stops_in_concave_pocket_astar_does_not() {
        // A U-shaped pocket open to the left, goal behind it on the right.
        let g = Ascii::new(&[
            "..........................",
            "..........................",
            "..........................",
            "..........................",
            "......###########.........",
            "................#.........",
            "................#.........",
            "................#.........",
            "................#.........",
            "................#.........",
            "......###########.........",
            "..........................",
            "..........................",
            "..........................",
            "..........................",
        ]);
        let (from, goal) = ([10, 7], [22, 7]);
        let t = toward_path(&g, from, goal, UnitSize::Point, mask::MONSTER_PATH, 14, 1);
        assert!(!t.reached, "the source Toward has no search: {t:?}");
        let a = find_path(&g, from, goal, UnitSize::Point, 2000);
        assert!(a.reached, "{a:?}");
        assert_walkable_runs(&g, from, &a.points, UnitSize::Point);
    }

    #[test]
    fn astar_around_wall() {
        let mut g = Ascii::open(40, 30);
        for z in 0..25 {
            g.wall([20, z]);
        }
        let (from, goal) = ([5, 5], [35, 5]);
        let r = find_path(&g, from, goal, UnitSize::Small, 3000);
        assert!(r.reached, "{r:?}");
        assert_eq!(*r.points.last().unwrap(), goal);
        assert_walkable_runs(&g, from, &r.points, UnitSize::Small);
        assert!(r.points.iter().any(|p| p[1] >= 26), "goes below the wall end: {:?}", r.points);
    }

    #[test]
    fn door_gap_of_the_unit_size() {
        // A wall at x = 10 with a gap at z = 9..=11 (3 cells) and a second wall with a 2-cell gap.
        let build = |gap: &[i32]| {
            let mut g = Ascii::open(21, 21);
            for z in 0..21 {
                if !gap.contains(&z) {
                    g.wall([10, z]);
                }
            }
            g
        };
        let (from, goal) = ([3, 10], [17, 10]);
        let three = build(&[9, 10, 11]);
        for size in [UnitSize::None, UnitSize::Small, UnitSize::Big] {
            let r = find_path(&three, from, goal, size, 2000);
            assert!(r.reached, "{size:?} fits a 3-cell gap: {r:?}");
            assert_walkable_runs(&three, from, &r.points, size);
        }
        // SMALL (plus) and BIG (3x3) patterns are 3 cells wide: a 2-cell gap blocks them.
        let two = build(&[10, 11]);
        assert!(find_path(&two, from, goal, UnitSize::None, 2000).reached);
        for size in [UnitSize::Small, UnitSize::Big] {
            let r = find_path(&two, from, goal, size, 2000);
            assert!(!r.reached, "{size:?} does not fit a 2-cell gap: {r:?}");
            assert!(r.expanded <= 2000);
        }
    }

    #[test]
    fn unreachable_goal_returns_within_budget_with_closest_approach() {
        let mut g = Ascii::open(60, 60);
        // Goal enclosed in a box.
        for i in 40..=50 {
            g.wall([i, 40]);
            g.wall([i, 50]);
            g.wall([40, i]);
            g.wall([50, i]);
        }
        let (from, goal) = ([5, 5], [45, 45]);
        for budget in [200, 1000, 5000] {
            let r = find_path(&g, from, goal, UnitSize::Small, budget);
            assert!(!r.reached);
            assert!(r.expanded <= budget, "budget {budget}: {}", r.expanded);
            assert!(!r.points.is_empty(), "closest approach");
        }
        // With room for the whole open area the closest approach touches the box.
        let r = find_path(&g, from, goal, UnitSize::Small, 5000);
        let end = *r.points.last().unwrap();
        assert!(heuristic(end, goal) <= heuristic([38, 38], goal), "end {end:?}");
    }

    #[test]
    fn no_corner_cutting_through_blocked_diagonal() {
        // Two walls touching only at a corner: (5,4) and (4,5). The diagonal (4,4) -> (5,5) squeezes
        // between them.
        let mut g = Ascii::open(10, 10);
        g.wall([5, 4]);
        g.wall([4, 5]);
        for size in [UnitSize::Point, UnitSize::Small, UnitSize::Big] {
            let r = find_path(&g, [1, 1], [8, 8], size, 2000);
            assert!(r.reached, "{size:?}: {r:?}");
            let mut c = [1, 1];
            for &p in &r.points {
                let n = (p[0] - c[0]).abs().max((p[1] - c[1]).abs());
                for i in 1..=n {
                    let q = [c[0] + (p[0] - c[0]).signum() * i, c[1] + (p[1] - c[1]).signum() * i];
                    let prev = [q[0] - (p[0] - c[0]).signum(), q[1] - (p[1] - c[1]).signum()];
                    let diag = q[0] != prev[0] && q[1] != prev[1];
                    if diag {
                        assert!(g.mask([q[0], prev[1]]) == 0 && g.mask([prev[0], q[1]]) == 0, "{size:?} cuts the corner {prev:?} -> {q:?}");
                    }
                }
                c = p;
            }
        }
    }

    #[test]
    fn deterministic() {
        let mut g = Ascii::open(50, 50);
        for z in 5..45 {
            g.wall([25, z]);
        }
        for x in 10..25 {
            g.wall([x, 20]);
        }
        let a = find_path(&g, [3, 30], [45, 30], UnitSize::Small, 3000);
        let b = find_path(&g, [3, 30], [45, 30], UnitSize::Small, 3000);
        assert_eq!(a, b);
        assert!(a.reached);
    }

    #[test]
    fn chaser_walks_around_wall_to_goal() {
        let mut g = Ascii::open(40, 30);
        for z in 0..25 {
            g.wall([20, z]);
        }
        let mut ch = Chaser::new(UnitSize::Small);
        ch.arrive_hd = 2.0;
        let mut pos = centre_of([5, 5]);
        let goal = centre_of([35, 5]);
        let mut arrived = false;
        for _ in 0..2000 {
            let mut b = FrameBudget::default();
            let s = ch.next_step(&g, pos, goal, 12.0, 1.0 / 60.0, &mut b);
            assert!(walkable(&g, cell_of(s.pos), UnitSize::Small), "stepped into {:?}", cell_of(s.pos));
            pos = s.pos;
            if s.arrived {
                arrived = true;
                break;
            }
        }
        assert!(arrived, "stuck at {pos:?}");
    }

    #[test]
    fn source_toward_policy_gets_stuck_in_pocket() {
        let g = Ascii::new(&[
            "..........................",
            "..........................",
            "..........................",
            "......###########.........",
            "................#.........",
            "................#.........",
            "................#.........",
            "......###########.........",
            "..........................",
            "..........................",
            "..........................",
        ]);
        let mut ch = Chaser::new(UnitSize::Point);
        ch.policy = PathPolicy::SourceToward;
        let mut pos = centre_of([10, 5]);
        let goal = centre_of([22, 5]);
        for _ in 0..600 {
            let s = ch.next_step(&g, pos, goal, 12.0, 1.0 / 60.0, &mut FrameBudget::default());
            pos = s.pos;
        }
        assert!(cell_of(pos)[0] < 16, "source Toward cannot leave the pocket: {pos:?}");
        let mut ch = Chaser::new(UnitSize::Point);
        let mut pos = centre_of([10, 5]);
        for _ in 0..1200 {
            let s = ch.next_step(&g, pos, goal, 12.0, 1.0 / 60.0, &mut FrameBudget::default());
            pos = s.pos;
            if s.arrived {
                break;
            }
        }
        assert_eq!(cell_of(pos), [22, 5], "TowardThenAStar leaves the pocket");
    }

    #[test]
    fn frame_budget_bounds_cost() {
        // 40 chasers behind a wall; one shared frame budget.
        let mut g = Ascii::open(80, 60);
        for z in 0..55 {
            g.wall([40, z]);
        }
        let mut chasers: Vec<(Chaser, [f32; 2])> = (0..40)
            .map(|i| {
                let mut c = Chaser::new(UnitSize::Small);
                c.stagger(i);
                (c, centre_of([5 + (i as i32 % 10) * 3, 5 + (i as i32 / 10) * 4]))
            })
            .collect();
        let goal = centre_of([70, 10]);
        let per_frame = FrameBudget::DEFAULT_NODES;
        for _ in 0..30 {
            let mut b = FrameBudget::new(per_frame);
            for (c, p) in &mut chasers {
                let s = c.next_step(&g, *p, goal, 12.0, 1.0 / 60.0, &mut b);
                *p = s.pos;
            }
            assert!(b.nodes_left <= per_frame);
        }
        // Spent never exceeds the refill: each search checks the budget before it runs; within a
        // frame searches that do not fit are deferred, so some chasers had a path after 30 frames.
        let with_path = chasers.iter().filter(|(c, _)| !c.waypoints().is_empty()).count();
        assert!(with_path >= 8, "{with_path} of 40 have a path");
    }

    #[test]
    fn occupancy_blocks_other_units() {
        let g = Ascii::open(20, 20);
        let mut occ = Occupancy::default();
        occ.add_unit([10, 10], UnitSize::Small, mask::MONSTER);
        let view = WithUnits { base: &g, units: &occ, ignore: None };
        let m = mask::MONSTER_PATH | mask::MONSTER;
        assert!(blocked(&view, [11, 10], UnitSize::Small, m));
        let me = WithUnits { base: &g, units: &occ, ignore: Some(([10, 10], UnitSize::Small)) };
        assert!(!blocked(&me, [11, 10], UnitSize::Small, m));
        // The source monster move mask has no MONSTER bit: footprints alone do not block.
        assert!(!blocked(&view, [11, 10], UnitSize::Small, mask::MONSTER_PATH));
    }
}

#[cfg(test)]
mod player_tests {
    //! path order 2: the player click path (source STRAIGHT) on small grid fixtures.
    use super::*;

    struct G {
        w: i32,
        h: i32,
        cells: Vec<u16>,
    }
    impl G {
        fn open(w: i32, h: i32) -> Self {
            Self { w, h, cells: vec![0; (w * h) as usize] }
        }
        fn set(&mut self, c: Cell, bits: u16) {
            self.cells[(c[1] * self.w + c[0]) as usize] = bits;
        }
        /// A wall along x = `x` for z in `z0..z1`, with `bits`.
        fn wall_x(&mut self, x: i32, z0: i32, z1: i32, bits: u16) {
            for z in z0..z1 {
                self.set([x, z], bits);
            }
        }
    }
    impl PathGrid for G {
        fn mask(&self, c: Cell) -> u16 {
            if c[0] < 0 || c[1] < 0 || c[0] >= self.w || c[1] >= self.h {
                return mask::BLANK | mask::WALL;
            }
            self.cells[(c[1] * self.w + c[0]) as usize]
        }
    }
    fn free(g: &G, c: Cell) -> bool {
        !blocked(g, c, PLAYER_SIZE, mask::PLAYER_PATH)
    }
    /// Every segment of the path is free for the player pattern: 8-direction runs cell by cell,
    /// any other segment (a Toward ray) by the source ray test.
    fn assert_free_path(g: &G, from: Cell, p: &PlayerPath) {
        let mut c = from;
        for &q in &p.points {
            let (dx, dz) = (q[0] - c[0], q[1] - c[1]);
            if dx == 0 || dz == 0 || dx.abs() == dz.abs() {
                for i in 1..=dx.abs().max(dz.abs()) {
                    let r = [c[0] + dx.signum() * i, c[1] + dz.signum() * i];
                    assert!(free(g, r), "cell {r:?} on {c:?} -> {q:?} is blocked ({:?})", p.route);
                }
            } else {
                assert!(ray_trace(g, c, q, PLAYER_SIZE, mask::PLAYER_PATH).0, "ray {c:?} -> {q:?} is blocked");
            }
            c = q;
        }
    }

    #[test]
    fn open_ground_is_one_straight_toward_segment() {
        let g = G::open(64, 64);
        let p = player_path(&g, [10, 10], [30, 22]);
        assert_eq!((p.route, p.reached, p.points.clone()), (PlayerRoute::Toward, true, vec![[30, 22]]));
    }

    #[test]
    fn short_click_behind_a_wall_goes_around_by_astar() {
        // Wall x = 20, z 4..16; the player at (16, 10) clicks (24, 10): 8 apart, the straight line hits.
        let mut g = G::open(64, 64);
        g.wall_x(20, 4, 16, mask::WALL);
        let (from, to) = ([16, 10], [24, 10]);
        assert!(!ray_trace(&g, from, to, PLAYER_SIZE, mask::PLAYER_PATH).0);
        let p = player_path(&g, from, to);
        assert_eq!(p.route, PlayerRoute::AStar);
        assert!(p.reached, "{p:?}");
        assert_free_path(&g, from, &p);
    }

    #[test]
    fn source_astar_node_storage_limits_the_detour() {
        // The same click with a wall z 0..40: the way around is ~70 cells, more than the 200 source
        // nodes reach; A* gives its best node (closest approach), the target is not reached.
        let mut g = G::open(64, 64);
        g.wall_x(20, 0, 40, mask::WALL);
        let (from, to) = ([16, 10], [24, 10]);
        let p = player_path(&g, from, to);
        assert!(!p.reached, "{p:?}");
        assert_free_path(&g, from, &p);
    }

    #[test]
    fn long_click_behind_a_wall_is_toward_only() {
        // 30 cells apart (> 18): no A*, the Toward steps slide along the wall and stop short.
        let mut g = G::open(96, 96);
        g.wall_x(40, 0, 80, mask::WALL);
        let (from, to) = ([25, 40], [55, 40]);
        let p = player_path(&g, from, to);
        assert_eq!(p.route, PlayerRoute::Toward);
        assert!(!p.reached);
        assert_free_path(&g, from, &p);
    }

    #[test]
    fn target_more_than_100_cells_away_gives_no_path() {
        let g = G::open(300, 300);
        assert!(matches!(player_path(&g, [10, 10], [111, 10]).route, PlayerRoute::NoPath(_)));
        assert_eq!(player_path(&g, [10, 10], [110, 10]).route, PlayerRoute::Toward);
        assert!(matches!(player_path(&g, [10, 10], [10, 10]).route, PlayerRoute::NoPath(_)));
    }

    #[test]
    fn click_into_a_wall_walks_to_the_free_cell_before_it() {
        // A thick wall x 30..40; a click at its middle moves toward the start onto free ground.
        let mut g = G::open(80, 80);
        for x in 30..40 {
            g.wall_x(x, 0, 80, mask::WALL);
        }
        let (from, click) = ([20, 40], [35, 40]);
        let p = player_path(&g, from, click);
        assert_ne!(p.target, click);
        assert!(free(&g, p.target), "{p:?}");
        assert!(p.target[0] < 30, "{p:?}");
        assert!(p.reached);
        assert_free_path(&g, from, &p);
        // The probe toward the start finds no free cell before the start: no path.
        let mut g2 = G::open(40, 40);
        for x in 11..20 {
            g2.wall_x(x, 0, 40, mask::WALL);
        }
        let q = player_path(&g2, [9, 20], [12, 20]);
        assert!(matches!(q.route, PlayerRoute::NoPath(_)), "{q:?}");
    }

    #[test]
    fn snap_pushes_a_near_target_outward_up_to_chebyshev_5() {
        let g = G::open(40, 40);
        assert_eq!(snap_target_outward(&g, [20, 20], [22, 20], PLAYER_SIZE, mask::PLAYER_PATH), [25, 20]);
        assert_eq!(snap_target_outward(&g, [20, 20], [20, 17], PLAYER_SIZE, mask::PLAYER_PATH), [20, 15]);
        assert_eq!(snap_target_outward(&g, [20, 20], [26, 20], PLAYER_SIZE, mask::PLAYER_PATH), [26, 20]);
    }

    /// A gate: a wall x = 20 with an opening at z 18..23 (5 cells, wide enough for the SMALL pattern).
    fn gate(bits_in_gap: u16) -> G {
        let mut g = G::open(64, 64);
        g.wall_x(20, 0, 18, mask::WALL);
        g.wall_x(20, 23, 64, mask::WALL);
        g.wall_x(20, 18, 23, bits_in_gap);
        g
    }

    #[test]
    fn standing_before_a_gate_and_clicking_the_other_side_goes_through_it() {
        let g = gate(0);
        // Before the wall, beside the opening; the click is on the opposite side.
        let (from, to) = ([17, 27], [24, 28]);
        assert!(!ray_trace(&g, from, to, PLAYER_SIZE, mask::PLAYER_PATH).0);
        let p = player_path(&g, from, to);
        assert_eq!(p.route, PlayerRoute::AStar);
        assert!(p.reached, "{p:?}");
        assert_free_path(&g, from, &p);
    }

    #[test]
    fn a_closed_door_in_the_gate_blocks_the_player_path() {
        // The door bit 0x0800 and the object bit 0x0400 are in COLLIDE_MASK_PLAYER_PATH: no way
        // through; A* gives the closest approach and the player stops on its own side.
        for bits in [mask::DOOR, mask::OBJECT] {
            let g = gate(bits);
            let (from, to) = ([17, 27], [24, 28]);
            let p = player_path(&g, from, to);
            assert!(!p.reached, "{bits:#x}: {p:?}");
            assert!(p.points.iter().all(|q| q[0] < 20), "{bits:#x}: {p:?}");
            assert_free_path(&g, from, &p);
        }
    }

    /// Walk a planned click as the play layer does; returns (end position, stopped).
    fn walk_out(g: &G, from: Cell, to: Cell) -> ([f32; 2], PlayerWalk) {
        walk_out_with(g, from, to, false)
    }
    /// [`walk_out`] with the far detour host policy on or off.
    fn walk_out_with(g: &G, from: Cell, to: Cell, far: bool) -> ([f32; 2], PlayerWalk) {
        let w = PlayerWalk::plan_with(g, centre_of(from), centre_of(to), far);
        drive(g, w, centre_of(from))
    }
    /// Step a walk at 0.4 HD per frame until it is done; the walker never stands in a blocked cell.
    fn drive(g: &G, mut w: PlayerWalk, mut pos: [f32; 2]) -> ([f32; 2], PlayerWalk) {
        for _ in 0..20_000 {
            match w.step(g, pos, 0.4) {
                Some(q) => pos = q,
                None if w.done() => return (pos, w),
                None => {}
            }
            assert!(free(g, cell_of(pos)), "walked into {:?}", cell_of(pos));
        }
        panic!("walk did not end: {w:?}");
    }

    /// A square obstacle (rock, tree) of side `side` sub-tiles on the line z = 32, shifted by `off`;
    /// the click runs `len` sub-tiles along the line across it.
    const ROCK_X: i32 = 40;
    fn rock(side: i32, off: i32, len: i32) -> (G, Cell, Cell) {
        let mut g = G::open(128, 64);
        let (x0, z0) = (ROCK_X, 32 - side / 2 + off);
        for x in x0..x0 + side {
            g.wall_x(x, z0, z0 + side, mask::WALL);
        }
        let (from, to) = ([x0 - len / 2, 32], [x0 + side + len / 2, 32]);
        assert!(!ray_trace(&g, from, to, PLAYER_SIZE, mask::PLAYER_PATH).0);
        (g, from, to)
    }

    #[test]
    fn short_click_past_a_rock_or_tree_is_walked_around() {
        // User statement 2026-11-21 04:45: "rocks or trees. ingame walks around them". Clicks within
        // the source A* radius (18): sides 1..=4, head-on and off-centre, the walk passes the obstacle
        // and arrives at the target or within source distance 1 of it (the source accepts a Toward
        // end that near, PATH_Straight_Compute).
        for side in 1..=4 {
            for off in [0, 1] {
                let (g, from, to) = rock(side, off, 12);
                let (pos, w) = walk_out(&g, from, to);
                assert!(!w.stopped && source_distance(cell_of(pos), to) <= SOURCE_TOWARD_NEAR_GROUND, "side {side} off {off}: {:?} end {:?} {:?}", w.path.route, cell_of(pos), w.path.points);
            }
        }
    }

    #[test]
    fn long_click_head_on_at_a_rock_stops_on_the_source_toward() {
        // SOURCE result, in conflict with the user statement above (UNRESOLVED, wiki Unit pathing):
        // beyond 18 sub-tiles PATH_Straight_Compute has Toward only; its greedy step from the rock face
        // tests the three Toward directions (here +x, +x-z, -z), all blocked by the rock's
        // pattern, and the path ends at the face. Kept as ported until the client rule is known.
        for (side, off) in [(1, 0), (2, 0), (3, 0), (4, 0), (4, 1)] {
            let (g, from, to) = rock(side, off, 40);
            let p = player_path(&g, from, to);
            assert_eq!(p.route, PlayerRoute::Toward);
            let (pos, w) = walk_out(&g, from, to);
            assert!(!w.stopped && cell_of(pos)[0] < ROCK_X, "side {side} off {off}: end {:?} {:?}", cell_of(pos), p.points);
        }
        // Off-centre by one with side 1 the greedy step slides past and arrives.
        let (g, from, to) = rock(1, 1, 40);
        let (pos, _) = walk_out(&g, from, to);
        assert!(source_distance(cell_of(pos), to) <= SOURCE_TOWARD_NEAR_GROUND, "{pos:?}");
    }

    #[test]
    fn far_detour_host_policy_is_on_by_default() {
        // Ships ON; only `D2R_PLAYER_FAR_DETOUR=0` turns it off.
        if std::env::var("D2R_PLAYER_FAR_DETOUR").is_err() {
            assert!(player_far_detour_enabled());
            let (g, from, to) = rock(2, 0, 40);
            let mut w = PlayerWalk::plan(&g, centre_of(from), centre_of(to));
            let mut pos = centre_of(from);
            for _ in 0..20_000 {
                match w.step(&g, pos, 0.4) {
                    Some(q) => pos = q,
                    None if w.done() => break,
                    None => {}
                }
            }
            assert!(source_distance(cell_of(pos), to) <= SOURCE_TOWARD_NEAR_GROUND, "default walk stuck at {pos:?}");
        }
    }

    #[test]
    fn step_collision_replans_to_the_old_path_end() {
        // SOURCE (Step.cpp, then D2Common_10226 -> path update helper -> D2Common_10236 -> D2Common_10142):
        // a hand-made walk whose single run crosses a wall cell stops before it, then the path from
        // the stop cell to the old last point goes around (A*, within 18 sub-tiles).
        let mut g = G::open(40, 40);
        g.set([15, 10], mask::WALL);
        let path = PlayerPath { target: [20, 10], points: vec![[20, 10]], route: PlayerRoute::Toward, reached: true, expanded: 0 };
        let (pos, w) = drive(&g, PlayerWalk::along(path.clone()), centre_of([10, 10]));
        assert!(!w.stopped && w.replans == 1, "{w:?}");
        assert_eq!(pos, centre_of([20, 10]));
        // A wall line with no way around within the node storage: the re-plan gives the A* closest
        // approach, the walker stands on its own side and the walk ends.
        let mut g = G::open(40, 40);
        g.wall_x(15, 0, 40, mask::WALL);
        let (pos, w) = drive(&g, PlayerWalk::along(path), centre_of([10, 10]));
        assert!(w.done());
        assert_eq!(pos, centre_of(cell_of(pos)), "stands on a sub-tile centre: {pos:?}");
        assert!(cell_of(pos)[0] < 15, "{pos:?} {w:?}");
    }

    #[test]
    fn far_detour_host_policy_passes_rocks_head_on() {
        // HOST POLICY (not from the source, default ON, D2R_PLAYER_FAR_DETOUR=0 off): the far clicks that stop at
        // the rock face on the source path (test above) arrive, for sides 1..=4, head-on and
        // off-centre, 40 and 60 sub-tiles long. With the policy off they stand at the face.
        for side in 1..=4 {
            for off in [0, 1] {
                for len in [40, 60] {
                    let (g, from, to) = rock(side, off, len);
                    let (pos, w) = walk_out_with(&g, from, to, true);
                    assert!(source_distance(cell_of(pos), to) <= SOURCE_TOWARD_NEAR_GROUND, "side {side} off {off} len {len}: end {:?} {w:?}", cell_of(pos));
                    let (off_pos, _) = walk_out_with(&g, from, to, false);
                    if off == 0 {
                        assert!(cell_of(off_pos)[0] < ROCK_X, "policy off: side {side} len {len} passed the rock at {off_pos:?}");
                    }
                }
            }
        }
        // A wall too long for the 200 A* nodes: the policy takes no leg that does not get closer, the
        // walk ends (no endless detours).
        let mut g = G::open(96, 96);
        g.wall_x(40, 0, 96, mask::WALL);
        let (pos, w) = walk_out_with(&g, [20, 48], [70, 48], true);
        assert!(cell_of(pos)[0] < 40 && w.done(), "{pos:?} {w:?}");
    }

    #[test]
    fn player_walk_follows_the_waypoints_at_the_given_speed() {
        let g = gate(0);
        let (from, to) = ([17, 27], [24, 28]);
        let mut w = PlayerWalk::plan(&g, centre_of(from), centre_of(to));
        assert_eq!(w.path.route, PlayerRoute::AStar);
        let mut pos = centre_of(from);
        let mut n = 0;
        while let Some(p) = w.step(&g, pos, 0.5) {
            let d2 = (p[0] - pos[0]).powi(2) + (p[1] - pos[1]).powi(2);
            assert!(d2 <= (0.5f32 + 1e-4).powi(2), "{d2}");
            pos = p;
            n += 1;
            assert!(n < 10_000);
        }
        assert!(w.done() && !w.stopped);
        assert_eq!(pos, centre_of(to));
        let none = PlayerWalk::plan(&g, centre_of(from), centre_of(from));
        assert!(none.done() && matches!(none.path.route, PlayerRoute::NoPath(_)));
    }

    /// collide report 2026-11-21 part B, leg 3 (seed 3129, the drawn stone wall at HD [747, 436]): the
    /// local grid (x 358..=397, z 189..=223 shifted to 0), the same start point off the centre of its cell
    /// in the pocket under the wall, the same click beyond it (33 sub-tiles away: Toward has no free step,
    /// no A*). The far detour leg's first diagonal from the off-centre point samples the corner cell and
    /// collides inside the start cell. Before: no re-plan (the guard compared cells), the walk stopped
    /// after 1 step. After: the SOURCE re-plan from the centre of the stop sub-tile, and the walk arrives.
    #[test]
    fn a_leg_that_collides_inside_its_off_centre_start_cell_is_re_planned_from_the_centre() {
        let rows: &[&str] = &[
            "........................................",
            "........................................",
            ".............#..........................",
            ".............#..........................",
            "........................................",
            "........................................",
            "........................................",
            ".................................#......",
            ".................................#......",
            "........................................",
            "........................................",
            "........................................",
            "........................................",
            "........................................",
            "........................................",
            "........................................",
            "........................................",
            "........................................",
            "........................................",
            "........................................",
            "........................................",
            ".................##.....................",
            ".................##.....................",
            ".................##.....................",
            ".................##.....................",
            ".................##.....................",
            ".............###########################",
            ".............###########################",
            ".................#######################",
            ".................#######################",
            ".................#######################",
            ".................#######################",
            ".................#######################",
            ".................#######################",
            ".................#######################",
        ];
        let mut g = G::open(rows[0].len() as i32, rows.len() as i32);
        for (z, r) in rows.iter().enumerate() {
            for (x, b) in r.bytes().enumerate() {
                if b == b'#' {
                    g.set([x as i32, z as i32], mask::WALL);
                }
            }
        }
        let (from, click) = ([25.52496, 56.1857], [70.7114, 8.70724]);
        assert_eq!((cell_of(from), cell_of(click)), ([12, 28], [35, 4]));
        assert!(matches!(player_path(&g, cell_of(from), cell_of(click)).route, PlayerRoute::NoPath(_)));
        let mut w = PlayerWalk::plan_with(&g, from, click, true);
        let mut pos = from;
        let mut n = 0;
        while let Some(p) = w.step(&g, pos, 28.125 / 60.0) {
            assert!(!blocked(&g, cell_of(p), PLAYER_SIZE, mask::PLAYER_PATH), "entered a blocked sub-tile at {p:?}");
            pos = p;
            n += 1;
            assert!(n < 3000);
        }
        assert!(!w.stopped && w.replans >= 1, "{n} steps, ends {pos:?}: {w:?}");
        assert_eq!(cell_of(pos), [35, 4], "{n} steps, ends {pos:?}: {w:?}");
    }
}
