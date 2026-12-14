//! CPU port of the game's 18 x 18 terrain ring as the grass and clutter
//! placement sees it: the desired ring origin from the control unit, the reset / shift
//! rule, the two dirty banks, the per-frame taker and the CB10 rows it feeds, and the
//! session ring anchor (last reset origin) that fixes the physical ring phase of every
//! window.
//!
//! Evidence (STATIC): wiki/Technical/Grass at the camp exit grassref.md, section
//! "Game ring origin, skip mask and force map". The shift rule is the ring reconstruction; this
//! file adds the origin source, the taker and the anchor.
//!
//! The ring struct is a CPU model (tests); the viewer uses only the anchor (see the anchor
//! section). Inputs the source takes from elsewhere stay caller inputs: the unit position,
//! the per-cell entry presence and the visibility test (HYPOTHESIS: a view-frustum test of
//! the cell's bounding box; not ported).

/// Ring edge in cells.
pub const RING: i32 = 18;
/// Cells in the ring.
pub const CELLS: usize = 324;
/// Largest per-axis move handled by the shift loops; larger moves reset the ring.
pub const SMALL_MOVE_MAX: i32 = 324;
/// Pending cells the taker fills up to per frame when fewer are visible.
pub const TAKE_PER_FRAME: usize = 2;
/// Offset from the ring centre cell to the ring origin cell.
pub const CENTRE_TO_ORIGIN: i32 = 9;

/// The source's wrap to 0..17: truncating division with a pre-correction for negative
/// values (exact sequence of the source; equal to `rem_euclid(18)` on the admitted
/// phase temporaries -324..341).
pub fn source_wrap18(n: i32) -> i32 {
    let mut n = n;
    if n < 0 {
        n += 18 * (1 - n / 18);
    }
    n - 18 * (n / 18)
}

/// The taker's centred wrap to -9..8 (same truncating sequence, shifted by 9).
pub fn centred_wrap18(n: i32) -> i32 {
    let mut n = n;
    if n < -9 {
        n += 18 * (1 - (n + 9) / 18);
    }
    let c = n + 9;
    c - 18 * (c / 18) - 9
}

/// Desired ring origin from the control unit (SOURCE; the unit getter itself is a
/// HYPOTHESIS: the player / control unit).
///
/// * `x_sub`, `y_sub`: the unit's subtile position (dynamic units: path words, static
///   units: path dwords); converted to f32 like the source.
/// * `y`: the height component of the unit's world position from the source helper.
///
/// centre.x = trunc(x_sub / 5), centre.z = trunc((y / sqrt(200)) / 10) - trunc(y_sub / -5),
/// origin = centre - 9. The ring centre therefore sits on the act tile (subtile / 5).
pub fn desired_origin(x_sub: u32, y_sub: u32, y: f32) -> (i32, i32) {
    let k = 200.0f32.sqrt();
    let cx = (x_sub as f32 / 5.0) as i32 - (0.0f32 / -10.0) as i32;
    let cz = ((y / k) / 10.0) as i32 - (y_sub as f32 / -5.0) as i32;
    (cx - CENTRE_TO_ORIGIN, cz - CENTRE_TO_ORIGIN)
}

/// One ring cell: world cell coordinate and fixed physical slot coordinate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RingCell {
    pub world: (i32, i32),
    pub physical: (i32, i32),
}

/// A 324-bit cell set (bit = physical slot x + 18 * y), six qwords like the source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellBits(pub [u64; 6]);

impl CellBits {
    pub fn get(&self, slot: usize) -> bool {
        self.0[slot >> 6] >> (slot & 63) & 1 == 1
    }
    pub fn set(&mut self, slot: usize) {
        self.0[slot >> 6] |= 1u64 << (slot & 63);
    }
    pub fn clear(&mut self, slot: usize) {
        self.0[slot >> 6] &= !(1u64 << (slot & 63));
    }
    pub fn count(&self) -> u32 {
        self.0.iter().map(|q| q.count_ones()).sum()
    }
}

