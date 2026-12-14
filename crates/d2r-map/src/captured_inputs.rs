//! Pure producers for inputs the map viewer used to read from captured files.
//!
//! Each function computes, from installed game data (or from game constants) and runtime
//! state, the bytes that a retained capture holds. No file
//! system access and no cache logic here: callers pass game file bytes in and receive bytes
//! out (the first-start cache belongs to its own owner). The CPU tests
//! (`captured_inputs_tests.rs`) compare each result with the capture at the capture's own
//! state; a difference is a finding, never a value to tune.
//!
//! Evidence grades: STATIC = static reading of the game, CPU = CPU test against the capture.
//! See wiki `Technical/Captured inputs inventory`.
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct ProducerError(pub String);
impl std::fmt::Display for ProducerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "captured-input producer: {}", self.0)
    }
}
impl std::error::Error for ProducerError {}
pub type Result<T> = std::result::Result<T, ProducerError>;
fn bad(m: impl Into<String>) -> ProducerError {
    ProducerError(m.into())
}
fn put_f32(b: &mut [u8], at: usize, v: f32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
fn put_u32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

// ------------------------------------------------------------ terrain CB4 ----

/// Bytes of the terrain-cache compute CB4 (BMTC1101 header bytes 16..688).
pub const TERRAIN_CB4_BYTES: usize = 672;
/// Bytes per terrain layer in CB4 (four 16-byte rows).
pub const TERRAIN_LAYER_STRIDE: usize = 64;
/// Layers the CB4 layout holds before the path tail at byte 640.
pub const TERRAIN_MAX_LAYERS: usize = 10;

/// How many `terrainLayers` the game's biome descriptor keeps, in JSON order.
///
/// - STATIC (the biome parser and the CB4 layer packer): the parser appends the layers
///   in array order and leaves the loop when the descriptor's fixed-capacity layer array is full (count ==
///   capacity). The packer writes `count` 64-byte layer rows with no clamp and re-reads the loop bound from the
///   CB4 count field at byte 656.
/// - DEDUCED: the capacity is 10. At least 10, because the act1_outdoors capture holds 10 layers (CB4 672/672).
///   At most 10: an 11th row would land on bytes 640..671 and write its ParallaxScale (1.0f in both installed
///   11-layer biomes, expansion_siege and expansion_wildtemple_tempenter) over the count field, so the packer
///   would run far past the 672-byte CB4; the game opens those levels.
///
/// `D2R_TERRAIN_LAYER_CAP=0`: no cap (an 11-layer biome is refused, as before).
pub fn layer_cap() -> Option<usize> {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    ON.get_or_init(|| std::env::var("D2R_TERRAIN_LAYER_CAP").map_or(true, |v| v.trim() != "0")).then_some(TERRAIN_MAX_LAYERS)
}

/// `layers` (a biome block's `terrainLayers` array) cut to
/// [`layer_cap`], for the grass rows and the clutter table, so they read the same layers as terrain CB4
/// and the texture arrays. Borrowed when nothing is cut (every biome with at most 10 layers, or the cap off).
/// DATA: layer 10 of both installed 11-layer biomes has GrassDensity 0 and an empty Clutter list, so the cut
/// changes no drawn grass or clutter; without it that layer filled the next biome slot of the grass rows
/// (row 2920 + 10 * 15) and opened clutter biome slot 1.
pub fn capped_layers(layers: &serde_json::Value) -> std::borrow::Cow<'_, serde_json::Value> {
    match (layer_cap(), layers.as_array()) {
        (Some(cap), Some(a)) if a.len() > cap => std::borrow::Cow::Owned(serde_json::Value::Array(a[..cap].to_vec())),
        _ => std::borrow::Cow::Borrowed(layers),
    }
}

/// The four terrain data sets of a biome file (`terrainData<Quality>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerrainDataSet {
    Ultra,
    High,
    Med,
    Low,
}
impl TerrainDataSet {
    pub fn key(self) -> &'static str {
        match self {
            Self::Ultra => "terrainDataUltra",
            Self::High => "terrainDataHigh",
            Self::Med => "terrainDataMed",
            Self::Low => "terrainDataLow",
        }
    }
}

