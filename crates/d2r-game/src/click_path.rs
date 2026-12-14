//! The point a human click sends (`NET.client-movement.click-path`). Pure CPU.
//!
//! **Source** (redivivus 44edd320, public legacy-code reconstruction of the 1.14d client, `Source/D2Client/Unit/
//! Player.cpp` `CLIENT_MovePlayerToPosition`):
//! - The function sets the clicked point as the local player's path target (`SetSP1`).
//! - It runs `PATH_CalculatePath` on the player's own dynamic path.
//! - When that reports no path it returns without a send. Otherwise it sends the path's last point
//!   (`GetLastPathPointX/Y`) through `UNITMODE_ExecuteSkillAction` (walk 1 / run 3). The cursor point is never sent.
//! - The caller `PLAYER_CalculateMovementTarget` keeps the held cadence (7 frames while moving) and the minimum
//!   distances; that stays in d2r-client `move_input`.
//!
//! **The local path.** It is the player's path type STRAIGHT ([`crate::path::player_path`]: the blocked-target
//! move, Toward 73 steps, then A* only within 18 sub-tiles with 200 nodes, mask 0x1c09, SMALL pattern). This is
//! the basis for the local endpoint request. The server resolves movement. A click more
//! than 18 sub-tiles across a wall sends the wall face the path ends on.
//!
//! **A blocked click** (harrogath-route 2026-12-10) takes the source target move unchanged
//! ([`crate::path::prepare_blocked_target`]: the first free probe from the click toward the hero, then the player's
//! outward snap). That can lie off the click's direction (Harrogath terrace edge: hero (5103, 5028), click
//! (5108, 5027) on the wall, target (5103, 5023)). The 1.14d server computes the same target for the raw click, so
//! the client endpoint equals the server's under either send rule.
//!
//! **D2R parity is a HYPOTHESIS.** The send rule is the classic client's. Whether D2R's client paths locally
//! before the send was not checked.
//!
//! **HOST POLICY, not from the source:** when the start cell is blocked on this grid, the click sends the cursor
//! point as before ([`ClickEnd::Unknown`]). The plan collision can disagree with the server near objects, or be
//! another level's grid, and a refusal there would freeze the player.

use crate::path::{self, Cell, PlayerRoute, mask, PathGrid, PLAYER_SIZE};

/// What a human click sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickEnd {
    /// SOURCE: send this cell, the last point of the local player path (the branch, and whether it reached the
    /// possibly moved target).
    Send { end: Cell, route: PlayerRoute, reached: bool },
    /// SOURCE: the local path found nothing (`PATH_CalculatePath` 0): no send.
    Refused(&'static str),
    /// HOST POLICY: the start cell is blocked on this grid; the caller sends the cursor point.
    Unknown,
}

/// The point a click from the player's cell `from` on `click` sends (module note).
pub fn click_end(grid: &(impl PathGrid + ?Sized), from: Cell, click: Cell) -> ClickEnd {
    click_route(grid, from, click).0
}

/// Also report a waypoint detour when the source player ray cannot reach the endpoint directly. The endpoint stays
/// the sole walk command target. Presentation can follow server samples around a detour.
pub fn click_route(grid: &(impl PathGrid + ?Sized), from: Cell, click: Cell) -> (ClickEnd, bool) {
    click_route_with(grid, from, click, wall_route_on())
}

/// [`click_route`] with the short-wall corner leg ([`wall_corner_leg`]) switched explicitly.
pub fn click_route_with(grid: &(impl PathGrid + ?Sized), from: Cell, click: Cell, wall_route: bool) -> (ClickEnd, bool) {
    if path::blocked(grid, from, PLAYER_SIZE, mask::PLAYER_PATH) {
        return (ClickEnd::Unknown, false);
    }
    let p = if wall_click_sideways() {
        path::player_path_with_blocked_target(grid, from, click, PLAYER_SIZE, mask::PLAYER_PATH, || {
            sideways_target(grid, from, click)
        })
    } else {
        path::player_path(grid, from, click)
    };
    // HOST POLICY (opt-in): one corner leg around a short wall the source search cannot pass.
    if wall_route && !p.reached && p.target == click && let Some((corner, leg)) = wall_corner_leg(grid, from, click) {
        let detour = !path::ray_trace(grid, from, corner, PLAYER_SIZE, mask::PLAYER_PATH).0;
        return (ClickEnd::Send { end: corner, route: leg.route, reached: false }, detour);
    }
    match (p.route, p.points.last()) {
        (PlayerRoute::NoPath(why), _) => (ClickEnd::Refused(why), false),
        (_, None) => (ClickEnd::Refused("no path point"), false),
        (route, Some(&end)) => {
            let detour = p.points.len() > 1
                && !path::ray_trace(grid, from, end, PLAYER_SIZE, mask::PLAYER_PATH).0;
            (ClickEnd::Send { end, route, reached: p.reached }, detour)
        }
    }
}