/// The game ring state that the grass and clutter placement reads.
#[derive(Clone, Debug)]
pub struct GameRing {
    pub origin: (i32, i32),
    pub phase: (i32, i32),
    pub end: (i32, i32),
    pub cells: Vec<RingCell>,
    /// Bank 0: cells waiting for a terrain rebuild (CB10 rows 4..6 copy this bank).
    pub pending: CellBits,
    /// Bank 1: cells handed to the rebuild (read and cleared by the graphics producers).
    pub taken: CellBits,
    /// Byte flag "a pending bit was set"; cleared when the CB10 rows are copied.
    pub flag: bool,
}

impl Default for GameRing {
    fn default() -> Self {
        Self::new()
    }
}

impl GameRing {
    /// Constructor: physical slots row-major, banks zero, then a reset to origin (0, 0).
    pub fn new() -> Self {
        let cells = (0..RING)
            .flat_map(|y| (0..RING).map(move |x| RingCell { world: (0, 0), physical: (x, y) }))
            .collect();
        let mut ring = Self {
            origin: (0, 0),
            phase: (0, 0),
            end: (0, 0),
            cells,
            pending: CellBits::default(),
            taken: CellBits::default(),
            flag: false,
        };
        ring.reset((0, 0));
        ring
    }

    fn slot(x: i32, y: i32) -> usize {
        (x + RING * y) as usize
    }

    fn mark(&mut self, slot: usize) {
        self.pending.set(slot);
        self.flag = true;
    }

    /// Reset: every world cell = desired + physical, all 324 pending, phase 0, end 17.
    pub fn reset(&mut self, desired: (i32, i32)) {
        for s in 0..CELLS {
            let p = self.cells[s].physical;
            self.cells[s].world = (desired.0 + p.0, desired.1 + p.1);
            self.mark(s);
        }
        self.origin = desired;
        self.phase = (0, 0);
        self.end = (RING - 1, RING - 1);
    }

    /// Per-frame ring update with the desired origin. Returns true when it reset.
    pub fn advance(&mut self, desired: (i32, i32)) -> bool {
        if desired == self.origin {
            return false;
        }
        let dx = desired.0 - self.origin.0;
        let dy = desired.1 - self.origin.1;
        if dx.abs() > SMALL_MOVE_MAX || dy.abs() > SMALL_MOVE_MAX {
            self.reset(desired);
            return true;
        }
        let (old_phase, old_end) = (self.phase, self.end);
        // X first: columns crossed, rows 0..17 ascending, each cell marked at once.
        for j in 0..dx.abs() {
            let (col, step) = if dx > 0 {
                (source_wrap18(old_phase.0 + j), RING)
            } else {
                (source_wrap18(old_end.0 - j), -RING)
            };
            for row in 0..RING {
                let s = Self::slot(col, row);
                self.cells[s].world.0 += step;
                self.mark(s);
            }
        }
        // Then Y: rows crossed, columns 0..17 ascending.
        for j in 0..dy.abs() {
            let (row, step) = if dy > 0 {
                (source_wrap18(old_phase.1 + j), RING)
            } else {
                (source_wrap18(old_end.1 - j), -RING)
            };
            for col in 0..RING {
                let s = Self::slot(col, row);
                self.cells[s].world.1 += step;
                self.mark(s);
            }
        }
        self.origin = desired;
        self.phase.0 = source_wrap18(old_phase.0 + dx);
        self.end.0 = source_wrap18(old_end.0 + dx);
        self.phase.1 = source_wrap18(old_phase.1 + dy);
        self.end.1 = source_wrap18(old_end.1 + dy);
        false
    }

    /// Physical slot of a local cell (0..17, 0..17 from the origin).
    pub fn slot_of_local(&self, local: (i32, i32)) -> usize {
        Self::slot(source_wrap18(self.phase.0 + local.0), source_wrap18(self.phase.1 + local.1))
    }

