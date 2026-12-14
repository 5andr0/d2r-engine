//! Tile substitution (secondary borders, interior room themes) and room dirt paths,
//! ported from PieceGenerator.cpp.
//!
//! Function bodies are D2MOO reconstructions of D2Common `DrlgTileSub.cpp`,
//! `DrlgOutdoors.cpp`, `DrlgRoomTile.cpp` (MIT, "Copyright (c) 2020-2025 The Phrozen Keep
//! community"). The substitution/unit observers are the harness wrappers of
//! `prepare_layout13.py`/`prepare_layout17.py` (records emitted to the JSON output).

use super::d2moo_tables::DIRT_PATH_STYLES;
use super::drlg_outdoor::{Coord, Grid, Level, Op, R};
use super::layout::{GenerateError, Substitution, Unit};
use super::seed::Seed;

/// `D2DrlgSubstGroupStrc`.
#[allow(dead_code)] // field_10 kept for struct fidelity (always 0).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SubstGroup {
    pub bbox: Coord,
    pub field_10: i32,
    pub field_14: i32,
}

/// `D2PresetUnitStrc` (list kept in linked-list iteration order).
#[allow(dead_code)] // nMode is carried but not part of the JSON output.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PresetUnit {
    pub x: i32,
    pub y: i32,
    pub unit_type: i32,
    pub index: i32,
    pub mode: i32,
}

/// `D2DrlgFileStrc`.
#[derive(Clone, Debug, Default)]
pub(crate) struct DrlgFile {
    pub groups: Vec<SubstGroup>,
    pub floor_layers: i32,
    pub wall_layers: i32,
    pub subst_method: i32,
    pub units: Vec<PresetUnit>,
}

/// `D2LvlSubTxt` as populated by the harness tables (`subtables[20]`).
#[derive(Clone, Debug)]
pub(crate) struct SubTable {
    pub dw_type: i32,
    pub bord_type: i32,
    pub grid_size: i32,
    pub file: Option<DrlgFile>,
    pub floor: Grid,
    pub wall: [Grid; 4],
    pub tile_type: [Grid; 4],
    pub shadow: Grid,
    pub check_all: i32,
    pub prob: [i32; 5],
    pub trials: [i32; 5],
    pub max: [i32; 5],
    pub dt1_mask: u32,
    pub source: String,
}

impl Default for SubTable {
    fn default() -> Self {
        Self {
            dw_type: -1,
            bord_type: 0,
            grid_size: 0,
            file: None,
            floor: Grid::default(),
            wall: Default::default(),
            tile_type: Default::default(),
            shadow: Grid::default(),
            check_all: 0,
            prob: [0; 5],
            trials: [0; 5],
            max: [0; 5],
            dt1_mask: 0,
            source: String::new(),
        }
    }
}

impl SubTable {
    /// `DRLGTILESUB_InitializeDrlgFile` (asserts `pDrlgFile`).
    fn drlg_file(&self) -> R<&DrlgFile> {
        self.file
            .as_ref()
            .ok_or(GenerateError::assert("DRLGTILESUB_InitializeDrlgFile", "p->pDrlgFile"))
    }
}

/// `DATATBLS_GetLvlSubTxtRecord` id -> harness `subtables` index.
pub(crate) fn lvlsub_record_index(id: i32) -> R<usize> {
    const MAP: [usize; 7] = [0, 1, 2, 3, 4, 6, 10];
    if !(0..=6).contains(&id) {
        return Err(GenerateError::assert("DATATBLS_GetLvlSubTxtRecord", "id>=0&&id<=6"));
    }
    Ok(MAP[id as usize])
}

fn record(subtables: &[SubTable], index: usize) -> R<&SubTable> {
    subtables
        .get(index)
        .ok_or(GenerateError::undefined("subtables", "record pointer past subtables[20]"))
}

fn byte1(v: i32) -> i32 {
    ((v as u32) >> 8) as u8 as i32
}

// ---- secondary borders (D2UnkOutdoorStrc callbacks bound to the outdoor level) -------

struct SecondaryBorder {
    level_prest_id: i32,
    field_14: i32,
    lvlsub_id: i32,
}

