//! The absolute act tile frame of the terrain composite.
//!
//! The original `cs_terrain_composite_c` (ours runs its DXIL) builds every layer's albedo and noise
//! uv from the absolute tile in CB7 row 0 (`tile * 0.5 * NoiseScale + NoiseOffset`) and the stamp
//! transform from the absolute world `tile * 10`. Our ring packet puts `world::ORIGIN_TILE` (1024) +
//! plan tile there; the game's frame is the act tile (HD world = 2 x global subtile). With
//! non-integer NoiseScale periods the ground textures and the noise that drives the t36 layer map
//! otherwise differ from the game at the same place.
//!
//! Default: the act frame, with the shift `act tile - (1024 + plan tile)` taken from the loaded plan
//! ([`set_act_offset_tiles`], called by the host with the plan's act - plan tiles). The shift is added
//! to CB7 row 0 .xy of every ring tile, and each stamp's translation (rows 16 .xz) moves by
//! `-(A * dx + B * dz) * 10` so the stamps stay where they are. The decal branch (rows 2, 5, 7, 8) is
//! unused in ours and left alone. The grass/Clutter placement frame is separate (`d2r-render`
//! grass_frame).
//!
//! `D2R_GAME_FRAME=0` keeps the plan frame; `D2R_GAME_FRAME=dx,dz` (tiles) forces a shift.
use super::terrain_cache::TILE_RECORD_BYTES;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// Plan-frame / explicit-shift switch.
pub const GAME_FRAME_ENV: &str = "D2R_GAME_FRAME";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Auto,
    Off,
    Explicit([i32; 2]),
}

fn parse_mode(v: Option<&str>) -> Mode {
    let Some(v) = v.map(str::trim).filter(|v| !v.is_empty()) else { return Mode::Auto };
    if v == "0" {
        return Mode::Off;
    }
    let mut it = v.split(',').map(|s| s.trim().parse::<i32>());
    match (it.next(), it.next(), it.next()) {
        (Some(Ok(x)), Some(Ok(z)), None) => Mode::Explicit([x, z]),
        _ => {
            eprintln!("[game frame] {GAME_FRAME_ENV}={v:?} ignored (expected 0 or dx,dz in tiles); act frame from the plan");
            Mode::Auto
        }
    }
}

fn mode() -> Mode {
    static M: OnceLock<Mode> = OnceLock::new();
    *M.get_or_init(|| parse_mode(std::env::var(GAME_FRAME_ENV).ok().as_deref()))
}

/// The plan's (act tile - plan tile), packed (x in the low 32 bits); u64::MAX = unknown.
static ACT_OFFSET: AtomicU64 = AtomicU64::new(u64::MAX);

/// The loaded plan's act - plan tile offset (the host calls this before the first ring tile is built).
pub fn set_act_offset_tiles(d: [i32; 2]) {
    ACT_OFFSET.store(u64::from(d[0] as u32) | (u64::from(d[1] as u32) << 32), Ordering::SeqCst);
}

/// Forgets the act offset (a plan without act levels): the composite stays in the plan frame.
pub fn clear_act_offset() {
    ACT_OFFSET.store(u64::MAX, Ordering::SeqCst);
}

/// The composite shift for an act - plan offset: ours writes `ORIGIN_TILE + plan tile`.
pub fn shift_for(act_minus_plan: [i32; 2]) -> [i32; 2] {
    let o = super::world::ORIGIN_TILE;
    [act_minus_plan[0] - o[0] as i32, act_minus_plan[1] - o[1] as i32]
}

/// The tile shift in effect (None = plan frame: switched off, or no act offset known).
pub fn shift() -> Option<[i32; 2]> {
    match mode() {
        Mode::Off => None,
        Mode::Explicit(d) => Some(d),
        Mode::Auto => {
            let p = ACT_OFFSET.load(Ordering::SeqCst);
            (p != u64::MAX).then(|| shift_for([p as u32 as i32, (p >> 32) as u32 as i32]))
        }
    }
}

