//! Map placement plan: the only input of the automatic tile loader.
//!
//! A [`MapPlan`] says which original pieces lie where in one outdoor level. The loader
//! (`generation::window_producer` with `PieceProvider::Plan`) reads everything else from
//! the game files: the piece's DS1 floors and walls, its HD preset JSON (scenery, biome,
//! terrain stamps), models, textures and collision. Nothing here names a renderer type.
//!
//! A single test tile is a plan with one [`PiecePlacement`]. A full outdoor level (lane
//! coldplains) is a plan with every preset piece plus the generator's wilderness
//! rooms in [`WildRooms`] (carried verbatim from the original level generator).
//!
//! Units: a *cell* is one 8x8-tile room (80 HD units); tile = 10 HD units, subtile = 2.
//! Cell coordinates are level-local (cell (0,0) = the level's top-left room).
use crate::generation::layout::{Cell, InteriorRoom, PieceLayout, PresetRoom, Substitution, Tile, Unit};
use serde::{Deserialize, Serialize};

/// Tiles per cell edge (one room).
pub const CELL_TILES: i32 = 8;
/// HD units per cell edge.
pub const CELL_HD: i32 = 80;

/// One original preset piece (`lvlprest.txt` row + DS1 file) placed in a level.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PiecePlacement {
    /// `lvlprest.txt` `Def` (1..2047).
    pub def: u16,
    /// DS1 file index into the row's `File1..File6` (0-based).
    pub file: u8,
    /// Reserved, 0. (Original outdoor presets have no rotation or mirroring.)
    #[serde(default)]
    pub flags: u8,
    /// Origin cell (top-left room of the piece), level-local. When [`Self::origin_tiles`]
    /// is set it is that origin divided by 8 (floor) and only informative.
    pub cell: [i32; 2],
    /// Init seed (`R +0x04`) of every DRLG room of the piece, in creation order: row-major
    /// 8x8 rooms over `ceil(w/8) x ceil(h/8)` (`w x h` = [`Self::size_tiles`] or the record's
    /// SizeX/SizeY; the last row/column may be partial), or exactly one seed when
    /// [`Self::single_room`] is set. Original: one level-seed draw per room
    /// (drlg README step 5b: `Step(L.seed); R = Init(L.seed.low); Step(R)`).
    pub room_seeds: Vec<u32>,
    /// The instance's grid0 value the original passes to PresetRoomsCreate: warp-slot
    /// bit `0x10 << k` (room holds the exit to [`MapPlan::vis`] slot k), shrine
    /// `0x1000 << r`, waypoint `0x10000` / `0x20000`. 0 for a standalone test piece.
    #[serde(default)]
    pub room_flags: u32,
    /// Instance size in tiles when it is not the record's `lvlprest.txt` SizeX/SizeY: a
    /// preset level's instance (SizeX/SizeY 0) takes the level rect (drlg README step 4).
    /// Rooms are `ceil(w/8) x ceil(h/8)`; the last row/column may be partial. None = the
    /// record's size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_tiles: Option<[i32; 2]>,
    /// Level-local tile origin of the instance when it is not `cell * 8`: a maze room's
    /// instance lies at any tile offset (drlg README step 9a, e.g. 12x12 Jail rooms). Wins
    /// over `cell`. None = `cell * 8`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_tiles: Option<[i32; 2]>,
    /// One DRLG room over the whole instance instead of 8x8 rooms (drlg README step 5b:
    /// maze rooms of at most 12x12 tiles); `room_seeds` then holds exactly one seed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub single_room: bool,
    /// `levels.txt` Id of this piece when it differs from [`MapPlan::level`] (e.g. a town or
    /// preset level placed inside a joined multi-level outdoor plan).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_id: Option<u16>,
    /// `levels.txt` `LevelType` of this piece when it differs from [`MapPlan::level_type`]
    /// (selects the piece's DT1 file list via `lvltypes.txt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_type: Option<i32>,
}

impl PiecePlacement {
    /// Level-local tile origin: [`Self::origin_tiles`], else `cell * 8`.
    pub fn tile_origin(&self) -> [i32; 2] {
        self.origin_tiles.unwrap_or([self.cell[0] * CELL_TILES, self.cell[1] * CELL_TILES])
    }

