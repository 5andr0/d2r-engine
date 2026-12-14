//! objcol: object and door footprints in the 16-bit collision grid (objects.txt port).
//!
//! The rules are ported from D2MOO (SOURCE, commit 2eef3a65; the reading is on the wiki page
//! Technical/Missile collision, section "Objects and doors"):
//! - Spawn (`SUNIT_AllocUnitData`, UNIT_OBJECT): the object blocks iff
//!   `objects.txt HasCollision[mode]` is set for its spawn mode. DS1 preset objects spawn in mode 0
//!   (`OBJMODE_NEUTRAL`, DrlgPreset).
//! - `UNITS_BlockCollisionPath`: nothing when `SizeX` or `SizeY` is 0; else
//!   `COLLISION_SetMaskWithSizeXY(x, y, SizeX, SizeY, mask)`. A 1x1 object sets its own cell; a
//!   larger one ORs the box of `COLLISION_CreateBoundingBox`: `left = x - SizeX/2`,
//!   `right = left + SizeX - 1`, `bottom = y - SizeY/2`, `top = bottom + SizeY - 1` (integer
//!   division; the box therefore reaches one cell further on the + side for even sizes).
//! - `UNITS_GetCollisionMask` (UNIT_OBJECT): a door gives DOOR | MISSILE_BARRIER | VISIBLE when
//!   `BlocksVis`, else DOOR | MISSILE_BARRIER when `BlockMissile`, else OBJECT; any other object
//!   gives CORPSE when `SubClass & 0x04` (town portal), else OBJECT | MISSILE_BARRIER when
//!   `BlockMissile`, else OBJECT.
//! - `UNITS_FreeCollisionPath` (a door opening, ObjMode): `COLLISION_ResetMaskWithSizeXY` over the
//!   same box clears the same mask (`&= !mask`), so a cell shared with another object loses the
//!   bits too (source behaviour, kept).
//!
//! Not ported (UNRESOLVED / not in this module): object init functions that change the mode after
//! spawn (portals, waypoints), which object the runtime chooses for the pseudo preset rows
//! (`PlaceRandomTreasureChest` and friends; they are stamped by their own row), and objects spawned
//! by level population outside the DS1 presets.
use crate::path::mask;
use crate::walkability::CollisionGrid;

/// One objects.txt row, collision columns only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectCollisionRow {
    pub class: String,
    pub name: String,
    pub size: [u32; 2],
    pub has_collision: [bool; 8],
    pub is_door: bool,
    pub blocks_vis: bool,
    pub block_missile: bool,
    pub sub_class: i32,
}

/// objects.txt by compiled record index: the `Expansion` separator row is not a record (the same
/// index as `PresetUnit::objects_record`).
#[derive(Clone, Debug, Default)]
pub struct ObjectCollisionTable {
    pub rows: Vec<ObjectCollisionRow>,
}

impl ObjectCollisionTable {
    /// Parse objects.txt (tab separated, header first, empty lines skipped, missing numbers = 0).
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let text = String::from_utf8_lossy(bytes);
        let mut lines = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l));
        let header: Vec<&str> = lines.next().ok_or("empty objects.txt")?.split('\t').collect();
        let col = |name: &str| header.iter().position(|h| *h == name).ok_or(format!("objects.txt has no column {name}"));
        let class = col("Class")?;
        let name = col("Name")?;
        let size = [col("SizeX")?, col("SizeY")?];
        let has = (0..8).map(|k| col(&format!("HasCollision{k}"))).collect::<Result<Vec<_>, _>>()?;
        let (door, vis, missile, sub) = (col("IsDoor")?, col("BlocksVis")?, col("BlockMissile")?, col("SubClass")?);
        let mut rows = Vec::new();
        for line in lines.filter(|l| !l.is_empty()) {
            let f: Vec<&str> = line.split('\t').collect();
            let s = |c: usize| f.get(c).map_or("", |v| v.trim());
            let n = |c: usize| s(c).parse::<i64>().unwrap_or(0);
            if s(class) == "Expansion" {
                continue;
            }
            rows.push(ObjectCollisionRow {
                class: s(class).to_owned(),
                name: s(name).to_owned(),
                size: [n(size[0]).max(0) as u32, n(size[1]).max(0) as u32],
                has_collision: std::array::from_fn(|k| n(has[k]) != 0),
                is_door: n(door) != 0,
                blocks_vis: n(vis) != 0,
                block_missile: n(missile) != 0,
                sub_class: n(sub) as i32,
            });
        }
        Ok(Self { rows })
    }

    pub fn row(&self, record: i32) -> Option<&ObjectCollisionRow> {
        usize::try_from(record).ok().and_then(|r| self.rows.get(r))
    }
}

