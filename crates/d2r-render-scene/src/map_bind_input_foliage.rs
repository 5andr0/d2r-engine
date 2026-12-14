//! parts B1.0 (memory DESIGN 3b): what a Foliage23 window binds, apart from where it
//! comes from (see `map_bind_input` for the Standard counterpart). Before B1.0,
//! `FoliageWindowGpu::bind_lit` looked the draws' buffers and textures up itself in the upload
//! store of the packet route.
//!
//! - [`FoliageBindInput::from_packet`] makes the same lookups, with the same checks and error
//!   texts, for the packet route. Binding through it is a pure refactor.
//! - B1.2 (`map_instances`) builds the same input from instance lists and the GPU asset cache.
//!
//! The input holds the candidate for the bind only. The bound window keeps [`FoliageBindInput::source`]
//! (the lease; packet route: the token and the upload handles), so the candidate and its CPU
//! payload go after bind (bank_template P3).
use crate::map_streaming_gpu::{self as gpu, Key, Raw, UploadedHandles};
use d2r_map::renderer_prep::PreparedToken;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Where a Foliage window's resources come from: the lease that keeps them alive and whether it
/// still serves the window.
pub trait FoliageBindSource: Send + Sync {
    /// Packet route: the upload handles still match the candidate's prepared source.
    fn check(&self) -> std::result::Result<(), String>;
}

/// GPU buffers of one Foliage draw (`candidate.draws()[i]`).
pub struct FoliageDrawInput {
    pub vertices: gpu::BufferRange,
    pub indices: gpu::BufferRange,
    /// The draw's original constant bank (every root).
    pub bank: gpu::BufferRange,
}

/// Everything a Foliage window binds apart from the shared pipeline, zero resources, samplers
/// and light grid. The CPU rows (SRV association, stride kind, index counts, bank bytes for the
/// unit-light root) stay in the candidate.
pub struct FoliageBindInput {
    pub candidate: Arc<crate::map_foliage::Candidate>,
    /// One entry per `candidate.draws()` row.
    pub draws: Vec<FoliageDrawInput>,
    /// Texture identity -> texture; `None`: the identity is held but not as a texture.
    textures: BTreeMap<String, Option<wgpu::Texture>>,
    pub source: Arc<dyn FoliageBindSource>,
}

/// Packet route lease: the payload-free token and the upload handles (bank_template P3).
struct PacketFoliageSource {
    token: PreparedToken,
    handles: UploadedHandles,
}

impl FoliageBindSource for PacketFoliageSource {
    fn check(&self) -> std::result::Result<(), String> {
        self.handles.check_token(&self.token).map_err(|e| e.to_string())
    }
}

impl FoliageBindInput {
    /// The packet route's bind input: the lookups `FoliageWindowGpu::bind_lit` made before B1.0
    /// (same index, first match per key, same role/usage checks and error texts). Textures are
    /// resolved when the bind reads them ([`Self::texture`]), as before.
    pub fn from_packet(uploaded: &gpu::UploadedWindow, candidate: Arc<crate::map_foliage::Candidate>) -> std::result::Result<Self, String> {
        fn err(e: impl ToString) -> String {
            e.to_string()
        }
        candidate.check()?;
        let handles = uploaded.source_handles(candidate.source()).map_err(err)?;
        handles.check(candidate.source()).map_err(err)?;
        let mut index: BTreeMap<&Key, &Raw> = BTreeMap::new();
        for (k, r) in handles.resources() {
            index.entry(k).or_insert(r); // first match, as the linear scan before 900
        }
        let buffer = |v: &d2r_map::renderer_prep::ByteView, role, usage: wgpu::BufferUsages| -> std::result::Result<gpu::BufferRange, String> {
            // mesh: the upload plan's key (stored mesh keys), no content hash.
            let k = crate::map_streaming_gpu::buffer_key(v, role).map_err(err)?;
            match index.get(&k).copied().ok_or_else(|| format!("uploaded Foliage resource absent: {k:?}"))? {
                Raw::Buffer(b) if b.usage().contains(usage) => Ok(b.clone()),
                _ => Err("uploaded Foliage buffer role/usage".into()),
            }
        };
        let mut draws = Vec::with_capacity(candidate.draws().len());
        for d in candidate.draws() {
            draws.push(FoliageDrawInput {
                vertices: buffer(&d.vertices, gpu::BufferRole::Vertex, wgpu::BufferUsages::VERTEX)?,
                indices: buffer(&d.indices, gpu::BufferRole::Index, wgpu::BufferUsages::INDEX)?,
                bank: buffer(&d.bank, gpu::BufferRole::ConstantBank, wgpu::BufferUsages::UNIFORM)?,
            });
        }
        let textures = index
            .iter()
            .filter_map(|(k, r)| match (k, r) {
                (Key::Texture(id), Raw::Texture(t)) => Some((id.clone(), Some(t.clone()))),
                (Key::Texture(id), _) => Some((id.clone(), None)),
                _ => None,
            })
            .collect();
        let source = Arc::new(PacketFoliageSource { token: candidate.source().token(), handles });
        Ok(Self { candidate, draws, textures, source })
    }

    /// The texture of `identity` (an `Srv::Texture` source identity), with the error texts of
    /// the lookup before B1.0.
    pub fn texture(&self, identity: &str) -> std::result::Result<&wgpu::Texture, String> {
        match self.textures.get(identity) {
            Some(Some(t)) => Ok(t),
            Some(None) => Err("uploaded Foliage texture role".into()),
            None => Err(format!("uploaded Foliage resource absent: {:?}", Key::Texture(identity.to_owned()))),
        }
    }

    /// Whether the leased resources still serve the candidate's window.
    pub fn check(&self) -> std::result::Result<(), String> {
        self.candidate.check()?;
        self.source.check()
    }
}
