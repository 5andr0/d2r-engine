//! Player walkability from the original static collision export of the
//! streamed Blood Moor region (`BMCOL`).
//!
//! The generated region-5 static collision gate covers [0, 0, 3200, 640] HD units.
//! See d2r-map's `src/generation/collision.rs` for the per-piece generation rules.
//! Little-endian layout: 8-byte magic
//! `BMCOL`, `u32 width`, `u32 height`, `width*height` u8 DT1 collision flags
//! (row-major `z*width + x`), then `width*height` u8 `known` (0/1). One cell is
//! one sub-tile = 2 HD units; the grid origin is world (0, 0), so a world point
//! `(x, z)` is cell `(floor(x/2), floor(z/2))`.
//!
//! In memory the flags are **u16** (gridwide proposal): the source collision mask is 16 bits
//! (`path::mask`, D2MOO `D2C_CollisionMaskFlags`); a BMCOL byte loads as the low byte with the
//! high byte zero, so every existing reader sees the same values. The object (0x0400), door (0x0800)
//! and no-path (0x1000) bits are ORed in after loading ([`CollisionGrid::or_bits`]) or read from the
//! wide file format `BMCW` ([`CollisionGrid::to_bmcw`]: magic, `u32 width`, `u32 height`,
//! `width*height` u16 LE flags, `width*height` u8 `known`).
//!
//! Flags come from the original DT1 5x5 sub-tile masks (rows in map order).
//! Bit `0x1` = block walk (wall; river cells next to the source bridge route are
//! blocked by it), bit `0x8` = block player. The original player path mask is
//! `0x1c09`; BMCOL carries only the byte DT1 bits, so object/door/no-path
//! bits are not available (`wiki/Technical/Blood Moor endless map assembly.md`,
//! "Collision audit43").
//!
//! A cell is **player-walkable** here when the small-unit player footprint
//! (centre plus the four cardinal sub-tiles, classic size-2 pattern documented
//! in "Collision audit43") is entirely `known != 0 && (flags & 0x9) == 0`.
//! Unknown cells are closed. This is a static gate, not the original dynamic
//! collision solver (DS1 overrides, object occupancy and 11 stone variants are
//! unresolved in the export).

use std::path::Path;

/// Collision bits that block player walking: the source `COLLIDE_MASK_PLAYER_PATH` 0x1c09 (wall, no
/// player, object, door, no path; `path::mask::PLAYER_PATH`). Its low byte is the DT1 0x9 of the
/// BMCOL gate, so a byte grid gives the same walkability as before; object and door bits block once
/// a producer stores them.
pub const PLAYER_BLOCK_BITS: u16 = 0x1 | 0x8 | 0x0400 | 0x0800 | 0x1000;
/// Magic of the wide (u16 flags) grid file.
pub const MAGIC_WIDE: &[u8; 8] = b"BMCW1150";
/// Sub-tile (cell) size in HD world units.
pub const CELL_HD_UNITS: f32 = crate::units::HD_UNITS_PER_SUBTILE;

#[derive(Debug)]
pub enum WalkError {
    Io(std::io::Error),
    Format(String),
}

impl std::fmt::Display for WalkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WalkError::Io(e) => write!(f, "collision read failed: {e}"),
            WalkError::Format(s) => write!(f, "collision format: {s}"),
        }
    }
}

impl std::error::Error for WalkError {}

/// Static collision grid in world sub-tile cells.
#[derive(Clone, Debug)]
pub struct CollisionGrid {
    pub width: u32,
    pub height: u32,
    /// 16-bit collision mask per cell (row-major `z*width + x`).
    pub flags: Vec<u16>,
    pub known: Vec<u8>,
    /// SHA-256 of the parsed file, lower-case hex (empty for synthetic grids).
    pub sha256: String,
}

impl CollisionGrid {
    pub fn from_bmcol(bytes: &[u8]) -> Result<Self, WalkError> {
        if bytes.len() < 16 || &bytes[..8] != b"BMCOL151" {
            return Err(WalkError::Format("missing BMCOL magic".into()));
        }
        let width = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        let height = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
        let n = width as usize * height as usize;
        if bytes.len() != 16 + 2 * n {
            return Err(WalkError::Format(format!(
                "{} bytes, expected {} for {width}x{height}",
                bytes.len(),
                16 + 2 * n
            )));
        }
        use sha2::{Digest, Sha256};
        let sha256 = Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Ok(Self {
            width,
            height,
            flags: bytes[16..16 + n].iter().map(|&b| b as u16).collect(),
            known: bytes[16 + n..16 + 2 * n].to_vec(),
            sha256,
        })
    }

