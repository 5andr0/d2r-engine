//! Bounded decoders for the retained host packet formats (not original game
//! container formats). Payloads remain ranges in the caller's immutable input.
use byteorder::{LittleEndian, ReadBytesExt};
use std::io::{Read, Seek, SeekFrom};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("packet I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("unsupported or malformed packet: {0}")]
    Invalid(&'static str),
}
type Result<T> = std::result::Result<T, Error>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub offset: u64,
    pub bytes: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Rgba8Unorm,
    Rgba8Srgb,
    Rgba32Float,
    /// bank_template A5: one 32-bit float per texel (grass t41 height, DXGI 41).
    R32Float,
    /// Stored BC blocks of the game files (terrain_packet): DXGI 77 / 78 / 80.
    Bc3Unorm,
    Bc3Srgb,
    Bc4Unorm,
}

/// Composite-packet format word: 0 RGBA8 UNORM, 1 RGBA8 sRGB, 77 BC3_UNORM,
/// 78 BC3_UNORM_SRGB, 80 BC4_UNORM (DXGI numbering, the game's array formats).
pub fn word_format(word: u32) -> Option<Format> {
    Some(match word {
        0 => Format::Rgba8Unorm,
        1 => Format::Rgba8Srgb,
        77 => Format::Bc3Unorm,
        78 => Format::Bc3Srgb,
        80 => Format::Bc4Unorm,
        _ => return None,
    })
}

