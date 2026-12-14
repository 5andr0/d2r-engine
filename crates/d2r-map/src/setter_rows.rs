//! bank_template: SourceBank setter rows (SH, day profile, exposure container) produced from the
//! installed game instead of the three retained capture files
//! `synchronous-water/ambient38/source-shader-rows.bin`, `ibl40/day-profile.bin` and
//! `moon36/camera.bin`.
//!
//! The rows are the environment of the Blood Moor level biome (the act-table biome of Act I,
//! `act1_outdoors.json`) blended at the capture's own clock, day 0.5, without visual boxes. The
//! packing is the same as `d2r_render::map_environment::setter_rows` (light1124), which the
//! viewer uses with the live clock; the CPU test `d2r-render/tests/setter_rows.rs` checks
//! that both packers give equal bytes.
//!
//! What the setter (`patch_bank45_numerical`) reads, and how it compares with the retained
//! files (CPU test `setter_rows_tests.rs`):
//! - SH, 144 B (PS CB0 rows 1..9): byte-equal;
//! - day rows 0..3, 64 B (PS CB0 row 0, PS CB1 rows 0..2): byte-equal;
//! - day row 4 (bytes 64..80): the file holds a captured view-space direction; the setter
//!   overwrites that row with its own fixed vector, so the produced 0 is never read;
//! - exposure: only the float at bytes 1552..1556 is read; byte-equal. The rest of the file was a
//!   camera bank of another scene (consts `exposure_container`: zeros + the scalar).
//!
//! Evidence grades: CPU (tests). The blend and the exposure formula are light1124 / consts
//! work (STATIC + CPU there). Nothing here refuses on a game version: changed act1_outdoors files
//! load and warn (`environment::EnvironmentData::load`).

use crate::captured_inputs::exposure_container;
use crate::environment::{self as env, BoxFlags, EnvironmentData, GameClock, TimeOfDay};
use std::path::Path;

pub type Result<T> = std::result::Result<T, String>;

/// Blood Moor: levels.txt Act 0, Id 2 (its rooms take the Act I act-table biome).
pub const BLOOD_MOOR: (u32, u32) = (0, 2);
/// The clock of the retained captures (light1124 `blended_rows_at_the_capture_clock_are_the_pinned_rows`).
pub const CAPTURE_CLOCK: (TimeOfDay, f64) = (TimeOfDay::Day, 0.5);
/// Extracted data directory under the repository root (GameFiles storage when active).
pub const EXTRACTED_DATA: &str = ".local/extracted";
/// Bytes of the setter's day profile that it reads (rows 0..3); row 4 is overwritten.
pub const DAY_READ: std::ops::Range<usize> = 0..64;
/// Exposure float inside the 1568-byte container, the only bytes the setter reads.
pub const EXPOSURE_READ: std::ops::Range<usize> = 1552..1556;

/// The three setter inputs, in the byte layout of the retained files.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Rows {
    pub sh: [u8; 144],
    pub day: [u8; 80],
    pub exposure: [u8; 1568],
}

/// Pack a blended environment and its biome SH into setter rows (layout of
/// `map_environment::setter_rows`).
pub fn pack(b: &env::Blended, biome: &env::Biome) -> Result<Rows> {
    let mut sh = [0u8; 144];
    for (i, c) in biome.sh.iter().enumerate() {
        for (j, v) in c.iter().chain(std::iter::once(&0.0)).enumerate() {
            sh[i * 16 + j * 4..i * 16 + j * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    let mut day = [0u8; 80];
    let mut put = |at: usize, v: [u32; 4]| {
        for (k, w) in v.iter().enumerate() {
            day[at + k * 4..at + k * 4 + 4].copy_from_slice(&w.to_le_bytes());
        }
    };
    let f = f32::to_bits;
    put(0, [f(b.ibl_intensity), 0, f(1.0), f(1.0)]);
    put(16, [1, 0, 0, 0]);
    put(32, [f(b.key_color[0]), f(b.key_color[1]), f(b.key_color[2]), f(1.0)]);
    put(48, [f(b.key_diffuse), f(b.key_specular), f(b.key_power), 0]);
    let exposure = exposure_container(env::exposure_scalar(b.exposure_value)).map_err(|e| format!("setter rows exposure: {e:?}"))?;
    if !sh.chunks_exact(4).chain(day.chunks_exact(4)).all(|b| f32::from_le_bytes(b.try_into().unwrap()).is_finite()) {
        return Err("setter rows: non-finite environment value".into());
    }
    Ok(Rows { sh, day, exposure })
}

/// Setter rows of the Blood Moor level biome at `clock`, without visual boxes, through `read`
/// (installed data paths such as `data/hd/env/biome/act1_outdoors.json`).
pub fn rows_at(read: &mut dyn FnMut(&str) -> env::Result<Vec<u8>>, clock: GameClock) -> Result<Rows> {
    let e = |e: env::Error| format!("setter rows environment: {e:?}");
    let biome_path = env::generated_room_biome(BLOOD_MOOR.0, BLOOD_MOOR.1).map_err(e)?;
    let data = EnvironmentData::load(&[biome_path], read).map_err(e)?;
    let biome = data.biomes.get(biome_path).ok_or_else(|| format!("setter rows: biome {biome_path} not loaded"))?;
    let (cycle, frac) = clock.cycle();
    let ctx = env::time_of_day_contexts(biome, &env::time_of_day_weights(cycle, frac)).map_err(e)?;
    let blended = env::blend(&data.profiles, &ctx, BoxFlags { global_lights: true, ibl: true }).map_err(e)?;
    pack(&blended, biome)
}

/// The retained-file replacement: Blood Moor rows at the capture clock from the installed game
/// under `root` (GameFiles storage when active, else `<root>/.local/extracted`).
pub fn installed(root: &Path) -> Result<Rows> {
    let mut read = env::file_reader(root.join(EXTRACTED_DATA));
    rows_at(&mut read, GameClock::at(CAPTURE_CLOCK.0, CAPTURE_CLOCK.1))
}

#[cfg(test)]
#[path = "setter_rows_tests.rs"]
mod tests;
