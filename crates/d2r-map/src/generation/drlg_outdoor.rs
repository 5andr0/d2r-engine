//! Act I outdoor level grid generation, ported from PieceGenerator.cpp.
//!
//! The function bodies are D2MOO reconstructions of D2Common code (MIT, "Copyright (c)
//! 2020-2025 The Phrozen Keep community"): DrlgOutdoors.cpp, DrlgOutPlace.cpp,
//! DrlgOutWild.cpp, DrlgVer.cpp, DrlgGrid.cpp as lifted by the blood-moor-map-worker
//! `prepare_layout*.py` scripts. Unnamed helpers are identified by their purpose. Pointer
//! graphs become arena indices; C++ `throw`/`assert`/undefined behaviour become
//! [`GenerateError`] values so callers can reproduce the reference executable's aborts.

use super::d2moo_tables::*;
use super::layout::{GenerateError, LayoutTables, LvlPrest};
use super::seed::Seed;

pub(crate) type R<T> = Result<T, GenerateError>;

// D2DrlgOutdoorPackedGrid2InfoStrc bits (pGrid[2]).
pub(crate) const G2_UNKB00: u32 = 0x1;
pub(crate) const G2_HAS_DIRECTION: u32 = 0x2;
pub(crate) const G2_UNKB07: u32 = 0x80;
pub(crate) const G2_UNKB08_BLANK: u32 = 0x100;
pub(crate) const G2_HAS_PICKED_FILE: u32 = 0x200;
pub(crate) const G2_LVL_LINK: u32 = 0x400;
pub(crate) const G2_UNKB12: u32 = 0x1000;
pub(crate) const G2_PICKED_FILE_MASK: u32 = 0xF0000;

pub(crate) fn picked_file(v: u32) -> i32 {
    ((v >> 16) & 0xF) as i32
}

const LEVEL_ROGUEENCAMPMENT: i32 = 1;
const LEVEL_BLOODMOOR: i32 = 2;
const LEVEL_TAMOEHIGHLAND: i32 = 7;
const LEVEL_BURIALGROUNDS: i32 = 17;
const LEVEL_MONASTERYGATE: i32 = 26;
const LEVEL_MOOMOOFARM: i32 = 39;
const LVLPREST_ACT1_TOWN_1_TRANSITION_E: i32 = 2;
const LVLPREST_ACT1_TOWN_1_TRANSITION_S: i32 = 3;
const LVLPREST_ACT1_WILD_CLIFF_BORDER_6A: i32 = 19;
const LVLPREST_ACT1_WILD_CLIFF_BORDER_6B: i32 = 20;
const LVLPREST_ACT1_WILD_CLIFF_BORDER_6C: i32 = 21;
const LVLPREST_ACT1_WILD_CLIFF_CAVE_RIGHT: i32 = 24;
const LVLPREST_ACT1_WILD_CLIFF_CAVE_LEFT: i32 = 25;
const LVLPREST_ACT1_RIVER_UPPER: i32 = 26;
const LVLPREST_ACT1_RIVER_LOWER: i32 = 27;
const LVLPREST_ACT1_BRIDGE: i32 = 28;
const LVLPREST_ACT1_STONE_FILL_1: i32 = 29;
const LVLPREST_ACT1_STONE_FILL_2: i32 = 30;
const LVLPREST_ACT1_POND: i32 = 46;
const LVLPREST_ACT1_COTTAGES_1: i32 = 47;
const LVLPREST_ACT1_DOE_ENTRANCE: i32 = 52;
const LVLSUB_ACT1_BORDER_CLIFFS: i32 = 0;
const LVLSUB_ACT1_BORDER_MIDDLE: i32 = 1;
const LVLSUB_ACT1_BORDER_CORNER: i32 = 2;
const LVLSUB_ACT1_BORDER_BORDER: i32 = 3;
const LVLPREST_ACT1_WILD_BORDER_1: i32 = 4;
const OUTDOOR_BRIDGE: u32 = 4;
const OUTDOOR_RIVER: u32 = 16;

#[derive(Clone, Copy)]
pub(crate) enum Op {
    Overwrite,
    Or,
    AndNegated,
}

/// `D2DrlgGridStrc` with the bounds-checked accessors of PieceGenerator.cpp, which
/// throw `std::runtime_error("grid read OOB"/"grid write OOB")`.
#[derive(Clone, Debug, Default)]
pub(crate) struct Grid {
    pub w: i32,
    pub h: i32,
    pub v: Vec<u32>,
}