/// `OBJSUBCLASS_TOWNPORTAL`.
pub const SUBCLASS_TOWN_PORTAL: i32 = 0x04;

impl ObjectCollisionRow {
    /// `UNITS_GetCollisionMask` for an object of this row (SOURCE).
    pub fn mask(&self) -> u16 {
        if self.is_door {
            if self.blocks_vis {
                mask::DOOR | mask::MISSILE_BARRIER | mask::VISIBLE
            } else if self.block_missile {
                mask::DOOR | mask::MISSILE_BARRIER
            } else {
                mask::OBJECT
            }
        } else if self.sub_class & SUBCLASS_TOWN_PORTAL != 0 {
            mask::CORPSE
        } else if self.block_missile {
            mask::OBJECT | mask::MISSILE_BARRIER
        } else {
            mask::OBJECT
        }
    }

    /// The spawn rule: `HasCollision[mode]` and a non-zero size.
    pub fn blocks_in_mode(&self, mode: usize) -> bool {
        self.has_collision.get(mode).copied().unwrap_or(false) && self.size[0] != 0 && self.size[1] != 0
    }
}

/// `COLLISION_CreateBoundingBox`: inclusive `[left, bottom]` .. `[right, top]` (grid x, grid z).
pub fn bounding_box(center: [i64; 2], size: [u32; 2]) -> ([i64; 2], [i64; 2]) {
    let lo = [center[0] - (size[0] / 2) as i64, center[1] - (size[1] / 2) as i64];
    (lo, [lo[0] + size[0] as i64 - 1, lo[1] + size[1] as i64 - 1])
}

fn each_cell(center: [i64; 2], size: [u32; 2], mut f: impl FnMut(i64, i64) -> bool) -> usize {
    if size[0] == 0 || size[1] == 0 {
        return 0;
    }
    let (lo, hi) = bounding_box(center, size);
    let mut n = 0;
    for z in lo[1]..=hi[1] {
        for x in lo[0]..=hi[0] {
            n += f(x, z) as usize;
        }
    }
    n
}

/// `UNITS_BlockCollisionPath`: OR the row's mask into its footprint. Returns the cells inside the grid.
pub fn block(grid: &mut CollisionGrid, center: [i64; 2], row: &ObjectCollisionRow) -> usize {
    let m = row.mask();
    each_cell(center, row.size, |x, z| grid.or_bits(x, z, m))
}

/// `UNITS_FreeCollisionPath`: clear the row's mask over its footprint (a door opening).
pub fn free(grid: &mut CollisionGrid, center: [i64; 2], row: &ObjectCollisionRow) -> usize {
    let m = row.mask();
    each_cell(center, row.size, |x, z| grid.clear_bits(x, z, m))
}

/// One object to place: objects.txt record, grid cell (plan-local subtile), spawn mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjectSpawn {
    pub record: i32,
    pub cell: [i64; 2],
    pub mode: usize,
}

/// What [`stamp_spawned`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StampReport {
    /// Objects that blocked (HasCollision[mode] and a size).
    pub blocked: usize,
    /// Of those, doors.
    pub doors: usize,
    /// Objects with no collision in their mode or a zero size.
    pub passable: usize,
    /// Records with no objects.txt row.
    pub unknown: usize,
    /// Footprint cells written (inside the grid).
    pub cells: usize,
}

