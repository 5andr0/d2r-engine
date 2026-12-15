//! fade: classic Wall2 wall occlusion for the HD `WallTransparencyComponent` fade.
//!
//! # Source chain (wiki Technical/Wall fade)
//!
//! - STATIC (D2R): the HD wall-transparency update reads, per entity, a 20x20 tile window around the player
//!   (origin = player tile - 10 on both axes). A window cell is the OR of bit 0 of `+0x38` over the wall tiles at
//!   that tile; a cell without a wall tile stays `0xff` (entity untouched). Cell 1: fade to 0.7 in 0.5 s; cell 0:
//!   back to 1. The entity's tile is its preset origin + `wallTileLocalCoord`, or `floor(world / 10)` without a link.
//! - STATIC (D2R): bit 0 of `+0x38` is written by the classic Wall2 `AddWallTile` of the per-frame wall2 draw list.
//!   A tile occludes only when it has a logical region (`pRoomCoordList`), its region index differs from the
//!   player's, and (the live path, see below) the player stands within 12 tiles before the wall along its axis:
//!   - X walls (tile types 1, 4, 5, 7, 8, 10, 12): `tile.x - 12 < player.x < tile.x`;
//!   - Y walls (tile types 2, 3, 6, 7, 9, 11, 12): `tile.y - 12 < player.y < tile.y`.
//!   Tiles with tile flag 4 (DS1 bit 3) never occlude.
//! - The alternative "precomputed occluder" path (player tile left of / above the region rectangle) is gated by a
//!   flag that sits in zero-initialised data with no code writer in D2R (classic 1.14d initialises it to
//!   1). The slow path above is the D2R default (HYPOTHESIS until a GPU/retail capture confirms it);
//!   `D2R_WALL2_OCCLUDER=box` selects the rectangle path for comparison.
//! - Regions: classic `DRLGLOGIC_BuildRoomCoordList` (public legacy reconstruction; the flood-fill rule table is
//!   checked against D2R, STATIC). Only presets whose lvlprest `Logicals` is set get regions; every other
//!   room has one shared region and its tiles never occlude (towns, wild rooms).
//!
//! # UNRESOLVED (documented, no stand-in values)
//!
//! - DT1 tile flags (bit 1 -> tile flag 4, bit 4 -> tile flag 0x800) are not read; only the DS1 bits are.
//! - Neighbour-room map-link wall tiles are taken from the DS1 cells of every placed preset (generated wild rooms
//!   do not add wall flags to a neighbour's region grid).
//! - The classic per-level region counter is reset by every non-logical room; aliasing of index 1 is not modelled:
//!   non-logical rooms share one region that never equals a logical region unless linked across a border.
//! - Orientation values >= 20 read past the classic class table; such cells end the fill (as class -1 does).

use super::collision::{CollisionTables, CollisionReader, Result};
use super::ds1::LayerKind;
use serde_json::Value;
use std::collections::HashMap;

/// `D2R_WALL2_FADE=0`: the previous wall fade (box matching / camera corridor).
pub const WALL2_FADE_ENV: &str = "D2R_WALL2_FADE";

pub fn wall2_fade_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var(WALL2_FADE_ENV).map_or(true, |v| v.trim() != "0"))
}

/// `D2R_WALL2_OCCLUDER=box`: the classic precomputed-occluder (region rectangle) test instead of the D2R path.
pub fn box_occluder_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_WALL2_OCCLUDER").is_ok_and(|v| v.trim().eq_ignore_ascii_case("box")))
}

/// Flood-fill rule per (direction + 1 + 5 * class): bit 0 claim, 1 +x, 2 +y, 3 -x, 4 -y, 5 continue diagonally.
/// SOURCE: D2R (26 dwords, indexed as above with `dir = -1` for a start cell); public reconstruction
/// `gdwDrlgGridCellCount` = entries 1..26.
const FILL_RULE: [u32; 26] = [
    0x17, 0x0, 0x5, 0x15, 0x11, 0xf, 0x3, 0x0, 0x9, 0x7, 0x27, 0x0, 0x0, 0x5, 0x3, 0x1f, 0x1f, 0x1f, 0x1f, 0x1f, 0x1f,
    0x1f, 0x1f, 0x1f, 0x1f, 0x0,
];
/// Orientation -> class. SOURCE: D2R (`gnDrlgGridMaxDepth`).
const ORIENT_CLASS: [i32; 20] = [-1, 0, 1, 2, 2, 0, 1, 3, 0, 1, 0, 1, 4, -1, 4, 0, 0, 0, 0, 0];

const CLAIMED: u32 = 0x1000_0000;
const NODE: u32 = 0x2000_0000;
/// The region of every non-logical room (classic `AllocDrlgCoordList`: one entry, `bNode` 0).
pub const OUTSIDE: u32 = 1;