    /// Instance size in tiles: [`Self::size_tiles`], else the record's.
    pub fn instance_size(&self, sizes: &dyn PieceSizes) -> Option<[i32; 2]> {
        self.size_tiles.or_else(|| sizes.size_tiles(self.def))
    }

    /// The DRLG rooms of the piece as level-local tile rects `[x, y, w, h]`, in the order of
    /// [`Self::room_seeds`].
    pub fn room_rects(&self, size: [i32; 2]) -> Vec<[i32; 4]> {
        let [ox, oy] = self.tile_origin();
        if self.single_room {
            return vec![[ox, oy, size[0], size[1]]];
        }
        let mut v = Vec::new();
        for y0 in (0..size[1]).step_by(CELL_TILES as usize) {
            for x0 in (0..size[0]).step_by(CELL_TILES as usize) {
                v.push([ox + x0, oy + y0, (size[0] - x0).min(CELL_TILES), (size[1] - y0).min(CELL_TILES)]);
            }
        }
        v
    }
}

/// Non-preset outdoor rooms of a generated level, as the original generator produced
/// them (wilderness floor/wall/tile-type grids, DRLGTILESUB substitutions, units).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WildRooms {
    pub cells: Vec<Cell>,
    pub rooms: Vec<InteriorRoom>,
    pub substitutions: Vec<Substitution>,
    pub units: Vec<Unit>,
    pub path_starts: Vec<Vec<[i32; 2]>>,
    /// grid0 flags of each out room, parallel to `rooms` (same bit meaning as
    /// [`PiecePlacement::room_flags`]); empty = all 0.
    #[serde(default)]
    pub room_flags: Vec<u32>,
}

/// A level point of a preset piece (`DRLG_PresetMapScan`, warps.md § D1 [C]): a DS1 wall
/// cell of orientation 10 or 11 with style (main index) 30..33, scanned only when the piece's
/// LvlPrest record has `Scan` set. The game appends it to the level's point list (`+0x2C`);
/// `LevelPointFind` reads the list for levels with `Levels.Position` set (the towns). The
/// town start is the type-0 point (hypothesis [I], see [`MapPlan::level_points`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanLevelPoint {
    /// Index into [`MapPlan::pieces`].
    pub piece: u32,
    /// `{30: sub, 31: sub + 5, 32: 10, 33: 11}[main]`.
    #[serde(rename = "type")]
    pub kind: i32,
    /// DS1 style (`packed >> 20 & 63`) and sequence (`packed >> 8 & 255`).
    pub main: u32,
    pub sub: u32,
    /// Tile in the piece's DS1.
    pub ds1_tile: [i32; 2],
    /// Plan-local tile: the piece's tile origin + `ds1_tile`.
    pub tile: [i32; 2],
    /// Plan-local HD centre of that tile: `tile * 10 + 5` (where inside the tile the game puts
    /// a unit is UNRESOLVED).
    pub hd: [i32; 2],
}

/// One record of a preset piece's DS1 object layer (DS1 `objects`): a preset monster or
/// object the game creates in that piece's room when the room is built. CPU generator data
/// (the DS1 records and the excel rows they name); the order is the DS1 order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetUnit {
    /// Index into [`MapPlan::pieces`].
    pub piece: u32,
    /// DS1 object type: 1 = monster (`id` is the act's MonPreset.txt place), 2 = object
    /// (`id` is an ObjPreset.txt index for DS1 v6+ ids below 150, else an objects record).
    #[serde(rename = "type")]
    pub unit_type: i32,
    pub id: i32,
    /// Subtile in the piece's DS1 (5 subtiles per tile).
    pub ds1_subtile: [i32; 2],
    /// Plan-local subtile: the piece's tile origin * 5 + `ds1_subtile`.
    pub subtile: [i32; 2],
    /// Plan-local HD position: `subtile * 2` (HD units; 1 tile = 10).
    pub hd: [i32; 2],
    /// Type 2: objects.txt record index (compiled order, the `Expansion` row is not a
    /// record). None for type 1, and for an ObjPreset index with no objects row (skipped).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub objects_record: Option<i32>,
    /// Type 2: objects.txt `Name`; type 1: the MonPreset.txt `Place` (a monster code or a
    /// SuperUniques/MonPlace name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Type 2: objects.txt `Class` (the ObjPreset.txt `ObjectClass` key).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
}

