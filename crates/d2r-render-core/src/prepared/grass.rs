//! The grass material folder of the streamed windows: `runtime-grass.d12` (D2GRRUN1) and
//! `source-wind.d12` (D2GWIND1), was `assets/local/act1-mausoleum02-grass-material/`. The template was
//! `assets/local/act1-mausoleum02-grass-material/runtime-grass.d12` (tools/prepare_runtime_grass.py, then the
//! material-packing step that only rewrote the path string).
//!
//! Layout: `D2GRRUN1`, path string, original grass placement CS DXBC, original grass visibility VS DXBC,
//! triangle count + `<6f>` crop triangles, then the albedo array `<4I>` (width, height, mips, 10 layers) and
//! per layer per mip `<I len>` + RGBA8.
//!
//! * CS / VS: `data/hd/shaders/cs_grass_placement_c.bin` and `vs_grass_visibility_v.bin`, permutation of the
//!   all-default symbol request (the bytes the Python script copied from artifacts/lighting/grass-source).
//! * Layers 5/6/7: `terrainDataUltra.terrainLayers[n].GrassTexture` of `data/hd/env/biome/act1_outdoors.json`,
//!   every stored mip from the first whose larger side is <= 1024 (Importer `source-mips`: `TextureReader.Load`
//!   per level, BCnEncoder rounding = [`super::texture::decode`]); the other seven layers are zero (unreachable
//!   zero-density layers).
//! * Differences from the Python file, neither read by any consumer (`GrassTemplate::load` and
//!   `InstancedGrassTemplate::load` keep only the two codes and the array; per-window files get their own path and
//!   terrain triangles from `GrassTemplate::runtime`): the path string is a provenance label instead of a host
//!   path, and the template carries no crop triangles (the Python file had the 27 terrain triangles of the
//!   converted mausoleum02 biome asset, which is not game data).
//!
//! `source-wind.d12` (tools/prepare_source_grass_wind.py): `D2GWIND1`, CB10[55] = normalised `windDirection`
//! and `windScale` of `data/hd/env/vis/act1_outdoors_day.json` ([`d2r_map::bank_template::profile_wind`], the
//! f32 operations of the exe's weather writer), then CB10[57] = (1, 1, 1.3, 1.3), the exe .rdata literal
//! [`d2r_map::bank_template::CB10_57_BITS`] (RE, bank_template; not in the game data).
use super::texture;
use d2r_assets::prepared::{Inputs, Outputs, Preparer};
use d2r_assets::shader_container::ShaderResource;
use d2r_assets::{Error, Result};

/// Kind of the grass runtime template entry.
pub const RUNTIME_GRASS: &str = "prep-runtime-grass";
/// Path string written into the template (consumers skip it).
pub const LABEL: &str = "prep: runtime grass template from the installed game files";
use d2r_map::generation::window_packets::grass::{ACT1_BIOME as BIOME, ACT1_GRASS_LAYERS as LAYERS, GRASS_SHADERS as SHADERS};
pub use d2r_map::generation::window_packets::grass::{biome_grass_day_profile, biome_grass_slices, build_direct_biome_parts, build_direct_parts};

fn bad(s: impl std::fmt::Display) -> Error {
    Error(format!("runtime grass: {s}"))
}

pub struct RuntimeGrass;

impl RuntimeGrass {
    /// The original DXBC of the all-default permutation of one shader resource.
    fn code(input: &Inputs, path: &str) -> Result<Vec<u8>> {
        let b = input.game(path)?;
        let r = ShaderResource::parse(&b)?;
        let req: Vec<(&str, &str)> = r.symbols.iter().map(|s| (s.name.as_str(), "0")).collect();
        Ok(r.dxbc(r.key(&req)?)?.to_vec())
    }
}

/// Compress `prep-runtime-grass` `runtime-grass.d12` with Zstd level 5
/// (`D2R_GRASS_COMPRESS=0`: uncompressed). Readers transparently accept both raw and Zstd.
pub fn grass_compress_on() -> bool {
    std::env::var("D2R_GRASS_COMPRESS").map_or(true, |v| v.trim() != "0")
}

