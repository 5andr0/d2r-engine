//! Blood Moor outdoor piece layout: Rust port of
//! `artifacts/blood-moor-endless151/PieceGenerator151.cpp` (and its `PieceSeeds`
//! variant), value-equal to the reference executable's JSON for every seed.
//!
//! * [`LayoutTables::load`] reads every original input once from the extracted game tree
//!   (`lvlprest.txt`, `lvlsub.txt` and the lvlsub `.ds1` files) using the same field
//!   mapping as the generator scripts that produced the C++ literal tables
//!   (`prepare_layout02.py` lvlprest, `prepare_layout05.py` border lvlsub,
//!   `prepare_layout17.py` interior lvlsub). Nothing derived from game files is embedded.
//! * [`generate_piece`] runs the original level functions under the AUTHORED endless
//!   topology and returns either the layout or the abort the C++ executable takes.
//! * [`python_json_sha256`] reproduces `hashlib.sha256(json.dumps(v, sort_keys=True))`.
//!
//! The C++ `connections::assemble(seed)` and the companion connection helper are not
//! ported: under the authored topology every value they produce is overwritten
//! (`coord`, `bc.nWidth/nHeight`, `cold`, `town`) or discarded (`flags`, then
//! `o.dwFlags = 0`), and they contain no reachable throw/assert. Oracle equality over
//! successes and aborts is the evidence (see `tests/generation_layout.rs`).

use super::drlg_outdoor::{create_vertices, picked_file, Coord, Grid, Level, Op, Orth, G2_HAS_PICKED_FILE, G2_UNKB08_BLANK};
use super::drlg_tilesub::{
    generate_dirt_path, pick_sub_themes, apply_sub_themes, DrlgFile, OutdoorRoomCtx, PresetUnit, Recorder, Room, SubTable,
    SubstGroup,
};
use super::ds1::{u32_at, Ds1, LayerKind};
use super::excel::{field, int_field, ExcelTable};
use super::seed::Seed;
use d2r_assets::source::AssetSource;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Scope label printed by PieceGenerator.exe.
pub const SCOPE: &str = "Original outdoor functions with authored two-neighbor land topology; no native map-seed parity or river-cap claim";

/// How the C++ reference executable terminates for a seed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AbortKind {
    /// Uncaught `std::runtime_error` (`throw`, `FOG_DisplayWarning`) -> abort, 0xC0000409.
    Throw,
    /// Failed `assert`/`D2_ASSERT` (prints to stderr, then abort).
    Assert,
    /// One-past-end stack array write in `search_grid_path`, assumed fatal via the MSVC /GS
    /// cookie (0xC0000409). Hypothesis only: not reached by any oracle seed.
    StackCookie,
    /// C++ undefined behaviour the port does not emulate (none observed).
    Undefined,
    /// Original branch unreachable under the authored topology and therefore not ported.
    Unported,
}

/// Abort of the reference generator for one seed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{kind:?} in {site}: {detail}")]
pub struct GenerateError {
    pub kind: AbortKind,
    /// Original function name or descriptive helper name.
    pub site: &'static str,
    /// Exception message / assert expression / description.
    pub detail: &'static str,
}

impl GenerateError {
    pub(crate) fn throw(site: &'static str, detail: &'static str) -> Self {
        Self { kind: AbortKind::Throw, site, detail }
    }
    pub(crate) fn assert(site: &'static str, detail: &'static str) -> Self {
        Self { kind: AbortKind::Assert, site, detail }
    }
    pub(crate) fn stack_cookie(site: &'static str, detail: &'static str) -> Self {
        Self { kind: AbortKind::StackCookie, site, detail }
    }
    pub(crate) fn undefined(site: &'static str, detail: &'static str) -> Self {
        Self { kind: AbortKind::Undefined, site, detail }
    }
    pub(crate) fn unported(site: &'static str, detail: &'static str) -> Self {
        Self { kind: AbortKind::Unported, site, detail }
    }
}

