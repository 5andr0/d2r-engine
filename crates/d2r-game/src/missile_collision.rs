//! Missile collision and hit rules. This is a CPU library: no rendering, no audio, no windows.
//!
//! Evidence page: `wiki/Technical/Missile collision.md`. Every rule below carries one of these labels:
//! * **SOURCE**: the classic game logic (D2MOO 1.10f reconstruction, MIT, pinned commit 2eef3a65) or the
//!   installed `missiles.txt` table.
//! * **EMULATED**: D2R client behaviour confirmed against reference tests.
//! * **HYPOTHESIS**: assumed but not proven.
//! * **UNRESOLVED**: open.
//! * **AUTHORED**: a value we chose. The only one is [`UnknownPolicy`].
//!
//! Any claim that D2R does the same as the classic game is a HYPOTHESIS unless it is labelled EMULATED.
//!
//! Pipeline:
//! 1. Parse rows with [`MissileRow::from_tsv`].
//! 2. Aim with [`aim_q12`] or [`aim_to_cell_q12`].
//! 3. Step one 25 Hz tick at a time with [`MissileTracer::tick`], or run to the first contact with [`trace`].
//! 4. [`hit_result`] says what the tables make the game do at that contact (wall, range end or unit):
//!    whether the missile is removed, which server and client hit functions run, the explosion missile,
//!    the client hit sub-missiles, the hit sound and the owner-stop end event.
//!
//! Grid: [`CollisionGrid`] (BMCOL). One cell is one sub-tile. A missile's Q16 position `(x, y)` lies in
//! cell `(x >> 16, y >> 16)`, which is world `(x, z)` = 2 HD units per cell, the same mapping as
//! `walkability`. The classic room code copies the DT1 sub-tile flag bytes straight into the collision
//! mask (SOURCE, D2Collision.cpp), so the grid flag bits are the collision-mask bits of [`mask`].
//!
//! Units: the tracer hands every newly entered cell to a caller probe ([`UnitProbe`]). That is the hook
//! for unit collision. Unit collision itself is not implemented here; [`UnitProbe`] lists what the tables
//! require.

use crate::skills::Tsv;
use crate::walkability::CollisionGrid;

/// Collision-mask bits (SOURCE, D2MOO `D2Collision.h`). The low byte equals the DT1 sub-tile flag byte.
pub mod mask {
    pub const WALL: u16 = 0x1;
    pub const VISIBLE: u16 = 0x2;
    pub const MISSILE_BARRIER: u16 = 0x4;
    pub const NOPLAYER: u16 = 0x8;
    pub const PRESET: u16 = 0x10;
    pub const BLANK: u16 = 0x20;
    pub const MISSILE: u16 = 0x40;
    pub const PLAYER: u16 = 0x80;
    pub const MONSTER: u16 = 0x100;
    pub const OBJECT: u16 = 0x400;
    pub const DOOR: u16 = 0x800;
    pub const NO_PATH: u16 = 0x1000;
    /// Returned for a sub-tile that lies in no room (`COLLIDE_MASK_INVALID`). It is not filtered by the test mask.
    pub const INVALID: u16 = BLANK | MISSILE_BARRIER | VISIBLE | WALL;
    pub const ALL: u16 = 0xFFFF;
    /// Bits that stop a missile path step (Step.cpp: `COLLIDE_WALL | COLLIDE_MISSILE_BARRIER`).
    pub const STOP: u16 = WALL | MISSILE_BARRIER;
}

/// Server tick rate. The classic server runs at 25 Hz, and the D2R client expiry also counts 40 ms per tick
/// (EMULATED).
pub const TICKS_PER_SECOND: u32 = 25;
/// `PATH_MAX_STEP_LEN` (SOURCE, Step.cpp): the step ends at the full vector after this many newly entered
/// sub-tiles.
pub const MAX_SAVED_STEPS: usize = 10;
/// HD world units per sub-tile, the same as `walkability::CELL_HD_UNITS`.
pub const HD_UNITS_PER_CELL: f64 = 2.0;

/// Move-test mask per `CollideType` (SOURCE, MissMode.cpp `gtMissileCollisionModes`, set by
/// `PATH_SetMoveTestCollisionMask` in Missiles.cpp).
///
/// All seven Sorceress skill missiles use type 3, MONSTER|PLAYER|MISSILE_BARRIER (0x184). Their mask has no
/// [`mask::WALL`], so a cell that only blocks walking (DT1 0x1 and/or 0x8) does not stop them. Only
/// 0x4 does. Types 0 and 4 have no mask, and 9 and up are outside the table (UNRESOLVED), so they return 0 too.
pub const fn move_test_mask(collide_type: u8) -> u16 {
    use mask::*;
    match collide_type {
        1 => PLAYER | MISSILE_BARRIER,
        2 | 5 => MONSTER | MISSILE_BARRIER,
        3 => MONSTER | PLAYER | MISSILE_BARRIER,
        6 => MISSILE_BARRIER,
        7 => MISSILE,
        8 => MONSTER | PLAYER | MISSILE_BARRIER | WALL,
        _ => 0,
    }
}

/// One `missiles.txt` row, restricted to the columns that govern motion, collision and hit (SOURCE).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MissileRow {
    pub name: String,
    pub id: i32,
    pub vel: i32,
    pub max_vel: i32,
    pub accel: i32,
    /// Range is a lifetime in 25 Hz ticks, not a distance.
    pub range: i32,
    /// `Activate`: the unit test only runs once `currentFrame <= Range - Activate` (Missiles.cpp).
    pub activate: i32,
    pub collide_type: u8,
    pub collide_kill: bool,
    pub collide_friend: bool,
    pub last_collide: bool,
    /// `Collision`: the missile leaves its own footprint (`COLLIDE_MISSILE`) in the grid.
    pub collision: bool,
    pub client_col: bool,
    /// `Size`: 0/1 = one sub-tile, 2 = plus shape, 3 = 3x3 box, more = every cell blocks.
    pub size: u8,
    pub always_explode: bool,
    pub explosion: bool,
    pub next_hit: bool,
    pub next_delay: i32,
    pub pierce: bool,
    /// `ToHit`: the hit needs a successful to-hit roll (classic `nToHit`). A failed roll removes the missile
    /// (see `missile_unit_hit`).
    pub to_hit: bool,
    /// `Town`: when this is clear, the server removes the missile in a town room (MissMode.cpp `SrvDoHandler`).
    pub town: bool,
    pub clt_do_func: u16,
    pub srv_do_func: u16,
    pub clt_hit_func: u16,
    pub srv_hit_func: u16,
    pub srv_hit_par: [i32; 3],
    pub clt_hit_par: [i32; 3],
    pub travel_sound: String,
    pub hit_sound: String,
    pub explosion_missile: String,
    pub hit_sub_missiles: Vec<String>,
    pub clt_hit_sub_missiles: Vec<String>,
    /// The damage columns of the cold rules (`missile_unit_hit::missile_cold_lengths`): `Skill` (skills.txt
    /// name; empty = the row's own damage), `EType`, `ELen`, `ELevLen1..3`, `SrcDamage`, `pSrvDmgFunc`, `dParam1`.
    pub skill: String,
    pub etype: String,
    pub elem_len: i32,
    pub elem_lev_len: [i32; 3],
    pub src_damage: i32,
    pub srv_dmg_func: u16,
    pub d_param1: i32,
}

fn int(s: &str) -> i32 {
    s.trim().parse().unwrap_or(0)
}

impl MissileRow {
    /// Reads one row. Missing or empty columns read as 0 or "".
    pub fn from_tsv(t: &Tsv, row: &[String]) -> Self {
        let g = |c: &str| t.get(row, c);
        let i = |c: &str| int(g(c));
        let b = |c: &str| i(c) != 0;
        let list = |prefix: &str, n: usize| -> Vec<String> {
            (1..=n)
                .map(|k| g(&format!("{prefix}{k}")).to_owned())
                .filter(|s| !s.is_empty())
                .collect()
        };
        MissileRow {
            name: g("Missile").to_owned(),
            id: i("*ID"),
            vel: i("Vel"),
            max_vel: i("MaxVel"),
            accel: i("Accel"),
            range: i("Range"),
            activate: i("Activate"),
            collide_type: i("CollideType").clamp(0, 255) as u8,
            collide_kill: b("CollideKill"),
            collide_friend: b("CollideFriend"),
            last_collide: b("LastCollide"),
            collision: b("Collision"),
            client_col: b("ClientCol"),
            size: i("Size").clamp(0, 255) as u8,
            always_explode: b("AlwaysExplode"),
            explosion: b("Explosion"),
            next_hit: b("NextHit"),
            next_delay: i("NextDelay"),
            pierce: b("Pierce"),
            to_hit: b("ToHit"),
            town: b("Town"),
            clt_do_func: i("pCltDoFunc").clamp(0, 65535) as u16,
            srv_do_func: i("pSrvDoFunc").clamp(0, 65535) as u16,
            clt_hit_func: i("pCltHitFunc").clamp(0, 65535) as u16,
            srv_hit_func: i("pSrvHitFunc").clamp(0, 65535) as u16,
            srv_hit_par: [i("sHitPar1"), i("sHitPar2"), i("sHitPar3")],
            clt_hit_par: [i("cHitPar1"), i("cHitPar2"), i("cHitPar3")],
            travel_sound: g("TravelSound").to_owned(),
            hit_sound: g("HitSound").to_owned(),
            explosion_missile: g("ExplosionMissile").to_owned(),
            hit_sub_missiles: list("HitSubMissile", 4),
            clt_hit_sub_missiles: list("CltHitSubMissile", 4),
            skill: g("Skill").to_owned(),
            etype: g("EType").to_owned(),
            elem_len: i("ELen"),
            elem_lev_len: [i("ELevLen1"), i("ELevLen2"), i("ELevLen3")],
            src_damage: i("SrcDamage"),
            srv_dmg_func: i("pSrvDmgFunc").clamp(0, 65535) as u16,
            d_param1: i("dParam1"),
        }
    }