/// The spawn rule for every object: block the footprint iff `HasCollision[mode]` and a size.
pub fn stamp_spawned(grid: &mut CollisionGrid, table: &ObjectCollisionTable, objects: impl IntoIterator<Item = ObjectSpawn>) -> StampReport {
    let mut r = StampReport::default();
    for o in objects {
        let Some(row) = table.row(o.record) else {
            r.unknown += 1;
            continue;
        };
        if !row.blocks_in_mode(o.mode) {
            r.passable += 1;
            continue;
        }
        r.blocked += 1;
        r.doors += row.is_door as usize;
        r.cells += block(grid, o.cell, row);
    }
    r
}

/// The play-layer entry (viewer `plan_collision` hook). Stamps, in spawn mode 0 (SOURCE):
/// - `presets`: the plan's DS1 preset objects, each `(objects record, plan-local subtile)`;
/// - `wild`: the wild substitution units, each `(raw DS1 id, grid cell)`, resolved as objects of a
///   version > 5 DS1 of act `act` (0-based). Every Act I lvlsub file has that header (GameFiles test
///   `camp_object_collision` reads them); other acts are not checked.
/// Returns (preset report, wild report).
pub fn stamp_plan_objects(
    grid: &mut CollisionGrid,
    objects_txt: &[u8],
    objpreset_txt: &[u8],
    act: u32,
    presets: impl IntoIterator<Item = (i32, [i32; 2])>,
    wild: impl IntoIterator<Item = (i32, [i64; 2])>,
) -> Result<(StampReport, StampReport), String> {
    let table = ObjectCollisionTable::parse(objects_txt)?;
    let map = ObjPresetMap::parse(objpreset_txt, &table)?;
    let spawns = presets.into_iter().map(|(record, s)| ObjectSpawn { record, cell: [s[0] as i64, s[1] as i64], mode: 0 });
    let p = stamp_spawned(grid, &table, spawns);
    let w = stamp_ds1_objects(grid, &table, &map, (6, act.min(4)), wild);
    Ok((p, w))
}

/// D2R `objpreset.txt`: `(Act 1..5, Index)` -> objects record, through `ObjectClass` = objects.txt
/// `Class` (first row, case-insensitive), the table D2R ships in place of the classic built-in array.
#[derive(Clone, Debug, Default)]
pub struct ObjPresetMap {
    pub map: std::collections::HashMap<(i32, i32), i32>,
}

impl ObjPresetMap {
    pub fn parse(objpreset_txt: &[u8], table: &ObjectCollisionTable) -> Result<Self, String> {
        let mut class_row = std::collections::HashMap::new();
        for (k, r) in table.rows.iter().enumerate() {
            class_row.entry(r.class.to_ascii_lowercase()).or_insert(k as i32);
        }
        let text = String::from_utf8_lossy(objpreset_txt);
        let mut lines = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l));
        let header: Vec<&str> = lines.next().ok_or("empty objpreset.txt")?.split('\t').collect();
        let col = |name: &str| header.iter().position(|h| *h == name).ok_or(format!("objpreset.txt has no column {name}"));
        let (act, index, class) = (col("Act")?, col("Index")?, col("ObjectClass")?);
        let mut map = std::collections::HashMap::new();
        for line in lines.filter(|l| !l.is_empty()) {
            let f: Vec<&str> = line.split('\t').collect();
            let s = |c: usize| f.get(c).map_or("", |v| v.trim());
            let (Ok(a), Ok(i)) = (s(act).parse::<i32>(), s(index).parse::<i32>()) else { continue };
            if let Some(&r) = class_row.get(&s(class).to_ascii_lowercase()) {
                map.insert((a, i), r);
            }
        }
        Ok(Self { map })
    }
}