/// One status line for the viewer log.
pub fn status() -> String {
    match (mode(), shift()) {
        (Mode::Off, _) => format!("game frame: OFF ({GAME_FRAME_ENV}=0): terrain composite in the plan frame"),
        (Mode::Explicit(d), _) => format!("game frame: EXPLICIT shift {d:?} tiles ({GAME_FRAME_ENV})"),
        (Mode::Auto, Some(d)) => format!("game frame: ON, terrain composite in the act tile frame, shift {d:?} tiles ({GAME_FRAME_ENV}=0 = plan frame)"),
        (Mode::Auto, None) => "game frame: ON, no act offset known (plan frame)".into(),
    }
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn put_f32(b: &mut [u8], at: usize, v: f32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// Applies the shift to one finished ring tile record (CB7 layout, 400 bytes).
pub fn apply(b: &mut [u8; TILE_RECORD_BYTES]) {
    let Some(d) = shift() else { return };
    apply_shift(b, d);
}

pub(crate) fn apply_shift(b: &mut [u8; TILE_RECORD_BYTES], d: [i32; 2]) {
    for (i, di) in d.into_iter().enumerate() {
        let at = i * 4;
        let v = i32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        b[at..at + 4].copy_from_slice(&(v + di).to_le_bytes());
    }
    // Stamp record = CB7 rows 9..23 (bytes 144..384); count at row 9 .x; stamp j = rows 10+7j..16+7j.
    let n = u32::from_le_bytes(b[144..148].try_into().unwrap()) as usize;
    let (wx, wz) = (d[0] as f32 * 10.0, d[1] as f32 * 10.0);
    for j in 0..n.min(2) {
        let row = |r: usize| (r + 7 * j) * 16;
        for c in [0usize, 8] {
            let a = f32_at(b, row(13) + c);
            let bb = f32_at(b, row(15) + c);
            let t = f32_at(b, row(16) + c);
            put_f32(b, row(16) + c, t - (a * wx + bb * wz));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_and_shift() {
        assert_eq!(parse_mode(None), Mode::Auto);
        assert_eq!(parse_mode(Some("")), Mode::Auto);
        assert_eq!(parse_mode(Some("0")), Mode::Off);
        assert_eq!(parse_mode(Some("40,56")), Mode::Explicit([40, 56]));
        assert_eq!(parse_mode(Some("x")), Mode::Auto);
        // Seed 3101: act - plan (1064, 1080) -> (40, 56); seed 518106277: (880, 968) -> (-144, -56).
        assert_eq!(shift_for([1064, 1080]), [40, 56]);
        assert_eq!(shift_for([880, 968]), [-144, -56]);
    }

    #[test]
    fn stamp_stays_in_place() {
        let mut b = [0u8; TILE_RECORD_BYTES];
        b[0..4].copy_from_slice(&1093i32.to_le_bytes());
        b[4..8].copy_from_slice(&1064i32.to_le_bytes());
        b[144..148].copy_from_slice(&1u32.to_le_bytes());
        let (a, bb, t) = ([0.01f32, 0.002], [-0.003f32, 0.02], [-11.0f32, -21.5]);
        for c in 0..2 {
            put_f32(&mut b, 13 * 16 + c * 8, a[c]);
            put_f32(&mut b, 15 * 16 + c * 8, bb[c]);
            put_f32(&mut b, 16 * 16 + c * 8, t[c]);
        }
        let eval = |b: &[u8; TILE_RECORD_BYTES], lx: f32, lz: f32| {
            let x = i32::from_le_bytes(b[0..4].try_into().unwrap()) as f32 * 10.0 + lx;
            let z = i32::from_le_bytes(b[4..8].try_into().unwrap()) as f32 * 10.0 + lz;
            [0, 8].map(|c| f32_at(b, 13 * 16 + c) * x + f32_at(b, 15 * 16 + c) * z + f32_at(b, 16 * 16 + c))
        };
        let before = eval(&b, 3.0, 7.0);
        apply_shift(&mut b, [40, 56]);
        assert_eq!(i32::from_le_bytes(b[0..4].try_into().unwrap()), 1133);
        assert_eq!(i32::from_le_bytes(b[4..8].try_into().unwrap()), 1120);
        let after = eval(&b, 3.0, 7.0);
        for c in 0..2 {
            assert!((before[c] - after[c]).abs() < 1e-4, "{before:?} {after:?}");
        }
    }
}
