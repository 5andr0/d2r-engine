//! Persistent land-piece selection rules of `artifacts/blood-moor-endless151/land_world151.py`
//! (AUTHORED endless topology, not original game code).

use super::layout::{generate_piece, GenerateError, LayoutTables, PieceLayout, Tile};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Bounded attempt count of `LandWorld.chunk` (`for attempt in range(16)`).
pub const LAND_MAX_ATTEMPTS: u32 = 16;

/// `stable_seed(seed, index, attempt)`: first four little-endian bytes of
/// `sha256(f"land151-v1:{seed}:{index}" + ("" if attempt == 0 else f":retry:{attempt}"))`.
pub fn stable_seed(world_seed: u64, index: i64, attempt: u32) -> u32 {
    let mut key = format!("land151-v1:{world_seed}:{index}");
    if attempt != 0 {
        key.push_str(&format!(":retry:{attempt}"));
    }
    let d = Sha256::digest(key.as_bytes());
    u32::from_le_bytes([d[0], d[1], d[2], d[3]])
}

/// `ports(layout)`: tiles whose cell has the level-link bit (grid[2] & 1024), keyed
/// `"W"` when `x == 0` else `"E"`; later tiles replace earlier ones like the Python dict.
pub fn piece_ports(layout: &PieceLayout) -> BTreeMap<String, Tile> {
    let cells: BTreeMap<(i32, i32), u32> = layout.cells.iter().map(|c| ((c.x, c.y), c.grids[2])).collect();
    let mut out = BTreeMap::new();
    for t in &layout.tiles {
        if cells.get(&(t.x, t.y)).copied().unwrap_or(0) & 1024 != 0 {
            out.insert(if t.x == 0 { "W" } else { "E" }.to_owned(), t.clone());
        }
    }
    out
}

/// Validated two-port piece (W def 5 / E def 7, file 3, both at y = 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PiecePorts {
    pub west: Tile,
    pub east: Tile,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PortError {
    #[error("port set is not exactly {{W, E}}")]
    PortSet,
    #[error("ports are not both at y=3")]
    Row,
    #[error("port def/file not W(5,3) E(7,3)")]
    Def,
    #[error("river preset def 26-28 present")]
    River,
}

/// The assertions `LandWorld.chunk` applies after a successful generation.
pub fn validate_ports(layout: &PieceLayout) -> Result<PiecePorts, PortError> {
    let mut p = piece_ports(layout);
    if p.len() != 2 || !p.contains_key("W") || !p.contains_key("E") {
        return Err(PortError::PortSet);
    }
    let west = p.remove("W").unwrap();
    let east = p.remove("E").unwrap();
    if !(west.y == 3 && east.y == 3) {
        return Err(PortError::Row);
    }
    if (west.def, west.file_index) != (5, 3) || (east.def, east.file_index) != (7, 3) {
        return Err(PortError::Def);
    }
    if layout.tiles.iter().any(|t| (26..=28).contains(&t.def)) {
        return Err(PortError::River);
    }
    Ok(PiecePorts { west, east })
}

/// Outcome of the land attempt loop for one world index.
#[derive(Clone, Debug)]
pub struct SelectedPiece {
    pub layout_seed: u32,
    pub attempt: u32,
    pub layout: PieceLayout,
    pub ports: PiecePorts,
    /// Seeds rejected because the reference generator aborts, with the abort.
    pub rejected: Vec<(u32, GenerateError)>,
}

#[derive(Clone, Debug, thiserror::Error)]
pub enum SelectError {
    #[error("no supported source candidate after {0} bounded attempts")]
    Exhausted(u32),
    #[error("selected layout seed {seed} fails port validation: {err}")]
    Ports { seed: u32, err: PortError },
}

/// `LandWorld.chunk` selection: try `stable_seed(world, index, attempt)` for
/// `attempt in 0..max_attempts`, skipping generator aborts; the first success must pass
/// [`validate_ports`] (an assertion in the Python, not a retry).
pub fn select_piece(
    tables: &LayoutTables,
    world_seed: u64,
    index: i64,
    max_attempts: u32,
    with_preset_rooms: bool,
) -> Result<SelectedPiece, SelectError> {
    let mut rejected = Vec::new();
    for attempt in 0..max_attempts {
        let seed = stable_seed(world_seed, index, attempt);
        match generate_piece(tables, seed, with_preset_rooms) {
            Ok(layout) => {
                let ports = validate_ports(&layout).map_err(|err| SelectError::Ports { seed, err })?;
                return Ok(SelectedPiece { layout_seed: seed, attempt, layout, ports, rejected });
            }
            Err(e) => rejected.push((seed, e)),
        }
    }
    Err(SelectError::Exhausted(max_attempts))
}
