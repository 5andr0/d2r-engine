//! parts B1.0 (memory DESIGN 3b): what a map renderer binds, apart from where it comes
//! from. A Standard window binds per admitted draw a vertex range, an index range, a bank range
//! and texture views, plus the CPU rows of [`StandardSourceFacts`]. Before B1.0,
//! `StandardWindow` looked these up itself in the upload store of the packet route.
//!
//! - [`StandardBindInput::from_packet`] makes the same lookups, in the same order and with the
//!   same checks, for the packet route. Binding through it is a pure refactor.
//! - B1.2 (`map_instances`) builds the same input from instance lists, the GPU asset cache
//!   (`map_assets`) and bank templates.
//! - `map_bind_input_foliage::FoliageBindInput` does the same for `FoliageWindowGpu`.
//! - [`AlphaThresholdBindInput`] does the same for `AlphaThresholdWindow`.
//! - [`CasterBindInput`] does the same for the Standard shadow casters (`CasterWindow`).
//!
//! The renderer keeps the input (an `Arc`) for the window's lifetime; the input keeps the
//! leases (packet route: the upload handles and the prepared source).
use crate::map_standard::{StandardSourceFacts, standard_program_draw};
use crate::map_streaming_gpu::{self as gpu, Key, Raw, UploadedHandles};
use crate::{Error, Result, need};
use d2r_map::renderer_prep::{self as src, PreparedToken, RendererPrepared};
use d2r_map::streaming::Window;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

fn bad(s: impl ToString) -> Error {
    Error::Invalid(format!("map standard: {}", s.to_string()))
}
fn prep(e: src::Error) -> Error {
    bad(e)
}
fn rt(e: d2r_map::streaming_runtime::Error) -> Error {
    bad(e)
}

/// Where a Standard window's resources come from (leases and the original source banks).
pub trait StandardBindSource: Send + Sync {
    /// Whether the leased resources still serve this window (packet route: the upload
    /// handles still match the prepared source).
    fn check(&self) -> Result<()>;
    /// The original source bank (every root) of admitted draw `i` (`facts.models[i]`): the
    /// input of the canonical setter for the root-0 audit, the rotation refresh and the
    /// actor donor.
    fn source_bank(&self, i: usize) -> Result<Vec<u8>>;
}

/// GPU resources of one admitted draw the Standard program records.
pub struct StandardDrawInput {
    pub vertices: gpu::BufferRange,
    pub indices: gpu::BufferRange,
    pub bank: gpu::BufferRange,
    /// PS image slot -> index into [`StandardBindInput::views`], for every slot the draw reads.
    pub images: Vec<(u32, usize)>,
}

/// Everything a Standard window binds.
pub struct StandardBindInput {
    pub window: Window,
    pub facts: Arc<StandardSourceFacts>,
    /// One entry per `facts.models` row; `None` for draws the Standard program does not
    /// record (AlphaThreshold draws, parts 2b: their roots stay in the window's rows).
    pub draws: Vec<Option<StandardDrawInput>>,
    /// Texture views shared by the draws (one per texture identity; slot 34 a cube view).
    pub views: Vec<wgpu::TextureView>,
    /// PS image slot -> index into [`Self::views`], per `facts.models` row, AlphaThreshold rows
    /// included (the actor donor reads row 0's environment images, light1124 review). A row's
    /// image absent from the upload is left out; [`Self::image`] then returns `None`.
    model_images: Vec<Vec<(u32, usize)>>,
    /// Content identities of every resource the Standard draws reference (AlphaThreshold row
    /// images not included).
    pub(crate) keys: BTreeSet<Key>,
    pub source: Arc<dyn StandardBindSource>,
}

/// Packet route: the payload-free source token, its upload handles and each admitted draw's
/// original source bank, copied at bind (bank_template P3: no `RendererPrepared` after bind).
struct PacketStandardSource {
    token: PreparedToken,
    handles: UploadedHandles,
    /// The original 28-root constants per admitted draw (`facts.models` order).
    constants: Vec<DrawBank>,
}

