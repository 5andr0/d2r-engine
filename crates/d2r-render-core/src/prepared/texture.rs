//! Original `.texture` -> RGBA8 PNG, the conversion of the 862 builder's `texture()` step
//! (tools/Importer `image` = `EffectTexture.Load` / `TextureReader.Load(path, 1024)` + `Png.Write`).
//!
//! The decode ([`decode`], [`Rgba`]) is [`d2r_assets::texture::importer`].
//!
//! PNG bytes are not the Importer's (.NET ZLibStream Fastest); the decoded pixels are. The runtime reads
//! only the decoded pixels (particle_gpu `decode`).
pub use d2r_assets::texture::importer::{Rgba, decode};
use d2r_assets::{Error, Result};

fn bad(s: impl std::fmt::Display) -> Error {
    Error(format!("prepared texture: {s}"))
}

/// RGBA8 PNG (colour type 6, 8 bit) like the Importer's `Png.Write`.
pub fn png(img: &Rgba) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, img.width, img.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut w = enc.write_header().map_err(bad)?;
        w.write_image_data(&img.pixels).map_err(bad)?;
        w.finish().map_err(bad)?;
    }
    Ok(out)
}

/// Decoded RGBA8 pixels of a PNG (8-bit RGBA only), for equality checks.
pub fn png_pixels(bytes: &[u8]) -> Result<Rgba> {
    let dec = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut r = dec.read_info().map_err(bad)?;
    let mut buf = vec![0; r.output_buffer_size().ok_or_else(|| bad("png size"))?];
    let info = r.next_frame(&mut buf).map_err(bad)?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err(bad("expected RGBA8 PNG"));
    }
    buf.truncate(info.buffer_size());
    Ok(Rgba { width: info.width, height: info.height, pixels: buf })
}