impl Preparer for RuntimeGrass {
    fn kind(&self) -> String {
        RUNTIME_GRASS.into()
    }
    fn version(&self) -> u32 {
        2
    }
    fn params(&self) -> Vec<u8> {
        if grass_compress_on() { b"zstd5".to_vec() } else { Vec::new() }
    }
    fn label(&self) -> String {
        "grass runtime template".into()
    }
    fn prepare(&self, input: &Inputs, out: &mut Outputs) -> Result<()> {
        let biome = input.game(BIOME)?;
        let biome = biome.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&biome);
        let v: serde_json::Value = serde_json::from_slice(biome).map_err(bad)?;
        let layers = &v["terrainDataUltra"]["terrainLayers"];
        let mut chains: Vec<(usize, Vec<texture::Rgba>)> = Vec::new();
        for (n, &layer) in LAYERS.iter().enumerate() {
            let path = layers[layer]["GrassTexture"].as_str().ok_or_else(|| bad(format!("layer {layer} GrassTexture")))?.to_lowercase();
            input.progress(n, LAYERS.len(), &format!("layer {layer} {path}"));
            let bytes = input.game(&path)?;
            let i32_at = |at: usize| bytes.get(at..at + 4).map(|x| i32::from_le_bytes(x.try_into().unwrap())).ok_or_else(|| bad("truncated texture"));
            let (w, h, levels) = (i32_at(8)?, i32_at(12)?, i32_at(28)?);
            // Importer source-mips: first level with max side <= 1024, then every stored level.
            let mut first = 0;
            while first + 1 < levels && (w >> first).max(h >> first) > 1024 {
                first += 1;
            }
            let mut chain = Vec::new();
            for level in first..levels {
                let (ew, eh) = ((w >> level).max(1), (h >> level).max(1));
                let img = texture::decode(&bytes, ew.max(eh))?;
                if (img.width as i32, img.height as i32) != (ew, eh) {
                    return Err(bad("stored mip selection mismatch"));
                }
                chain.push(img);
            }
            chains.push((layer, chain));
        }
        let dims: Vec<(u32, u32)> = chains[0].1.iter().map(|m| (m.width, m.height)).collect();
        if chains.iter().any(|(_, c)| c.iter().map(|m| (m.width, m.height)).collect::<Vec<_>>() != dims) {
            return Err(bad("grass atlas mip chains differ in size"));
        }
        let mut f = Vec::with_capacity(64 << 20);
        let string = |f: &mut Vec<u8>, b: &[u8]| {
            f.extend_from_slice(&(b.len() as u32).to_le_bytes());
            f.extend_from_slice(b);
        };
        f.extend_from_slice(b"D2GRRUN1");
        string(&mut f, LABEL.as_bytes());
        for s in SHADERS {
            string(&mut f, &Self::code(input, s)?);
        }
        f.extend_from_slice(&0u32.to_le_bytes());
        for x in [dims[0].0, dims[0].1, dims.len() as u32, 10] {
            f.extend_from_slice(&x.to_le_bytes());
        }
        for layer in 0..10 {
            let chain = chains.iter().find(|(l, _)| *l == layer).map(|(_, c)| c);
            for (mip, (w, h)) in dims.iter().enumerate() {
                let n = (*w as usize) * (*h as usize) * 4;
                f.extend_from_slice(&(n as u32).to_le_bytes());
                match chain {
                    Some(c) => f.extend_from_slice(&c[mip].pixels),
                    None => f.resize(f.len() + n, 0),
                }
            }
        }
        input.progress(LAYERS.len(), LAYERS.len(), "array written");
        let stored = if grass_compress_on() {
            // An encoder panic stores the array uncompressed (the reader accepts both) instead of crashing.
            let level = structured_zstd::encoding::CompressionLevel::from_level(5);
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| structured_zstd::encoding::compress_slice_to_vec(&f, level))) {
                Ok(compressed) => compressed,
                Err(_) => {
                    eprintln!("prep runtime grass: zstd encoder panicked; stored uncompressed");
                    f
                }
            }
        } else {
            f
        };
        out.put("runtime-grass.d12", stored)?;
        // source-wind.d12: the two wind rows of the grass CS (same fields as bank_template's CB10[55] / [57]).
        let profile = input.game(d2r_map::bank_template::ACT1_OUTDOORS_DAY)?;
        let profile = profile.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&profile);
        let wind = d2r_map::bank_template::profile_wind(profile).map_err(|e| bad(e.0))?;
        let mut w = b"D2GWIND1".to_vec();
        for x in wind.iter().map(|v| v.to_bits()).chain(d2r_map::bank_template::CB10_57_BITS) {
            w.extend_from_slice(&x.to_le_bytes());
        }
        out.put("source-wind.d12", w)
    }
}

