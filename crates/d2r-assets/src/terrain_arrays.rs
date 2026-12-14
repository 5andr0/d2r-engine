//! terrain_packet: the terrain composite compute texture arrays t10..t13 and t34, built from
//! installed game files. They replace the arrays in the captured reference packet.
//!
//! Producers (evidence grades in brackets):
//! * t10 Albedo, t11 Normal, t12 ORM, t13 Noise: one layer per `TerrainLayer` of the biome's
//!   `terrainData<Quality>.terrainLayers`, in JSON order, keys `Albedo`/`Normal`/`ORM`/`Noise`
//!   [STATIC: biome layer getters,
//!   CPU: byte equality with the capture in `terrain_arrays`].
//! * t34 (terrain tile masks) uses `data/hd/env/texture/terrain/path/` and the names from [`path_mask_names`]
//!   in index order from 0 through 199 [STATIC]. The terrain composite CS
//!   samples it only when CB7 byte 16 (path mode) is non-zero, at the path indices of the CB7
//!   tile record [STATIC].
//!
//! Array creation in the game [STATIC] uses each member texture's file header.
//! All members must have the same width, height and format byte. A mismatch
//! prevents the array from loading. The array uses the first member's description
//! with only the dimension and array size changed. As a result, the
//! game's arrays keep the block-compressed file formats (BC3 sRGB / BC3 / BC4) and their stored
//! mips; nothing is decoded or generated. [`StoredArray`] is that form.
//!
//! The captured packet holds the same arrays decoded to RGBA8 by our old import tool
//! (BCnEncoder.NET convention). [`StoredArray::decode_rgba8`] reproduces those bytes exactly
//! (CPU): BC3 colour endpoints are 5:6:5 bit-replicated, the two interpolated colours truncate
//! (`(2a+b)/3`), the alpha / BC4 palettes round (`(.. + 3)/7`, `(.. + 2)/5`); BC4 -> (r,0,0,255).
//! The hardware decode of the game differs from these 8-bit values (float interpolation), so the
//! RGBA8 form is a reference representation, not the game's.
use crate::texture::read_texture;
use crate::{Error, Result};
use std::sync::Arc;

pub const PATH_MASKS: usize = 200;
pub const LAYER_KEYS: [(u32, &str); 4] = [(10, "Albedo"), (11, "Normal"), (12, "ORM"), (13, "Noise")];
pub const PATH_SLOT: u32 = 34;

/// Path-mask filenames use a three-digit, zero-padded index followed by `_PATH.texture`.
pub fn path_mask_names() -> Vec<String> {
    (0..PATH_MASKS).map(|i| format!("data/hd/env/texture/terrain/path/{i:03}_PATH.texture")).collect()
}

/// The texture paths of each layer array of `terrainData<quality>` (`quality` = "Ultra", "High",
/// "Med", "Low": the user's terrain quality setting), in slot order 10..13.
pub fn layer_names(biome_json: &[u8], quality: &str) -> Result<Vec<(u32, Vec<String>)>> {
    let json = biome_json.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(biome_json);
    let v: serde_json::Value = serde_json::from_slice(json).map_err(|e| Error(format!("biome json: {e}")))?;
    let key = format!("terrainData{quality}");
    let layers = v[&key]["terrainLayers"].as_array().ok_or_else(|| Error(format!("biome json: {key}.terrainLayers absent")))?;
    // The game's biome descriptor keeps the first 10 layers (d2r-map
    // `captured_inputs::layer_cap`, DEDUCED from static evidence); D2R_TERRAIN_LAYER_CAP=0 keeps all.
    let cap = if std::env::var("D2R_TERRAIN_LAYER_CAP").map_or(true, |v| v.trim() != "0") { 10 } else { usize::MAX };
    let layers = &layers[..layers.len().min(cap)];
    LAYER_KEYS
        .iter()
        .map(|&(slot, k)| {
            let names = layers
                .iter()
                .enumerate()
                .map(|(i, l)| l[k].as_str().map(str::to_owned).ok_or_else(|| Error(format!("{key}.terrainLayers[{i}].{k} absent"))))
                .collect::<Result<Vec<_>>>()?;
            Ok((slot, names))
        })
        .collect()
}

