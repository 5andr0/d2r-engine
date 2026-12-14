//! The grass runtime template parts (`codes`, `tail`, `wind`) built in memory from the installed game files, the
//! same bytes the prepared entries `prep-runtime-grass` and `prep-runtime-grass-{stem}` of d2r-render-core
//! write to disk (layout and sources documented there).
use d2r_assets::shader_container::ShaderResource;

/// The Act I outdoors biome definition.
pub const ACT1_BIOME: &str = "data/hd/env/biome/act1_outdoors.json";
/// The original grass placement CS and grass visibility VS (all-default permutation of each).
pub const GRASS_SHADERS: [&str; 2] = ["data/hd/shaders/cs_grass_placement_c.bin", "data/hd/shaders/vs_grass_visibility_v.bin"];
/// The terrain layers of [`ACT1_BIOME`] whose `GrassTexture` fills the Act I atlas.
pub const ACT1_GRASS_LAYERS: [usize; 3] = [5, 6, 7];

static DIRECT_GRASS_SHADERS: std::sync::OnceLock<std::result::Result<std::sync::Arc<[u8]>, String>> =
    std::sync::OnceLock::new();

fn direct_grass_shader_codes(
    gf: &d2r_assets::gamefiles::GameFiles,
) -> std::result::Result<std::sync::Arc<[u8]>, String> {
    DIRECT_GRASS_SHADERS
        .get_or_init(|| {
            let mut out = Vec::new();
            for path in GRASS_SHADERS {
                let b = gf.read(path).map_err(|e| format!("runtime grass {path}: {e}"))?;
                let r = ShaderResource::parse(&b).map_err(|e| format!("runtime grass {path}: {e}"))?;
                let req: Vec<(&str, &str)> = r.symbols.iter().map(|sym| (sym.name.as_str(), "0")).collect();
                let key = r.key(&req).map_err(|e| format!("runtime grass {path}: {e}"))?;
                let dxbc = r.dxbc(key).map_err(|e| format!("runtime grass {path}: {e}"))?;
                out.extend_from_slice(&(dxbc.len() as u32).to_le_bytes());
                out.extend_from_slice(dxbc);
            }
            Ok(out.into())
        })
        .clone()
}

/// Active grass texture slices `(layer_index, lowercased_casc_path)` of any biome JSON
/// (matching `BiomeGrass::slices` of d2r-render-core: every layer 0..10 with positive `GrassDensity` in any
/// `terrainData*` block, else the first layer with a non-empty `GrassTexture`).
pub fn biome_grass_slices(v: &serde_json::Value) -> std::result::Result<Vec<(usize, String)>, String> {
    let ultra = v["terrainDataUltra"]["terrainLayers"]
        .as_array()
        .ok_or_else(|| "runtime grass: missing terrainDataUltra.terrainLayers".to_string())?;
    let dense = |l: usize| {
        ["terrainDataLow", "terrainDataMed", "terrainDataHigh", "terrainDataUltra"]
            .iter()
            .any(|b| v[b]["terrainLayers"][l]["GrassDensity"].as_f64().is_some_and(|d| d > 0.0))
    };
    let tex = |l: usize| {
        ultra[l]["GrassTexture"]
            .as_str()
            .filter(|t| !t.is_empty())
            .map(str::to_lowercase)
    };
    let mut out: Vec<(usize, String)> = (0..ultra.len().min(10))
        .filter(|&l| dense(l))
        .map(|l| {
            tex(l)
                .map(|t| (l, t))
                .ok_or_else(|| format!("runtime grass: layer {l} has GrassDensity but no GrassTexture"))
        })
        .collect::<std::result::Result<_, _>>()?;
    if out.is_empty() {
        out.extend((0..ultra.len().min(10)).find_map(|l| tex(l).map(|t| (l, t))));
    }
    if out.is_empty() {
        return Err("runtime grass: biome has no GrassTexture".into());
    }
    Ok(out)
}