/// bank_template constshare (r42 #7): one admitted draw's original 28-root bank as kept after bind.
/// `Split` keeps the draw's own root 0 and shares roots 1..27 by content with every other bound
/// draw whose roots 1..27 are byte-equal (interned with a full byte comparison, so the bytes
/// returned are exactly the bytes read). `Whole` is one copy per draw (`D2R_CONST_SHARE=0`, or a
/// bank shorter than one root). AUTHORED host storage; no change to any byte the program reads.
enum DrawBank {
    Whole(Arc<[u8]>),
    Split { root0: Box<[u8]>, rest: Arc<[u8]> },
}
const ROOT_BYTES: usize = 1536;
impl DrawBank {
    fn new(bank: Vec<u8>, share: bool) -> Self {
        if !share || bank.len() <= ROOT_BYTES {
            return Self::Whole(bank.into());
        }
        Self::Split { root0: bank[..ROOT_BYTES].into(), rest: intern_rest(&bank[ROOT_BYTES..]) }
    }
    fn bytes(&self) -> Vec<u8> {
        match self {
            Self::Whole(b) => b.to_vec(),
            Self::Split { root0, rest } => {
                let mut v = Vec::with_capacity(root0.len() + rest.len());
                v.extend_from_slice(root0);
                v.extend_from_slice(rest);
                v
            }
        }
    }
}
/// `D2R_CONST_SHARE=0` turns the sharing off (one whole copy per draw, the former storage).
fn const_share_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("D2R_CONST_SHARE").map_or(true, |v| v != "0"))
}
/// Live roots 1..27 by content hash; entries die with their last bound draw.
static REST: std::sync::Mutex<Option<(std::collections::HashMap<u64, Vec<std::sync::Weak<[u8]>>>, usize)>> = std::sync::Mutex::new(None);
fn intern_rest(rest: &[u8]) -> Arc<[u8]> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    rest.hash(&mut h);
    let h = h.finish();
    let Ok(mut g) = REST.lock() else { return Arc::from(rest) };
    let (map, inserts) = g.get_or_insert_with(Default::default);
    let list = map.entry(h).or_default();
    if let Some(a) = list.iter().filter_map(std::sync::Weak::upgrade).find(|a| **a == *rest) {
        return a;
    }
    let a: Arc<[u8]> = Arc::from(rest);
    list.retain(|w| w.strong_count() > 0);
    list.push(Arc::downgrade(&a));
    *inserts += 1;
    if *inserts % 4096 == 0 {
        map.retain(|_, l| {
            l.retain(|w| w.strong_count() > 0);
            !l.is_empty()
        });
    }
    a
}

impl StandardBindSource for PacketStandardSource {
    fn check(&self) -> Result<()> {
        self.handles.check_token(&self.token).map_err(rt)
    }
    fn source_bank(&self, i: usize) -> Result<Vec<u8>> {
        self.token.check().map_err(prep)?;
        Ok(self.constants.get(i).ok_or_else(|| bad("admitted draw index"))?.bytes())
    }
}

/// B1.2a: one Standard row's geometry and model images from the GPU asset cache.
pub struct AssetRow {
    /// `gpu::BufferRange::external` ranges of the cached model's buffers.
    pub vertices: gpu::BufferRange,
    pub indices: gpu::BufferRange,
    /// (PS image slot, lower-case game path, cached texture) of the model's own maps.
    pub images: Vec<(u32, String, wgpu::Texture)>,
}

/// B1.2a: the packet source (banks, common images) plus the asset leases.
struct AssetStandardSource {
    packet: Arc<dyn StandardBindSource>,
    lease: Arc<dyn BindLease>,
}

impl StandardBindSource for AssetStandardSource {
    fn check(&self) -> Result<()> {
        self.packet.check()?;
        self.lease.check()
    }
    fn source_bank(&self, i: usize) -> Result<Vec<u8>> {
        self.packet.source_bank(i)
    }
}