/// DS1 header `(version, act 0..4)`: act is read for version >= 8 and clamped to Act V, else Act I
/// (`DRLGPRESET_ParseDS1File`, SOURCE).
pub fn ds1_version_act(ds1: &[u8]) -> Option<(u32, u32)> {
    let u = |o: usize| ds1.get(o..o + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let version = u(0)?;
    let act = if version >= 8 { u(12)?.min(4) } else { 0 };
    Some((version, act))
}

/// The objects record of a DS1 object id (`DRLGPRESET_ParseDS1File`, SOURCE): version > 5 maps
/// ids >= 150 to `id - 150` and smaller ids through the act's ObjPreset table (None: no row);
/// older files keep the id (the classic 573 special case has no D2R file and is not ported).
pub fn ds1_object_record(version: u32, act: u32, id: i32, presets: &ObjPresetMap) -> Option<i32> {
    if version > 5 {
        if id >= 150 { Some(id - 150) } else { presets.map.get(&(act as i32 + 1, id)).copied() }
    } else {
        Some(id)
    }
}

/// Stamp raw DS1 object units (`(DS1 id, grid cell)`, e.g. the wild substitution units) of files with
/// the given header: ids resolve by [`ds1_object_record`] (unresolved ids count as `unknown`), spawn
/// mode 0 (the DS1 loader gives objects mode 0, SOURCE).
pub fn stamp_ds1_objects(
    grid: &mut CollisionGrid,
    table: &ObjectCollisionTable,
    presets: &ObjPresetMap,
    (version, act): (u32, u32),
    units: impl IntoIterator<Item = (i32, [i64; 2])>,
) -> StampReport {
    let mut unresolved = 0;
    let spawns: Vec<_> = units
        .into_iter()
        .filter_map(|(id, cell)| match ds1_object_record(version, act, id, presets) {
            Some(record) => Some(ObjectSpawn { record, cell, mode: 0 }),
            None => {
                unresolved += 1;
                None
            }
        })
        .collect();
    let mut r = stamp_spawned(grid, table, spawns);
    r.unknown += unresolved;
    r
}

/// Off switch: `D2R_OBJECT_COLLISION=0` keeps the byte gate without object footprints.
pub fn enabled() -> bool {
    std::env::var("D2R_OBJECT_COLLISION").map_or(true, |v| v.trim() != "0")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(w: u32, h: u32) -> CollisionGrid {
        let n = (w * h) as usize;
        let mut b = Vec::from(*b"BMCOL151");
        b.extend_from_slice(&w.to_le_bytes());
        b.extend_from_slice(&h.to_le_bytes());
        b.extend(std::iter::repeat_n(0u8, n));
        b.extend(std::iter::repeat_n(1u8, n));
        CollisionGrid::from_bmcol(&b).unwrap()
    }

    const TXT: &str = "Class\tName\tSizeX\tSizeY\tHasCollision0\tHasCollision1\tHasCollision2\tHasCollision3\tHasCollision4\tHasCollision5\tHasCollision6\tHasCollision7\tIsDoor\tBlocksVis\tSubClass\tBlockMissile\r\n\
chest\tchest\t2\t2\t1\t0\t0\t0\t0\t0\t0\t0\t0\t0\t1\t0\r\n\
Expansion\r\n\
\r\n\
door\tdoor\t3\t1\t1\t0\t0\t0\t0\t0\t0\t0\t1\t1\t0\t1\r\n\
pillar\tpillar\t1\t1\t1\t1\t1\t1\t1\t1\t1\t1\t0\t0\t0\t1\r\n\
portal\tportal\t3\t2\t1\t1\t1\t0\t0\t0\t0\t0\t0\t0\t4\t0\r\n\
torch\ttorch\t0\t0\t1\t1\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\r\n";

    #[test]
    fn rows_skip_expansion_and_give_source_masks() {
        let t = ObjectCollisionTable::parse(TXT.as_bytes()).unwrap();
        let names: Vec<_> = t.rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["chest", "door", "pillar", "portal", "torch"]);
        assert_eq!(t.row(0).unwrap().mask(), mask::OBJECT);
        assert_eq!(t.row(1).unwrap().mask(), 0x0806, "door, BlocksVis");
        assert_eq!(t.row(2).unwrap().mask(), mask::OBJECT | mask::MISSILE_BARRIER);
        assert_eq!(t.row(3).unwrap().mask(), mask::CORPSE, "town portal subclass");
        assert!(!t.row(4).unwrap().blocks_in_mode(0), "size 0 never blocks");
        assert!(t.row(0).unwrap().blocks_in_mode(0) && !t.row(0).unwrap().blocks_in_mode(1));
        assert!(t.row(5).is_none() && t.row(-1).is_none());
    }

    #[test]
    fn footprints_follow_the_source_bounding_box() {
        assert_eq!(bounding_box([10, 10], [1, 1]), ([10, 10], [10, 10]));
        assert_eq!(bounding_box([10, 10], [2, 2]), ([9, 9], [10, 10]));
        assert_eq!(bounding_box([10, 10], [3, 1]), ([9, 10], [11, 10]));
        assert_eq!(bounding_box([10, 10], [4, 3]), ([8, 9], [11, 11]));
        let t = ObjectCollisionTable::parse(TXT.as_bytes()).unwrap();
        let mut g = grid(16, 16);
        let spawns = [
            ObjectSpawn { record: 0, cell: [4, 4], mode: 0 },
            ObjectSpawn { record: 1, cell: [10, 10], mode: 0 },
            ObjectSpawn { record: 0, cell: [12, 2], mode: 1 },
            ObjectSpawn { record: 4, cell: [1, 1], mode: 0 },
            ObjectSpawn { record: 99, cell: [1, 1], mode: 0 },
            ObjectSpawn { record: 2, cell: [0, 15], mode: 0 },
            ObjectSpawn { record: 3, cell: [15, 15], mode: 0 },
        ];
        let r = stamp_spawned(&mut g, &t, spawns);
        // chest 4 + door 3 + pillar 1 + portal 4 of its 6 cells (x 14..16, z 14..15) inside the 16x16 grid.
        assert_eq!(r, StampReport { blocked: 4, doors: 1, passable: 2, unknown: 1, cells: 12 });
        for (x, z) in [(3, 3), (4, 3), (3, 4), (4, 4)] {
            assert_eq!(g.bits(x, z), Some(mask::OBJECT), "chest {x},{z}");
        }
        assert_eq!(g.bits(5, 4), Some(0));
        assert_eq!(g.bits(12, 2), Some(0), "chest in mode 1 has no collision");
        for x in 9..=11 {
            assert_eq!(g.bits(x, 10), Some(0x0806));
        }
        assert_eq!(g.bits(15, 15), Some(mask::CORPSE));
        assert!(!g.cell_open(10, 10) && !g.cell_open(4, 4) && g.cell_open(15, 15), "the portal mask is not a player block");
        // Raw DS1 ids: version > 5 maps >= 150 to id - 150 and smaller ids through ObjPreset.
        let presets = ObjPresetMap::parse(b"Act\tIndex\tObjectClass\r\n1\t7\tCHEST\r\n2\t7\tdoor\r\n1\t8\tnone\r\n", &t).unwrap();
        assert_eq!(presets.map.len(), 2);
        assert_eq!(ds1_object_record(17, 0, 7, &presets), Some(0));
        assert_eq!(ds1_object_record(17, 1, 7, &presets), Some(1));
        assert_eq!(ds1_object_record(17, 0, 8, &presets), None);
        assert_eq!(ds1_object_record(17, 0, 152, &presets), Some(2));
        assert_eq!(ds1_object_record(5, 0, 3, &presets), Some(3));
        let mut h = Vec::new();
        for v in [17u32, 4, 4, 9] {
            h.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(ds1_version_act(&h), Some((17, 4)), "act clamped to Act V");
        h[..4].copy_from_slice(&7u32.to_le_bytes());
        assert_eq!(ds1_version_act(&h), Some((7, 0)), "no act field before version 8");
        let mut g2 = grid(16, 16);
        let r = stamp_ds1_objects(&mut g2, &t, &presets, (17, 0), [(7, [4, 4]), (8, [1, 1]), (152, [8, 8])]);
        assert_eq!((r.blocked, r.unknown, r.cells), (2, 1, 5));
        assert_eq!(g2.bits(8, 8), Some(mask::OBJECT | mask::MISSILE_BARRIER));
        // The door opens: its footprint loses exactly its mask.
        assert_eq!(free(&mut g, [10, 10], t.row(1).unwrap()), 3);
        assert!((9..=11).all(|x| g.bits(x, 10) == Some(0)));
    }
}