/// OLD HOST POLICY (`D2R_WALL_CLICK_SIDEWAYS=1` only, off by default since harrogath-route 2026-12-10): for a
/// blocked click whose first free probe is one cardinal step from the hero and level with the click on that axis, the
/// probe is the target without the player's outward snap. The 1.14d server applies the source rule
/// ([`path::prepare_blocked_target`]) to a raw click, so no retail client can produce this endpoint.
fn sideways_target(grid: &(impl PathGrid + ?Sized), from: Cell, click: Cell) -> Option<Cell> {
    let free = path::first_free_target(grid, from, click, PLAYER_SIZE, mask::PLAYER_PATH)?;
    let sideways = match [free[0] - from[0], free[1] - from[1]] {
        [0, -1 | 1] => free[1] == click[1] && (click[0] - from[0]).abs() > 1,
        [-1 | 1, 0] => free[0] == click[0] && (click[1] - from[1]).abs() > 1,
        _ => false,
    };
    Some(if sideways { free } else { path::snap_target_outward(grid, from, free, PLAYER_SIZE, mask::PLAYER_PATH) })
}

/// `D2R_WALL_CLICK_SIDEWAYS=1` restores the old sideways wall-click policy ([`sideways_target`]).
pub fn wall_click_sideways() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_WALL_CLICK_SIDEWAYS").map(|v| v.trim() == "1").unwrap_or(false))
}

/// HOST POLICY, not from the source (`NET.client-movement.pathfind.route-solver`, opt-in with
/// `D2R_CLICK_WALL_ROUTE=1` until the user approves it): one corner leg around a short wall that the source search
/// cannot pass.
///
/// The source player path ([`path::player_path`]) runs its A* only within 18 sub-tiles and with 200 nodes. A free
/// click on the far side of a finite wall whose end lies outside those 200 nodes ends on the wall face. Held input
/// from the wall face then gets no path at all. The 1.14d server runs the same search for the raw click, so sending
/// the click itself would not help. The search is cheaper from the click side when the clicked side is open.
///
/// The leg is used only when every check passes:
/// 1. the click is free and unadjusted, within 18 sub-tiles, and the source path does not reach it (the last part
///    is checked by [`click_route_with`]);
/// 2. one source A* (200 nodes) from the click toward the hero supplies a path, complete or partial;
/// 3. the corner is the last cell along that path, counted from the click, from which the source player ray
///    reaches the click without a blocked cell on the way (the forward travel direction);
/// 4. the corner lies within 18 sub-tiles of the hero, and the source player path from the hero reaches it exactly,
///    so the server's own path for a move to the corner is the same.
///
/// The corner is then the sole move target, an ordinary point request with `reached` false. A tap stops there;
/// continued hold or another press sends the next leg through the existing input path, where the ray of rule 3
/// lets the source path reach the click. Otherwise the source result is kept. Cost per eligible attempt: three
/// searches of at most 200 nodes, one ray per path cell until the first blocked ray, and the source Toward passes.
pub fn wall_corner_leg(grid: &(impl PathGrid + ?Sized), from: Cell, click: Cell) -> Option<(Cell, path::PlayerPath)> {
    let r2 = i64::from(path::PLAYER_ASTAR_RADIUS * path::PLAYER_ASTAR_RADIUS);
    let d2 = |a: Cell, b: Cell| i64::from(a[0] - b[0]).pow(2) + i64::from(a[1] - b[1]).pow(2);
    let blocked = |c: Cell| path::blocked(grid, c, PLAYER_SIZE, mask::PLAYER_PATH);
    if from == click || d2(from, click) > r2 || blocked(from) || blocked(click) {
        return None;
    }
    let reverse = path::find_path_masked(grid, click, from, PLAYER_SIZE, mask::PLAYER_PATH, path::SOURCE_ASTAR_NODES);
    // The reverse path's cells from the click, each segment one uniform step direction (`PathResult::points`).
    let mut corner = None;
    let mut cur = click;
    'path: for &point in &reverse.points {
        while cur != point {
            cur = [cur[0] + (point[0] - cur[0]).signum(), cur[1] + (point[1] - cur[1]).signum()];
            if cur == from || !path::ray_trace(grid, cur, click, PLAYER_SIZE, mask::PLAYER_PATH).0 {
                break 'path;
            }
            corner = Some(cur);
        }
    }
    let corner = corner?;
    if d2(from, corner) > r2 {
        return None;
    }
    let leg = path::player_path(grid, from, corner);
    (leg.reached && leg.target == corner).then_some((corner, leg))
}

/// `D2R_CLICK_WALL_ROUTE=1` turns on the short-wall corner leg ([`wall_corner_leg`], HOST POLICY, off by default).
pub fn wall_route_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_CLICK_WALL_ROUTE").map(|v| v.trim() == "1").unwrap_or(false))
}