/// One wall tile at a tile position: its DS1 orientation (tile type) and, when it may occlude, its region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WallTile {
    pub kind: u8,
    /// `Some((region, box_x, box_y))`: a logical-room tile without tile flag 4.
    pub occluder: Option<(u32, i64, i64)>,
}

#[derive(Clone, Debug)]
struct Room {
    origin: [i64; 2],
    size: [i64; 2],
    /// `(size + 1)^2` cells: region index (low 28 bits) | NODE.
    coord: Vec<u32>,
}

impl Room {
    fn at(&self, x: i64, y: i64) -> Option<u32> {
        let (lx, ly) = (x - self.origin[0], y - self.origin[1]);
        (lx >= 0 && ly >= 0 && lx <= self.size[0] && ly <= self.size[1]).then(|| self.coord[(ly * (self.size[0] + 1) + lx) as usize])
    }
}

/// The plan's wall tiles and logical regions (plan-local tiles: HD / 10).
#[derive(Clone, Debug, Default)]
pub struct Wall2Regions {
    tiles: HashMap<[i64; 2], Vec<WallTile>>,
    rooms: Vec<Room>,
    /// Union-find parent per region index.
    parent: Vec<u32>,
    pub logical_presets: usize,
    pub presets: usize,
    /// `transparentWallAlpha` of `data/hd/global/excel/translation_settings.json` (installed 0.5), the alpha an
    /// occluding wall fades to; None: the code default [`WALL_ALPHA_DEFAULT`].
    pub wall_alpha: Option<f32>,
}

/// The D2R settings file holding `transparentWallAlpha`.
pub const SETTINGS: &str = "data/hd/global/excel/translation_settings.json";
/// The code default of the settings field (D2R: the settings singleton initialises it to 0.7; the installed
/// file overrides it). Used only when the file has no value.
pub const WALL_ALPHA_DEFAULT: f32 = 0.7;

/// `transparentWallAlpha` at any depth of the settings JSON (UTF-8, optional BOM).
pub fn wall_alpha_in(bytes: &[u8]) -> Option<f32> {
    fn find(v: &serde_json::Value) -> Option<f32> {
        match v {
            serde_json::Value::Object(m) => {
                m.get("transparentWallAlpha").and_then(serde_json::Value::as_f64).map(|v| v as f32).or_else(|| m.values().find_map(find))
            }
            serde_json::Value::Array(a) => a.iter().find_map(find),
            _ => None,
        }
    }
    let b = bytes.strip_prefix(&[0xef_u8, 0xbb, 0xbf][..]).unwrap_or(bytes);
    find(&serde_json::from_slice(b).ok()?)
}

/// One preset placement of the layout: DS1 grids in tile space.
struct Preset {
    origin: [i64; 2],
    size: [i64; 2],
    width: i64,
    logical: bool,
    single_room: bool,
    walls: Vec<(Vec<u32>, Vec<u32>)>,
    floor0: Option<Vec<u32>>,
}

impl Preset {
    fn cell(&self, v: &[u32], x: i64, y: i64) -> u32 {
        if x < 0 || y < 0 || x > self.size[0] || y > self.size[1] {
            return 0;
        }
        v.get((y * self.width + x) as usize).copied().unwrap_or(0)
    }
}

/// The classic wall tile of a DS1 wall cell `raw` (orientation `kind`): present when the low byte is set; types
/// 10/11 with a main index >= 8 are not room tiles (SOURCE: classic RoomTile `ProcessTile`).
fn wall_present(raw: u32, kind: u32) -> bool {
    raw & 0xff != 0 && !((kind == 10 || kind == 11) && (raw >> 20 & 0x3f) >= 8)
}

/// Classic `DRLGLOGIC_SetGridWallFlags` filter for wall layer `layer`: layer-0 flags `(nFlags & 0x1c000) == 0x4000`,
/// not a roof (0xf), not tile flag 0x800 (DS1 bit 29).
fn region_wall(raw: u32, kind: u32, layer: u32) -> bool {
    let layer_bits = (raw | layer << 18) >> 18 & 3;
    wall_present(raw, kind) && kind != 0xd && layer_bits == 0 && kind != 0xf && raw & 0x2000_0000 == 0
}

