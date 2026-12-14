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
use std::sync::{Arc, Mutex};

/// Ring outputs u4 / u5: 2304^2 texels over 180 HD units (terrain_cache RING_TILES 18 x 10).
pub const RING_TEXELS: usize = 2304;
pub const RING_SPAN: f32 = 180.0;

/// The ring extent of a square texel count (the default when `count` is not the square of a multiple of 18).
fn ring_texels_of(count: usize) -> usize {
    let n = (count as f64).sqrt().round() as usize;
    if n * n == count && n % 18 == 0 { n } else { RING_TEXELS }
}
/// `cs_terrain_query_c` height shift factor (both axes).
pub const QUERY_SHIFT: f32 = 1.224745;
/// Fallback biome of windows with mixed or no biome (window producer, terrain_packet).
pub const BASE_BIOME: &str = "act1_outdoors";

/// One window's terrain layer map.
pub struct LayerMap {
    /// Window bounds [x0, z0, x1, z1] (HD).
    pub bounds: [f32; 4],
    /// Biome stem whose `terrainLayers` the window's composite used.
    pub biome: String,
    /// Ring texels per axis (2304, or the switched size `terrain_cache::ring_texels`).
    n: usize,
    /// Flat RLE byte stream across all `n` rows:
    /// - Short run (1..=8): `((len - 1) << 4) | layer` (bit 7 clear).
    /// - Long run (9..=2048): `[0x80 | (((len - 1) >> 8) << 4) | layer, (len - 1) & 0xFF]`.
    runs: Box<[u8]>,
    /// Byte offset in `runs` where each row begins (`len == n + 1`).
    row_starts: Box<[u32]>,
}

fn push_rle_run(out: &mut Vec<u8>, layer: u8, mut count: usize) {
    let layer = layer & 15;
    while count > 0 {
        let chunk = count.min(2048);
        let enc = chunk - 1;
        if chunk <= 8 {
            out.push(((enc as u8) << 4) | layer);
        } else {
            out.push(0x80 | (((enc >> 8) as u8) << 4) | layer);
            out.push((enc & 0xFF) as u8);
        }
        count -= chunk;
    }
}

fn encode_u5_row(row_bytes: &[u8], n: usize, float: bool, out: &mut Vec<u8>) {
    if n == 0 {
        return;
    }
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
    let mut cur = layer_at(0);
    let mut run_len = 1usize;
    for x in 1..n {
        let l = layer_at(x);
        if l == cur {
            run_len += 1;
        } else {
            push_rle_run(out, cur, run_len);
            cur = l;
            run_len = 1;
        }
    }
    push_rle_run(out, cur, run_len);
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
        let mut runs = Vec::new();
        let mut row_starts = Vec::with_capacity(n + 1);
        row_starts.push(0u32);
        for y in 0..n {
            let start = y * row_bytes;
            encode_u5_row(&texels[start..start + row_bytes], n, float, &mut runs);
            row_starts.push(u32::try_from(runs.len()).map_err(|_| "layer map RLE overflow".to_string())?);
        }
        Ok(Self { bounds, biome, n, runs: runs.into_boxed_slice(), row_starts: row_starts.into_boxed_slice() })
    }

    /// Bytes held by the runs.
    pub fn bytes(&self) -> usize {
        self.runs.len() + self.row_starts.len() * 4
    }

    /// The texel `(column, row)` and layer index the query reads for a unit at `at` (HD x, y, z).
    pub fn query(&self, at: [f32; 3]) -> ([usize; 2], u32) {
        let t = texel_n(at, d2r_map::generation::game_ring::ring_anchor(), self.n);
        let start = self.row_starts[t[1]] as usize;
        let end = self.row_starts[t[1] + 1] as usize;
        let slice = &self.runs[start..end];
        let mut i = 0usize;
        let mut col = 0usize;
        let target = t[0];
        while i < slice.len() {
            let b0 = slice[i];
            let layer = u32::from(b0 & 15);
            let len = if b0 & 0x80 == 0 {
                i += 1;
                usize::from(b0 >> 4) + 1
            } else {
                let b1 = slice[i + 1];
                i += 2;
                ((usize::from((b0 >> 4) & 7) << 8) | usize::from(b1)) + 1
            };
            col += len;
            if target < col {
                return (t, layer);
            }
        }
        (t, 0)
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
    let mut runs = Vec::new();
    let mut row_starts = Vec::with_capacity(width + 1);
    row_starts.push(0u32);
    for y in 0..width {
        mip0.read_exact_at((y * row_bytes) as u64, &mut row_buf).map_err(|e| e.to_string())?;
        encode_u5_row(&row_buf, width, float, &mut runs);
        row_starts.push(u32::try_from(runs.len()).map_err(|_| "layer map RLE overflow".to_string())?);
    }
    Ok(LayerMap { bounds, biome, n: width, runs: runs.into_boxed_slice(), row_starts: row_starts.into_boxed_slice() })
}

/// source.rs HOOK (floor worker, after the window's height field): decode its layer map into the pending store.
pub fn decode(key: &str, bounds: [f32; 4], src: &d2r_map::renderer_prep::RendererPrepared) {
    if let Some(map) = read_map(key, bounds, src) {
        store().pending.insert(key.to_owned(), map);
    }
}

fn read_map(key: &str, bounds: [f32; 4], src: &d2r_map::renderer_prep::RendererPrepared) -> Option<LayerMap> {
    if !super::on() {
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

    pub fn forget(&mut self, key: &str) {
        if let Some(mine) = self.0.remove(key) {
            let mut s = store();
            if s.live.get(key).is_some_and(|m| std::ptr::eq(mine.as_ptr(), Arc::as_ptr(m))) {
                s.live.remove(key);
            }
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
