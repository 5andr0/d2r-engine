//! footprint: the engine's terrain layer map, the per-unit terrain layer the game's footstep sound and footprint
//! VFX read. A CPU port of the game's terrain query `cs_terrain_query_c`, moved
//! into the engine from the d2r-es viewer's sound `footstep` so that every host has it
//! (d2r-client builds without `map-audio`).
//!
//! Per query the game program does:
//! - `h = t41.sample((p - CB10[47].zw) / 180)`: the terrain height at the unit's (x, z);
//! - `p -= (512 - 4096 h) * 1.224745` on both axes, i.e. `p -= y * 1.224745` with the unit's floor y;
//! - `uv = frac((p - CB10[3].zw) / 180) * 2304` (the ring origin is a multiple of 180);
//! - layer = `u32(t36.load(uv).b * 255) >> 4`: the high nibble of the terrain composite's u5 blue, where
//!   `cs_terrain_composite_c` writes the texel's layer index (an index into the biome json `terrainLayers`).
//!
//! The layer tables are those of the window's composite: the window's single biome, else act1_outdoors (window
//! producer rule, `generated::window_biome`).
//!
//! Port choices (as sound):
//! - the query runs on the CPU at the event; the game reads it back some frames later (latency UNRESOLVED);
//! - the height is the unit's own floor y (HYPOTHESIS: equal to the bilinear t41 sample within one texel);
//! - every prepared window keeps its u5 layer nibbles, run-length coded per ring row; the window whose bounds hold
//!   (x, z) deepest inside answers (AUTHORED choice).
//!
//! Lifecycle (source.rs HOOKs): the floor worker decodes the window's ring into a pending map, the frame thread
//! admits it with the window's floor field and drops it with the floor field.
use std::collections::BTreeMap;
use std::io::Read as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Ring outputs u4 / u5: 2304^2 texels over 180 HD units (terrain_cache RING_TILES 18 x 10).
pub const RING_TEXELS: usize = 2304;
pub const RING_SPAN: f32 = 180.0;
const STRIP_ROWS: usize = 64;
const STRIP_RAW: u8 = 0;
const STRIP_ZSTD: u8 = 1;

/// Enabled when an external consumer (such as footstep audio) shares this layer store so
/// window layers are decoded even if footprint VFX are disabled.
static SHARED_CONSUMER: AtomicBool = AtomicBool::new(false);

/// Register a shared consumer (e.g. footstep audio) of the single packed terrain layer store.
pub fn enable_shared_consumer() {
    SHARED_CONSUMER.store(true, Ordering::Relaxed);
}

/// The ring extent of a square texel count (the default when `count` is not the square of a multiple of 18).
fn ring_texels_of(count: usize) -> usize {
    let n = (count as f64).sqrt().round() as usize;
    if n * n == count && n % 18 == 0 { n } else { RING_TEXELS }
}
/// `cs_terrain_query_c` height shift factor (both axes).
pub const QUERY_SHIFT: f32 = 1.224745;
/// Fallback biome of windows with mixed or no biome (window producer, terrain_packet).
pub const BASE_BIOME: &str = "act1_outdoors";

/// One window's terrain layer map, stored as 64-row strips of 4-bit packed layer nibbles
/// compressed with Zstd (raw 4-bit fallback if incompressible) and a lazy 1-strip decode cache.
pub struct LayerMap {
    /// Window bounds [x0, z0, x1, z1] (HD).
    pub bounds: [f32; 4],
    /// Biome stem whose `terrainLayers` the window's composite used.
    pub biome: String,
    /// Ring texels per axis (2304, or the switched size `terrain_cache::ring_texels`).
    n: usize,
    /// Concatenated strip records: 1-byte tag (`STRIP_RAW` or `STRIP_ZSTD`) + payload.
    strips: Box<[u8]>,
    /// Byte offset in `strips` where each strip begins (`len == num_strips + 1`).
    strip_starts: Box<[u32]>,
    /// Lazily allocated 1-strip decoded 4-bit nibble cache `(strip_idx, nibbles)`.
    cache: Mutex<Option<(usize, Box<[u8]>)>>,
}