/// The plan collision of the cursor's walk target with its act sub-tile origin, shared (one copy) with the
/// connected client's movement lane so that the lane draws the route the server walks.
///
/// **Source** (D2MOO 2d432281 `D2Game/src/PLAYER/PlrModes.cpp` `PLRMODE_StartXY_WalkRunKnockback` ->
/// `PLRMODE_StartMovement` -> D2Common `Path.cpp` `D2Common_10142`, public legacy-code reconstruction of the 1.14d
/// server): a 0x01 / 0x03 sets the path target to the sent point, resets the player's path to its type STRAIGHT and
/// computes it from the player's current sub-tile (`tGameCoords.wPosX/Y`); a blocked target is moved first
/// (`PATH_PreparePathTargetForPathUpdate`, path flag 0x1000); with no point the player stands (neutral). The unit
/// then walks to each point's sub-tile centre (`PathMisc.cpp` `PATH_ComputeVelocityAndDirectionVectorsToNextPoint`,
/// `PATH_ToFP16Center`). That is [`path::player_path`] here. D2R parity is a HYPOTHESIS.
#[derive(Clone)]
pub struct WalkPlanner {
    pub grid: std::sync::Arc<crate::walkability::CollisionGrid>,
    /// Act sub-tile of plan cell (0, 0).
    pub origin: [i64; 2],
}

impl std::fmt::Debug for WalkPlanner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WalkPlanner {{ {}x{}, origin {:?} }}", self.grid.width, self.grid.height, self.origin)
    }
}

/// The path the server computes for one walk / run to a point (act sub-tiles).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerPath {
    /// Waypoints after the start sub-tile, the last one is where the server's player stops. Empty: the server's
    /// player stands (no path).
    pub points: Vec<[u16; 2]>,
    pub route: PlayerRoute,
    /// The last point is the (moved, when blocked) target.
    pub reached: bool,
}

