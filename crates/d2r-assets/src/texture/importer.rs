//! Original `.texture` -> RGBA8, the decode of the 862 builder's `texture()` step
//! (tools/Importer `image` = `EffectTexture.Load` / `TextureReader.Load(path, 1024)` + `Png.Write`), without the PNG step.
//!
//! Mip choice (Importer): the first mip whose larger dimension is <= 1024 (else the last mip).
//! Decode: BCnEncoder.NET 2.3.0 `DecodeRaw` rounding, established on the 44 orb PNGs (decoded pixels
//! equal, S/prep1130/tools/bcexp.py and the CPU test `orb_textures_equal_importer`):
//! * BC4 / BC5 / BC3-alpha: 8-value mode `(w0*a + w1*b + 3) / 7`, 6-value mode `(w0*a + w1*b + 2) / 5`
//!   (+ 0 and 255); BC4 -> (r, 0, 0, 255); BC5 (tag 65) -> (r, g, 0, 255) (Importer EffectTexture).
//! * BC1/BC3 colour: 565 endpoints expanded by bit replication, 4-colour mode `(2a + b) / 3` (floor);
//!   BC1 3-colour mode `(a + b) / 2` and transparent black (not exercised by the prepared sets).
//! * tag 31: the stored RGBA8 mip unchanged.
use crate::{Error, Result};

fn bad(s: impl std::fmt::Display) -> Error {
    Error(format!("prepared texture: {s}"))
}
fn i32_at(b: &[u8], at: usize) -> Result<i32> {
    b.get(at..at + 4).map(|x| i32::from_le_bytes(x.try_into().unwrap())).ok_or_else(|| bad("truncated"))
}

/// Decoded RGBA8 image.
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

fn bc4_palette(a: u32, b: u32) -> [u32; 8] {
    let mut p = [a, b, 0, 0, 0, 0, 0, 0];
    if a > b {
        for i in 0..6u32 {
            p[i as usize + 2] = ((6 - i) * a + (1 + i) * b + 3) / 7;
        }
    } else {
        for i in 0..4u32 {
            p[i as usize + 2] = ((4 - i) * a + (1 + i) * b + 2) / 5;
        }
        p[6] = 0;
        p[7] = 255;
    }
    p
}
fn bc4_block(blk: &[u8]) -> [u8; 16] {
    let p = bc4_palette(blk[0] as u32, blk[1] as u32);
    let mut bits = 0u64;
    for (i, b) in blk[2..8].iter().enumerate() {
        bits |= (*b as u64) << (8 * i);
    }
    std::array::from_fn(|i| p[((bits >> (3 * i)) & 7) as usize] as u8)
}
fn bc1_block(blk: &[u8], four: bool) -> [[u8; 4]; 16] {
    let c0 = u16::from_le_bytes([blk[0], blk[1]]) as u32;
    let c1 = u16::from_le_bytes([blk[2], blk[3]]) as u32;
    let e = |c: u32| [((c >> 11) << 3) | (c >> 13), (((c >> 5) & 63) << 2) | (((c >> 5) & 63) >> 4), ((c & 31) << 3) | ((c & 31) >> 2)];
    let (a, b) = (e(c0), e(c1));
    let mut pal = [[a[0], a[1], a[2], 255], [b[0], b[1], b[2], 255], [0; 4], [0; 4]];
    if four || c0 > c1 {
        pal[2] = [(2 * a[0] + b[0]) / 3, (2 * a[1] + b[1]) / 3, (2 * a[2] + b[2]) / 3, 255];
        pal[3] = [(a[0] + 2 * b[0]) / 3, (a[1] + 2 * b[1]) / 3, (a[2] + 2 * b[2]) / 3, 255];
    } else {
        pal[2] = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2, (a[2] + b[2]) / 2, 255];
        pal[3] = [0, 0, 0, 0];
    }
    let bits = u32::from_le_bytes(blk[4..8].try_into().unwrap());
    std::array::from_fn(|i| pal[((bits >> (2 * i)) & 3) as usize].map(|v| v as u8))
}

/// Importer mip selection + BCnEncoder-equivalent decode of one original `.texture`.
pub fn decode(bytes: &[u8], max_dimension: i32) -> Result<Rgba> {
    if bytes.len() < 44 || i32_at(bytes, 0)? as u32 != 0x2845443c {
        return Err(bad("unknown texture header"));
    }
    let format = u16::from_le_bytes([bytes[4], bytes[5]]);
    let (w0, h0, mips) = (i32_at(bytes, 8)?, i32_at(bytes, 12)?, i32_at(bytes, 28)?);
    if !(1..=32768).contains(&w0) || !(1..=32768).contains(&h0) || !(1..=16).contains(&mips) || bytes.len() < 36 + mips as usize * 8 {
        return Err(bad("invalid dimensions or mip count"));
    }
    let mut mip = 0;
    while mip + 1 < mips && (w0 >> mip).max(h0 >> mip) > max_dimension {
        mip += 1;
    }
    let (w, h) = ((w0 >> mip).max(1) as usize, (h0 >> mip).max(1) as usize);
    let entry = 36 + mip as usize * 8;
    let size = i32_at(bytes, entry)?;
    let offset = entry as i64 + 4 + i32_at(bytes, entry + 4)? as i64;
    if offset < 36 + mips as i64 * 8 || size <= 0 || offset + size as i64 > bytes.len() as i64 || w > 4096 || h > 4096 {
        return Err(bad("invalid mip range"));
    }
    let data = &bytes[offset as usize..offset as usize + size as usize];
    let blocks = w.div_ceil(4) * h.div_ceil(4);
    let mut out = vec![0u8; w * h * 4];
    let block_bytes = match format {
        31 => {
            if data.len() != w * h * 4 {
                return Err(bad("RGBA mip size"));
            }
            out.copy_from_slice(data);
            return Ok(Rgba { width: w as u32, height: h as u32, pixels: out });
        }
        57 | 58 | 63 => 8,
        61 | 62 | 65 => 16,
        f => return Err(bad(format!("texture format {f} not supported by the Importer path"))),
    };
    if data.len() != blocks * block_bytes {
        return Err(bad("compressed mip size"));
    }
    let bw = w.div_ceil(4);
    for (n, blk) in data.chunks_exact(block_bytes).enumerate() {
        let px: [[u8; 4]; 16] = match format {
            57 | 58 => bc1_block(blk, false),
            61 | 62 => {
                let a = bc4_block(&blk[..8]);
                let mut c = bc1_block(&blk[8..], true);
                for (p, a) in c.iter_mut().zip(a) {
                    p[3] = a;
                }
                c
            }
            63 => bc4_block(blk).map(|r| [r, 0, 0, 255]),
            _ => {
                let (r, g) = (bc4_block(&blk[..8]), bc4_block(&blk[8..]));
                std::array::from_fn(|i| [r[i], g[i], 0, 255])
            }
        };
        let (bx, by) = (n % bw, n / bw);
        for (i, p) in px.iter().enumerate() {
            let (x, y) = (bx * 4 + i % 4, by * 4 + i / 4);
            if x < w && y < h {
                out[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(p);
            }
        }
    }
    Ok(Rgba { width: w as u32, height: h as u32, pixels: out })
}