impl Level<'_> {
    /// `DRLGTILESUB_TestReplaceSubPreset` with `field_24 = NULL`, `field_1C =
    /// DRLGOUTDOORS_TestGridCellNonLvlLink`, `field_20 = DRLGOUTDOORS_TestOutdoorLevelPreset`.
    fn test_replace_sub_preset(&self, a1: i32, a2: i32, a: &SecondaryBorder, g: &SubstGroup, t: &SubTable) -> R<bool> {
        let file = t.drlg_file()?;
        let gs = t.grid_size;
        if gs == 0 {
            return Err(GenerateError::undefined("DRLGTILESUB_TestReplaceSubPreset", "modulo by dwGridSize 0"));
        }
        let v9 = a1 - a1 % gs;
        let v8 = a2 - a2 % gs;
        for j in 0..g.bbox.h {
            for i in 0..g.bbox.w {
                let floor = if file.floor_layers != 0 { t.floor.get(i + g.bbox.x, j + g.bbox.y)? as i32 } else { 0 };
                let wall = if file.wall_layers != 0 { t.wall[0].get(i + g.bbox.x, j + g.bbox.y)? as i32 } else { 0 };
                let x = v9 + i * gs;
                let y = v8 + j * gs;
                let v15 = self.grids[0].get(x, y)? as i32;
                if wall & 1 != 0 {
                    let v18 = byte1(wall) - 1;
                    if v18 != a.field_14 && v18 + a.level_prest_id != v15 {
                        return Ok(false);
                    }
                    // DRLGOUTDOORS_TestGridCellNonLvlLink
                    if self.grids[2].get(x, y)? & super::drlg_outdoor::G2_LVL_LINK != 0 {
                        return Ok(false);
                    }
                } else if floor & 2 != 0 && !self.test_outdoor_level_preset(x, y, 0, 0, 0)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// `DRLGTILESUB_ReplaceSubPreset` with `field_28 = NULL`, `field_2C =
    /// AlterAdjacentPresetGridCells`, `field_30 = SetBlankGridCell`, `field_34 =
    /// SpawnOutdoorLevelPresetEx`.
    fn replace_sub_preset(&mut self, a1: i32, a2: i32, a: &SecondaryBorder, g: &SubstGroup, t: &SubTable, a6: i32) -> R<()> {
        let file = t.drlg_file()?;
        let gs = t.grid_size;
        if gs == 0 {
            return Err(GenerateError::undefined("DRLGTILESUB_ReplaceSubPreset", "modulo by dwGridSize 0"));
        }
        let v21 = a1 - a1 % gs;
        let v25 = a2 - a2 % gs;
        for j in 0..g.bbox.h {
            for i in 0..g.bbox.w {
                let wall = if file.wall_layers != 0 { t.wall[0].get(a6 + g.bbox.x + i, g.bbox.y + j)? as i32 } else { 0 };
                let floor = if file.floor_layers != 0 { t.floor.get(a6 + g.bbox.x + i, g.bbox.y + j)? as i32 } else { 0 };
                let x = v21 + i * gs;
                let y = v25 + j * gs;
                if wall & 1 != 0 {
                    let v17 = byte1(wall) - 1;
                    let v18 = v17 + a.level_prest_id;
                    if v18 != -5 && v17 != a.field_14 {
                        self.spawn_preset_ex(x, y, v18, 0, true)?;
                    }
                } else if floor & 2 != 0 {
                    self.alter_adjacent_preset_cells(x, y)?;
                } else {
                    self.set_blank_cell(x, y)?;
                }
            }
        }
        Ok(())
    }

    /// `DRLGOUTDOORS_AddAct124SecondaryBorder` -> `DRLGTILESUB_AddSecondaryBorder`.
    pub(crate) fn add_act124_secondary_border(&mut self, lvlsub_id: i32, level_prest_id: i32) -> R<()> {
        let tables = self.tables;
        let subtables = &tables.subtables;
        let mut a = SecondaryBorder { level_prest_id, field_14: -1, lvlsub_id };
        let mut ri = lvlsub_record_index(lvlsub_id)?;
        while record(subtables, ri)?.dw_type == a.lvlsub_id {
            let t = record(subtables, ri)?;
            let file = t.drlg_file()?;
            let ng = file.groups.len() as i32;
            if ng > 0 {
                if a.field_14 == -1 {
                    a.field_14 = 62;
                }
                let rand = if t.bord_type == 0 { self.seed.limited(ng) } else { 0 };
                for j in 0..ng {
                    let g = file.groups[(rand.wrapping_add(j as u32) % ng as u32) as usize];
                    let wilderness = (2..=7).contains(&self.level_id);
                    let offset = if a.lvlsub_id == 1 && self.dw_flags & 12 != 0 { -1 } else { 1 };
                    // field_4 = &pOutdoors->nWidth; [2] = nGridWidth, [3] = nGridHeight.
                    let w = offset + self.grid_w - t.grid_size * g.bbox.w;
                    let h = 1 + self.grid_h - t.grid_size * g.bbox.h;
                    let area = w * h;
                    if area > 0 {
                        if area > 256 {
                            return Err(GenerateError::undefined("DRLGTILESUB_AddSecondaryBorder", "pCoord[256] overflow"));
                        }
                        let small = a.lvlsub_id == 1 && wilderness && w < 6 && h < 6;
                        let mut c: Vec<(i32, i32)> = (0..area).map(|i| (i % w, i / w)).collect();
                        for _ in 0..area {
                            let r1 = self.seed.limited(area) as usize;
                            let r2 = self.seed.limited(area) as usize;
                            c.swap(r1, r2);
                        }
                        let mut stop = false;
                        for &(x, y) in &c {
                            if (!small || x != 2 || y != 2) && self.test_replace_sub_preset(x, y, &a, &g, t)? {
                                let r = self.seed.limited(g.field_14);
                                let a6 = (r.wrapping_add(1) as i32).wrapping_mul(g.bbox.w + 1);
                                self.replace_sub_preset(x, y, &a, &g, t, a6)?;
                                if t.bord_type == 0 {
                                    stop = true;
                                    break;
                                } else if t.bord_type == 1 {
                                    break;
                                }
                            }
                        }
                        if stop {
                            break;
                        }
                    }
                }
            }
            ri += 1;
        }
        Ok(())
    }
}

// ---- interior rooms --------------------------------------------------------------------

/// `D2DrlgRoomStrc` + its `D2DrlgOutdoorRoomStrc` for one 8x8 outdoor room.
pub(crate) struct Room {
    pub tile_x: i32,
    pub tile_y: i32,
    pub tile_w: i32,
    pub tile_h: i32,
    pub seed: Seed,
    pub dt1_mask: u32,
    pub floor: Grid,
    pub dirt: Grid,
    pub wall: Grid,
    pub tile_type: Grid,
}

/// Harness observers (`substitutions`, `units` vectors of PieceGenerator.cpp).
#[derive(Default)]
pub(crate) struct Recorder {
    pub substitutions: Vec<Substitution>,
    pub units: Vec<Unit>,
}

/// `D2UnkOutdoorStrc2` (only layer 0 grids are bound by the harness; `field_2C = 1`).
pub(crate) struct OutdoorRoomCtx {
    pub field_2c: i32,
    pub sub_waypoint_shrine: i32,
    pub sub_theme: i32,
    pub sub_theme_picked: u32,
}

/// Observer wrapper and original substitution group application.
fn apply_substitution_group(room: &mut Room, rec: &mut Recorder, x: i32, y: i32, gi: usize, t: &SubTable, a7: i32) -> R<()> {
    let file = t.drlg_file()?;
    let g = file.groups[gi];
    rec.substitutions.push(Substitution {
        room: [room.tile_x, room.tile_y],
        tile: [x, y],
        group: gi as i32,
        offset: a7,
        source: t.source.clone(),
    });
    for j in 0..g.bbox.h {
        for i in 0..g.bbox.w {
            t.shadow.get(i + g.bbox.x + a7, j + g.bbox.y)?;
        }
    }
    for j in 0..g.bbox.h {
        for i in 0..g.bbox.w {
            let (sx, sy) = (i + g.bbox.x + a7, j + g.bbox.y);
            let mut flags = if file.floor_layers != 0 { t.floor.get(sx, sy)? } else { 0 };
            if flags & 2 != 0 {
                flags |= 0x80;
                room.floor.alter(x + i, y + j, flags, Op::Overwrite)?;
            }
            if file.wall_layers > 4 {
                return Err(GenerateError::assert("apply_substitution_group", "nWallLayers <= DRLG_MAX_WALL_LAYERS"));
            }
            for layer in 0..file.wall_layers as usize {
                let wall = t.wall[layer].get(sx, sy)?;
                if wall & 1 != 0 && layer == 0 {
                    room.wall.alter(x + i, y + j, wall, Op::Overwrite)?;
                }
                let tt = t.tile_type[layer].get(sx, sy)?;
                if tt != 0 && layer == 0 {
                    room.tile_type.alter(x + i, y + j, tt, Op::Overwrite)?;
                }
            }
            // DRLGROOMTILE_InitTileShadow is a no-op in the harness; the read remains.
            t.shadow.get(sx, sy)?;
        }
    }
    let (min_x, min_y) = (g.bbox.x * 5, g.bbox.y * 5);
    let (max_x, max_y) = (g.bbox.w * 5, g.bbox.h * 5);
    let (sx, sy) = (x * 5, y * 5);
    for u in &file.units {
        if u.x > min_x && u.x < min_x + max_x && u.y > min_y && u.y < min_y + max_y {
            rec.units.push(Unit {
                room: [room.tile_x, room.tile_y],
                subtile: [sx + u.x - min_x, sy + u.y - min_y],
                unit_type: u.unit_type,
                id: u.index,
            });
        }
    }
    Ok(())
}

/// Fixed-placement test.
fn matches_fixed_placement(room: &Room, ctx: &OutdoorRoomCtx, a1: i32, a2: i32, g: &SubstGroup, t: &SubTable) -> R<bool> {
    for j in 0..g.bbox.h {
        for i in 0..g.bbox.w {
            let (sx, sy) = (i + g.bbox.x, j + g.bbox.y);
            let hit = t.floor.get(sx, sy)? & 2 != 0 || (t.wall[0].w != 0 && t.wall[0].get(sx, sy)? & 1 != 0);
            if hit {
                let f = room.floor.get(a1 + i, a2 + j)?;
                if f & 0x3F0_FF00 != 0 || f & 2 == 0 {
                    return Ok(false);
                }
                for layer in 0..ctx.field_2c {
                    if layer == 0 && room.wall.get(a1 + i, a2 + j)? & 1 != 0 {
                        return Ok(false);
                    }
                }
            }
        }
    }
    Ok(true)
}

/// Random-substitution match test.
fn matches_random_substitution(room: &Room, a1: i32, a2: i32, g: &SubstGroup, t: &SubTable) -> R<bool> {
    let file = t.drlg_file()?;
    for j in 0..g.bbox.h {
        for i in 0..g.bbox.w {
            let (sx, sy) = (i + g.bbox.x, j + g.bbox.y);
            let tt = t.tile_type[0].get(sx, sy)?;
            if tt != room.tile_type.get(i + a1, j + a2)? {
                return Ok(false);
            }
            let f1 = if file.floor_layers != 0 { t.floor.get(sx, sy)? } else { 0 };
            if f1 & 2 != 0 {
                let f2 = room.floor.get(i + a1, j + a2)?;
                if f2 & 2 == 0 || (f1 ^ f2) & 0x3F0_FF00 != 0 {
                    return Ok(false);
                }
            }
            let w1 = if file.wall_layers != 0 { t.wall[0].get(sx, sy)? } else { 0 };
            if w1 & 1 != 0 {
                let w2 = room.wall.get(i + a1, j + a2)?;
                if w2 & 1 == 0 || (w1 ^ w2) & 0x3F0_FF00 != 0 {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

/// `DRLGTILESUB_DoSubstitutions`.
fn do_substitutions(room: &mut Room, rec: &mut Recorder, ctx: &OutdoorRoomCtx, t: &SubTable) -> R<()> {
    let file = t.drlg_file()?;
    let ng = file.groups.len() as i32;
    if ng == 0 {
        return Ok(());
    }
    let theme = ctx.sub_theme as usize;
    for _ in 0..t.max[theme] {
        let gi = room.seed.limited(ng) as usize;
        let g = file.groups[gi];
        let ax = room.tile_w - g.bbox.w;
        let ay = room.tile_h - g.bbox.h;
        if ax > 0 && ay > 0 {
            let trials = t.trials[theme];
            if trials != -1 {
                for _ in 0..trials {
                    let x = room.seed.limited(ax) as i32 + 1;
                    let y = room.seed.limited(ay) as i32 + 1;
                    if matches_fixed_placement(room, ctx, x, y, &g, t)? {
                        apply_substitution_group(room, rec, x, y, gi, t, 0)?;
                        break;
                    }
                }
            } else {
                let area = ax * ay;
                let mut c: Vec<(i32, i32)> = (0..area).map(|i| (i % ax, i / ax)).collect();
                for _ in 0..area {
                    let r1 = room.seed.limited(area) as usize;
                    let r2 = room.seed.limited(area) as usize;
                    c.swap(r1, r2);
                }
                for &(cx, cy) in &c {
                    let (x, y) = (cx + 1, cy + 1);
                    if matches_fixed_placement(room, ctx, x, y, &g, t)? {
                        apply_substitution_group(room, rec, x, y, gi, t, 0)?;
                        break;
                    }
                }
            }
        }
    }
    Ok(())
}

/// Apply the picked themes of one lvlsub type to a room.
pub(crate) fn apply_sub_themes(room: &mut Room, rec: &mut Recorder, ctx: &OutdoorRoomCtx, subtables: &[SubTable]) -> R<()> {
    if ctx.sub_waypoint_shrine == -1 {
        return Ok(());
    }
    let mut ri = lvlsub_record_index(ctx.sub_waypoint_shrine)?;
    let mut flags = ctx.sub_theme_picked;
    while flags != 0 {
        if flags & 1 != 0 {
            let t = record(subtables, ri)?;
            let file = t.drlg_file()?;
            if t.check_all != 0 {
                for (gi, g) in file.groups.iter().enumerate() {
                    let w = room.tile_w - g.bbox.w + 1;
                    let h = room.tile_h - g.bbox.h + 1;
                    if w > 0 && h > 0 {
                        if file.subst_method == 1 {
                            for j in 1..h {
                                for i in 1..w {
                                    if matches_fixed_placement(room, ctx, i, j, g, t)? {
                                        apply_substitution_group(room, rec, i, j, gi, t, 0)?;
                                    }
                                }
                            }
                        } else if file.subst_method == 2 {
                            for j in 0..h {
                                for i in 0..w {
                                    if matches_random_substitution(room, i, j, g, t)?
                                        && (t.prob[ctx.sub_theme as usize] as u32) < (room.seed.roll() as u32) % 100
                                    {
                                        let r = room.seed.limited(g.field_14);
                                        let off = (r.wrapping_add(1) as i32).wrapping_mul(g.bbox.w + 1);
                                        apply_substitution_group(room, rec, i, j, gi, t, off)?;
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                do_substitutions(room, rec, ctx, t)?;
            }
        }
        flags >>= 1;
        ri += 1;
    }
    Ok(())
}

/// `DRLGTILESUB_PickSubThemes`.
pub(crate) fn pick_sub_themes(room: &mut Room, subtables: &[SubTable], sub_type: i32, sub_theme: i32) -> R<i32> {
    if sub_type == -1 || sub_theme == -1 {
        return Ok(0);
    }
    let mut ri = lvlsub_record_index(sub_type)?;
    let mut counter = 0;
    let mut mask = 0i32;
    while record(subtables, ri)?.dw_type == sub_type {
        let t = record(subtables, ri)?;
        if (room.seed.roll() as u32) % 100 < t.prob[sub_theme as usize] as u32 {
            mask |= 1 << counter;
            room.dt1_mask |= t.dt1_mask;
        }
        ri += 1;
        counter += 1;
    }
    Ok(mask)
}

/// Rasterise a path segment of width `size` into a room grid.
fn rasterize_path_segment(grid: &mut Grid, a: (i32, i32), b: (i32, i32), c: &Coord, flag: u32, size: i32) -> R<()> {
    let (mut x, mut y) = a;
    let mut dx = b.0 - x;
    let mut dy = b.1 - y;
    let xi = if dx >= 0 { 1 } else { dx = -dx; -1 };
    let yi = if dy >= 0 { 1 } else { dy = -dy; -1 };
    let mut ix = x - c.x;
    let mut iy = y - c.y;
    let mut check = 0;
    if dx >= dy {
        for i in 0..size {
            if c.contains(x, y + i) {
                grid.alter(ix, iy + i, flag, Op::Or)?;
            }
        }
        for _ in 0..dx {
            x += xi;
            check += dy;
            if check > dx {
                y += yi;
                check -= dx;
            }
            ix = x - c.x;
            iy = y - c.y;
            for i in 0..size {
                if c.contains(x, y + i) {
                    grid.alter(ix, iy + i, flag, Op::Or)?;
                }
            }
        }
    } else {
        for i in 0..size {
            if c.contains(x + i, y) {
                grid.alter(ix + i, iy, flag, Op::Or)?;
            }
        }
        for _ in 0..dy {
            y += yi;
            check += dx;
            if check > dy {
                x += xi;
                check -= dy;
            }
            ix = x - c.x;
            iy = y - c.y;
            for i in 0..size {
                if c.contains(x + i, y) {
                    grid.alter(ix + i, iy, flag, Op::Or)?;
                }
            }
        }
    }
    Ok(())
}

/// `DRLG_OUTDOORS_GenerateDirtPath`.
pub(crate) fn generate_dirt_path(level: &Level<'_>, room: &mut Room) -> R<()> {
    room.dirt = Grid::new(room.tile_w + 3, room.tile_h + 3);
    let c = Coord { x: room.tile_x - 1, y: room.tile_y - 1, w: room.tile_w + 3, h: room.tile_h + 3 };
    for i in 0..level.n_vertices {
        let start = *level
            .path_starts
            .get(i as usize)
            .ok_or(GenerateError::undefined("DRLG_OUTDOORS_GenerateDirtPath", "pPathStarts index past [6]"))?;
        let mut v = start;
        while let Some(p) = v {
            let a = level.verts[p];
            if let Some(n) = a.next {
                let b = level.verts[n];
                rasterize_path_segment(&mut room.dirt, (a.x, a.y), (b.x, b.y), &c, 1, 2)?;
            }
            v = a.next;
        }
    }
    // Box index = boxX * 3 + boxY, boxY inverted (MapOffsetToBoxIndex).
    let bi = |ox: i32, oy: i32| ((1 + ox) * 3 + (2 - (1 + oy))) as usize;
    for x in 1..=room.tile_w + 1 {
        let mut f = [0u32; 9];
        let start_y = room.tile_h + 1;
        for ox in -1..=1 {
            for oy in -1..=1 {
                f[bi(ox, oy)] = room.dirt.get(x + ox, start_y + oy)?;
            }
        }
        let mut y = start_y;
        while y >= 1 {
            let center = bi(0, 0);
            if f[center] != 0 {
                let mut dirs: u32 = 0;
                for k in (0..9).rev() {
                    if k != center {
                        dirs <<= 1;
                        if f[k] != 0 {
                            dirs |= 1;
                        }
                    }
                }
                if dirs != 0 {
                    if dirs as usize >= DIRT_PATH_STYLES.len() {
                        return Err(GenerateError::assert("DRLG_OUTDOORS_GenerateDirtPath", "nDirectionsWithPathFlags < sizeof(DIRT_PATH_STYLES)"));
                    }
                    let v19 = DIRT_PATH_STYLES[dirs as usize] as u32;
                    if v19 != 0 {
                        room.floor.alter(x - 1, y - 1, (v19 << 8) | 0x82, Op::Overwrite)?;
                    }
                }
            }
            if y >= 2 {
                f.copy_within(1..9, 0);
                f[bi(-1, -1)] = room.dirt.get(x - 1, y - 2)?;
                f[bi(0, -1)] = room.dirt.get(x, y - 2)?;
                f[bi(1, -1)] = room.dirt.get(x + 1, y - 2)?;
            }
            y -= 1;
        }
    }
    Ok(())
}
