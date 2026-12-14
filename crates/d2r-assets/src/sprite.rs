//! skills: decoder for the original D2R HD UI sprite strips (`SpA1`, `*.sprite`).
//!
//! Source format (read from the installed files, e.g.
//! `data/hd/global/ui/spells/sorceress/soskillicon.sprite`; CPU test evidence, not a traced
//! engine binding): a 40-byte little-endian header `<u32 magic 'SpA1', u16 version, u16 frame
//! width, u32 strip width, u32 height, u32 0, u32 frame count, u32 0, u32 0, u32 data bytes,
//! u32 4>` followed by one uncompressed RGBA8 strip `strip width x height`. Frames sit side by
//! side at a stride of `strip width / frame count` pixels (132 for the 130-pixel skill icons:
//! two gutter pixels), so frame `i` starts at x = `i * stride`.
//!
//! The version field is the `.texture` format tag (`texture.rs`): 31 RGBA8 (most UI
//! sheets), 57/58 BC1 and 61/62 BC3, the strip then stored as 4 x 4 blocks row by row. CPU test evidence: the HD
//! loading panel `data/hd/global/ui/loading/loadingscreen_blank.sprite` is version 61, 10 frames of 1600 x 1080 on a
//! 16040 x 1080 strip with 17323200 data bytes = 4010 x 270 blocks of 16 bytes (BC3). [`strip_rgba`] decodes them with
//! the texture decoder (bcdec-derived); the linear/sRGB tag pairs give the same bytes, the view is the renderer's.
//! Other versions are decoded as RGBA with a warning (never refused).
use crate::{Error, Result};

pub const MAGIC: u32 = 0x3141_7053; // "SpA1"
pub const HEADER: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpriteHeader {
    pub version: u16,
    pub frame_width: u32,
    pub strip_width: u32,
    pub height: u32,
    pub frames: u32,
    pub data_bytes: u32,
}

impl SpriteHeader {
    /// `Some(true)` BC3, `Some(false)` BC1, `None` RGBA8 (the version is the texture format tag).
    pub fn block(&self) -> Option<bool> {
        match self.version {
            57 | 58 => Some(false),
            61 | 62 => Some(true),
            _ => None,
        }
    }

