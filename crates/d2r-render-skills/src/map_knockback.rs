//! Knockback of a monster. Pure CPU, no rendering.
//!
//! What a won knockback roll (Telekinesis: sorclight, `SrvDo021`, 35 %) does to the unit: the KB mode, the
//! slide away from the attacker on the viewer's collision grid, and what follows the KB clip. Wiki:
//! `wiki/Technical/Missile collision.md`, section "Knockback".
//!
//! SOURCE (classic reference D2MOO 2eef3a65):
//! - D2Game SUnitDmg.cpp 2083-2113 (the monster branch of the hit): DT / DD get nothing; a KNOCKBACK flag on a kind
//!   without monstats2 `mKB` becomes GETHIT (the ordinary get-hit route); WILLDIE kills first; KNOCKBACK switches to
//!   mode KB (13) with the attacker as the path target, without the hit recovery test.
//! - D2Game MonsterMode.cpp 374 `MONSTERMODE_AddSandLeaperKnockback`, 1518-1615 `MONSTERMODE_StartKnockback` /
//!   `EndKnockback` / `UpdateKnockback`.
//! - D2Common Units.cpp 1636 `UNITS_UpdateKnockbackAnimRateAndVelocity` (path velocity 4096, base anim speed).
//! - D2Common Path.cpp 63-84 (path type 8 flags 0x1E600: direction minus 32 of 64), 371-470 `D2Common_10142`
//!   (preconditions; the D2MOO authors mark this reconstruction "BROKEN"), 773-805 (move mask by flying /
//!   opendoors); PathMisc.cpp 390-552 `PATH_RayTrace` (path [`path::ray_trace`], the same port), 668-700
//!   `PATH_Knockback_Server`, 1048-1098 velocity and direction.
//!
//! The registry, the modes and the clips belong to monster (`map_units` / `map_monsters`); this module
//! takes plain values and is called through the monster knockback hook.

use d2r_game::path::{self, mask, Cell, PathGrid, UnitSize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

/// Off switch (ON by default): `D2R_KNOCKBACK=0` drops every request (the hit then plays its get-hit as before).
pub const KNOCKBACK_ENV: &str = "D2R_KNOCKBACK";
/// SOURCE `MONSTERMODE_StartKnockback`: `D2COMMON_10190_PATH_SetDistance` 5, 10 for the sandleaper1 base id.
pub const KNOCKBACK_DIST: i32 = 5;
pub const KNOCKBACK_DIST_SANDLEAPER: i32 = 10;
/// SOURCE `UNITS_UpdateKnockbackAnimRateAndVelocity`: `PATH_SetVelocity(path, 4096)`.
pub const KNOCKBACK_VELOCITY: i32 = 4096;
/// SOURCE (PathMisc.cpp 1087): velocity vector = direction (length 4096) x velocity >> 8 in 16.16 sub-tiles per
/// 25 Hz frame, so 4096 moves 1 sub-tile (2 HD) per frame: 50 HD/s.
pub const KNOCKBACK_HD_PER_S: f32 = (KNOCKBACK_VELOCITY as f32 * 4096.0 / 256.0 / 65536.0) * 2.0 * 25.0;
/// SOURCE `D2Common_10142`: no path when the target is more than 100 sub-tiles away on an axis.
pub const KNOCKBACK_MAX_AXIS: i32 = 100;
/// SOURCE MONMODE indices (bit index of monstats2 ModeFlags).
pub const MONMODE_GETHIT: u32 = 3;
pub const MONMODE_KNOCKBACK: u32 = 13;
/// SOURCE `MONSTERMODE_EndKnockback`: the hit class of the get-hit that follows the KB clip.
pub const AFTER_KNOCKBACK_HIT_CLASS: u32 = 160;
/// Ring size of the requests; a consumer further behind loses the oldest.
pub const KNOCK_RING: usize = 1024;

/// Off switch value: anything but `0` is ON.
pub fn knockback_on_value(v: Option<&str>) -> bool {
    v.map_or(true, |v| v.trim() != "0")
}

pub fn knockback_on() -> bool {
    knockback_on_value(std::env::var(KNOCKBACK_ENV).ok().as_deref())
}

/// SOURCE (Path.cpp 773-782): the move-test mask of a monster path: flyers `COLLIDE_MASK_FLYING_UNIT` 0x1804,
/// monstats `opendoors` `COLLIDE_MASK_MONSTER_THAT_CAN_OPEN_DOORS` 0x3401, else `COLLIDE_MASK_MONSTER_PATH` 0x3c01.
pub fn move_mask(flying: bool, opendoors: bool) -> u16 {
    if flying {
        mask::FLYING_UNIT
    } else if opendoors {
        mask::MONSTER_OPEN_DOORS
    } else {
        mask::MONSTER_PATH
    }
}

/// The table facts of one kind that the knockback reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnockKind {
    /// monstats `Id`.
    pub id: String,
    /// monstats2 `mKB` (ModeFlags bit 13).
    pub has_kb: bool,
    /// monstats2 `mGH` (ModeFlags bit 3).
    pub has_gh: bool,
    /// monstats `BaseId` is `sandleaper1`.
    pub sand_leaper: bool,
    /// [`move_mask`] from monstats `flying` / `opendoors`.
    pub move_mask: u16,
    /// monstats2 `SizeX` as the path pattern.
    pub size: UnitSize,
}