fn pack_u5_row_nibbles(row_bytes: &[u8], n: usize, float: bool, out: &mut Vec<u8>) {
    let layer_at = |x: usize| -> u8 {
        if float {
            let o = x * 16 + 8;
            let b = f32::from_le_bytes([row_bytes[o], row_bytes[o + 1], row_bytes[o + 2], row_bytes[o + 3]]);
            // HLSL `ftou`: truncation, negatives / NaN to 0.
            ((((b * 255.0).max(0.0) as u32) >> 4) & 15) as u8
        } else {
            row_bytes[x * 4 + 2] >> 4
        }
    };
    let mut x = 0usize;
    while x + 1 < n {
        let lo = layer_at(x) & 15;
        let hi = layer_at(x + 1) & 15;
        out.push(lo | (hi << 4));
        x += 2;
    }
    if x < n {
        out.push(layer_at(x) & 15);
    }
}

fn finish_strip(strip_raw: &[u8], strips: &mut Vec<u8>, strip_starts: &mut Vec<u32>) -> Result<(), String> {
    use structured_zstd::encoding::{CompressionLevel, compress_slice_to_vec};
    let compressed = compress_slice_to_vec(strip_raw, CompressionLevel::from_level(1));
    if compressed.len() < strip_raw.len() {
        strips.push(STRIP_ZSTD);
        strips.extend_from_slice(&compressed);
    } else {
        strips.push(STRIP_RAW);
        strips.extend_from_slice(strip_raw);
    }
    strip_starts.push(u32::try_from(strips.len()).map_err(|_| "layer map strip overflow".to_string())?);
    Ok(())
}

fn decode_strip(payload: &[u8], expected_len: usize) -> Box<[u8]> {
    let Some((&tag, body)) = payload.split_first() else {
        return vec![0u8; expected_len].into_boxed_slice();
    };
    if tag == STRIP_RAW {
        return body.to_vec().into_boxed_slice();
    }
    use structured_zstd::decoding::{ContentChecksum, StreamingDecoder};
    let mut out = Vec::with_capacity(expected_len);
    let mut dec = StreamingDecoder::new(body);
    dec.decoder_mut().set_content_checksum(ContentChecksum::None);
    let _ = dec.read_to_end(&mut out);
    if out.len() < expected_len {
        out.resize(expected_len, 0);
    }
    out.into_boxed_slice()
}

impl LayerMap {
    /// From the u5 texels (mip 0, row-major `RING_TEXELS`^2). `float`: RGBA32F texels, else RGBA8.
    pub fn from_u5(bounds: [f32; 4], biome: String, texels: &[u8], float: bool) -> Result<Self, String> {
        let bpt = if float { 16 } else { 4 };
        let n = ring_texels_of(texels.len() / bpt);
        let row_bytes = n * bpt;
        if texels.len() < n * row_bytes {
            return Err(format!("u5 has {} bytes, want {}", texels.len(), n * row_bytes));
        }
        let nibble_row_bytes = n.div_ceil(2);
        let mut strips = Vec::new();
        let mut strip_starts = Vec::with_capacity(n.div_ceil(STRIP_ROWS) + 1);
        strip_starts.push(0u32);
        let mut strip_buf = Vec::with_capacity(STRIP_ROWS * nibble_row_bytes);
        for y in 0..n {
            let start = y * row_bytes;
            pack_u5_row_nibbles(&texels[start..start + row_bytes], n, float, &mut strip_buf);
            if (y + 1) % STRIP_ROWS == 0 || y + 1 == n {
                finish_strip(&strip_buf, &mut strips, &mut strip_starts)?;
                strip_buf.clear();
            }
        }
        Ok(Self {
            bounds,
            biome,
            n,
            strips: strips.into_boxed_slice(),
            strip_starts: strip_starts.into_boxed_slice(),
            cache: Mutex::new(None),
        })
    }

    /// Bytes held by the compressed strips and index.
    pub fn bytes(&self) -> usize {
        self.strips.len() + self.strip_starts.len() * 4
    }

    /// Number of compressed strips stored.
    pub fn strip_count(&self) -> usize {
        self.strip_starts.len().saturating_sub(1)
    }