impl Wall2Regions {
    /// Build from piece `index` of the generator layout (the same placements as [`super::collision::piece_collision`]).
    pub fn build(layout: &Value, index: i64, tables: &CollisionTables, reader: &mut CollisionReader) -> Result<Self> {
        let joined = super::assembly::join_piece(layout, index);
        let empty = Vec::new();
        let mut presets = Vec::new();
        for p in joined["tiles"].as_array().unwrap_or(&empty) {
            let (Some(def), Some(fi)) = (p["def"].as_i64(), p["fileIndex"].as_i64()) else { continue };
            let Some(origin) = super::layout::layout_tile_origin(p) else { continue };
            let Some(path) = tables.preset_ds1(def, fi) else { continue };
            let info = reader.ds1(&path)?;
            let size = [info.width - 1, info.height - 1];
            let mut walls = Vec::new();
            for (kind, idx, values) in &info.layers {
                if *kind == LayerKind::Wall && idx % 2 == 0 {
                    let o = info.layers.iter().find(|l| l.0 == LayerKind::Wall && l.1 == idx + 1).map(|l| l.2.clone()).unwrap_or_default();
                    walls.push((values.clone(), o));
                }
            }
            let floor0 = info.layers.iter().find(|l| l.0 == LayerKind::Floor && l.1 == 0).map(|l| l.2.clone());
            // Classic `InitAllRoomsEx`: a maze room (a layout tile with its own `originTiles`) smaller than 13 tiles on
            // both axes is one room; other presets are cut into 8x8-tile rooms (`BuildArea`).
            let single_room = p.get("originTiles").is_some() && p.get("sizeTiles").is_none() && size[0] < 13 && size[1] < 13;
            presets.push(Preset { origin, size, width: info.width, logical: tables.preset_logicals(def), single_room, walls, floor0 });
        }
        Ok(Self::from_presets(&presets))
    }