fn table_row(text: &str, id: &str) -> Option<HashMap<String, String>> {
    let mut lines = text.lines();
    let head: Vec<&str> = lines.next()?.split('\t').collect();
    lines
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .find(|c| c.first().is_some_and(|v| v.trim().eq_ignore_ascii_case(id)))
        .map(|c| head.iter().zip(c).map(|(h, v)| (h.trim().to_ascii_lowercase(), v.trim().to_string())).collect())
}

impl KnockKind {
    /// From the installed tab-separated `monstats.txt` and `monstats2.txt` (columns matched ignoring case).
    pub fn from_tables(monstats: &str, monstats2: &str, id: &str) -> Result<Self, String> {
        let m = table_row(monstats, id).ok_or_else(|| format!("monstats.txt has no row {id}"))?;
        let m2 = table_row(monstats2, id).ok_or_else(|| format!("monstats2.txt has no row {id}"))?;
        let flag = |r: &HashMap<String, String>, c: &str| r.get(c).is_some_and(|v| v.parse::<i32>().is_ok_and(|n| n != 0));
        let size = m2.get("sizex").and_then(|v| v.parse::<i32>().ok()).ok_or_else(|| format!("monstats2 {id} SizeX"))?;
        Ok(Self {
            id: id.to_string(),
            has_kb: flag(&m2, "mkb"),
            has_gh: flag(&m2, "mgh"),
            sand_leaper: m.get("baseid").is_some_and(|b| b.eq_ignore_ascii_case("sandleaper1")),
            move_mask: move_mask(flag(&m, "flying"), flag(&m, "opendoors")),
            size: UnitSize::from_size_x(size),
        })
    }
    /// SOURCE `PATH_SetDistance` of `MONSTERMODE_StartKnockback`.
    pub fn distance(&self) -> i32 {
        if self.sand_leaper { KNOCKBACK_DIST_SANDLEAPER } else { KNOCKBACK_DIST }
    }
}

/// What the knockback request does to the unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KnockStart {
    /// The unit is dying or dead (SOURCE: DT / DD get nothing), or unknown.
    NoUnit,
    /// No monstats2 `mKB`: the flag becomes GETHIT, the ordinary get-hit route (SOURCE `SUNITDMG` monster branch).
    Immune,
    /// `mKB` without `mGH`: `MONSTERMODE_StartKnockback` returns 0, the mode does not change (SOURCE).
    NoStart,
    /// Mode KB starts. `to` = the HD centre of the end cell; `moves` false when the path has no point (the clip plays
    /// where the unit stands). `facing` = radians `atan2(dz, dx)` toward the attacker side (path direction minus
    /// 180 degrees), None when it does not move.
    Started { to: [f32; 2], moves: bool, facing: Option<f32> },
}

/// SOURCE `PATH_Knockback_Server`: the end cell before the ray: `(nDist >> 1) + 1` sub-tiles away from the attacker,
/// the delta scaled by `half / max(|dx|, |dy|)` in C integer division (toward zero).
pub fn knockback_target(start: Cell, attacker: Cell, dist: i32) -> Cell {
    let half = (dist >> 1) + 1;
    let (mut dx, mut dy) = (start[0] - attacker[0], start[1] - attacker[1]);
    let max = dx.abs().max(dy.abs());
    if max != 0 {
        dx = dx * half / max;
        dy = dy * half / max;
    }
    [start[0] + dx, start[1] + dy]
}