/// Everything the tile loader needs to know about one level.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapPlan {
    /// Act index (0 = Act I).
    pub act: u8,
    /// `levels.txt` Id (2 Blood Moor, 3 Cold Plains); 0 = standalone test piece.
    pub level: u16,
    /// Levels.txt `LevelType` of `level` (selects the out rooms' DT1 files and mask in the
    /// floor writer); absent = 2 (Act I wilderness).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_type: Option<i32>,
    /// Level seed (provenance; per-room seeds are explicit in the pieces).
    pub seed: u32,
    /// Map (game) seed the act layout came from (provenance).
    #[serde(default)]
    pub map_seed: Option<u32>,
    /// Difficulty 0..2 (provenance).
    #[serde(default)]
    pub difficulty: Option<u8>,
    /// Level rectangle origin in act tile coordinates (Act I link builder), used to
    /// stitch neighbouring levels. [0,0] for a standalone piece.
    #[serde(default)]
    pub origin_tiles: [i32; 2],
    /// Level rectangle in cells.
    pub size_cells: [i32; 2],
    /// Link slots after act link setup: slot k -> neighbour `levels.txt` Id (0 = none).
    /// Resolves the `0x10 << k` warp bits of the room flags.
    #[serde(default)]
    pub vis: [i32; 8],
    pub pieces: Vec<PiecePlacement>,
    /// Generator wilderness output; empty for a standalone piece.
    #[serde(default)]
    pub wild: WildRooms,
    /// The preset pieces' DS1 object layer (preset monsters and objects: torches, the
    /// bonfire, the stash, the waypoint, NPCs). Empty for plans without it. The tile loader
    /// ignores it; `validate` does not check it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preset_units: Vec<PresetUnit>,
    /// The preset pieces' level points in the game's append order (piece order, then wall
    /// layer, row, column). The Rogue Encampment (towns1.ds1) has three: types 0, 10 and 11.
    /// Empty for plans without it. The tile loader ignores it; `validate` does not check it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub level_points: Vec<PlanLevelPoint>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanError(pub String);
impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for PlanError {}

/// Piece size lookup in tiles (`lvlprest.txt` SizeX/SizeY), e.g. from `LayoutTables::prest`.
pub trait PieceSizes {
    fn size_tiles(&self, def: u16) -> Option<[i32; 2]>;
}
impl PieceSizes for crate::generation::layout::LayoutTables {
    fn size_tiles(&self, def: u16) -> Option<[i32; 2]> {
        self.prest(def as i32).ok().map(|p| [p.size_x, p.size_y])
    }
}

/// Room init seeds for one piece placed alone in a level with seed `level_seed`, rolled
/// in the original generator's order for a picked preset (`generate_piece`: the file
/// pick `limited(files)`, then `Seed::init_low(level.roll()).roll()` per room, row-major).
/// AUTHORED for standalone test pieces: an original level rolls other things before its
/// first preset, so these equal the original seeds only when the piece is the level's
/// first roll consumer. Full levels carry the generator's seeds instead.
pub fn standalone_room_seeds(level_seed: u32, files: i32, size_tiles: [i32; 2]) -> Vec<u32> {
    use crate::generation::seed::Seed;
    let mut level = Seed::init_low(level_seed);
    level.limited(files);
    let r = piece_rooms(size_tiles);
    (0..r[0] * r[1]).map(|_| Seed::init_low(level.roll() as u32).roll() as u32).collect()
}

/// A standalone one-piece plan from a `<def>[:<file>]` spec (e.g. `40:0`), sizes and
/// file counts from the original `lvlprest.txt` rows, room seeds from
/// [`standalone_room_seeds`].
pub fn standalone_plan(tables: &crate::generation::layout::LayoutTables, spec: &str, level_seed: u32) -> Result<MapPlan, PlanError> {
    let (def, file) = spec.split_once(':').unwrap_or((spec, "0"));
    let def: u16 = def.trim().parse().map_err(|_| PlanError(format!("piece spec {spec:?}: def must be a lvlprest Def number")))?;
    let file: u8 = file.trim().parse().map_err(|_| PlanError(format!("piece spec {spec:?}: file index 0..5")))?;
    let row = tables.prest(def as i32).map_err(|e| PlanError(format!("lvlprest def {def}: {e:?}")))?;
    if file as i32 >= row.files.max(1) {
        return Err(PlanError(format!("lvlprest def {def} has {} files, file index {file} requested", row.files)));
    }
    let size = [row.size_x, row.size_y];
    let mut plan = MapPlan::single(def, file, size, standalone_room_seeds(level_seed, row.files, size))?;
    plan.seed = level_seed;
    Ok(plan)
}