    /// Per-frame taker. Every pending slot with an entry that is visible is taken; when
    /// fewer than two are visible, the nearest pending (wrapped squared distance from the
    /// local centre cell 9,9, ties to the lower slot) fill up to two. Taken slots move
    /// from the pending bank to the taken bank. Returns the taken slots in source order.
    pub fn take(
        &mut self,
        has_entry: impl Fn(usize) -> bool,
        mut visible: impl FnMut(usize) -> bool,
    ) -> Vec<usize> {
        let cx = self.phase.0 + CENTRE_TO_ORIGIN;
        let cy = self.phase.1 + CENTRE_TO_ORIGIN;
        let mut taken: Vec<usize> = Vec::new();
        let mut best: Vec<(i32, f32)> = vec![(-1, f32::MAX)];
        for i in 0..CELLS {
            if !self.pending.get(i) || !has_entry(i) {
                continue;
            }
            if visible(i) {
                taken.push(i);
                continue;
            }
            let q = i as i32 / RING;
            let dxw = centred_wrap18(RING * q - i as i32 + cx);
            let dyw = centred_wrap18(cy - q);
            let d = (dxw * dxw + dyw * dyw) as f32;
            if let Some(at) = best.iter().position(|e| e.1 > d) {
                best.insert(at, (i as i32, d));
                if best.len() > TAKE_PER_FRAME {
                    best.pop();
                }
            }
        }
        if taken.len() < TAKE_PER_FRAME {
            for &(s, _) in &best {
                if s == -1 {
                    break;
                }
                taken.push(s as usize);
                if taken.len() >= TAKE_PER_FRAME {
                    break;
                }
            }
        }
        for &s in &taken {
            self.pending.clear(s);
            self.taken.set(s);
        }
        taken
    }

    /// CB10 rows 4..6 as 12 dwords: bit i = pending bank bit i (physical slot order).
    /// Copying them clears the byte flag, as the source copy does.
    pub fn cb10_rows4_6(&mut self) -> [u32; 12] {
        let mut rows = [0u32; 12];
        for i in 0..CELLS {
            if self.pending.get(i) {
                rows[i / 32] |= 1 << (i % 32);
            }
        }
        self.flag = false;
        rows
    }

    /// CB10 row 3.zw = (origin - phase) * 10 (Grass ring origin A5 1129 page).
    pub fn cb10_row3_zw(&self) -> [f32; 2] {
        [
            (self.origin.0 - self.phase.0) as f32 * 10.0,
            (self.origin.1 - self.phase.1) as f32 * 10.0,
        ]
    }

    /// Source invariants of an owned update history: end = wrap(phase + 17) and
    /// cell[slot_of_local(l)].world = origin + l for every local cell.
    pub fn coherent(&self) -> bool {
        if self.end.0 != source_wrap18(self.phase.0 + 17) || self.end.1 != source_wrap18(self.phase.1 + 17) {
            return false;
        }
        (0..RING).all(|ly| {
            (0..RING).all(|lx| {
                self.cells[self.slot_of_local((lx, ly))].world == (self.origin.0 + lx, self.origin.1 + ly)
            })
        })
    }
}


// ---------------------------------------------------------------------------------------
// Ring anchor (grassref RF2 2026-11-25, GR1 2026-11-27): the physical ring phase.
//
// SOURCE (STATIC): on construction and on a move of more than 324 cells on an axis the game
// resets its ring with origin = desired origin and phase (0, 0); small moves keep
// physical slot = (world cell - O_reset) mod 18. So the physical slot of a cell is
// (cell - A) mod 18 with A = the last reset origin (the control unit's act tile - 9),
// not cell mod 18. The composite's material lookup uses the physical tile (2-tile
// period) and the grass/Clutter layer table follows from it (GPU parity: the River
// stair layer is 3 for odd phases, 1 for (0,0)).
//
// Lifetime (GR1, STATIC): the ring lives in process globals and is built once by the renderer-manager
// initializer on the graphics startup path. The desired origin has two writers: the
// in-game control unit path and the UI Camera3DWidget, which the installed main menu
// layout uses for the character-select act vignettes near world 0. Entering a game from
// character select is therefore a move of far more than 324 cells: the ring resets at
// the arrival tile of every game join. Later act changes, waypoints and town portals
// reset only when they move more than 324 cells (e.g. Inner Cloister -> town portal);
// Harrogath -> Rogue Encampment does not. Runtime activation of the menu camera is a
// HYPOTHESIS (layout flags activateOnOpened / activateOnMessage, not observed).
//
// Here A is one session anchor in window-key tiles (the plan frame of the window keys;
// the act-frame shift cancels in (cell - A)). Only A mod 18 changes any output. The
// viewer starts like a game join, so its start tile gives A. Later large moves inside a
// viewer session are NOT modelled (open difference).
// `D2R_RING_ANCHOR`: unset = the caller's anchor (DEFAULT ON once a caller sets one);
// `0` / `off` / `false` = the old phase (cell mod 18, A = 0); `x,z` = an explicit anchor
// in window-key tiles that overrides the caller (diagnostic: the reset tile of another
// arrival route, e.g. a town portal or waypoint arrival).
// ---------------------------------------------------------------------------------------