    /// The texel `(column, row)` and layer index the query reads for a unit at `at` (HD x, y, z).
    pub fn query(&self, at: [f32; 3]) -> ([usize; 2], u32) {
        self.query_with_anchor(at, d2r_map::generation::game_ring::ring_anchor())
    }

    /// [`Self::query`] using an explicit ring anchor.
    pub fn query_with_anchor(&self, at: [f32; 3], anchor: [i32; 2]) -> ([usize; 2], u32) {
        let t = texel_n(at, anchor, self.n);
        let strip_idx = t[1] / STRIP_ROWS;
        let local_row = t[1] % STRIP_ROWS;
        let nibble_row_bytes = self.n.div_ceil(2);
        let byte_idx = local_row * nibble_row_bytes + (t[0] >> 1);
        let shift = (t[0] & 1) * 4;
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let needs_decode = cache.as_ref().is_none_or(|(idx, _)| *idx != strip_idx);
        if needs_decode {
            let start = self.strip_starts[strip_idx] as usize;
            let end = self.strip_starts[strip_idx + 1] as usize;
            let rows_in_strip = (self.n - strip_idx * STRIP_ROWS).min(STRIP_ROWS);
            let decoded = decode_strip(&self.strips[start..end], rows_in_strip * nibble_row_bytes);
            *cache = Some((strip_idx, decoded));
        }
        let layer = cache
            .as_ref()
            .and_then(|(_, buf)| buf.get(byte_idx))
            .map_or(0, |&b| u32::from((b >> shift) & 15));
        (t, layer)
    }

    /// How deep (x, z) lies inside the bounds (negative: outside).
    fn depth(&self, x: f32, z: f32) -> f32 {
        let b = self.bounds;
        (x - b[0]).min(b[2] - x).min(z - b[1]).min(b[3] - z)
    }
}

/// The ring texel the query loads for a unit at `at`: height shift, then `frac((p - CB10[3].zw) / 180) * 2304`.
/// CB10[3].zw is the ring origin (key - phase(key)) * 10, congruent to the ring anchor A * 10 mod 180: the windows
/// store tile c at physical slot (c - A) mod 18 (d2r_map game_ring, terrain_cache.rs), so the query subtracts
/// A * 10 (clientgrass GPU r2: without it the query read the layer of cell c + (A mod 18)).
pub fn texel(at: [f32; 3]) -> [usize; 2] {
    texel_with(at, d2r_map::generation::game_ring::ring_anchor())
}

/// [`texel`] for an explicit ring anchor (cells).
pub fn texel_with(at: [f32; 3], anchor: [i32; 2]) -> [usize; 2] {
    texel_n(at, anchor, RING_TEXELS)
}

/// [`texel_with`] for a ring of `n` texels per axis.
pub fn texel_n(at: [f32; 3], anchor: [i32; 2], n: usize) -> [usize; 2] {
    let shift = at[1] * QUERY_SHIFT;
    let f = |v: f32, a: i32| {
        let u = (v - shift - a as f32 * 10.0) / RING_SPAN;
        let u = u - u.floor();
        ((u * n as f32) as usize).min(n - 1)
    };
    [f(at[0], anchor[0]), f(at[2], anchor[1])]
}

#[derive(Default)]
struct Store {
    /// Decoded on the floor worker, waiting for the window's floor field.
    pending: BTreeMap<String, LayerMap>,
    live: BTreeMap<String, Arc<LayerMap>>,
    owned_pending: (usize, usize),
    decode_failures: u64,
}

static STORE: Mutex<Store> = Mutex::new(Store { pending: BTreeMap::new(), live: BTreeMap::new(), owned_pending: (0, 0), decode_failures: 0 });

fn store() -> std::sync::MutexGuard<'static, Store> {
    STORE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Decode the prepared window's terrain ring t36 (u5, mip 0).