impl StandardBindInput {
    /// The packet route's bind input: the lookups `StandardWindow::bind_roots` made before
    /// B1.0 (same checks, same order, same views).
    pub fn from_packet(uploaded: &gpu::UploadedWindow, window: &Window, source: &RendererPrepared, facts: Arc<StandardSourceFacts>) -> Result<Self> {
        source.check().map_err(prep)?;
        let ticket = source.ticket().map_err(prep)?;
        need(ticket.key() == window.key && ticket.content() == window.content, "window/source ticket association")?;
        let handles = uploaded.source_handles(source).map_err(rt)?;
        handles.check(source).map_err(rt)?;
        need(!facts.models.is_empty(), "window has admitted Standard draws")?;
        let find = |k: &Key| -> Result<Raw> {
            handles.resources().find(|(kk, _)| *kk == k).map(|(_, r)| r.clone()).ok_or_else(|| bad(format!("uploaded Standard resource absent: {k:?}")))
        };
        let buffer = |k: &Key, usage: wgpu::BufferUsages| -> Result<gpu::BufferRange> {
            match find(k)? {
                Raw::Buffer(b) if b.usage().contains(usage) => Ok(b),
                _ => Err(bad("uploaded Standard buffer role/usage")),
            }
        };
        let mut views: BTreeMap<String, usize> = BTreeMap::new();
        let mut view_list: Vec<wgpu::TextureView> = vec![];
        let mut keys = BTreeSet::new();
        let mut draws = Vec::with_capacity(facts.models.len());
        let mut model_images = vec![Vec::new(); facts.models.len()];
        for (row, m) in facts.models.iter().enumerate() {
            if !standard_program_draw(m.mesh, facts.alpha_threshold_first) {
                draws.push(None);
                continue;
            }
            let vertices = buffer(&m.vertices, wgpu::BufferUsages::VERTEX)?;
            let indices = buffer(&m.indices, wgpu::BufferUsages::INDEX)?;
            let bank = buffer(&m.bank, wgpu::BufferUsages::UNIFORM)?;
            keys.extend([m.vertices.clone(), m.indices.clone(), m.bank.clone()]);
            let mut images = Vec::with_capacity(m.images.len());
            for (slot, id) in &m.images {
                let k = Key::Texture(id.clone());
                if !views.contains_key(id) {
                    let Raw::Texture(t) = find(&k)? else { return Err(bad("uploaded Standard texture role")) };
                    view_list.push(t.create_view(&wgpu::TextureViewDescriptor {
                        label: Some("878b original Standard image"),
                        dimension: Some(if *slot == 34 { wgpu::TextureViewDimension::Cube } else { wgpu::TextureViewDimension::D2 }),
                        ..Default::default()
                    }));
                    views.insert(id.clone(), view_list.len() - 1);
                }
                keys.insert(k);
                images.push((*slot, views[id]));
            }
            model_images[row] = images.clone();
            draws.push(Some(StandardDrawInput { vertices, indices, bank, images }));
        }
        // AlphaThreshold rows: their images after every Standard draw's (the Standard views and
        // their order are unchanged); an absent or non-texture upload is skipped, not an error.
        for (row, m) in facts.models.iter().enumerate() {
            if draws[row].is_some() {
                continue;
            }
            for (slot, id) in &m.images {
                let k = Key::Texture(id.clone());
                if !views.contains_key(id) {
                    let Ok(Raw::Texture(t)) = find(&k) else { continue };
                    view_list.push(t.create_view(&wgpu::TextureViewDescriptor {
                        label: Some("878b original Standard image"),
                        dimension: Some(if *slot == 34 { wgpu::TextureViewDimension::Cube } else { wgpu::TextureViewDimension::D2 }),
                        ..Default::default()
                    }));
                    views.insert(id.clone(), view_list.len() - 1);
                }
                model_images[row].push((*slot, views[id]));
            }
        }
        let constants = {
            let packet = source.packet(0).map_err(prep)?;
            let mut out = Vec::with_capacity(facts.models.len());
            let share = const_share_on();
            for m in &facts.models {
                let v = packet.models()[m.mesh - 1].constants();
                let mut b = vec![0; v.len() as usize];
                v.read_exact_at(0, &mut b).map_err(prep)?;
                out.push(DrawBank::new(b, share));
            }
            out
        };
        let source = Arc::new(PacketStandardSource { token: source.token(), handles, constants });
        Ok(Self { window: window.clone(), facts, draws, views: view_list, model_images, keys, source })
    }