/// The knockback path of a unit of `kind` at cell `start` hit from cell `attacker`: None = no path point
/// (`D2Common_10142` preconditions, or the ray stops at the start), else the end cell after `PATH_RayTrace` with the
/// unit's pattern and move mask (the first blocked cell ends the move at the last free point).
pub fn knockback_path(grid: &(impl PathGrid + ?Sized), kind: &KnockKind, start: Cell, attacker: Cell) -> Option<Cell> {
    // SOURCE `D2Common_10142`: a target unit at coordinate 0 gives no path; start (0, 0) gives none; the target
    // coordinate must differ from the start and lie within 100 sub-tiles on both axes.
    if attacker[0] == 0 || attacker[1] == 0 || start == [0, 0] || start == attacker {
        return None;
    }
    if (start[0] - attacker[0]).abs() > KNOCKBACK_MAX_AXIS || (start[1] - attacker[1]).abs() > KNOCKBACK_MAX_AXIS {
        return None;
    }
    let target = knockback_target(start, attacker, kind.distance());
    let (_, end) = path::ray_trace(grid, start, target, kind.size, kind.move_mask);
    (end != start).then_some(end)
}

/// The decision of a knockback request for a live (`live`) unit of `kind` at HD `pos` (x, z) hit from HD `attacker`.
pub fn knockback_start(grid: &(impl PathGrid + ?Sized), kind: &KnockKind, live: bool, pos: [f32; 2], attacker: [f32; 2]) -> KnockStart {
    if !live {
        return KnockStart::NoUnit;
    }
    if !kind.has_kb {
        return KnockStart::Immune;
    }
    if !kind.has_gh {
        return KnockStart::NoStart;
    }
    match knockback_path(grid, kind, path::cell_of(pos), path::cell_of(attacker)) {
        Some(end) => {
            let to = path::centre_of(end);
            let (dx, dz) = (to[0] - pos[0], to[1] - pos[1]);
            // SOURCE (path type 8 flag 0x200, PathMisc.cpp 1082): the facing is the path direction minus 32 of 64.
            let facing = (dx != 0.0 || dz != 0.0).then(|| (-dz).atan2(-dx));
            KnockStart::Started { to, moves: true, facing }
        }
        None => KnockStart::Started { to: pos, moves: false, facing: None },
    }
}

/// One slide step at [`KNOCKBACK_HD_PER_S`] for `dt` seconds toward `to`: the new position and whether it is there.
pub fn slide_step(pos: [f32; 2], to: [f32; 2], dt: f32) -> ([f32; 2], bool) {
    let (dx, dz) = (to[0] - pos[0], to[1] - pos[1]);
    let d = (dx * dx + dz * dz).sqrt();
    let step = KNOCKBACK_HD_PER_S * dt.max(0.0);
    if d <= step || d < 1e-5 {
        (to, true)
    } else {
        ([pos[0] + dx / d * step, pos[1] + dz / d * step], false)
    }
}

/// What follows the end of the KB clip (SOURCE `MONSTERMODE_EndKnockback`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterKnock {
    /// Mode GH (get-hit clip), hit class [`AFTER_KNOCKBACK_HIT_CLASS`].
    GetHit,
    /// No mode change; the next AI think `frames` 25 Hz frames later (sand leaper 15, stunned 45; no mGH: 1).
    AiThink { frames: u32 },
}

pub fn after_knockback(kind: &KnockKind, stunned: bool) -> AfterKnock {
    if kind.has_gh {
        if kind.sand_leaper {
            return AfterKnock::AiThink { frames: if stunned { 45 } else { 15 } };
        }
        AfterKnock::GetHit
    } else {
        AfterKnock::AiThink { frames: 1 }
    }
}

/// One knockback request: unit `unit` knocked back from HD position `from` (the attacker, e.g. the caster).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KnockRequest {
    pub seq: u64,
    pub unit: u64,
    pub from: [f32; 3],
}

struct Ring {
    next: u64,
    q: VecDeque<KnockRequest>,
}

