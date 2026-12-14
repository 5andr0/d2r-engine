//! Accepted actor helpers used by the map renderer: the SHA-256 hex of a byte slice and the
//! accepted CB2 bone palette layout. nobevy 1209: the Bevy asset plugin, packet loaders and
//! diagnostic material inputs of the retired actor viewer were removed with Bevy.
use crate::{Result, need};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn accepted_palette(first_skin: &[u8], bones: &[u32]) -> Result<Arc<[u8]>> {
    need(
        first_skin.len() == 181 * 64,
        "Explicit accepted-bone first pose required",
    )?;
    let mut palette = vec![0u8; 24576];
    for (j, &bone) in bones.iter().enumerate() {
        need(j < 512 && bone < 181, "Accepted palette index")?;
        for axis in 0..3 {
            for row in 0..4 {
                let from = bone as usize * 64 + (row * 4 + axis) * 4;
                let to = (j * 12 + axis * 4 + row) * 4;
                let value = f32::from_le_bytes(first_skin[from..from + 4].try_into().unwrap());
                need(value.is_finite(), "Nonfinite accepted palette")?;
                palette[to..to + 4].copy_from_slice(&first_skin[from..from + 4]);
            }
        }
    }
    Ok(palette.into())
}