/// Rooms (cells) covered by a piece of `size` tiles.
pub fn piece_rooms(size: [i32; 2]) -> [i32; 2] {
    [(size[0] + CELL_TILES - 1) / CELL_TILES, (size[1] + CELL_TILES - 1) / CELL_TILES]
}

impl MapPlan {
    /// A standalone plan holding one piece at cell (0,0). `room_seeds` must cover every
    /// room of the piece (see [`PiecePlacement::room_seeds`]).
    pub fn single(def: u16, file: u8, size_tiles: [i32; 2], room_seeds: Vec<u32>) -> Result<Self, PlanError> {
        let rooms = piece_rooms(size_tiles);
        let plan = Self {
            act: 0,
            level: 0,
            level_type: None,
            seed: 0,
            map_seed: None,
            difficulty: None,
            origin_tiles: [0, 0],
            size_cells: rooms,
            vis: [0; 8],
            pieces: vec![PiecePlacement {
                def,
                file,
                flags: 0,
                cell: [0, 0],
                room_seeds,
                room_flags: 0,
                size_tiles: None,
                origin_tiles: None,
                single_room: false,
                level_id: None,
                level_type: None,
            }],
            wild: WildRooms::default(),
            preset_units: Vec::new(),
            level_points: Vec::new(),
        };
        Ok(plan)
    }

    /// Check seed counts, bounds and overlap of the pieces' tile rects against the piece sizes.
    pub fn validate(&self, sizes: &dyn PieceSizes) -> Result<(), PlanError> {
        if !self.wild.room_flags.is_empty() && self.wild.room_flags.len() != self.wild.rooms.len() {
            return Err(PlanError(format!("{} out-room flags for {} out rooms", self.wild.room_flags.len(), self.wild.rooms.len())));
        }
        let level = [self.size_cells[0] * CELL_TILES, self.size_cells[1] * CELL_TILES];
        let mut rects: Vec<[i32; 4]> = Vec::with_capacity(self.pieces.len());
        for (i, p) in self.pieces.iter().enumerate() {
            let size = p.instance_size(sizes).ok_or_else(|| PlanError(format!("piece {i}: lvlprest def {} unknown", p.def)))?;
            if p.single_room {
                if p.room_seeds.len() != 1 {
                    return Err(PlanError(format!("piece {i} (def {}): single room with {} room seeds", p.def, p.room_seeds.len())));
                }
            } else {
                let r = piece_rooms(size);
                if p.room_seeds.len() != (r[0] * r[1]) as usize {
                    return Err(PlanError(format!("piece {i} (def {}): {} room seeds for {}x{} rooms", p.def, p.room_seeds.len(), r[0], r[1])));
                }
            }
            let [x, y] = p.tile_origin();
            if x < 0 || y < 0 || x + size[0] > level[0] || y + size[1] > level[1] {
                return Err(PlanError(format!(
                    "piece {i} (def {}) at tile {:?} size {:?} leaves the {:?}-cell level",
                    p.def,
                    [x, y],
                    size,
                    self.size_cells
                )));
            }
            let rect = [x, y, size[0], size[1]];
            if let Some(j) = rects.iter().position(|q| rect[0] < q[0] + q[2] && q[0] < rect[0] + rect[2] && rect[1] < q[1] + q[3] && q[1] < rect[1] + rect[3]) {
                return Err(PlanError(format!("piece {i} (def {}) tile rect {rect:?} overlaps piece {j} {:?}", p.def, rects[j])));
            }
            rects.push(rect);
        }
        Ok(())
    }