/// Failure to load the original inputs.
#[derive(Clone, Debug, thiserror::Error)]
#[error("layout table load: {0}")]
pub struct LoadError(pub String);

/// `D2LvlPrestTxt { dwDef, dwFiles, nSizeX, nSizeY }`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LvlPrest {
    pub def: i32,
    pub files: i32,
    pub size_x: i32,
    pub size_y: i32,
}

/// Immutable original inputs of the generator, loaded once and shared (wrap in [`Arc`]).
#[derive(Clone, Debug)]
pub struct LayoutTables {
    prest: Vec<LvlPrest>,
    pub(crate) subtables: Vec<SubTable>,
    /// Original path -> SHA256 of every file read.
    pub sources: BTreeMap<String, String>,
}

const LVLPREST_PATH: &str = "data/global/excel/lvlprest.txt";
const LVLSUB_PATH: &str = "data/global/excel/lvlsub.txt";
const OBJPRESET_PATH: &str = "data/global/excel/objpreset.txt";
const OBJECTS_PATH: &str = "data/global/excel/objects.txt";

/// Act I DS1 object preset index -> objects.txt `*ID`, built from the installed D2R
/// `objpreset.txt` (Index, Act, ObjectClass) and `objects.txt` (Class, `*ID`).
/// UNPROVEN assumption: D2R resolves ObjectClass to the objects.txt row by
/// case-insensitive Class name (the table's own comments suggest a data-driven
/// lookup; not decoded from the executable). The classic random-treasure-chest
/// roll on the placeholder (D2MOO `nIndex == 581`, D2R row 585
/// PlaceRandomTreasureChest) is UNRESOLVED and not ported.
fn object_presets(objpreset: &ExcelTable, objects: &ExcelTable, act: i32) -> Result<std::collections::HashMap<i32, i32>, LoadError> {
    let mut by_class = std::collections::HashMap::new();
    for r in &objects.rows {
        let id = field(r, "*ID").trim();
        if id.is_empty() {
            continue; // `Expansion` separator row
        }
        let id: i32 = id.parse().map_err(|e| LoadError(format!("objects.txt *ID {id:?}: {e}")))?;
        by_class.insert(field(r, "Class").to_ascii_lowercase(), id);
    }
    let mut out = std::collections::HashMap::new();
    for r in &objpreset.rows {
        let (Ok(a), Ok(i)) = (int_field(r, "Act"), int_field(r, "Index")) else { continue };
        if a != act {
            continue;
        }
        if let Some(&id) = by_class.get(&field(r, "ObjectClass").to_ascii_lowercase()) {
            out.insert(i, id);
        }
    }
    Ok(out)
}