/// The request ring. The viewer has one monster tick, so one process-wide ring. Unit tests run in parallel
/// threads, each with its own registry whose unit ids start at the same value. A shared ring handed one test's
/// requests to another test's sim, causing parallel knockback AI test failures (path ai-test-10).
/// Under `cfg(test)` every test thread has its own ring.
#[cfg(not(test))]
static RING: Mutex<Ring> = Mutex::new(Ring { next: 0, q: VecDeque::new() });
#[cfg(test)]
thread_local! {
    static RING: std::cell::RefCell<Ring> = const { std::cell::RefCell::new(Ring { next: 0, q: VecDeque::new() }) };
}

fn with_ring<T>(f: impl FnOnce(&mut Ring) -> T) -> T {
    #[cfg(not(test))]
    {
        f(&mut RING.lock().unwrap_or_else(|e| e.into_inner()))
    }
    #[cfg(test)]
    {
        RING.with(|r| f(&mut r.borrow_mut()))
    }
}

/// sorclight's one call: unit `unit` knocked back from caster position `from`, after the damage call returned a
/// hit with hp left (a kill makes no call: SOURCE, WILLDIE first). False when the off switch is set. The monster tick
/// takes it ([`take_knockbacks`]) at its next frame (HOST POLICY).
pub fn request_knockback(unit: u64, from: [f32; 3]) -> bool {
    if !knockback_on() {
        return false;
    }
    with_ring(|r| {
        let seq = r.next;
        r.next += 1;
        r.q.push_back(KnockRequest { seq, unit, from });
        while r.q.len() > KNOCK_RING {
            r.q.pop_front();
        }
    });
    true
}

/// The requests after `cursor` (advanced to the newest).
pub fn take_knockbacks(cursor: &mut u64) -> Vec<KnockRequest> {
    // knocktk bridge: sorclight's Telekinesis queue (`take_knockbacks`, its only consumer) into this ring.
    // Not in unit tests: that queue is process-wide, and the tests feed their own ring (see `RING`).
    #[cfg(all(feature = "map-particles", not(test)))]
    for k in crate::map_particles::castapi::units::take_knockbacks() {
        request_knockback(k.unit, k.from);
    }
    with_ring(|r| {
        let out: Vec<_> = r.q.iter().filter(|q| q.seq >= *cursor).copied().collect();
        *cursor = r.next;
        out
    })
}

/// The play report counters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnockStats {
    pub requests: u64,
    pub started: u64,
    pub moved: u64,
    pub ray_stopped: u64,
    pub immune: u64,
    pub no_start: u64,
    pub no_unit: u64,
    /// Slides ended into GH: by [`Knockbacks::end`], or by [`Knockbacks::retain`] when the unit left KB
    /// for GH (joint4 fix 2026-11-21: the monster tick ends slides through `retain` only, the count stayed 0).
    pub get_hits_after: u64,
    /// Slides ended because the unit left mode KB ([`Knockbacks::retain`]).
    pub ended: u64,
}

/// The unit of a slide after this frame's clip ends ([`Knockbacks::retain`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideUnit {
    /// Still in mode KB: the slide goes on.
    InKb,
    /// Left KB for GH (SOURCE `MONSTERMODE_EndKnockback`).
    GetHit,
    /// Left KB otherwise (death, removal, another mode).
    Gone,
}

/// The slides of the KB units (the monster tick owns one).
#[derive(Debug, Default)]
pub struct Knockbacks {
    active: HashMap<u64, [f32; 2]>,
    pub stats: KnockStats,
}