pub fn decode_window(bounds: [f32; 4], biome: String, src: &d2r_map::renderer_prep::RendererPrepared) -> Result<LayerMap, String> {
    use d2r_map::renderer_prep::TextureFormat as F;
    let packet = src.packet(0).map_err(|e| e.to_string())?;
    let terrain = packet.terrain();
    let b = terrain.bindings().iter().find(|b| b.slot() == 36).ok_or("terrain ring t36 absent")?;
    let tex = b.texture();
    let d = tex.descriptor();
    let n = d2r_map::generation::terrain_cache::ring_texels() as usize;
    if d.width != d.height || (d.width as usize != RING_TEXELS && d.width as usize != n) {
        return Err(format!("terrain ring t36 is {}x{}, want {RING_TEXELS}^2 or {n}^2", d.width, d.height));
    }
    let float = match d.format {
        F::Rgba8Unorm => false,
        F::Rgba32Float => true,
        f => return Err(format!("terrain ring t36 format {f:?}")),
    };
    let mip0 = tex.subresources().first().ok_or("terrain ring t36 has no mip 0")?;
    let width = d.width as usize;
    let bpt = if float { 16 } else { 4 };
    let row_bytes = width * bpt;
    if (mip0.len() as usize) < width * row_bytes {
        return Err(format!("u5 has {} bytes, want {}", mip0.len(), width * row_bytes));
    }
    let mut row_buf = vec![0u8; row_bytes];
    let nibble_row_bytes = width.div_ceil(2);
    let mut strips = Vec::new();
    let mut strip_starts = Vec::with_capacity(width.div_ceil(STRIP_ROWS) + 1);
    strip_starts.push(0u32);
    let mut strip_buf = Vec::with_capacity(STRIP_ROWS * nibble_row_bytes);
    for y in 0..width {
        mip0.read_exact_at((y * row_bytes) as u64, &mut row_buf).map_err(|e| e.to_string())?;
        pack_u5_row_nibbles(&row_buf, width, float, &mut strip_buf);
        if (y + 1) % STRIP_ROWS == 0 || y + 1 == width {
            finish_strip(&strip_buf, &mut strips, &mut strip_starts)?;
            strip_buf.clear();
        }
    }
    Ok(LayerMap {
        bounds,
        biome,
        n: width,
        strips: strips.into_boxed_slice(),
        strip_starts: strip_starts.into_boxed_slice(),
        cache: Mutex::new(None),
    })
}

/// source.rs HOOK (floor worker, after the window's height field): decode its layer map into the pending store.
pub fn decode(key: &str, bounds: [f32; 4], src: &d2r_map::renderer_prep::RendererPrepared) {
    if let Some(map) = read_map(key, bounds, src) {
        store().pending.insert(key.to_owned(), map);
    }
}

fn read_map(key: &str, bounds: [f32; 4], src: &d2r_map::renderer_prep::RendererPrepared) -> Option<LayerMap> {
    if !super::on() && !SHARED_CONSUMER.load(Ordering::Relaxed) {
        return None;
    }
    let biome = crate::world_host::plan_engines::window_biome(key).unwrap_or_else(|| BASE_BIOME.to_owned());
    match decode_window(bounds, biome, src) {
        Ok(m) => Some(m),
        Err(e) => {
            let mut s = store();
            if s.decode_failures == 0 {
                println!("906 footprint layers window {key}: {e} (no footprints there)");
            }
            s.decode_failures += 1;
            None
        }
    }
}

/// A completed decode travels with its exact Window completion until the source accepts or drops it.
pub struct PendingLayer {
    map: Arc<LayerMap>,
    bytes: usize,
}

impl PendingLayer {
    fn new(map: LayerMap) -> Self {
        let map = Arc::new(map);
        let bytes = map.bytes();
        let mut s = store();
        s.owned_pending.0 += 1;
        s.owned_pending.1 += bytes;
        Self { map, bytes }
    }
}

impl Drop for PendingLayer {
    fn drop(&mut self) {
        let mut s = store();
        s.owned_pending.0 -= 1;
        s.owned_pending.1 -= self.bytes;
    }
}

pub fn prepare_owned(key: &str, bounds: [f32; 4], src: &d2r_map::renderer_prep::RendererPrepared) -> Option<PendingLayer> {
    read_map(key, bounds, src).map(PendingLayer::new)
}