impl Grid {
    pub fn new(w: i32, h: i32) -> Self {
        Self { w, h, v: vec![0; (w.max(0) * h.max(0)) as usize] }
    }
    pub fn inside(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && x < self.w && y < self.h
    }
    /// `DRLGGRID_GetGridEntry`.
    pub fn get(&self, x: i32, y: i32) -> R<u32> {
        if !self.inside(x, y) {
            return Err(GenerateError::throw("DRLGGRID_GetGridEntry", "grid read OOB"));
        }
        Ok(self.v[(y * self.w + x) as usize])
    }
    /// `DRLGGRID_AlterGridFlag`.
    pub fn alter(&mut self, x: i32, y: i32, value: u32, op: Op) -> R<()> {
        if !self.inside(x, y) {
            return Err(GenerateError::throw("DRLGGRID_AlterGridFlag", "grid write OOB"));
        }
        let d = &mut self.v[(y * self.w + x) as usize];
        match op {
            Op::Overwrite => *d = value,
            Op::Or => *d |= value,
            Op::AndNegated => *d &= !value,
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Coord {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Coord {
    /// `DRLGROOM_AreXYInsideCoordinates`.
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

/// Heap-allocated `D2DrlgVertexStrc` (arena index replaces `pNext`).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Vertex {
    pub x: i32,
    pub y: i32,
    pub dir: u8,
    pub flags: i32,
    pub next: Option<usize>,
}

/// Inline `D2DrlgOutdoorInfoStrc::pVertices[24]` element (its `pNext` is never used).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct InlineVertex {
    pub x: i32,
    pub y: i32,
    pub dir: u8,
}

/// `D2DrlgOrthStrc` (neighbour room data).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Orth {
    pub bbox: Coord,
    pub dir: i32,
    pub preset: bool,
    pub level_id: i32,
    pub level_pos: (i32, i32),
    pub init: bool,
}

/// `D2DrlgBuildStrc`.
#[derive(Clone, Copy, Debug)]
struct Build {
    preset: i32,
    divisor: i32,
    rand: i32,
}

/// `D2DrlgLevelStrc` + `D2DrlgOutdoorInfoStrc` for the single generated level.
pub(crate) struct Level<'t> {
    pub tables: &'t LayoutTables,
    pub grids: [Grid; 4],
    pub verts: Vec<Vertex>,
    pub head: usize,
    pub inline: [InlineVertex; 24],
    pub path_starts: [Option<usize>; 6],
    pub n_vertices: i32,
    pub dw_flags: u32,
    /// `nWidth`/`nHeight` share a union with `pCoord`; never written by the harness.
    pub width: i32,
    pub height: i32,
    pub grid_w: i32,
    pub grid_h: i32,
    pub room_data: Vec<Orth>,
    builds: Vec<Build>,
    pub seed: Seed,
    pub level_id: i32,
    pub level_type: i32,
    pub pos_x: i32,
    pub pos_y: i32,
    /// `DRLG_GetLevel(pDrlg, LEVEL_ROGUEENCAMPMENT)->pLevelCoords`.
    pub town_coords: Coord,
}

impl<'t> Level<'t> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tables: &'t LayoutTables,
        grid_w: i32,
        grid_h: i32,
        verts: Vec<Vertex>,
        head: usize,
        room_data: Vec<Orth>,
        seed: Seed,
        pos: (i32, i32),
        town_coords: Coord,
    ) -> Self {
        let g = || Grid::new(grid_w, grid_h);
        Self {
            tables,
            grids: [g(), g(), g(), g()],
            verts,
            head,
            inline: [InlineVertex::default(); 24],
            path_starts: [None; 6],
            n_vertices: 0,
            dw_flags: 0,
            width: 0,
            height: 0,
            grid_w,
            grid_h,
            room_data,
            builds: Vec::new(),
            seed,
            level_id: LEVEL_BLOODMOOR,
            level_type: 2,
            pos_x: pos.0,
            pos_y: pos.1,
            town_coords,
        }
    }

    fn g2(&self, x: i32, y: i32) -> R<u32> {
        self.grids[2].get(x, y)
    }

    fn inl(&self, i: i32) -> R<InlineVertex> {
        self.inline
            .get(i as usize)
            .copied()
            .filter(|_| i >= 0)
            .ok_or(GenerateError::undefined("D2DrlgOutdoorInfoStrc::pVertices", "index past [24]"))
    }

    fn inl_mut(&mut self, i: i32) -> R<&mut InlineVertex> {
        if i < 0 || i >= 24 {
            return Err(GenerateError::undefined("D2DrlgOutdoorInfoStrc::pVertices", "index past [24]"));
        }
        Ok(&mut self.inline[i as usize])
    }

    fn path_start(&self, i: i32) -> R<Option<usize>> {
        if !(0..6).contains(&i) {
            return Err(GenerateError::undefined("D2DrlgOutdoorInfoStrc::pPathStarts", "index past [6]"));
        }
        Ok(self.path_starts[i as usize])
    }

    pub fn alloc_vertex(&mut self, dir: u8) -> usize {
        self.verts.push(Vertex { dir, ..Vertex::default() });
        self.verts.len() - 1
    }

    fn next(&self, v: usize) -> usize {
        self.verts[v].next.expect("ring vertex")
    }

    /// `DATATBLS_GetLvlPrestTxtRecord` (asserts n>0 && n<2048 && table[n].dwDef>0).
    pub fn prest(&self, n: i32) -> R<LvlPrest> {
        self.tables.prest(n)
    }

    /// `DRLGOUTDOORS_TestGridCellSpawnValid`: `!(nVal & 0x1B81)`.
    pub fn test_spawn_valid(&self, x: i32, y: i32) -> R<bool> {
        Ok(self.g2(x, y)? & 0x1B81 == 0)
    }

    /// `DRLGOUTDOORS_SpawnOutdoorLevelPresetEx`.
    pub fn spawn_preset_ex(&mut self, x: i32, y: i32, id: i32, picked: i32, border: bool) -> R<()> {
        let size_x = self.prest(id)?.size_x / 8;
        let size_y = self.prest(id)?.size_y / 8;
        let mut picked = picked;
        if picked == -1 {
            let idx = match self.builds.iter().position(|b| b.preset == id) {
                Some(i) => i,
                None => {
                    let r = self.prest(id)?;
                    let rand = self.seed.limited(r.files) as i32;
                    self.builds.push(Build { preset: r.def, divisor: r.files, rand });
                    self.builds.len() - 1
                }
            };
            let b = &mut self.builds[idx];
            if b.divisor == 0 {
                return Err(GenerateError::undefined(
                    "DRLGOUTDOORS_SpawnOutdoorLevelPresetEx",
                    "integer division by zero (dwFiles == 0)",
                ));
            }
            b.rand = (b.rand + 1) % b.divisor;
            picked = b.rand;
        }
        let border_id = (4..=15).contains(&id) || (364..=375).contains(&id);
        for j in y..y + size_y {
            for i in x..x + size_x {
                let packed = G2_HAS_PICKED_FILE | (((picked as u32) & 0xF) << 16);
                self.grids[2].alter(i, j, G2_PICKED_FILE_MASK, Op::AndNegated)?;
                self.grids[2].alter(i, j, packed, Op::Or)?;
                if border && border_id {
                    self.grids[2].alter(i, j, G2_UNKB00, Op::Or)?;
                }
                self.grids[0].alter(i, j, 0, Op::Overwrite)?;
            }
        }
        self.grids[0].alter(x, y, id as u32, Op::Overwrite)
    }

    /// `DRLGOUTDOORS_TestOutdoorLevelPreset`.
    pub fn test_outdoor_level_preset(&self, x: i32, y: i32, id: i32, offset: i32, flags: i32) -> R<bool> {
        let (mut sx, mut sy) = if id != 0 {
            let r = self.prest(id)?;
            (r.size_x / 8, r.size_y / 8)
        } else {
            (1, 1)
        };
        let (mut x0, mut y0) = (x, y);
        if offset != 0 {
            if flags & 1 != 0 {
                y0 -= offset;
                sy += offset;
            }
            if flags & 2 != 0 {
                sx += offset;
            }
            if flags & 4 != 0 {
                sy += offset;
            }
            if flags & 8 != 0 {
                x0 -= offset;
                sx += offset;
            }
        }
        for i in y0..y0 + sy {
            for j in x0..x0 + sx {
                if !self.grids[2].inside(j, i) || !self.test_spawn_valid(j, i)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// `DRLGOUTDOORS_AlterAdjacentPresetGridCells`.
    pub fn alter_adjacent_preset_cells(&mut self, x: i32, y: i32) -> R<()> {
        self.grids[0].alter(x, y, 0, Op::Overwrite)?;
        self.grids[2].alter(x, y, 0, Op::Overwrite)
    }

    /// `DRLGOUTDOORS_SetBlankGridCell`.
    pub fn set_blank_cell(&mut self, x: i32, y: i32) -> R<()> {
        self.grids[0].alter(x, y, 0, Op::Overwrite)?;
        self.grids[2].alter(x, y, G2_UNKB08_BLANK, Op::Overwrite)
    }

    // ---- DrlgOutWild river ----------------------------------------------------------

    /// `DRLGOUTWILD_TestSpawnRiver`.
    fn test_spawn_river(&self, x: i32) -> R<bool> {
        for y in 0..self.grid_h {
            if self.g2(x, y)? & G2_HAS_DIRECTION != 0 || self.g2(x + 1, y)? & G2_HAS_DIRECTION != 0 {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// `DRLGOUTWILD_SpawnRiverPreset`.
    fn spawn_river_preset(&mut self, x: i32, y: i32, lower: bool) -> R<()> {
        // River preset file pairs {nUpperFile, nLowerFile}.
        const RIVER_FILES: [(i32, i32); 12] = [
            (2, 2), (0, 3), (1, 1), (3, 0), (0, 2), (0, 1),
            (1, 0), (2, 0), (2, 3), (1, 3), (3, 1), (3, 2),
        ];
        let xx = x + i32::from(lower);
        let info = self.g2(xx, y)?;
        let flags2 = self.grids[0].get(xx, y)? as i32;
        let picked = if flags2 != 0 {
            if flags2 != 7 || picked_file(info) != 3 {
                let idx = flags2 - LVLPREST_ACT1_WILD_BORDER_1;
                if (idx as u32 as usize) >= RIVER_FILES.len() {
                    return Err(GenerateError::assert(
                        "DRLGOUTWILD_SpawnRiverPreset",
                        "nIdx < ARRAY_SIZE(RIVER_FILES)",
                    ));
                }
                let f = RIVER_FILES[idx as usize];
                if lower { f.1 } else { f.0 }
            } else {
                3
            }
        } else if info & G2_UNKB08_BLANK != 0 {
            0
        } else {
            3
        };
        let id = if lower { LVLPREST_ACT1_RIVER_LOWER } else { LVLPREST_ACT1_RIVER_UPPER };
        self.spawn_preset_ex(xx, y, id, picked, false)
    }

    /// `DRLGOUTWILD_SpawnRiver`.
    fn spawn_river(&mut self, x: i32) -> R<()> {
        for y in 0..self.grid_h {
            self.spawn_river_preset(x, y, false)?;
            self.spawn_river_preset(x, y, true)?;
        }
        if self.dw_flags & (OUTDOOR_RIVER | OUTDOOR_BRIDGE) != 0 {
            let rows = self.grid_h - 2;
            let rand = self.seed.limited(rows) as i32;
            for i in 0..rows {
                let y = (rand + i) % rows + 1;
                if self.test_spawn_valid(x - 1, y)?
                    && (self.dw_flags & OUTDOOR_BRIDGE != 0 || self.test_spawn_valid(x + 2, y)?)
                    && picked_file(self.g2(x, y)?) == 3
                    && picked_file(self.g2(x + 1, y)?) == 3
                {
                    self.spawn_preset_ex(x, y, LVLPREST_ACT1_BRIDGE, 1, false)?;
                    let f = if self.dw_flags & OUTDOOR_BRIDGE != 0 { 3 } else { 2 };
                    self.spawn_preset_ex(x + 1, y, LVLPREST_ACT1_BRIDGE, f, false)?;
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    // ---- DrlgVer / DrlgOutPlace borders ---------------------------------------------

    /// `DRLGVER_GetCoordDiff`.
    fn coord_diff(&self, v: usize) -> (i32, i32) {
        let n = self.verts[self.next(v)];
        let a = self.verts[v];
        ((n.x - a.x).signum(), (n.y - a.y).signum())
    }

    /// `DRLGOUTPLACE_SetBlankBorderGridCells`.
    fn set_blank_border_cells(&mut self) -> R<()> {
        const OFFSETS: [((i32, i32), (i32, i32)); 4] =
            [((0, 0), (1, 1)), ((1, 0), (-1, 1)), ((0, 1), (1, -1)), ((1, 1), (-1, -1))];
        for (start, dir) in OFFSETS {
            let x0 = if start.0 != 0 { self.grid_w - 1 } else { 0 };
            let y0 = if start.1 != 0 { self.grid_h - 1 } else { 0 };
            let mut j = y0;
            while self.g2(x0, j)? & G2_UNKB00 == 0 {
                let mut i = x0;
                while self.g2(i, j)? & G2_UNKB00 == 0 {
                    self.grids[2].alter(i, j, G2_UNKB08_BLANK, Op::Or)?;
                    i += dir.0;
                }
                j += dir.1;
            }
        }
        Ok(())
    }

    /// `DRLGOUTPLACE_PlaceActOutdoorBorders` (Act I; level type ACT1_WILDERNESS).
    fn place_act_outdoor_borders(&mut self) -> R<()> {
        // DRLG_GetActNoFromLevelId asserts level 2 -> ACT_I.
        let head = self.head;
        let mut pv = head;
        let mut pn = self.next(pv);
        loop {
            let v = self.verts[pv];
            let n = self.verts[pn];
            let mut info = G2_UNKB00 | if v.dir != 0 { G2_HAS_DIRECTION } else { 0 };
            let (cdx, cdy) = self.coord_diff(pv);
            let (ndx, ndy) = self.coord_diff(pn);
            let (cax, cay) = (cdx.abs(), cdy.abs());
            let (mut cx, mut cy) = (v.x, v.y);
            let (nx, ny) = (n.x, n.y);
            let ndiff = if cax != 0 { cx - nx } else { cy - ny }.abs();
            if self.level_type != 2 {
                return Err(GenerateError::unported("DRLGOUTPLACE_PlaceActOutdoorBorders", "non-Act I level type"));
            }
            let mut id = straight_border_preset(cdx, cdy, i32::from(v.dir == 0))?;
            if v.flags & 2 == 0 {
                while cx != nx || cy != ny {
                    cx += cdx;
                    cy += cdy;
                    self.spawn_preset_ex(cx, cy, id, -1, false)?;
                    self.grids[2].alter(cx, cy, info, Op::Or)?;
                }
            }
            if v.flags & 1 != 0 && v.flags & 2 == 0 {
                // ACT_I
                let x = v.x.min(n.x) + cax * ndiff / 2;
                let y = v.y.min(n.y) + cay * ndiff / 2;
                let file = if self.level_id == LEVEL_BURIALGROUNDS { 4 } else { 3 };
                self.grids[2].alter(x, y, G2_PICKED_FILE_MASK, Op::AndNegated)?;
                self.grids[2].alter(x, y, G2_LVL_LINK | (file << 16), Op::Or)?;
            }
            let mut dir = v.dir;
            if dir != 0 {
                info |= G2_HAS_DIRECTION;
            } else {
                dir = n.dir;
                info = (info & !G2_HAS_DIRECTION) | if dir != 0 { G2_HAS_DIRECTION } else { 0 };
            }
            let v41 = i32::from(dir == 0);
            let vp = v.flags & 2 != 0;
            let np = n.flags & 2 != 0;
            let (a, b) = if vp { (cdx, cdy) } else { (2 * cdx, 2 * cdy) };
            let (c, d) = if np { (ndx, ndy) } else { (2 * ndx, 2 * ndy) };
            id = corner_border_preset(a, b, c, d, v41)?;
            if id == LVLPREST_ACT1_WILD_CLIFF_BORDER_6A {
                if v.dir == 1 {
                    if n.dir != 1 {
                        id = LVLPREST_ACT1_WILD_CLIFF_BORDER_6B;
                    }
                } else {
                    id = LVLPREST_ACT1_WILD_CLIFF_BORDER_6C;
                }
                self.spawn_preset_ex(nx, ny, id, -1, false)?;
                self.grids[2].alter(nx, ny, info, Op::Or)?;
            } else if id != 0 {
                self.spawn_preset_ex(nx, ny, id, -1, false)?;
                self.grids[2].alter(nx, ny, info, Op::Or)?;
            }
            pv = pn;
            pn = self.next(pn);
            if pv == head {
                break;
            }
        }
        self.set_blank_border_cells()
    }

    /// Alter the grid along a vertex edge.
    fn alter_edge_grid(&mut self, grid: usize, v: usize, flag: u32, op: Op, alter_next: bool) -> R<()> {
        let a = self.verts[v];
        let n = self.verts[self.next(v)];
        let g = &mut self.grids[grid];
        if a.x == n.x && a.y == n.y {
            return g.alter(a.x, a.y, flag, op);
        }
        if a.x == n.x {
            let (mut y, end) = if a.y >= n.y { (n.y + 1, a.y) } else { (a.y + 1, n.y) };
            while y != end {
                g.alter(a.x, y, flag, op)?;
                y += 1;
            }
        } else {
            let (mut x, end) = if a.x >= n.x { (n.x + 1, a.x) } else { (a.x + 1, n.x) };
            while x != end {
                g.alter(x, a.y, flag, op)?;
                x += 1;
            }
        }
        g.alter(a.x, a.y, flag, op)?;
        if alter_next {
            g.alter(n.x, n.y, flag, op)?;
        }
        Ok(())
    }

    /// `DRLGOUTDOORS_GetOutLinkVisFlag`.
    fn out_link_vis_flag(&self, v: usize) -> R<u32> {
        const OFFSETS: [(i32, i32); 4] = [(-4, 4), (4, -4), (12, 4), (4, 12)];
        let a = self.verts[v];
        let index = if a.x == 0 {
            i32::from(a.y == 0)
        } else if a.y == 0 {
            i32::from(a.x == self.grid_w - 1) + 1
        } else if a.x == self.grid_w - 1 {
            i32::from(a.y == self.grid_h - 1) + 2
        } else if a.y == self.grid_h - 1 {
            3
        } else {
            return Ok(0);
        };
        let off = OFFSETS[index as usize];
        let x = self.pos_x + off.0 + 8 * a.x;
        let y = self.pos_y + off.1 + 8 * a.y;
        for rd in &self.room_data {
            if index == rd.dir && rd.bbox.contains(x, y) {
                if !rd.init {
                    if self.level_id != LEVEL_BLOODMOOR {
                        return Err(GenerateError::assert("DRLGROOM_GetVisArrayFromLevelId", "id==2"));
                    }
                    for (i, &id) in VIS_IDS_BLOOD_MOOR.iter().enumerate() {
                        if id == rd.level_id {
                            return Ok(1 << (i + 4));
                        }
                    }
                }
                return Ok(0);
            }
        }
        Ok(0)
    }

    /// `DRLGOUTPLACE_SetOutGridLinkFlags`.
    fn set_out_grid_link_flags(&mut self) -> R<()> {
        let head = self.head;
        let mut v = head;
        loop {
            let next = self.next(v);
            if self.verts[v].flags & 1 != 0 {
                let vis = self.out_link_vis_flag(v)?;
                self.alter_edge_grid(1, v, vis, Op::Or, true)?;
                let info = G2_UNKB00 | if self.verts[v].dir != 0 { G2_HAS_DIRECTION } else { 0 };
                self.alter_edge_grid(2, v, info, Op::Or, true)?;
            }
            v = next;
            if v == head {
                break;
            }
        }
        Ok(())
    }

    // ---- preset placement -------------------------------------------------------------

    /// `DRLGOUTDOORS_SpawnPresetFarAway`.
    fn spawn_preset_far_away(&mut self, c: Coord, id: i32, rand: i32, offset: i32, flags: i32) -> R<bool> {
        let w = self.grid_w - 2;
        let h = self.grid_h - 2;
        let rx = self.seed.limited(w) as i32;
        let ry = self.seed.limited(h) as i32;
        let bx = c.x + c.w / 2;
        let by = c.y + c.h / 2;
        let (mut fx, mut fy, mut max) = (-1, -1, 0);
        for i in 0..=h {
            let py = (i + ry) % h + 1;
            for j in 0..=w {
                let px = (j + rx) % w + 1;
                if self.test_outdoor_level_preset(px, py, id, offset, flags)? {
                    let ax = (8 * px - bx + self.pos_x + 4).abs();
                    let ay = (8 * py - by + self.pos_y + 4).abs();
                    let t = if ax <= ay { ax + 2 * ay } else { ay + 2 * ax };
                    if max < t / 2 {
                        max = t / 2;
                        fx = px;
                        fy = py;
                    }
                }
            }
        }
        if fx == -1 || fy == -1 {
            return Ok(false);
        }
        self.spawn_preset_ex(fx, fy, id, rand, false)?;
        Ok(true)
    }

    /// Shared shuffled interior coordinate list of the original placement functions.
    fn shuffled_cells(&mut self, w: i32, area: i32) -> Vec<(i32, i32)> {
        let mut c: Vec<(i32, i32)> = (0..area).map(|i| (i % w, i / w)).collect();
        for _ in 0..area {
            let r1 = self.seed.limited(area) as usize;
            let r2 = self.seed.limited(area) as usize;
            c.swap(r1, r2);
        }
        c
    }

    /// `DRLGOUTDOORS_SpawnOutdoorLevelPreset`.
    fn spawn_outdoor_level_preset(&mut self, id: i32, rand: i32, offset: i32, flags: i32) -> R<bool> {
        let w = self.grid_w - 2;
        let area = w * (self.grid_h - 2);
        if area != 0 {
            let cells = self.shuffled_cells(w, area);
            for (cx, cy) in cells {
                let (x, y) = (cx + 1, cy + 1);
                if self.test_outdoor_level_preset(x, y, id, offset, flags)? {
                    self.spawn_preset_ex(x, y, id, rand, false)?;
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// `DRLGOUTDOORS_SpawnRandomOutdoorDS1`.
    fn spawn_random_outdoor_ds1(&mut self, id: i32, rand: i32) -> R<bool> {
        const OX: [i32; 8] = [-1, 0, 0, 1, -1, 1, 1, -1];
        const OY: [i32; 8] = [0, -1, 1, 0, -1, 1, -1, 1];
        let w = self.grid_w - 2;
        let area = w * (self.grid_h - 2);
        if area == 0 {
            return Ok(false);
        }
        if area > 0 {
            let cells = self.shuffled_cells(w, area);
            for (cx, cy) in cells {
                let (x, y) = (cx + 1, cy + 1);
                if self.g2(x, y)? & G2_UNKB07 != 0 {
                    for j in 0..8 {
                        let (px, py) = (x + OX[j], y + OY[j]);
                        if self.test_outdoor_level_preset(px, py, id, 0, 15)? {
                            self.spawn_preset_ex(px, py, id, rand, false)?;
                            return Ok(true);
                        }
                    }
                }
            }
        }
        self.spawn_outdoor_level_preset(id, rand, 0, 15)
    }

    /// `DRLGOUTDOORS_SpawnAct12Shrines`.
    fn spawn_act12_shrines(&mut self, shrines: i32) -> R<()> {
        const SHRINE_FLAGS: [u32; 4] = [0x1000, 0x2000, 0x4000, 0x8000];
        let mut shrines = shrines;
        let w = self.grid_w - 2;
        let area = w * (self.grid_h - 2);
        let mut index = (self.seed.roll() & 3) as usize;
        if area > 0 {
            let cells = self.shuffled_cells(w, area);
            for (cx, cy) in cells {
                if shrines <= 0 {
                    break;
                }
                let (x, y) = (cx + 1, cy + 1);
                if self.test_spawn_valid(x, y)? {
                    self.grids[1].alter(x, y, SHRINE_FLAGS[index], Op::Or)?;
                    self.grids[2].alter(x, y, G2_UNKB12, Op::Or)?;
                    index = (index + 1) % 4;
                    shrines -= 1;
                }
            }
        }
        Ok(())
    }

    // ---- dirt paths -------------------------------------------------------------------

    /// `DRLGOUTDOORS_CalculatePathCoordinates(pLevel, &pVertices[src], &pVertices[dst])`.
    fn calculate_path_coordinates(&mut self, src: i32, dst: i32) -> R<()> {
        let s = self.inl(src)?;
        let (px, py) = (self.pos_x, self.pos_y);
        let d = self.inl_mut(dst)?;
        d.x = s.x - px;
        d.y = s.y - py;
        match s.dir {
            0 => d.x = 8 * (d.x / 8) + 11,
            1 => d.y = 8 * (d.y / 8) + 11,
            2 => d.x = 8 * (d.x / 8) - 5,
            3 => d.y = 8 * (d.y / 8) - 5,
            _ => {}
        }
        d.x += px;
        d.y += py;
        Ok(())
    }

    /// `DRLGOUTWILD_GetBridgeCoords`.
    fn bridge_coords(&self) -> R<(i32, i32)> {
        let x = self.grid_w / 2 - 1;
        for y in 1..self.grid_w - 1 {
            if self.grids[0].get(x, y)? == 28 && picked_file(self.g2(x, y)?) == 1 {
                return Ok((x, y));
            }
        }
        Ok((-1, -1))
    }

    /// Set the path endpoints.
    fn set_path_endpoints(&mut self) -> R<()> {
        const XO: [i32; 4] = [-1, 0, 0, 1];
        const YO: [i32; 4] = [0, 1, -1, 0];
        let n = self.n_vertices;
        let bridge = if self.dw_flags & 0x10 != 0 { Some(self.bridge_coords()?) } else { None };
        if let Some((bx, by)) = bridge.filter(|b| b.0 != -1) {
            let px = self.pos_x + 8 * bx + 3;
            let py = self.pos_y + 8 * by + 3;
            for i in 0..n {
                let src_x = self.inl(i)?.x;
                let d = self.inl_mut(18 + i)?;
                d.y = py;
                if src_x <= px {
                    d.x = px;
                    d.dir = 2;
                } else {
                    d.dir = 0;
                    d.x = px + 8;
                }
            }
        } else {
            for i in 0..n {
                if i != 0 {
                    let first = self.inl(18)?;
                    let d = self.inl_mut(18 + i)?;
                    d.x = first.x;
                    d.y = first.y;
                    d.dir = 4;
                } else {
                    let (px, py) = if n == 1 {
                        (self.grid_w / 2, self.grid_h / 2)
                    } else {
                        let (mut sx, mut sy) = (0, 0);
                        for j in 0..n {
                            let v = self.inl(j)?;
                            sx += v.x - self.pos_x;
                            sy += v.y - self.pos_y;
                        }
                        (sx / (8 * n), sy / (8 * n))
                    };
                    let (mut x, mut y) = (-1, -1);
                    'search: for j in 0..8 {
                        for k in 0..4 {
                            x = px + j * XO[k];
                            y = py + j * YO[k];
                            if x >= 0 && x < self.grid_w && y >= 0 && y < self.grid_h && self.test_spawn_valid(x, y)? {
                                break 'search;
                            }
                        }
                    }
                    let (lx, ly) = (self.pos_x, self.pos_y);
                    let d = self.inl_mut(18)?;
                    d.x = lx + 8 * x + 3;
                    d.y = ly + 8 * y + 3;
                    d.dir = 4;
                }
            }
        }
        for i in 0..n {
            self.calculate_path_coordinates(18 + i, 12 + i)?;
        }
        Ok(())
    }

    /// Jitter path vertices into absolute tile coordinates.
    fn jitter_path_vertices(&mut self, id: i32) -> R<()> {
        const XO: [i32; 4] = [1, 0, -1, 0];
        const YO: [i32; 4] = [0, 1, 0, -1];
        let start = self.path_start(id)?;
        let mut index = (self.seed.roll() & 3) as usize;
        let Some(first) = start else { return Ok(()) };
        let end_point = self.inl(18 + id)?;
        if end_point.dir != 4 {
            let nv = self.alloc_vertex(0);
            self.verts[nv].x = end_point.x;
            self.verts[nv].y = end_point.y;
            self.verts[nv].next = Some(first);
            self.path_starts[id as usize] = Some(nv);
        }
        let p12 = self.inl(12 + id)?;
        self.verts[first].x = p12.x;
        self.verts[first].y = p12.y;
        if let Some(mut v) = self.verts[first].next {
            while let Some(n) = self.verts[v].next {
                let ox = (((self.seed.roll() & 1) + 2) as i32) * XO[index];
                let oy = (((self.seed.roll() & 1) + 2) as i32) * YO[index];
                index = (index + 1) % 4;
                self.verts[v].x = 8 * self.verts[v].x + self.pos_x + ox + 3;
                self.verts[v].y = 8 * self.verts[v].y + self.pos_y + oy + 3;
                v = n;
            }
            let p6 = self.inl(6 + id)?;
            let p0 = self.inl(id)?;
            self.verts[v].x = p6.x;
            self.verts[v].y = p6.y;
            let nv = self.alloc_vertex(0);
            self.verts[nv].x = p0.x;
            self.verts[nv].y = p0.y;
            self.verts[v].next = Some(nv);
        }
        Ok(())
    }

    /// Bounded best-first path search over the 8x8 grid.
    ///
    /// The C++ keeps `D2UnkOutPlaceStrc12 tOutPlaceArray[900]` on the stack and, when
    /// `nNextIdx` reaches 900, writes one element past the array end before returning.
    /// In the MSVC /GS reference build that clobbers the stack cookie, so the event is
    /// reported as an abort here. HYPOTHESIS: never reached in the 728 oracle seeds
    /// (all observed aborts are the `fAdded` throw), so this mapping is unverified.
    fn search_grid_path(&mut self, id: i32) -> R<bool> {
        #[derive(Clone, Copy, Default)]
        struct Node {
            f8: i32,
            x: i32,
            y: i32,
            f14: i32,
            f18: usize,
            index: u8,
            next: Option<usize>,
            f24: Option<usize>,
        }
        fn table(i: usize) -> R<u32> {
            PATH_TURNS.get(i).map(|&b| b as u32).ok_or(GenerateError::undefined(
                "search_grid_path",
                "field_18 read past PATH_TURNS[16]",
            ))
        }
        let p6 = self.inl(6 + id)?;
        let p12 = self.inl(12 + id)?;
        let x1 = (p6.x - self.pos_x) / 8;
        let y1 = (p6.y - self.pos_y) / 8;
        let x2 = (p12.x - self.pos_x) / 8;
        let y2 = (p12.y - self.pos_y) / 8;
        let dx = (x1 - x2).abs();
        let dy = (y1 - y2).abs();
        if dx + dy < 2 {
            let a = self.alloc_vertex(0);
            let b = self.alloc_vertex(0);
            self.verts[a].x = x1;
            self.verts[a].y = y1;
            self.verts[a].next = Some(b);
            self.verts[b].x = x2;
            self.verts[b].y = y2;
            self.set_path_start(id, Some(a))?;
            return Ok(true);
        }
        let v18 = main_bearing(x1, y1, x2, y2) / 2;
        let (nmin, nmax) = if dx < dy { (dx, dy) } else { (dy, dx) };
        let f0 = nmin + 2 * nmax;
        let init = Node {
            f8: 0,
            x: x1,
            y: y1,
            f14: -1,
            f18: 0,
            index: (v18 & 3) as u8,
            next: None,
            f24: None,
        };
        // pCoord aliases {nWidth, nHeight, nGridWidth, nGridHeight}.
        let area = Coord { x: self.width, y: self.height, w: self.grid_w, h: self.grid_h };
        let mut v58 = f0 + f0 / 2;
        let v64 = v58 + 35;
        let mut nodes = vec![Node::default(); 901];
        let mut next_idx: usize = 1;
        let goal;
        loop {
            nodes[0] = init;
            let mut cur: Option<usize> = Some(0);
            // LABEL_16
            'inner: while let Some(c) = cur {
                if nodes[c].x == x2 && nodes[c].y == y2 {
                    break 'inner;
                }
                let oi = nodes[c].index as usize;
                let tx = nodes[c].x + PATH_STEP_X[oi] as i32;
                let ty = nodes[c].y + PATH_STEP_Y[oi] as i32;
                let label26 = if tx == x2 && ty == y2 {
                    true
                } else if area.contains(tx, ty) && self.g2(tx, ty)? & G2_HAS_PICKED_FILE == 0 {
                    let mut on_path = false;
                    let mut w = Some(c);
                    while let Some(n) = w {
                        if nodes[n].x == tx && nodes[n].y == ty {
                            on_path = true;
                            break;
                        }
                        w = nodes[n].next;
                    }
                    !on_path
                } else {
                    false
                };
                if label26 {
                    let v29 = if nodes[c].x != tx && nodes[c].y != ty { 3 } else { 2 };
                    let v30 = v29 + nodes[c].f8;
                    let v31 = (tx - x2).abs();
                    let mut v32 = (ty - y2).abs();
                    let mut v33 = v31;
                    if v31 >= v32 {
                        v33 = v32;
                        if v31 > v32 {
                            v32 = v31;
                        }
                    }
                    let v34 = v33 + 2 * v32;
                    let v35 = v34 + v30;
                    if v35 <= v58 {
                        if nodes[c].f24.is_none() {
                            let mut v50 = None;
                            if next_idx != 900 {
                                next_idx += 1;
                                if next_idx == 900 {
                                    return Err(GenerateError::stack_cookie(
                                        "search_grid_path",
                                        "tOutPlaceArray[900] written one past the end (MSVC /GS cookie)",
                                    ));
                                }
                                nodes[next_idx] = Node::default();
                                v50 = Some(next_idx);
                            }
                            nodes[c].f24 = v50;
                            let Some(n) = v50 else {
                                cur = None;
                                break 'inner;
                            };
                            nodes[n].next = Some(c);
                        }
                        let n = nodes[c].f24.unwrap();
                        nodes[n].f8 = v30;
                        nodes[n].f14 = 0;
                        let v53 = main_bearing(tx, ty, x2, y2) / 2;
                        let parent_index = nodes[nodes[n].next.unwrap()].index as i32;
                        nodes[n].f18 = 4 * ((parent_index - (v53 as u8 as i32)) & 3) as usize;
                        nodes[n].x = tx;
                        nodes[n].y = ty;
                        nodes[n].index = ((v53 as u32).wrapping_add(table(nodes[n].f18)?) & 3) as u8;
                        cur = Some(n);
                        continue 'inner;
                    }
                }
                // Failure step (shared by both C++ branches).
                if nodes[c].f14 < 4 {
                    nodes[c].f18 += 1;
                    nodes[c].index = ((nodes[c].index as u32 + table(nodes[c].f18)?) & 3) as u8;
                }
                nodes[c].f14 += 1;
                if nodes[c].f14 == 3 {
                    let mut p = c;
                    loop {
                        if p == 0 {
                            cur = None;
                            break 'inner;
                        }
                        p = nodes[p].next.unwrap();
                        nodes[p].f18 += 1;
                        nodes[p].index = ((nodes[p].index as u32 + table(nodes[p].f18)?) & 3) as u8;
                        nodes[p].f14 += 1;
                        if nodes[p].f14 != 3 {
                            cur = Some(p);
                            continue 'inner;
                        }
                    }
                }
                cur = Some(c);
            }
            v58 += 5;
            if next_idx >= 900 {
                return Ok(false);
            }
            next_idx = 1;
            if let Some(c) = cur {
                goal = c;
                break;
            }
            if v58 >= v64 {
                return Ok(false);
            }
        }
        let mut prev: Option<usize> = None;
        let mut c = Some(goal);
        while let Some(n) = c {
            let nv = self.alloc_vertex(0);
            if self.path_start(id)?.is_some() {
                let p = prev.ok_or(GenerateError::undefined("search_grid_path", "null pPreviousVertex"))?;
                self.verts[p].next = Some(nv);
            } else {
                self.set_path_start(id, Some(nv))?;
            }
            prev = Some(nv);
            self.verts[nv].x = nodes[n].x;
            self.verts[nv].y = nodes[n].y;
            c = nodes[n].next;
        }
        Ok(true)
    }

    fn set_path_start(&mut self, id: i32, v: Option<usize>) -> R<()> {
        self.path_start(id)?;
        self.path_starts[id as usize] = v;
        Ok(())
    }

    /// `DRLGGRID_SetVertexGridFlags(&pGrid[2], pPathStarts[id], flag)`.
    fn set_vertex_grid_flags(&mut self, start: Option<usize>, flag: u32) -> R<()> {
        let mut v = start;
        while let Some(i) = v {
            let (x, y) = (self.verts[i].x, self.verts[i].y);
            v = self.verts[i].next;
            if x >= 0 && x < self.grids[2].w && y >= 0 && y < self.grids[2].h {
                self.grids[2].alter(x, y, flag, Op::Or)?;
            }
        }
        Ok(())
    }

    /// `DRLGOUTDOORS_SpawnAct1DirtPaths`.
    fn spawn_act1_dirt_paths(&mut self) -> R<()> {
        self.n_vertices = 0;
        for rd in self.room_data.clone() {
            let n = self.n_vertices;
            if rd.level_id == LEVEL_ROGUEENCAMPMENT {
                let (lx, ly) = rd.level_pos;
                let v = self.inl_mut(n)?;
                v.dir = rd.dir as u8;
                match rd.dir {
                    0 => (v.x, v.y) = (lx + 59, ly + 19),
                    1 => (v.x, v.y) = (lx + 29, ly + 35),
                    2 => (v.x, v.y) = (lx + 4, ly + 22),
                    3 => (v.x, v.y) = (lx + 29, ly + 3),
                    _ => {}
                }
                self.n_vertices += 1;
            } else if rd.level_id == LEVEL_MONASTERYGATE {
                let (lx, ly) = rd.level_pos;
                let v = self.inl_mut(n)?;
                v.x = lx + 27;
                v.y = ly + 13;
                v.dir = 1;
                self.n_vertices += 1;
            }
        }
        for i in 0..self.grid_w {
            for j in 0..self.grid_h {
                let g0 = self.grids[0].get(i, j)?;
                let info = self.g2(i, j)?;
                let picked = picked_file(info);
                let n = self.n_vertices;
                let (lx, ly, gw) = (self.pos_x, self.pos_y, self.grid_w);
                let v = self.inl_mut(n)?;
                v.x = lx + 8 * i + 3;
                v.y = ly + 8 * j + 3;
                v.dir = 4;
                match g0 {
                    4 if picked == 3 => v.dir = 3,
                    5 if picked == 3 => v.dir = 0,
                    6 if picked == 3 => v.dir = 1,
                    7 if picked == 3 => v.dir = 2,
                    24 => v.dir = 1,
                    25 => v.dir = 0,
                    28 if picked == 1 && i == gw - 2 => v.dir = 2,
                    51 | 52 => v.dir = u8::from(picked != 0),
                    _ => {}
                }
                if v.dir != 4 {
                    self.n_vertices += 1;
                }
            }
        }
        for i in 0..self.n_vertices {
            self.calculate_path_coordinates(i, 6 + i)?;
        }
        self.set_path_endpoints()?;
        for i in 0..self.n_vertices {
            if self.search_grid_path(i)? {
                let start = self.path_start(i)?;
                self.set_vertex_grid_flags(start, G2_UNKB07)?;
                self.jitter_path_vertices(i)?;
            }
        }
        Ok(())
    }

    // ---- DrlgOutWild ------------------------------------------------------------------

    /// `DRLGOUTWILD_SpawnCliffCaves`.
    fn spawn_cliff_caves(&mut self, x: i32, y: i32) -> R<bool> {
        match self.grids[0].get(x, y)? {
            16 => {
                self.spawn_preset_ex(x, y, LVLPREST_ACT1_WILD_CLIFF_CAVE_LEFT, -1, false)?;
                self.dw_flags |= 0x40;
                Ok(true)
            }
            17 => {
                self.spawn_preset_ex(x, y, LVLPREST_ACT1_WILD_CLIFF_CAVE_RIGHT, -1, false)?;
                self.dw_flags |= 0x40;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// `DRLGOUTWILD_SpawnTownTransitionsAndCaves`.
    fn spawn_town_transitions_and_caves(&mut self) -> R<()> {
        if self.level_id == LEVEL_MOOMOOFARM {
            return Ok(());
        }
        if self.dw_flags & 0x10 != 0 {
            let x = self.grid_w / 2 - 1;
            if self.grid_h <= 0 {
                self.spawn_river(x)?;
            } else {
                let mut y = 0;
                while self.g2(x, y)? & G2_HAS_DIRECTION == 0 && self.g2(x + 1, y)? & G2_HAS_DIRECTION == 0 {
                    y += 1;
                    if y >= self.grid_h {
                        self.spawn_river(x)?;
                        break;
                    }
                }
            }
        }
        if self.dw_flags & 0x80 != 0 {
            self.spawn_preset_ex(0, 0, LVLPREST_ACT1_TOWN_1_TRANSITION_S, 1, false)?;
        }
        if self.dw_flags & 0x100 != 0 {
            self.spawn_preset_ex(self.grid_w - 7, 0, LVLPREST_ACT1_TOWN_1_TRANSITION_S, 2, false)?;
        }
        if self.dw_flags & 0x200 != 0 {
            self.spawn_preset_ex(0, 1, LVLPREST_ACT1_TOWN_1_TRANSITION_E, 1, false)?;
        }
        if self.dw_flags & 0x400 != 0 {
            self.spawn_preset_ex(0, self.grid_h - 6, LVLPREST_ACT1_TOWN_1_TRANSITION_E, 1, false)?;
        }
        if self.dw_flags & 0x40 == 0 {
            if self.level_id != LEVEL_BLOODMOOR {
                return Err(GenerateError::unported("DRLGOUTWILD_SpawnTownTransitionsAndCaves", "non-Blood-Moor cave"));
            }
            let town = self.town_coords;
            let added = self.spawn_preset_far_away(town, LVLPREST_ACT1_DOE_ENTRANCE, -1, 1, 15)?;
            if !added {
                return Err(GenerateError::throw("DRLGOUTWILD_SpawnTownTransitionsAndCaves", "fAdded"));
            }
            self.dw_flags |= 0x40;
        }
        Ok(())
    }

    /// `DRLGOUTWILD_SpawnSpecialPresets` (Blood Moor case; level id is fixed to 2).
    fn spawn_special_presets(&mut self) -> R<()> {
        if self.level_id != LEVEL_BLOODMOOR {
            return Err(GenerateError::unported("DRLGOUTWILD_SpawnSpecialPresets", "non-Blood-Moor level"));
        }
        self.spawn_random_outdoor_ds1(LVLPREST_ACT1_POND, -1)?;
        if self.seed.roll() & 3 == 0 {
            self.spawn_random_outdoor_ds1(LVLPREST_ACT1_COTTAGES_1, -1)?;
        }
        self.spawn_random_outdoor_ds1(LVLPREST_ACT1_COTTAGES_1, -1)?;
        self.spawn_outdoor_level_preset(LVLPREST_ACT1_STONE_FILL_1, -1, 0, 15)?;
        self.spawn_outdoor_level_preset(LVLPREST_ACT1_STONE_FILL_2, -1, 0, 15)?;
        Ok(())
    }

    /// `DRLGOUTWILD_InitAct1OutdoorLevel` for level id 2 (Blood Moor).
    ///
    /// The leading cliff-direction pass is skipped by the original for Blood Moor, Cold
    /// Plains and Burial Grounds; the waypoint and Moo Moo Farm branches are level-gated
    /// away for level 2. Those branches are therefore not ported.
    pub fn init_act1_outdoor_level(&mut self) -> R<()> {
        if self.level_id != LEVEL_BLOODMOOR {
            return Err(GenerateError::unported("DRLGOUTWILD_InitAct1OutdoorLevel", "level id other than 2"));
        }
        self.set_out_grid_link_flags()?;
        self.place_act_outdoor_borders()?;
        // LEVEL_BLOODMOOR..=LEVEL_TAMOEHIGHLAND, not LEVEL_MOOMOOFARM.
        debug_assert!((LEVEL_BLOODMOOR..=LEVEL_TAMOEHIGHLAND).contains(&self.level_id));
        self.add_act124_secondary_border(LVLSUB_ACT1_BORDER_CLIFFS, LVLPREST_ACT1_WILD_BORDER_1)?;
        if self.dw_flags & 0xC != 0 && self.test_spawn_river(self.grid_w - 2)? {
            self.spawn_river(self.grid_w - 2)?;
        }
        if self.dw_flags & 0x20 != 0 && self.dw_flags & 0x40 == 0 {
            let mut added = false;
            let transpose = self.seed.roll() & 1 != 0;
            'outer: for j in 0..self.grid_h {
                for i in 0..self.grid_w {
                    added = if transpose { self.spawn_cliff_caves(j, i)? } else { self.spawn_cliff_caves(i, j)? };
                    if added {
                        break 'outer;
                    }
                }
            }
            if !added {
                return Err(GenerateError::throw("DRLGOUTWILD_InitAct1OutdoorLevel", "fAdded"));
            }
        }
        if self.dw_flags & 0x1C != 0 && self.dw_flags & 0x40 == 0 {
            let mut y = self.grid_h - 4;
            let mut x = self.grid_w - ((((!(self.dw_flags as u8 as i32)) & 0x10) | 0x40) >> 4);
            let v21 = (self.seed.roll() & 3) as i32;
            if v21 % 2 != 0 {
                x = 3;
            }
            if v21 / 2 != 0 {
                y = 3;
            }
            let id = i32::from(self.level_id == LEVEL_BLOODMOOR) + 51;
            self.spawn_preset_ex(x, y, id, -1, false)?;
            self.dw_flags |= 0x40;
        }
        self.add_act124_secondary_border(LVLSUB_ACT1_BORDER_MIDDLE, LVLPREST_ACT1_WILD_BORDER_1)?;
        self.add_act124_secondary_border(LVLSUB_ACT1_BORDER_CORNER, LVLPREST_ACT1_WILD_BORDER_1)?;
        self.spawn_town_transitions_and_caves()?;
        self.add_act124_secondary_border(LVLSUB_ACT1_BORDER_BORDER, LVLPREST_ACT1_WILD_BORDER_1)?;
        self.spawn_act1_dirt_paths()?;
        self.spawn_act12_shrines(5)?;
        self.spawn_special_presets()
    }
}

/// Straight border preset id.
fn straight_border_preset(a1: i32, a2: i32, a3: i32) -> R<i32> {
    let lut = a1 + 3 * a2 + 4;
    if !(lut >= 0 && lut as usize <= BORDER_INDICES.len()) {
        return Err(GenerateError::assert("straight_border_preset", "lutIndex >= 0 && lutIndex <= ARRAY_SIZE(nBorderIndices)"));
    }
    let index = *BORDER_INDICES
        .get(lut as usize)
        .ok_or(GenerateError::undefined("straight_border_preset", "nBorderIndices read past end"))?;
    if a3 < 4 {
        let row = LEVEL_PREST_BORDER
            .get((index + 1) as usize)
            .ok_or(GenerateError::undefined("straight_border_preset", "levelPrestBorder row past end"))?;
        Ok(row[a3 as usize])
    } else {
        Err(GenerateError::unported("straight_border_preset", "Act V barricade border"))
    }
}

/// Corner border preset id.
fn corner_border_preset(a1: i32, a2: i32, a3: i32, a4: i32, a5: i32) -> R<i32> {
    let a1 = if a1 > 0 { a1 + 2 } else if a1 < 0 { a1 - 2 } else { 0 };
    let a3 = if a3 > 0 { a3 + 2 } else if a3 < 0 { a3 - 2 } else { 0 };
    let lut = a2 + a1 + 9 * (a4 + a3) + 50;
    if !(lut >= 0 && lut as usize <= BORDER_INDICES.len()) {
        return Err(GenerateError::assert("corner_border_preset", "lutIndex >= 0 && lutIndex <= ARRAY_SIZE(nBorderIndices)"));
    }
    let v6 = *BORDER_INDICES
        .get(lut as usize)
        .ok_or(GenerateError::undefined("corner_border_preset", "nBorderIndices read past end"))?;
    if v6 == -1 {
        Ok(0)
    } else if a5 < 4 {
        Ok(LEVEL_PREST_BORDER[v6 as usize][a5 as usize])
    } else {
        Err(GenerateError::unported("corner_border_preset", "Act V barricade border"))
    }
}

/// Direction class of a grid delta.
fn delta_class(x1: i32, y1: i32, x2: i32, y2: i32) -> i32 {
    let mut dx = x2 - x1;
    let mut dy = y2 - y1;
    let ax = dx.abs();
    let ay = dy.abs();
    if ax < 2 * ay {
        if ay >= 2 * ax {
            if dx < 0 {
                if dy < -1 {
                    return 5;
                } else if dy > 1 {
                    dy = 2;
                }
                return dy + 7;
            }
            dx &= 1;
        }
    } else if dy >= 0 {
        dy &= 1;
    } else {
        dy = -1;
    }
    if dx < -1 {
        dx = -2;
    } else if dx > 1 {
        dx = 2;
    }
    if dy < -1 {
        return 5 * dx + 10;
    } else if dy > 1 {
        dy = 2;
    }
    dy + 5 * dx + 12
}

/// Main bearing from the first column of the Toward direction table.
fn main_bearing(x1: i32, y1: i32, x2: i32, y2: i32) -> i32 {
    TOWARD_DIRECTIONS[delta_class(x1, y1, x2, y2) as usize][0]
}

/// `DRLGVER_CreateVertices(pMemPool, &head, pDrlgCoord, nDirection, pDrlgRoomData)`.
/// Returns the vertex arena and the head index (coordinates relative to `coord`).
pub(crate) fn create_vertices(coord: Coord, dir: u8, rooms: &[Orth]) -> R<(Vec<Vertex>, usize)> {
    let c = Coord { w: coord.w - 1, h: coord.h - 1, ..coord };
    let mut v: Vec<Vertex> = Vec::new();
    let alloc = |v: &mut Vec<Vertex>| {
        v.push(Vertex { dir, ..Vertex::default() });
        v.len() - 1
    };
    let cur = alloc(&mut v);
    v[cur].x = c.x;
    v[cur].y = c.h + c.y;
    let nxt = alloc(&mut v);
    v[cur].next = Some(nxt);
    v[nxt].x = c.x;
    v[nxt].y = c.y;
    let last = alloc(&mut v);
    v[nxt].next = Some(last);
    v[last].x = c.w + c.x;
    v[last].y = c.y;
    let prev = alloc(&mut v);
    v[last].next = Some(prev);
    v[prev].x = c.w + c.x;
    v[prev].y = c.h + c.y;
    v[prev].next = Some(cur);
    for r in rooms {
        let b = Coord { w: r.bbox.w - 1, h: r.bbox.h - 1, ..r.bbox };
        let (mut vtx, bdir, v16, v15, v21, v23, sign) = match r.dir {
            0 => (cur, true, b.y + b.h, b.y, v[cur].y, v[nxt].y, -1),
            1 => (nxt, false, b.x, b.x + b.w, v[nxt].x, v[last].x, 1),
            2 => (last, true, b.y, b.y + b.h, v[last].y, v[prev].y, 1),
            3 => (prev, false, b.x + b.w, b.x, v[prev].x, v[cur].x, -1),
            _ => return Err(GenerateError::throw("DRLGVER_CreateVertices", "FALSE")),
        };
        let insert_after = |v: &mut Vec<Vertex>, at: usize, value: i32| {
            let nv = alloc(v);
            if bdir {
                v[nv].y = value;
                v[nv].x = v[at].x;
            } else {
                v[nv].x = value;
                v[nv].y = v[at].y;
            }
            v[nv].next = v[at].next;
            v[at].next = Some(nv);
            nv
        };
        let mark = |v: &mut Vec<Vertex>, at: usize| {
            v[at].flags |= 1;
            if r.preset {
                v[at].flags |= 2;
            }
        };
        if sign * v16 > sign * v21 {
            if sign * v16 <= sign * v23 {
                vtx = insert_after(&mut v, vtx, v16);
                mark(&mut v, vtx);
                if sign * v15 < sign * v23 {
                    insert_after(&mut v, vtx, v15);
                }
            }
        } else if sign * v15 >= sign * v21 {
            mark(&mut v, vtx);
            if sign * v15 < sign * v23 {
                insert_after(&mut v, vtx, v15);
            }
        }
    }
    let mut p = cur;
    loop {
        v[p].x -= c.x;
        v[p].y -= c.y;
        p = v[p].next.expect("ring");
        if p == cur {
            break;
        }
    }
    Ok((v, cur))
}