    /// Finds the row whose `Missile` column equals `name`.
    pub fn find(t: &Tsv, name: &str) -> Option<Self> {
        t.rows
            .iter()
            .find(|r| t.get(r, "Missile") == name)
            .map(|r| Self::from_tsv(t, r))
    }

    /// Stored path velocity, `(Vel << 8) * 75 / 100` (EMULATED: D2R speed60, the approved orb port in cast).
    pub fn stored_vel(&self) -> i64 {
        stored_vel(self.vel)
    }

    /// Move-test mask of this row's `CollideType`.
    pub fn move_test_mask(&self) -> u16 {
        move_test_mask(self.collide_type)
    }
}

/// `(Vel << 8) * 75 / 100` (EMULATED: D2R speed60; 1920 / 3456 / 4608 for Vel 10 / 18 / 24).
pub fn stored_vel(vel: i32) -> i64 {
    ((vel as i64) << 8) * 75 / 100
}

/// Q16 sub-tile position of world `(x, z)` (2 HD units per cell, origin at world (0, 0)).
pub fn world_to_q16(x: f32, z: f32) -> [i64; 2] {
    [x, z].map(|v| (v as f64 / HD_UNITS_PER_CELL * 65536.0).floor() as i64)
}

/// World `(x, z)` of a Q16 sub-tile position.
pub fn q16_to_world(p: [i64; 2]) -> [f32; 2] {
    p.map(|v| (v as f64 / 65536.0 * HD_UNITS_PER_CELL) as f32)
}

/// Cell (sub-tile) of a Q16 position.
pub fn cell_of(p: [i64; 2]) -> [i64; 2] {
    p.map(|v| v >> 16)
}

/// `PATH_FP16FitToCenter` (SOURCE): the centre of the sub-tile that holds `v`.
pub fn fit_to_center(v: i64) -> i64 {
    (v & !0xFFFF) + 0x8000
}

/// Aim from `from` toward `to` (both Q16): each component is `trunc(4096 * d / |d|)`, the rounding of the
/// approved orb aims (EMULATED). Returns `[0, 0]` when the two points are equal.
///
/// The crate takes no roots (tests/no_square_root.rs). Each component is therefore the
/// largest `a` in `0..=4096` with `a^2 * |d|^2 <= (4096 * d)^2`, carrying the sign of `d`. This equals the
/// float formula of the orb port, except where the float result would sit within rounding error of an
/// integer. That happens only on the axes, where both give 4096 exactly.
pub fn aim_q12(from: [i64; 2], to: [i64; 2]) -> [i64; 2] {
    let d = [to[0] - from[0], to[1] - from[1]];
    let l2 = d[0] as i128 * d[0] as i128 + d[1] as i128 * d[1] as i128;
    if l2 == 0 {
        return [0, 0];
    }
    d.map(|c| {
        let t = c as i128 * c as i128 * 4096 * 4096;
        let (mut lo, mut hi) = (0i128, 4096i128);
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            if mid * mid * l2 <= t {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        (lo as i64) * c.signum()
    })
}

/// Aim at the centre of `target_cell`, the way the classic path aims at a target sub-tile
/// (`PATH_ToFP16Center`, SOURCE) and the approved orb port does (EMULATED).
pub fn aim_to_cell_q12(from: [i64; 2], target_cell: [i64; 2]) -> [i64; 2] {
    aim_q12(from, target_cell.map(|c| c * 65536 + 0x8000))
}

/// Q16 step of one tick: `floor(dir_q12 * stored_vel / 256)` per axis (EMULATED, all 1180 approved orb steps).
pub fn step_q16(dir_q12: [i64; 2], stored_vel: i64) -> [i64; 2] {
    dir_q12.map(|d| (d * stored_vel).div_euclid(256))
}

/// How to treat a cell whose `known` byte is 0. BMCOL clears `known` for DT1 records that depend on a
/// variant or carry the gate-reject bit.
///
/// AUTHORED. The classic game has no unknown cells, only "no room" (which blocks, [`mask::INVALID`]).
///
/// [`UnknownPolicy::Block`] (the default) closes an unknown cell only for a test mask that contains
/// [`mask::WALL`]: the walk-type tests (CollideType 8, the player gate) stop there, as the player walk gate
/// does. A missile mask without WALL (CollideType 1, 2, 3, 5, 6: every Sorceress skill missile) is stopped
/// only by the missile barrier 0x4 (SOURCE, `gtMissileCollisionModes`), and an unknown cell does not prove
/// one, so the missile tests the cell's known flags as they are. In the
/// game a Fire Bolt flies over the low stones that block walking. A stop on an unknown cell is reported as
/// [`BlockCause::UnknownCell`], so callers can tell it apart from a proven blocker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UnknownPolicy {
    #[default]
    Block,
    /// Use the cell's flags as they are.
    UseFlags,
    /// Every test stops on an unknown cell (the rule before stone; diagnostics only).
    BlockAll,
}

/// Why a cell stopped the missile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockCause {
    /// The cell's own DT1 flags (SOURCE rule).
    Flags,
    /// The cell's `known` byte is 0 and the policy is [`UnknownPolicy::Block`] (AUTHORED).
    UnknownCell,
    /// The cell is outside the grid. This is the classic "no room" case: [`mask::INVALID`] blocks (SOURCE).
    OutsideGrid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blocked {
    /// The cell the missile tried to enter.
    pub cell: [i64; 2],
    /// Accumulated collided mask of the step.
    pub mask: u16,
    pub cause: BlockCause,
}

/// Mask of one cell (`COLLISION_CheckCollisionMask`, SOURCE). Off-grid cells return [`mask::INVALID`]
/// unmasked.
fn point(
    grid: &CollisionGrid,
    c: [i64; 2],
    m: u16,
    pol: UnknownPolicy,
) -> (u16, Option<BlockCause>) {
    let [x, y] = c;
    if x < 0 || y < 0 || x >= grid.width as i64 || y >= grid.height as i64 {
        return (mask::INVALID, Some(BlockCause::OutsideGrid));
    }
    let i = (y * grid.width as i64 + x) as usize;
    let closed = match pol {
        UnknownPolicy::Block => m & mask::WALL != 0,
        UnknownPolicy::BlockAll => true,
        UnknownPolicy::UseFlags => false,
    };
    if grid.known[i] == 0 && closed {
        return (mask::INVALID, Some(BlockCause::UnknownCell));
    }
    let v = grid.flags[i] & m;
    (v, (v & mask::STOP != 0).then_some(BlockCause::Flags))
}

/// `COLLISION_CheckMaskWithSize` (SOURCE): Size 0/1 tests one cell, 2 tests the cell plus its four
/// neighbours, 3 tests a 3x3 box, and anything larger returns [`mask::ALL`].
///
/// Size 2 with an off-grid centre returns the test mask itself, as the classic code does.
pub fn mask_with_size(
    grid: &CollisionGrid,
    c: [i64; 2],
    size: u8,
    m: u16,
    pol: UnknownPolicy,
) -> (u16, Option<BlockCause>) {
    let cells: Vec<[i64; 2]> = match size {
        0 | 1 => return point(grid, c, m, pol),
        2 => {
            if point(grid, c, 0, UnknownPolicy::UseFlags).1 == Some(BlockCause::OutsideGrid) {
                return (m, (m & mask::STOP != 0).then_some(BlockCause::OutsideGrid));
            }
            vec![
                c,
                [c[0] + 1, c[1]],
                [c[0] - 1, c[1]],
                [c[0], c[1] + 1],
                [c[0], c[1] - 1],
            ]
        }
        3 => (-1..=1)
            .flat_map(|dy| (-1..=1).map(move |dx| [c[0] + dx, c[1] + dy]))
            .collect(),
        _ => return (mask::ALL, Some(BlockCause::Flags)),
    };
    let (mut v, mut cause) = (0u16, None);
    for cc in cells {
        let (pv, pc) = point(grid, cc, m, pol);
        v |= pv;
        // Report the strongest cause: off-grid beats unknown, and unknown beats flags.
        cause = match (cause, pc) {
            (Some(BlockCause::OutsideGrid), _) | (_, Some(BlockCause::OutsideGrid)) => {
                Some(BlockCause::OutsideGrid)
            }
            (Some(BlockCause::UnknownCell), _) | (_, Some(BlockCause::UnknownCell)) => {
                Some(BlockCause::UnknownCell)
            }
            (a, b) => a.or(b),
        };
    }
    (v, cause)
}

/// Result of one path step ([`path_step`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathStep {
    /// Position after the step: the full step, or the centre of the last free cell after a stop.
    pub pos: [i64; 2],
    /// Accumulated collided mask (`nCollidedWithMask`).
    pub collided: u16,
    pub blocked: Option<Blocked>,
    /// Newly entered cells that passed the test, in order (the classic "saved steps").
    pub entered: Vec<[i64; 2]>,
}