    fn from_presets(presets: &[Preset]) -> Self {
        let mut out = Self { parent: vec![0, OUTSIDE], presets: presets.len(), ..Self::default() };
        // Region wall orientations of every placed preset tile, including the closing east/south perimeter
        // row/column (`0..=size`) that DS1 presets store on their outer edge (e.g. Andy3.ds1 x=22, y=31).
        // Keeping the orientation lets cross-preset shared border cells flood-fill with the neighbour's true
        // wall orientation instead of falling back to 0 (unclaimed).
        let mut region_walls: HashMap<[i64; 2], u32> = HashMap::new();
        for p in presets {
            for (layer, (w, o)) in p.walls.iter().enumerate() {
                for y in 0..=p.size[1] {
                    for x in 0..=p.size[0] {
                        let (raw, kind) = (p.cell(w, x, y), p.cell(o, x, y) & 0xff);
                        if region_wall(raw, kind, layer as u32) {
                            let key = [p.origin[0] + x, p.origin[1] + y];
                            let valid = ORIENT_CLASS.get(kind as usize).copied().unwrap_or(-1) >= 0;
                            region_walls
                                .entry(key)
                                .and_modify(|prev| {
                                    if valid && ORIENT_CLASS.get(*prev as usize).copied().unwrap_or(-1) < 0 {
                                        *prev = kind;
                                    }
                                })
                                .or_insert(kind);
                        }
                    }
                }
            }
        }
        // Rooms and their regions.
        let mut tile_room: Vec<(usize, [i64; 2], [i64; 2])> = Vec::new(); // (preset, room origin local, room size)
        for (pi, p) in presets.iter().enumerate() {
            if p.single_room {
                tile_room.push((pi, [0, 0], p.size));
                continue;
            }
            let mut y = 0;
            while y < p.size[1] {
                let mut x = 0;
                while x < p.size[0] {
                    tile_room.push((pi, [x, y], [(p.size[0] - x).min(8), (p.size[1] - y).min(8)]));
                    x += 8;
                }
                y += 8;
            }
        }
        let mut next = OUTSIDE + 1;
        let mut room_of_preset_room: Vec<Option<usize>> = Vec::new();
        for &(pi, lo, sz) in &tile_room {
            let p = &presets[pi];
            if !p.logical {
                room_of_preset_room.push(None);
                continue;
            }
            out.logical_presets += 1;
            let origin = [p.origin[0] + lo[0], p.origin[1] + lo[1]];
            let (gw, gh) = (sz[0] + 1, sz[1] + 1);
            let wall: Vec<bool> = (0..gh).flat_map(|y| (0..gw).map(move |x| (x, y))).map(|(x, y)| region_walls.contains_key(&[origin[0] + x, origin[1] + y])).collect();
            let orient: Vec<u32> = (0..gh)
                .flat_map(|y| (0..gw).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let own = p.walls.first().map_or(0, |(_, o)| p.cell(o, lo[0] + x, lo[1] + y) & 0xff);
                    if own != 0 {
                        own
                    } else {
                        region_walls.get(&[origin[0] + x, origin[1] + y]).copied().unwrap_or(0)
                    }
                })
                .collect();
            let floor: Vec<u32> = (0..gh).flat_map(|y| (0..gw).map(move |x| (x, y))).map(|(x, y)| p.floor0.as_ref().map_or(0, |f| p.cell(f, lo[0] + x, lo[1] + y))).collect();
            let mut coord = vec![0u32; (gw * gh) as usize];
            // `DRLGLOGIC_PopulateGridCoordIndices`.
            for y in 0..gh {
                for x in 0..gw {
                    if coord[(y * gw + x) as usize] & CLAIMED != 0 {
                        continue;
                    }
                    let id = next;
                    next += 1;
                    out.parent.push(id);
                    let f = floor[(y * gw + x) as usize];
                    let node = (f & 0x1e0_ff00) == 0x1e0_0000 || f & 0x8000_0000 != 0;
                    let flags = (id & 0xfff_ffff) | CLAIMED | if node { NODE } else { 0 };
                    flood_fill(&mut coord, &wall, &orient, gw, gh, flags, x, y, -1);
                }
            }
            room_of_preset_room.push(Some(out.rooms.len()));
            out.rooms.push(Room { origin, size: sz, coord: coord.iter().map(|c| c & !CLAIMED).collect() });
        }
        // `DRLGLOGIC_LinkBorderCoordLists`: the border points of each room shared with a touching room join their
        // regions when both have the same node flag. A border point outside every logical room joins the shared
        // region of the non-logical rooms (classic: their single entry, node 0) when a placed non-logical preset
        // covers it.
        let non_logical = |x: i64, y: i64| presets.iter().any(|p| !p.logical && x >= p.origin[0] && y >= p.origin[1] && x <= p.origin[0] + p.size[0] && y <= p.origin[1] + p.size[1]);
        let n = out.rooms.len();
        for a in 0..n {
            let (ao, asz) = (out.rooms[a].origin, out.rooms[a].size);
            let mut border = Vec::new();
            for x in ao[0]..=ao[0] + asz[0] {
                border.push([x, ao[1]]);
                border.push([x, ao[1] + asz[1]]);
            }
            for y in ao[1]..=ao[1] + asz[1] {
                border.push([ao[0], y]);
                border.push([ao[0] + asz[0], y]);
            }
            for pt in border {
                let va = out.rooms[a].at(pt[0], pt[1]).unwrap_or(0);
                let mut linked = false;
                for b in 0..n {
                    if b == a {
                        continue;
                    }
                    if let Some(vb) = out.rooms[b].at(pt[0], pt[1]) {
                        linked = true;
                        if va & 0xfff_ffff != 0 && vb & 0xfff_ffff != 0 && (va & NODE) == (vb & NODE) {
                            out.union(va & 0xfff_ffff, vb & 0xfff_ffff);
                        }
                    }
                }
                if !linked && va & NODE == 0 && va & 0xfff_ffff != 0 && non_logical(pt[0], pt[1]) {
                    out.union(va & 0xfff_ffff, OUTSIDE);
                }
            }
        }
        // Every room wall tile: type, flag 4, region (`DRLGLOGIC_FillTileGridFlags`).
        // Visit the preset's outer east/south border (`x == p.size[0]`, `y == p.size[1]`) once on its terminal rooms.
        for (ri, &(pi, lo, sz)) in tile_room.iter().enumerate() {
            let p = &presets[pi];
            let room = room_of_preset_room[ri].map(|r| &out.rooms[r]);
            let x_end = lo[0] + sz[0] + i64::from(lo[0] + sz[0] == p.size[0]);
            let y_end = lo[1] + sz[1] + i64::from(lo[1] + sz[1] == p.size[1]);
            for (w, o) in &p.walls {
                for y in lo[1]..y_end {
                    for x in lo[0]..x_end {
                        let (raw, kind) = (p.cell(w, x, y), p.cell(o, x, y) & 0xff);
                        if !wall_present(raw, kind) {
                            continue;
                        }
                        let at = [p.origin[0] + x, p.origin[1] + y];
                        let occluder = room.filter(|_| raw & 8 == 0).and_then(|r| {
                            let v = r.at(at[0], at[1])? & 0xfff_ffff;
                            let rect = region_rect(r, at)?;
                            Some((v, rect[0], rect[1]))
                        });
                        let list = out.tiles.entry(at).or_default();
                        let tile = WallTile { kind: kind as u8, occluder };
                        if !list.contains(&tile) {
                            list.push(tile);
                        }
                        // A type-3 wall also makes its type-4 partner tile (classic `ProcessTile`).
                        if kind == 3 {
                            let partner = WallTile { kind: 4, occluder };
                            if !list.contains(&partner) {
                                list.push(partner);
                            }
                        }
                    }
                }
            }
        }
        // Resolve every stored region to its root.
        let roots: Vec<u32> = (0..out.parent.len() as u32).map(|i| out.find(i)).collect();
        for list in out.tiles.values_mut() {
            for t in list {
                if let Some(o) = t.occluder.as_mut() {
                    o.0 = roots[o.0 as usize];
                }
            }
        }
        for r in &mut out.rooms {
            for c in &mut r.coord {
                let v = *c & 0xfff_ffff;
                *c = roots[v as usize] | (*c & NODE);
            }
        }
        out
    }

    fn find(&mut self, mut i: u32) -> u32 {
        while self.parent[i as usize] != i {
            let p = self.parent[i as usize];
            self.parent[i as usize] = self.parent[p as usize];
            i = p;
        }
        i
    }

    fn union(&mut self, a: u32, b: u32) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            // The lower index survives (OUTSIDE stays the shared region's root).
            let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
            self.parent[hi as usize] = lo;
        }
    }

    /// The player's region (classic `GetGridIndex` of the room holding the player tile; non-logical rooms share one).
    /// Prefers a room holding `tile` in its half-open interior `[origin, origin + size)`, falling back to an
    /// inclusive terminal east/south perimeter cell when no interior owns `tile`. Unclaimed cells (`0`) map to
    /// [`OUTSIDE`] so they never masquerade as a distinct region from every real wall.
    pub fn player_region(&self, tile: [i64; 2]) -> u32 {
        let interior = self
            .rooms
            .iter()
            .filter(|r| tile[0] >= r.origin[0] && tile[1] >= r.origin[1] && tile[0] < r.origin[0] + r.size[0] && tile[1] < r.origin[1] + r.size[1])
            .filter_map(|r| r.at(tile[0], tile[1]).map(|v| v & 0xfff_ffff))
            .find(|&id| id != 0);
        if let Some(id) = interior {
            return id;
        }
        self.rooms
            .iter()
            .filter_map(|r| r.at(tile[0], tile[1]).map(|v| v & 0xfff_ffff))
            .find(|&id| id != 0)
            .unwrap_or(OUTSIDE)
    }

    /// Whether wall tile `t` at `at` occludes the player at tile `player` in region `region` (AddWallTile bit 0).
    pub fn occludes(t: &WallTile, at: [i64; 2], player: [i64; 2], region: u32, box_path: bool) -> bool {
        let Some((r, bx, by)) = t.occluder else { return false };
        if r == region {
            return false;
        }
        if box_path {
            return player[0] < bx || player[1] < by;
        }
        let x_wall = matches!(t.kind, 1 | 4 | 5 | 7 | 8 | 10 | 12);
        let y_wall = matches!(t.kind, 2 | 3 | 6 | 7 | 9 | 11 | 12);
        (x_wall && at[0] - 12 < player[0] && player[0] < at[0]) || (y_wall && at[1] - 12 < player[1] && player[1] < at[1])
    }

    /// Whether `at` lies inside the 20x20 Wall2 occlusion window around `player` (`player - 10 ..= player + 9`).
    pub fn in_window(at: [i64; 2], player: [i64; 2]) -> bool {
        let (dx, dy) = (at[0] - (player[0] - 10), at[1] - (player[1] - 10));
        (0..20).contains(&dx) && (0..20).contains(&dy)
    }

    /// Whether `at` lies inside the 20x20 Wall2 occlusion window of at least one subject tile.
    pub fn in_any_window(at: [i64; 2], subjects: &[[i64; 2]]) -> bool {
        subjects.iter().any(|&s| Self::in_window(at, s))
    }

    /// The retail 20x20 window cells around `player` (origin `player - 10`): `Some(true)` when a wall tile there
    /// occludes, `Some(false)` when wall tiles are there but none occludes, `None` without wall tiles or outside.
    pub fn cell(&self, at: [i64; 2], player: [i64; 2], region: u32) -> Option<bool> {
        if !Self::in_window(at, player) {
            return None;
        }
        let list = self.tiles.get(&at)?;
        let box_path = box_occluder_on();
        Some(list.iter().any(|t| Self::occludes(t, at, player, region, box_path)))
    }

    /// Evaluates whether a wall tile at `at` occludes any active subject (hero, nearby party member, or hovered
    /// monster) whose 20x20 window includes `at`. Returns `Some(true)` if any subject is occluded, `Some(false)`
    /// if wall tiles exist and at least one subject's window covers `at` without occlusion, or `None` if no wall
    /// tile exists or every subject is outside the 20x20 window.
    pub fn cell_for_subjects(&self, at: [i64; 2], subjects: &[([i64; 2], u32)]) -> Option<bool> {
        let list = self.tiles.get(&at)?;
        let box_path = box_occluder_on();
        let mut seen_in_window = false;
        for &(subject, region) in subjects {
            if !Self::in_window(at, subject) {
                continue;
            }
            seen_in_window = true;
            if list.iter().any(|t| Self::occludes(t, at, subject, region, box_path)) {
                return Some(true);
            }
        }
        seen_in_window.then_some(false)
    }

    pub fn wall_tiles(&self) -> usize {
        self.tiles.values().map(Vec::len).sum()
    }
    pub fn rooms(&self) -> usize {
        self.rooms.len()
    }
}