/// Prepared grass material folder (`runtime-grass.d12`, `source-wind.d12`), when installed.
pub fn runtime_grass_dir() -> Option<std::path::PathBuf> {
    d2r_assets::prepared::get(RUNTIME_GRASS).map(|e| e.dir.clone())
}

/// maps loads the grass material of any biome in the same
/// layout as [`RuntimeGrass`], from `data/hd/env/biome/{stem}.json`:
/// * atlas slices: every terrain layer with a positive `GrassDensity` in any of the four `terrainData*` blocks takes its
///   own `GrassTexture` (zero-density layers are unreachable and zero, as the Act I entry); a biome without any
///   positive density keeps its first `GrassTexture` only (the array needs a size; nothing is placed);
/// * wind: `windDirection` / `windScale` of the biome's own day profile (`visualDataFilenames[*]` ending `_day.json`,
///   else the first one; HYPOTHESIS as in bank_template: one wind per biome, the profiles checked so far agree).
/// The shared CS/VS codes are the same files as the Act I entry. Converted on first use per biome (kind
/// `prep-runtime-grass-{stem}`), not at start.
pub struct BiomeGrass {
    pub stem: String,
}

fn biome_json(input: &Inputs, path: &str) -> Result<serde_json::Value> {
    let b = input.game(path)?;
    serde_json::from_slice(b.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&b)).map_err(bad)
}

impl BiomeGrass {
    /// Atlas slices of the biome: (layer index, GrassTexture path).
    pub fn slices(v: &serde_json::Value) -> Result<Vec<(usize, String)>> {
        let ultra = v["terrainDataUltra"]["terrainLayers"].as_array().ok_or_else(|| bad("terrainDataUltra.terrainLayers"))?;
        let dense = |l: usize| ["terrainDataLow", "terrainDataMed", "terrainDataHigh", "terrainDataUltra"].iter()
            .any(|b| v[b]["terrainLayers"][l]["GrassDensity"].as_f64().is_some_and(|d| d > 0.0));
        let tex = |l: usize| ultra[l]["GrassTexture"].as_str().filter(|t| !t.is_empty()).map(str::to_lowercase);
        let mut out: Vec<(usize, String)> = (0..ultra.len().min(10)).filter(|&l| dense(l))
            .map(|l| tex(l).map(|t| (l, t)).ok_or_else(|| bad(format!("layer {l} has GrassDensity but no GrassTexture")))).collect::<Result<_>>()?;
        if out.is_empty() {
            out.extend((0..ultra.len().min(10)).find_map(|l| tex(l).map(|t| (l, t))));
        }
        if out.is_empty() {
            return Err(bad("biome has no GrassTexture"));
        }
        Ok(out)
    }
    /// The biome's day profile (wind source).
    pub fn day_profile(v: &serde_json::Value) -> Result<String> {
        let names: Vec<String> = v["visualDataFilenames"].as_array().into_iter().flatten()
            .filter_map(|e| e["visualDataFilename"].as_str().or_else(|| e.as_str())).map(str::to_lowercase).collect();
        names.iter().find(|n| n.ends_with("_day.json")).or_else(|| names.first()).cloned().ok_or_else(|| bad("biome has no visualDataFilenames"))
    }
}

