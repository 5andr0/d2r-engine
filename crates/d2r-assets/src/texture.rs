//! Stored original mip payloads, ready for GPU compressed uploads. No gamma conversion.
pub mod importer;
pub mod quality;
pub use quality::TextureQuality;
use crate::{Result, require, u32_at};
use std::sync::Arc;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Rgba8,
    Bc1,
    Bc3,
    /// Original tag63, single-channel BC4_UNORM. Raw compressed mips only.
    Bc4,
    /// liquid: original tag65, two-channel BC5_UNORM (typed table entry 65 = DXGI 83, typed SRV 83). Raw compressed
    /// mips only.
    Bc5,
}
impl Format {
    pub fn block_dimensions(self) -> (u32, u32) {
        match self {
            Self::Rgba8 => (1, 1),
            Self::Bc1 | Self::Bc3 | Self::Bc4 | Self::Bc5 => (4, 4),
        }
    }
    pub fn block_bytes(self) -> u32 {
        match self {
            Self::Rgba8 => 4,
            Self::Bc1 | Self::Bc4 => 8,
            Self::Bc3 | Self::Bc5 => 16,
        }
    }
    fn mip_bytes(self, width: u32, height: u32) -> u64 {
        let (x, y) = self.block_dimensions();
        width.div_ceil(x) as u64 * height.div_ceil(y) as u64 * self.block_bytes() as u64
    }
}
/// Source view semantics, independent of any GPU API or actual device support.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceViewFormat {
    Rgba8Unorm,
    Bc1RgbaUnorm,
    Bc1RgbaUnormSrgb,
    Bc3RgbaUnorm,
    Bc3RgbaUnormSrgb,
    Bc4RUnorm,
    Bc5RgUnorm,
}
impl SourceViewFormat {
    pub fn dxgi_format(self) -> u32 {
        match self {
            Self::Rgba8Unorm => 28,
            Self::Bc1RgbaUnorm => 71,
            Self::Bc1RgbaUnormSrgb => 72,
            Self::Bc3RgbaUnorm => 77,
            Self::Bc3RgbaUnormSrgb => 78,
            Self::Bc4RUnorm => 80,
            Self::Bc5RgUnorm => 83,
        }
    }
}
#[derive(Clone, Debug)]
pub struct Mip {
    pub width: u32,
    pub height: u32,
    pub bytes: Arc<[u8]>,
}
#[derive(Clone, Debug)]
pub struct Texture {
    pub source_format: u32,
    pub format: Format,
    pub width: u32,
    pub height: u32,
    pub mips: Vec<Mip>,
}
impl Texture {
    /// Exact original tag-to-view mapping. No sRGB override or channel swizzle.
    pub fn source_view_format(&self) -> Result<SourceViewFormat> {
        Ok(match (self.source_format, self.format) {
            (31, Format::Rgba8) => SourceViewFormat::Rgba8Unorm,
            (57, Format::Bc1) => SourceViewFormat::Bc1RgbaUnorm,
            (58, Format::Bc1) => SourceViewFormat::Bc1RgbaUnormSrgb,
            (61, Format::Bc3) => SourceViewFormat::Bc3RgbaUnorm,
            (62, Format::Bc3) => SourceViewFormat::Bc3RgbaUnormSrgb,
            (63, Format::Bc4) => SourceViewFormat::Bc4RUnorm,
            (65, Format::Bc5) => SourceViewFormat::Bc5RgUnorm,
            _ => {
                return Err(crate::Error(
                    "Original texture tag/typed format mismatch or unsupported view".into(),
                ));
            }
        })
    }
    /// Scalar decode matching retained MIT bcdec80859ed3 interpolation rounding.
    pub fn rgba8(&self, mip: usize) -> Result<Vec<u8>> {
        if matches!(self.format, Format::Bc4 | Format::Bc5) {
            return Err(crate::Error(
                "BC4/BC5 raw mip admission only; RGBA conversion unsupported".into(),
            ));
        }
        let mip = self
            .mips
            .get(mip)
            .ok_or_else(|| crate::Error("Texture mip index outside source".into()))?;
        require(
            mip.width > 0 && mip.height > 0 && mip.width <= 8192 && mip.height <= 8192,
            "Decoded texture mip exceeds 8192",
        )?;
        let expected = self.format.mip_bytes(mip.width, mip.height);
        require(
            mip.bytes.len() as u64 == expected,
            "Texture mip payload length mismatch",
        )?;
        if self.format == Format::Rgba8 {
            return Ok(mip.bytes.to_vec());
        }
        let mut output = vec![0; mip.width as usize * mip.height as usize * 4];
        let stride = if self.format == Format::Bc1 { 8 } else { 16 };
        let bx = mip.width.div_ceil(4);
        for y in 0..mip.height.div_ceil(4) {
            for x in 0..bx {
                let at = (y * bx + x) as usize * stride;
                let block = &mip.bytes[at..at + stride];
                let pixels = decode_block(block, self.format == Format::Bc3);
                for py in 0..4 {
                    for px in 0..4 {
                        if y * 4 + py >= mip.height || x * 4 + px >= mip.width {
                            continue;
                        }
                        let dest = (((y * 4 + py) * mip.width + x * 4 + px) * 4) as usize;
                        output[dest..dest + 4].copy_from_slice(&pixels[(py * 4 + px) as usize]);
                    }
                }
            }
        }
        Ok(output)
    }
}
// Derived from iOrange/bcdec, MIT, revision80859ed3. License in codec/BCDEC-LICENSE.
/// Also used by `sprite` for block-compressed `SpA1` strips.
pub(crate) fn decode_block(block: &[u8], bc3: bool) -> [[u8; 4]; 16] {
    let color = if bc3 { &block[8..] } else { block };
    let c0 = u16::from_le_bytes(color[..2].try_into().unwrap()) as u32;
    let c1 = u16::from_le_bytes(color[2..4].try_into().unwrap()) as u32;
    let a = [(c0 >> 11) & 31, (c0 >> 5) & 63, c0 & 31];
    let b = [(c1 >> 11) & 31, (c1 >> 5) & 63, c1 & 31];
    let mut palette = [[0u8; 4]; 4];
    for i in 0..2 {
        let c = if i == 0 { a } else { b };
        palette[i] = [
            ((c[0] * 527 + 23) >> 6) as u8,
            ((c[1] * 259 + 33) >> 6) as u8,
            ((c[2] * 527 + 23) >> 6) as u8,
            255,
        ];
    }
    if c0 > c1 || bc3 {
        for i in 0..2 {
            let left = 2 - i as u32;
            let right = 1 + i as u32;
            let r = left * a[0] + right * b[0];
            let g = left * a[1] + right * b[1];
            let bl = left * a[2] + right * b[2];
            palette[i + 2] = [
                ((r * 351 + 61) >> 7) as u8,
                ((g * 2763 + 1039) >> 11) as u8,
                ((bl * 351 + 61) >> 7) as u8,
                255,
            ];
        }
    } else {
        palette[2] = [
            (((a[0] + b[0]) * 1053 + 125) >> 8) as u8,
            (((a[1] + b[1]) * 4145 + 1019) >> 11) as u8,
            (((a[2] + b[2]) * 1053 + 125) >> 8) as u8,
            255,
        ];
    }
    let mut indices = u32::from_le_bytes(color[4..8].try_into().unwrap());
    let mut output = [[0; 4]; 16];
    for p in &mut output {
        *p = palette[(indices & 3) as usize];
        indices >>= 2;
    }
    if bc3 {
        let raw = u64::from_le_bytes(block[..8].try_into().unwrap());
        let a = (raw & 255) as u32;
        let b = ((raw >> 8) & 255) as u32;
        let mut alpha = [a, b, 0, 0, 0, 0, 0, 0];
        if a > b {
            for i in 0..6 {
                alpha[i + 2] = ((6 - i as u32) * a + (1 + i as u32) * b) / 7;
            }
        } else {
            for i in 0..4 {
                alpha[i + 2] = ((4 - i as u32) * a + (1 + i as u32) * b) / 5;
            }
            alpha[7] = 255;
        }
        let mut indices = raw >> 16;
        for p in &mut output {
            p[3] = alpha[(indices & 7) as usize] as u8;
            indices >>= 3;
        }
    }
    output
}
pub fn read_texture(bytes: &[u8]) -> Result<Texture> {
    read_texture_levels(bytes, |_, _, _, _| 0)
}