/// One texture array as the game creates it: stored mip blocks of every member, unchanged.
#[derive(Clone, Debug)]
pub struct StoredArray {
    pub slot: u32,
    /// Original file format code (header u32 at +4, low 16 bits): 61, 62 or 63 here.
    pub source_format: u32,
    pub width: u32,
    pub height: u32,
    pub mips: u32,
    pub names: Vec<String>,
    /// `[layer][mip]` stored block bytes (shared with the file buffers' copies).
    pub levels: Vec<Vec<Arc<[u8]>>>,
}

impl StoredArray {
    /// Build from the member files, each read through `read` (e.g. `GameFiles::read` or
    /// `prepared::Inputs::game`). Members must share size, format and mip count, as the game
    /// requires.
    pub fn build(slot: u32, names: &[String], read: &mut dyn FnMut(&str) -> Result<Arc<[u8]>>) -> Result<Self> {
        if names.len() < 2 {
            return Err(Error(format!("t{slot}: the game needs at least 2 textures per array")));
        }
        let mut out: Option<StoredArray> = None;
        // Same name -> same file; decode each distinct file once.
        let mut seen: Vec<(String, Vec<Arc<[u8]>>)> = Vec::new();
        for name in names {
            let lower = name.to_ascii_lowercase();
            let levels = match seen.iter().find(|(n, _)| *n == lower) {
                Some((_, l)) => l.clone(),
                None => {
                    let bytes = read(name)?;
                    let t = read_texture(&bytes).map_err(|e| Error(format!("{name}: {e}")))?;
                    let shape = (t.source_format, t.width, t.height, t.mips.len() as u32);
                    match &out {
                        None => {
                            out = Some(StoredArray {
                                slot,
                                source_format: shape.0,
                                width: shape.1,
                                height: shape.2,
                                mips: shape.3,
                                names: Vec::new(),
                                levels: Vec::new(),
                            })
                        }
                        Some(a) if (a.source_format, a.width, a.height, a.mips) != shape => {
                            return Err(Error(format!(
                                "t{slot}: texture array mismatch at {name}: {shape:?} vs {:?} (the game fails this array too)",
                                (a.source_format, a.width, a.height, a.mips)
                            )));
                        }
                        Some(_) => {}
                    }
                    let l: Vec<Arc<[u8]>> = t.mips.iter().map(|m| m.bytes.clone()).collect();
                    seen.push((lower, l.clone()));
                    l
                }
            };
            let a = out.as_mut().unwrap();
            a.names.push(name.clone());
            a.levels.push(levels);
        }
        out.ok_or_else(|| Error(format!("t{slot}: no textures")))
    }

    pub fn layers(&self) -> u32 {
        self.levels.len() as u32
    }
    pub fn srgb(&self) -> bool {
        matches!(self.source_format, 58 | 62)
    }
    /// DXGI format of the game's array resource for the file format [STATIC mapping:
    /// 62 -> 78 BC3_UNORM_SRGB, 61 -> 77 BC3_UNORM, 63 -> 80 BC4_UNORM]. Other formats: `None`
    /// (UNRESOLVED here; not used by these arrays).
    pub fn dxgi_format(&self) -> Option<u32> {
        match self.source_format {
            61 => Some(77),
            62 => Some(78),
            63 => Some(80),
            _ => None,
        }
    }
    pub fn level_size(&self, mip: u32) -> (u32, u32) {
        ((self.width >> mip).max(1), (self.height >> mip).max(1))
    }
    /// Total stored bytes (compressed route upload size).
    pub fn stored_bytes(&self) -> u64 {
        self.levels.iter().flatten().map(|l| l.len() as u64).sum()
    }

    /// RGBA8 decode of `[layer][mip]` in the convention of the captured packet.
    pub fn decode_level(&self, layer: usize, mip: u32) -> Result<Vec<u8>> {
        let (w, h) = self.level_size(mip);
        let data = &self.levels[layer][mip as usize];
        match self.source_format {
            61 | 62 => decode_bc3(data, w, h),
            63 => decode_bc4(data, w, h),
            f => Err(Error(format!("t{}: RGBA8 decode of format {f} UNRESOLVED", self.slot))),
        }
    }