    /// The generator layout the existing assembly/floor/stamp stages consume
    /// (`PieceLayout` with `presetRooms`).
    pub fn to_layout(&self, sizes: &dyn PieceSizes) -> Result<PieceLayout, PlanError> {
        self.validate(sizes)?;
        let mut tiles = Vec::with_capacity(self.pieces.len());
        let mut preset_rooms = Vec::new();
        for p in &self.pieces {
            // An instance at a non-cell tile origin or a single room carries its tile origin and
            // room rects; `cell` is then the floor cell. Cell-aligned pieces keep the old JSON.
            let size = p.instance_size(sizes).expect("validated");
            let o = p.tile_origin();
            let tiled = p.origin_tiles.is_some() || p.single_room;
            tiles.push(Tile {
                x: o[0].div_euclid(CELL_TILES),
                y: o[1].div_euclid(CELL_TILES),
                def: p.def as i32,
                file_index: p.file as i32,
                origin_tiles: p.origin_tiles,
                single_room: p.single_room,
                size_tiles: (!p.single_room && (size[0] > CELL_TILES || size[1] > CELL_TILES)).then_some(size),
                level_id: p.level_id,
                level_type: p.level_type,
            });
            for (r, &init_seed) in p.room_rects(size).iter().zip(&p.room_seeds) {
                preset_rooms.push(PresetRoom {
                    cell: [r[0].div_euclid(CELL_TILES), r[1].div_euclid(CELL_TILES)],
                    def: p.def as i32,
                    init_seed,
                    rect: tiled.then_some(*r),
                });
            }
        }
        Ok(PieceLayout {
            scope: format!("plan act{} level{}", self.act, self.level),
            seed: self.seed,
            grid_width: self.size_cells[0],
            grid_height: self.size_cells[1],
            river: false,
            tiles,
            path_starts: self.wild.path_starts.clone(),
            cells: self.wild.cells.clone(),
            interior_rooms: self.wild.rooms.clone(),
            preset_rooms: Some(preset_rooms),
            substitutions: self.wild.substitutions.clone(),
            units: self.wild.units.clone(),
            // Absent = 2, so Act I wilderness layouts (and their sha256) are unchanged.
            level_type: self.level_type.filter(|&t| t != 2),
            level_id: self.level_type.filter(|&t| t != 2).map(|_| self.level),
        })
    }