static ANCHOR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);

/// The `D2R_RING_ANCHOR` mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorMode {
    /// The anchor the caller sets (default).
    Caller,
    /// The old phase: cell mod 18 (A = 0).
    Off,
    /// An explicit anchor in window-key tiles.
    Explicit([i32; 2]),
}

fn anchor_env() -> AnchorMode {
    static S: std::sync::OnceLock<AnchorMode> = std::sync::OnceLock::new();
    *S.get_or_init(|| {
        let v = std::env::var("D2R_RING_ANCHOR").ok();
        let m = anchor_mode(v.as_deref());
        if let (Some(v), AnchorMode::Caller) = (&v, m) {
            if !matches!(v.trim(), "" | "1" | "on" | "true") {
                eprintln!("[grassref] D2R_RING_ANCHOR={v:?} not understood (0 | x,z); the caller's anchor is used");
            }
        }
        m
    })
}

/// Parses a `D2R_RING_ANCHOR` value.
pub fn anchor_mode(v: Option<&str>) -> AnchorMode {
    let Some(v) = v.map(str::trim) else { return AnchorMode::Caller };
    if matches!(v, "0" | "off" | "false") {
        return AnchorMode::Off;
    }
    let mut it = v.split(',').map(|s| s.trim().parse::<i32>());
    match (it.next(), it.next(), it.next()) {
        (Some(Ok(x)), Some(Ok(z)), None) => AnchorMode::Explicit([x, z]),
        _ => AnchorMode::Caller,
    }
}

/// Ring anchor (reset origin) for a start position in world units (10 units per tile):
/// the centre tile `floor(u / 10)` minus [`CENTRE_TO_ORIGIN`], per axis.
pub fn anchor_from_units(units: [f32; 2]) -> [i32; 2] {
    units.map(|u| (u / 10.0).floor() as i32 - CENTRE_TO_ORIGIN)
}

/// [`anchor_from_units`] for a world position `[x, height, z]` with the source's height
/// term on z: `trunc((height / sqrt 200) / 10)` cells (0 below height 141.42; see
/// [`desired_origin`]). SOURCE formula; that the viewer's world height is the game's
/// height value is a HYPOTHESIS (both are 10 HD units per tile).
pub fn anchor_from_world(p: [f32; 3]) -> [i32; 2] {
    let [x, z] = anchor_from_units([p[0], p[2]]);
    [x, z + height_cells(p[1])]
}

/// The source's height term in cells: `trunc((y / sqrt 200) / 10)`.
pub fn height_cells(y: f32) -> i32 {
    ((y / 200.0f32.sqrt()) / 10.0) as i32
}

/// Sets the session ring anchor (window-key tiles). Call before any window is produced:
/// windows produced earlier keep the phase they were built with.
pub fn set_ring_anchor(a: [i32; 2]) {
    let p = ((a[0] as u32 as u64) << 32) | a[1] as u32 as u64;
    ANCHOR.store(p, std::sync::atomic::Ordering::Release);
}

/// The effective anchor: an explicit `D2R_RING_ANCHOR=x,z`, else the set anchor, else
/// (0, 0) (none set, or `D2R_RING_ANCHOR=0`).
pub fn ring_anchor() -> [i32; 2] {
    effective_anchor(anchor_env(), ANCHOR.load(std::sync::atomic::Ordering::Acquire))
}