    /// RGBA8 decode of every subresource, `[layer][mip]`, layer-major (packet order). Layers
    /// that name the same file are decoded once and shared.
    pub fn decode_rgba8(&self) -> Result<Vec<Vec<Arc<[u8]>>>> {
        let mut done: Vec<(usize, Vec<Arc<[u8]>>)> = Vec::new();
        let mut out = Vec::with_capacity(self.levels.len());
        for (i, name) in self.names.iter().enumerate() {
            if let Some((_, l)) = done.iter().find(|(j, _)| self.names[*j].eq_ignore_ascii_case(name)) {
                out.push(l.clone());
                continue;
            }
            let l: Vec<Arc<[u8]>> = (0..self.mips).map(|m| self.decode_level(i, m).map(Arc::from)).collect::<Result<_>>()?;
            done.push((i, l.clone()));
            out.push(l);
        }
        Ok(out)
    }

    /// BMTC1101 array record (descriptor `slot, w, h, layers, mips, srgb` + u32-length-prefixed
    /// RGBA8 subresources), the layout `d2r_map::generation::terrain_cache::BasePacket` reads.
    pub fn write_bmtc_rgba8(&self, out: &mut Vec<u8>) -> Result<()> {
        let decoded = self.decode_rgba8()?;
        for v in [self.slot, self.width, self.height, self.layers(), self.mips, self.srgb() as u32] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for layer in &decoded {
            for level in layer {
                out.extend_from_slice(&(level.len() as u32).to_le_bytes());
                out.extend_from_slice(level);
            }
        }
        Ok(())
    }
}

impl StoredArray {
    /// Compressed-route array record: the same BMTC1101 descriptor with word 5 = the DXGI
    /// format of the game's resource (77 / 78 / 80; RGBA8 records keep 0 = UNORM, 1 = sRGB),
    /// then u32-length-prefixed stored block subresources, layer-major.
    /// The current reader does not consume this representation.
    pub fn write_bmtc_stored(&self, out: &mut Vec<u8>) -> Result<()> {
        let dxgi = self.dxgi_format().ok_or_else(|| Error(format!("t{}: format {} has no stored route", self.slot, self.source_format)))?;
        for v in [self.slot, self.width, self.height, self.layers(), self.mips, dxgi] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for layer in &self.levels {
            for level in layer {
                out.extend_from_slice(&(level.len() as u32).to_le_bytes());
                out.extend_from_slice(level);
            }
        }
        Ok(())
    }
}

/// t10..t13 of `biome` (`data/hd/env/biome/<name>.json`) at `quality`, then t34; `read` takes
/// `data/...` paths.
pub fn terrain_arrays(biome: &str, quality: &str, read: &mut dyn FnMut(&str) -> Result<Arc<[u8]>>) -> Result<Vec<StoredArray>> {
    let json = read(biome)?;
    let mut out = Vec::with_capacity(5);
    for (slot, names) in layer_names(&json, quality)? {
        out.push(StoredArray::build(slot, &names, read)?);
    }
    out.push(StoredArray::build(PATH_SLOT, &path_mask_names(), read)?);
    Ok(out)
}

