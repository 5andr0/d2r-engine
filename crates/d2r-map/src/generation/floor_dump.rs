//! Diagnostic dump of the per-tile terrain composite path words (CB7 bytes 16..32).
//!
//! Not a game behaviour: a host probe, off unless `D2R_FLOOR_DUMP` names a directory. For each
//! staged window it writes `<x>-<z>.floors.json` with, per ring tile, the absolute tile and the four
//! floor words the original `cs_terrain_composite_c` reads from CB7 row 1: mode (0 = no path branch,
//! 1 = floor, 2 = wall), `t34` path-mask slice, path terrain layer, and the raw fourth word (STATIC).
//! It answers which tiles of our layer map take the path branch and with which mask.
use super::terrain_cache::{RingPacket, RING_TILES};
use std::path::PathBuf;

fn target() -> Option<PathBuf> {
    std::env::var_os("D2R_FLOOR_DUMP").filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn words(rec: &[u8]) -> [u32; 4] {
    std::array::from_fn(|i| u32::from_le_bytes(rec[16 + 4 * i..20 + 4 * i].try_into().unwrap()))
}

fn tile(rec: &[u8]) -> [i32; 2] {
    std::array::from_fn(|i| i32::from_le_bytes(rec[4 * i..4 * i + 4].try_into().unwrap()))
}

/// Writes the floor words of window `key` (tile origin) when the probe is on.
pub fn dump(key: [i64; 2], packet: &RingPacket, floor_unresolved: usize) {
    let Some(dir) = target() else { return };
    let n = (RING_TILES * RING_TILES) as usize;
    let tiles: Vec<_> = (0..n)
        .map(|k| {
            let r = packet.tile_record(k);
            serde_json::json!({ "k": k, "tile": tile(r), "words": words(r) })
        })
        .collect();
    let doc = serde_json::json!({
        "probe": "grassref floor words (HOST diagnostic, CB7 row 1 per ring tile)",
        "key": key,
        "floor_unresolved": floor_unresolved,
        "tiles": tiles,
    });
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join(format!("{}-{}.floors.json", key[0], key[1])), serde_json::to_vec(&doc).unwrap_or_default());
}

#[cfg(test)]
mod tests {
    #[test]
    fn words_read_row1_little_endian() {
        let mut r = [0u8; 400];
        r[0..4].copy_from_slice(&70i32.to_le_bytes());
        r[16..20].copy_from_slice(&1u32.to_le_bytes());
        r[20..24].copy_from_slice(&7u32.to_le_bytes());
        assert_eq!(super::words(&r), [1, 7, 0, 0]);
        assert_eq!(super::tile(&r), [70, 0]);
    }
}