    /// Horizontal distance between frame origins in the strip.
    pub fn stride(&self) -> u32 {
        self.strip_width / self.frames.max(1)
    }
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

pub fn header(bytes: &[u8]) -> Result<SpriteHeader> {
    if bytes.len() < HEADER {
        return Err(Error(format!("sprite: {} bytes, header needs {HEADER}", bytes.len())));
    }
    if u32_at(bytes, 0) != MAGIC {
        return Err(Error(format!("sprite: magic 0x{:08x} is not SpA1", u32_at(bytes, 0))));
    }
    let h = SpriteHeader {
        version: u16::from_le_bytes([bytes[4], bytes[5]]),
        frame_width: u16::from_le_bytes([bytes[6], bytes[7]]) as u32,
        strip_width: u32_at(bytes, 8),
        height: u32_at(bytes, 12),
        frames: u32_at(bytes, 20),
        data_bytes: u32_at(bytes, 32),
    };
    let need = match h.block() {
        Some(bc3) => h.strip_width.div_ceil(4) as usize * h.height.div_ceil(4) as usize * if bc3 { 16 } else { 8 },
        None => {
            if h.version != 31 {
                eprintln!("sprite: WARNING SpA1 version {} (31 RGBA8, 57/58 BC1, 61/62 BC3 known); decoded as RGBA8", h.version);
            }
            h.strip_width as usize * h.height as usize * 4
        }
    };
    if h.frames == 0 || h.frame_width == 0 || h.frame_width > h.stride() || bytes.len() < HEADER + need {
        return Err(Error(format!("sprite: inconsistent header {h:?} for {} bytes", bytes.len())));
    }
    Ok(h)
}

/// The whole strip as RGBA8 (`strip_width x height`, row-major): the stored bytes for RGBA8, the decoded
/// blocks for BC1/BC3.
pub fn strip_rgba(bytes: &[u8]) -> Result<(SpriteHeader, Vec<u8>)> {
    let h = header(bytes)?;
    let (w, hgt) = (h.strip_width as usize, h.height as usize);
    let Some(bc3) = h.block() else {
        return Ok((h, bytes[HEADER..HEADER + w * hgt * 4].to_vec()));
    };
    let size = if bc3 { 16 } else { 8 };
    let (bx, by) = (w.div_ceil(4), hgt.div_ceil(4));
    let mut out = vec![0u8; w * hgt * 4];
    let data = &bytes[HEADER..HEADER + bx * by * size];
    for (b, block) in data.chunks_exact(size).enumerate() {
        let (x, y) = ((b % bx) * 4, (b / bx) * 4);
        let px = crate::texture::decode_block(block, bc3);
        for py in 0..4.min(hgt - y) {
            let row = ((y + py) * w + x) * 4;
            let n = 4.min(w - x);
            for i in 0..n {
                out[row + i * 4..row + i * 4 + 4].copy_from_slice(&px[py * 4 + i]);
            }
        }
    }
    Ok((h, out))
}

/// Exact RGBA8 pixels of frame `frame` (`frame_width x height`, row-major, straight alpha as stored).
pub fn frame_rgba(bytes: &[u8], frame: u32) -> Result<(SpriteHeader, Vec<u8>)> {
    let h = header(bytes)?;
    if frame >= h.frames {
        return Err(Error(format!("sprite: frame {frame} out of {} frames", h.frames)));
    }
    let strip;
    let px = if h.block().is_some() {
        strip = strip_rgba(bytes)?.1;
        &strip[..]
    } else {
        &bytes[HEADER..]
    };
    let (w, sw, x0) = (h.frame_width as usize, h.strip_width as usize, (frame * h.stride()) as usize);
    let mut out = Vec::with_capacity(w * h.height as usize * 4);
    for y in 0..h.height as usize {
        let row = (y * sw + x0) * 4;
        out.extend_from_slice(&px[row..row + w * 4]);
    }
    Ok((h, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthetic strip with the real header layout: 3 frames of 2x2 on a stride of 3.
    fn strip() -> Vec<u8> {
        let (fw, sw, hgt, n) = (2u16, 9u32, 2u32, 3u32);
        let mut b = Vec::new();
        b.extend_from_slice(&MAGIC.to_le_bytes());
        b.extend_from_slice(&31u16.to_le_bytes());
        b.extend_from_slice(&fw.to_le_bytes());
        for v in [sw, hgt, 0, n, 0, 0, sw * hgt * 4, 4] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(b.len(), HEADER);
        for y in 0..hgt {
            for x in 0..sw {
                b.extend_from_slice(&[x as u8, y as u8, 7, 255]);
            }
        }
        b
    }

    #[test]
    fn header_and_stride() {
        let h = header(&strip()).unwrap();
        assert_eq!((h.frame_width, h.strip_width, h.height, h.frames, h.stride()), (2, 9, 2, 3, 3));
    }

    #[test]
    fn frame_crop_uses_stride_not_width() {
        let (_, px) = frame_rgba(&strip(), 2).unwrap();
        // frame 2 starts at x = 6 (stride 3), not 4 (width 2).
        assert_eq!(px, vec![6, 0, 7, 255, 7, 0, 7, 255, 6, 1, 7, 255, 7, 1, 7, 255]);
        assert!(frame_rgba(&strip(), 3).is_err());
    }

    /// A BC3 strip (version 61) of two 4 x 4 frames; block 1 is solid colour 1 with alpha 255.
    #[test]
    fn bc3_strip_decodes_per_block() {
        let mut b = Vec::new();
        b.extend_from_slice(&MAGIC.to_le_bytes());
        b.extend_from_slice(&61u16.to_le_bytes());
        b.extend_from_slice(&4u16.to_le_bytes());
        for v in [8u32, 4, 0, 2, 0, 0, 32, 4] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&[0u8; 16]);
        // alpha endpoints 255/255, colour endpoints 0xffff (white) / 0xffff, all indices 0
        b.extend_from_slice(&[255, 255, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0]);
        let h = header(&b).unwrap();
        assert_eq!((h.block(), h.frames, h.stride()), (Some(true), 2, 4));
        let (_, px) = strip_rgba(&b).unwrap();
        assert_eq!(px.len(), 8 * 4 * 4);
        assert_eq!(&px[0..4], &[0, 0, 0, 0]);
        assert_eq!(&px[16..20], &[255, 255, 255, 255]);
        let (_, f1) = frame_rgba(&b, 1).unwrap();
        assert!(f1.chunks_exact(4).all(|p| p == [255, 255, 255, 255]));
        b.truncate(b.len() - 1);
        assert!(header(&b).is_err(), "a short BC3 payload is refused");
    }

    #[test]
    fn rejects_other_magic() {
        let mut b = strip();
        b[0] = 0;
        assert!(header(&b).is_err());
    }

    /// Installed-file check on the game files (`D2R_GAME_FILES`).
    #[test]
    fn installed_sorceress_sheet() {
        let b = crate::gamefiles::require().read("data/hd/global/ui/spells/sorceress/soskillicon.sprite").unwrap();
        let h = header(&b).unwrap();
        assert_eq!((h.frame_width, h.height, h.frames, h.stride()), (130, 130, 60, 132));
        let (_, px) = frame_rgba(&b, 22).unwrap();
        assert_eq!(px.len(), 130 * 130 * 4);
        assert!(px.chunks_exact(4).any(|p| p[3] > 0), "Fire Ball frame 22 is not empty");
    }
}