/// Terrain-cache CB4 from a biome file (`data/hd/env/biome/<biome>.json`).
///
/// Layout (field-to-offset join STATIC: TerrainLayer property getters and the TerrainData
/// path-tail serializer; CPU: equals the region24 capture for act1_outdoors):
/// - per layer `i` at `64 i`: row 0 = HeightBlendThreshold, NoiseScale, NoiseTilingOffset,
///   HeightBias (f32); row 1 = ParallaxScale (f32), IsNoiseInverted (u32 0/1),
///   NormalIntensity (f32), then 4 bytes the game does not write; rows 2/3 not written;
/// - byte 640: pathEdgeThresholdMin, pathEdgeThresholdMax (f32), pathEdgeIndex (u32);
/// - byte 656: layer count (u32), pathSmoothingWeight (f32).
///
/// Bytes the game leaves unwritten are zero here; the capture holds zero there and the
/// original terrain compute shader does not read them (936p CB walk).
///
/// Which `terrainData<Quality>` the game selects for a given graphics setting is
/// UNRESOLVED; act1_outdoors Ultra, High and Med are identical (Low differs).
pub fn terrain_cb4(biome_json: &[u8], set: TerrainDataSet) -> Result<[u8; TERRAIN_CB4_BYTES]> {
    let biome: Value = serde_json::from_slice(strip_bom(biome_json)).map_err(|e| bad(format!("biome json: {e}")))?;
    let data = biome.get(set.key()).ok_or_else(|| bad(format!("biome has no {}", set.key())))?;
    let layers = data["terrainLayers"].as_array().ok_or_else(|| bad("terrainLayers missing"))?;
    let layers = &layers[..layers.len().min(layer_cap().unwrap_or(usize::MAX))];
    if layers.is_empty() || layers.len() > TERRAIN_MAX_LAYERS {
        return Err(bad(format!("{} terrain layers (1..={TERRAIN_MAX_LAYERS} fit CB4)", layers.len())));
    }
    let num = |o: &Value, k: &str| -> Result<f32> { o[k].as_f64().map(|v| v as f32).ok_or_else(|| bad(format!("{k} missing or not a number"))) };
    let mut b = [0u8; TERRAIN_CB4_BYTES];
    for (i, l) in layers.iter().enumerate() {
        let at = i * TERRAIN_LAYER_STRIDE;
        put_f32(&mut b, at, num(l, "HeightBlendThreshold")?);
        put_f32(&mut b, at + 4, num(l, "NoiseScale")?);
        put_f32(&mut b, at + 8, num(l, "NoiseTilingOffset")?);
        put_f32(&mut b, at + 12, num(l, "HeightBias")?);
        put_f32(&mut b, at + 16, num(l, "ParallaxScale")?);
        let inverted = l["IsNoiseInverted"].as_bool().ok_or_else(|| bad("IsNoiseInverted missing"))?;
        put_u32(&mut b, at + 20, inverted as u32);
        put_f32(&mut b, at + 24, num(l, "NormalIntensity")?);
    }
    put_f32(&mut b, 640, num(data, "pathEdgeThresholdMin")?);
    put_f32(&mut b, 644, num(data, "pathEdgeThresholdMax")?);
    let edge = data["pathEdgeIndex"].as_u64().ok_or_else(|| bad("pathEdgeIndex missing"))?;
    put_u32(&mut b, 648, u32::try_from(edge).map_err(|_| bad("pathEdgeIndex range"))?);
    put_u32(&mut b, 656, layers.len() as u32);
    put_f32(&mut b, 660, num(data, "pathSmoothingWeight")?);
    Ok(b)
}
fn strip_bom(b: &[u8]) -> &[u8] {
    b.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(b)
}

// ---------------------------------------------------------- sampler table ----

/// One D3D12_SAMPLER_DESC (52 bytes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SamplerDesc {
    pub filter: u32,
    pub address: [u32; 3],
    pub mip_bias: f32,
    pub max_anisotropy: u32,
    pub comparison: u32,
    pub border: [f32; 4],
    pub min_lod: f32,
    pub max_lod: f32,
}
pub const SAMPLER_DESC_BYTES: usize = 52;
pub const SAMPLER_COUNT: usize = 11;
/// Highest sampler quality index (Texture Anisotropy setting 0..4).
pub const MAX_SAMPLER_QUALITY: u32 = 4;

const fn desc(filter: u32, address: u32, max_anisotropy: u32, comparison: u32, border: f32) -> SamplerDesc {
    SamplerDesc { filter, address: [address; 3], mip_bias: 0.0, max_anisotropy, comparison, border: [border; 4], min_lod: 0.0, max_lod: 16.0 }
}
/// The global graphics sampler table s0..s10 at quality 0, as the game writes it at start-up
/// (STATIC: renderer pool initializer, per-quality descriptor writer and the D3D12
/// `CreateSampler` conversion; EMULATED too). Filter 0x15 = min/mag/mip linear,
/// 0x0 = point, 0x55 = anisotropic, 0x95 = comparison linear; address 1 wrap, 2 mirror,
/// 3 clamp, 4 border; comparison 1 never, 2 less, 5 greater.
pub const SAMPLERS_QUALITY0: [SamplerDesc; SAMPLER_COUNT] = [
    desc(0x15, 1, 1, 1, 1.0), // s0 linear wrap (quality-dependent)
    desc(0x15, 3, 1, 1, 1.0), // s1 linear clamp (quality-dependent)
    desc(0x00, 1, 1, 1, 1.0), // s2 point wrap
    desc(0x00, 3, 1, 1, 1.0), // s3 point clamp
    desc(0x15, 4, 1, 1, 0.0), // s4 linear, transparent-black border
    desc(0x55, 2, 4, 1, 1.0), // s5 anisotropic x4 mirror
    desc(0x95, 4, 1, 5, 0.0), // s6 comparison greater, border
    desc(0x95, 4, 1, 2, 0.0), // s7 comparison less, border
    desc(0x00, 1, 1, 1, 1.0), // s8 point wrap
    desc(0x00, 1, 1, 1, 1.0), // s9 point wrap
    desc(0x00, 1, 1, 1, 1.0), // s10 point wrap
];