fn effective_anchor(mode: AnchorMode, p: u64) -> [i32; 2] {
    match mode {
        AnchorMode::Off => [0, 0],
        AnchorMode::Explicit(a) => a,
        AnchorMode::Caller if p == u64::MAX => [0, 0],
        AnchorMode::Caller => [(p >> 32) as u32 as i32, p as u32 as i32],
    }
}

/// Physical ring slot of a tile (per axis): (tile - A) mod 18.
pub fn ring_phase(tile: [i32; 2]) -> [i32; 2] {
    ring_phase_with(tile, ring_anchor())
}

/// [`ring_phase`] for an explicit anchor.
pub fn ring_phase_with(tile: [i32; 2], a: [i32; 2]) -> [i32; 2] {
    [(tile[0] - a[0]).rem_euclid(RING), (tile[1] - a[1]).rem_euclid(RING)]
}

/// The ring origin tile a window at `key` sees (CB10[3].zw / 10): key - phase(key).
pub fn ring_base(key: [i32; 2]) -> [i32; 2] {
    let p = ring_phase(key);
    [key[0] - p[0], key[1] - p[1]]
}

/// Cache identity of the anchor: A mod 18 per axis (the only part any output depends on).
/// Every cache of window packets, terrain rings or grass inputs built across launches must
/// include it, or a restart with another anchor reuses an incompatible ring phase.
pub fn ring_anchor_class() -> [u8; 2] {
    let a = ring_anchor();
    [a[0].rem_euclid(RING) as u8, a[1].rem_euclid(RING) as u8]
}

/// Cache identity of every window output this ring changes (RF2): the ring anchor class
/// ([`ring_anchor_class`]) and the composite act frame shift (`game_frame::shift`, (0, 0)
/// when off). A cross-launch cache of window packets, terrain rings or grass inputs must key on
/// all four values; the grass/Clutter CB shift of `d2r-render` grass_frame is applied at bind
/// time and is not part of the stored window bytes.
pub fn window_cache_identity() -> [i32; 4] {
    let c = ring_anchor_class();
    let f = super::game_frame::shift().unwrap_or([0, 0]);
    [i32::from(c[0]), i32::from(c[1]), f[0], f[1]]
}