    /// The wide format `BMCW` (u16 LE flags, then u8 known).
    pub fn from_bmcw(bytes: &[u8]) -> Result<Self, WalkError> {
        if bytes.len() < 16 || &bytes[..8] != MAGIC_WIDE {
            return Err(WalkError::Format("missing BMCW magic".into()));
        }
        let width = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        let height = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
        let n = width as usize * height as usize;
        if bytes.len() != 16 + 3 * n {
            return Err(WalkError::Format(format!(
                "{} bytes, expected {} for {width}x{height}",
                bytes.len(),
                16 + 3 * n
            )));
        }
        use sha2::{Digest, Sha256};
        let sha256 = Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let flags = bytes[16..16 + 2 * n]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Ok(Self {
            width,
            height,
            flags,
            known: bytes[16 + 2 * n..16 + 3 * n].to_vec(),
            sha256,
        })
    }

    /// Either format, chosen by the magic.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, WalkError> {
        if bytes.len() >= 8 && &bytes[..8] == MAGIC_WIDE {
            Self::from_bmcw(bytes)
        } else {
            Self::from_bmcol(bytes)
        }
    }

    /// Encode as `BMCW` (all 16 bits kept).
    pub fn to_bmcw(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(16 + 3 * self.flags.len());
        b.extend_from_slice(MAGIC_WIDE);
        b.extend_from_slice(&self.width.to_le_bytes());
        b.extend_from_slice(&self.height.to_le_bytes());
        for f in &self.flags {
            b.extend_from_slice(&f.to_le_bytes());
        }
        b.extend_from_slice(&self.known);
        b
    }

    /// Encode as BMCOL when every cell fits a byte; `None` when a high bit (object, door, no path)
    /// is set, since the byte format cannot carry it.
    pub fn to_bmcol(&self) -> Option<Vec<u8>> {
        if self.flags.iter().any(|&f| f > 0xff) {
            return None;
        }
        let mut b = Vec::with_capacity(16 + 2 * self.flags.len());
        b.extend_from_slice(b"BMCOL151");
        b.extend_from_slice(&self.width.to_le_bytes());
        b.extend_from_slice(&self.height.to_le_bytes());
        b.extend(self.flags.iter().map(|&f| f as u8));
        b.extend_from_slice(&self.known);
        Some(b)
    }

    pub fn load(path: &Path) -> Result<Self, WalkError> {
        Self::from_bytes(&std::fs::read(path).map_err(WalkError::Io)?)
    }

    fn index(&self, sx: i64, sz: i64) -> Option<usize> {
        (sx >= 0 && sz >= 0 && sx < self.width as i64 && sz < self.height as i64)
            .then(|| sz as usize * self.width as usize + sx as usize)
    }

    /// The 16-bit mask of one cell; `None` outside the grid.
    pub fn bits(&self, sx: i64, sz: i64) -> Option<u16> {
        self.index(sx, sz).map(|i| self.flags[i])
    }

    /// ORs `bits` into one cell (an object or door footprint cell); false outside the grid.
    /// `known` is left unchanged: an object on an unknown cell stays unknown (closed).
    pub fn or_bits(&mut self, sx: i64, sz: i64, bits: u16) -> bool {
        match self.index(sx, sz) {
            Some(i) => {
                self.flags[i] |= bits;
                true
            }
            None => false,
        }
    }

    /// Clears `bits` in one cell (a door opening drops 0x0800); false outside the grid.
    pub fn clear_bits(&mut self, sx: i64, sz: i64, bits: u16) -> bool {
        match self.index(sx, sz) {
            Some(i) => {
                self.flags[i] &= !bits;
                true
            }
            None => false,
        }
    }

    /// True when the single cell is known and has no player-blocking bit.
    pub fn cell_open(&self, sx: i64, sz: i64) -> bool {
        if sx < 0 || sz < 0 || sx >= self.width as i64 || sz >= self.height as i64 {
            return false;
        }
        let i = sz as usize * self.width as usize + sx as usize;
        self.known[i] != 0 && self.flags[i] & PLAYER_BLOCK_BITS == 0
    }

    /// Small-unit player footprint test: centre and four cardinal cells open.
    pub fn player_walkable_cell(&self, sx: i64, sz: i64) -> bool {
        self.cell_open(sx, sz)
            && self.cell_open(sx + 1, sz)
            && self.cell_open(sx - 1, sz)
            && self.cell_open(sx, sz + 1)
            && self.cell_open(sx, sz - 1)
    }

    /// Player-walkability of the cell containing world point `(x, z)`.
    pub fn player_walkable_world(&self, x: f32, z: f32) -> bool {
        let sx = (x / CELL_HD_UNITS).floor() as i64;
        let sz = (z / CELL_HD_UNITS).floor() as i64;
        self.player_walkable_cell(sx, sz)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic(w: u32, h: u32, f: impl Fn(u32, u32) -> (u8, u8)) -> Vec<u8> {
        let mut b = b"BMCOL151".to_vec();
        b.extend(w.to_le_bytes());
        b.extend(h.to_le_bytes());
        let mut flags = Vec::new();
        let mut known = Vec::new();
        for z in 0..h {
            for x in 0..w {
                let (fl, kn) = f(x, z);
                flags.push(fl);
                known.push(kn);
            }
        }
        b.extend(flags);
        b.extend(known);
        b
    }

    #[test]
    fn parses_and_applies_footprint() {
        let b = synthetic(8, 8, |x, z| match (x, z) {
            (4, 4) => (0x1, 1),
            (6, 1) => (0x8, 1),
            (1, 6) => (0x0, 0),
            (2, 2) => (0x2, 1), // non-blocking bit
            _ => (0, 1),
        });
        let g = CollisionGrid::from_bmcol(&b).unwrap();
        assert_eq!((g.width, g.height), (8, 8));
        assert!(!g.cell_open(4, 4));
        assert!(!g.cell_open(6, 1));
        assert!(!g.cell_open(1, 6));
        assert!(g.cell_open(2, 2));
        assert!(!g.player_walkable_cell(4, 5)); // neighbour blocked
        assert!(!g.player_walkable_cell(0, 3)); // edge neighbour out of grid
        assert!(g.player_walkable_cell(2, 2));
        // world -> cell: 2 HD units per sub-tile
        assert!(g.player_walkable_world(5.9, 5.0));
        assert!(!g.player_walkable_world(9.0, 9.9)); // cell (4,4)
        assert!(CollisionGrid::from_bmcol(&b[..b.len() - 1]).is_err());
    }

    /// Every byte value gives the same player block with the 16-bit mask as with the old byte mask 0x9.
    #[test]
    fn byte_grids_keep_their_walkability() {
        for v in 0u16..=255 {
            assert_eq!(v & PLAYER_BLOCK_BITS != 0, v as u8 & 0x9 != 0, "{v:#x}");
        }
        assert_eq!(PLAYER_BLOCK_BITS, crate::path::mask::PLAYER_PATH);
    }

    /// Object / door / no-path bits fit, block the player, round-trip through BMCW and refuse
    /// the byte format; a door opening clears its bit only.
    #[test]
    fn wide_bits_store_block_and_round_trip() {
        let b = synthetic(8, 8, |_, _| (0x2, 1));
        let mut g = CollisionGrid::from_bmcol(&b).unwrap();
        assert_eq!(g.flags[0], 0x2);
        assert_eq!(g.to_bmcol().unwrap(), b, "byte grid round-trips");
        assert!(g.player_walkable_cell(3, 3));
        assert!(g.or_bits(3, 4, 0x0400)); // object
        assert!(g.or_bits(5, 5, 0x0800)); // door
        assert!(g.or_bits(1, 1, 0x1000)); // no path
        assert!(!g.or_bits(8, 0, 0x0400) && !g.or_bits(-1, 0, 0x0400));
        assert_eq!(g.bits(3, 4), Some(0x0402));
        assert_eq!(g.bits(8, 8), None);
        assert!(!g.cell_open(3, 4) && !g.cell_open(5, 5) && !g.cell_open(1, 1));
        assert!(!g.player_walkable_cell(3, 3), "object cell is a footprint neighbour");
        assert!(g.to_bmcol().is_none(), "high bits do not fit a byte");
        let w = g.to_bmcw();
        assert_eq!(w.len(), 16 + 3 * 64);
        let r = CollisionGrid::from_bytes(&w).unwrap();
        assert_eq!((r.width, r.height, &r.flags, &r.known), (8, 8, &g.flags, &g.known));
        assert!(CollisionGrid::from_bmcw(&w[..w.len() - 1]).is_err());
        assert!(CollisionGrid::from_bmcw(&b).is_err());
        assert_eq!(CollisionGrid::from_bytes(&b).unwrap().flags, vec![0x2; 64]);
        assert!(g.clear_bits(5, 5, 0x0800));
        assert_eq!(g.bits(5, 5), Some(0x2));
        assert!(g.cell_open(5, 5));
    }
}
