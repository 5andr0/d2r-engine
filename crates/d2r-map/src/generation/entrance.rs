//! rof: the entrance warp of a generated level and the play start beside it (CPU).
//!
//! The entrance of level `L` from level `F` is the warp the game builds for the link slot `m`
//! with `Vis[m] = F` (levels.txt): the DS1 wall cells of orientation 10 or 11 whose main index
//! is `m` (`warps.md` § D1, the same map scan as [`super::warps::scan_ds1`]). For the River
//! of Flame (107) that is slot 0 (`Vis0` = 106 City of the Damned, `Warp0` = 70 "Act 4 Lava to
//! Mesa"): the stairs up to the City of the Damned in the Lava Warp N room.
//!
//! Everything here is in plan tiles of the [`MapPlan`] (the generated level's own plan, origin
//! = the level rect corner), and the HD unit is 10 per tile, as
//! [`crate::placement::PlanLevelPoint::hd`].
//!
//! Evidence grades: the scan is diablo-2-recompilation's (`warps.md` § D1 [C]);
//! where the game puts a player who arrives through the warp is the LvlWarp `OffsetX/Y` /
//! `ExitWalkX/Y` rule, see [`arrival_hd`].

use std::collections::HashMap;

use d2r_assets::source::AssetSource;
use serde::Serialize;

use super::excel::{field, ExcelTable};
use super::outdoor_official::{load_preset_ds1, GenError, PresetDs1, Tables, R};
use super::warps::scan_ds1;
use crate::placement::MapPlan;

/// One LvlWarp.txt row (the columns this module reads).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LvlWarpRow {
    pub id: i32,
    pub name: String,
    /// `ExitWalkX`, `ExitWalkY` (sub-tiles).
    pub exit_walk: [i32; 2],
    /// `OffsetX`, `OffsetY`.
    pub offset: [i32; 2],
    pub tiles: i32,
    pub direction: String,
}

/// LvlWarp.txt by `Id`.
pub fn load_lvlwarp(src: &mut dyn AssetSource) -> R<HashMap<i32, LvlWarpRow>> {
    let path = "data/global/excel/lvlwarp.txt";
    let b = src.read(path).map_err(|e| GenError::Data(format!("{path}: {e}")))?;
    let t = ExcelTable::parse(b.bytes()).map_err(GenError::Data)?;
    let num = |r: &HashMap<String, String>, n: &str| field(r, n).trim().parse::<i32>().unwrap_or(0);
    let mut out = HashMap::new();
    for r in &t.rows {
        let Ok(id) = field(r, "Id").trim().parse::<i32>() else { continue };
        out.insert(
            id,
            LvlWarpRow {
                id,
                name: field(r, "Name").to_owned(),
                exit_walk: [num(r, "ExitWalkX"), num(r, "ExitWalkY")],
                offset: [num(r, "OffsetX"), num(r, "OffsetY")],
                tiles: num(r, "Tiles"),
                direction: field(r, "Direction").to_owned(),
            },
        );
    }
    Ok(out)
}

/// LvlWarp.txt by `(Id, Direction)` so Act V split-direction rows (`Id = 71, 73, 74, 81, 82`,
/// `Direction = "l"` vs `"r"`) are both preserved instead of overwriting `"l"` with `"r"`.
pub fn load_lvlwarp_dir(src: &mut dyn AssetSource) -> R<HashMap<(i32, String), LvlWarpRow>> {
    let path = "data/global/excel/lvlwarp.txt";
    let b = src.read(path).map_err(|e| GenError::Data(format!("{path}: {e}")))?;
    let t = ExcelTable::parse(b.bytes()).map_err(GenError::Data)?;
    let num = |r: &HashMap<String, String>, n: &str| field(r, n).trim().parse::<i32>().unwrap_or(0);
    let mut out = HashMap::new();
    for r in &t.rows {
        let Ok(id) = field(r, "Id").trim().parse::<i32>() else { continue };
        let direction = field(r, "Direction").trim().to_ascii_lowercase();
        out.insert(
            (id, direction.clone()),
            LvlWarpRow {
                id,
                name: field(r, "Name").to_owned(),
                exit_walk: [num(r, "ExitWalkX"), num(r, "ExitWalkY")],
                offset: [num(r, "OffsetX"), num(r, "OffsetY")],
                tiles: num(r, "Tiles"),
                direction,
            },
        );
    }
    Ok(out)
}