/// Parallel variant of [`terrain_arrays`] reading all distinct `.texture` files
/// across t10..t13 and t34 concurrently on up to 8 scoped threads, then assembling the exact
/// same deterministic [`StoredArray`]s (byte-for-byte identical to serial [`terrain_arrays`]).
pub fn terrain_arrays_parallel(
    biome: &str,
    quality: &str,
    read: &(dyn Fn(&str) -> Result<Arc<[u8]>> + Sync),
) -> Result<Vec<StoredArray>> {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let json = read(biome)?;
    let mut groups: Vec<(u32, Vec<String>)> = layer_names(&json, quality)?;
    groups.push((PATH_SLOT, path_mask_names()));

    // Collect distinct lowercase paths in deterministic order so each CASC file is read once.
    let mut unique: Vec<(String, String)> = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (_, names) in &groups {
        for name in names {
            let lower = name.to_ascii_lowercase();
            if !seen.contains_key(&lower) {
                let idx = unique.len();
                seen.insert(lower.clone(), idx);
                unique.push((lower, name.clone()));
            }
        }
    }

    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(8)
        .min(unique.len().max(1));
    let next = AtomicUsize::new(0);
    let results: Vec<Mutex<Option<Result<Arc<[u8]>>>>> = (0..unique.len()).map(|_| Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some((_, orig)) = unique.get(i) else { break };
                let r = read(orig);
                *results[i].lock().unwrap_or_else(|p| p.into_inner()) = Some(r);
            });
        }
    });

    let mut fetched: HashMap<String, Arc<[u8]>> = HashMap::with_capacity(unique.len());
    for ((lower, _), slot) in unique.into_iter().zip(results) {
        let bytes = slot
            .into_inner()
            .unwrap_or_else(|p| p.into_inner())
            .ok_or_else(|| Error("terrain_arrays_parallel: missing worker result".into()))??;
        fetched.insert(lower, bytes);
    }

    let mut out = Vec::with_capacity(groups.len());
    for (slot, names) in groups {
        out.push(StoredArray::build(slot, &names, &mut |rel: &str| {
            let lower = rel.to_ascii_lowercase();
            fetched
                .get(&lower)
                .cloned()
                .ok_or_else(|| Error(format!("terrain_arrays_parallel: missing fetched {rel}")))
        })?);
    }
    Ok(out)
}

/// BMTC1101 base packet (header, then the arrays in the given order) in the captured layout,
/// without the capture's per-window t32 (the reader drops slot 32; every window writes its own)
/// and without the capture's unread trailing tile records. `cb4` = the 672-byte terrain CB4
/// (consts producer); the CB7 template is zero, as in the capture.
pub fn base_packet_rgba8(cb4: &[u8], arrays: &[StoredArray]) -> Result<Vec<u8>> {
    base_packet(cb4, arrays, false, &mut |_, _| {})
}

/// [`base_packet_rgba8`] calling `progress(done, total)` after each array (the 8-bit decode is
/// the slow part of the build).
pub fn base_packet_rgba8_progress(cb4: &[u8], arrays: &[StoredArray], progress: &mut dyn FnMut(usize, usize)) -> Result<Vec<u8>> {
    base_packet(cb4, arrays, false, progress)
}

/// [`base_packet_rgba8`] with the arrays as stored blocks ([`StoredArray::write_bmtc_stored`]).
pub fn base_packet_stored(cb4: &[u8], arrays: &[StoredArray]) -> Result<Vec<u8>> {
    base_packet(cb4, arrays, true, &mut |_, _| {})
}

fn base_packet(cb4: &[u8], arrays: &[StoredArray], stored: bool, progress: &mut dyn FnMut(usize, usize)) -> Result<Vec<u8>> {
    if cb4.len() != 672 {
        return Err(Error("terrain CB4 must be 672 bytes".into()));
    }
    let mut out = Vec::with_capacity(1092 + arrays.iter().map(|a| a.stored_bytes() as usize * 6).sum::<usize>());
    out.extend_from_slice(b"BMTC1101");
    out.extend_from_slice(&2304u32.to_le_bytes());
    out.extend_from_slice(&2304u32.to_le_bytes());
    out.extend_from_slice(cb4);
    out.extend_from_slice(&[0u8; 400]);
    out.extend_from_slice(&(arrays.len() as u32).to_le_bytes());
    for (i, a) in arrays.iter().enumerate() {
        if stored {
            a.write_bmtc_stored(&mut out)?;
        } else {
            a.write_bmtc_rgba8(&mut out)?;
        }
        progress(i + 1, arrays.len());
    }
    Ok(out)
}

// ------------------------------------------------------------- RGBA8 decode ----
// Convention of the captured packet (BCnEncoder.NET 2.3.0 decode, as used by our old import
// tool); established by byte equality with the capture (CPU test), not by the game.

fn alpha_palette(a: u32, b: u32) -> [u8; 8] {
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
    p.map(|x| x as u8)
}

fn alpha_indices(block: &[u8]) -> u64 {
    let mut raw = [0u8; 8];
    raw[..6].copy_from_slice(&block[2..8]);
    u64::from_le_bytes(raw)
}

fn rgb565(c: u32) -> [u32; 3] {
    let (r, g, b) = ((c >> 11) & 31, (c >> 5) & 63, c & 31);
    [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2)]
}

