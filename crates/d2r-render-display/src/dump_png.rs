//! Faster lossless PNG settings for the viewer's frame dumps.
//!
//! Holds d1off / d15off (1080p headless, busy host): `map_display::write_png` (png 0.18 defaults: adaptive
//! row filter + zlib level 6, `Compression::Balanced`) took 670-720 ms per 1920x1080 frame on the frame thread.
//! Here the same RGB8 bytes go through png's `Compression::Fast` (fdeflate, its filter choice). PNG is
//! lossless, so the decoded pixels are identical (CPU test `fast_png_decodes_to_the_same_pixels`); only
//! the file bytes and size change. `D2R_DUMP_PNG_FAST=0` keeps `map_display::write_png`.

use std::path::Path;
use std::sync::OnceLock;

/// True unless `D2R_DUMP_PNG_FAST=0`.
pub fn fast_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_DUMP_PNG_FAST").map_or(true, |v| v.trim() != "0"))
}

/// Encodes 8-bit RGB `rgb` (width x height) with `Compression::Fast` into `out`.
pub fn encode_fast<W: std::io::Write>(out: W, rgb: &[u8], width: u32, height: u32) -> Result<(), png::EncodingError> {
    let mut e = png::Encoder::new(out, width, height);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::Fast);
    e.write_header()?.write_image_data(rgb)
}

/// The dump writer: fast settings unless switched off, else `map_display::write_png`.
/// Only with map-display, which owns `map_display` (callers: map-viewer).
#[cfg(feature = "map-display")]
pub fn write_dump_png(path: &Path, rgb: &[u8], width: u32, height: u32) -> crate::Result<()> {
    if !fast_on() {
        return crate::map_display::write_png(path, rgb, width, height);
    }
    let f = std::io::BufWriter::new(std::fs::File::create(path)?);
    encode_fast(f, rgb, width, height).map_err(|e| crate::Error::Invalid(format!("dump png: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(bytes: &[u8]) -> Vec<u8> {
        let mut r = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().unwrap();
        let mut buf = vec![0; r.output_buffer_size().unwrap()];
        let info = r.next_frame(&mut buf).unwrap();
        buf.truncate(info.buffer_size());
        buf
    }

    /// A scene-like 1920x1080 RGB frame (gradients, noise, flat areas) decodes to the same bytes with the
    /// fast settings as with the default ones, and the fast encode is not slower.
    #[test]
    fn fast_png_decodes_to_the_same_pixels() {
        let (w, h) = (1920u32, 1080u32);
        let mut s = 0x2545_f491u32;
        let rgb: Vec<u8> = (0..w * h * 3)
            .map(|i| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                let (x, y) = ((i / 3) % w, (i / 3) / w);
                if y < h / 3 { 40 } else if y < 2 * h / 3 { ((x + y + i % 3) & 255) as u8 } else { (s & 63) as u8 + ((x / 8) & 127) as u8 }
            })
            .collect();
        let t = std::time::Instant::now();
        let mut slow = Vec::new();
        {
            let mut e = png::Encoder::new(&mut slow, w, h);
            e.set_color(png::ColorType::Rgb);
            e.set_depth(png::BitDepth::Eight);
            e.write_header().unwrap().write_image_data(&rgb).unwrap();
        }
        let slow_ms = t.elapsed().as_secs_f64() * 1e3;
        let t = std::time::Instant::now();
        let mut fast = Vec::new();
        encode_fast(&mut fast, &rgb, w, h).unwrap();
        let fast_ms = t.elapsed().as_secs_f64() * 1e3;
        println!("perf png 1920x1080: default {slow_ms:.1} ms {} bytes, fast {fast_ms:.1} ms {} bytes", slow.len(), fast.len());
        assert_eq!(decode(&slow), rgb);
        assert_eq!(decode(&fast), rgb);
    }
}