/// A source can remove only the allocation it actually published for a key.
#[derive(Default)]
pub struct OwnedLayers(BTreeMap<String, std::sync::Weak<LayerMap>>);

impl OwnedLayers {
    pub fn admit(&mut self, key: &str, pending: PendingLayer) {
        self.0.insert(key.to_owned(), Arc::downgrade(&pending.map));
        store().live.insert(key.to_owned(), pending.map.clone());
    }

    pub fn forget(&mut self, key: &str) -> bool {
        if let Some(mine) = self.0.remove(key) {
            let mut s = store();
            if s.live.get(key).is_some_and(|m| std::ptr::eq(mine.as_ptr(), Arc::as_ptr(m))) {
                s.live.remove(key);
            }
            true
        } else {
            false
        }
    }
}

impl Drop for OwnedLayers {
    fn drop(&mut self) {
        let mut s = store();
        for (key, mine) in &self.0 {
            if s.live.get(key).is_some_and(|m| std::ptr::eq(mine.as_ptr(), Arc::as_ptr(m))) {
                s.live.remove(key);
            }
        }
    }
}

/// source.rs HOOK (frame thread): the window's floor field was admitted; its layer map goes live.
pub fn admit(key: &str) {
    let mut s = store();
    if let Some(m) = s.pending.remove(key) {
        s.live.insert(key.to_owned(), Arc::new(m));
    }
}

/// source.rs HOOK (frame thread): the window's floor field left; its layer map goes with it.
pub fn forget(key: &str) {
    let mut s = store();
    s.pending.remove(key);
    s.live.remove(key);
}

/// Insert a live map directly (tests, and hosts without the source).
pub fn insert(key: &str, m: LayerMap) {
    store().live.insert(key.to_owned(), Arc::new(m));
}

/// Remove a live map directly and return the compressed bytes it held.
pub fn remove(key: &str) -> Option<usize> {
    let mut s = store();
    s.pending.remove(key);
    s.live.remove(key).map(|m| m.bytes())
}

/// (live windows, live compressed bytes) held.
pub fn live_stats() -> (usize, usize) {
    let s = store();
    (s.live.len(), s.live.values().map(|m| m.bytes()).sum())
}

/// The window that answers for (x, z), with its key.
pub fn window_at(x: f32, z: f32) -> Option<(String, Arc<LayerMap>)> {
    let s = store();
    s.live.iter().filter(|(_, m)| m.depth(x, z) >= 0.0).max_by(|a, b| a.1.depth(x, z).total_cmp(&b.1.depth(x, z))).map(|(k, m)| (k.clone(), m.clone()))
}

/// The terrain layer under a unit at `at`: (window key, biome stem, layer index, ring texel).
pub fn layer_at(at: [f32; 3]) -> Option<(String, String, u32, [usize; 2])> {
    let (key, m) = window_at(at[0], at[2])?;
    let (t, layer) = m.query(at);
    Some((key, m.biome.clone(), layer, t))
}

/// (live windows, pending windows, bytes held, decode failures).
pub fn stats() -> (usize, usize, usize, u64) {
    let s = store();
    (s.live.len(), s.pending.len() + s.owned_pending.0, s.owned_pending.1 + s.live.values().map(|m| m.bytes()).sum::<usize>() + s.pending.values().map(|m| m.bytes()).sum::<usize>(), s.decode_failures)
}