fn for_blocks(data: &[u8], w: u32, h: u32, stride: usize, mut f: impl FnMut(&[u8], &mut [[u8; 4]; 16])) -> Result<Vec<u8>> {
    let (bw, bh) = (w.div_ceil(4) as usize, h.div_ceil(4) as usize);
    if data.len() != bw * bh * stride {
        return Err(Error(format!("block payload {} for {w}x{h}", data.len())));
    }
    let (w, h) = (w as usize, h as usize);
    let mut out = vec![0u8; w * h * 4];
    let mut px = [[0u8; 4]; 16];
    for by in 0..bh {
        for bx in 0..bw {
            let at = (by * bw + bx) * stride;
            f(&data[at..at + stride], &mut px);
            for (k, p) in px.iter().enumerate() {
                let (x, y) = (bx * 4 + k % 4, by * 4 + k / 4);
                if x < w && y < h {
                    out[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(p);
                }
            }
        }
    }
    Ok(out)
}

/// BC3 (DXT5) -> RGBA8, captured-packet convention (four-colour mode always).
pub fn decode_bc3(data: &[u8], w: u32, h: u32) -> Result<Vec<u8>> {
    for_blocks(data, w, h, 16, |b, px| {
        let alpha = alpha_palette(b[0] as u32, b[1] as u32);
        let ai = alpha_indices(b);
        let c = &b[8..];
        let (e0, e1) = (rgb565(u16::from_le_bytes([c[0], c[1]]) as u32), rgb565(u16::from_le_bytes([c[2], c[3]]) as u32));
        let mut pal = [[0u8; 3]; 4];
        for ch in 0..3 {
            pal[0][ch] = e0[ch] as u8;
            pal[1][ch] = e1[ch] as u8;
            pal[2][ch] = ((2 * e0[ch] + e1[ch]) / 3) as u8;
            pal[3][ch] = ((e0[ch] + 2 * e1[ch]) / 3) as u8;
        }
        let ci = u32::from_le_bytes([c[4], c[5], c[6], c[7]]);
        for (k, p) in px.iter_mut().enumerate() {
            let col = pal[((ci >> (2 * k)) & 3) as usize];
            *p = [col[0], col[1], col[2], alpha[((ai >> (3 * k)) & 7) as usize]];
        }
    })
}

/// BC4 UNORM -> RGBA8 `(r, 0, 0, 255)`, captured-packet convention.
pub fn decode_bc4(data: &[u8], w: u32, h: u32) -> Result<Vec<u8>> {
    for_blocks(data, w, h, 8, |b, px| {
        let pal = alpha_palette(b[0] as u32, b[1] as u32);
        let idx = alpha_indices(b);
        for (k, p) in px.iter_mut().enumerate() {
            *p = [pal[((idx >> (3 * k)) & 7) as usize], 0, 0, 255];
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bc3_palette_convention() {
        // c0 = white 0xFFFF, c1 = 0x0000 black: thirds truncate 170 / 85.
        let mut b = [0u8; 16];
        b[0] = 200;
        b[1] = 100; // alpha a>b: (6*200+100+3)/7 = 186
        b[2] = 0b001; // first texel alpha index 1, second index ... (low bits)
        b[8] = 0xff;
        b[9] = 0xff;
        b[12] = 0b1110_0100; // texels 0..3 -> indices 0,1,2,3
        let out = decode_bc3(&b, 4, 4).unwrap();
        assert_eq!(&out[0..4], &[255, 255, 255, 100]);
        assert_eq!(&out[8..11], &[170, 170, 170]);
        assert_eq!(&out[12..15], &[85, 85, 85]);
        assert_eq!(alpha_palette(200, 100)[2], 186);
        assert_eq!(alpha_palette(100, 200)[2], 120);
    }
    #[test]
    fn path_names_follow_the_reference_format() {
        let n = path_mask_names();
        assert_eq!(n.len(), 200);
        assert_eq!(n[0], "data/hd/env/texture/terrain/path/000_PATH.texture");
        assert_eq!(n[199], "data/hd/env/texture/terrain/path/199_PATH.texture");
    }
}