impl WalkPlanner {
    /// The same grid and origin (an `Arc` identity, no cell comparison).
    pub fn same(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.grid, &other.grid) && self.origin == other.origin
    }

    fn cell(&self, a: [u16; 2]) -> Cell {
        [(i64::from(a[0]) - self.origin[0]) as i32, (i64::from(a[1]) - self.origin[1]) as i32]
    }

    fn act(&self, c: Cell) -> Option<[u16; 2]> {
        Some([u16::try_from(i64::from(c[0]) + self.origin[0]).ok()?, u16::try_from(i64::from(c[1]) + self.origin[1]).ok()?])
    }

    /// The server's path from the player's sub-tile `from` to the sent point `to` (module note on the type). None
    /// when this grid cannot answer: the start sub-tile is blocked or outside it (the grid can disagree with the
    /// server beside objects), or a point does not convert back.
    pub fn server_path(&self, from: [u16; 2], to: [u16; 2]) -> Option<ServerPath> {
        self.server_path_masked(from, to, mask::PLAYER_PATH)
    }

    /// [`Self::server_path`] with the path's move-test mask. SOURCE (redivivus
    /// `D2Game/Skills/SkillBar.cpp` `SKILLBAR_SrvStFn38_Whirlwind`, legacy code reconstruction): the server computes a
    /// Whirlwind's path with the mask 0xc01 (wall, object, door) instead of the player's walk mask 0x1c09.
    pub fn server_path_masked(&self, from: [u16; 2], to: [u16; 2], move_mask: u16) -> Option<ServerPath> {
        self.server_path_units(from, to, move_mask, &[])
    }

    /// [`Self::server_path_masked`] with the other units of the server's collision: `units`
    /// are the act sub-tiles of living units with a unit presence pattern, and whether the pattern is the big one.
    /// SOURCE (redivivus `D2Common/Collisn/Collisn.cpp` `AddCollision_Type`, legacy code reconstruction): a small
    /// unit marks its own sub-tile with the unit presence bit 0x1000, a big one the cross around it; the bit is in
    /// the player's walk mask 0x1c09 and not in the Whirlwind mask 0xc01.
    pub fn server_path_units(&self, from: [u16; 2], to: [u16; 2], move_mask: u16, units: &[([u16; 2], bool)]) -> Option<ServerPath> {
        self.server_walk(from, to, move_mask, units, 0).map(|(path, _)| path)
    }

    /// [`Self::server_path_units`] and where the server's player stops on that path when it
    /// walks it at `path_velocity` ([`crate::walk_step`]: a closed sub-tile on the way ends a player's path on
    /// the sub-tile the player stands on). No stop: the player arrives on the path's last point, or the velocity is 0.
    pub fn server_walk(&self, from: [u16; 2], to: [u16; 2], move_mask: u16, units: &[([u16; 2], bool)], path_velocity: i32) -> Option<(ServerPath, Option<WalkStop>)> {
        self.server_unit_walk(from, to, move_mask, units, path_velocity, None)
    }

    /// [`Self::server_walk`] for a walk to a unit on the act sub-tile `to` (the caller leaves
    /// that unit out of `units`: its collision is off while its path is calculated). `in_range` is the unit distance
    /// test of [`crate::walk_step::walk_to`] for an act sub-tile of the player; the walk ends on the first frame
    /// it holds ([`WalkStop::closed`] None).
    pub fn server_unit_walk(&self, from: [u16; 2], to: [u16; 2], move_mask: u16, units: &[([u16; 2], bool)], path_velocity: i32, in_range: Option<&dyn Fn([u16; 2]) -> bool>) -> Option<(ServerPath, Option<WalkStop>)> {
        self.server_travel_walk(from, to, move_mask, move_mask, units, path_velocity, in_range)
    }

    /// [`Self::server_unit_walk`] with one mask for the path and another for the steps along
    /// it. SOURCE (redivivus `D2Game/Skills/SkillBar.cpp` `SKILLBAR_SrvStFn38_Whirlwind`, legacy code
    /// reconstruction): the spin's path is calculated with the move-test mask 0xc01 and the unit then travels with
    /// 0x401 (the door bit is not tested on the way).
    #[allow(clippy::too_many_arguments)]
    pub fn server_travel_walk(&self, from: [u16; 2], to: [u16; 2], move_mask: u16, step_mask: u16, units: &[([u16; 2], bool)], path_velocity: i32, in_range: Option<&dyn Fn([u16; 2]) -> bool>) -> Option<(ServerPath, Option<WalkStop>)> {
        self.server_object_walk(from, to, move_mask, step_mask, units, path_velocity, in_range, None)
    }

    /// [`Self::server_travel_walk`] for a walk to an object with a collision footprint `own`
    /// (its act sub-tile, objects.txt size and collision mask). SOURCE (redivivus `D2Common/Path/Path.cpp`
    /// `PATH_CalculatePath` and `PATH_RemoveUnitCollision`, legacy code reconstruction of 1.14d; D2R parity a
    /// HYPOTHESIS): while the path to a target unit is calculated, the target's collision is off (an object:
    /// `RemoveCollision_Vector` over its `SizeX` x `SizeY` box with its collision type), and it is back on before
    /// the unit takes a step. The path here is calculated without `own`'s mask bits in its box; the steps along it
    /// read the grid as it is.
    #[allow(clippy::too_many_arguments)]
    pub fn server_object_walk(&self, from: [u16; 2], to: [u16; 2], move_mask: u16, step_mask: u16, units: &[([u16; 2], bool)], path_velocity: i32, in_range: Option<&dyn Fn([u16; 2]) -> bool>, own: Option<([u16; 2], [u32; 2], u16)>) -> Option<(ServerPath, Option<WalkStop>)> {
        let (start, target) = (self.cell(from), self.cell(to));
        let mut presence = path::Occupancy::default();
        for &(at, big) in units {
            presence.add_unit(self.cell(at), if big { path::UnitSize::Small } else { path::UnitSize::None }, mask::NO_PATH);
        }
        let grid = path::WithUnits { base: &*self.grid, units: &presence, ignore: None };
        if path::blocked(&grid, start, PLAYER_SIZE, move_mask) {
            return None;
        }
        let p = match own.filter(|own| own.1[0] != 0 && own.1[1] != 0) {
            Some((at, size, bits)) => {
                let (lo, hi) = crate::objcol::bounding_box([i64::from(at[0]) - self.origin[0], i64::from(at[1]) - self.origin[1]], size);
                path::player_path_masked(&WithoutOwn { base: &grid, lo, hi, bits }, start, target, PLAYER_SIZE, move_mask)
            }
            None => path::player_path_masked(&grid, start, target, PLAYER_SIZE, move_mask),
        };
        let points = p.points.iter().map(|&c| self.act(c)).collect::<Option<Vec<_>>>()?;
        let near = in_range.map(|f| move |c: Cell| self.act(c).is_some_and(f));
        let near = near.as_ref().map(|f| f as &dyn Fn(Cell) -> bool);
        let walk = crate::walk_step::walk_to(&grid, start, &p.points, PLAYER_SIZE, step_mask, path_velocity, None, near);
        let stop = match walk.how {
            crate::walk_step::WalkEnd::Stopped { at } => Some(WalkStop { reached: walk.reached, stand: self.act(walk.end)?, closed: Some(self.act(at)?), frames: walk.frames }),
            crate::walk_step::WalkEnd::InRange => Some(WalkStop { reached: walk.reached, stand: self.act(walk.end)?, closed: None, frames: walk.frames }),
            _ => None,
        };
        Some((ServerPath { points, route: p.route, reached: p.reached }, stop))
    }

    /// [`far_detour_leg`] between act sub-tiles.
    pub fn far_detour_leg(&self, from: [u16; 2], to: [u16; 2]) -> Option<[u16; 2]> {
        let leg = far_detour_leg(&*self.grid, self.cell(from), self.cell(to))?;
        self.act(leg)
    }

    /// The first act sub-tile that blocks the line between a unit of size `from_size` on `from` and
    /// one of size `to_size` on `to` ([`crate::free_line`], mask 0x804). `own`: the act sub-tile, objects.txt
    /// size and collision mask of the unit whose own collision is taken out for the test (an interaction).
    /// **HOST POLICY:** a unit on a sub-tile this grid does not know gives None (no answer, taken as free): the
    /// plan can lag the rooms the server streamed.
    pub fn units_line_hit(&self, from: [u16; 2], from_size: i32, to: [u16; 2], to_size: i32, own: Option<([u16; 2], [u32; 2], u16)>) -> Option<[i64; 2]> {
        use crate::free_line::{LINE_MASK, OwnCollision, known, units_hit};
        if !known(&self.grid, self.cell(from)) || !known(&self.grid, self.cell(to)) {
            return None;
        }
        let own = own.map(|(at, size, mask)| OwnCollision { center: [i64::from(at[0]) - self.origin[0], i64::from(at[1]) - self.origin[1]], size, mask });
        units_hit(&self.grid, self.cell(from), from_size, self.cell(to), to_size, LINE_MASK, own.as_ref())
            .map(|c| [i64::from(c[0]) + self.origin[0], i64::from(c[1]) + self.origin[1]])
    }

    /// When a straight ray accepted by
    /// `path::ray_trace` clips a door jamb `closed` during `walk_step`, detect whether `closed` is one of
    /// the two blocked jambs of a 1-subtile-wide doorway chokepoint and return candidate targets through that doorway
    /// (first the far-side exit cell across the doorway toward `goal`, then the doorway cell itself).
    pub fn doorway_choke_targets(
        &self,
        from: [u16; 2],
        goal: [u16; 2],
        closed: [u16; 2],
        move_mask: u16,
        units: &[([u16; 2], bool)],
    ) -> Vec<[u16; 2]> {
        let mut presence = path::Occupancy::default();
        for &(at, big) in units {
            presence.add_unit(self.cell(at), if big { path::UnitSize::Small } else { path::UnitSize::None }, mask::NO_PATH);
        }
        let grid = path::WithUnits { base: &*self.grid, units: &presence, ignore: None };
        let (fc, gc, cc) = (self.cell(from), self.cell(goal), self.cell(closed));
        let open = |c: Cell| !path::blocked(&grid, c, PLAYER_SIZE, move_mask);
        let mut out = Vec::new();
        for [dx, dz] in [[-1, 0], [1, 0], [0, -1], [0, 1]] {
            let choke = [cc[0] + dx, cc[1] + dz];
            if !open(choke) {
                continue;
            }
            // A 1-cell chokepoint has both jambs on the perpendicular axis blocked and both passage sides open.
            let (passage, jamb_axis) = if !open([choke[0] - 1, choke[1]])
                && !open([choke[0] + 1, choke[1]])
                && open([choke[0], choke[1] - 1])
                && open([choke[0], choke[1] + 1])
            {
                (1usize, [1, 0]) // N/S passage along Z, jambs along X
            } else if !open([choke[0], choke[1] - 1])
                && !open([choke[0], choke[1] + 1])
                && open([choke[0] - 1, choke[1]])
                && open([choke[0] + 1, choke[1]])
            {
                (0usize, [0, 1]) // E/W passage along X, jambs along Z
            } else {
                continue;
            };
            // `closed` must actually be one of this chokepoint's two blocked jambs.
            let jamb_delta = [cc[0] - choke[0], cc[1] - choke[1]];
            if jamb_delta != jamb_axis && jamb_delta != [-jamb_axis[0], -jamb_axis[1]] {
                continue;
            }
            let sgn = (gc[passage] - fc[passage]).signum();
            if sgn == 0 || (gc[passage] - choke[passage]) * sgn <= 0 {
                continue;
            }
            let mut far = choke;
            far[passage] += sgn;
            for cand in [far, choke] {
                if cand != fc && let Some(act) = self.act(cand) && !out.contains(&act) {
                    out.push(act);
                }
            }
        }
        out
    }
}