/// Scan the preset pieces of `plan` for DS1 warp cells (`orientation == 10` -> `b'l'`,
/// `orientation == 11` -> `b'r'`), returning `(act_tile, warp_id, dir_byte)` for every warp slot with `warp_id >= 0`.
pub fn plan_warp_dirs(src: &mut dyn AssetSource, t: &Tables, plan: &MapPlan) -> R<Vec<([i32; 2], i32, u8)>> {
    Ok(plan_warp_meta(src, t, plan)?.into_iter().map(|(tile, wid, dir, _)| (tile, wid, dir)).collect())
}

/// Scan the preset pieces of `plan` for DS1 warp cells (`orientation == 10` -> `b'l'`,
/// `orientation == 11` -> `b'r'`), returning `(act_tile, warp_id, dir_byte, vis_dest_level)` for every warp slot
/// with `warp_id >= 0`. Preserving `vis_dest_level` from the scanned DS1 `Vis[m]` slot disambiguates all 12
/// levels where two `levels.txt` slots share the same `Warp` class (e.g. Underground Passage 1 -> Stony Field vs
/// Dark Wood, Jail 3 -> Jail 2 vs Inner Cloister, Spider Forest -> Spider Cavern vs Arachnid Lair, Kurast
/// Bazaar/Upper/Causeway -> distinct temples, Act III Sewers 1 -> Kurast Bazaar vs Upper Kurast).
pub fn plan_warp_meta(src: &mut dyn AssetSource, t: &Tables, plan: &MapPlan) -> R<Vec<([i32; 2], i32, u8, u16)>> {
    let level = plan.level as i32;
    let Some(row) = t.levels.get(&level) else { return Ok(Vec::new()) };
    let mut cache: HashMap<String, PresetDs1> = HashMap::new();
    let mut out = Vec::new();
    for p in &plan.pieces {
        let Ok(rec) = t.prest(p.def as i32) else { continue };
        if rec.scan == 0 {
            continue;
        }
        let Some(file) = rec.file.get(p.file as usize).filter(|f| !f.is_empty() && f.as_str() != "0") else { continue };
        let key = file.replace('\\', "/").to_ascii_lowercase();
        let key = key.strip_prefix("data/global/tiles/").unwrap_or(&key).to_owned();
        if !cache.contains_key(&key) {
            if let Ok(ds1) = load_preset_ds1(src, &key) {
                cache.insert(key.clone(), ds1);
            } else {
                continue;
            }
        }
        let s = scan_ds1(t, &cache[&key]);
        let o = p.tile_origin();
        for &([x, y], m, or) in &s.slots {
            let mi = m as usize;
            let warp_id = row.warp.get(mi).copied().unwrap_or(-1);
            if warp_id < 0 {
                continue;
            }
            let dir = match or {
                10 => b'l',
                11 => b'r',
                _ => continue,
            };
            let dest_i32 = plan.vis.get(mi).copied().filter(|&v| v > 0)
                .or_else(|| row.vis.get(mi).copied().filter(|&v| v > 0))
                .unwrap_or(0);
            let dest = u16::try_from(dest_i32).unwrap_or(0);
            out.push(([plan.origin_tiles[0] + o[0] + x, plan.origin_tiles[1] + o[1] + y], warp_id, dir, dest));
        }
    }
    Ok(out)
}

/// The entrance warp of a level: the scanned cells of one link slot.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntranceWarp {
    pub level: i32,
    /// The level the warp leads to (`Vis[slot]`).
    pub from: i32,
    pub slot: u32,
    /// `Warp[slot]`, the LvlWarp `Id` (-1: a walkable seam, no warp unit).
    pub warp_id: i32,
    /// Plan piece index of the DS1 that holds the cells.
    pub piece: usize,
    /// lvlprest `Def` and file index of that piece.
    pub def: u32,
    pub file: u32,
    /// The scanned cells (plan tiles, scan order) and their orientation (10 or 11).
    pub cells: Vec<([i32; 2], u32)>,
}