/// `DRLGLOGIC_BuildCoordRegions`: the top-left (world tile) of the maximal rectangle of equal region index that
/// holds `at`, scanning the room grid in row order as the classic builder does.
fn region_rect(r: &Room, at: [i64; 2]) -> Option<[i64; 2]> {
    let (gw, gh) = (r.size[0] + 1, r.size[1] + 1);
    let mut owner = vec![usize::MAX; (gw * gh) as usize];
    let mut rects: Vec<[i64; 2]> = Vec::new();
    let low = |x: i64, y: i64| r.coord[(y * gw + x) as usize] & 0xfff_ffff;
    for cy in 0..gh {
        for cx in 0..gw {
            if owner[(cy * gw + cx) as usize] != usize::MAX {
                continue;
            }
            let v = low(cx, cy);
            let mut x1 = cx;
            while x1 < gw && low(x1, cy) == v && owner[(cy * gw + x1) as usize] == usize::MAX {
                x1 += 1;
            }
            let mut y1 = cy;
            'rows: while y1 < gh {
                for sx in cx..x1 {
                    if low(sx, y1) != v || owner[(y1 * gw + sx) as usize] != usize::MAX {
                        break 'rows;
                    }
                }
                y1 += 1;
            }
            let id = rects.len();
            rects.push([cx + r.origin[0], cy + r.origin[1]]);
            for yy in cy..y1 {
                for xx in cx..x1 {
                    owner[(yy * gw + xx) as usize] = id;
                }
            }
        }
    }
    let (lx, ly) = (at[0] - r.origin[0], at[1] - r.origin[1]);
    (lx >= 0 && ly >= 0 && lx < gw && ly < gh).then(|| rects[owner[(ly * gw + lx) as usize]])
}

