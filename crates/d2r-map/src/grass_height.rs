//! Authored height15 adapter over source-indexed terrain; not native raster parity.
use crate::{
    authority::{AssetSpec, Pin, SnapshotStore, SourceCapability, Ticket},
    encoded, inputs,
    snapshot::Snapshot,
    terrain::TerrainGeometry,
};
use d2r_assets::source::AssetBytes;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
const N: usize = 2304;
const PIXELS: usize = N * N;
pub const SCRATCH_BYTES: u64 = (PIXELS * 20) as u64;
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("authority: {0}")]
    Authority(#[from] crate::authority::Error),
    #[error("terrain: {0}")]
    Terrain(#[from] crate::terrain::Error),
    #[error("metadata: {0}")]
    Metadata(#[from] encoded::Error),
    #[error("input: {0}")]
    Input(#[from] inputs::Error),
    #[error("height scratch capacity unavailable")]
    Scratch,
    #[error("unsupported height input: {0}")]
    Invalid(&'static str),
}
pub type Result<T> = std::result::Result<T, Error>;
fn need(ok: bool, label: &'static str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Error::Invalid(label))
    }
}
fn hex(b: impl AsRef<[u8]>) -> String {
    b.as_ref().iter().map(|x| format!("{x:02x}")).collect()
}
struct Scratch {
    capacity: u64,
    used: AtomicU64,
    peak: AtomicU64,
}
#[derive(Clone)]
pub struct ScratchBudget {
    inner: Arc<Scratch>,
}
#[derive(Clone, Copy, Debug, Serialize)]
pub struct ScratchStats {
    pub capacity: u64,
    pub used: u64,
    pub peak: u64,
}
struct ScratchPermit {
    owner: Arc<Scratch>,
    bytes: u64,
}
impl Drop for ScratchPermit {
    fn drop(&mut self) {
        self.owner.used.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}
fn scratch_bytes(width: u64, height: u64) -> Result<u64> {
    width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(20))
        .ok_or(Error::Scratch)
}
impl ScratchBudget {
    pub fn new(capacity: u64) -> Result<Self> {
        need(capacity <= SCRATCH_BYTES, "scratch policy cap")?;
        Ok(Self {
            inner: Arc::new(Scratch {
                capacity,
                used: AtomicU64::new(0),
                peak: AtomicU64::new(0),
            }),
        })
    }
    pub fn stats(&self) -> ScratchStats {
        ScratchStats {
            capacity: self.inner.capacity,
            used: self.inner.used.load(Ordering::Acquire),
            peak: self.inner.peak.load(Ordering::Acquire),
        }
    }
    fn acquire(&self, bytes: u64) -> Result<ScratchPermit> {
        let mut old = self.inner.used.load(Ordering::Acquire);
        loop {
            let total = old
                .checked_add(bytes)
                .filter(|n| *n <= self.inner.capacity)
                .ok_or(Error::Scratch)?;
            match self.inner.used.compare_exchange_weak(
                old,
                total,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    self.inner.peak.fetch_max(total, Ordering::AcqRel);
                    return Ok(ScratchPermit {
                        owner: self.inner.clone(),
                        bytes,
                    });
                }
                Err(actual) => old = actual,
            }
        }
    }
}
struct Producer {
    source: SourceCapability,
    store: SnapshotStore,
    scratch: ScratchBudget,
}
#[derive(Clone)]
pub struct HeightProducer {
    inner: Arc<Producer>,
}
struct Plan {
    producer: Arc<Producer>,
    terrain: Vec<TerrainGeometry>,
    target: usize,
    preheight: Snapshot,
    receipt: Snapshot,
    origin: [f64; 2],
    key: String,
    content: [u8; 32],
    header_at: usize,
}
#[derive(Clone)]
pub struct HeightPlan {
    inner: Arc<Plan>,
}
#[derive(Clone, Debug, Serialize)]
pub struct HeightStats {
    pub covered_texels: u64,
    pub min_height: f32,
    pub max_height: f32,
    pub triangles: u64,
    pub skipped_degenerate: u64,
}
struct Product {
    plan: HeightPlan,
    ticket: Ticket,
    pin: Pin,
    asset: Value,
    id: [u8; 32],
    header: [u8; 24],
    stats: HeightStats,
}
#[derive(Clone)]
pub struct GrassHeight {
    inner: Arc<Product>,
}
impl HeightPlan {
    pub fn key(&self) -> &str {
        &self.inner.key
    }
    pub fn content(&self) -> [u8; 32] {
        self.inner.content
    }
    pub fn provenance_sha256(&self) -> [u8; 32] {
        self.inner.receipt.sha256()
    }
    pub fn check(&self) -> Result<()> {
        self.inner.producer.source.check()?;
        for t in &self.inner.terrain {
            t.check()?;
        }
        Ok(())
    }
    fn check_ticket(&self, t: &Ticket) -> Result<()> {
        self.check()?;
        self.inner.producer.source.check_ticket(t)?;
        need(
            t.key() == self.key() && t.content() == self.content(),
            "height product demand identity",
        )
    }
}
impl GrassHeight {
    pub(crate) fn runtime_lineage(&self) -> (&SourceCapability, &Ticket, &Snapshot) {
        (
            &self.inner.plan.inner.producer.source,
            &self.inner.ticket,
            &self.inner.plan.inner.preheight,
        )
    }
    pub(crate) fn texture_snapshot(&self) -> Result<Snapshot> {
        self.check()?;
        Ok(self.inner.pin.snapshot(self.inner.id)?.clone())
    }
    pub fn check(&self) -> Result<()> {
        self.inner.plan.check_ticket(&self.inner.ticket)?;
        self.inner.pin.check()?;
        Ok(())
    }
    pub fn pin(&self) -> Result<Pin> {
        self.check()?;
        Ok(self.inner.pin.clone())
    }
    pub fn texture(&self) -> Result<&[u8]> {
        self.check()?;
        Ok(self.inner.pin.snapshot(self.inner.id)?.bytes())
    }
    pub fn descriptor(&self) -> &Value {
        &self.inner.asset
    }
    pub fn ownership(&self) -> Result<impl Iterator<Item = [f32; 6]> + '_> {
        self.check()?;
        let target = &self.inner.plan.inner.terrain[self.inner.plan.inner.target];
        let v = target.vertices()?;
        Ok(target.indices()?.chunks_exact(3).map(move |t| {
            [
                v[t[0] as usize][0],
                v[t[0] as usize][2],
                v[t[1] as usize][0],
                v[t[1] as usize][2],
                v[t[2] as usize][0],
                v[t[2] as usize][2],
            ]
        }))
    }
    pub fn stats(&self) -> &HeightStats {
        &self.inner.stats
    }
    /// Exact input chunks, no captured runtime-grass path rewrite and no full copy.
    pub fn input_chunks(&self) -> Result<[&[u8]; 3]> {
        self.check()?;
        Ok([
            &self.inner.plan.inner.preheight.bytes()[..self.inner.plan.inner.header_at],
            &self.inner.header,
            self.texture()?,
        ])
    }
}
impl HeightProducer {
    pub fn new(
        source: SourceCapability,
        store: SnapshotStore,
        scratch: ScratchBudget,
    ) -> Result<Self> {
        source.check()?;
        need(
            store.same_domain(&source.domain()),
            "foreign snapshot store Domain",
        )?;
        Ok(Self {
            inner: Arc::new(Producer {
                source,
                store,
                scratch,
            }),
        })
    }
    pub fn plan(
        &self,
        terrain: Vec<TerrainGeometry>,
        target: usize,
        preheight: Snapshot,
        receipt: Snapshot,
    ) -> Result<HeightPlan> {
        self.inner.source.check()?;
        need(
            !terrain.is_empty() && terrain.len() <= 16 && target < terrain.len(),
            "ordered terrain union",
        )?;
        let facts = terrain[target].lineage().1;
        for t in &terrain {
            t.check()?;
            let (source, scene, _, _) = t.lineage();
            need(
                source.same_owner(&self.inner.source) && scene == facts,
                "foreign terrain source/scene",
            )?;
        }
        let target_geometry = &terrain[target];
        need(
            !target_geometry.indices()?.is_empty() && target_geometry.indices()?.len() / 3 <= 65536,
            "runtime ownership triangle bound",
        )?;
        let key = target_geometry.lineage().2.key();
        let parts = key
            .split('-')
            .map(str::parse::<u32>)
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|_| Error::Invalid("terrain window key"))?;
        need(
            parts.len() == 2 && format!("{}-{}", parts[0], parts[1]) == key,
            "canonical terrain window key",
        )?;
        let origin = [f64::from(parts[0]) * 10., f64::from(parts[1]) * 10.];
        need(
            origin.iter().all(|v| (*v as f32) as f64 == *v),
            "exact finite origin profile",
        )?;
        let b = target_geometry.bounds();
        need(
            [b.min_x, b.min_z, b.max_x, b.max_z]
                == [origin[0], origin[1], origin[0] + 160., origin[1] + 160.],
            "target ownership bounds",
        )?;
        let proof = encoded::parse_json(receipt.bytes())?;
        need(
            proof["schema"] == "native-preheight-grass21/v1"
                && proof["status"] == "pre-height-input-only-not-runtime-or-cache-ready"
                && proof["key"] == key,
            "retained preheight provenance profile",
        )?;
        let source_ref = encoded::Reference::parse(&proof["sourceAssembly"])?;
        let packet_ref = encoded::Reference::parse(&proof["packet"])?;
        need(
            crate::authority::parse_sha(&source_ref.sha256)? == self.inner.source.identity()
                && source_ref.bytes == target_geometry.lineage().3,
            "preheight source assembly",
        )?;
        need(
            crate::authority::parse_sha(&packet_ref.sha256)? == preheight.sha256()
                && packet_ref.bytes == preheight.len(),
            "preheight packet hash",
        )?;
        need(
            proof["ringX"].as_u64() == Some(u64::from(parts[0] % 18))
                && proof["ringZ"].as_u64() == Some(u64::from(parts[1] % 18))
                && proof["layers"] == 10,
            "preheight ring/layers",
        )?;
        let parsed = inputs::grass(&mut preheight.reader())?;
        for at in [56usize, 760] {
            for k in 0..2 {
                let v = f32::from_le_bytes(
                    parsed.constants[at + k * 4..at + k * 4 + 4]
                        .try_into()
                        .unwrap(),
                );
                need(
                    v.to_bits() == (origin[k] as f32).to_bits(),
                    "preheight constants origin",
                )?;
            }
        }
        let t = &parsed.textures[3];
        need(
            t.slot == 41
                && t.width == 1
                && t.height == 1
                && t.layers == 1
                && t.view == inputs::View::Texture2d,
            "preheight slot41 profile",
        )?;
        let at = t.subresources[0].offset as usize;
        need(
            at >= 24 && at + 16 == preheight.bytes().len(),
            "terminal preheight41",
        )?;
        let expected: [u8; 16] = [0.125f32, 0., 0., 0.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        need(
            preheight.bytes()[at..] == expected,
            "neutral preheight41 bytes",
        )?;
        let key = format!("grass-height/{key}");
        let mut h = Sha256::new();
        h.update(b"d2r-map/height15-authored-numpy2-profile06/v1\0");
        h.update(facts);
        h.update(preheight.sha256());
        h.update(receipt.sha256());
        h.update((target as u64).to_le_bytes());
        for t in &terrain {
            let (_, _, ticket, _) = t.lineage();
            h.update((ticket.key().len() as u64).to_le_bytes());
            h.update(ticket.key().as_bytes());
            h.update(ticket.content());
        }
        let plan = HeightPlan {
            inner: Arc::new(Plan {
                producer: self.inner.clone(),
                terrain,
                target,
                preheight,
                receipt,
                origin,
                key,
                content: h.finalize().into(),
                header_at: at - 24,
            }),
        };
        plan.check()?;
        Ok(plan)
    }
    pub fn prepare(&self, plan: HeightPlan, ticket: Ticket) -> Result<GrassHeight> {
        need(
            Arc::ptr_eq(&self.inner, &plan.inner.producer),
            "foreign height producer",
        )?;
        plan.check_ticket(&ticket)?;
        let _scratch = self
            .inner
            .scratch
            .acquire(scratch_bytes(N as u64, N as u64)?)?;
        plan.check_ticket(&ticket)?;
        let mut heights = vec![f32::NEG_INFINITY; PIXELS];
        let mut triangles = 0;
        let mut skipped = 0;
        for geometry in &plan.inner.terrain {
            let vertices = geometry.vertices()?;
            let indices = geometry.indices()?;
            for ix in indices.chunks_exact(3) {
                plan.check_ticket(&ticket)?;
                let tri = [
                    vertices[ix[0] as usize],
                    vertices[ix[1] as usize],
                    vertices[ix[2] as usize],
                ];
                triangles += 1;
                if !raster_triangle(&mut heights, tri, plan.inner.origin)? {
                    skipped += 1;
                }
            }
        }
        let mut covered = 0;
        let mut low = f32::INFINITY;
        let mut high = f32::NEG_INFINITY;
        // Allocate the eventual shared payload directly: Vec -> Arc would need
        // a second full payload allocation outside the declared scratch peak.
        let mut allocation = Arc::<[u8]>::new_uninit_slice(PIXELS * 16);
        for byte in Arc::get_mut(&mut allocation).unwrap() {
            byte.write(0);
        }
        // SAFETY: every u8 element above has been initialized, including GBA.
        let mut pixels = unsafe { allocation.assume_init() };
        for (row, values) in heights.chunks(N).enumerate() {
            plan.check_ticket(&ticket)?;
            for (x, height) in values.iter().enumerate() {
                let value = if height.is_finite() {
                    covered += 1;
                    low = low.min(*height);
                    high = high.max(*height);
                    *height
                } else {
                    0.
                };
                let packed = (512f32 - value) / 4096f32;
                need(packed.is_finite(), "finite encoded height")?;
                let at = (row * N + x) * 16;
                Arc::get_mut(&mut pixels).unwrap()[at..at + 4]
                    .copy_from_slice(&packed.to_le_bytes());
            }
        }
        need(covered > 0, "no covered source texels")?;
        drop(heights);
        plan.check_ticket(&ticket)?;
        let bytes = AssetBytes::new("generated/height15-profile06/t41", pixels);
        let snapshot = Snapshot::admit(&bytes, (PIXELS * 16) as u64, bytes.sha256())?;
        let asset = asset_declaration(snapshot.sha256());
        let spec = AssetSpec::from_declaration(&asset)?;
        let id = spec.id();
        let pin = self.inner.store.admit(&[(spec, snapshot)])?;
        plan.check_ticket(&ticket)?;
        let mut header = [0; 24];
        for (i, value) in [41u32, N as u32, N as u32, 1, 0, (PIXELS * 16) as u32]
            .into_iter()
            .enumerate()
        {
            header[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        plan.check_ticket(&ticket)?;
        Ok(GrassHeight {
            inner: Arc::new(Product {
                plan,
                ticket,
                pin,
                asset,
                id,
                header,
                stats: HeightStats {
                    covered_texels: covered,
                    min_height: low,
                    max_height: high,
                    triangles,
                    skipped_degenerate: skipped,
                },
            }),
        })
    }
}
fn asset_declaration(sha: [u8; 32]) -> Value {
    let shape = json!({"kind":2,"width":N,"height":N,"layers":1,"mips":1,"format":2,"resourceDimension":"texture2d","sampleCount":1,"sampleQuality":0,"resourceFlags":0,"viewDimension":"texture2d","componentMapping":"D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING","mostDetailedMip":0,"firstArraySlice":0,"arraySize":1,"planeSlice":0,"minLODClamp":0});
    let payload = hex(sha);
    let lengths = json!([PIXELS * 16]);
    let identity = json!({"shape":shape,"lengths":lengths,"payloadSHA256":payload});
    let mut h = Sha256::new();
    h.update(b"d2rvs/texture-asset49/v1\0");
    h.update(serde_json::to_vec(&identity).unwrap());
    let id = hex(h.finalize());
    json!({"id":id,"path":format!("assets/{}/{}.bin",&id[..2],id),"shape":shape,"lengths":lengths,"payloadSHA256":payload,"bytes":PIXELS*16})
}
fn raster_triangle(heights: &mut [f32], t: [[f32; 7]; 3], origin: [f64; 2]) -> Result<bool> {
    let x = [t[0][0], t[1][0], t[2][0]];
    let z = [t[0][2], t[1][2], t[2][2]];
    let det = (z[1] - z[2]) * (x[0] - x[2]) + (x[2] - x[1]) * (z[0] - z[2]);
    need(det.is_finite(), "finite height determinant")?;
    if det.abs() < 1e-8 {
        return Ok(false);
    }
    let step = 180f64 / N as f64;
    let range = |v: [f32; 3], o: f64| {
        let lo = v.into_iter().fold(f32::INFINITY, f32::min);
        let hi = v.into_iter().fold(f32::NEG_INFINITY, f32::max);
        let low = (((lo - o as f32) / step as f32 - 0.5f32).ceil() as i64)
            .max(0)
            .min(N as i64) as usize;
        let high = ((((hi - o as f32) / step as f32 - 0.5f32).floor() as i64).saturating_add(1))
            .max(0)
            .min(N as i64) as usize;
        (low, high)
    };
    let (x0, x1) = range(x, origin[0]);
    let (z0, z1) = range(z, origin[1]);
    for row in z0..z1 {
        let zz = origin[1] + (row as f64 + 0.5) * step;
        for col in x0..x1 {
            let xx = origin[0] + (col as f64 + 0.5) * step;
            let a = ((z[1] - z[2]) as f64 * (xx - x[2] as f64)
                + (x[2] - x[1]) as f64 * (zz - z[2] as f64))
                / det as f64;
            let c = ((z[2] - z[0]) as f64 * (xx - x[2] as f64)
                + (x[0] - x[2]) as f64 * (zz - z[2] as f64))
                / det as f64;
            let d = 1. - a - c;
            if a >= -1e-6 && c >= -1e-6 && d >= -1e-6 {
                let yy = a * t[0][1] as f64 + c * t[1][1] as f64 + d * t[2][1] as f64;
                need(yy.is_finite(), "finite raster height")?;
                let old = heights[row * N + col] as f64;
                heights[row * N + col] = if old > yy { old as f32 } else { yy as f32 };
            }
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checked_scratch_arithmetic() {
        assert_eq!(scratch_bytes(N as u64, N as u64).unwrap(), SCRATCH_BYTES);
        assert!(scratch_bytes(u64::MAX, 2).is_err());
        assert!(scratch_bytes(1, u64::MAX).is_err());
    }
    #[test]
    fn capacity_rejects_and_no_consumption() {
        assert!(ScratchBudget::new(SCRATCH_BYTES + 1).is_err());
        for n in [0, SCRATCH_BYTES - 1] {
            let b = ScratchBudget::new(n).unwrap();
            assert!(b.acquire(SCRATCH_BYTES).is_err());
            assert_eq!(b.stats().used, 0);
            assert_eq!(b.stats().peak, 0);
        }
    }
    #[test]
    fn cloned_budget_is_shared_across_threads() {
        let b = ScratchBudget::new(SCRATCH_BYTES).unwrap();
        let hold = b.acquire(SCRATCH_BYTES).unwrap();
        let peer = b.clone();
        assert!(
            std::thread::spawn(move || peer.acquire(SCRATCH_BYTES).is_err())
                .join()
                .unwrap()
        );
        assert_eq!(b.stats().used, SCRATCH_BYTES);
        drop(hold);
        let next = b.acquire(SCRATCH_BYTES).unwrap();
        drop(next);
        assert_eq!(b.stats().used, 0);
        assert_eq!(b.stats().peak, SCRATCH_BYTES);
    }
    #[test]
    fn permit_released_on_unwind() {
        let b = ScratchBudget::new(SCRATCH_BYTES).unwrap();
        let c = b.clone();
        assert!(
            std::panic::catch_unwind(move || {
                let _p = c.acquire(SCRATCH_BYTES).unwrap();
                panic!("explicit test unwind");
            })
            .is_err()
        );
        assert_eq!(b.stats().used, 0);
    }
    #[test]
    fn addition_overflow_rejects_without_changing_owner() {
        let b = ScratchBudget::new(SCRATCH_BYTES).unwrap();
        let _p = b.acquire(1).unwrap();
        assert!(b.acquire(u64::MAX).is_err());
        assert_eq!(b.stats().used, 1);
    }
    #[test]
    fn exact_typed_rgba32_descriptor() {
        let v = asset_declaration([0xab; 32]);
        let spec = AssetSpec::from_declaration(&v).unwrap();
        assert_eq!(spec.bytes(), 84934656);
        assert_eq!(spec.payload_sha256(), [0xab; 32]);
        let mut bad = v.clone();
        bad["shape"]["format"] = json!(10);
        assert!(AssetSpec::from_declaration(&bad).is_err());
    }
    #[test]
    fn degenerate_and_nonfinite_determinants() {
        let mut empty = [];
        assert!(!raster_triangle(&mut empty, [[0.; 7]; 3], [0.; 2]).unwrap());
        let mut t = [[0.; 7]; 3];
        t[0][0] = f32::NAN;
        assert!(raster_triangle(&mut empty, t, [0.; 2]).is_err());
    }
    #[test]
    fn texel_top_surface_outside_and_order() {
        let budget = ScratchBudget::new(SCRATCH_BYTES).unwrap();
        let _permit = budget.acquire(SCRATCH_BYTES).unwrap();
        let mut h = vec![f32::NEG_INFINITY; PIXELS];
        let tri = |y| {
            [
                [0., y, 0., 0., 0., 0., 0.],
                [1., y, 0., 0., 0., 0., 0.],
                [0., y, 1., 0., 0., 0., 0.],
            ]
        };
        assert!(raster_triangle(&mut h, tri(2.), [0.; 2]).unwrap());
        assert_eq!(h[0], 2.);
        assert_eq!(h[N - 1], f32::NEG_INFINITY);
        raster_triangle(&mut h, tri(-1.), [0.; 2]).unwrap();
        assert_eq!(h[0], 2.);
        raster_triangle(&mut h, tri(3.), [0.; 2]).unwrap();
        assert_eq!(h[0], 3.);
        assert_eq!((512f32 - h[0]) / 4096f32, 509f32 / 4096f32);
    }
}
