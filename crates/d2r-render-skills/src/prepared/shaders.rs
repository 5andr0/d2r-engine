//! Original popcorn uber shader permutations, the 862 builder's `shader(features, billboard)`
//! (artifacts/research/shaders/shader-metadata.json order) read from the installed shader resources with
//! the original PRM selection (`d2r_assets::shader_container`): key = sum of value ordinals (value
//! `features[name]`, default "0") times the SYM multipliers.
use d2r_assets::shader_container::{OwnedShaderResource, ShaderResource};
use d2r_assets::{Error, Result};
use std::collections::BTreeMap;
use std::sync::Arc;

pub const MESH: [&str; 2] = ["vs_popcorn_uber_mesh_v", "ps_popcorn_uber_mesh_p"];
pub const BILLBOARD: [&str; 2] = ["vs_popcorn_uber_billboard_v", "ps_popcorn_uber_billboard_p"];

/// One selected permutation (effect.json `shaders[]`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Selected {
    pub family: String,
    pub index: u32,
    pub sha256: String,
}

pub type Features = BTreeMap<String, String>;

/// Permutation `index` of the original shader resource `bytes` of `family` (restore_birth default pair).
pub fn at(bytes: &[u8], family: &str, index: u32) -> Result<(Vec<u8>, Selected)> {
    let b = ShaderResource::parse(bytes)?.dxbc(index)?.to_vec();
    let sha = d2r_assets::prepared::sha256_hex(&b);
    Ok((b, Selected { family: family.into(), index, sha256: sha }))
}

/// Shader resources by family (`data/hd/shaders/<family>.bin`), loaded and parsed once per session.
pub struct Uber {
    files: BTreeMap<String, OwnedShaderResource>,
}
impl Uber {
    pub fn new(read: &dyn Fn(&str) -> Result<Arc<[u8]>>) -> Result<Self> {
        let mut files = BTreeMap::new();
        for f in MESH.iter().chain(&BILLBOARD) {
            let bytes = read(&format!("data/hd/shaders/{f}.bin"))?;
            files.insert(f.to_string(), OwnedShaderResource::parse(bytes)?);
        }
        Ok(Self { files })
    }
    /// Load and parse all 4 uber shader families in parallel on 4 threads.
    pub fn new_parallel(read: &(dyn Fn(&str) -> Result<Arc<[u8]>> + Sync)) -> Result<Self> {
        let names: [&str; 4] = [MESH[0], MESH[1], BILLBOARD[0], BILLBOARD[1]];
        let results: Vec<Result<(&str, OwnedShaderResource)>> = std::thread::scope(|sc| {
            let handles: Vec<_> = names
                .iter()
                .map(|&f| {
                    sc.spawn(move || {
                        let bytes = read(&format!("data/hd/shaders/{f}.bin"))?;
                        Ok((f, OwnedShaderResource::parse(bytes)?))
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_else(|_| Err(Error("uber shader load thread panicked".into()))))
                .collect()
        });
        let mut files = BTreeMap::new();
        for r in results {
            let (f, parsed) = r?;
            files.insert(f.to_string(), parsed);
        }
        Ok(Self { files })
    }
    fn resource(&self, family: &str) -> Result<&OwnedShaderResource> {
        self.files.get(family).ok_or_else(|| Error(format!("shader family {family}")))
    }
    /// `shader(features, billboard)`: (DXBC, selection) for the VS and PS family.
    pub fn select(&self, features: &Features, billboard: bool) -> Result<[(Vec<u8>, Selected); 2]> {
        let fam = if billboard { BILLBOARD } else { MESH };
        let one = |family: &str| -> Result<(Vec<u8>, Selected)> {
            let r = self.resource(family)?;
            let req: Vec<(&str, &str)> = r.symbols.iter().map(|s| (s.name.as_str(), features.get(&s.name).map_or("0", |v| v.as_str()))).collect();
            let key = r.key(&req)?;
            let b = r.dxbc(key)?.to_vec();
            let sha = d2r_assets::prepared::sha256_hex(&b);
            Ok((b, Selected { family: family.into(), index: key, sha256: sha }))
        };
        Ok([one(fam[0])?, one(fam[1])?])
    }
    /// soft / package feature decode: the symbols of each selected index, later families overwriting.
    pub fn decode(&self, selected: &[Selected]) -> Result<Features> {
        let mut out = Features::new();
        for s in selected {
            let r = self.resource(&s.family)?;
            let mut idx = s.index;
            for sym in &r.symbols {
                let n = sym.values.len().max(1) as u32;
                out.insert(sym.name.clone(), sym.values.get((idx % n) as usize).cloned().unwrap_or_default());
                idx /= n;
            }
        }
        Ok(out)
    }
}
