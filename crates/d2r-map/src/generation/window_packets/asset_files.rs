//! parts B1.1 (memory DESIGN 3b/3c, Stage B1): original model and texture files read
//! for the renderer's GPU asset cache WITHOUT the catalogue's caches.
//!
//! [`SourceCatalog::texture`] and the model import keep every file they read for the rest of
//! the session (CPU parking). The GPU route reads the file here, copies it into staging, and
//! drops it at submit; only the device copy stays. The bytes are the catalogue's bytes: the same
//! import rules (rest bake, part filter) and the same texture parser, so a draw resolved by
//! [`super::instance_generation::resolve`] reads the same vertex/index/mip bytes from the GPU asset
//! (CPU + GPU readback test: `assets-check` in d2r-render).
use super::scene::{SourceCatalog, TextureFile};
use super::{Result, WindowError};
use crate::generation::model_import::{ImportedModel, ImportedPart};

/// One original model read for upload: the imported model and the catalogue's part order.
pub struct ModelFile {
    model: ImportedModel,
    /// Part ordinal (index in the catalogue's part list) -> index in `model.parts`.
    ordinals: Vec<usize>,
}

impl ModelFile {
    /// Model `key` (a catalogue model key: lower-case game path, optionally with the cloth
    /// suffix) read and imported with `catalog`'s rules. `Err` for a catalog-folder model (the
    /// from_window_sources folders stay on the packet route) or a failed import.
    pub fn read(catalog: &SourceCatalog, key: &str) -> Result<Self> {
        Self::read_with(catalog, key, catalog.first_part_per_name())
    }
    /// [`Self::read`] with an explicit part rule. `first_part_per_name`: keep only the first part
    /// per mesh name, the from_window_sources folder loader's rule ([`SourceCatalog::load`] skips a
    /// repeated `(source, name)`), so part ordinals match draws resolved from folder entries.
    pub fn read_with(catalog: &SourceCatalog, key: &str, first_part_per_name: bool) -> Result<Self> {
        let model = catalog
            .import_uncached(key)
            .ok_or_else(|| WindowError(format!("{key}: catalog-folder model or no import stage (B1.1 loads imported models only)")))?
            .map_err(WindowError)?;
        let ordinals = if first_part_per_name {
            let mut names = std::collections::HashSet::new();
            (0..model.parts.len()).filter(|&i| names.insert(model.parts[i].name.clone())).collect()
        } else {
            (0..model.parts.len()).collect()
        };
        Ok(Self { model, ordinals })
    }
    pub fn part_count(&self) -> usize {
        self.ordinals.len()
    }
    pub fn part(&self, ordinal: usize) -> &ImportedPart {
        &self.model.parts[self.ordinals[ordinal]]
    }
    /// Index bytes of part `ordinal` as the catalogue lays them out (u32 little endian).
    pub fn index_words(&self, ordinal: usize) -> &[u32] {
        &self.part(ordinal).indices
    }
    pub fn raw_count(&self) -> usize {
        self.model.raw.len()
    }
    /// Vertex block `i`: (bytes, stride, count); `None` when the mesh has no primary vertex data.
    pub fn raw_vertices(&self, i: usize) -> Option<(&[u8], u32, u32)> {
        self.model.raw[i].vertices.as_ref().map(|b| (&b.bytes[..], b.stride, b.count))
    }
    /// Bytes this read holds on the CPU (vertex blocks + part arrays); accounting only.
    pub fn cpu_bytes(&self) -> usize {
        let raw: usize = self.model.raw.iter().filter_map(|r| r.vertices.as_ref()).map(|b| b.bytes.len()).sum();
        let parts: usize = self.model.parts.iter().map(|p| 4 * (p.positions.len() + p.normals.len() + p.uvs.len() + p.indices.len())).sum();
        raw + parts
    }
}

/// One original texture file read for upload.
pub struct TextureRead(TextureFile);

impl TextureRead {
    /// Texture `path` read from `catalog`'s texture roots (lower-cased).
    pub fn read(catalog: &SourceCatalog, path: &str) -> Result<Self> {
        Ok(Self(catalog.read_texture_uncached(&path.to_lowercase(), false)?))
    }
    pub fn tag(&self) -> u16 {
        self.0.tag
    }
    pub fn width(&self) -> u32 {
        self.0.width
    }
    pub fn height(&self) -> u32 {
        self.0.height
    }
    pub fn mips(&self) -> usize {
        self.0.levels.len()
    }
    pub fn level(&self, i: usize) -> &[u8] {
        self.0.level(i)
    }
    pub fn file_bytes(&self) -> usize {
        self.0.bytes.len()
    }
    /// The whole file (content-key fallback for legacy roots).
    pub fn bytes(&self) -> &[u8] {
        &self.0.bytes
    }
    /// DXGI format of the texture's draw bindings by original tag (the union of the per-family
    /// mapping in `instance_generation`: 61 -> BC3 UNORM 77, 62 -> BC3 sRGB 78, 63 -> BC4 UNORM 80; a
    /// family that does not admit a tag never binds the texture). `None`: tag not admitted.
    pub fn dxgi(&self) -> Option<u32> {
        match self.0.tag {
            61 => Some(77),
            62 => Some(78),
            63 => Some(80),
            _ => None,
        }
    }
}