/// `DRLGGRID_FloodFillGridCoords` (D2R): bounds are inclusive (`0..=size`).
#[allow(clippy::too_many_arguments)]
fn flood_fill(coord: &mut [u32], wall: &[bool], orient: &[u32], gw: i64, gh: i64, flags: u32, mut x: i64, mut y: i64, mut dir: i32) {
    let inside = |x: i64, y: i64| x >= 0 && y >= 0 && x < gw && y < gh;
    if !inside(x, y) {
        return;
    }
    loop {
        let i = (y * gw + x) as usize;
        if coord[i] & CLAIMED != 0 {
            return;
        }
        if !wall[i] {
            coord[i] = flags;
            for (d, (dx, dy)) in [(1, 0), (0, 1), (-1, 0), (0, -1)].into_iter().enumerate() {
                flood_fill(coord, wall, orient, gw, gh, flags, x + dx, y + dy, d as i32);
            }
            return;
        }
        let o = orient[i] as usize;
        let class = ORIENT_CLASS.get(o).copied().unwrap_or(-1);
        if class < 0 {
            return;
        }
        let rule = FILL_RULE[(dir + 1 + 5 * class) as usize];
        if rule & 1 != 0 {
            coord[i] = flags;
        }
        if rule & 2 != 0 && dir != 2 {
            flood_fill(coord, wall, orient, gw, gh, flags, x + 1, y, 0);
        }
        if rule & 4 != 0 && dir != 3 {
            flood_fill(coord, wall, orient, gw, gh, flags, x, y + 1, 1);
        }
        if rule & 8 != 0 && dir != 0 {
            flood_fill(coord, wall, orient, gw, gh, flags, x - 1, y, 2);
        }
        if rule & 0x10 != 0 && dir != 1 {
            flood_fill(coord, wall, orient, gw, gh, flags, x, y - 1, 3);
        }
        if rule & 0x20 == 0 {
            return;
        }
        x += 1;
        y += 1;
        dir = -1;
        if !inside(x, y) {
            return;
        }
    }
}


/// fade test fixtures (also used by the renderer's CPU tests): synthetic presets, not game data.
#[doc(hidden)]
pub mod fixture {
    use super::*;

    /// A preset of `size` tiles: `walls` = (x, y, orientation) on layer 0 (wall raw 0x0000_0101 = present).
    pub(super) fn preset(size: [i64; 2], origin: [i64; 2], logical: bool, walls: &[(i64, i64, u32)]) -> Preset {
        let width = size[0] + 1;
        let n = (width * (size[1] + 1)) as usize;
        let (mut w, mut o) = (vec![0u32; n], vec![0u32; n]);
        for &(x, y, k) in walls {
            w[(y * width + x) as usize] = 0x101;
            o[(y * width + x) as usize] = k;
        }
        Preset { origin, size, width, logical, single_room: true, walls: vec![(w, o)], floor0: None }
    }