    /// B1.2a (memory DESIGN 3b/3c): `packet` with every Standard row's vertex range, index
    /// range and model images (the slots in [`AssetRow::images`]) taken from the GPU asset cache.
    /// The bank, the common images (globals, ring) and the AlphaThreshold rows stay the packet's,
    /// so the result differs from `packet` only where the asset cache serves the bytes.
    /// `lease` keeps the asset leases; the packet input's lease is kept too.
    pub fn with_assets(packet: &StandardBindInput, rows: Vec<Option<AssetRow>>, lease: Arc<dyn BindLease>) -> Result<Self> {
        need(rows.len() == packet.facts.models.len(), "asset rows belong to these facts")?;
        let mut views = packet.views.clone();
        let mut view_of: BTreeMap<(String, bool), usize> = BTreeMap::new();
        let mut draws = Vec::with_capacity(rows.len());
        let mut model_images = packet.model_images.clone();
        for (i, (d, row)) in packet.draws.iter().zip(rows).enumerate() {
            let Some(d) = d else {
                need(row.is_none(), "asset row for a row the Standard program does not record")?;
                draws.push(None);
                continue;
            };
            let row = row.ok_or_else(|| bad(format!("asset row {i} absent")))?;
            let mut images = d.images.clone();
            for (slot, path, texture) in &row.images {
                let at = images.iter().position(|(s, _)| s == slot).ok_or_else(|| bad(format!("asset image t{slot} of row {i} not read by the packet draw")))?;
                let cube = *slot == 34;
                let v = match view_of.get(&(path.clone(), cube)) {
                    Some(v) => *v,
                    None => {
                        views.push(texture.create_view(&wgpu::TextureViewDescriptor {
                            label: Some("933 asset Standard image"),
                            dimension: Some(if cube { wgpu::TextureViewDimension::Cube } else { wgpu::TextureViewDimension::D2 }),
                            ..Default::default()
                        }));
                        view_of.insert((path.clone(), cube), views.len() - 1);
                        views.len() - 1
                    }
                };
                images[at].1 = v;
            }
            model_images[i] = images.clone();
            draws.push(Some(StandardDrawInput { vertices: row.vertices, indices: row.indices, bank: d.bank.clone(), images }));
        }
        let source = Arc::new(AssetStandardSource { packet: packet.source.clone(), lease });
        Ok(Self { window: packet.window.clone(), facts: packet.facts.clone(), draws, views, model_images, keys: packet.keys.clone(), source })
    }

    /// The view of PS image slot `slot` of `facts.models` row `i` (Standard or AlphaThreshold).
    pub fn image(&self, i: usize, slot: u32) -> Option<&wgpu::TextureView> {
        self.model_images.get(i)?.iter().find(|(s, _)| *s == slot).map(|(_, v)| &self.views[*v])
    }
}

/// The lease that keeps a window's bound resources alive, and whether it still serves the window
/// (packet route: the upload handles still match the prepared source).
pub trait BindLease: Send + Sync {
    fn check(&self) -> Result<()>;
}

/// Packet route lease: the payload-free token and the upload handles (bank_template P3).
struct PacketLease {
    token: PreparedToken,
    handles: UploadedHandles,
}

impl BindLease for PacketLease {
    fn check(&self) -> Result<()> {
        self.handles.check_token(&self.token).map_err(rt)
    }
}

/// GPU buffers of one AlphaThreshold draw (parts 2b).
pub struct AlphaThresholdDrawInput {
    pub vertices: gpu::BufferRange,
    pub indices: gpu::BufferRange,
    pub bank: gpu::BufferRange,
}

/// Everything `AlphaThresholdWindow` binds apart from the Standard window's shared roots and
/// the pipelines: per AlphaThreshold row its buffers, and the views of every image those rows
/// read, one per (identity, cube).
pub struct AlphaThresholdBindInput {
    pub window: Window,
    /// One entry per `facts.models` row; `Some` for AlphaThreshold rows only.
    pub draws: Vec<Option<AlphaThresholdDrawInput>>,
    pub views: Vec<wgpu::TextureView>,
    view_of: BTreeMap<(String, bool), usize>,
    pub source: Arc<dyn BindLease>,
}