/// A grid read without the mask bits `bits` in the inclusive cell box `lo`.. `hi` (the footprint of a
/// path's target object, [`WalkPlanner::server_object_walk`]).
struct WithoutOwn<'a, G: PathGrid + ?Sized> {
    base: &'a G,
    lo: [i64; 2],
    hi: [i64; 2],
    bits: u16,
}

impl<G: PathGrid + ?Sized> PathGrid for WithoutOwn<'_, G> {
    fn mask(&self, c: Cell) -> u16 {
        let inside = (self.lo[0]..=self.hi[0]).contains(&i64::from(c[0])) && (self.lo[1]..=self.hi[1]).contains(&i64::from(c[1]));
        self.base.mask(c) & if inside { !self.bits } else { u16::MAX }
    }
}

/// The server's player stopped on its path before the last point ([`WalkPlanner::server_walk`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalkStop {
    /// The waypoints of the path the player reached before the stop.
    pub reached: usize,
    /// The act sub-tile the player stands on.
    pub stand: [u16; 2],
    /// The closed act sub-tile the step would have entered; None: the walk's target unit came in range.
    pub closed: Option<[u16; 2]>,
    /// Game frames (25 Hz) from the start to the stop.
    pub frames: u32,
}

/// The next client run
/// toward `to` when the source path from `from` cannot get there because `to` is more than 18 sub-tiles away.
///
/// SOURCE: the server paths each run itself with the player's path type STRAIGHT ([`path::player_path`]: Toward,
/// A* only within [`path::PLAYER_ASTAR_RADIUS`]). A run or a WalkToUnit from 21 sub-tiles behind an obstacle gets
/// an empty or short path and the player stands (classic; D2R: STATIC).
/// HOST POLICY (human approved 2026-11-21 as `D2R_PLAYER_FAR_DETOUR`, here taken explicitly): the walk of
/// [`path::PlayerWalk::plan_with`] with the far detour, whose legs end at most 18 sub-tiles along the line. The
/// answer is the farthest leg end, in walk order, that lies within 18 sub-tiles of `from`, is closer to `to` than
/// `from`, and that the source player path from `from` reaches exactly (so the server's own path for a run to it is
/// the same). None when `to` is within 18 sub-tiles or no such leg exists.
pub fn far_detour_leg(grid: &(impl PathGrid + ?Sized), from: Cell, to: Cell) -> Option<Cell> {
    let r2 = i64::from(path::PLAYER_ASTAR_RADIUS * path::PLAYER_ASTAR_RADIUS);
    let d2 = |a: Cell, b: Cell| {
        let (x, z) = (i64::from(a[0] - b[0]), i64::from(a[1] - b[1]));
        x * x + z * z
    };
    if d2(from, to) <= r2 {
        return None;
    }
    let start = path::centre_of(from);
    let mut walk = path::PlayerWalk::plan_with(grid, start, path::centre_of(to), true);
    let (mut pos, mut detours, mut ends) = (start, walk.detours, Vec::new());
    // 1 HD a step, at most 4000 (2000 sub-tiles of walk): the far detour legs end the walk well before.
    for _ in 0..4000 {
        let Some(next) = walk.step(grid, pos, 1.0) else { break };
        if walk.detours != detours {
            // A host-policy leg was planned from `pos`: the leg before ended there.
            ends.push(path::cell_of(pos));
            detours = walk.detours;
        }
        pos = next;
    }
    ends.push(path::cell_of(pos));
    let mut best = None;
    for end in ends {
        if end == from {
            continue;
        }
        if d2(from, end) > r2 || d2(end, to) >= d2(from, to) {
            break;
        }
        let p = path::player_path(grid, from, end);
        if !(p.reached && p.target == end) {
            break;
        }
        best = Some(end);
    }
    best
}

