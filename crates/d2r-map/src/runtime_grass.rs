//! CPU source grass ingredients for a future Bevy extension, not GPU readiness.
use crate::{
    authority::{Pin, SourceCapability, Ticket},
    grass_height::GrassHeight,
    inputs,
    snapshot::Snapshot,
};
use sha2::{Digest, Sha256};
use std::{ops::Range, sync::Arc};
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("authority: {0}")]
    Authority(#[from] crate::authority::Error),
    #[error("height: {0}")]
    Height(#[from] crate::grass_height::Error),
    #[error("input: {0}")]
    Input(#[from] inputs::Error),
    #[error("unsupported runtime grass: {0}")]
    Invalid(&'static str),
}
pub type Result<T> = std::result::Result<T, Error>;
fn need(ok: bool, s: &'static str) -> Result<()> {
    if ok { Ok(()) } else { Err(Error::Invalid(s)) }
}
struct Cursor<'a> {
    b: &'a [u8],
    at: usize,
}
impl Cursor<'_> {
    fn range(&mut self, n: usize) -> Result<Range<usize>> {
        let end = self
            .at
            .checked_add(n)
            .filter(|v| *v <= self.b.len())
            .ok_or(Error::Invalid("truncated/overflow range"))?;
        let r = self.at..end;
        self.at = end;
        Ok(r)
    }
    fn u32(&mut self) -> Result<u32> {
        let r = self.range(4)?;
        Ok(u32::from_le_bytes(self.b[r].try_into().unwrap()))
    }
}
fn finite(bytes: &[u8]) -> Result<()> {
    need(
        bytes.len() % 4 == 0
            && bytes
                .chunks_exact(4)
                .all(|b| f32::from_le_bytes(b.try_into().unwrap()).is_finite()),
        "finite f32 records",
    )
}
#[derive(Clone, Debug)]
pub struct AtlasDescriptor {
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    pub mips: u32,
    pub format: inputs::Format,
    pub view: inputs::View,
}
struct Template {
    path: Range<usize>,
    shaders: [Range<usize>; 2],
    atlas: AtlasDescriptor,
    mips: Vec<Range<usize>>,
}
fn template(bytes: &[u8]) -> Result<Template> {
    let mut c = Cursor { b: bytes, at: 0 };
    let r = c.range(8)?;
    need(&bytes[r] == b"D2GRRUN1", "template magic")?;
    let n = c.u32()? as usize;
    need(n > 0 && n <= 32768, "captured path length")?;
    let path = c.range(n)?;
    need(
        std::str::from_utf8(&bytes[path.clone()]).is_ok() && !bytes[path.clone()].contains(&0),
        "captured path text",
    )?;
    let mut shaders = Vec::new();
    for _ in 0..2 {
        let n = c.u32()? as usize;
        need((32..=4 * 1024 * 1024).contains(&n), "source shader length")?;
        let r = c.range(n)?;
        need(
            &bytes[r.start..r.start + 4] == b"DXBC",
            "source shader magic",
        )?;
        shaders.push(r);
    }
    let n = c.u32()? as usize;
    need(n > 0 && n <= 65536, "template triangle count")?;
    let r = c.range(n.checked_mul(24).ok_or(Error::Invalid("triangle bytes"))?)?;
    finite(&bytes[r])?;
    let width = c.u32()?;
    let height = c.u32()?;
    let mips = c.u32()?;
    let layers = c.u32()?;
    need(
        width > 0
            && height > 0
            && width <= 4096
            && height <= 4096
            && mips > 0
            && mips <= 13
            && mips <= 32 - width.max(height).leading_zeros()
            && layers == 10,
        "atlas shape",
    )?;
    let mut subs = Vec::new();
    for _ in 0..layers {
        for mip in 0..mips {
            let n = c.u32()? as usize;
            let expected = ((width >> mip).max(1) as usize)
                .checked_mul((height >> mip).max(1) as usize)
                .and_then(|n| n.checked_mul(4))
                .ok_or(Error::Invalid("atlas bytes"))?;
            need(n == expected, "atlas mip footprint")?;
            subs.push(c.range(n)?);
        }
    }
    need(c.at == bytes.len(), "template trailing data")?;
    Ok(Template {
        path,
        shaders: shaders.try_into().unwrap(),
        atlas: AtlasDescriptor {
            width,
            height,
            layers,
            mips,
            format: inputs::Format::Rgba8Srgb,
            view: inputs::View::Texture2dArray,
        },
        mips: subs,
    })
}
fn wind(bytes: &[u8]) -> Result<()> {
    need(
        bytes.len() == 40 && &bytes[..8] == b"D2GWIND1",
        "wind shape/magic",
    )?;
    finite(&bytes[8..])?;
    let f = |i: usize| f32::from_le_bytes(bytes[8 + i * 4..12 + i * 4].try_into().unwrap());
    need(
        f(0) * f(0) + f(1) * f(1) + f(2) * f(2) >= 0.99 && f(3) >= 0.,
        "source wind vector",
    )
}
struct Resources {
    source: SourceCapability,
    template: Snapshot,
    wind: Snapshot,
    parsed: Template,
}
#[derive(Clone)]
pub struct RuntimeGrassProducer {
    inner: Arc<Resources>,
}
struct Plan {
    producer: Arc<Resources>,
    height: GrassHeight,
    key: String,
    content: [u8; 32],
}
#[derive(Clone)]
pub struct RuntimeGrassPlan {
    inner: Arc<Plan>,
}
impl RuntimeGrassPlan {
    pub fn key(&self) -> &str {
        &self.inner.key
    }
    pub fn content(&self) -> [u8; 32] {
        self.inner.content
    }
    fn check(&self, ticket: &Ticket) -> Result<()> {
        self.inner.height.check()?;
        self.inner.producer.source.check_ticket(ticket)?;
        need(
            ticket.key() == self.key() && ticket.content() == self.content(),
            "runtime demand key/content",
        )
    }
}
struct Life {
    plan: RuntimeGrassPlan,
    ticket: Ticket,
    pin: Pin,
}
impl Life {
    fn check(&self) -> Result<()> {
        self.plan.check(&self.ticket)?;
        self.pin.check()?;
        Ok(())
    }
}
/// Immutable source range. read() observes liveness now, never future draw permission.
#[derive(Clone)]
pub struct SharedView {
    snapshot: Snapshot,
    range: Range<usize>,
    life: Arc<Life>,
}
impl SharedView {
    pub fn read(&self) -> Result<&[u8]> {
        self.life.check()?;
        Ok(&self.snapshot.bytes()[self.range.clone()])
    }
    pub fn len(&self) -> usize {
        self.range.len()
    }
    pub fn is_empty(&self) -> bool {
        self.range.is_empty()
    }
    pub fn source_sha256(&self) -> [u8; 32] {
        self.snapshot.sha256()
    }
    pub fn source_offset(&self) -> usize {
        self.range.start
    }
    pub fn same_allocation(&self, other: &Self) -> bool {
        self.snapshot.same_allocation(&other.snapshot)
    }
}
/// Descriptive exact Compute-stage input view, not a GPU binding or residency receipt.
pub struct ComputeTexture {
    pub descriptor: inputs::Texture,
    views: Vec<SharedView>,
}
impl ComputeTexture {
    pub fn subresources(&self) -> &[SharedView] {
        &self.views
    }
}
pub struct ConstantBlock {
    pub slot: u32,
    view: SharedView,
}
impl ConstantBlock {
    pub fn view(&self) -> &SharedView {
        &self.view
    }
}
pub struct RuntimeGrassProduct {
    life: Arc<Life>,
    constants: Vec<ConstantBlock>,
    inputs: Vec<ComputeTexture>,
    shaders: [SharedView; 2],
    atlas: Vec<SharedView>,
    wind: SharedView,
}
impl RuntimeGrassProduct {
    pub fn check(&self) -> Result<()> {
        self.life.check()
    }
    pub fn pin(&self) -> Result<Pin> {
        self.check()?;
        Ok(self.life.pin.clone())
    }
    pub fn constants(&self) -> &[ConstantBlock] {
        &self.constants
    }
    pub fn compute_inputs(&self) -> &[ComputeTexture] {
        &self.inputs
    }
    pub fn compute_shader(&self) -> &SharedView {
        &self.shaders[0]
    }
    pub fn vertex_shader(&self) -> &SharedView {
        &self.shaders[1]
    }
    pub fn atlas_descriptor(&self) -> &AtlasDescriptor {
        &self.life.plan.inner.producer.parsed.atlas
    }
    pub fn atlas_subresources(&self) -> &[SharedView] {
        &self.atlas
    }
    pub fn wind(&self) -> &SharedView {
        &self.wind
    }
    /// Captured pathname is provenance only. It is never resolved or rewritten.
    pub fn captured_template_path(&self) -> &str {
        let p = &self.life.plan.inner.producer;
        std::str::from_utf8(&p.template.bytes()[p.parsed.path.clone()]).unwrap()
    }
    pub fn ownership(&self) -> Result<impl Iterator<Item = [f32; 6]> + '_> {
        self.check()?;
        Ok(self.life.plan.inner.height.ownership()?)
    }
    pub fn extent(&self) -> [u32; 2] {
        [1152, 1152]
    }
    pub fn capacity(&self) -> u32 {
        1152 * 1152
    }
}
impl RuntimeGrassProducer {
    /// Expected hashes come from the caller's authenticated source profile, not filenames.
    pub fn new(
        source: SourceCapability,
        template_bytes: Snapshot,
        expected_template: [u8; 32],
        wind_bytes: Snapshot,
        expected_wind: [u8; 32],
    ) -> Result<Self> {
        source.check()?;
        need(
            template_bytes.sha256() == expected_template && wind_bytes.sha256() == expected_wind,
            "source profile hashes",
        )?;
        let parsed = template(template_bytes.bytes())?;
        wind(wind_bytes.bytes())?;
        source.check()?;
        Ok(Self {
            inner: Arc::new(Resources {
                source,
                template: template_bytes,
                wind: wind_bytes,
                parsed,
            }),
        })
    }
    pub fn plan(&self, height: GrassHeight) -> Result<RuntimeGrassPlan> {
        height.check()?;
        let (source, ticket, _) = height.runtime_lineage();
        need(
            source.same_owner(&self.inner.source),
            "foreign height source Epoch",
        )?;
        let window = ticket
            .key()
            .strip_prefix("grass-height/")
            .ok_or(Error::Invalid("height product key"))?;
        let mut h = Sha256::new();
        h.update(b"d2r-map/runtime-grass07/v1\0");
        h.update(self.inner.template.sha256());
        h.update(self.inner.wind.sha256());
        h.update(ticket.content());
        h.update((ticket.key().len() as u64).to_le_bytes());
        h.update(ticket.key().as_bytes());
        let key = format!("runtime-grass/{window}");
        let content = h.finalize().into();
        Ok(RuntimeGrassPlan {
            inner: Arc::new(Plan {
                producer: self.inner.clone(),
                height,
                key,
                content,
            }),
        })
    }
    pub fn prepare(&self, plan: RuntimeGrassPlan, ticket: Ticket) -> Result<RuntimeGrassProduct> {
        need(
            Arc::ptr_eq(&self.inner, &plan.inner.producer),
            "foreign producer plan",
        )?;
        plan.check(&ticket)?;
        let pin = plan.inner.height.pin()?;
        need(
            pin.same_domain(&self.inner.source.domain()),
            "height Domain",
        )?;
        let life = Arc::new(Life { plan, ticket, pin });
        let preheight = life.plan.inner.height.runtime_lineage().2.clone();
        let parsed = inputs::grass(&mut preheight.reader())?;
        let view = |snapshot: Snapshot, range: Range<usize>| SharedView {
            snapshot,
            range,
            life: life.clone(),
        };
        let mut constants = Vec::new();
        let mut at = 20;
        for (slot, n) in [(10, 928), (3, 400), (11, 56336), (2, 64)] {
            constants.push(ConstantBlock {
                slot,
                view: view(preheight.clone(), at..at + n),
            });
            at += n;
        }
        let mut inputs = Vec::new();
        for mut t in parsed.textures {
            let mut views = Vec::new();
            if t.slot == 41 {
                let snapshot = life.plan.inner.height.texture_snapshot()?;
                t.width = 2304;
                t.height = 2304;
                t.subresources = vec![inputs::Span {
                    offset: 0,
                    bytes: snapshot.len(),
                }];
                views.push(view(snapshot, 0..84934656));
            } else {
                for s in &t.subresources {
                    let start =
                        usize::try_from(s.offset).map_err(|_| Error::Invalid("input offset"))?;
                    let end = start
                        .checked_add(
                            usize::try_from(s.bytes).map_err(|_| Error::Invalid("input bytes"))?,
                        )
                        .filter(|v| *v <= preheight.bytes().len())
                        .ok_or(Error::Invalid("input range"))?;
                    views.push(view(preheight.clone(), start..end));
                }
            }
            inputs.push(ComputeTexture {
                descriptor: t,
                views,
            });
        }
        let shaders = self
            .inner
            .parsed
            .shaders
            .clone()
            .map(|r| view(self.inner.template.clone(), r));
        let atlas = self
            .inner
            .parsed
            .mips
            .iter()
            .map(|r| view(self.inner.template.clone(), r.clone()))
            .collect();
        let wind = view(self.inner.wind.clone(), 8..40);
        life.check()?;
        Ok(RuntimeGrassProduct {
            life,
            constants,
            inputs,
            shaders,
            atlas,
            wind,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn put(b: &mut Vec<u8>, n: u32) {
        b.extend(n.to_le_bytes())
    }
    fn fixture() -> Vec<u8> {
        let mut b = b"D2GRRUN1".to_vec();
        put(&mut b, 1);
        b.push(b'x');
        for seed in [11u8, 22] {
            put(&mut b, 32);
            b.extend(b"DXBC");
            b.extend([seed; 28]);
        }
        put(&mut b, 1);
        b.extend([0; 24]);
        for n in [1, 1, 1, 10] {
            put(&mut b, n)
        }
        for i in 0..10 {
            put(&mut b, 4);
            b.extend([i; 4]);
        }
        b
    }
    fn set(b: &mut [u8], at: usize, n: u32) {
        b[at..at + 4].copy_from_slice(&n.to_le_bytes())
    }
    #[test]
    fn exact_template_ranges_and_layer_order() {
        let b = fixture();
        let p = template(&b).unwrap();
        assert_eq!(&b[p.path], b"x");
        assert_eq!(p.shaders[0], 17..49);
        assert_eq!(p.shaders[1], 53..85);
        assert_eq!(p.atlas.layers, 10);
        assert_eq!(p.atlas.format, inputs::Format::Rgba8Srgb);
        for (i, r) in p.mips.iter().enumerate() {
            assert_eq!(&b[r.clone()], &[i as u8; 4]);
        }
    }
    #[test]
    fn every_truncated_prefix_and_trailing_data_reject() {
        let b = fixture();
        for n in 0..b.len() {
            assert!(template(&b[..n]).is_err(), "cut {n}");
        }
        let mut b = b;
        b.push(0);
        assert!(template(&b).is_err());
    }
    #[test]
    fn malformed_path_and_magic_reject() {
        for replacement in [0, 0xff] {
            let mut b = fixture();
            b[12] = replacement;
            assert!(template(&b).is_err());
        }
        for n in [0, 32769, u32::MAX] {
            let mut b = fixture();
            set(&mut b, 8, n);
            assert!(template(&b).is_err());
        }
        let mut b = fixture();
        b[0] = 0;
        assert!(template(&b).is_err());
    }
    #[test]
    fn each_shader_is_bounded_and_magic_checked() {
        for at in [13, 49] {
            for n in [0, 31, 4 * 1024 * 1024 + 1, u32::MAX] {
                let mut b = fixture();
                set(&mut b, at, n);
                assert!(template(&b).is_err());
            }
        }
        for at in [17, 53] {
            let mut b = fixture();
            b[at] = 0;
            assert!(template(&b).is_err());
        }
    }
    #[test]
    fn template_ownership_bounds_and_finiteness() {
        for n in [0, 65537, u32::MAX] {
            let mut b = fixture();
            set(&mut b, 85, n);
            assert!(template(&b).is_err());
        }
        for x in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut b = fixture();
            set(&mut b, 89, x.to_bits());
            assert!(template(&b).is_err());
        }
    }
    #[test]
    fn atlas_exact_shape_and_mip_footprints() {
        for (at, n) in [
            (113, 0),
            (113, 4097),
            (117, 0),
            (121, 0),
            (121, 2),
            (125, 9),
            (125, 11),
            (129, 3),
            (129, 5),
        ] {
            let mut b = fixture();
            set(&mut b, at, n);
            assert!(template(&b).is_err(), "{at} {n}");
        }
    }
    fn wind_fixture() -> Vec<u8> {
        let mut b = b"D2GWIND1".to_vec();
        for f in [1f32, 0., 0., 0., 0., 0., 0., 0.] {
            b.extend(f.to_le_bytes())
        }
        b
    }
    #[test]
    fn wind_preserves_exact_bytes_no_defaults() {
        let b = wind_fixture();
        assert!(wind(&b).is_ok());
        for n in 0..b.len() {
            assert!(wind(&b[..n]).is_err());
        }
        let mut extra = b.clone();
        extra.push(0);
        assert!(wind(&extra).is_err());
        for (at, n) in [
            (0, 0),
            (8, 0),
            (20, (-1f32).to_bits()),
            (36, f32::NAN.to_bits()),
        ] {
            let mut bad = b.clone();
            set(&mut bad, at, n);
            assert!(wind(&bad).is_err());
        }
    }
    #[test]
    fn source_hash_and_closed_epoch_before_template_admission() {
        use crate::authority::{Authority, Domain};
        use d2r_assets::source::AssetBytes;
        let snap = |b: Vec<u8>| {
            let a = AssetBytes::new("test", b);
            Snapshot::admit(&a, a.bytes().len() as u64, a.sha256()).unwrap()
        };
        let t = snap(fixture());
        let w = snap(wind_fixture());
        let a = Authority::from_snapshots(Domain::new(), t.sha256(), vec![t.clone()]).unwrap();
        assert!(
            RuntimeGrassProducer::new(a.source(), t.clone(), [0; 32], w.clone(), w.sha256())
                .is_err()
        );
        assert!(
            RuntimeGrassProducer::new(a.source(), t.clone(), t.sha256(), w.clone(), [0; 32])
                .is_err()
        );
        assert!(
            RuntimeGrassProducer::new(a.source(), t.clone(), t.sha256(), w.clone(), w.sha256())
                .is_ok()
        );
        a.close();
        assert!(
            RuntimeGrassProducer::new(a.source(), t.clone(), t.sha256(), w.clone(), w.sha256())
                .is_err()
        );
    }
}