impl AlphaThresholdBindInput {
    /// The packet route's bind input: the lookups `AlphaThresholdWindow::bind` made before
    /// B1.0 (views of every AlphaThreshold image first, then per draw bank, vertices, indices;
    /// same checks and error texts).
    pub fn from_packet(uploaded: &gpu::UploadedWindow, window: &Window, source: &RendererPrepared, facts: &StandardSourceFacts) -> Result<Self> {
        let bad = |s: String| Error::Invalid(format!("map alpha threshold: {s}"));
        source.check().map_err(|e| bad(e.to_string()))?;
        let handles = uploaded.source_handles(source).map_err(|e| bad(e.to_string()))?;
        handles.check(source).map_err(|e| bad(e.to_string()))?;
        let rows = || facts.models.iter().enumerate().filter(|(_, m)| facts.alpha_threshold_first.is_some() && !standard_program_draw(m.mesh, facts.alpha_threshold_first));
        let find = |k: &Key| handles.resources().find(|(kk, _)| *kk == k).map(|(_, r)| r.clone()).ok_or_else(|| bad(format!("uploaded AlphaThreshold resource absent: {k:?}")));
        let buffer = |k: &Key, usage: wgpu::BufferUsages| -> Result<gpu::BufferRange> {
            match find(k)? {
                Raw::Buffer(b) if b.usage().contains(usage) => Ok(b),
                _ => Err(bad("uploaded AlphaThreshold buffer role/usage".into())),
            }
        };
        let mut view_of: BTreeMap<(String, bool), usize> = BTreeMap::new();
        let mut views = vec![];
        for (_, m) in rows() {
            for (slot, id) in &m.images {
                let cube = *slot == 34;
                if view_of.contains_key(&(id.clone(), cube)) {
                    continue;
                }
                let Raw::Texture(t) = find(&Key::Texture(id.clone()))? else { return Err(bad("uploaded AlphaThreshold texture role".into())) };
                views.push(t.create_view(&wgpu::TextureViewDescriptor {
                    label: Some("1127 AlphaThreshold original image"),
                    dimension: Some(if cube { wgpu::TextureViewDimension::Cube } else { wgpu::TextureViewDimension::D2 }),
                    ..Default::default()
                }));
                view_of.insert((id.clone(), cube), views.len() - 1);
            }
        }
        let mut draws: Vec<Option<AlphaThresholdDrawInput>> = (0..facts.models.len()).map(|_| None).collect();
        for (i, m) in rows() {
            let bank = buffer(&m.bank, wgpu::BufferUsages::UNIFORM)?;
            let vertices = buffer(&m.vertices, wgpu::BufferUsages::VERTEX)?;
            let indices = buffer(&m.indices, wgpu::BufferUsages::INDEX)?;
            draws[i] = Some(AlphaThresholdDrawInput { vertices, indices, bank });
        }
        let source = Arc::new(PacketLease { token: source.token(), handles });
        Ok(Self { window: window.clone(), draws, views, view_of, source })
    }

    /// The view of image `id` (cube view for PS slot 34).
    pub fn view(&self, id: &str, cube: bool) -> Option<&wgpu::TextureView> {
        self.view_of.get(&(id.to_owned(), cube)).map(|v| &self.views[*v])
    }

    pub fn check(&self) -> Result<()> {
        self.source.check()
    }
}

/// GPU buffers of one Standard shadow caster draw (map_shadows `CasterWindow`).
pub struct CasterDrawInput {
    pub vertices: gpu::BufferRange,
    pub indices: gpu::BufferRange,
}

/// Everything `CasterWindow` binds from the window's model resources: per caster row its
/// vertex and index ranges. Rows the caster pass does not draw are `None`.
pub struct CasterBindInput {
    pub window: Window,
    /// One entry per `facts.models` row.
    pub draws: Vec<Option<CasterDrawInput>>,
    pub source: Arc<dyn BindLease>,
}