/// One classic missile path step (SOURCE, D2Common Path/Step.cpp, the missile branch).
///
/// * A zero vector does nothing.
/// * If the destination is in the start cell, nothing is tested.
/// * Otherwise the vector is halved (arithmetic shift on both axes) until each component is at most one
///   cell (65536).
/// * The walk tests only cells it newly enters, with the size footprint. The start cell is never tested.
///   A diagonal move tests only the cell it lands in, so it can cut corners.
/// * A [`mask::STOP`] hit ends the walk at the centre of the last free cell.
/// * After [`MAX_SAVED_STEPS`] entered cells, or on reaching the destination cell, the walk ends at the
///   exact full step.
///
/// HYPOTHESIS: D2R runs the same walk. Only the per-tick vector itself is EMULATED, through [`step_q16`].
pub fn path_step(
    grid: &CollisionGrid,
    pos: [i64; 2],
    v: [i64; 2],
    size: u8,
    test_mask: u16,
    pol: UnknownPolicy,
) -> PathStep {
    let dest = [pos[0] + v[0], pos[1] + v[1]];
    let mut out = PathStep {
        pos: dest,
        collided: 0,
        blocked: None,
        entered: Vec::new(),
    };
    if v == [0, 0] {
        out.pos = pos;
        return out;
    }
    let dest_cell = cell_of(dest);
    let mut cur_cell = cell_of(pos);
    if cur_cell == dest_cell {
        return out;
    }
    // Classic step scaling: halve both components while the x component, then the y component, exceeds 65536.
    let mut s = v;
    for k in 0..2 {
        while s[k].abs() > 65536 {
            s[0] >>= 1;
            s[1] >>= 1;
        }
    }
    let mut cur = pos;
    loop {
        if cur_cell == dest_cell {
            out.pos = dest;
            return out;
        }
        let next = [cur[0] + s[0], cur[1] + s[1]];
        let nc = cell_of(next);
        if nc != cur_cell {
            let (m, cause) = mask_with_size(grid, nc, size, test_mask, pol);
            out.collided |= m;
            if out.collided & mask::STOP != 0 {
                out.pos = cur.map(fit_to_center);
                out.blocked = Some(Blocked {
                    cell: nc,
                    mask: out.collided,
                    cause: cause.unwrap_or(BlockCause::Flags),
                });
                return out;
            }
            out.entered.push(nc);
            if out.entered.len() >= MAX_SAVED_STEPS {
                out.pos = dest;
                return out;
            }
            cur_cell = nc;
        }
        cur = next;
    }
}

/// The cells one classic missile path step newly enters, in order, without any cell test: the walk of
/// [`path_step`] when no cell holds a [`mask::STOP`] bit (SOURCE classic, D2Common Path/Step.cpp: the same
/// vector halving and the same "saved steps").
///
/// * A zero vector, or a destination in the start cell, enters nothing (the step tests no cell).
/// * At most [`MAX_SAVED_STEPS`] cells.
/// * The walk is bounded at 2^n + 1 sub-steps for n halvings (AUTHORED guard against a sub-step overshooting the
///   destination cell; the classic loop has no bound). It changes nothing for a walk that reaches the
///   destination cell.
///
/// For a path whose walls were already applied (for example Charged Bolt `wall_stop` on the same walk), these are
/// the cells the classic unit test of that update looks at. HYPOTHESIS: D2R runs the same walk.
pub fn entered_cells(pos: [i64; 2], v: [i64; 2]) -> Vec<[i64; 2]> {
    let mut out = Vec::new();
    if v == [0, 0] {
        return out;
    }
    let dest_cell = cell_of([pos[0] + v[0], pos[1] + v[1]]);
    let mut cur_cell = cell_of(pos);
    let mut s = v;
    let mut halvings = 0u32;
    for k in 0..2 {
        while s[k].abs() > 65536 {
            s[0] >>= 1;
            s[1] >>= 1;
            halvings += 1;
        }
    }
    let bound = (1u64 << halvings.min(40)) + 1;
    let mut cur = pos;
    let mut n = 0u64;
    while cur_cell != dest_cell && n < bound {
        let next = [cur[0] + s[0], cur[1] + s[1]];
        let nc = cell_of(next);
        if nc != cur_cell {
            out.push(nc);
            if out.len() >= MAX_SAVED_STEPS {
                break;
            }
            cur_cell = nc;
        }
        cur = next;
        n += 1;
    }
    out
}

/// `COLLISION_CheckMaskWithSizeXY` (SOURCE, D2MOO 2eef3a65 D2Collision.cpp 346): both sizes at most 1 test one cell
/// (`COLLISION_CheckCollisionMask`); otherwise the box `COLLISION_CreateBoundingBox` (left = x - sx / 2, right =
/// left + sx - 1, the same on y) is ORed cell by cell. A box corner in no room gives [`mask::INVALID`] (the
/// classic recursive box walk returns `COLLIDE_MASK_INVALID` without a room); here every off-grid cell of the box
/// adds [`mask::INVALID`], which blocks the same way.
pub fn mask_with_size_xy(
    grid: &CollisionGrid,
    c: [i64; 2],
    size_x: u32,
    size_y: u32,
    m: u16,
    pol: UnknownPolicy,
) -> (u16, Option<BlockCause>) {
    if size_x <= 1 && size_y <= 1 {
        return point(grid, c, m, pol);
    }
    let left = c[0] - i64::from(size_x / 2);
    let bottom = c[1] - i64::from(size_y / 2);
    let (mut v, mut cause) = (0u16, None);
    for y in bottom..bottom + i64::from(size_y.max(1)) {
        for x in left..left + i64::from(size_x.max(1)) {
            let (pv, pc) = point(grid, [x, y], m, pol);
            v |= pv;
            cause = match (cause, pc) {
                (Some(BlockCause::OutsideGrid), _) | (_, Some(BlockCause::OutsideGrid)) => Some(BlockCause::OutsideGrid),
                (Some(BlockCause::UnknownCell), _) | (_, Some(BlockCause::UnknownCell)) => Some(BlockCause::UnknownCell),
                (a, b) => a.or(b),
            };
        }
    }
    (v, cause)
}

/// The mask of `SKILLS_IsMissileTargetPositionClear` (SOURCE, D2MOO Skills.cpp 4066): `COLLIDE_WALL |
/// COLLIDE_MISSILE_BARRIER` (the literal 5).
pub const TARGET_CLEAR_MASK: u16 = mask::WALL | mask::MISSILE_BARRIER;

/// `SKILLS_IsMissileTargetPositionClear` (SOURCE, D2MOO Skills.cpp 4066): the target sub-tile is clear when
/// [`mask_with_size_xy`] with the missile's `Size` on both axes meets none of [`TARGET_CLEAR_MASK`]. Fire Wall's
/// `SKILLS_SrvDo024_FireWall` (SkillSor.cpp 714) returns 0 when it is not clear, so `SKILLS_ExecuteSkill` builds no
/// wall and consumes no mana. A zero target coordinate or a caster in no room is also "not clear" in the classic
/// code; the host has no such case (one stitched grid). The mask holds WALL, so an unknown cell is closed under
/// [`UnknownPolicy::Block`] (AUTHORED). D2R parity: HYPOTHESIS.
pub fn target_position_clear(grid: &CollisionGrid, cell: [i64; 2], size: u32, pol: UnknownPolicy) -> Result<(), Blocked> {
    match mask_with_size_xy(grid, cell, size, size, TARGET_CLEAR_MASK, pol) {
        (0, _) => Ok(()),
        (m, cause) => Err(Blocked { cell, mask: m, cause: cause.unwrap_or(BlockCause::Flags) }),
    }
}

/// skills.txt `LineOfSight` -> the collision mask of the start-time ray (SOURCE, D2MOO Skills.cpp 2413-2457
/// `SKILLS_StartSkill`; masks from D2Collision.h). `Ok(None)` = no test (0). A value outside 0..=5 makes the
/// classic start return 0 (the skill does not start), reported as `Err`.
///
/// | value | mask |
/// |---|---|
/// | 1 | MISSILE_BARRIER (0x0004) |
/// | 2 | `COLLIDE_MASK_PLAYER_PATH` = WALL, NOPLAYER, OBJECT, DOOR, NO_PATH (0x1c09) |
/// | 3 | PLAYER, MONSTER (0x0180) |
/// | 4 | `COLLIDE_MASK_PLAYER_FLYING` = DOOR, MISSILE_BARRIER (0x0804) |
/// | 5 | `COLLIDE_MASK_RADIAL_BARRIER` = DOOR, MISSILE_BARRIER, WALL (0x0805) |
///
/// The start then calls `D2Common_11026` = `COLLISION_RayTrace(room, target, caster, mask) == 0` (D2Skills.cpp
/// 3309): the Bresenham ray runs from the target (the target unit, else the path's first point; skipped when a
/// coordinate is 0) to the caster, both cells included. A collision fails the start: no start or do function, no
/// mana. The viewer's port of that ray is `map_monsters::collision_ray_trace`.
pub const fn skill_los_mask(line_of_sight: i32) -> Result<Option<u16>, i32> {
    use mask::*;
    match line_of_sight {
        0 => Ok(None),
        1 => Ok(Some(MISSILE_BARRIER)),
        2 => Ok(Some(WALL | NOPLAYER | OBJECT | DOOR | NO_PATH)),
        3 => Ok(Some(PLAYER | MONSTER)),
        4 => Ok(Some(DOOR | MISSILE_BARRIER)),
        5 => Ok(Some(DOOR | MISSILE_BARRIER | WALL)),
        other => Err(other),
    }
}