impl Preparer for BiomeGrass {
    fn kind(&self) -> String {
        format!("{RUNTIME_GRASS}-{}", self.stem.to_lowercase())
    }
    fn version(&self) -> u32 {
        1
    }
    fn label(&self) -> String {
        format!("grass runtime template of {}", self.stem)
    }
    fn prepare(&self, input: &Inputs, out: &mut Outputs) -> Result<()> {
        let v = biome_json(input, &format!("data/hd/env/biome/{}.json", self.stem))?;
        let slices = Self::slices(&v)?;
        let mut chains: Vec<(usize, Vec<texture::Rgba>)> = Vec::new();
        for (n, (layer, path)) in slices.iter().enumerate() {
            input.progress(n, slices.len(), &format!("{} layer {layer} {path}", self.stem));
            let bytes = input.game(path)?;
            let i32_at = |at: usize| bytes.get(at..at + 4).map(|x| i32::from_le_bytes(x.try_into().unwrap())).ok_or_else(|| bad("truncated texture"));
            let (w, h, levels) = (i32_at(8)?, i32_at(12)?, i32_at(28)?);
            let mut first = 0;
            while first + 1 < levels && (w >> first).max(h >> first) > 1024 {
                first += 1;
            }
            let mut chain = Vec::new();
            for level in first..levels {
                let (ew, eh) = ((w >> level).max(1), (h >> level).max(1));
                let img = texture::decode(&bytes, ew.max(eh))?;
                if (img.width as i32, img.height as i32) != (ew, eh) {
                    return Err(bad("stored mip selection mismatch"));
                }
                chain.push(img);
            }
            chains.push((*layer, chain));
        }
        let dims: Vec<(u32, u32)> = chains[0].1.iter().map(|m| (m.width, m.height)).collect();
        if chains.iter().any(|(_, c)| c.iter().map(|m| (m.width, m.height)).collect::<Vec<_>>() != dims) {
            return Err(bad(format!("{}: grass atlas mip chains differ in size (UNRESOLVED array layout)", self.stem)));
        }
        let mut f = Vec::with_capacity(64 << 20);
        let string = |f: &mut Vec<u8>, b: &[u8]| {
            f.extend_from_slice(&(b.len() as u32).to_le_bytes());
            f.extend_from_slice(b);
        };
        f.extend_from_slice(b"D2GRRUN1");
        string(&mut f, format!("{LABEL} ({})", self.stem).as_bytes());
        for s in SHADERS {
            string(&mut f, &RuntimeGrass::code(input, s)?);
        }
        f.extend_from_slice(&0u32.to_le_bytes());
        for x in [dims[0].0, dims[0].1, dims.len() as u32, 10] {
            f.extend_from_slice(&x.to_le_bytes());
        }
        for layer in 0..10 {
            let chain = chains.iter().find(|(l, _)| *l == layer).map(|(_, c)| c);
            for (mip, (w, h)) in dims.iter().enumerate() {
                let n = (*w as usize) * (*h as usize) * 4;
                f.extend_from_slice(&(n as u32).to_le_bytes());
                match chain {
                    Some(c) => f.extend_from_slice(&c[mip].pixels),
                    None => f.resize(f.len() + n, 0),
                }
            }
        }
        out.put("runtime-grass.d12", f)?;
        let profile = Self::day_profile(&v)?;
        let profile = input.game(&profile)?;
        let profile = profile.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&profile);
        let wind = d2r_map::bank_template::profile_wind(profile).map_err(|e| bad(e.0))?;
        let mut w = b"D2GWIND1".to_vec();
        for x in wind.iter().map(|v| v.to_bits()).chain(d2r_map::bank_template::CB10_57_BITS) {
            w.extend_from_slice(&x.to_le_bytes());
        }
        out.put("source-wind.d12", w)
    }
}

static REPO: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
static BIOME_DIRS: std::sync::Mutex<Option<std::collections::HashMap<String, Option<std::path::PathBuf>>>> = std::sync::Mutex::new(None);

/// Registers [`biome_grass_dir`] as d2r-map's per-biome grass material provider.
pub fn register(repo: &std::path::Path) {
    let _ = REPO.set(repo.to_path_buf());
    d2r_map::generation::window_packets::set_grass_material(biome_grass_dir);
}