/// [`read_texture`] that keeps no bytes for the stored levels below
/// `first(width, height, levels, format)`. Every level is still validated exactly as by `read_texture`; a
/// skipped level keeps its width and height and holds an empty shared slice, so the texture's width, height
/// and mip count stay the original file's. For owners whose every consumer selects the same first level
/// before a GPU upload (Texture Quality); such a texture must never be uploaded whole. At least the last
/// level always keeps its bytes.
pub fn read_texture_levels(bytes: &[u8], first: impl FnOnce(u32, u32, usize, Format) -> usize) -> Result<Texture> {
    require(
        bytes.len() >= 44 && u32_at(bytes, 0)? == 0x2845443c,
        "Unknown original texture header",
    )?;
    let source_format = u32_at(bytes, 4)? & 65535;
    let width = u32_at(bytes, 8)?;
    let height = u32_at(bytes, 12)?;
    let levels = u32_at(bytes, 28)?;
    require(
        width > 0 && height > 0 && width <= 32768 && height <= 32768 && levels > 0 && levels <= 16,
        "Invalid texture dimensions/mips",
    )?;
    let format = match source_format {
        31 => Format::Rgba8,
        57 | 58 => Format::Bc1,
        61 | 62 => Format::Bc3,
        63 => Format::Bc4,
        65 => Format::Bc5,
        _ => {
            return Err(crate::Error(format!(
                "Unsupported original texture format {source_format}"
            )));
        }
    };
    require(
        36 + levels as usize * 8 <= bytes.len(),
        "Truncated mip table",
    )?;
    let first = first(width, height, levels as usize, format).min(levels as usize - 1);
    let skipped: Arc<[u8]> = Arc::from(&[][..]);
    let mut mips = vec![];
    for mip in 0..levels {
        let size = u32_at(bytes, 36 + mip as usize * 8)? as usize;
        let relative = u32_at(bytes, 40 + mip as usize * 8)? as i32 as i64;
        let offset = 40 + mip as i64 * 8 + relative;
        let w = (width >> mip).max(1);
        let h = (height >> mip).max(1);
        require(
            offset >= 36 + levels as i64 * 8
                && offset as usize <= bytes.len()
                && size <= bytes.len() - offset as usize,
            "Invalid texture mip range",
        )?;
        let expected = format.mip_bytes(w, h);
        require(
            expected <= 256 * 1024 * 1024 && size as u64 == expected,
            "Texture mip length/limit mismatch",
        )?;
        mips.push(Mip {
            width: w,
            height: h,
            bytes: if (mip as usize) < first {
                skipped.clone()
            } else {
                Arc::from(&bytes[offset as usize..offset as usize + size])
            },
        });
    }
    Ok(Texture {
        source_format,
        format,
        width,
        height,
        mips,
    })
}