/// The table at sampler quality `quality` (the Texture Anisotropy setting value, 0..=4):
/// only s0/s1 change, MaxAnisotropy = 2^quality, and the conversion turns MaxAnisotropy >= 2
/// into the anisotropic filter 0x55 (STATIC). Same rule as `map_environment::original_sampler_table_at`.
pub fn sampler_table(quality: u32) -> Result<[SamplerDesc; SAMPLER_COUNT]> {
    if quality > MAX_SAMPLER_QUALITY {
        return Err(bad("sampler quality 0..4"));
    }
    let mut t = SAMPLERS_QUALITY0;
    let aniso = 1u32 << quality;
    for s in &mut t[..2] {
        s.max_anisotropy = aniso;
        if aniso >= 2 {
            s.filter = 0x55;
        }
    }
    Ok(t)
}
/// The table as the 11 x 52 byte D3D12_SAMPLER_DESC array.
pub fn sampler_table_bytes(table: &[SamplerDesc; SAMPLER_COUNT]) -> [u8; SAMPLER_COUNT * SAMPLER_DESC_BYTES] {
    let mut b = [0u8; SAMPLER_COUNT * SAMPLER_DESC_BYTES];
    for (i, s) in table.iter().enumerate() {
        let at = i * SAMPLER_DESC_BYTES;
        put_u32(&mut b, at, s.filter);
        for (k, a) in s.address.iter().enumerate() {
            put_u32(&mut b, at + 4 + 4 * k, *a);
        }
        put_f32(&mut b, at + 16, s.mip_bias);
        put_u32(&mut b, at + 20, s.max_anisotropy);
        put_u32(&mut b, at + 24, s.comparison);
        for (k, c) in s.border.iter().enumerate() {
            put_f32(&mut b, at + 28 + 4 * k, *c);
        }
        put_f32(&mut b, at + 44, s.min_lod);
        put_f32(&mut b, at + 48, s.max_lod);
    }
    b
}

// ----------------------------------------------------------- bloom base CB ----

pub const BLOOM_BASE_BYTES: usize = 32;
/// Word 6 of every bloom draw constant: a game constant, read by `ps_bloom_apply_p` as CB4[1].z
/// (STATIC).
pub const BLOOM_WORD6: f32 = 0.0015625;
/// Word 7: the game leaves a pre-existing stack word there; its producer is UNRESOLVED.
/// The selected no-noise bloom programs do not read it. The retained host value is 0.
pub const BLOOM_WORD7_HOST: u32 = 0;

/// 32-byte bloom draw constant: words 0..3 = bloomCutoff, bloomIntensity, bloomSoftness,
/// bloomSoftnessMultiplier of the active visual profile (data file
/// `data/hd/env/vis/*.json`); words 4/5 = 1 / source texture width and height (runtime);
/// word 6 = [`BLOOM_WORD6`]; word 7 = [`BLOOM_WORD7_HOST`].
///
/// Whether the game blends the bloom fields across time-of-day profiles like the light
/// fields is UNRESOLVED; every Act I outdoor profile has (1, 1, 0, 1), so it does not
/// matter there.
pub fn bloom_base(profile_bloom: [f32; 4], source_size: (u32, u32)) -> Result<[u8; BLOOM_BASE_BYTES]> {
    if source_size.0 == 0 || source_size.1 == 0 || !profile_bloom.iter().all(|v| v.is_finite()) {
        return Err(bad("bloom source size and profile fields"));
    }
    let mut b = [0u8; BLOOM_BASE_BYTES];
    for (k, v) in profile_bloom.iter().enumerate() {
        put_f32(&mut b, 4 * k, *v);
    }
    put_f32(&mut b, 16, 1.0 / source_size.0 as f32);
    put_f32(&mut b, 20, 1.0 / source_size.1 as f32);
    put_f32(&mut b, 24, BLOOM_WORD6);
    put_u32(&mut b, 28, BLOOM_WORD7_HOST);
    Ok(b)
}

// ------------------------------------------------- setter exposure container ----

/// Length of the retained exposure container (`moon36/camera.bin`).
pub const EXPOSURE_CONTAINER_BYTES: usize = 1568;
/// The only bytes of the container the SourceBank setter reads (CB10[0].x source).
pub const EXPOSURE_AT: usize = 1552;

/// Exposure container for the SourceBank setter: the setter reads only bytes
/// 1552..1556 (the exposure scalar, `environment::exposure_scalar` of the blended EV);
/// every other byte of `moon36/camera.bin` is an unrelated 4K camera bank that no setter
/// reads, so it is zero here.
pub fn exposure_container(exposure_scalar: f32) -> Result<[u8; EXPOSURE_CONTAINER_BYTES]> {
    if !exposure_scalar.is_finite() {
        return Err(bad("exposure scalar"));
    }
    let mut b = [0u8; EXPOSURE_CONTAINER_BYTES];
    put_f32(&mut b, EXPOSURE_AT, exposure_scalar);
    Ok(b)
}

#[cfg(test)]
#[path = "captured_inputs_tests.rs"]
mod tests;