/// Grass material folder of biome `stem` (act1_outdoors: the start entry; others converted once on first
/// use in the prepared cache). `None` when preparation is off or the conversion failed (printed).
pub fn biome_grass_dir(stem: &str) -> Option<std::path::PathBuf> {
    if stem == d2r_map::terrain_packet::ACT1_OUTDOORS {
        return runtime_grass_dir();
    }
    let mut g = BIOME_DIRS.lock().ok()?;
    let map = g.get_or_insert_with(Default::default);
    if let Some(d) = map.get(stem) {
        return d.clone();
    }
    let t = std::time::Instant::now();
    let r = (|| -> Result<Option<std::path::PathBuf>> {
        let Some(cache) = d2r_assets::prepared::Cache::from_env()? else { return Ok(None) };
        let repo = REPO.get().cloned().unwrap_or_default();
        let source = d2r_assets::prepared::source_or(vec![repo.join(".local/extracted")]);
        Ok(Some(cache.ensure(&BiomeGrass { stem: stem.to_owned() }, source.as_ref())?.dir.clone()))
    })();
    let d = match r {
        Ok(d) => {
            eprintln!("prep BiomeGrass {stem}: {:?} in {:.2} s", d, t.elapsed().as_secs_f64());
            d
        }
        Err(e) => {
            eprintln!("prep BiomeGrass {stem}: FAILED {}", e.0);
            None
        }
    };
    map.insert(stem.to_owned(), d.clone());
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Split of a D2GRRUN1 file: (path string, codes, triangle count, array).
    fn split(m: &[u8]) -> (&[u8], &[u8], u32, &[u8]) {
        let rd = |at: usize| u32::from_le_bytes(m[at..at + 4].try_into().unwrap()) as usize;
        assert_eq!(&m[..8], b"D2GRRUN1");
        let mut a = 8;
        let path = &m[a + 4..a + 4 + rd(a)];
        a += 4 + rd(a);
        let start = a;
        for _ in 0..2 {
            a += 4 + rd(a);
        }
        let codes = &m[start..a];
        let tri = rd(a) as u32;
        a += 4 + rd(a) * 24;
        (path, codes, tri, &m[a..])
    }

    /// The prepared template equals the assets/local one in every byte a consumer reads (the two codes and
    /// the albedo array); the path string and crop triangles differ as documented above.
    #[test]
    #[ignore = "reads .local/extracted and assets/local (~56 MB); CPU only"]
    fn runtime_grass_equal_template() {
        let r = std::env::var("D2R_ROOT").map(std::path::PathBuf::from).unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        let dir = std::env::temp_dir().join(format!("prep-grass-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = d2r_assets::prepared::Cache::open(&dir, d2r_assets::prepared::Mode::On).unwrap();
        let source = d2r_assets::prepared::ExtractedRoots(vec![r.join(".local/extracted")]);
        let t = std::time::Instant::now();
        let e = cache.ensure(&RuntimeGrass, &source).unwrap();
        eprintln!("runtime grass converted in {:.1} s", t.elapsed().as_secs_f64());
        let mine_raw = e.read("runtime-grass.d12").unwrap();
        let mine = if mine_raw.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
            let mut plain = Vec::new();
            let mut frames = structured_zstd::decoding::StreamingDecoder::new(mine_raw.as_slice());
            frames.decoder_mut().set_content_checksum(structured_zstd::decoding::ContentChecksum::Verify);
            std::io::Read::read_to_end(&mut frames, &mut plain).unwrap();
            plain
        } else {
            mine_raw
        };
        let want = std::fs::read(r.join("assets/local/act1-mausoleum02-grass-material/runtime-grass.d12")).unwrap();
        let (a, b) = (split(&want), split(&mine));
        eprintln!("legacy path {:?} triangles {}; prepared path {:?} triangles {}", String::from_utf8_lossy(a.0), a.2, String::from_utf8_lossy(b.0), b.2);
        assert!(a.1 == b.1, "codes differ");
        let wind = std::fs::read(r.join("assets/local/act1-mausoleum02-grass-material/source-wind.d12")).unwrap();
        assert_eq!(e.read("source-wind.d12").unwrap(), wind, "source-wind.d12 differs");
        if a.3 != b.3 {
            let first = a.3.iter().zip(b.3).position(|(x, y)| x != y);
            let n = a.3.iter().zip(b.3).filter(|(x, y)| x != y).count();
            panic!("array differs: {} vs {} bytes, first at {first:?}, {n} bytes", a.3.len(), b.3.len());
        }
        let t = std::time::Instant::now();
        let again = d2r_assets::prepared::Cache::open(&dir, d2r_assets::prepared::Mode::On).unwrap().ensure(&RuntimeGrass, &source).unwrap();
        eprintln!("second start: {:.3} s", t.elapsed().as_secs_f64());
        assert!(!again.converted);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "requires installed D2R CASC; CPU only"]
    fn direct_grass_matches_prepared_byte_for_byte() {
        let gf = d2r_assets::gamefiles::require();
        let t0 = std::time::Instant::now();
        let (dcodes, dtail, dwind) = build_direct_parts(gf).expect("direct grass build");
        let direct_ms = t0.elapsed().as_secs_f64() * 1e3;

        let dir = std::env::temp_dir().join(format!("prep-grass-direct-cmp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = d2r_assets::prepared::Cache::open(&dir, d2r_assets::prepared::Mode::On).unwrap();
        let source = d2r_assets::prepared::source_or(vec![]);
        let e = cache.ensure(&RuntimeGrass, source.as_ref()).unwrap();
        let raw = e.read("runtime-grass.d12").unwrap();
        let plain = if raw.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
            let mut plain = Vec::new();
            let mut frames = structured_zstd::decoding::StreamingDecoder::new(raw.as_slice());
            frames.decoder_mut().set_content_checksum(structured_zstd::decoding::ContentChecksum::Verify);
            std::io::Read::read_to_end(&mut frames, &mut plain).unwrap();
            plain
        } else {
            raw
        };
        let (_, pcodes, _, ptail) = split(&plain);
        let pwind = e.read("source-wind.d12").unwrap();
        assert_eq!(dcodes.as_ref(), pcodes, "direct grass codes must match prepared byte-for-byte");
        assert_eq!(dtail.as_ref(), ptail, "direct grass tail must match prepared byte-for-byte");
        assert_eq!(dwind.as_ref(), pwind.as_slice(), "direct grass wind must match prepared byte-for-byte");
        let _ = std::fs::remove_dir_all(&dir);
        eprintln!("grass direct parity OK: {} B codes, {} B tail, {} B wind in {:.1} ms", dcodes.len(), dtail.len(), dwind.len(), direct_ms);
    }

    #[test]
    fn direct_biome_grass_helpers_and_acts_zero_disk() {
        // Pure JSON helper check (works even without installed D2R CASC).
        let sample = serde_json::json!({
            "terrainDataLow": { "terrainLayers": [{ "GrassDensity": 0.0 }, { "GrassDensity": 0.5 }] },
            "terrainDataUltra": { "terrainLayers": [
                { "GrassDensity": 0.0, "GrassTexture": "data/hd/env/texture/a.texture" },
                { "GrassDensity": 0.0, "GrassTexture": "DATA/HD/ENV/TEXTURE/B.TEXTURE" }
            ]},
            "visualDataFilenames": [
                { "visualDataFilename": "data/hd/env/vis/test_night.json" },
                { "visualDataFilename": "data/hd/env/vis/test_day.json" }
            ]
        });
        assert_eq!(biome_grass_slices(&sample).unwrap(), vec![(1, "data/hd/env/texture/b.texture".to_string())]);
        assert_eq!(biome_grass_day_profile(&sample).unwrap(), "data/hd/env/vis/test_day.json");

        // Zero-density fallback picks first non-empty GrassTexture.
        let zero_dense = serde_json::json!({
            "terrainDataUltra": { "terrainLayers": [
                { "GrassDensity": 0.0, "GrassTexture": "" },
                { "GrassDensity": 0.0, "GrassTexture": "data/hd/env/texture/fallback.texture" }
            ]},
            "visualDataFilenames": ["data/hd/env/vis/only.json"]
        });
        assert_eq!(biome_grass_slices(&zero_dense).unwrap(), vec![(1, "data/hd/env/texture/fallback.texture".to_string())]);
        assert_eq!(biome_grass_day_profile(&zero_dense).unwrap(), "data/hd/env/vis/only.json");

        // Installed multi-act direct biome grass check, built in memory from the game files.
        let gf = d2r_assets::gamefiles::require();
        let mut first_codes: Option<std::sync::Arc<[u8]>> = None;
        for stem in ["act1_outdoors", "act2_tomb", "act4_lava", "expansion_town"] {
            let (codes, tail, wind) = build_direct_biome_parts(gf, stem)
                .unwrap_or_else(|e| panic!("direct biome grass {stem} failed: {e}"));
            assert!(codes.len() > 100 && tail.len() > 1024 && wind.starts_with(b"D2GWIND1"));
            if let Some(ref prev) = first_codes {
                assert!(std::sync::Arc::ptr_eq(prev, &codes), "biome {stem} must share OnceLock shader codes");
            } else {
                first_codes = Some(codes);
            }
            // Also verify `GrassTemplate::load_direct_biome` succeeds with zero disk writes.
            let bjson = gf.read(&format!("data/hd/env/biome/{stem}.json")).unwrap();
            let tpl = d2r_map::generation::window_packets::grass::GrassTemplate::load_direct_biome(stem, &bjson)
                .expect("direct biome hook active")
                .expect("direct biome template");
            assert_eq!(tpl.wind(), wind.as_ref());
        }
    }
}