impl Knockbacks {
    /// Start a request for unit `id` (see [`knockback_start`]); a started slide is kept until [`Self::end`].
    pub fn start(&mut self, grid: &(impl PathGrid + ?Sized), id: u64, kind: &KnockKind, live: bool, pos: [f32; 2], attacker: [f32; 2]) -> KnockStart {
        self.stats.requests += 1;
        let s = knockback_start(grid, kind, live, pos, attacker);
        match s {
            KnockStart::NoUnit => self.stats.no_unit += 1,
            KnockStart::Immune => self.stats.immune += 1,
            KnockStart::NoStart => self.stats.no_start += 1,
            KnockStart::Started { to, moves, .. } => {
                self.stats.started += 1;
                if moves {
                    self.stats.moved += 1;
                    let full = path::centre_of(knockback_target(path::cell_of(pos), path::cell_of(attacker), kind.distance()));
                    if full != to {
                        self.stats.ray_stopped += 1;
                    }
                }
                self.active.insert(id, to);
            }
        }
        s
    }
    /// One frame of the slide of `id` at HD `pos` for `dt` seconds: the new position, or None when it has no slide
    /// or is held (`frozen`: the freeze gate holds the path advance).
    pub fn step(&mut self, id: u64, pos: [f32; 2], dt: f32, frozen: bool) -> Option<[f32; 2]> {
        let to = *self.active.get(&id)?;
        if frozen {
            return None;
        }
        Some(slide_step(pos, to, dt).0)
    }
    pub fn active(&self, id: u64) -> bool {
        self.active.contains_key(&id)
    }
    /// The KB clip of `id` ended: the slide stops (SOURCE `PATH_ResetToPreviousType`) and the follow-up is returned.
    pub fn end(&mut self, id: u64, kind: &KnockKind, stunned: bool) -> AfterKnock {
        self.active.remove(&id);
        let a = after_knockback(kind, stunned);
        if a == AfterKnock::GetHit {
            self.stats.get_hits_after += 1;
        }
        a
    }
    /// Forget a removed or dead unit.
    pub fn forget(&mut self, id: u64) {
        self.active.remove(&id);
    }
    /// Keep only the slides whose unit is still in mode KB (`unit`). The registry ends the KB clip itself
    /// (SOURCE `MONSTERMODE_EndKnockback`: GH next); a slide whose unit left KB stops (`PATH_ResetToPreviousType`),
    /// a unit that left it for GH counts in `get_hits_after`. Returns the number of slides ended.
    pub fn retain(&mut self, unit: impl Fn(u64) -> SlideUnit) -> usize {
        let before = self.active.len();
        let mut gh = 0;
        self.active.retain(|id, _| match unit(*id) {
            SlideUnit::InKb => true,
            SlideUnit::GetHit => {
                gh += 1;
                false
            }
            SlideUnit::Gone => false,
        });
        let ended = before - self.active.len();
        self.stats.ended += ended as u64;
        self.stats.get_hits_after += gh;
        ended
    }
    pub fn report(&self) -> Value {
        let s = &self.stats;
        json!({
            "on": knockback_on(),
            "offSwitch": format!("{KNOCKBACK_ENV}=0"),
            "requests": s.requests, "started": s.started, "moved": s.moved, "rayStopped": s.ray_stopped,
            "immune": s.immune, "noStart": s.no_start, "noUnit": s.no_unit, "getHitsAfter": s.get_hits_after, "ended": s.ended,
            "active": self.active.len(),
            "rule": "SOURCE D2MOO 2eef3a65 SUnitDmg monster branch + MONSTERMODE_Start/End/UpdateKnockback + PATH_Knockback_Server (3 sub-tiles away, Chebyshev integer scaling) + PATH_RayTrace (unit pattern, move mask) at 4096 (50 HD/s); HOST: request applied at the next monster tick, slide on the viewer clock"
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test grid: every cell free except `walls`; outside `[0, n)` blocked.
    struct G {
        n: i32,
        walls: Vec<Cell>,
    }
    impl PathGrid for G {
        fn mask(&self, c: Cell) -> u16 {
            if c[0] < 0 || c[1] < 0 || c[0] >= self.n || c[1] >= self.n {
                return mask::BLANK | mask::WALL;
            }
            if self.walls.contains(&c) { mask::WALL } else { 0 }
        }
    }

    fn cow() -> KnockKind {
        KnockKind { id: "hellbovine".into(), has_kb: true, has_gh: true, sand_leaper: false, move_mask: move_mask(false, true), size: UnitSize::Small }
    }

    #[test]
    fn target_is_three_sub_tiles_away_from_the_attacker() {
        // Along an axis, on the diagonal, and the integer scaling of the other cases (C division toward zero).
        assert_eq!(knockback_target([50, 50], [45, 50], 5), [53, 50]);
        assert_eq!(knockback_target([50, 50], [55, 50], 5), [47, 50]);
        assert_eq!(knockback_target([50, 50], [48, 48], 5), [53, 53]);
        assert_eq!(knockback_target([50, 50], [46, 49], 5), [53, 50]);
        assert_eq!(knockback_target([50, 50], [45, 47], 5), [53, 51]);
        assert_eq!(knockback_target([50, 50], [54, 51], 5), [47, 50]);
        // Sand leaper: distance 10 gives 6 sub-tiles.
        assert_eq!(knockback_target([50, 50], [40, 50], 10), [56, 50]);
        // Same cell: no delta.
        assert_eq!(knockback_target([50, 50], [50, 50], 5), [50, 50]);
    }

    #[test]
    fn slides_away_at_fifty_hd_per_second_and_faces_the_attacker() {
        let g = G { n: 200, walls: vec![] };
        // Unit at cell (50, 50) centre (101, 101); attacker 8 cells west.
        let s = knockback_start(&g, &cow(), true, [101.0, 101.0], [85.0, 101.0]);
        let KnockStart::Started { to, moves, facing } = s else { panic!("{s:?}") };
        assert!(moves);
        assert_eq!(to, [107.0, 101.0]);
        // Facing back toward the attacker (west, pi).
        assert!((facing.unwrap().abs() - std::f32::consts::PI).abs() < 1e-5);
        assert!((KNOCKBACK_HD_PER_S - 50.0).abs() < 1e-4);
        // 6 HD at 50 HD/s: 0.12 s (3 frames at 25 Hz).
        let (p, done) = slide_step([101.0, 101.0], to, 0.06);
        assert!(!done && (p[0] - 104.0).abs() < 1e-4);
        let (p, done) = slide_step(p, to, 0.07);
        assert!(done && p == to);
    }

    #[test]
    fn a_wall_stops_the_slide_at_the_last_free_cell() {
        // SMALL pattern: the centre plus the four neighbours. A wall at x = 53 blocks the centre at 52, so the end is 51.
        let g = G { n: 200, walls: (40..60).map(|y| [53, y]).collect() };
        let end = knockback_path(&g, &cow(), [50, 50], [45, 50]);
        assert_eq!(end, Some([51, 50]));
        // A wall right behind the unit: the pattern at 51 already touches it, so there is no path point.
        let g = G { n: 200, walls: (40..60).map(|y| [52, y]).collect() };
        assert_eq!(knockback_path(&g, &cow(), [50, 50], [45, 50]), None);
        let KnockStart::Started { moves, to, .. } = knockback_start(&g, &cow(), true, [101.0, 101.0], [91.0, 101.0]) else { panic!() };
        assert!(!moves && to == [101.0, 101.0]);
        // A door stops a monster without opendoors but not a hell bovine (opendoors 1: mask 0x3401).
        struct D;
        impl PathGrid for D {
            fn mask(&self, c: Cell) -> u16 {
                if c[0] == 52 { mask::DOOR } else { 0 }
            }
        }
        assert_eq!(knockback_path(&D, &cow(), [50, 50], [45, 50]), Some([53, 50]));
        let zombie = KnockKind { move_mask: move_mask(false, false), ..cow() };
        assert_eq!(knockback_path(&D, &zombie, [50, 50], [45, 50]), None);
    }

    #[test]
    fn immune_kinds_and_dead_units_get_no_knockback() {
        let g = G { n: 200, walls: vec![] };
        let no_kb = KnockKind { has_kb: false, ..cow() };
        assert_eq!(knockback_start(&g, &no_kb, true, [101.0, 101.0], [85.0, 101.0]), KnockStart::Immune);
        let no_gh = KnockKind { has_gh: false, ..cow() };
        assert_eq!(knockback_start(&g, &no_gh, true, [101.0, 101.0], [85.0, 101.0]), KnockStart::NoStart);
        assert_eq!(knockback_start(&g, &cow(), false, [101.0, 101.0], [85.0, 101.0]), KnockStart::NoUnit);
        let mut k = Knockbacks::default();
        k.start(&g, 7, &no_kb, true, [101.0, 101.0], [85.0, 101.0]);
        assert!(!k.active(7));
        assert_eq!(k.stats.immune, 1);
    }

    #[test]
    fn far_or_same_cell_attackers_give_no_slide() {
        let g = G { n: 400, walls: vec![] };
        // 101 sub-tiles away on x: D2Common_10142 refuses the path.
        assert_eq!(knockback_path(&g, &cow(), [150, 50], [49, 50]), None);
        assert_eq!(knockback_path(&g, &cow(), [150, 50], [50, 50]), Some([153, 50]));
        assert_eq!(knockback_path(&g, &cow(), [50, 50], [50, 50]), None);
        // Attacker at coordinate 0 on an axis.
        assert_eq!(knockback_path(&g, &cow(), [50, 50], [0, 50]), None);
    }

    #[test]
    fn the_clip_end_plays_get_hit_and_frozen_units_hold() {
        let g = G { n: 200, walls: vec![] };
        let mut k = Knockbacks::default();
        k.start(&g, 3, &cow(), true, [101.0, 101.0], [85.0, 101.0]);
        assert!(k.active(3));
        assert_eq!(k.step(3, [101.0, 101.0], 0.04, true), None);
        assert_eq!(k.step(3, [101.0, 101.0], 0.04, false), Some([103.0, 101.0]));
        assert_eq!(k.end(3, &cow(), false), AfterKnock::GetHit);
        assert!(!k.active(3));
        assert_eq!(k.step(3, [103.0, 101.0], 0.04, false), None);
        k.start(&g, 4, &cow(), true, [101.0, 101.0], [85.0, 101.0]);
        k.start(&g, 5, &cow(), true, [101.0, 101.0], [85.0, 101.0]);
        assert_eq!(k.retain(|id| if id == 5 { SlideUnit::InKb } else { SlideUnit::Gone }), 1);
        assert!(!k.active(4) && k.active(5) && k.stats.ended == 1);
        // joint4 (2026-11-21): a slide whose unit left KB for GH counts as a get-hit after the knockback.
        assert_eq!(k.stats.get_hits_after, 1, "end() above");
        assert_eq!(k.retain(|_| SlideUnit::GetHit), 1);
        assert!(!k.active(5));
        assert_eq!((k.stats.ended, k.stats.get_hits_after), (2, 2));
        let leaper = KnockKind { sand_leaper: true, ..cow() };
        assert_eq!(leaper.distance(), 10);
        assert_eq!(after_knockback(&leaper, false), AfterKnock::AiThink { frames: 15 });
        assert_eq!(after_knockback(&leaper, true), AfterKnock::AiThink { frames: 45 });
        assert_eq!(after_knockback(&KnockKind { has_gh: false, ..cow() }, false), AfterKnock::AiThink { frames: 1 });
        assert!(k.report()["rule"].as_str().unwrap().starts_with("SOURCE"));
    }

    #[test]
    fn rows_masks_and_the_off_switch() {
        let ms = "Id\tBaseId\tflying\topendoors\nhellbovine\thellbovine\t\t1\nzombie1\tzombie1\t\t\nsandleaper1\tsandleaper1\t\t\nbat1\tbat1\t1\t\n";
        let ms2 = "Id\tSizeX\tmGH\tmKB\nhellbovine\t2\t1\t1\nzombie1\t2\t1\t1\nsandleaper1\t2\t1\t1\nbat1\t1\t1\t\n";
        let cow = KnockKind::from_tables(ms, ms2, "hellbovine").unwrap();
        assert_eq!((cow.has_kb, cow.has_gh, cow.sand_leaper, cow.move_mask, cow.size), (true, true, false, 0x3401, UnitSize::Small));
        assert_eq!(KnockKind::from_tables(ms, ms2, "zombie1").unwrap().move_mask, 0x3c01);
        assert!(KnockKind::from_tables(ms, ms2, "sandleaper1").unwrap().sand_leaper);
        let bat = KnockKind::from_tables(ms, ms2, "bat1").unwrap();
        assert_eq!((bat.has_kb, bat.move_mask), (false, 0x1804));
        assert!(KnockKind::from_tables(ms, ms2, "nope").is_err());
        assert!(knockback_on_value(None) && knockback_on_value(Some("1")) && !knockback_on_value(Some("0")));
    }

    #[test]
    fn the_request_ring_hands_over_each_request_once() {
        let mut c = 0;
        let _ = take_knockbacks(&mut c);
        if !knockback_on() {
            return;
        }
        assert!(request_knockback(11, [1.0, 0.0, 2.0]));
        // A request of another test thread never reaches this thread's ring.
        std::thread::spawn(|| assert!(request_knockback(12, [3.0, 0.0, 4.0]))).join().unwrap();
        let got = take_knockbacks(&mut c);
        assert_eq!(got.iter().map(|r| (r.unit, r.from)).collect::<Vec<_>>(), vec![(11, [1.0, 0.0, 2.0])]);
        assert!(take_knockbacks(&mut c).is_empty());
    }
}