    /// The plan of a generator layout (requires its `presetRooms`). The layout carries no
    /// link data: `origin_tiles`, `vis`, provenance and room flags stay default.
    pub fn from_layout(layout: &PieceLayout, act: u8, level: u16, sizes: &dyn PieceSizes) -> Result<Self, PlanError> {
        let rooms = layout.preset_rooms.as_ref().ok_or_else(|| PlanError("layout lacks presetRooms".into()))?;
        let seed_at: std::collections::HashMap<[i32; 2], u32> = rooms.iter().map(|r| (r.cell, r.init_seed)).collect();
        let mut pieces = Vec::with_capacity(layout.tiles.len());
        let seed_at_tile: std::collections::HashMap<[i32; 2], u32> =
            rooms.iter().map(|r| (r.rect.map_or([r.cell[0] * CELL_TILES, r.cell[1] * CELL_TILES], |q| [q[0], q[1]]), r.init_seed)).collect();
        for t in &layout.tiles {
            let def = u16::try_from(t.def).map_err(|_| PlanError(format!("def {}", t.def)))?;
            let size = sizes.size_tiles(def).ok_or_else(|| PlanError(format!("lvlprest def {def} unknown")))?;
            let mut room_seeds = Vec::new();
            if t.origin_tiles.is_some() || t.single_room {
                let probe = PiecePlacement {
                    def,
                    file: 0,
                    flags: 0,
                    cell: [t.x, t.y],
                    room_seeds: Vec::new(),
                    room_flags: 0,
                    size_tiles: None,
                    origin_tiles: t.origin_tiles,
                    single_room: t.single_room,
                    level_id: None,
                    level_type: None,
                };
                for q in probe.room_rects(size) {
                    let c = [q[0], q[1]];
                    room_seeds.push(*seed_at_tile.get(&c).ok_or_else(|| PlanError(format!("no preset room seed at tile {c:?}")))?);
                }
            } else {
                let r = piece_rooms(size);
                for y in 0..r[1] {
                    for x in 0..r[0] {
                        let c = [t.x + x, t.y + y];
                        room_seeds.push(*seed_at.get(&c).ok_or_else(|| PlanError(format!("no preset room seed at {c:?}")))?);
                    }
                }
            }
            pieces.push(PiecePlacement {
                def,
                file: u8::try_from(t.file_index).map_err(|_| PlanError(format!("file {}", t.file_index)))?,
                flags: 0,
                cell: [t.x, t.y],
                room_seeds,
                room_flags: 0,
                size_tiles: None,
                origin_tiles: t.origin_tiles,
                single_room: t.single_room,
                level_id: t.level_id,
                level_type: t.level_type,
            });
        }
        Ok(Self {
            act,
            level,
            level_type: layout.level_type,
            seed: layout.seed,
            map_seed: None,
            difficulty: None,
            origin_tiles: [0, 0],
            size_cells: [layout.grid_width, layout.grid_height],
            vis: [0; 8],
            pieces,
            wild: WildRooms {
                cells: layout.cells.clone(),
                rooms: layout.interior_rooms.clone(),
                substitutions: layout.substitutions.clone(),
                units: layout.units.clone(),
                path_starts: layout.path_starts.clone(),
                room_flags: Vec::new(),
            },
            preset_units: Vec::new(),
            level_points: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Sizes;
    impl PieceSizes for Sizes {
        fn size_tiles(&self, def: u16) -> Option<[i32; 2]> {
            match def {
                5 => Some([8, 8]),
                40 => Some([16, 24]),
                _ => None,
            }
        }
    }

    #[test]
    fn single_piece_round_trip() {
        let plan = MapPlan::single(40, 1, [16, 24], vec![1, 2, 3, 4, 5, 6]).unwrap();
        assert_eq!(plan.size_cells, [2, 3]);
        let layout = plan.to_layout(&Sizes).unwrap();
        let rooms = layout.preset_rooms.as_ref().unwrap();
        assert_eq!(rooms.len(), 6);
        assert_eq!(rooms[1].cell, [1, 0]);
        assert_eq!(rooms[2].cell, [0, 1]);
        assert_eq!(rooms[5].init_seed, 6);
        let back = MapPlan::from_layout(&layout, 0, 0, &Sizes).unwrap();
        assert_eq!(back.pieces, plan.pieces);
        let json = serde_json::to_string(&plan).unwrap();
        assert_eq!(serde_json::from_str::<MapPlan>(&json).unwrap(), plan);
    }

    #[test]
    fn rejects_bad_seed_count_and_bounds() {
        let mut plan = MapPlan::single(5, 0, [8, 8], vec![]).unwrap();
        assert!(plan.validate(&Sizes).is_err());
        plan.pieces[0].room_seeds = vec![7];
        plan.validate(&Sizes).unwrap();
        plan.pieces[0].cell = [1, 0];
        assert!(plan.validate(&Sizes).is_err());
        plan.pieces[0].cell = [0, 0];
        plan.wild.room_flags = vec![0x10];
        assert!(plan.validate(&Sizes).is_err());
    }

    #[test]
    fn old_json_without_link_fields_loads() {
        let json = r#"{"act":0,"level":3,"seed":9,"sizeCells":[1,1],"pieces":[{"def":5,"file":0,"cell":[0,0],"roomSeeds":[7]}]}"#;
        let plan: MapPlan = serde_json::from_str(json).unwrap();
        assert_eq!(plan.origin_tiles, [0, 0]);
        assert_eq!(plan.vis, [0; 8]);
        assert_eq!(plan.map_seed, None);
        assert_eq!(plan.pieces[0].room_flags, 0);
        assert!(plan.wild.room_flags.is_empty());
        assert_eq!(plan.pieces[0].size_tiles, None);
        plan.validate(&Sizes).unwrap();
        // Byte-stable: a plan without size_tiles serializes without the key.
        let again: MapPlan = serde_json::from_str(&serde_json::to_string(&plan).unwrap()).unwrap();
        assert_eq!(again, plan);
        assert!(!serde_json::to_string(&plan).unwrap().contains("sizeTiles"));
        assert!(!serde_json::to_string(&plan).unwrap().contains("levelType"));
    }

    /// `levelType` reaches the generator layout only for a type other than 2 (absent = 2), so
    /// Act I wilderness layouts and their sha256 are unchanged; `from_layout` keeps it.
    #[test]
    fn level_type_reaches_the_layout_unless_it_is_2() {
        let json = r#"{"act":1,"level":43,"seed":9,"sizeCells":[1,1],"pieces":[{"def":5,"file":0,"cell":[0,0],"roomSeeds":[7]}]}"#;
        let mut plan: MapPlan = serde_json::from_str(json).unwrap();
        assert_eq!(plan.level_type, None);
        assert_eq!(plan.to_layout(&Sizes).unwrap().level_type, None);
        plan.level_type = Some(2);
        let l2 = plan.to_layout(&Sizes).unwrap();
        assert_eq!(l2.level_type, None);
        assert!(!serde_json::to_string(&l2).unwrap().contains("levelType"));
        plan.level_type = Some(16);
        let l16 = plan.to_layout(&Sizes).unwrap();
        assert_eq!(serde_json::to_value(&l16).unwrap()["levelType"], 16);
        assert_eq!(serde_json::to_value(&l16).unwrap()["levelId"], 43);
        assert_eq!(MapPlan::from_layout(&l16, 1, 43, &Sizes).unwrap().level_type, Some(16));
    }

    /// A preset level's instance (lvlprest SizeX/SizeY 0, as def 1 Act I town) takes the
    /// level rect: 64x18 -> 8x3 rooms, the last row 2 tiles tall.
    #[test]
    fn size_tiles_overrides_the_record_size_with_partial_rooms() {
        struct Zero;
        impl PieceSizes for Zero {
            fn size_tiles(&self, _: u16) -> Option<[i32; 2]> {
                Some([0, 0])
            }
        }
        let mut plan = MapPlan::single(165, 0, [64, 18], (0..24).collect()).unwrap();
        assert_eq!(plan.size_cells, [8, 3]);
        assert!(plan.validate(&Zero).is_err(), "record size 0x0 cannot hold 24 rooms");
        plan.pieces[0].size_tiles = Some([64, 18]);
        plan.validate(&Zero).unwrap();
        let rooms = plan.to_layout(&Zero).unwrap().preset_rooms.unwrap();
        assert_eq!(rooms.len(), 24);
        assert_eq!((rooms[8].cell, rooms[8].init_seed), ([0, 1], 8));
        assert_eq!(rooms[23].cell, [7, 2]);
        let json = serde_json::to_string(&plan).unwrap();
        assert!(json.contains(r#""sizeTiles":[64,18]"#));
        assert_eq!(serde_json::from_str::<MapPlan>(&json).unwrap(), plan);
        plan.pieces[0].size_tiles = Some([64, 26]);
        assert!(plan.validate(&Zero).is_err(), "4 rows leave the 3-row level");
    }

    /// A maze room's instance (drlg README step 9a): 12x12 at a non-cell tile origin, one
    /// DRLG room. Old plans keep their JSON (no new keys).
    #[test]
    fn single_room_at_a_tile_origin() {
        struct Jail;
        impl PieceSizes for Jail {
            fn size_tiles(&self, _: u16) -> Option<[i32; 2]> {
                Some([12, 12])
            }
        }
        let mut plan = MapPlan::single(5, 0, [8, 8], vec![7]).unwrap();
        // The piece keys (the plan's own `originTiles` is the level's act origin).
        let old = serde_json::to_string(&plan.pieces[0]).unwrap();
        assert!(!old.contains("originTiles") && !old.contains("singleRoom"), "{old}");
        plan.size_cells = [5, 5];
        let p = &mut plan.pieces[0];
        p.def = 206;
        p.origin_tiles = Some([12, 24]);
        p.cell = [1, 3];
        p.single_room = true;
        plan.validate(&Jail).unwrap();
        assert_eq!(plan.pieces[0].room_rects([12, 12]), vec![[12, 24, 12, 12]]);
        let piece = serde_json::to_string(&plan.pieces[0]).unwrap();
        assert!(piece.contains(r#""originTiles":[12,24]"#) && piece.contains(r#""singleRoom":true"#), "{piece}");
        let json = serde_json::to_string(&plan).unwrap();
        assert_eq!(serde_json::from_str::<MapPlan>(&json).unwrap(), plan);
        let layout = plan.to_layout(&Jail).unwrap();
        let rooms = layout.preset_rooms.clone().unwrap();
        assert_eq!((rooms.len(), rooms[0].cell, rooms[0].init_seed, rooms[0].rect), (1, [1, 3], 7, Some([12, 24, 12, 12])));
        assert_eq!((layout.tiles[0].x, layout.tiles[0].y, layout.tiles[0].origin_tiles, layout.tiles[0].single_room), (1, 3, Some([12, 24]), true));
        let v = serde_json::to_value(&layout).unwrap();
        assert_eq!(crate::generation::layout::layout_tile_origin(&v["tiles"][0]), Some([12, 24]));
        assert_eq!(crate::generation::layout::layout_preset_room_origin(&v["presetRooms"][0]), Some([12, 24]));
        assert_eq!(MapPlan::from_layout(&layout, 0, 0, &Jail).unwrap().pieces[0].single_room, true);
        // Exactly one seed for a single room.
        plan.pieces[0].room_seeds = vec![7, 8, 9, 10];
        assert!(plan.validate(&Jail).is_err());
        // Without single_room the 12x12 instance has 2x2 rooms, the last ones 4 tiles wide.
        plan.pieces[0].single_room = false;
        plan.validate(&Jail).unwrap();
        assert_eq!(plan.pieces[0].room_rects([12, 12])[3], [20, 32, 4, 4]);
        let layout = plan.to_layout(&Jail).unwrap();
        let back = MapPlan::from_layout(&layout, 0, 0, &Jail).unwrap();
        assert_eq!(back.pieces[0].room_seeds, vec![7, 8, 9, 10]);
        assert_eq!(back.pieces[0].origin_tiles, Some([12, 24]));
        // Bounds on the tile rect: 30 + 12 > 40.
        plan.pieces[0].origin_tiles = Some([30, 0]);
        assert!(plan.validate(&Jail).is_err());
    }

    #[test]
    fn overlapping_tile_rects_reject() {
        struct Jail;
        impl PieceSizes for Jail {
            fn size_tiles(&self, _: u16) -> Option<[i32; 2]> {
                Some([12, 12])
            }
        }
        let mut plan = MapPlan::single(206, 0, [12, 12], vec![1]).unwrap();
        plan.size_cells = [4, 4];
        plan.pieces[0].single_room = true;
        plan.pieces[0].origin_tiles = Some([0, 0]);
        let mut b = plan.pieces[0].clone();
        b.origin_tiles = Some([12, 0]);
        plan.pieces.push(b);
        plan.validate(&Jail).unwrap();
        plan.pieces[1].origin_tiles = Some([11, 4]);
        assert!(plan.validate(&Jail).is_err(), "touching is fine, one tile of overlap is not");
    }

    #[test]
    fn piece_level_fields_round_trip_and_omit_when_none() {
        let mut plan = MapPlan::single(5, 0, [8, 8], vec![7]).unwrap();
        let plain_piece = serde_json::to_string(&plan.pieces[0]).unwrap();
        assert!(!plain_piece.contains("levelId") && !plain_piece.contains("levelType"), "{plain_piece}");
        let plain_tile = serde_json::to_string(&plan.to_layout(&Sizes).unwrap().tiles[0]).unwrap();
        assert!(!plain_tile.contains("levelId") && !plain_tile.contains("levelType"), "{plain_tile}");

        plan.level = 41;
        plan.level_type = Some(16);
        plan.pieces[0].level_id = Some(40);
        plan.pieces[0].level_type = Some(12);
        let piece_json = serde_json::to_string(&plan.pieces[0]).unwrap();
        assert!(piece_json.contains(r#""levelId":40"#) && piece_json.contains(r#""levelType":12"#), "{piece_json}");
        let layout = plan.to_layout(&Sizes).unwrap();
        assert_eq!((layout.tiles[0].level_id, layout.tiles[0].level_type), (Some(40), Some(12)));
        let tile_val = serde_json::to_value(&layout.tiles[0]).unwrap();
        assert_eq!((&tile_val["levelId"], &tile_val["levelType"]), (&serde_json::json!(40), &serde_json::json!(12)));
        let back = MapPlan::from_layout(&layout, 1, 41, &Sizes).unwrap();
        assert_eq!((back.pieces[0].level_id, back.pieces[0].level_type), (Some(40), Some(12)));
    }
}