struct StandardLease(Arc<dyn StandardBindSource>);

impl BindLease for StandardLease {
    fn check(&self) -> Result<()> {
        self.0.check()
    }
}

impl CasterBindInput {
    /// The packet route's caster input: the lookups `CasterWindow::bind_with_bounds` made
    /// before B1.0, for the rows `casts(i)` selects, in row order (vertices, then indices; same
    /// usage checks and error text).
    pub fn from_packet(uploaded: &gpu::UploadedWindow, window: &Window, source: &RendererPrepared, facts: &StandardSourceFacts, casts: impl Fn(usize) -> bool) -> Result<Self> {
        let bad = |s: String| Error::Invalid(format!("map shadows: {s}"));
        source.check().map_err(|e| bad(e.to_string()))?;
        let handles = uploaded.source_handles(source).map_err(|e| bad(e.to_string()))?;
        handles.check(source).map_err(|e| bad(e.to_string()))?;
        let find = |k: &Key, usage: wgpu::BufferUsages| -> Result<gpu::BufferRange> {
            match handles.resources().find(|(kk, _)| *kk == k).map(|(_, r)| r.clone()) {
                Some(Raw::Buffer(b)) if b.usage().contains(usage) => Ok(b),
                _ => Err(bad(format!("uploaded caster buffer absent: {k:?}"))),
            }
        };
        let mut draws = Vec::with_capacity(facts.models.len());
        for (i, m) in facts.models.iter().enumerate() {
            draws.push(if casts(i) {
                Some(CasterDrawInput { vertices: find(&m.vertices, wgpu::BufferUsages::VERTEX)?, indices: find(&m.indices, wgpu::BufferUsages::INDEX)? })
            } else {
                None
            });
        }
        let source = Arc::new(PacketLease { token: source.token(), handles });
        Ok(Self { window: window.clone(), draws, source })
    }

    /// The caster input of a Standard window's own input (B1.2): the same vertex and index
    /// ranges for every Standard row, under the Standard input's lease.
    pub fn from_standard(input: &StandardBindInput) -> Self {
        let draws = input.draws.iter().map(|d| d.as_ref().map(|d| CasterDrawInput { vertices: d.vertices.clone(), indices: d.indices.clone() })).collect();
        Self { window: input.window.clone(), draws, source: Arc::new(StandardLease(input.source.clone())) }
    }

    pub fn check(&self) -> Result<()> {
        self.source.check()
    }
}

#[cfg(test)]
mod constshare_tests {
    use super::*;
    fn bank(r0: u8, rest: u8) -> Vec<u8> {
        let mut b = vec![rest; 28 * ROOT_BYTES];
        b[..ROOT_BYTES].fill(r0);
        b[5 * ROOT_BYTES + 7] = rest.wrapping_mul(3);
        b
    }
    #[test]
    fn constshare_split_banks_return_the_exact_bytes_and_share_equal_roots_1_to_27() {
        let (a, b, c) = (bank(1, 200), bank(2, 200), bank(3, 201));
        let (da, db, dc) = (DrawBank::new(a.clone(), true), DrawBank::new(b.clone(), true), DrawBank::new(c.clone(), true));
        assert_eq!((da.bytes(), db.bytes(), dc.bytes()), (a.clone(), b, c));
        let rest = |d: &DrawBank| match d {
            DrawBank::Split { rest, .. } => rest.clone(),
            DrawBank::Whole(_) => panic!("split expected"),
        };
        assert!(Arc::ptr_eq(&rest(&da), &rest(&db)), "equal roots 1..27 share one allocation");
        assert!(!Arc::ptr_eq(&rest(&da), &rest(&dc)));
        // Off: one whole copy, same bytes.
        let w = DrawBank::new(a.clone(), false);
        assert!(matches!(w, DrawBank::Whole(_)));
        assert_eq!(w.bytes(), a);
        // A short bank stays whole.
        assert!(matches!(DrawBank::new(vec![9; 100], true), DrawBank::Whole(_)));
    }
}