impl LayoutTables {
    /// Load `lvlprest.txt`, `lvlsub.txt`, `objpreset.txt`, `objects.txt` and the referenced lvlsub `.ds1` files.
    pub fn load(source: &mut dyn AssetSource) -> Result<Self, LoadError> {
        let mut sources = BTreeMap::new();
        let mut read = |path: &str| -> Result<Arc<[u8]>, LoadError> {
            let a = source.read(path).map_err(|e| LoadError(format!("{path}: {e:?}")))?;
            sources.insert(path.to_owned(), a.sha256_hex());
            Ok(a.shared_bytes())
        };
        // prepare_layout02.py: table[Def]={Def,Files|0,SizeX|0,SizeY|0} for digit Def<2048.
        let lvlprest = ExcelTable::parse(&read(LVLPREST_PATH)?).map_err(LoadError)?;
        let mut prest = vec![LvlPrest::default(); 2048];
        for row in &lvlprest.rows {
            let def = field(row, "Def");
            if def.is_empty() || !def.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let Ok(d) = def.parse::<i64>() else { continue };
            if d >= 2048 {
                continue;
            }
            let num = |name: &str| -> Result<i32, LoadError> {
                let v = field(row, name);
                if v.is_empty() { Ok(0) } else { v.trim().parse().map_err(|e| LoadError(format!("lvlprest {name}={v:?}: {e}"))) }
            };
            prest[d as usize] = LvlPrest { def: d as i32, files: num("Files")?, size_x: num("SizeX")?, size_y: num("SizeY")? };
        }

        let lvlsub = ExcelTable::parse(&read(LVLSUB_PATH)?).map_err(LoadError)?;
        let obj_presets = object_presets(
            &ExcelTable::parse(&read(OBJPRESET_PATH)?).map_err(LoadError)?,
            &ExcelTable::parse(&read(OBJECTS_PATH)?).map_err(LoadError)?,
            1,
        )?;
        let mut subtables = vec![SubTable::default(); 20];
        let ds1_path = |row: &std::collections::HashMap<String, String>| {
            format!("data/global/tiles/{}", field(row, "File").to_lowercase())
        };
        let int = |row: &std::collections::HashMap<String, String>, n: &str| int_field(row, n).map_err(LoadError);
        // prepare_layout05.py: the first four rows (border cliffs/middle/corner/border).
        for (i, row) in lvlsub.rows.iter().take(4).enumerate() {
            let path = ds1_path(row);
            let b = read(&path)?;
            let d = Ds1::parse(&b).map_err(|e| LoadError(format!("{path}: {e}")))?;
            let mut at = d.trailing_offset;
            let ng = u32_at(&b, at).ok_or_else(|| LoadError(format!("{path}: no group count")))?;
            at += 4;
            let mut groups = Vec::new();
            for _ in 0..ng {
                let mut a = [0i32; 5];
                for v in &mut a {
                    *v = u32_at(&b, at).ok_or_else(|| LoadError(format!("{path}: truncated group")))? as i32;
                    at += 4;
                }
                groups.push(SubstGroup { bbox: Coord { x: a[0], y: a[1], w: a[2], h: a[3] }, field_10: 0, field_14: a[4] });
            }
            let t = &mut subtables[i];
            t.dw_type = int(row, "Type")?;
            t.bord_type = int(row, "BordType")?;
            t.grid_size = int(row, "GridSize")?;
            t.file = Some(DrlgFile { groups, floor_layers: 1, wall_layers: 1, subst_method: 1, units: Vec::new() });
            let layer = |k: LayerKind| {
                d.layer(k, 0).ok_or_else(|| LoadError(format!("{path}: missing layer"))).map(|l| l.values.clone())
            };
            t.wall[0] = Grid { w: d.width, h: d.height, v: layer(LayerKind::Wall)? };
            t.floor = Grid { w: d.width, h: d.height, v: layer(LayerKind::Floor)? };
        }
        // prepare_layout17.py: rows of Type 4, 5, 6 -> subtables[4..]. dwBordType and
        // dwGridSize are left 0 exactly as in the generated C++.
        let selected = lvlsub.rows.iter().filter(|r| matches!(field(r, "Type"), "4" | "5" | "6"));
        for (k, row) in selected.enumerate() {
            let i = 4 + k;
            if i >= subtables.len() {
                return Err(LoadError("more than 16 interior lvlsub rows".into()));
            }
            let path = ds1_path(row);
            let b = read(&path)?;
            let d = Ds1::parse(&b).map_err(|e| LoadError(format!("{path}: {e}")))?;
            let mut at = d.trailing_offset + if d.version >= 18 { 4 } else { 0 };
            let declared = u32_at(&b, at).ok_or_else(|| LoadError(format!("{path}: no group count")))?;
            at += 4;
            if !(0 < declared && declared < 1000) {
                return Err(LoadError(format!("{path}: group count {declared}")));
            }
            // Original D2R parser bounds declared groups by complete records.
            let n = if d.version >= 13 { 5 } else { 4 };
            let stride = n * 4;
            let ng = (declared as usize).min(b.len().saturating_sub(at) / stride);
            let mut groups = Vec::new();
            for _ in 0..ng {
                let mut a = [0i32; 5];
                for v in a.iter_mut().take(n) {
                    *v = u32_at(&b, at).expect("bounded") as i32;
                    at += 4;
                }
                groups.push(SubstGroup { bbox: Coord { x: a[0], y: a[1], w: a[2], h: a[3] }, field_10: 0, field_14: a[4] });
            }
            let nw = d.layers.iter().filter(|l| l.kind == LayerKind::Wall).count() / 2;
            let nf = d.layers.iter().filter(|l| l.kind == LayerKind::Floor).count();
            let mut units = Vec::new();
            for ob in &d.objects {
                if ob.kind != 2 {
                    return Err(LoadError(format!("{path}: monster preset mapping is not supported")));
                }
                let id = *obj_presets
                    .get(&(ob.id as i32))
                    .ok_or_else(|| LoadError(format!("{path}: object preset id {} absent from objpreset.txt act 1", ob.id)))?;
                // C++ prepends each unit to pPresetUnit: iteration is reverse file order.
                units.insert(0, PresetUnit { x: ob.x as i32, y: ob.y as i32, unit_type: 2, index: id, mode: 0 });
            }
            let t = &mut subtables[i];
            t.dw_type = int(row, "Type")?;
            t.check_all = int(row, "CheckAll")?;
            t.dt1_mask = int(row, "Dt1Mask")? as u32;
            t.source = path.clone();
            t.file = Some(DrlgFile {
                groups,
                floor_layers: nf as i32,
                wall_layers: nw as i32,
                subst_method: d.tag as i32,
                units,
            });
            for j in 0..5 {
                t.prob[j] = int(row, &format!("Prob{j}"))?;
                t.trials[j] = int(row, &format!("Trials{j}"))?;
                t.max[j] = int(row, &format!("Max{j}"))?;
            }
            for l in &d.layers {
                let mut g = Grid { w: d.width, h: d.height, v: l.values.clone() };
                match l.kind {
                    LayerKind::Tag => {}
                    LayerKind::Floor => {
                        if l.index == 0 {
                            t.floor = g;
                        }
                    }
                    LayerKind::Shadow => t.shadow = g,
                    LayerKind::Wall => {
                        let layer = l.index / 2;
                        if layer >= 4 {
                            return Err(LoadError(format!("{path}: more than 4 wall layers")));
                        }
                        if l.index % 2 == 0 {
                            if l.index >= 2 {
                                for v in &mut g.v {
                                    *v |= (layer as u32) << 18;
                                }
                            }
                            t.wall[layer] = g;
                        } else {
                            t.tile_type[layer] = g;
                        }
                    }
                }
            }
        }
        Ok(Self { prest, subtables, sources })
    }