    /// A closed 4x4 chamber inside an 8x8 room: left walls (1) on x = 2, right walls (2) on y = 2, corners.
    pub(super) fn chamber() -> Vec<(i64, i64, u32)> {
        let mut v = vec![(2, 2, 3)];
        for y in 3..6 {
            v.push((2, y, 1));
        }
        for x in 3..6 {
            v.push((x, 2, 2));
        }
        // The far sides: left walls on x = 6 and right walls on y = 6 close the chamber (classic walls lie on
        // the west / north edge of their cell).
        for y in 2..6 {
            v.push((6, y, 1));
        }
        for x in 2..6 {
            v.push((x, 6, 2));
        }
        v
    }


    /// One logical 8x8 preset at `origin` holding [`chamber`] (a closed 4x4 chamber at origin + 2 .. + 6).
    pub fn chamber_regions(origin: [i64; 2]) -> Wall2Regions {
        Wall2Regions::from_presets(&[preset([8, 8], origin, true, &chamber())])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::fixture::{chamber, preset};

    #[test]
    fn transparent_wall_alpha_is_read_from_the_settings_json() {
        // Shape of the installed translation_settings.json tail (synthetic bytes, with a BOM).
        let mut b = vec![0xef, 0xbb, 0xbf];
        b.extend_from_slice(br#"{"graphicsTransitionSeconds": 0.45, "transparentWallAlpha": 0.5, "metaHitsound": "x"}"#);
        assert_eq!(wall_alpha_in(&b), Some(0.5));
        assert_eq!(wall_alpha_in(br#"{"other": 1}"#), None);
    }

    #[test]
    fn rule_table_is_the_d2r_table() {
        // D2R: 0x17 then the public reconstruction's 25 entries.
        assert_eq!(FILL_RULE[0], 0x17);
        assert_eq!(&FILL_RULE[1..10], &[0, 5, 0x15, 0x11, 0xf, 3, 0, 9, 7]);
        assert_eq!(FILL_RULE[25], 0);
    }

    #[test]
    fn chamber_has_its_own_region_and_its_front_wall_fades_only_from_inside() {
        let r = Wall2Regions::from_presets(&[preset([8, 8], [100, 200], true, &chamber())]);
        let inside = [104, 204];
        let outside_south = [104, 207];
        let (ri, ro) = (r.player_region(inside), r.player_region(outside_south));
        assert_ne!(ri, ro, "the chamber is its own region");
        // The south wall (right walls on y = 6, the chamber's north edge of row 6) seen from inside: player.y < 206.
        let south = [104, 206];
        assert_eq!(r.cell(south, inside, ri), Some(true), "inside the chamber its south wall fades");
        // From outside south of the chamber, in front of it: the same wall does not fade.
        assert_eq!(r.cell(south, outside_south, ro), Some(false), "standing in front of a wall keeps it opaque");
        // An empty tile is untouched.
        assert_eq!(r.cell([101, 201], inside, ri), None);
    }

    #[test]
    fn non_logical_presets_never_occlude() {
        let r = Wall2Regions::from_presets(&[preset([8, 8], [0, 0], false, &chamber())]);
        assert_eq!(r.rooms(), 0);
        let p = [4, 4];
        assert_eq!(r.player_region(p), OUTSIDE);
        assert_eq!(r.cell([4, 6], p, OUTSIDE), Some(false));
    }

    #[test]
    fn flag4_tiles_never_occlude() {
        let mut p = preset([8, 8], [0, 0], true, &chamber());
        let i = (6 * p.width + 4) as usize;
        p.walls[0].0[i] |= 8;
        let r = Wall2Regions::from_presets(&[p]);
        let inside = [4, 4];
        assert_eq!(r.cell([4, 6], inside, r.player_region(inside)), Some(false));
    }

    #[test]
    fn window_is_player_minus_ten_to_plus_nine() {
        let r = Wall2Regions::from_presets(&[preset([8, 8], [0, 0], true, &chamber())]);
        assert!(r.cell([4, 6], [14, 16], 99).is_some());
        assert!(r.cell([4, 6], [15, 16], 99).is_none(), "x = player - 11 is outside the window");
        assert!(r.cell([4, 6], [-5, 6], 99).is_some(), "x = player + 9 is inside the window");
        assert!(r.cell([4, 6], [-6, 6], 99).is_none(), "x = player + 10 is outside the window");
    }

    #[test]
    fn preset_perimeter_walls_separate_entry_stairs_from_adjacent_chamber() {
        // Multi-room preset matching Andy3.ds1 geometry: outer walls on the terminal east (x=14) and south (y=9)
        // edges, north wall on y=2 with up-stairs (kind 11) in the entry hall (x=8..14), and a dividing wall
        // on x=8 (with doorway kind 8) separating the middle chamber (x=2..8) from the entry hall (x=8..14).
        let mut walls = vec![(2, 2, 3), (8, 2, 3), (14, 2, 5), (2, 9, 6), (8, 9, 6), (14, 9, 7)];
        for x in 3..8 {
            walls.push((x, 2, 2));
            walls.push((x, 9, 2));
        }
        for x in 9..14 {
            walls.push((x, 2, if x == 11 || x == 12 { 11 } else { 2 }));
            walls.push((x, 9, 2));
        }
        for y in 3..9 {
            walls.push((2, y, 1));
            walls.push((8, y, if y == 5 || y == 6 { 8 } else { 1 }));
            walls.push((14, y, 1));
        }
        let mut p = preset([14, 9], [0, 0], true, &walls);
        p.single_room = false; // Cut into 8x8 rooms along x=8, just like Andy3.ds1.
        let r = Wall2Regions::from_presets(&[p]);

        let entry = [11, 5];
        let chamber = [5, 5];
        let (re, rc) = (r.player_region(entry), r.player_region(chamber));
        assert_ne!(re, rc, "entry hall and adjacent chamber must have distinct regions");

        // Standing in front of the entry stairs: stairs and dividing wall stay opaque; outer south/east walls fade.
        assert_eq!(r.cell([11, 2], entry, re), Some(false), "entry stairs stay opaque from inside the entry hall");
        assert_eq!(r.cell([8, 5], entry, re), Some(false), "dividing wall stays opaque from the entry hall");
        assert_eq!(r.cell([11, 9], entry, re), Some(true), "outer south perimeter wall fades from inside the entry hall");
        assert_eq!(r.cell([14, 5], entry, re), Some(true), "outer east perimeter wall fades from inside the entry hall");

        // Stepping into the adjacent chamber: the dividing wall fades as a whole wall while the stairs stay opaque.
        assert_eq!(r.cell([8, 5], chamber, rc), Some(true), "dividing doorway wall fades from inside the chamber");
        assert_eq!(r.cell([8, 3], chamber, rc), Some(true), "dividing solid wall fades together with the doorway");
        assert_eq!(r.cell([11, 2], chamber, rc), Some(false), "entry stairs stay opaque from the chamber");
    }

    #[test]
    fn cross_preset_border_wall_uses_neighbour_orientation_and_perimeter_lookup() {
        // West logical preset at [0, 0] (8x8) with open east edge; east logical preset at [8, 0] (8x8)
        // supplies the dividing left wall (kind 1) along x = 8 and an east closing wall at x = 16.
        let mut west_walls = vec![(0, 0, 3)];
        for x in 1..8 {
            west_walls.push((x, 0, 2));
            west_walls.push((x, 8, 2));
        }
        for y in 1..8 {
            west_walls.push((0, y, 1));
        }
        let mut east_walls = vec![(0, 0, 3), (8, 0, 5), (0, 8, 6), (8, 8, 7)];
        for x in 1..8 {
            east_walls.push((x, 0, 2));
            east_walls.push((x, 8, 2));
        }
        for y in 1..8 {
            east_walls.push((0, y, 1));
            east_walls.push((8, y, 1));
        }
        let r = Wall2Regions::from_presets(&[
            preset([8, 8], [0, 0], true, &west_walls),
            preset([8, 8], [8, 0], true, &east_walls),
        ]);
        let west_inside = [4, 4];
        let east_inside = [12, 4];
        let (rw, re) = (r.player_region(west_inside), r.player_region(east_inside));
        assert_ne!(rw, 0);
        assert_ne!(re, 0);
        assert_ne!(rw, re, "shared preset border wall separates west and east rooms");
        assert_eq!(r.cell([8, 4], west_inside, rw), Some(true), "dividing border wall cuts away from west room");
        assert_eq!(r.cell([8, 4], east_inside, re), Some(false), "dividing border wall stays opaque from east room");
        // Terminal east perimeter tile x = 16 resolves to a valid non-zero room region instead of 0.
        let perim_region = r.player_region([16, 4]);
        assert_ne!(perim_region, 0);
    }

    #[test]
    fn multi_subject_cutaway_reveals_hovered_target_behind_wall_and_restores_when_cleared() {
        let r = Wall2Regions::from_presets(&[preset([8, 8], [100, 200], true, &chamber())]);
        let hero_outside = [104, 208];
        let monster_inside = [104, 204];
        let rh = r.player_region(hero_outside);
        let rm = r.player_region(monster_inside);
        let south_wall = [104, 206];
        // Hero standing outside in front of south wall: wall stays opaque.
        assert_eq!(r.cell_for_subjects(south_wall, &[(hero_outside, rh)]), Some(false));
        // Hovered monster / party member behind the south wall inside the chamber: south wall cuts away.
        assert_eq!(
            r.cell_for_subjects(south_wall, &[(hero_outside, rh), (monster_inside, rm)]),
            Some(true),
            "south wall cuts away to keep target silhouette readable"
        );
        // Once hover clears or target leaves the chamber, wall immediately evaluates opaque again.
        assert_eq!(r.cell_for_subjects(south_wall, &[(hero_outside, rh)]), Some(false));
    }
}