/// The path of a child-laying maker missile (`MISSMODE_SrvDo06_MoltenBoulder_FireWallMaker`), see [`maker_walk`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MakerWalk {
    /// (update index from 0, Q16 position) of each child, in order.
    pub births: Vec<(i32, [i64; 2])>,
    /// The update whose step met a [`mask::STOP`] bit, and the blocked cell. The maker is removed there.
    pub stop: Option<(i32, Blocked)>,
}

/// A child-laying maker over `range` updates (SOURCE, D2MOO MissMode.cpp 862 `MISSMODE_SrvDo06` and 663
/// `MISSMODE_HandleMissileCollision`; Step.cpp the path step):
///
/// 1. When the previous step completed normally and saved at least one newly entered sub-tile (`D2Common_10234`,
///    the path's changed-cell flag), one child is created at the current position.
/// 2. The maker steps ([`path_step`] with its `Size` and its CollideType move-test mask; `firewallmaker` is
///    CollideType 8 = WALL, MISSILE_BARRIER, PLAYER, MONSTER).
/// 3. The frame counts down; at 0 the maker expires.
/// 4. A step whose collided mask has WALL or MISSILE_BARRIER (`nFlags & 5`) returns 2: the maker is removed. That
///    step set no changed-cell flag, so it lays no child.
///
/// On a grid without blocking cells this equals the open-path port `firewall::maker` (the step vector is at
/// most one sub-tile, so the changed flag is the cell change). D2R: the native crossing helper sets the
/// changed-cell bit only on a normal completion, and a blocked step returns early on another path (EMULATED);
/// that the D2R maker is then removed: HYPOTHESIS. Unit cells
/// do not stop the maker (no unit collision mode), and the host grid has no unit bits.
pub fn maker_walk(
    grid: &CollisionGrid,
    start_q16: [i64; 2],
    step: [i64; 2],
    range: i32,
    size: u8,
    test_mask: u16,
    pol: UnknownPolicy,
) -> MakerWalk {
    let mut out = MakerWalk::default();
    let mut pos = start_q16;
    let mut changed = false;
    for k in 0..range.max(0) {
        if changed {
            out.births.push((k, pos));
        }
        let s = path_step(grid, pos, step, size, test_mask, pol);
        if let Some(b) = s.blocked {
            out.stop = Some((k, b));
            break;
        }
        changed = !s.entered.is_empty();
        pos = s.pos;
    }
    out
}

/// A unit that the caller's probe reports as hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnitHit {
    pub cell: [i64; 2],
    /// The caller's id for the unit.
    pub unit: u32,
}

/// What the probe is asked: is there a unit to hit in `cell`?
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnitQuery {
    pub tick: u32,
    pub cell: [i64; 2],
    /// Footprint size from the row (`Size`).
    pub size: u8,
    /// Mode mask: [`move_test_mask`] of `CollideType`. Type 3 asks for monsters or players.
    /// `UnitContact::probe` looks for a unit only when a living unit with a bit of this mask marks the missile
    /// footprint (unitmask, SOURCE classic `MISSMODE_HandleMissileCollision`; see
    /// `missile_unit_hit::unit_bits_at`).
    pub mode_mask: u16,
}

/// Unit-collision hook. It is called for each newly entered cell of a tick, in order, after the step was
/// not stopped and the missile did not expire. This follows the classic per-tick order (SOURCE, MissMode.cpp
/// `HandleMissileCollision`):
/// 1. Step.
/// 2. Expiry.
/// 3. Wall / missile-barrier removal.
/// 4. Unit test over the saved steps, only while `currentFrame <= Range - Activate`.
///
/// The server guards (`CollideFriend`, the owner / last-collide unit, `NextHit`/`NextDelay`, `Pierce`, `ToHit`)
/// are implemented in [`crate::missile_unit_hit`]: `UnitContact::probe` is a ready probe over a unit list,
/// and `fly` keeps a missile going through the hits it survives. Return `Some` whenever the hit handler ran
/// (the classic ends the tick's unit test there, even when the missile survives).
///
/// Whether the missile survives a plain hit is also in [`hit_result`] with [`EndKind::Unit`].
pub type UnitProbe<'a> = &'a mut dyn FnMut(UnitQuery) -> Option<UnitHit>;

/// How a missile's flight ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The step was stopped by a wall/missile barrier, an off-grid cell or an unknown cell (policy). The
    /// position is the centre of the last free cell.
    Barrier(Blocked),
    /// The lifetime ran out (Range ticks). Expiry is checked before the barrier removal in the same tick
    /// (SOURCE), so a barrier met on the last tick is reported here as `barrier_same_tick`.
    RangeEnd { barrier_same_tick: Option<Blocked> },
    /// The caller's probe reported a unit.
    Unit(UnitHit),
}

impl End {
    pub fn kind(&self) -> EndKind {
        match self {
            End::Barrier(_) => EndKind::Barrier,
            End::RangeEnd { .. } => EndKind::RangeEnd,
            End::Unit(_) => EndKind::Unit,
        }
    }
}

/// [`End`] without its payload, the input of [`hit_result`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EndKind {
    Barrier,
    RangeEnd,
    Unit,
}

/// A contact: when and where the flight ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Contact {
    /// 25 Hz tick of the contact. Tick 1 is the first step after spawn.
    pub tick: u32,
    pub pos_q16: [i64; 2],
    pub end: End,
}

impl Contact {
    /// Seconds after spawn: `tick / 25`.
    pub fn time_s(&self) -> f64 {
        self.tick as f64 / TICKS_PER_SECOND as f64
    }
    /// World `(x, z)` of the contact (2 HD units per cell). This is the hit point for effects and the hit sound.
    pub fn world(&self) -> [f32; 2] {
        q16_to_world(self.pos_q16)
    }
}

/// Result of one tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TickOutcome {
    /// Still flying. Holds the position after the tick.
    Moving([i64; 2]),
    Ended(Contact),
}

/// Deterministic per-tick missile motion and collision on a [`CollisionGrid`].
///
/// Motion is EMULATED: stored velocity, Q12 aim and Q16 step are the approved orb port. `Accel` is applied
/// on every 5th tick, clamped to `[0, MaxVel << 8]`, as in the approved Frost Nova trace. Collision is the
/// SOURCE classic step (HYPOTHESIS for D2R).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissileTracer {
    pub pos: [i64; 2],
    pub dir_q12: [i64; 2],
    pub stored_vel: i64,
    pub accel: i64,
    pub max_vel: i64,
    pub accel_counter: u32,
    /// Remaining lifetime (`currentFrame`).
    pub frame: i32,
    /// The unit test runs while `frame <= activate_frame`.
    pub activate_frame: i32,
    pub size: u8,
    pub test_mask: u16,
    pub policy: UnknownPolicy,
    pub tick: u32,
    pub done: bool,
}

impl MissileTracer {
    /// Starts at `start` (Q16) along `dir_q12` with the row's velocity, Range, Size and CollideType.
    /// `range_override` replaces `Range` when a skill sets the lifetime itself.
    pub fn new(
        row: &MissileRow,
        start: [i64; 2],
        dir_q12: [i64; 2],
        range_override: Option<i32>,
        policy: UnknownPolicy,
    ) -> Self {
        let range = range_override.unwrap_or(row.range);
        MissileTracer {
            pos: start,
            dir_q12,
            stored_vel: row.stored_vel(),
            accel: row.accel as i64,
            max_vel: (row.max_vel.max(row.vel) as i64) << 8,
            accel_counter: 0,
            frame: range,
            activate_frame: range - row.activate,
            size: row.size,
            test_mask: row.move_test_mask(),
            policy,
            tick: 0,
            done: false,
        }
    }

    /// Advances one 25 Hz tick: step, expiry, barrier removal, then unit probe (SOURCE order).
    pub fn tick(&mut self, grid: &CollisionGrid, mut probe: Option<UnitProbe<'_>>) -> TickOutcome {
        if self.done {
            return TickOutcome::Moving(self.pos);
        }
        self.tick += 1;
        if self.accel != 0 {
            self.accel_counter += 1;
            if self.accel_counter >= 5 {
                self.stored_vel = (self.stored_vel + self.accel).clamp(0, self.max_vel);
                self.accel_counter = 0;
            }
        }
        let v = step_q16(self.dir_q12, self.stored_vel);
        let step = path_step(grid, self.pos, v, self.size, self.test_mask, self.policy);
        self.pos = step.pos;
        self.frame -= 1;
        let end = if self.frame <= 0 {
            Some(End::RangeEnd {
                barrier_same_tick: step.blocked,
            })
        } else if let Some(b) = step.blocked {
            Some(End::Barrier(b))
        } else if self.frame <= self.activate_frame {
            probe.as_mut().and_then(|p| {
                step.entered.iter().find_map(|&cell| {
                    p(UnitQuery {
                        tick: self.tick,
                        cell,
                        size: self.size,
                        mode_mask: self.test_mask,
                    })
                    .map(End::Unit)
                })
            })
        } else {
            None
        };
        match end {
            Some(end) => {
                // A unit hit only ends the flight when hit_result says the missile is removed. That is the
                // caller's decision, so the tracer stays usable after a unit contact.
                self.done = !matches!(end, End::Unit(_));
                TickOutcome::Ended(Contact {
                    tick: self.tick,
                    pos_q16: self.pos,
                    end,
                })
            }
            None => TickOutcome::Moving(self.pos),
        }
    }
}