/// Off switch of the far object press: `D2R_FAR_OBJECT_DETOUR=0` keeps the single WalkToUnit.
pub fn far_object_detour_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_FAR_OBJECT_DETOUR").map(|v| v.trim() != "0").unwrap_or(true))
}

/// Off switch: `D2R_CLICK_PATH=0` sends the cursor point again (the server paths it).
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_CLICK_PATH").map(|v| v.trim() != "0").unwrap_or(true))
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// A wall along z = 50 (x 0..200) with a gate at x 150..156. Each case below is one click.
    /// - A free click with a clear line sends the click itself.
    /// - A click 25 sub-tiles straight across the wall sends the wall face the Toward path ends on, which is not
    ///   the cursor point.
    /// - A click near the wall with the gate out of A* reach ends on the wall face as well.
    /// - A click on the player's own cell sends nothing.
    /// - A blocked start sends the cursor point (HOST POLICY).
    #[test]
    fn a_far_object_behind_a_stand_gets_detour_legs_the_server_path_repeats() {
        // The 47d gate shape: the target 21 west and 9 south of the hero (21^2 + 9^2 = 522 > 18^2: no A*), the hero
        // in a pocket whose closed side faces the target (the torch stand): the source path cannot get out.
        let pocket = |x: i32, z: i32| (x == 57 && (36..=44).contains(&z)) || ((z == 36 || z == 44) && (57..=62).contains(&x));
        let g = Grid { w: 120, h: 100, wall: Box::new(pocket) };
        let (hero, bank) = ([60, 40], [39, 49]);
        let source = path::player_path(&g, hero, bank);
        let r2 = |a: Cell, b: Cell| i64::from(a[0] - b[0]).pow(2) + i64::from(a[1] - b[1]).pow(2);
        let source_end = source.points.last().copied().unwrap_or(hero);
        assert!(r2(source_end, bank) > 16, "the source path stays short: {source:?}");
        // Legs, each one the server's own path repeats from where the last one ended, until the target is within 18.
        let (mut at, mut legs) = (hero, Vec::new());
        while r2(at, bank) > 18 * 18 {
            let leg = far_detour_leg(&g, at, bank).unwrap_or_else(|| panic!("a leg from {at:?} after {legs:?}"));
            assert!(r2(at, leg) <= 18 * 18 && r2(leg, bank) < r2(at, bank), "{at:?} -> {leg:?}");
            let p = path::player_path(&g, at, leg);
            assert!(p.reached && p.target == leg, "the server path repeats the leg {at:?} -> {leg:?}");
            legs.push(leg);
            at = leg;
            assert!(legs.len() <= 6, "{legs:?}");
        }
        // Within 18 the source A* takes over: no more legs; a near target or the switch-free case gives none.
        assert_eq!(far_detour_leg(&g, at, bank), None);
        assert_eq!(far_detour_leg(&g, [100, 80], [90, 75]), None, "within 18");
    }

    /// route-solver: a wall at x = 12, z 0..=18 on a 26 x 28 grid. From [16, 9] the source A* spends its
    /// 200 nodes in the wall pocket and ends on the wall face [14, 9]; from the wall face it finds no free step. The
    /// reverse search from the click passes the wall end. With the opt-in corner leg the hero is sent to [10, 18],
    /// from where the source path reaches the click.
    #[test]
    fn a_short_wall_click_gets_one_corner_leg_only_when_switched_on() {
        let g = Grid { w: 26, h: 28, wall: Box::new(|x, z| x == 12 && z <= 18) };
        let (inside, face, outside, corner) = ([16, 9], [14, 9], [10, 9], [10, 18]);
        // Source behaviour (switch off): the reproduced stall.
        assert_eq!(click_route_with(&g, inside, outside, false).0, ClickEnd::Send { end: face, route: PlayerRoute::AStar, reached: false });
        assert!(matches!(click_route_with(&g, face, outside, false).0, ClickEnd::Refused(_)), "no free step from the wall face");
        // Corner leg (switch on): from the start and from the old stall point.
        for from in [inside, face] {
            let (end, detour) = click_route_with(&g, from, outside, true);
            assert_eq!(end, ClickEnd::Send { end: corner, route: PlayerRoute::AStar, reached: false }, "from {from:?}");
            assert!(detour, "the leg goes around the wall end from {from:?}");
            let (c, leg) = wall_corner_leg(&g, from, outside).expect("a corner leg");
            assert!(c == corner && leg.reached && leg.target == corner, "{leg:?}");
            assert!(path::ray_trace(&g, corner, outside, PLAYER_SIZE, mask::PLAYER_PATH).0);
        }
        // The next held attempt from the corner is the source path, which reaches the click.
        for wall_route in [false, true] {
            assert_eq!(click_route_with(&g, corner, outside, wall_route).0, ClickEnd::Send { end: outside, route: PlayerRoute::Toward, reached: true });
        }
        // The reverse direction already reaches the click: no corner leg.
        assert_eq!(click_route_with(&g, outside, inside, true), click_route_with(&g, outside, inside, false));
        // A wall click keeps the source target move (the click is not free).
        assert_eq!(click_route_with(&g, inside, [12, 9], true), click_route_with(&g, inside, [12, 9], false));
        assert_eq!(wall_corner_leg(&g, inside, [12, 9]), None);
    }

    /// Controls of the corner leg: a closed wall, clear ground, a click beyond 18 sub-tiles and a long wall whose end
    /// the reverse search cannot reach keep the source result.
    #[test]
    fn the_corner_leg_keeps_the_source_result_without_a_proven_corner() {
        let closed = Grid { w: 26, h: 28, wall: Box::new(|x, _| x == 12) };
        assert_eq!(click_route_with(&closed, [16, 9], [10, 9], true), click_route_with(&closed, [16, 9], [10, 9], false));
        assert_eq!(wall_corner_leg(&closed, [16, 9], [10, 9]), None);
        let clear = Grid { w: 26, h: 28, wall: Box::new(|_, _| false) };
        assert_eq!(click_route_with(&clear, [3, 5], [8, 8], true).0, ClickEnd::Send { end: [8, 8], route: PlayerRoute::Toward, reached: true });
        let long = Grid { w: 80, h: 40, wall: Box::new(|x, z| x == 57 && z <= 34) };
        for from in [[59, 20], [60, 20]] {
            assert_eq!(click_route_with(&long, from, [54, 20], true), click_route_with(&long, from, [54, 20], false), "from {from:?}");
            assert_eq!(wall_corner_leg(&long, from, [54, 20]), None, "from {from:?}");
        }
        let wide = Grid { w: 200, h: 100, wall: Box::new(|x, z| z == 50 && !(150..156).contains(&x)) };
        assert_eq!(wall_corner_leg(&wide, [40, 30], [40, 75]), None, "beyond 18 sub-tiles");
        assert_eq!(click_route_with(&wide, [40, 30], [40, 75], true), click_route_with(&wide, [40, 30], [40, 75], false));
    }

    #[test]
    fn a_click_sends_the_local_path_end_not_the_cursor() {
        let g = Grid { w: 200, h: 100, wall: Box::new(|x, z| z == 50 && !(150..156).contains(&x)) };
        assert_eq!(click_end(&g, [40, 30], [60, 20]), ClickEnd::Send { end: [60, 20], route: PlayerRoute::Toward, reached: true });
        let ClickEnd::Send { end, reached, .. } = click_end(&g, [40, 30], [40, 75]) else { panic!("a send") };
        assert!(!reached && end != [40, 75] && end[1] < 50 && end[1] >= 47, "the wall face: {end:?}");
        let ClickEnd::Send { end, .. } = click_end(&g, [40, 45], [40, 55]) else { panic!("a send") };
        assert!(end[1] < 50, "A* within 18 cannot reach the gate 110 away: {end:?}");
        assert!(matches!(click_end(&g, [40, 30], [40, 30]), ClickEnd::Refused(_)));
        assert_eq!(click_end(&g, [40, 50], [40, 30]), ClickEnd::Unknown);
        // a click within A* reach of the gate goes through it
        let ClickEnd::Send { end, route, reached } = click_end(&g, [150, 44], [152, 56]) else { panic!("a send") };
        assert_eq!((end, reached), ([152, 56], true), "{route:?}");
    }

    /// harrogath-route 2026-12-10: the Harrogath terrace edge east of the stairs (act sub-tiles x 5093..5116,
    /// y 5018..5036, copied from the GameFiles probe `tests/harrogath_route.rs`, seed 0x3db75792; `W` wall,
    /// `+` / `.` free). A click on the wall sends the source target move (the 1.14d server's target for the raw
    /// click), even when it lies off the click's direction. The old sideways policy sent one step north.
    #[test]
    fn a_harrogath_wall_click_sends_the_source_target() {
        const ROWS: [&str; 19] = [
            "..................+WWWWW", // 5018
            "..................+WWWWW", // 5019
            "..................+WWWWW", // 5020
            "..................+WWWWW", // 5021
            "..................+WWWWW", // 5022
            "..................+WWWWW", // 5023
            "..................+WWWWW", // 5024
            "............++++++++WWWW", // 5025
            "...........+WWWWWWWWWWWW", // 5026
            "..+++......+WWWWWWWWWWWW", // 5027
            ".+WWW+.....+WWWWWWWWWWWW", // 5028
            ".+WWW+.....+WWWWWWWWWWWW", // 5029
            ".+W++.......+WWWWWWWWWW+", // 5030
            ".+W+W+......+WWWWWWWWWWW", // 5031
            ".+W+W+.......+WWWWWWWWWW", // 5032
            ".+W+WW+......+WWWWWWWWWW", // 5033
            ".+W+WW+.......+WW+++++++", // 5034
            "+WWWWW++......+WWWWWW+..", // 5035
            "WWWWWWWW+......+WWWW+...", // 5036
        ];
        let g = Grid { w: 24, h: 19, wall: Box::new(|x, z| ROWS[z as usize].as_bytes()[x as usize] == b'W') };
        let c = |x: i32, y: i32| [x - 5093, y - 5018];
        let send = |from: Cell, click: Cell| match click_end(&g, from, click) {
            ClickEnd::Send { end, reached, .. } => Some((end, reached)),
            ClickEnd::Refused(_) => None,
            ClickEnd::Unknown => panic!("blocked start {from:?}"),
        };
        // (hero, click, the source endpoint): the r1 retest and field clicks.
        let cases = [
            (c(5103, 5028), c(5108, 5027), Some((c(5103, 5023), true))),
            (c(5103, 5027), c(5108, 5026), Some((c(5103, 5022), true))),
            (c(5103, 5026), c(5107, 5028), Some((c(5108, 5024), true))),
            (c(5103, 5023), c(5109, 5026), Some((c(5109, 5024), true))),
            (c(5098, 5023), c(5105, 5030), Some((c(5103, 5028), false))),
            (c(5108, 5024), c(5108, 5029), None),
        ];
        for (from, click, want) in cases {
            assert_eq!(send(from, click), want, "{from:?} -> {click:?}");
            let source = path::player_path(&g, from, click);
            assert_eq!(source.points.last().map(|&e| (e, source.reached)), want, "the source player path {from:?} -> {click:?}");
        }
        // The old policy's endpoint, one step north, is not the source target.
        assert_eq!(sideways_target(&g, c(5103, 5028), c(5108, 5027)), Some(c(5103, 5027)));
    }

    /// A 1-subtile-wide doorway (3 raw open cells,
    /// `x = 21..=23` at `z = 30`, giving player-size-2 open cell `(22, 30)` flanked by blocked jambs `(21, 30)` and
    /// `(23, 30)`) yields pass-through candidates on both entry and exit jamb clips, while an ordinary non-chokepoint
    /// wall corner returns none.
    #[test]
    fn doorway_choke_targets_detect_1_cell_doorway_and_ignore_plain_walls() {
        let mut grid = crate::walkability::CollisionGrid {
            width: 50,
            height: 50,
            flags: vec![0; 2500],
            known: vec![1; 2500],
            sha256: String::new(),
        };
        // cott2.ds1 walls: x=15, x=30, z=15, z=30 with 3-subtile doorway x=21..=23 at z=30
        for x in 15..=30 {
            grid.or_bits(x, 15, mask::WALL);
            if !(21..=23).contains(&x) {
                grid.or_bits(x, 30, mask::WALL);
            }
        }
        for z in 15..=30 {
            grid.or_bits(15, z, mask::WALL);
            grid.or_bits(30, z, mask::WALL);
        }
        let planner = WalkPlanner { grid: std::sync::Arc::new(grid), origin: [5000, 5000] };
        let act = |x: u16, z: u16| [5000 + x, 5000 + z];

        // Entry clip: (22, 32) -> (20, 24) clips left jamb (21, 30) -> pass-through (22, 29), then doorway (22, 30)
        assert_eq!(
            planner.doorway_choke_targets(act(22, 32), act(20, 24), act(21, 30), mask::PLAYER_PATH, &[]),
            vec![act(22, 29), act(22, 30)]
        );
        // Exit clip: (20, 24) -> (22, 32) clips left jamb (21, 30) -> pass-through (22, 31), then doorway (22, 30)
        assert_eq!(
            planner.doorway_choke_targets(act(20, 24), act(22, 32), act(21, 30), mask::PLAYER_PATH, &[]),
            vec![act(22, 31), act(22, 30)]
        );
        // Ordinary wall (not a 1-cell chokepoint): returns empty
        assert!(planner.doorway_choke_targets(act(18, 22), act(14, 22), act(16, 22), mask::PLAYER_PATH, &[]).is_empty());
    }
}