/// Bytes of one `w` x `h` level in format word `word` (BC: 4x4 blocks of 16 / 8 bytes,
/// partial blocks rounded up), `None` for an unknown word.
pub fn level_bytes(word: u32, w: u32, h: u32) -> Option<u64> {
    let blocks = u64::from(w.div_ceil(4)) * u64::from(h.div_ceil(4));
    Some(match word_format(word)? {
        Format::Rgba8Unorm | Format::Rgba8Srgb => u64::from(w) * u64::from(h) * 4,
        Format::Bc3Unorm | Format::Bc3Srgb => blocks * 16,
        Format::Bc4Unorm => blocks * 8,
        Format::Rgba32Float | Format::R32Float => return None,
    })
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Texture2d,
    Texture2dArray,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Texture {
    pub slot: u32,
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    pub mips: u32,
    pub format: Format,
    pub view: View,
    /// Layer-major, mip-minor, exactly as serialized.
    pub subresources: Vec<Span>,
}
#[derive(Debug)]
pub struct CompositeInput {
    pub width: u32,
    pub height: u32,
    pub cb4: [u8; 672],
    pub cb7: [u8; 400],
    pub textures: Vec<Texture>,
    pub tiles: Vec<[u8; 400]>,
    pub bytes: u64,
}
#[derive(Debug)]
pub struct GrassInput {
    pub width: u32,
    pub height: u32,
    pub count: u32,
    /// CB10, CB3, CB11, CB2 in packet order. No interpretation as final height.
    pub constants: Vec<u8>,
    pub textures: Vec<Texture>,
    pub bytes: u64,
}
struct Parser<'a, R> {
    input: &'a mut R,
    end: u64,
}
impl<R: Read + Seek> Parser<'_, R> {
    fn u32(&mut self) -> Result<u32> {
        Ok(self.input.read_u32::<LittleEndian>()?)
    }
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut b = [0; N];
        self.input.read_exact(&mut b)?;
        Ok(b)
    }
    fn skip(&mut self, n: u64) -> Result<Span> {
        let at = self.input.stream_position()?;
        let end = at.checked_add(n).ok_or(Error::Invalid("range overflow"))?;
        if end > self.end {
            return Err(Error::Invalid("truncated payload"));
        }
        self.input.seek(SeekFrom::Start(end))?;
        Ok(Span {
            offset: at,
            bytes: n,
        })
    }
    fn finish(&mut self) -> Result<()> {
        if self.input.stream_position()? != self.end {
            return Err(Error::Invalid("trailing bytes"));
        }
        Ok(())
    }
}
fn parser<R: Read + Seek>(r: &mut R) -> Result<Parser<'_, R>> {
    let end = r.seek(SeekFrom::End(0))?;
    if end > 2_147_483_648 {
        return Err(Error::Invalid("packet exceeds domain limit"));
    }
    r.seek(SeekFrom::Start(0))?;
    Ok(Parser { input: r, end })
}
fn dimensions(w: u32, h: u32, layers: u32, mips: u32) -> Result<()> {
    if w == 0
        || h == 0
        || w > 16384
        || h > 16384
        || layers == 0
        || layers > 2048
        || mips == 0
        || mips > (32 - w.max(h).leading_zeros())
    {
        return Err(Error::Invalid("texture dimensions/mips"));
    }
    Ok(())
}
pub fn composite<R: Read + Seek>(r: &mut R) -> Result<CompositeInput> {
    let mut p = parser(r)?;
    if p.bytes::<8>()? != *b"BMTC1101" {
        return Err(Error::Invalid("BMTC1101 magic"));
    }
    let (width, height) = (p.u32()?, p.u32()?);
    if (width, height) != (2304, 2304) {
        return Err(Error::Invalid("composite extent"));
    }
    let cb4 = p.bytes()?;
    let cb7 = p.bytes()?;
    let count = p.u32()?;
    if count == 0 || count > 8 {
        return Err(Error::Invalid("composite texture count"));
    }
    let mut textures: Vec<Texture> = Vec::new();
    for _ in 0..count {
        let (slot, w, h, layers, mips, srgb) =
            (p.u32()?, p.u32()?, p.u32()?, p.u32()?, p.u32()?, p.u32()?);
        dimensions(w, h, layers, mips)?;
        let Some(format) = word_format(srgb).filter(|_| slot <= 34 && !textures.iter().any(|t| t.slot == slot)) else {
            return Err(Error::Invalid("slot alias or format"));
        };
        let mut subresources = Vec::new();
        for _ in 0..layers {
            for mip in 0..mips {
                let n = p.u32()? as u64;
                if Some(n) != level_bytes(srgb, (w >> mip).max(1), (h >> mip).max(1)) {
                    return Err(Error::Invalid("mip footprint"));
                }
                subresources.push(p.skip(n)?);
            }
        }
        textures.push(Texture {
            slot,
            width: w,
            height: h,
            layers,
            mips,
            format,
            view: View::Texture2dArray,
            subresources,
        });
    }
    if p.u32()? != 324 {
        return Err(Error::Invalid("tile count"));
    }
    let mut tiles = Vec::with_capacity(324);
    for _ in 0..324 {
        tiles.push(p.bytes()?);
    }
    p.finish()?;
    Ok(CompositeInput {
        width,
        height,
        cb4,
        cb7,
        textures,
        tiles,
        bytes: p.end,
    })
}
pub fn grass<R: Read + Seek>(r: &mut R) -> Result<GrassInput> {
    let mut p = parser(r)?;
    if p.bytes::<8>()? != *b"D2GRASS1" {
        return Err(Error::Invalid("D2GRASS1 magic"));
    }
    let (width, height, count) = (p.u32()?, p.u32()?, p.u32()?);
    if (width, height, count) != (1152, 1152, 1152 * 1152) {
        return Err(Error::Invalid("grass extent"));
    }
    let mut constants = vec![0; 57728];
    p.input.read_exact(&mut constants)?;
    if p.u32()? != 4 {
        return Err(Error::Invalid("grass texture count"));
    }
    let mut textures = Vec::new();
    for expected_slot in [10, 35, 36, 41] {
        let (slot, w, h, layers, array, n) =
            (p.u32()?, p.u32()?, p.u32()?, p.u32()?, p.u32()?, p.u32()?);
        dimensions(w, h, layers, 1)?;
        // t35/t36 are the terrain ring: RGBA8 UNORM (the game's format, 4 B/texel) or the
        // old RGBA32F (16 B/texel). t41 is R32Float (4 B/texel, bank_template A5: the CS reads only
        // .x) or the old RGBA32F. t10 is RGBA32F.
        let texels = u64::from(w) * u64::from(h);
        // A t35/t36 header with 0 bytes is ring-resident (the viewer binds the window's resident
        // terrain ring); a t41 header with 0 bytes is height-resident (the GPU height pass
        // provides t41).
        let format = if matches!(slot, 35 | 36) && (u64::from(n) == texels * 4 || n == 0) {
            Format::Rgba8Unorm
        } else if slot == 41 && (u64::from(n) == texels * 4 || n == 0) {
            Format::R32Float
        } else {
            Format::Rgba32Float
        };
        if slot != expected_slot
            || array > 1
            || layers != 1
            || (format == Format::Rgba32Float && u64::from(n) != texels * 16)
        {
            return Err(Error::Invalid("grass slot/view/footprint"));
        }
        textures.push(Texture {
            slot,
            width: w,
            height: h,
            layers,
            mips: 1,
            format,
            view: if array == 1 {
                View::Texture2dArray
            } else {
                View::Texture2d
            },
            subresources: vec![p.skip(n.into())?],
        });
    }
    // t35 and t36 are the two textures of the same ring: one form for both.
    if textures[1].format != textures[2].format {
        return Err(Error::Invalid("grass ring t35/t36 of mixed format"));
    }
    p.finish()?;
    Ok(GrassInput {
        width,
        height,
        count,
        constants,
        textures,
        bytes: p.end,
    })
}

/// Copy a dephased row of the original RGBA32f compute result without changing
/// any floating point bit. This does not replace the original compute shader.
pub fn dephase_row<R: Read + Seek>(
    r: &mut R,
    window: [u32; 2],
    y: u32,
    out: &mut [u8],
) -> Result<()> {
    if y >= 2304 || out.len() != 2304 * 16 {
        return Err(Error::Invalid("dephase row bounds"));
    }
    r.seek(SeekFrom::Start(0))?;
    let mut header = [0u8; 16];
    r.read_exact(&mut header)?;
    if &header[..8] != b"D2TCGPU1"
        || u32::from_le_bytes(header[8..12].try_into().unwrap()) != 2304
        || u32::from_le_bytes(header[12..16].try_into().unwrap()) != 2304
    {
        return Err(Error::Invalid("compute result header"));
    }
    let sx = (window[0] % 18) * 128;
    let sy = (y + (window[1] % 18) * 128) % 2304;
    let first = ((2304 - sx) * 16) as usize;
    r.seek(SeekFrom::Start(
        16 + (u64::from(sy) * 2304 + u64::from(sx)) * 16,
    ))?;
    r.read_exact(&mut out[..first])?;
    if sx != 0 {
        r.seek(SeekFrom::Start(16 + u64::from(sy) * 2304 * 16))?;
        r.read_exact(&mut out[first..])?;
    }
    Ok(())
}