impl EntranceWarp {
    /// The first scanned cell (the game creates its warp tile from the scanned cell; with several
    /// cells of the same slot which one carries the warp unit is not modelled: the first).
    pub fn tile(&self) -> [i32; 2] {
        self.cells[0].0
    }
}

/// The warps of `plan` that lead to level `from` (one per piece with cells of such a slot),
/// in plan piece order. Empty when the level has no slot naming `from` or no scanned cell.
pub fn entrance_warps(src: &mut dyn AssetSource, t: &Tables, plan: &MapPlan, from: i32) -> R<Vec<EntranceWarp>> {
    let level = plan.level as i32;
    let row = t.levels.get(&level).ok_or_else(|| GenError::Data(format!("level {level}: no levels.txt row")))?;
    let slots: Vec<u32> = (0..8u32).filter(|&m| plan.vis[m as usize] == from).collect();
    let mut out = Vec::new();
    if slots.is_empty() {
        return Ok(out);
    }
    let mut cache: HashMap<String, PresetDs1> = HashMap::new();
    for (k, p) in plan.pieces.iter().enumerate() {
        let rec = t.prest(p.def as i32)?;
        if rec.scan == 0 {
            continue;
        }
        let Some(file) = rec.file.get(p.file as usize).filter(|f| !f.is_empty() && f.as_str() != "0") else { continue };
        let key = file.replace('\\', "/").to_ascii_lowercase();
        let key = key.strip_prefix("data/global/tiles/").unwrap_or(&key).to_owned();
        if !cache.contains_key(&key) {
            cache.insert(key.clone(), load_preset_ds1(src, &key)?);
        }
        let s = scan_ds1(t, &cache[&key]);
        let o = p.tile_origin();
        for &m in &slots {
            let cells: Vec<([i32; 2], u32)> = s.slots.iter().filter(|c| c.1 == m).map(|&([x, y], _, or)| ([o[0] + x, o[1] + y], or)).collect();
            if !cells.is_empty() {
                out.push(EntranceWarp { level, from, slot: m, warp_id: row.warp[m as usize], piece: k, def: p.def as u32, file: p.file as u32, cells });
            }
        }
    }
    Ok(out)
}

/// Where a player who arrives through warp `w` appears and where it then walks, in plan HD
/// units (10 per tile, 2 per sub-tile).
///
/// PUBLIC (D2R Data Guide, LvlWarp.txt, public documentation): `OffsetX/Y` is the sub-tile
/// position "where the player will appear when exiting to this area level", `ExitWalkX/Y` the
/// location the player walks to afterwards, both measured from the base position of the Level
/// Warp; a tile is 5 x 5 sub-tiles.
///
/// - Base: the warp's first scanned cell at its tile corner (`tile * 5` sub-tiles). That the base
///   is the tile corner and not its centre is a HYPOTHESIS.
/// - That the row is the arrival level's own warp (`Warp[slot]` of `L`, 70 for the River of
///   Flame) and not the source level's (69) is a HYPOTHESIS (the guide says "exiting to this area
///   level").
/// - The free-cell search the game runs for an occupied spot is not modelled.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Arrival {
    /// Warp base + `OffsetX/Y`.
    pub appear_hd: [f32; 2],
    /// Warp base + `ExitWalkX/Y`.
    pub walk_to_hd: [f32; 2],
}

pub fn arrival_hd(w: &EntranceWarp, lvlwarp: &LvlWarpRow) -> Arrival {
    let [x, y] = w.tile();
    let at = |d: [i32; 2]| [((x * 5 + d[0]) * 2) as f32, ((y * 5 + d[1]) * 2) as f32];
    Arrival { appear_hd: at(lvlwarp.offset), walk_to_hd: at(lvlwarp.exit_walk) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrival_offsets_are_subtiles_from_the_warp_base() {
        let w = EntranceWarp { level: 107, from: 106, slot: 0, warp_id: 70, piece: 0, def: 852, file: 0, cells: vec![([10, 20], 10), ([11, 20], 10)] };
        let r = LvlWarpRow { id: 70, name: "Act 4 Lava to Mesa".into(), exit_walk: [5, 2], offset: [0, 0], tiles: 2, direction: "b".into() };
        let a = arrival_hd(&w, &r);
        assert_eq!(a.appear_hd, [100., 200.]);
        assert_eq!(a.walk_to_hd, [110., 204.]);
    }
}