/// Runs a missile from `start` along `dir_q12` until its first contact (barrier, range end or probe unit).
pub fn trace(
    grid: &CollisionGrid,
    row: &MissileRow,
    start: [i64; 2],
    dir_q12: [i64; 2],
    policy: UnknownPolicy,
    mut probe: Option<UnitProbe<'_>>,
) -> Contact {
    let mut t = MissileTracer::new(row, start, dir_q12, None, policy);
    loop {
        // Reborrow the probe for one tick; a trait object behind `&mut` may shorten its lifetime.
        let p: Option<UnitProbe<'_>> = match probe.as_mut() {
            Some(p) => Some(&mut **p),
            None => None,
        };
        if let TickOutcome::Ended(c) = t.tick(grid, p) {
            return c;
        }
    }
}

/// Evidence label of a hit-result field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label {
    Source,
    Emulated,
    Hypothesis,
    Unresolved,
    Approved,
}

/// A missile row to spawn at the contact point. `hd_key` is the key to look up in
/// `data/hd/missiles/missiles.json`: the HD client inserts `_` before trailing digits (EMULATED).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spawn {
    pub name: String,
    pub hd_key: String,
}

impl Spawn {
    pub fn new(name: &str) -> Self {
        Spawn {
            name: name.to_owned(),
            hd_key: hd_missile_key(name),
        }
    }
}

/// `fireexplosion2` → `fireexplosion_2`, `freezingarrowexp1` → `freezingarrowexp_1`, `fireexplode` stays as it
/// is (EMULATED HD name normalisation).
pub fn hd_missile_key(name: &str) -> String {
    let head = name.trim_end_matches(|c: char| c.is_ascii_digit());
    if head.len() == name.len() || head.is_empty() || head.ends_with('_') {
        return name.to_owned();
    }
    format!("{head}_{}", &name[head.len()..])
}

/// What the tables make the game do at a contact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HitResult {
    pub kind: EndKind,
    /// The missile unit is removed.
    pub removed: bool,
    /// Server hit function (`pSrvHitFunc`) run at this contact, with `sHitPar`.
    pub server_hit_func: Option<u16>,
    /// `HitSubMissile1-4` that the server hit function may spawn. The function decides count and placement
    /// (for Frozen Orb `sHitPar1` 4 gives 16 shards, approved).
    pub server_hit_sub_missiles: Vec<Spawn>,
    /// The client hit dispatcher runs at this contact.
    pub client_dispatch: bool,
    /// Specialised client hit function (`pCltHitFunc`), run first by the dispatcher, with `cHitPar`.
    pub client_hit_func: Option<u16>,
    pub client_hit_par: [i32; 3],
    /// `CltHitSubMissile1-4` that the client hit function spawns. Count and pattern are per function:
    /// Fire Ball client hit 1 gives a disc of 29, Glacial Spike client hit 14 gives 1 + 3 or 4 (EMULATED).
    pub client_hit_sub_missiles: Vec<Spawn>,
    /// `ExplosionMissile`, the one main explosion the dispatcher requests (client only; the classic server never
    /// reads it).
    pub explosion: Option<Spawn>,
    /// `HitSound` row (sounds.txt) to play at the contact point.
    pub hit_sound: Option<String>,
    /// The flying missile's own effect entity is stopped, so its particle end events fire (Ice Bolt's
    /// approved expiry burst). Impact entities use `hardKillOnDestroy=false`, so living particles finish.
    pub owner_stop_end_event: bool,
    /// Label of each field above, by field name.
    pub evidence: Vec<(&'static str, Label, &'static str)>,
}