/// One status line for the viewer log.
pub fn anchor_status() -> String {
    let set = ANCHOR.load(std::sync::atomic::Ordering::Acquire) != u64::MAX;
    format!(
        "ring anchor: {} anchor {:?} class {:?} (physical slot = (tile - A) mod 18; reset at the start like a game join; D2R_RING_ANCHOR=0 off, =x,z explicit)",
        match anchor_env() {
            AnchorMode::Off => "OFF (env)",
            AnchorMode::Explicit(_) => "EXPLICIT (env)",
            AnchorMode::Caller if set => "ON",
            AnchorMode::Caller => "unset",
        },
        ring_anchor(),
        ring_anchor_class()
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn anchor_phase_rules() {
        use AnchorMode::*;
        assert_eq!(anchor_mode(None), Caller);
        assert_eq!(anchor_mode(Some("1")), Caller);
        assert_eq!(anchor_mode(Some("0")), Off);
        assert_eq!(anchor_mode(Some(" off ")), Off);
        assert_eq!(anchor_mode(Some("57, -15")), Explicit([57, -15]));
        assert_eq!(anchor_mode(Some("57")), Caller);
        assert_eq!(anchor_mode(Some("1,2,3")), Caller);
        let set = ((7u32 as u64) << 32) | (-3i32 as u32 as u64);
        assert_eq!(effective_anchor(Caller, set), [7, -3]);
        assert_eq!(effective_anchor(Caller, u64::MAX), [0, 0]);
        assert_eq!(effective_anchor(Off, set), [0, 0]);
        assert_eq!(effective_anchor(Explicit([61, 22]), set), [61, 22]);
        // Height term on z only: none below 141.42, one cell from there.
        assert_eq!(anchor_from_world([665.0, 141.0, 245.0]), [57, 15]);
        assert_eq!(anchor_from_world([665.0, 141.5, 245.0]), [57, 16]);
        assert_eq!(height_cells(-100.0), 0);
        assert_eq!(anchor_from_units([16132.5, 12925.0]), [1604, 1283]);
        assert_eq!(anchor_from_units([-0.5, 0.0]), [-10, -9]);
        let a = [7, -3];
        for t in [[0, 0], [7, -3], [-25, 40], [1613, 1292]] {
            let p = ring_phase_with(t, a);
            assert!((0..2).all(|i| (0..18).contains(&p[i]) && (t[i] - a[i] - p[i]).rem_euclid(18) == 0));
        }
        assert_eq!(ring_phase_with([5, 4], [0, 0]), [5, 4]);
        assert_eq!(ring_phase_with([7, -3], a), [0, 0]);
    }

    use super::*;

    #[test]
    fn wraps_match_the_source_sequence() {
        for n in -324..=341 {
            assert_eq!(source_wrap18(n), n.rem_euclid(18), "n={n}");
            let c = centred_wrap18(n);
            assert!((-9..=8).contains(&c), "n={n} c={c}");
            assert_eq!((c - n).rem_euclid(18), 0, "n={n}");
        }
    }

    #[test]
    fn desired_origin_is_act_tile_minus_nine() {
        // Seed 3101 camp exit: subtile (5320, 5400) = act tile (1064, 1080).
        assert_eq!(desired_origin(5320, 5400, 0.0), (1055, 1071));
        assert_eq!(desired_origin(5324, 5404, 100.0), (1055, 1071));
        // The height term moves z by trunc(y / (10 sqrt 200)).
        assert_eq!(desired_origin(5320, 5400, 1500.0), (1055, 1081));
    }

    #[test]
    fn new_ring_is_reset_at_zero() {
        let ring = GameRing::new();
        assert_eq!((ring.origin, ring.phase, ring.end), ((0, 0), (0, 0), (17, 17)));
        assert_eq!(ring.pending.count(), 324);
        assert!(ring.flag && ring.coherent());
    }

    #[test]
    fn small_moves_keep_the_ring_coherent() {
        let mut ring = GameRing::new();
        assert!(ring.advance((1055, 1071))); // first real origin is a large move
        ring.pending = CellBits::default();
        assert!(!ring.advance((1056, 1071)));
        assert_eq!((ring.phase, ring.end), ((1, 0), (0, 17)));
        assert_eq!(ring.pending.count(), 18, "one entering column");
        assert!(ring.coherent());
        ring.pending = CellBits::default();
        ring.advance((1057, 1072));
        assert_eq!(ring.pending.count(), 35, "one column and one row, the corner twice");
        let walk = [(-1, 0), (0, -1), (-3, 2), (18, 0), (0, -18), (5, 7), (-20, -1), (324, 0), (-324, 3)];
        for (dx, dy) in walk {
            let o = ring.origin;
            assert!(!ring.advance((o.0 + dx, o.1 + dy)));
            assert!(ring.coherent(), "after ({dx}, {dy})");
        }
    }

    #[test]
    fn step_eighteen_keeps_phase_and_moves_every_cell() {
        let mut ring = GameRing::new();
        ring.advance((3, 4));
        let phase = ring.phase;
        ring.advance((21, 4));
        assert_eq!(ring.phase, phase);
        assert!(ring.coherent());
    }

    #[test]
    fn large_moves_reset() {
        let mut ring = GameRing::new();
        ring.advance((100, 100));
        ring.advance((101, 100));
        assert!(ring.advance((101 + 325, 100)));
        assert_eq!((ring.phase, ring.end), ((0, 0), (17, 17)));
        assert_eq!(ring.pending.count(), 324);
        assert!(ring.coherent());
    }

    #[test]
    fn camp_arrival_routes_keep_the_act_frame_reset_class() {
        // Seed 3101 Camp plan origin in act tiles. The arrival cells are
        // from the classic collision reconstruction, assuming zero height cells.
        let camp_offset = [1064, 1080];
        let camp_town_portal = desired_origin(5673, 5558, 0.0);
        let camp_fresh = desired_origin(5653, 5523, 0.0);
        let camp_waypoint = desired_origin(5638, 5493, 0.0);
        let harrogath_fresh = desired_origin(5098, 5023, 0.0);
        let camp_class = |ring: &GameRing| {
            let [x, z] = ring.cb10_row3_zw().map(|v| (v / 10.0) as i32);
            [(x - camp_offset[0]).rem_euclid(RING), (z - camp_offset[1]).rem_euclid(RING)]
        };

        let mut ring = GameRing::new();
        // The Cloister level origin suffices to exercise the large move.
        assert!(ring.advance(desired_origin(20_000, 5_000, 0.0)));
        assert!(ring.advance(camp_town_portal));
        assert_eq!(camp_class(&ring), [7, 4]);

        // Character select exercises the second desired-origin writer.
        assert!(ring.advance((-4, 39)));
        assert!(ring.advance(camp_fresh));
        assert_eq!(camp_class(&ring), [3, 15]);

        assert!(ring.advance((-4, 39)));
        assert!(ring.advance(harrogath_fresh));
        assert!(!ring.advance(camp_waypoint));
        assert_eq!(camp_class(&ring), [0, 5]);

        // A hypothetical reset at the Act I waypoint gives the same material
        // parity but a different physical ring class.
        ring.reset(camp_waypoint);
        assert_eq!(camp_class(&ring), [0, 9]);
    }

    #[test]
    fn taker_takes_visible_then_two_nearest() {
        let mut ring = GameRing::new();
        // Nothing visible: the two nearest to local (9, 9) = slot 9 + 18 * 9 = 171, then
        // its four neighbours at distance 1 (lowest slot first: 153).
        let t = ring.take(|_| true, |_| false);
        assert_eq!(t, vec![171, 153]);
        assert!(!ring.pending.get(171) && ring.taken.get(171) && ring.taken.get(153));
        // Visible cells are all taken, with no nearest fill once two are visible.
        let t = ring.take(|_| true, |s| s < 5);
        assert_eq!(t, vec![0, 1, 2, 3, 4]);
        // Slots without an entry are skipped and stay pending.
        // Left: 189 at distance 1, then the distance-2 cells, lowest slot first (152).
        let t = ring.take(|s| s != 170 && s != 172, |_| false);
        assert_eq!(t, vec![189, 152]);
        assert!(ring.pending.get(170) && ring.pending.get(172));
    }

    #[test]
    fn taker_centre_follows_the_phase() {
        let mut ring = GameRing::new();
        ring.advance((1, 0)); // phase x = 1: local (9, 9) is physical (10, 9)
        ring.pending = CellBits::default();
        ring.pending.set(GameRing::slot(10, 9));
        ring.pending.set(GameRing::slot(0, 0));
        ring.pending.set(GameRing::slot(1, 0));
        let t = ring.take(|_| true, |_| false);
        assert_eq!(t[0], ring.slot_of_local((9, 9)));
        assert_eq!(t.len(), 2);
    }

    #[test]
    fn reset_settles_in_162_hidden_frames_and_rows_follow_bank0() {
        let mut ring = GameRing::new();
        let rows = ring.cb10_rows4_6();
        assert_eq!(rows[..10], [u32::MAX; 10]);
        assert_eq!(rows[10], 0xf);
        assert_eq!(rows[11], 0);
        assert!(!ring.flag);
        let mut frames = 0;
        while ring.pending.count() > 0 {
            ring.take(|_| true, |_| false);
            frames += 1;
        }
        assert_eq!(frames, 162);
        assert_eq!(ring.cb10_rows4_6(), [0; 12]);
    }

    #[test]
    fn row3_is_origin_minus_phase() {
        let mut ring = GameRing::new();
        ring.advance((1055, 1071));
        ring.advance((1057, 1070));
        assert_eq!(ring.cb10_row3_zw(), [(1057 - 2) as f32 * 10.0, (1070 - 17) as f32 * 10.0]);
    }
}