/// Test drivers: the nearest point (0.5 HD grid, floor y `y`) within `radius` of `at` whose layer is one of `want`.
pub fn find_layer_near(at: [f32; 3], want: &[u32], radius: f32) -> Option<[f32; 3]> {
    let step = 0.5f32;
    let n = (radius / step) as i32;
    let mut best: Option<(f32, [f32; 3])> = None;
    for i in -n..=n {
        for j in -n..=n {
            let p = [at[0] + i as f32 * step, at[1], at[2] + j as f32 * step];
            let d = (i * i + j * j) as f32;
            if best.is_some_and(|(b, _)| b <= d) {
                continue;
            }
            if layer_at(p).is_some_and(|(_, _, l, _)| want.contains(&l)) {
                best = Some((d, p));
            }
        }
    }
    best.map(|b| b.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(layer_of: impl Fn(usize, usize) -> u8) -> Vec<u8> {
        let mut v = vec![0u8; RING_TEXELS * RING_TEXELS * 4];
        for y in 0..RING_TEXELS {
            for x in 0..RING_TEXELS {
                v[(y * RING_TEXELS + x) * 4 + 2] = layer_of(x, y) << 4 | 0x7;
            }
        }
        v
    }

    /// The u5 blue high nibble per texel, the height shift and the 180 HD wrap (the sound rules).
    #[test]
    fn query_texel_shift_and_layers() {
        let m = LayerMap::from_u5([0.0, 0.0, 160.0, 160.0], "act1_outdoors".into(), &ring(|x, _| if x < 1152 { 0 } else { 5 }), false).unwrap();
        assert_eq!(m.query([10.0, 0.0, 10.0]).1, 0);
        assert_eq!(m.query([100.0, 0.0, 10.0]).1, 5);
        // y shifts the query by y * 1.224745 on both axes.
        assert_eq!(texel_with([100.0, 10.0, 0.0], [0, 0])[0], (((100.0 - 12.24745) / 180.0) * 2304.0) as usize);
        // The ring anchor A moves tile c to physical slot (c - A) mod 18: cell 20 with A = 13 is slot 7.
        assert_eq!(texel_with([205.0, 0.0, 5.0], [13, 0]), [(75.0 / 180.0 * 2304.0) as usize, (5.0 / 180.0 * 2304.0) as usize]);
        assert_eq!(texel_with([205.0, 0.0, 5.0], [31, 18]), texel_with([205.0, 0.0, 5.0], [13, 0]));
        // wrap: x 190 reads the ring column of x 10.
        assert_eq!(texel([190.0, 0.0, 0.0]), texel([10.0, 0.0, 0.0]));
    }

    #[test]
    fn packed_rle_roundtrips_short_long_and_split_runs() {
        let n = 2304usize;
        let expected_layer = |x: usize, y: usize| -> u8 {
            match y % 4 {
                0 => 7, // full-row >2048 constant run (tests chunk splitting)
                1 => (x % 16) as u8, // 1-texel alternating short runs
                2 => if x < 8 { 1 } else if x < 9 { 2 } else if x < 2057 { 3 } else { 15 },
                _ => ((x / 5) % 16) as u8, // 5-texel short runs
            }
        };
        let m = LayerMap::from_u5([0.0, 0.0, 180.0, 180.0], "act1_outdoors".into(), &ring(expected_layer), false).unwrap();
        let anchor = d2r_map::generation::game_ring::ring_anchor();
        for y in 0..8usize {
            for x in [0, 1, 7, 8, 9, 100, 1151, 1152, 2047, 2048, 2056, 2057, 2303] {
                let wx = (x as f32 + 0.5) / n as f32 * RING_SPAN + anchor[0] as f32 * 10.0;
                let wz = (y as f32 + 0.5) / n as f32 * RING_SPAN + anchor[1] as f32 * 10.0;
                let (t, got) = m.query([wx, 0.0, wz]);
                assert_eq!(t, [x, y]);
                assert_eq!(got, u32::from(expected_layer(x, y)), "mismatch at ({x}, {y})");
            }
        }
    }

    /// Pending maps go live with their floor field and leave with it; the deepest window answers.
    #[test]
    fn lifecycle_and_deepest_window() {
        let k = "footprint-test-0-0";
        store().pending.insert(k.into(), LayerMap::from_u5([1000.0, 1000.0, 1160.0, 1160.0], "b".into(), &ring(|_, _| 3), false).unwrap());
        assert!(window_at(1050.0, 1050.0).is_none(), "pending is not live");
        admit(k);
        assert_eq!(layer_at([1050.0, 0.0, 1050.0]).map(|l| l.2), Some(3));
        assert!(find_layer_near([1050.0, 0.0, 1050.0], &[3], 2.0).is_some());
        assert!(find_layer_near([1050.0, 0.0, 1050.0], &[9], 2.0).is_none());
        forget(k);
        assert!(window_at(1050.0, 1050.0).is_none());
    }
}