/// Day visual profile path (wind source) of any biome JSON
/// (matching `BiomeGrass::day_profile`: first `visualDataFilenames` entry ending `_day.json`,
/// else the first entry).
pub fn biome_grass_day_profile(v: &serde_json::Value) -> std::result::Result<String, String> {
    let names: Vec<String> = v["visualDataFilenames"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| e["visualDataFilename"].as_str().or_else(|| e.as_str()))
        .map(str::to_lowercase)
        .collect();
    names
        .iter()
        .find(|n| n.ends_with("_day.json"))
        .or_else(|| names.first())
        .cloned()
        .ok_or_else(|| "runtime grass: biome has no visualDataFilenames".into())
}

/// Build `(codes, tail, wind)` for ANY biome `stem` (`act1_outdoors`, `act2_desert`,
/// `act3_jungle`, `act5_harrogath`, etc.) directly in memory from active CASC `GameFiles`
/// (parallel scoped-thread decode of active grass `.texture` mip chains, shared OnceLock DXBC codes,
/// ~10-25 ms, 0 disk bytes; eliminates ~56 MiB loose `runtime-grass.d12` dumps per biome).
/// Byte-for-byte identical to d2r-render-core `RuntimeGrass::prepare` (`act1_outdoors`) and `BiomeGrass::prepare`.
pub fn build_direct_biome_parts(
    gf: &d2r_assets::gamefiles::GameFiles,
    stem: &str,
) -> std::result::Result<(std::sync::Arc<[u8]>, std::sync::Arc<[u8]>, std::sync::Arc<[u8]>), String> {
    let t0 = std::time::Instant::now();
    let is_act1 = stem.eq_ignore_ascii_case("act1_outdoors");
    let biome_path = if is_act1 {
        ACT1_BIOME.to_string()
    } else {
        format!("data/hd/env/biome/{}.json", stem.to_ascii_lowercase())
    };
    let biome = gf.read(&biome_path).map_err(|e| format!("runtime grass {biome_path}: {e}"))?;
    let biome = biome.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&biome);
    let v: serde_json::Value =
        serde_json::from_slice(biome).map_err(|e| format!("runtime grass {biome_path}: {e}"))?;
    let layer_paths: Vec<(usize, String)> = if is_act1 {
        let layers = &v["terrainDataUltra"]["terrainLayers"];
        let mut lp = Vec::with_capacity(ACT1_GRASS_LAYERS.len());
        for &layer in &ACT1_GRASS_LAYERS {
            let path = layers[layer]["GrassTexture"]
                .as_str()
                .ok_or_else(|| format!("runtime grass: layer {layer} GrassTexture"))?
                .to_lowercase();
            lp.push((layer, path));
        }
        lp
    } else {
        biome_grass_slices(&v)?
    };
    let wind_profile_path = if is_act1 {
        crate::bank_template::ACT1_OUTDOORS_DAY.to_string()
    } else {
        biome_grass_day_profile(&v)?
    };

    // Read shared DXBC shader codes + wind + decode all active grass texture mip chains in parallel.
    let (codes_res, wind_res, chains_res) = std::thread::scope(|s| {
        let codes_h = s.spawn(|| direct_grass_shader_codes(gf));
        let wind_h = s.spawn(|| -> std::result::Result<Vec<u8>, String> {
            let profile = gf
                .read(&wind_profile_path)
                .map_err(|e| format!("runtime grass wind {wind_profile_path}: {e}"))?;
            let profile = profile.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&profile);
            let wind = crate::bank_template::profile_wind(profile).map_err(|e| format!("runtime grass wind: {e}"))?;
            let mut w = b"D2GWIND1".to_vec();
            for x in wind.iter().map(|v| v.to_bits()).chain(crate::bank_template::CB10_57_BITS) {
                w.extend_from_slice(&x.to_le_bytes());
            }
            Ok(w)
        });
        let tex_handles: Vec<_> = layer_paths
            .iter()
            .map(|(layer, path)| {
                let layer = *layer;
                let path = path.as_str();
                s.spawn(move || -> std::result::Result<(usize, Vec<d2r_assets::texture::importer::Rgba>), String> {
                    let bytes = gf.read(path).map_err(|e| format!("runtime grass {path}: {e}"))?;
                    let i32_at = |at: usize| {
                        bytes
                            .get(at..at + 4)
                            .map(|x| i32::from_le_bytes(x.try_into().unwrap()))
                            .ok_or_else(|| format!("runtime grass {path}: truncated texture"))
                    };
                    let (w, h, levels) = (i32_at(8)?, i32_at(12)?, i32_at(28)?);
                    let mut first = 0;
                    while first + 1 < levels && (w >> first).max(h >> first) > 1024 {
                        first += 1;
                    }
                    let mut chain = Vec::new();
                    for level in first..levels {
                        let (ew, eh) = ((w >> level).max(1), (h >> level).max(1));
                        let img = d2r_assets::texture::importer::decode(&bytes, ew.max(eh))
                            .map_err(|e| format!("runtime grass {path}: {e}"))?;
                        if (img.width as i32, img.height as i32) != (ew, eh) {
                            return Err("runtime grass: stored mip selection mismatch".into());
                        }
                        chain.push(img);
                    }
                    Ok((layer, chain))
                })
            })
            .collect();
        let mut chains = Vec::with_capacity(tex_handles.len());
        let mut chain_err: Option<String> = None;
        for h in tex_handles {
            match h.join() {
                Ok(Ok(c)) => chains.push(c),
                Ok(Err(e)) => {
                    if chain_err.is_none() {
                        chain_err = Some(e);
                    }
                }
                Err(_) => {
                    if chain_err.is_none() {
                        chain_err = Some("runtime grass decode thread panicked".into());
                    }
                }
            }
        }
        let codes = codes_h.join().unwrap_or_else(|_| Err("runtime grass shader thread panicked".into()));
        let wind = wind_h.join().unwrap_or_else(|_| Err("runtime grass wind thread panicked".into()));
        let chains = match chain_err {
            Some(e) => Err(e),
            None => Ok(chains),
        };
        (codes, wind, chains)
    });
    let codes = codes_res?;
    let wind = wind_res?;
    let chains = chains_res?;
    let dims: Vec<(u32, u32)> = chains[0].1.iter().map(|m| (m.width, m.height)).collect();
    if chains
        .iter()
        .any(|(_, c)| c.iter().map(|m| (m.width, m.height)).collect::<Vec<_>>() != dims)
    {
        return Err(format!("runtime grass {stem}: grass atlas mip chains differ in size"));
    }
    let tail_bytes: usize = 16 + 10 * dims.iter().map(|(w, h)| 4 + (*w as usize) * (*h as usize) * 4).sum::<usize>();
    let mut tail = Vec::with_capacity(tail_bytes);
    for x in [dims[0].0, dims[0].1, dims.len() as u32, 10] {
        tail.extend_from_slice(&x.to_le_bytes());
    }
    for layer in 0..10 {
        let chain = chains.iter().find(|(l, _)| *l == layer).map(|(_, c)| c);
        for (mip, (w, h)) in dims.iter().enumerate() {
            let n = (*w as usize) * (*h as usize) * 4;
            tail.extend_from_slice(&(n as u32).to_le_bytes());
            match chain {
                Some(c) => tail.extend_from_slice(&c[mip].pixels),
                None => tail.resize(tail.len() + n, 0),
            }
        }
    }
    eprintln!(
        "grass template: direct biome={stem} parallel CASC ({:.1} MiB tail, {} active layers, {} B codes, {} B wind) in {:.0} ms (0 disk bytes; D2R_GRASS_DIRECT=0 off)",
        tail.len() as f64 / (1u64 << 20) as f64,
        chains.len(),
        codes.len(),
        wind.len(),
        t0.elapsed().as_secs_f64() * 1e3
    );
    Ok((codes, tail.into(), wind.into()))
}

/// Build `(codes, tail, wind)` directly in memory from active CASC `GameFiles`
/// (Act I `act1_outdoors`, decoding the 3 grass `.texture` files concurrently across 3 threads,
/// ~20 ms, 0 disk bytes). Byte-for-byte identical to `RuntimeGrass::prepare`.
pub fn build_direct_parts(
    gf: &d2r_assets::gamefiles::GameFiles,
) -> std::result::Result<(std::sync::Arc<[u8]>, std::sync::Arc<[u8]>, std::sync::Arc<[u8]>), String> {
    build_direct_biome_parts(gf, "act1_outdoors")
}