/// Hit result of `row` for a contact of kind `kind` (barrier, range end or unit).
///
/// Server side, SOURCE classic (MissMode.cpp):
/// * Barrier: the missile is removed without the server hit handler (`nFlags & 5 → return 2`).
/// * RangeEnd: `SrvDmgHitHandler(null, force)` runs `pSrvHitFunc` and removes the missile.
/// * Unit: removal follows `CollideKill`, unless `pSrvHitFunc` replaces the result:
///   - function 1 (Fire Ball) returns 1;
///   - 13 (Glacial Spike) returns 1 or 3;
///   - 29 (Frozen Orb) returns 2 while frames remain;
///   - other functions are UNRESOLVED and fall back to CollideKill.
///
/// Client side:
/// * RangeEnd: the hit dispatcher runs only when `AlwaysExplode` is set. Otherwise the missile is deleted with
///   no explosion (EMULATED).
/// * Unit: the dispatcher runs (EMULATED).
/// * Barrier: the dispatcher runs when `ClientCol` is set (HYPOTHESIS: an emulated contact return reaches the
///   dispatcher even without AlwaysExplode, but no wall capture exists).
///
/// The dispatcher runs `pCltHitFunc` first (with the `CltHitSubMissile*` rows), then requests
/// `ExplosionMissile` (EMULATED). Whether the dispatcher itself plays `HitSound` is UNRESOLVED. We pair the
/// sound with the dispatch and label it HYPOTHESIS for barriers.
pub fn hit_result(row: &MissileRow, kind: EndKind) -> HitResult {
    let mut ev: Vec<(&'static str, Label, &'static str)> = Vec::new();
    let srv = (row.srv_hit_func > 0).then_some(row.srv_hit_func);
    let (removed, server_hit_func) = match kind {
        EndKind::Barrier => {
            ev.push((
                "removed",
                Label::Source,
                "barrier step mask & (WALL|MISSILE_BARRIER): removed, no server hit handler",
            ));
            (true, None)
        }
        EndKind::RangeEnd => {
            ev.push((
                "removed",
                Label::Source,
                "expiry: server hit handler with force, removed",
            ));
            (true, srv)
        }
        EndKind::Unit => {
            let removed = match row.srv_hit_func {
                0 => row.collide_kill,
                1 | 13 => true,
                29 => false,
                _ => row.collide_kill,
            };
            let label = if matches!(row.srv_hit_func, 0 | 1 | 13 | 29) {
                Label::Source
            } else {
                Label::Unresolved
            };
            ev.push((
                "removed",
                label,
                "unit: CollideKill, replaced by the server hit function result where known",
            ));
            (removed, srv)
        }
    };
    if server_hit_func.is_some() {
        ev.push((
            "server_hit_func",
            Label::Source,
            "pSrvHitFunc runs with sHitPar",
        ));
    }
    let (client_dispatch, label) = match kind {
        EndKind::RangeEnd => (row.always_explode, Label::Emulated),
        EndKind::Unit => (true, Label::Emulated),
        EndKind::Barrier => (row.client_col, Label::Hypothesis),
    };
    ev.push((
        "client_dispatch",
        label,
        "client hit dispatcher: AlwaysExplode at expiry, always on unit, ClientCol at barrier",
    ));
    let client_hit_func = (client_dispatch && row.clt_hit_func > 0).then_some(row.clt_hit_func);
    let client_hit_sub_missiles: Vec<Spawn> = if client_hit_func.is_some() {
        row.clt_hit_sub_missiles
            .iter()
            .map(|n| Spawn::new(n))
            .collect()
    } else {
        Vec::new()
    };
    let explosion = (client_dispatch && !row.explosion_missile.is_empty())
        .then(|| Spawn::new(&row.explosion_missile));
    if explosion.is_some() || !client_hit_sub_missiles.is_empty() {
        ev.push((
            "explosion",
            Label::Emulated,
            "dispatcher: pCltHitFunc sub-missiles first, then one ExplosionMissile request",
        ));
    }
    let hit_sound = (client_dispatch && !row.hit_sound.is_empty()).then(|| row.hit_sound.clone());
    if hit_sound.is_some() {
        ev.push((
            "hit_sound",
            Label::Hypothesis,
            "HitSound at the contact point; who plays it in D2R is UNRESOLVED",
        ));
    }
    let server_hit_sub_missiles: Vec<Spawn> = if server_hit_func.is_some() {
        row.hit_sub_missiles.iter().map(|n| Spawn::new(n)).collect()
    } else {
        Vec::new()
    };
    let owner_stop_end_event = removed;
    ev.push((
        "owner_stop_end_event",
        Label::Approved,
        "missile entity stops with its removal; Ice Bolt expiry62 end burst approved",
    ));
    HitResult {
        kind,
        removed,
        server_hit_func,
        server_hit_sub_missiles,
        client_dispatch,
        client_hit_func,
        client_hit_par: row.clt_hit_par,
        client_hit_sub_missiles,
        explosion,
        hit_sound,
        owner_stop_end_event,
        evidence: ev,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthetic BMCOL grid: all cells known and open, then `set` overrides `(x, y, flags, known)`.
    fn grid(w: u32, h: u32, set: &[(u32, u32, u8, u8)]) -> CollisionGrid {
        let n = (w * h) as usize;
        let (mut flags, mut known) = (vec![0u8; n], vec![1u8; n]);
        for &(x, y, f, k) in set {
            flags[(y * w + x) as usize] = f;
            known[(y * w + x) as usize] = k;
        }
        let mut b = b"BMCOL151".to_vec();
        b.extend(w.to_le_bytes());
        b.extend(h.to_le_bytes());
        b.extend(flags);
        b.extend(known);
        CollisionGrid::from_bmcol(&b).unwrap()
    }

    /// Synthetic rows. The values are those of the 3.3 `missiles.txt` (SOURCE); the GameFiles test
    /// `tests/missile_collision_rows.rs` checks them against the installed table.
    const HEADER: &str = "Missile\t*ID\tpCltDoFunc\tpCltHitFunc\tpSrvDoFunc\tpSrvHitFunc\tsHitPar1\tcHitPar1\tcHitPar2\tVel\tMaxVel\tAccel\tRange\tActivate\tCollideType\tCollideKill\tLastCollide\tCollision\tClientCol\tSize\tAlwaysExplode\tExplosion\tNextHit\tTravelSound\tHitSound\tExplosionMissile\tHitSubMissile1\tCltHitSubMissile1\tCltHitSubMissile2";
    const ROWS: &[&str] = &[
        "firebolt\t58\t1\t\t1\t\t\t\t\t20\t20\t\t50\t0\t3\t1\t1\t\t1\t1\t\t\t\tsorceress_firebolt_1\tsorceress_firebolt_impact_1\tfireexplode\t\t\t",
        "icebolt\t59\t1\t\t1\t\t\t\t\t12\t12\t\t50\t0\t3\t1\t1\t\t1\t1\t\t\t\tsorceress_icebolt_1\timpact_cold_1\ticeexplode\t\t\t",
        "fireball\t62\t1\t1\t1\t1\t0\t3\t1\t20\t20\t\t50\t0\t3\t1\t1\t\t1\t1\t\t\t\tsorceress_fireball_1\tsorceress_fireball_impact_1\texplodingarrowexp\t\tfireexplosion2\t",
        "glacialspike\t96\t1\t14\t1\t13\t\t\t\t16\t16\t\t40\t0\t3\t1\t1\t\t1\t1\t\t\t\tsorceress_glacialspike_1\tsorceress_iceblast_impact_1\t\t\tfreezingarrowexp1\tfreezingarrowexp2",
        "frostnova\t119\t1\t10\t1\t\t\t\t\t24\t24\t-1000\t14\t0\t3\t\t1\t\t1\t1\t\t\t1\tsorceress_frostnova\t\t\t\t\t",
        "frozenorb\t260\t19\t30\t15\t29\t4\t4\t\t10\t10\t\t30\t0\t3\t\t1\t\t1\t1\t1\t\t\t\t\t\tfrozenorbnova\tfrozenorbnova\t",
        "walker\t9000\t1\t\t1\t\t\t\t\t20\t20\t\t50\t0\t8\t1\t1\t\t1\t1\t\t\t\t\t\t\t\t\t",
    ];

    fn row(name: &str) -> MissileRow {
        let text = std::iter::once(HEADER)
            .chain(ROWS.iter().copied())
            .collect::<Vec<_>>()
            .join("\n");
        MissileRow::find(&Tsv::parse(text.as_bytes()), name).unwrap()
    }

    fn centre(x: i64, y: i64) -> [i64; 2] {
        [x * 65536 + 0x8000, y * 65536 + 0x8000]
    }

    const EAST: [i64; 2] = [4096, 0];

    #[test]
    fn rows_parse_and_masks() {
        let fb = row("firebolt");
        assert_eq!((fb.vel, fb.range, fb.collide_type, fb.size), (20, 50, 3, 1));
        assert!(fb.collide_kill && fb.client_col && !fb.always_explode);
        assert_eq!(fb.stored_vel(), 3840);
        assert_eq!(move_test_mask(3), 0x184);
        assert_eq!(
            move_test_mask(3) & mask::WALL,
            0,
            "CollideType 3 does not test walk walls"
        );
        assert_eq!(move_test_mask(8) & mask::STOP, mask::STOP);
        assert_eq!(step_q16(EAST, fb.stored_vel()), [61440, 0]);
        assert_eq!(row("frozenorb").stored_vel(), 1920);
    }

    /// A Fire Bolt into a missile-barrier cell stops at the centre of the last free cell, on the exact tick.
    #[test]
    fn wall_stops_at_exact_subcell() {
        let g = grid(16, 4, &[(8, 1, 0x4, 1)]);
        let c = trace(
            &g,
            &row("firebolt"),
            centre(2, 1),
            EAST,
            UnknownPolicy::Block,
            None,
        );
        // x = 163840 + 61440 n reaches cell 8 (524288) first at n = 6.
        assert_eq!(c.tick, 6);
        assert_eq!(c.pos_q16, centre(7, 1));
        assert_eq!(
            c.end,
            End::Barrier(Blocked {
                cell: [8, 1],
                mask: 0x4,
                cause: BlockCause::Flags
            })
        );
        assert_eq!(c.world(), [15.0, 3.0]);
        assert!((c.time_s() - 0.24).abs() < 1e-12);
    }

    /// Walk-blocking cells (DT1 0x1 wall, 0x8 no-player) do not stop CollideType 3. 0x4 does. A CollideType 8
    /// row (mask includes WALL) is stopped by 0x1. This is proven from the flags and the mode table.
    #[test]
    fn walk_blocking_passes_missile_blocking_stops() {
        let walk = grid(
            80,
            3,
            &[(5, 1, 0x1, 1), (6, 1, 0x8, 1), (7, 1, 0x1 | 0x8 | 0x2, 1)],
        );
        let c = trace(
            &walk,
            &row("icebolt"),
            centre(2, 1),
            EAST,
            UnknownPolicy::Block,
            None,
        );
        assert_eq!(
            c.end,
            End::RangeEnd {
                barrier_same_tick: None
            }
        );
        let mb = grid(80, 3, &[(5, 1, 0x4, 1)]);
        assert!(matches!(
            trace(
                &mb,
                &row("icebolt"),
                centre(2, 1),
                EAST,
                UnknownPolicy::Block,
                None
            )
            .end,
            End::Barrier(_)
        ));
        let c8 = trace(
            &walk,
            &row("walker"),
            centre(2, 1),
            EAST,
            UnknownPolicy::Block,
            None,
        );
        assert_eq!(
            c8.end,
            End::Barrier(Blocked {
                cell: [5, 1],
                mask: 0x1,
                cause: BlockCause::Flags
            })
        );
        assert_eq!(c8.pos_q16, centre(4, 1));
    }

    /// No blocker: the flight ends after Range ticks at the exact full-step position.
    #[test]
    fn range_end_without_hit() {
        let g = grid(64, 3, &[]);
        let ib = row("icebolt");
        let c = trace(&g, &ib, centre(2, 1), EAST, UnknownPolicy::Block, None);
        let step = step_q16(EAST, ib.stored_vel())[0];
        assert_eq!(c.tick, 50);
        assert_eq!(c.pos_q16, [centre(2, 1)[0] + 50 * step, centre(2, 1)[1]]);
        assert_eq!(
            c.end,
            End::RangeEnd {
                barrier_same_tick: None
            }
        );
        assert!((c.time_s() - 2.0).abs() < 1e-12);
        // Ice Bolt: 28.125 HD units per second, 56.25 units in 2 s (wiki).
        assert!((c.world()[0] - q16_to_world(centre(2, 1))[0] - 56.25).abs() < 0.01);
    }

    /// Expiry is checked before the barrier removal in the same tick.
    #[test]
    fn expiry_beats_barrier_on_same_tick() {
        let g = grid(64, 3, &[(8, 1, 0x4, 1)]);
        let mut fb = row("firebolt");
        fb.range = 6;
        let c = trace(&g, &fb, centre(2, 1), EAST, UnknownPolicy::Block, None);
        assert_eq!(c.tick, 6);
        assert_eq!(
            c.end,
            End::RangeEnd {
                barrier_same_tick: Some(Blocked {
                    cell: [8, 1],
                    mask: 0x4,
                    cause: BlockCause::Flags
                })
            }
        );
        assert_eq!(c.pos_q16, centre(7, 1));
    }

    #[test]
    fn deterministic() {
        let set: Vec<_> = (0..40u32)
            .map(|i| {
                (
                    (i * 7) % 40,
                    (i * 13) % 40,
                    if i % 3 == 0 { 0x4 } else { 0x1 },
                    1,
                )
            })
            .collect();
        let g = grid(40, 40, &set);
        for (name, to) in [
            ("firebolt", [37, 31]),
            ("icebolt", [5, 38]),
            ("frozenorb", [39, 2]),
            ("frostnova", [30, 30]),
        ] {
            let r = row(name);
            let d = aim_to_cell_q12(centre(3, 4), to);
            let a = trace(&g, &r, centre(3, 4), d, UnknownPolicy::Block, None);
            let b = trace(&g, &r, centre(3, 4), d, UnknownPolicy::Block, None);
            assert_eq!(a, b, "{name}");
            let mut t = MissileTracer::new(&r, centre(3, 4), d, None, UnknownPolicy::Block);
            let c = loop {
                if let TickOutcome::Ended(c) = t.tick(&g, None) {
                    break c;
                }
            };
            assert_eq!(a, c, "{name}: trace equals tick-by-tick");
        }
    }

    /// The classic point test only checks the landing cell of a diagonal move, so a missile can pass between
    /// two diagonal barrier cells.
    #[test]
    fn diagonal_tests_only_landing_cell() {
        let g = grid(8, 8, &[(3, 2, 0x4, 1), (2, 3, 0x4, 1)]);
        let s = path_step(
            &g,
            centre(2, 2),
            [65536, 65536],
            1,
            move_test_mask(3),
            UnknownPolicy::Block,
        );
        assert_eq!(s.blocked, None);
        assert_eq!(s.entered, vec![[3, 3]]);
    }

    /// `entered_cells` is the saved-step list of `path_step` on an open grid, for every
    /// start sub-position and vector of a coarse sweep (zero, in-cell, axis, diagonal, Charged Bolt sized and
    /// halved steps, both signs).
    #[test]
    fn entered_cells_equal_open_path_step() {
        let g = grid(64, 64, &[]);
        let mut n = 0;
        for sx in (0..65536).step_by(8191) {
            for sy in (0..65536).step_by(12287) {
                let pos = [20 * 65536 + sx, 20 * 65536 + sy];
                for v in [[0, 0], [100, -100], [36864, 0], [0, -36864], [26067, 26067], [-26067, 26067], [65536, 65536], [184320, -92160], [-300000, 7]] {
                    let s = path_step(&g, pos, v, 1, 0x184, UnknownPolicy::Block);
                    assert_eq!(s.blocked, None);
                    assert_eq!(entered_cells(pos, v), s.entered, "pos {pos:?} v {v:?}");
                    n += 1;
                }
            }
        }
        assert!(n > 200);
        assert!(entered_cells(centre(5, 5), [0, 0]).is_empty());
        assert!(entered_cells(centre(5, 5), [0x7000, 0]).is_empty());
    }

    /// A step longer than one cell is halved, so a one-cell barrier is never jumped.
    #[test]
    fn long_step_is_halved() {
        let g = grid(64, 3, &[(10, 1, 0x4, 1)]);
        let mut fast = row("firebolt");
        fast.vel = 60; // 184320 Q16 per tick, 2.8 cells
        let c = trace(&g, &fast, centre(2, 1), EAST, UnknownPolicy::Block, None);
        assert_eq!(
            c.end,
            End::Barrier(Blocked {
                cell: [10, 1],
                mask: 0x4,
                cause: BlockCause::Flags
            })
        );
        assert_eq!(c.pos_q16, centre(9, 1));
        let s = path_step(
            &g,
            centre(2, 1),
            [184320, 0],
            1,
            0x184,
            UnknownPolicy::Block,
        );
        assert_eq!(s.entered, vec![[3, 1], [4, 1], [5, 1]]);
        assert_eq!(s.pos, [centre(2, 1)[0] + 184320, centre(2, 1)[1]]);
    }

    #[test]
    fn size_footprints() {
        let g = grid(64, 5, &[(8, 1, 0x4, 1)]);
        let mut r = row("firebolt");
        assert_eq!(
            trace(&g, &r, centre(2, 2), EAST, UnknownPolicy::Block, None).end,
            End::RangeEnd {
                barrier_same_tick: None
            }
        );
        r.size = 2; // plus shape: the neighbour (8, 1) of (8, 2) blocks
        let c = trace(&g, &r, centre(2, 2), EAST, UnknownPolicy::Block, None);
        assert_eq!(
            c.end,
            End::Barrier(Blocked {
                cell: [8, 2],
                mask: 0x4,
                cause: BlockCause::Flags
            })
        );
        r.size = 4;
        assert_eq!(
            mask_with_size(&g, [3, 3], 4, 0x184, UnknownPolicy::Block).0,
            mask::ALL
        );
    }

    #[test]
    fn outside_and_unknown_cells() {
        let g = grid(12, 3, &[(6, 1, 0x4 | 0x1, 0)]);
        let r = row("icebolt");
        // Block: a CollideType-3 missile tests the unknown cell's known flags, and 0x4 stops it.
        let c = trace(&g, &r, centre(2, 1), EAST, UnknownPolicy::Block, None);
        assert_eq!(c.end, End::Barrier(Blocked { cell: [6, 1], mask: 0x4, cause: BlockCause::Flags }));
        let c = trace(&g, &r, centre(2, 1), EAST, UnknownPolicy::BlockAll, None);
        assert_eq!(
            c.end,
            End::Barrier(Blocked {
                cell: [6, 1],
                mask: mask::INVALID,
                cause: BlockCause::UnknownCell
            })
        );
        let open = grid(12, 3, &[(6, 1, 0x1, 0)]);
        let c = trace(&open, &r, centre(2, 1), EAST, UnknownPolicy::UseFlags, None);
        assert_eq!(
            c.end,
            End::Barrier(Blocked {
                cell: [12, 1],
                mask: mask::INVALID,
                cause: BlockCause::OutsideGrid
            })
        );
        assert_eq!(c.pos_q16, centre(11, 1));
    }

    /// stone compares the walk test and the
    /// missile test on the same cells. A walk-only cell (DT1 0x1, the low stones) or an unknown (unpicked)
    /// cell does not stop a Fire Bolt (CollideType 3, mask 0x184); a missile-barrier cell (0x4, with or
    /// without 0x1) does. A walker (the player gate, `COLLIDE_MASK_PLAYER_PATH` 0x1c09) is stopped by the
    /// walk-only cell, by the unknown cell and by wall + barrier (0x5), not by a bare 0x4 cell (no 0x4 in its
    /// mask, SOURCE), and so is the CollideType-8 missile (mask with WALL) on the unknown cell.
    #[test]
    fn stone_walk_mask_and_missile_mask() {
        let fb = row("firebolt");
        let pass = |g: &CollisionGrid, r: &MissileRow| matches!(trace(g, r, centre(2, 1), EAST, UnknownPolicy::default(), None).end, End::RangeEnd { .. } | End::Barrier(Blocked { cause: BlockCause::OutsideGrid, .. }));
        let cases: [(&str, u8, u8, bool, bool); 5] = [
            // (case, flags, known, fire bolt passes, walker passes)
            ("walk only 0x1", 0x1, 1, true, false),
            ("no player 0x8", 0x8, 1, true, false),
            ("unknown, no known bits", 0x0, 0, true, false),
            ("wall + missile barrier 0x5", 0x5, 1, false, false),
            ("bare missile barrier 0x4", 0x4, 1, false, true),
        ];
        for (name, f, k, fb_passes, walker_passes) in cases {
            let g = grid(40, 3, &[(6, 1, f, k)]);
            assert_eq!(pass(&g, &fb), fb_passes, "fire bolt, {name}");
            assert_eq!(g.cell_open(6, 1), walker_passes, "player gate, {name}");
            if k == 0 {
                let c = trace(&g, &row("walker"), centre(2, 1), EAST, UnknownPolicy::default(), None);
                assert!(matches!(c.end, End::Barrier(Blocked { cell: [6, 1], cause: BlockCause::UnknownCell, .. })), "{name}");
            }
        }
        // The stopping cell of the barrier case is the cell itself; the walk-only case flies on to the range end.
        let g = grid(80, 3, &[(6, 1, 0x1, 1)]);
        assert!(matches!(trace(&g, &fb, centre(2, 1), EAST, UnknownPolicy::default(), None).end, End::RangeEnd { .. }));
        let g = grid(80, 3, &[(6, 1, 0x5, 1)]);
        assert_eq!(trace(&g, &fb, centre(2, 1), EAST, UnknownPolicy::default(), None).end, End::Barrier(Blocked { cell: [6, 1], mask: 0x4, cause: BlockCause::Flags }));
    }

    /// Unit probe: called only for newly entered cells, after the barrier test. Frost Nova (CollideKill 0)
    /// survives a unit hit, so the tracer keeps flying.
    #[test]
    fn unit_probe_hook() {
        let g = grid(64, 3, &[]);
        let fn_ = row("frostnova");
        let mut asked = Vec::new();
        let mut probe = |q: UnitQuery| {
            asked.push(q.cell);
            (q.cell == [5, 1]).then_some(UnitHit {
                cell: q.cell,
                unit: 7,
            })
        };
        let mut t = MissileTracer::new(&fn_, centre(2, 1), EAST, None, UnknownPolicy::Block);
        let hit = loop {
            if let TickOutcome::Ended(c) = t.tick(&g, Some(&mut probe)) {
                break c;
            }
        };
        assert_eq!(
            hit.end,
            End::Unit(UnitHit {
                cell: [5, 1],
                unit: 7
            })
        );
        assert_eq!(asked, vec![[3, 1], [4, 1], [5, 1]]);
        assert_eq!(asked[0], [3, 1], "the start cell is never probed");
        let r = hit_result(&fn_, EndKind::Unit);
        assert!(!r.removed && !r.owner_stop_end_event);
        assert!(
            matches!(t.tick(&g, None), TickOutcome::Moving(_)),
            "Frost Nova keeps flying"
        );
    }

    /// Frost Nova's Accel -1000 slows it every 5th tick (approved trace: 2.25 x4, 1.76171875 x5, 1.2734375 x5).
    #[test]
    fn frost_nova_deceleration_matches_approved_trace() {
        let g = grid(64, 3, &[]);
        let mut t = MissileTracer::new(
            &row("frostnova"),
            centre(2, 1),
            EAST,
            None,
            UnknownPolicy::Block,
        );
        let start = q16_to_world(t.pos)[0];
        let c = loop {
            if let TickOutcome::Ended(c) = t.tick(&g, None) {
                break c;
            }
        };
        assert_eq!(c.tick, 14);
        assert!(
            (c.world()[0] - start - 24.17578125).abs() < 1e-3,
            "{}",
            c.world()[0] - start
        );
    }

    /// Approved no-hit ends (developer-update43): Ice Bolt expiry62 triggers an owner-stop burst
    /// without iceexplode. In fire-projectile60, Fire Bolt shows no
    /// impact burst when it hits nothing.
    #[test]
    fn range_end_matches_approved_no_hit_fixtures() {
        for name in ["icebolt", "firebolt"] {
            let r = hit_result(&row(name), EndKind::RangeEnd);
            assert!(r.removed && r.owner_stop_end_event, "{name}");
            assert!(
                !r.client_dispatch && r.explosion.is_none() && r.hit_sound.is_none(),
                "{name}: no impact at range end"
            );
            assert!(r.client_hit_sub_missiles.is_empty());
        }
        // Frozen Orb: AlwaysExplode 1. The client dispatch and the server hit 29 shards run at expiry
        // (movement43 approved).
        let fo = hit_result(&row("frozenorb"), EndKind::RangeEnd);
        assert!(fo.client_dispatch);
        assert_eq!(fo.client_hit_func, Some(30));
        assert_eq!(fo.server_hit_func, Some(29));
        assert_eq!(
            fo.server_hit_sub_missiles,
            vec![Spawn::new("frozenorbnova")]
        );
        assert_eq!(
            fo.client_hit_sub_missiles,
            vec![Spawn::new("frozenorbnova")]
        );
        assert_eq!(fo.hit_sound, None);
        // Fire Ball: the server area hit runs at expiry, but the client draws no explosion (AlwaysExplode 0).
        let fb = hit_result(&row("fireball"), EndKind::RangeEnd);
        assert_eq!(fb.server_hit_func, Some(1));
        assert!(fb.explosion.is_none() && fb.hit_sound.is_none());
    }

    #[test]
    fn barrier_and_unit_results() {
        let ib = hit_result(&row("icebolt"), EndKind::Barrier);
        assert!(ib.removed && ib.client_dispatch && ib.server_hit_func.is_none());
        assert_eq!(ib.explosion, Some(Spawn::new("iceexplode")));
        assert_eq!(ib.hit_sound.as_deref(), Some("impact_cold_1"));
        let fb = hit_result(&row("fireball"), EndKind::Barrier);
        assert_eq!(fb.client_hit_func, Some(1));
        assert_eq!(fb.client_hit_par, [3, 1, 0]);
        assert_eq!(
            fb.client_hit_sub_missiles,
            vec![Spawn {
                name: "fireexplosion2".into(),
                hd_key: "fireexplosion_2".into()
            }]
        );
        assert_eq!(
            fb.explosion.as_ref().map(|s| s.hd_key.as_str()),
            Some("explodingarrowexp")
        );
        assert_eq!(fb.hit_sound.as_deref(), Some("sorceress_fireball_impact_1"));
        let gs = hit_result(&row("glacialspike"), EndKind::Unit);
        assert!(gs.removed);
        assert_eq!(gs.explosion, None);
        assert_eq!(
            gs.client_hit_sub_missiles
                .iter()
                .map(|s| s.hd_key.as_str())
                .collect::<Vec<_>>(),
            ["freezingarrowexp_1", "freezingarrowexp_2"]
        );
        let fo = hit_result(&row("frozenorb"), EndKind::Unit);
        assert!(!fo.removed, "server hit 29 returns 2 while frames remain");
        let fo = hit_result(&row("frozenorb"), EndKind::Barrier);
        assert!(fo.removed && fo.server_hit_func.is_none());
        assert!(
            fo.evidence
                .iter()
                .any(|e| e.0 == "client_dispatch" && e.1 == Label::Hypothesis)
        );
    }

    #[test]
    fn hd_keys() {
        assert_eq!(hd_missile_key("fireexplosion2"), "fireexplosion_2");
        assert_eq!(hd_missile_key("freezingarrowexp1"), "freezingarrowexp_1");
        assert_eq!(hd_missile_key("fireexplode"), "fireexplode");
        assert_eq!(hd_missile_key("ice_bolt"), "ice_bolt");
        assert_eq!(hd_missile_key("12"), "12");
    }

    #[test]
    fn world_q16_roundtrip() {
        let p = world_to_q16(15.0, 3.0);
        assert_eq!(p, centre(7, 1));
        assert_eq!(q16_to_world(p), [15.0, 3.0]);
        assert_eq!(aim_q12([0, 0], [10, 0]), EAST);
        assert_eq!(aim_q12([5, 5], [5, 5]), [0, 0]);
    }

    /// The open-path maker of the firewall port (copied here: d2r-game does not depend on the viewer).
    fn open_maker(start: [i64; 2], step: [i64; 2], range: i32) -> Vec<(i32, [i64; 2])> {
        let (mut pos, mut changed, mut out) = (start, false, Vec::new());
        for k in 0..range {
            if changed {
                out.push((k, pos));
            }
            let cell = cell_of(pos);
            pos = [pos[0] + step[0], pos[1] + step[1]];
            changed = cell_of(pos) != cell;
        }
        out
    }

    #[test]
    fn target_clear_size_box_and_mask() {
        let g = grid(12, 12, &[(5, 5, 0x1, 1), (8, 8, 0x4, 1), (3, 3, 0x8, 1), (10, 2, 0, 0)]);
        let pol = UnknownPolicy::Block;
        // Size 1: one cell; WALL and MISSILE_BARRIER block, NOPLAYER alone does not.
        assert_eq!(target_position_clear(&g, [5, 5], 1, pol).unwrap_err().mask, 0x1);
        assert_eq!(target_position_clear(&g, [8, 8], 1, pol).unwrap_err().mask, 0x4);
        assert!(target_position_clear(&g, [3, 3], 1, pol).is_ok());
        assert!(target_position_clear(&g, [4, 4], 1, pol).is_ok());
        // Unknown cell: closed by the AUTHORED Block policy (the mask holds WALL), open with UseFlags.
        assert_eq!(target_position_clear(&g, [10, 2], 1, pol).unwrap_err().cause, BlockCause::UnknownCell);
        assert!(target_position_clear(&g, [10, 2], 1, UnknownPolicy::UseFlags).is_ok());
        // Size 2: box x - 1 .. x, y - 1 .. y (CreateBoundingBox), so (6, 6) and (5, 6) reach (5, 5).
        assert!(target_position_clear(&g, [6, 6], 2, pol).is_err());
        assert!(target_position_clear(&g, [5, 6], 2, pol).is_err());
        assert!(target_position_clear(&g, [4, 4], 2, pol).is_ok());
        // Size 3: x - 1 .. x + 1.
        assert!(target_position_clear(&g, [4, 4], 3, pol).is_err());
        // Off grid: INVALID.
        assert_eq!(target_position_clear(&g, [-1, 0], 1, pol).unwrap_err().cause, BlockCause::OutsideGrid);
        assert_eq!(mask_with_size_xy(&g, [0, 0], 2, 2, TARGET_CLEAR_MASK, pol).1, Some(BlockCause::OutsideGrid));
    }

    #[test]
    fn line_of_sight_masks() {
        assert_eq!(skill_los_mask(0), Ok(None));
        assert_eq!(skill_los_mask(1), Ok(Some(0x0004)));
        assert_eq!(skill_los_mask(2), Ok(Some(0x1c09)));
        assert_eq!(skill_los_mask(3), Ok(Some(0x0180)));
        assert_eq!(skill_los_mask(4), Ok(Some(0x0804)));
        assert_eq!(skill_los_mask(5), Ok(Some(0x0805)));
        assert_eq!(skill_los_mask(6), Err(6));
        assert_eq!(skill_los_mask(-1), Err(-1));
    }

    #[test]
    fn maker_walk_open_equals_port_and_stops_at_walls() {
        // firewallmaker: Vel 12 -> stored 2304; directions as the port's Q12 aims.
        let pol = UnknownPolicy::Block;
        let m8 = move_test_mask(8);
        let open = grid(64, 64, &[]);
        for dir in [[4096i64, 0], [0, -4096], [2896, 2896], [-3663, 1831], [1024, 3967]] {
            let step = dir.map(|d| d * 2304 / 256);
            let start = centre(32, 32);
            let w = maker_walk(&open, start, step, 47, 1, m8, pol);
            assert_eq!(w.births, open_maker(start, step, 47), "{dir:?}");
            assert!(w.stop.is_none());
        }
        // A WALL column at x = 36 (the walk-type mask of CollideType 8 tests WALL), a barrier row at y = 28.
        let set: Vec<(u32, u32, u8, u8)> = (0..64).map(|y| (36, y, 0x1, 1)).chain((0..64).map(|x| (x, 28, 0x4, 1))).collect();
        let walled = grid(64, 64, &set);
        let east = [4096i64 * 2304 / 256, 0];
        let w = maker_walk(&walled, centre(32, 32), east, 47, 1, m8, pol);
        let (k, b) = w.stop.unwrap();
        assert_eq!(b.cell, [36, 32]);
        assert_eq!(b.mask & mask::WALL, mask::WALL);
        // Every child lies before the wall, the blocked update lays none, and the children are those of the open
        // path before the stop.
        assert!(w.births.iter().all(|&(_, p)| cell_of(p)[0] < 36));
        assert!(w.births.iter().all(|&(u, _)| u <= k));
        assert_eq!(w.births, open_maker(centre(32, 32), east, k + 1));
        let north = [0, -4096i64 * 2304 / 256];
        let w = maker_walk(&walled, centre(32, 32), north, 47, 1, m8, pol);
        assert_eq!(w.stop.unwrap().1.cell, [32, 28]);
        assert!(w.births.iter().all(|&(_, p)| cell_of(p)[1] > 28));
        // NOPLAYER alone (0x8) does not stop the maker: CollideType 8's mask has no NOPLAYER bit.
        let low = grid(64, 64, &(0..64).map(|y| (36, y, 0x8, 1)).collect::<Vec<_>>());
        let w = maker_walk(&low, centre(32, 32), east, 47, 1, m8, pol);
        assert!(w.stop.is_none());
        assert_eq!(w.births, open_maker(centre(32, 32), east, 47));
    }
}