    /// `DATATBLS_GetLvlPrestTxtRecord`.
    pub fn prest(&self, n: i32) -> Result<LvlPrest, GenerateError> {
        if !(n > 0 && n < 2048 && self.prest[n as usize].def > 0) {
            return Err(GenerateError::assert("DATATBLS_GetLvlPrestTxtRecord", "n>0&&n<2048&&table[n].dwDef>0"));
        }
        Ok(self.prest[n as usize])
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tile {
    /// Origin cell; the floor of [`Self::origin_tiles`] / 8 when that is set.
    pub x: i32,
    pub y: i32,
    pub def: i32,
    pub file_index: i32,
    /// Tile origin when it is not `(x, y) * 8` ([`crate::placement::PiecePlacement::origin_tiles`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_tiles: Option<[i32; 2]>,
    /// One DRLG room over the whole instance ([`crate::placement::PiecePlacement::single_room`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub single_room: bool,
    /// Instance size in tiles, written only for an instance of more than one DRLG room (the
    /// Rogue Encampment, 56x40): the scene assigns each of its models to the window of the
    /// room that holds it. None keeps the old JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_tiles: Option<[i32; 2]>,
    /// `levels.txt` Id of this preset when it differs from the layout's `levelId`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_id: Option<u16>,
    /// `levels.txt` `LevelType` of this preset when it differs from the layout's `levelType`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_type: Option<i32>,
}

/// Tile origin of a cell: `cell * 8` (the one place the cell grid turns into tiles).
pub fn cell_tile_origin(cell: [i64; 2]) -> [i64; 2] {
    [cell[0] * 8, cell[1] * 8]
}

/// Tile origin of a layout JSON `tiles[]` entry: `originTiles`, else `(x, y) * 8`. None when
/// a field is missing or not an integer.
pub fn layout_tile_origin(t: &serde_json::Value) -> Option<[i64; 2]> {
    match t.get("originTiles") {
        Some(o) => Some([o.get(0)?.as_i64()?, o.get(1)?.as_i64()?]),
        None => Some(cell_tile_origin([t.get("x")?.as_i64()?, t.get("y")?.as_i64()?])),
    }
}

/// Tile origin of a layout JSON `presetRooms[]` entry: `rect[0..2]`, else `cell * 8`.
pub fn layout_preset_room_origin(r: &serde_json::Value) -> Option<[i64; 2]> {
    match r.get("rect") {
        Some(o) => Some([o.get(0)?.as_i64()?, o.get(1)?.as_i64()?]),
        None => Some(cell_tile_origin([r.get("cell")?.get(0)?.as_i64()?, r.get("cell")?.get(1)?.as_i64()?])),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    pub x: i32,
    pub y: i32,
    pub picked: bool,
    pub blank: bool,
    pub grids: [u32; 4],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InteriorRoom {
    pub x: i32,
    pub y: i32,
    pub init_seed: u32,
    pub post_theme_seed: [u32; 2],
    pub theme_mask: i32,
    pub shrine_theme: u32,
    pub floor: Vec<u32>,
    pub wall: Vec<u32>,
    pub tile_type: Vec<u32>,
    /// The room seed after the out-room prepare (`OutRoomGrids::seed_after`), where the
    /// room's tile build (wall pass, then floor pass, PickTile) continues. Absent: no tile-build pick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tile_build_seed: Option<[u32; 2]>,
    /// The room's DT1 mask from room create (`RoomOut::dt1_mask`: the level type's mask OR the
    /// passing LvlSub records' `Dt1Mask`), which selects the room's DT1 list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dt1_mask: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Substitution {
    pub room: [i32; 2],
    pub tile: [i32; 2],
    pub group: i32,
    pub offset: i32,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unit {
    pub room: [i32; 2],
    pub subtile: [i32; 2],
    #[serde(rename = "type")]
    pub unit_type: i32,
    pub id: i32,
}

/// PieceSeeds `presetRooms` entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetRoom {
    /// The cell of the room's origin (floor of `rect` / 8 when `rect` is set).
    pub cell: [i32; 2],
    pub def: i32,
    pub init_seed: u32,
    /// The room's tile rect `[x, y, w, h]` when it is not the 8x8 cell (an instance at a
    /// non-cell tile origin, or a single room).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rect: Option<[i32; 4]>,
}

/// JSON document printed by PieceGenerator.exe (field names identical).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PieceLayout {
    pub scope: String,
    pub seed: u32,
    pub grid_width: i32,
    pub grid_height: i32,
    pub river: bool,
    pub tiles: Vec<Tile>,
    pub path_starts: Vec<Vec<[i32; 2]>>,
    pub cells: Vec<Cell>,
    pub interior_rooms: Vec<InteriorRoom>,
    /// Only with `with_preset_rooms` (PieceSeeds.exe output).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_rooms: Option<Vec<PresetRoom>>,
    pub substitutions: Vec<Substitution>,
    pub units: Vec<Unit>,
    /// Levels.txt `LevelType` of the plan's level (not a PieceGenerator field); absent = 2
    /// (Act I wilderness).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_type: Option<i32>,
    /// Levels.txt `Id` of the plan's level, written with `level_type` (the generated-room
    /// biome table special-cases level 117).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_id: Option<u16>,
}

impl PieceLayout {
    pub fn to_value(&self) -> serde_json::Value {
        serde_json::to_value(self).expect("layout serialises")
    }
    /// `sha256(json.dumps(layout, sort_keys=True))` as stored in land chunks.
    pub fn sha256(&self) -> String {
        python_json_sha256(&self.to_value())
    }
}

/// AUTHORED endless topology, not an original function:
/// the piece is a 64x64-tile region at (1024,1024) with two ordinary non-preset
/// neighbours, east (1088,1024) routed as level 3 and west (960,1024) routed as level 3
/// (`westLevel`), `o.dwFlags = 0` and high seed 666.
const AUTHORED_COORD: Coord = Coord { x: 1024, y: 1024, w: 64, h: 64 };
const AUTHORED_EAST: Coord = Coord { x: 1088, y: 1024, w: 64, h: 64 };
const AUTHORED_WEST: Coord = Coord { x: 960, y: 1024, w: 64, h: 64 };
const AUTHORED_NEIGHBOUR_LEVEL: i32 = 3;
const AUTHORED_HIGH_SEED: u32 = 666;

/// AUTHORED topology helper: the C++ `direction` lambda of main().
fn authored_direction(coord: Coord, b: Coord) -> Result<i32, GenerateError> {
    if b.x == coord.x + coord.w {
        Ok(2)
    } else if coord.x == b.x + b.w {
        Ok(0)
    } else if b.y == coord.y + coord.h {
        Ok(3)
    } else if coord.y == b.y + b.h {
        Ok(1)
    } else {
        Err(GenerateError::throw("main", "disconnected"))
    }
}

/// Generate one piece. `Err` exactly when PieceGenerator.exe aborts for `seed`.
/// `with_preset_rooms` adds the PieceSeeds `presetRooms` field.
pub fn generate_piece(tables: &LayoutTables, seed: u32, with_preset_rooms: bool) -> Result<PieceLayout, GenerateError> {
    let coord = AUTHORED_COORD;
    let ot = Orth {
        bbox: AUTHORED_WEST,
        dir: authored_direction(coord, AUTHORED_WEST)?,
        preset: false,
        level_id: AUTHORED_NEIGHBOUR_LEVEL,
        level_pos: (AUTHORED_WEST.x, AUTHORED_WEST.y),
        init: false,
    };
    let oc = Orth {
        bbox: AUTHORED_EAST,
        dir: authored_direction(coord, AUTHORED_EAST)?,
        preset: false,
        level_id: AUTHORED_NEIGHBOUR_LEVEL,
        level_pos: (AUTHORED_EAST.x, AUTHORED_EAST.y),
        init: false,
    };
    let room_data = vec![oc, ot];
    let (grid_w, grid_h) = (coord.w / 8, coord.h / 8);
    let (mut verts, mut head) = create_vertices(coord, 0, &room_data)?;
    // AUTHORED harness step: tile vertices -> grid cells.
    let mut v = head;
    loop {
        verts[v].x /= 8;
        verts[v].y /= 8;
        v = verts[v].next.expect("ring");
        if v == head {
            break;
        }
    }
    // Original GenerateLevel duplicate-coordinate merge block.
    loop {
        let n = verts[v].next.expect("ring");
        if verts[v].x == verts[n].x && verts[v].y == verts[n].y {
            if n == head {
                head = v;
            }
            verts[v].next = verts[n].next;
            verts[v].flags |= verts[n].flags;
            verts[v].dir = verts[n].dir;
        }
        v = verts[v].next.expect("ring");
        if v == head {
            break;
        }
    }
    let mut level = Level::new(
        tables,
        grid_w,
        grid_h,
        verts,
        head,
        room_data,
        Seed { low: seed, high: AUTHORED_HIGH_SEED },
        (coord.x, coord.y),
        AUTHORED_WEST,
    );
    level.init_act1_outdoor_level()?;
    let river = level.dw_flags & 16 != 0;

    let mut tiles = Vec::new();
    for y in 0..grid_h {
        for x in 0..grid_w {
            let def = level.grids[0].get(x, y)? as i32;
            if def != 0 {
                tiles.push(Tile { x, y, def, file_index: picked_file(level.grids[2].get(x, y)?), origin_tiles: None, single_room: false, size_tiles: None, level_id: None, level_type: None });
            }
        }
    }
    let mut path_starts = Vec::new();
    for i in 0..level.n_vertices {
        let start = *level
            .path_starts
            .get(i as usize)
            .ok_or(GenerateError::undefined("main", "pPathStarts index past [6]"))?;
        let mut list = Vec::new();
        let mut p = start;
        while let Some(k) = p {
            list.push([level.verts[k].x - level.pos_x, level.verts[k].y - level.pos_y]);
            p = level.verts[k].next;
        }
        path_starts.push(list);
    }
    let mut cells = Vec::new();
    for y in 0..grid_h {
        for x in 0..grid_w {
            let f = level.grids[2].get(x, y)?;
            cells.push(Cell {
                x,
                y,
                picked: f & G2_HAS_PICKED_FILE != 0,
                blank: f & G2_UNKB08_BLANK != 0,
                grids: [level.grids[0].get(x, y)?, level.grids[1].get(x, y)?, f, level.grids[3].get(x, y)?],
            });
        }
    }
    let mut interior_rooms = Vec::new();
    let mut preset_rooms = Vec::new();
    let mut rec = Recorder::default();
    for gy in 0..grid_h {
        for gx in 0..grid_w {
            let flags = level.grids[2].get(gx, gy)?;
            if flags & G2_HAS_PICKED_FILE != 0 {
                let id = level.grids[0].get(gx, gy)? as i32;
                if id != 0 {
                    let t = tables.prest(id)?;
                    level.seed.limited(t.files);
                    for y in (0..t.size_y).step_by(8) {
                        for x in (0..t.size_x).step_by(8) {
                            let mut r = Seed::init_low(level.seed.roll() as u32);
                            let s = r.roll() as u32;
                            preset_rooms.push(PresetRoom { cell: [gx + x / 8, gy + y / 8], def: id, init_seed: s, rect: None });
                        }
                    }
                }
                continue;
            }
            if flags & G2_UNKB08_BLANK != 0 {
                continue;
            }
            let g1 = level.grids[1].get(gx, gy)?;
            interior_rooms.push(process_room(&mut level, &mut rec, gx, gy, g1)?);
        }
    }
    Ok(PieceLayout {
        scope: SCOPE.to_owned(),
        seed,
        grid_width: grid_w,
        grid_height: grid_h,
        river,
        tiles,
        path_starts,
        cells,
        interior_rooms,
        preset_rooms: with_preset_rooms.then_some(preset_rooms),
        substitutions: rec.substitutions,
        units: rec.units,
        level_type: None,
        level_id: None,
    })
}

/// Harness `processRoom` (PieceGenerator.cpp; the Original2c2790 seed reset before
/// outdoor grid creation, DrlgRoomTile.cpp:1086, is retained).
fn process_room(level: &mut Level<'_>, rec: &mut Recorder, gx: i32, gy: i32, flags: u32) -> Result<InteriorRoom, GenerateError> {
    let tables: &LayoutTables = level.tables;
    let subtables = &tables.subtables;
    let (tx, ty) = (level.pos_x + gx * 8, level.pos_y + gy * 8);
    let mut room = Room {
        tile_x: tx,
        tile_y: ty,
        tile_w: 8,
        tile_h: 8,
        seed: Seed::init_low(level.seed.roll() as u32),
        dt1_mask: 0,
        floor: Grid::default(),
        dirt: Grid::default(),
        wall: Grid::default(),
        tile_type: Grid::default(),
    };
    let init_seed = room.seed.roll() as u32;
    let picked = pick_sub_themes(&mut room, subtables, 6, 0)?;
    room.seed = Seed::init_low(init_seed);
    room.floor = Grid::new(9, 9);
    room.wall = Grid::new(9, 9);
    room.tile_type = Grid::new(9, 9);
    for y in 0..8 {
        for x in 0..8 {
            room.floor.alter(x, y, 0x40002, Op::Overwrite)?;
        }
    }
    generate_dirt_path(level, &mut room)?;
    let waypoint = (flags & 0x30000) >> 16;
    let shrine = (flags & 0xF000) >> 12;
    let mut ctx = OutdoorRoomCtx { field_2c: 1, sub_waypoint_shrine: 0, sub_theme: 0, sub_theme_picked: 0 };
    if waypoint != 0 {
        ctx.sub_waypoint_shrine = 4;
        ctx.sub_theme_picked = waypoint;
        apply_sub_themes(&mut room, rec, &ctx, subtables)?;
    }
    if shrine != 0 {
        ctx.sub_waypoint_shrine = 5;
        ctx.sub_theme_picked = shrine;
        apply_sub_themes(&mut room, rec, &ctx, subtables)?;
    }
    ctx.sub_waypoint_shrine = 6;
    ctx.sub_theme_picked = picked as u32;
    apply_sub_themes(&mut room, rec, &ctx, subtables)?;
    Ok(InteriorRoom {
        x: gx,
        y: gy,
        init_seed,
        post_theme_seed: [room.seed.low, room.seed.high],
        theme_mask: picked,
        shrine_theme: shrine,
        floor: room.floor.v,
        wall: room.wall.v,
        tile_type: room.tile_type.v,
        tile_build_seed: None,
        dt1_mask: None,
    })
}

/// Python `json.dumps(v, sort_keys=True)` with default separators and `ensure_ascii`.
pub fn python_json_dumps(v: &serde_json::Value) -> String {
    let mut out = String::new();
    dump(v, &mut out);
    out
}

/// `hashlib.sha256(json.dumps(v, sort_keys=True).encode()).hexdigest()`.
pub fn python_json_sha256(v: &serde_json::Value) -> String {
    let d = Sha256::digest(python_json_dumps(v).as_bytes());
    d.iter().map(|b| format!("{b:02x}")).collect()
}

fn dump(v: &serde_json::Value, out: &mut String) {
    use serde_json::Value;
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                out.push_str(&i.to_string());
            } else if let Some(u) = n.as_u64() {
                out.push_str(&u.to_string());
            } else {
                out.push_str(&python_float_repr(n.as_f64().unwrap_or(f64::NAN)));
            }
        }
        Value::String(s) => dump_str(s, out),
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                dump(x, out);
            }
            out.push(']');
        }
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort_by(|a, b| a.chars().cmp(b.chars()));
            out.push('{');
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                dump_str(k, out);
                out.push_str(": ");
                dump(&m[*k], out);
            }
            out.push('}');
        }
    }
}

fn dump_str(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            _ => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{u:04x}"));
                }
            }
        }
    }
    out.push('"');
}

/// Python `float.__repr__` (shortest round-trip digits, exponent outside [-4, 16)).
fn python_float_repr(f: f64) -> String {
    if f.is_nan() {
        return "NaN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    if f == 0.0 {
        return if f.is_sign_negative() { "-0.0".into() } else { "0.0".into() };
    }
    let e = format!("{f:e}");
    let (mant, exp) = e.split_once('e').expect("LowerExp");
    let exp: i32 = exp.parse().expect("exponent");
    let neg = mant.starts_with('-');
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let mut s = String::new();
    if neg {
        s.push('-');
    }
    if (-4..16).contains(&exp) {
        if exp < 0 {
            s.push_str("0.");
            s.push_str(&"0".repeat((-exp - 1) as usize));
            s.push_str(&digits);
        } else {
            let point = exp as usize + 1;
            if digits.len() <= point {
                s.push_str(&digits);
                s.push_str(&"0".repeat(point - digits.len()));
                s.push_str(".0");
            } else {
                s.push_str(&digits[..point]);
                s.push('.');
                s.push_str(&digits[point..]);
            }
        }
    } else {
        s.push_str(&digits[..1]);
        if digits.len() > 1 {
            s.push('.');
            s.push_str(&digits[1..]);
        }
        s.push_str(&format!("e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs()));
    }
    s
}
