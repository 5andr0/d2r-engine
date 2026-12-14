//! Source-owned current SourceBank terrain: real mixed light buffers, no world permit.
use crate::{
    ConversionOptions, ConvertedShader, ShaderError,
    compiler::{self, CompilerIdentity, CompilerModule, OriginalProfile, Stage},
    null_srv::{NullSrvFixture, NullSrvReport},
    sha256,
    terrain::{self, TerrainProgram, TerrainSources},
    typed_buffer::{StorageView, ViewFormat},
};
use serde::{Deserialize, Serialize};
use std::{io::Write, ops::Range, path::Path, sync::Arc};
pub const PROFILE: &str = "original-terrain0-layout29-sourcebank45-mixed160-v1";
pub const REVISION: &str = "terrain-layout29-owned-current-bank16off-real-grid26-mixed160-v1";
pub const PAIR_REVISION: &str = "terrain402-layout29-current-scene-material-pair-v1";
pub const RAW_SHA: &str = "4f61b375b947dfad3cc2516af9cd15face1ba3d7faae75c7f8969a42d007cb8d";
const OLD_URI: &str = "d2rvs://original-terrain0-pixel-source-v1/ps.dxbc";
const URI: &str = "d2rvs://original-terrain0-layout29-sourcebank45-mixed160-v1/ps.dxbc";
const MATCHING: [u32; 8] = [33, 39, 40, 44, 45, 46, 47, 48];
fn bad(s: &str) -> ShaderError {
    ShaderError::Unsupported(format!("Terrain current Bank45 scene: {s}"))
}
pub fn profile() -> OriginalProfile {
    let mut p = terrain::fragment_profile();
    p.identity = PROFILE.into();
    p
}
pub fn is_profile(p: &OriginalProfile) -> bool {
    *p == profile()
}
pub fn views() -> Vec<StorageView> {
    [
        (4, ViewFormat::RawUintX, 1, 4, 4),
        (5, ViewFormat::RawUintX, 1, 1024, 1024),
        (8, ViewFormat::Float4, 10, 16, 160),
    ]
    .into_iter()
    .map(|(slot, format, count, stride, bytes)| StorageView {
        group: 1,
        binding: 32 + slot,
        original_register: format!("ps:t{slot}"),
        format,
        source_first_element: 0,
        source_num_elements: count,
        source_stride_bytes: stride,
        source_resource_bytes: bytes,
    })
    .collect()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostRole {
    Bank,
    Grid,
    Loop,
    Main,
    LightFrames,
    UnitWorld,
    Config,
    SH,
    Day,
    Exposure,
}
impl HostRole {
    pub const ALL: [Self; 10] = [
        Self::Bank,
        Self::Grid,
        Self::Loop,
        Self::Main,
        Self::LightFrames,
        Self::UnitWorld,
        Self::Config,
        Self::SH,
        Self::Day,
        Self::Exposure,
    ];
    pub fn expected(self) -> (&'static str, usize) {
        match self {
            Self::Bank => (
                "21007827dddb55b6876967ba355139956ce450442caafe9032451e0f3a0b789f",
                24732,
            ),
            Self::Grid => crate::water_mixed::HostInput::GridHeader.expected(),
            Self::Loop => crate::water_mixed::HostInput::LoopHeader.expected(),
            Self::Main => crate::water_mixed::HostInput::MainSource.expected(),
            Self::LightFrames => crate::water_mixed::HostInput::LightFrames.expected(),
            Self::UnitWorld => crate::water_mixed::HostInput::UnitWorld.expected(),
            Self::Config => crate::water_mixed::HostInput::ControlledConfig.expected(),
            Self::SH => (
                "8ea6b479783beeb6b969d49706e05de125d45591bbdc75f5ca45f2f68733e6d5",
                144,
            ),
            Self::Day => (
                "5ca929e14171d2371845baf29e88c74f0a8d566804cdb7429f1dfb0fb418f23f",
                80,
            ),
            Self::Exposure => (
                "91b0d8be0e81c5beeca0aa7d1b00bfab81aa5aafbebff015fd79dc60ab4881b8",
                1568,
            ),
        }
    }
    fn index(self) -> usize {
        Self::ALL.iter().position(|r| *r == self).unwrap()
    }
}
/// Standalone source host/loop/light proof, not a Water-profile admission.
/// Constants for shared files are reused only as byte pins; this caller's source
/// Bank45 writes, descriptors, shader uses and current uploads are checked here.
pub struct Host {
    blobs: [Arc<[u8]>; 10],
    frames: Vec<Range<usize>>,
    frame: crate::standard_rock_unit::FrameInput,
}
fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn float(b: &[u8], at: usize) -> f32 {
    f32::from_bits(word(b, at))
}
fn pin(b: &[u8], h: &str, n: usize) -> Result<(), ShaderError> {
    if b.len() != n || sha256(b) != h {
        return Err(bad("actual source host/input version/bytes"));
    }
    Ok(())
}
impl Host {
    pub fn seal(
        mut read: impl FnMut(HostRole) -> Result<Arc<[u8]>, ShaderError>,
    ) -> Result<Self, ShaderError> {
        let mut b: [Arc<[u8]>; 10] = std::array::from_fn(|_| Arc::<[u8]>::from(&[][..]));
        for role in HostRole::ALL {
            let x = read(role)?;
            let (h, n) = role.expected();
            pin(&x, h, n)?;
            b[role.index()] = x;
        }
        let f = json(&b[HostRole::Config.index()])?;
        if f["schema"] != "CurrentControlledWaterMixed35-v1"
            || f["settings"]
                != serde_json::json!({"layout28":true,"waypointLight26":true,"bankUnit":true,"diagnosticLightTest30":null})
        {
            return Err(bad("explicit new controlled layout29/Grid26/UNIT settings"));
        }
        let q = &f["frame"];
        let array = |v: &serde_json::Value| -> Result<[f32; 16], ShaderError> {
            let a = v.as_array().ok_or_else(|| bad("frame matrix"))?;
            if a.len() != 16 {
                return Err(bad("frame matrix width"));
            }
            let mut r = [0.; 16];
            for (i, n) in a.iter().enumerate() {
                r[i] = f32::from_bits(
                    u32::try_from(n.as_u64().ok_or_else(|| bad("frame bits"))?)
                        .map_err(|_| bad("frame bits"))?,
                );
                if !r[i].is_finite() {
                    return Err(bad("finite source host frame"));
                }
            }
            Ok(r)
        };
        let seconds = f32::from_bits(
            q["seconds_bits"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| bad("frame seconds"))?,
        );
        if q["extent"] != serde_json::json!([1920, 1080]) || seconds.to_bits() != 0x3ff33333 {
            return Err(bad("exact current-controlled1080/time1.9"));
        }
        let frame = crate::standard_rock_unit::FrameInput {
            width: 1920,
            height: 1080,
            seconds,
            view: array(&q["view_row_major_f32_bits"])?,
            projection: array(&q["projection_row_major_f32_bits"])?,
        };
        let l = &b[HostRole::LightFrames.index()];
        if l.get(..8) != Some(b"WPLT2601") || word(l, 8) != 240 || word(l, 12) != 60f32.to_bits() {
            return Err(bad("source loop240x60"));
        }
        let mut at = 16usize;
        let mut frames = vec![];
        for _ in 0..240 {
            let n = word(l, at) as usize;
            at += 4;
            if n > 2 {
                return Err(bad("source point frame count"));
            }
            let end = at
                .checked_add(n * 48)
                .ok_or_else(|| bad("frame overflow"))?;
            if end > l.len() {
                return Err(bad("frame bounds"));
            }
            frames.push(at..end);
            at = end;
        }
        if at != l.len() {
            return Err(bad("source frames EOF"));
        }
        Ok(Self {
            blobs: b,
            frames,
            frame,
        })
    }
    fn bytes(&self, r: HostRole) -> &[u8] {
        &self.blobs[r.index()]
    }
    pub fn frame(&self) -> &crate::standard_rock_unit::FrameInput {
        &self.frame
    }
    pub fn world_unit(&self) -> &[u8] {
        self.bytes(HostRole::UnitWorld)
    }
    fn point_frame(&self) -> &[u8] {
        let t = self.frame.seconds;
        let sample = if t < 4. { t } else { 1. + (t - 4.) % 3. };
        let n = ((sample * 60.) as usize).min(239);
        &self.bytes(HostRole::LightFrames)[self.frames[n].clone()]
    }
}
fn json(b: &[u8]) -> Result<serde_json::Value, ShaderError> {
    serde_json::from_slice(b).map_err(|e| bad(&e.to_string()))
}
fn identity() -> [f32; 16] {
    std::array::from_fn(|n| if n % 5 == 0 { 1. } else { 0. })
}
fn mul(a: &[f32; 16], b: &[f32; 16]) -> [f32; 16] {
    let mut r = [0.; 16];
    for row in 0..4 {
        for col in 0..4 {
            for k in 0..4 {
                r[row * 4 + col] += a[row * 4 + k] * b[k * 4 + col];
            }
        }
    }
    r
}
fn transform(v: [f32; 4], m: &[f32; 16]) -> [f32; 4] {
    std::array::from_fn(|c| ((v[0] * m[c] + v[1] * m[4 + c]) + v[2] * m[8 + c]) + v[3] * m[12 + c])
}
fn vr(h: &Host) -> [f32; 16] {
    let mut d = identity();
    d[10] = -1.;
    mul(&h.frame.view, &d)
}
fn transformed(data: &mut [u8], at: usize, m: &[f32; 16]) -> Result<(), ShaderError> {
    let p = transform(
        [
            float(data, at),
            float(data, at + 4),
            float(data, at + 8),
            1.,
        ],
        m,
    );
    if p.iter().any(|x| !x.is_finite()) || p[3] == 0. {
        return Err(bad("source HOST-f32 homogeneous light position"));
    }
    for c in 0..3 {
        data[at + c * 4..at + c * 4 + 4].copy_from_slice(&(p[c] / p[3]).to_bits().to_le_bytes());
    }
    Ok(())
}
/// Exact source one-cell Grid26 initialization/packing. No synthetic missing light.
fn expected_lights(h: &Host) -> Result<[Vec<u8>; 3], ShaderError> {
    let points = h.point_frame();
    let n = points.len() / 48;
    let mut data = vec![0; 160];
    data[..points.len()].copy_from_slice(points);
    let mut indices = vec![0; 1024];
    let m = vr(h);
    for i in 0..n {
        transformed(&mut data, i * 48, &m)?;
        indices[i * 4..i * 4 + 4].copy_from_slice(&((i * 3) as u32).to_le_bytes());
    }
    let offset = n * 48;
    data[offset..offset + 64].copy_from_slice(h.world_unit());
    transformed(&mut data, offset, &m)?;
    transformed(&mut data, offset + 32, &m)?;
    indices[n * 4..n * 4 + 4].copy_from_slice(&((n * 3) as u32).to_le_bytes());
    let count = ((n as u32) << 6) | (1 << 24);
    Ok([count.to_le_bytes().to_vec(), indices, data])
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Image {
    pub slot: u32,
    pub kind: u32,
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    pub mips: u32,
    pub format: u32,
    pub payloads: Vec<Range<usize>>,
}
pub struct Source {
    packet: Arc<[u8]>,
    association: Arc<[u8]>,
    host: Arc<Host>,
    banks: Range<usize>,
    vertices: Range<usize>,
    indices: Range<usize>,
    images: Vec<Image>,
    tile: [u32; 2],
}
fn packets() -> Vec<(&'static str, usize, [u32; 2], u32, u32)> {
    vec![
        (
            "b7fb71ac2d4426767d0e98a1366a0d22e7310b0ddb325aaf18e43c1fdd1e130c",
            256467912,
            [32, 16],
            5425,
            5547,
        ),
        (
            "7de5b8d6afe088f3e8c365bdf08d518fdd5c34248080016f7ecbe4476b9c5532",
            224254988,
            [48, 16],
            1504,
            1626,
        ),
        (
            "ed794e26bf6f63ee07204f3ced06f4e022083235202b86e6f69b8a4db603fe8d",
            250092996,
            [32, 32],
            3779,
            3909,
        ),
        (
            "5f71e7fc58db7bab716afe93c9227a2fedcd532086ea205c6d7098126716b2cc",
            223542112,
            [48, 32],
            835,
            933,
        ),
    ]
}
struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}
impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<Range<usize>, ShaderError> {
        let e = self
            .at
            .checked_add(n)
            .ok_or_else(|| bad("packet overflow"))?;
        if e > self.b.len() {
            return Err(bad("packet extent"));
        }
        let r = self.at..e;
        self.at = e;
        Ok(r)
    }
    fn u32(&mut self) -> Result<u32, ShaderError> {
        let r = self.take(4)?;
        Ok(word(self.b, r.start))
    }
    fn u64(&mut self) -> Result<u64, ShaderError> {
        let r = self.take(8)?;
        Ok(u64::from_le_bytes(self.b[r].try_into().unwrap()))
    }
}
impl Source {
    pub fn seal(
        s: &TerrainSources,
        packet: Arc<[u8]>,
        host: Arc<Host>,
        association: Arc<[u8]>,
    ) -> Result<Self, ShaderError> {
        pin(
            &association,
            "7381da8f880958bef30396d51c3cb631731186664b2de822475fe32ab7295ea8",
            89844,
        )?;
        let proof = json(&association)?;
        if proof["schema"] != "RetainedLayout28TerrainInputs40-v1" {
            return Err(bad("owned accepted terrain/cache provenance"));
        }
        if s.identities()
            != terrain::OriginalTerrainStage::ALL
                .into_iter()
                .map(terrain::profile)
                .collect::<Vec<_>>()
        {
            return Err(bad("all original Terrain sources"));
        }
        let digest = sha256(&packet);
        let (_, size, tile, nv, ni) = packets()
            .into_iter()
            .find(|(h, _, _, _, _)| *h == digest)
            .ok_or_else(|| bad("exact current layout28 accepted host packet"))?;
        if packet.len() != size {
            return Err(bad("packet length"));
        }
        let mut r = Reader { b: &packet, at: 0 };
        let magic = r.take(8)?;
        if &packet[magic] != b"BMMP2101"
            || r.u32()? != 1920
            || r.u32()? != 1080
            || r.u32()? != nv
            || r.u32()? != ni
        {
            return Err(bad("base terrain header"));
        }
        let rocks = r.u32()?;
        if rocks > 7500 {
            return Err(bad("source blocks"));
        }
        let banks = r.take(43008)?;
        let row = proof["rows"]
            .as_array()
            .ok_or_else(|| bad("terrain provenance rows"))?
            .iter()
            .find(|r| r["packet"]["sha256"] == digest)
            .ok_or_else(|| bad("actual packet/provenance association"))?;
        if row["banks"]["sha256"] != sha256(&packet[banks.clone()]) {
            return Err(bad("actual source bank lineage"));
        }
        if (0..16).any(|n| word(&packet, banks.start + n * 4) != identity()[n].to_bits())
            || word(&packet, banks.start + 16 * 1536 + 320) != 0
        {
            return Err(bad("source baseworld identity/material flag"));
        }
        let vertices = r.take(nv as usize * 28)?;
        let indices = r.take(ni as usize * 4)?;
        if row["raw28"]["sha256"] != sha256(&packet[vertices.clone()])
            || row["wholeClippedAggregateIB"]["sha256"] != sha256(&packet[indices.clone()])
        {
            return Err(bad(
                "actual clipped aggregate geometry lineage, not original whole-model topology",
            ));
        }
        for x in packet[indices.clone()].chunks_exact(4) {
            if u32::from_le_bytes(x.try_into().unwrap()) >= nv {
                return Err(bad("whole accepted base index bound"));
            }
        }
        if r.u32()? != 4 {
            return Err(bad("complete block0 image overrides"));
        }
        let mut images = vec![];
        for slot in [34, 37, 35, 36] {
            if r.u32()? != 2 || r.u32()? != slot {
                return Err(bad("source base PS overrides/order"));
            }
            let kind = r.u32()?;
            let width = r.u32()?;
            let height = r.u32()?;
            let layers = r.u32()?;
            let mips = r.u32()?;
            let format = r.u32()?;
            let expected = match slot {
                34 => (6, 256, 256, 6, 9, 95),
                37 => (2, 128, 128, 1, 1, 10),
                _ => (2, 2304, 2304, 1, 2, 2),
            };
            if (kind, width, height, layers, mips, format) != expected {
                return Err(bad("source image view/mips/format"));
            }
            let mut payloads = vec![];
            for _ in 0..layers * mips {
                let n = usize::try_from(r.u64()?).map_err(|_| bad("image length"))?;
                payloads.push(r.take(n)?);
            }
            images.push(Image {
                slot,
                kind,
                width,
                height,
                layers,
                mips,
                format,
                payloads,
            });
        }
        // Only block0 is admitted. The pinned host targets later rock images at d+1,
        // never block0. Its final Grid26 binds only4/5/8. This is not a full map loader.
        Ok(Self {
            packet,
            association,
            host,
            banks,
            vertices,
            indices,
            images,
            tile,
        })
    }
    pub fn banks(&self) -> &[u8] {
        &self.packet[self.banks.clone()]
    }
    pub fn association_bytes(&self) -> &[u8] {
        &self.association
    }
    pub fn vertices(&self) -> &[u8] {
        &self.packet[self.vertices.clone()]
    }
    pub fn indices(&self) -> &[u8] {
        &self.packet[self.indices.clone()]
    }
    pub fn images(&self) -> &[Image] {
        &self.images
    }
    pub fn shared_packet_bytes(&self) -> Arc<[u8]> {
        Arc::clone(&self.packet)
    }
    pub fn tile(&self) -> [u32; 2] {
        self.tile
    }
    pub fn frame(&self) -> &crate::standard_rock_unit::FrameInput {
        self.host.frame()
    }
}
/// Actual full setter output and finally bound read-only light bytes. This is
/// data custody, never current world/GPU/allocator/latest-use authority.
pub struct OwnedFrame {
    pub banks: Arc<[u8]>,
    pub counts: Arc<[u8]>,
    pub indices: Arc<[u8]>,
    pub records: Arc<[u8]>,
    pub source_epoch: u64,
}
pub struct Inputs {
    source: Arc<Source>,
    frame: OwnedFrame,
    selected: Option<Arc<crate::light_grid_selection::SelectedSource>>,
}
impl Inputs {
    pub fn seal(source: Arc<Source>, frame: OwnedFrame) -> Result<Self, ShaderError> {
        let w = Self {
            source,
            frame,
            selected: None,
        };
        w.validate()?;
        Ok(w)
    }
    /// New explicit scene selection; old seal remains the strict retained pair.
    /// This validates data, not the renderer's current object-membership permit.
    pub fn seal_selected(
        source: Arc<Source>,
        frame: OwnedFrame,
        selected: Arc<crate::light_grid_selection::SelectedSource>,
    ) -> Result<Self, ShaderError> {
        let w = Self {
            source,
            frame,
            selected: Some(selected),
        };
        w.validate()?;
        Ok(w)
    }
    pub fn light_grid_selection(&self) -> crate::light_grid_selection::GridEmitterSelection {
        self.selected.as_ref().map_or(
            crate::light_grid_selection::GridEmitterSelection::RetainedWaypointPairAndUnit,
            |s| s.selection(),
        )
    }
    pub fn source(&self) -> &Source {
        &self.source
    }
    pub fn banks(&self) -> &[u8] {
        &self.frame.banks
    }
    pub fn light_bytes(&self) -> [&[u8]; 3] {
        [&self.frame.counts, &self.frame.indices, &self.frame.records]
    }
    pub fn validate_consumed_banks(&self, b: &[u8]) -> Result<(), ShaderError> {
        self.validate()?;
        if b != self.banks() {
            return Err(bad("actual same owned consumed bank bytes required"));
        }
        Ok(())
    }
    pub(crate) fn validate(&self) -> Result<(), ShaderError> {
        let b = self.banks();
        if self.frame.source_epoch == 0 || b.len() != 43008 {
            return Err(bad("actual full current banks/epoch"));
        }
        let h = &self.source.host;
        let f = h.frame();
        let m = vr(h);
        let vp = mul(&f.view, &f.projection);
        if word(b, 16 * 1536 + 320) != 2 || word(b, 16 * 1536 + 320) & 16 != 0 {
            return Err(bad("actual consumed UNITbit2 and bit16disabled"));
        }
        for bank in [3, 17] {
            for (offset, expected) in [(80, m), (336, vp), (464, vp)] {
                for (n, v) in expected.iter().enumerate() {
                    if word(b, bank * 1536 + offset + n * 4) != v.to_bits() {
                        return Err(bad("actual current camera VR/VP/previous"));
                    }
                }
            }
            for offset in [0, 16] {
                for (n, v) in [1920., 1080., 1. / 1920., 1. / 1080.]
                    .into_iter()
                    .enumerate()
                {
                    if word(b, bank * 1536 + offset + n * 4) != f32::to_bits(v) {
                        return Err(bad("actual current viewport"));
                    }
                }
            }
        }
        // Source baseworld is exactly identity; its inverse-transpose normal rows are VR.
        for row in 0..3 {
            for col in 0..3 {
                if word(b, 128 + row * 16 + col * 4) != m[row * 4 + col].to_bits() {
                    return Err(bad("actual terrain identity-world normal setter"));
                }
            }
            if word(b, 140 + row * 16) != 0 {
                return Err(bad("source normal padding"));
            }
        }
        for bank in [10, 24] {
            if word(b, bank * 1536 + 44) != f.seconds.to_bits()
                || b[bank * 1536..bank * 1536 + 4] != h.bytes(HostRole::Exposure)[1552..1556]
            {
                return Err(bad("actual clock/exposure setter"));
            }
        }
        if b[14 * 1536..14 * 1536 + 16] != h.bytes(HostRole::Day)[..16]
            || b[14 * 1536 + 16..14 * 1536 + 160] != *h.bytes(HostRole::SH)
            || b[15 * 1536..15 * 1536 + 48] != h.bytes(HostRole::Day)[16..64]
        {
            return Err(bad("actual profile/SH banks"));
        }
        let direction = transform([-0.434260965728, -0.737277284500, 0.517532156637, 0.], &m);
        for (n, v) in direction.iter().enumerate() {
            if word(b, 15 * 1536 + 48 + n * 4) != v.to_bits() {
                return Err(bad("actual world key direction transform"));
            }
        }
        for n in 0..43008 {
            let bank = n / 1536;
            let o = n % 1536;
            let allowed = (bank == 0 && (128..176).contains(&o))
                || (bank == 16 && (320..324).contains(&o))
                || ([3, 17].contains(&bank)
                    && [(0, 32), (80, 208), (336, 400), (464, 528)]
                        .iter()
                        .any(|(s, e)| (*s..*e).contains(&o)))
                || ([10, 24].contains(&bank) && ((0..4).contains(&o) || (44..48).contains(&o)))
                || (bank == 14 && o < 160)
                || (bank == 15 && o < 64);
            if !allowed && b[n] != self.source.banks()[n] {
                return Err(bad("mutation outside exact SourceBank45 setter fields"));
            }
        }
        let expected = if let Some(selected) = &self.selected {
            let original = selected.source();
            let selected_frame = original.controlled_frame();
            if selected_frame.ordinal != 1
                || selected_frame.seconds_bits != f.seconds.to_bits()
                || selected_frame.extent != [f.width, f.height]
                || selected_frame.view_row_major_f32_bits != f.view.map(f32::to_bits)
                || selected_frame.projection_row_major_f32_bits != f.projection.map(f32::to_bits)
                || original.unit_world_record() != h.world_unit()
                || original
                    .point_world_records(original.source_frame_index(f.seconds.to_bits())?)?
                    != h.point_frame()
            {
                return Err(bad(
                    "same authenticated selected source/frame/light template",
                ));
            }
            selected.expected_packed(f.seconds.to_bits(), &f.view)?
        } else {
            expected_lights(h)?
        };
        for (a, e) in self.light_bytes().into_iter().zip(expected.iter()) {
            if a != e {
                return Err(bad(
                    "actual finally bound Grid26 source/frame/packed data, not size-only",
                ));
            }
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Domain {
    pub revision: String,
    pub stages: Vec<terrain::StageProfile>,
    pub host_source_pins: Vec<String>,
    pub views: Vec<StorageView>,
    pub accepted_source_packets: Vec<String>,
    pub terrain_association_sha256: String,
    pub descriptor_remap_revision: String,
    pub null_images: Vec<NullSrvFixture>,
    pub disabled_mask: u32,
    pub current_world_authority: bool,
}
fn domain() -> Domain {
    Domain {
        revision: REVISION.into(),
        stages: terrain::OriginalTerrainStage::ALL
            .into_iter()
            .map(terrain::profile)
            .collect(),
        host_source_pins: HostRole::ALL
            .into_iter()
            .filter(|r| *r != HostRole::Config)
            .map(|r| r.expected().0.to_string())
            .collect(),
        views: views(),
        accepted_source_packets: packets()
            .into_iter()
            .map(|(h, _, _, _, _)| h.into())
            .collect(),
        terrain_association_sha256:
            "7381da8f880958bef30396d51c3cb631731186664b2de822475fe32ab7295ea8".into(),
        descriptor_remap_revision: terrain::REMAP_REVISION.into(),
        null_images: [30, 31, 32, 33, 39, 40, 44, 45, 46, 47, 48]
            .into_iter()
            .map(fixture)
            .collect(),
        disabled_mask: 16,
        current_world_authority: false,
    }
}
impl Domain {
    pub fn validate(&self) -> Result<(), ShaderError> {
        if *self != domain() {
            return Err(bad("static exact source/view/predicate domain"));
        }
        Ok(())
    }
}
fn fixture(slot: u32) -> NullSrvFixture {
    NullSrvFixture {
        profile: PROFILE.into(),
        original_dxbc_sha256: profile().dxbc_sha256,
        group: 1,
        binding: 32 + slot,
        original_register: format!("ps:t{slot}"),
        api: "D3D12-descriptor-table-null-SRV".into(),
        resource_is_null: true,
        dimension: match slot {
            33 => "TextureCube",
            39 | 40 => "Texture2DArray",
            45..=48 => "Texture3D",
            _ => "Texture2D",
        }
        .into(),
        format: "R32G32B32A32_FLOAT".into(),
        array_layers: if matches!(slot, 39 | 40) { 1 } else { 0 },
        mip_levels: 1,
        first_array_slice: 0,
        most_detailed_mip: 0,
        shader_component_mapping: 5768,
        plane_slice: 0,
        resource_min_lod_clamp_bits: 0,
        accepted_host_provenance_sha256: HostRole::Bank.expected().0.into(),
        rule_revision: REVISION.into(),
    }
}
pub(crate) fn validate_null(f: &NullSrvFixture) -> Result<(), ShaderError> {
    if ![30, 31, 32, 33, 39, 40, 44, 45, 46, 47, 48]
        .into_iter()
        .any(|s| *f == fixture(s))
    {
        return Err(bad("exact actual Bank45 NULL/image declarations"));
    }
    Ok(())
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LoweringReport {
    pub revision: String,
    pub raw_spirv: Vec<u8>,
    pub input_sha256: String,
    pub canonical_source_sha256: String,
    pub gate: crate::terrain_fixture::GateProof,
    pub unobserved: Vec<NullSrvReport>,
    pub matching_nulls: Vec<NullSrvReport>,
    pub output_sha256: String,
    pub original_numeric_control_unchanged: bool,
    pub native_mismatched_array_results_observed: bool,
    pub unobserved_semantics: String,
}
pub fn specialize(raw: &[u8], w: &Inputs) -> Result<(Vec<u8>, LoweringReport), ShaderError> {
    w.validate()?;
    if sha256(raw) != RAW_SHA {
        return Err(bad("whole original new URI source"));
    }
    let canonical = crate::terrain_fixture::source_uri(raw, URI, OLD_URI)?;
    let gate = crate::terrain_fixture::prove_gate(&canonical)?;
    let mut b = raw.to_vec();
    let mut unobserved = vec![];
    for slot in [30, 31, 32] {
        let (next, r) = crate::null_srv::lower_terrain_scene_unobserved(&b, &fixture(slot), w)?;
        b = next;
        unobserved.push(r);
    }
    let mut matching = vec![];
    for slot in MATCHING {
        let (next, r) = crate::null_srv::lower_checked(&b, &fixture(slot))?;
        b = next;
        matching.push(r);
    }
    let r = LoweringReport {
        revision: REVISION.into(),
        raw_spirv: raw.to_vec(),
        input_sha256: sha256(raw),
        canonical_source_sha256: sha256(&canonical),
        gate,
        unobserved,
        matching_nulls: matching,
        output_sha256: sha256(&b),
        original_numeric_control_unchanged: true,
        native_mismatched_array_results_observed: false,
        unobserved_semantics: "UNOBSERVED: actual post-setter PS CB2[20].x bit16off excludes all eight source array reads. Inert typed CopyObject values are never claimed as native mismatched-NULL zero reads; branches/math/real light loads retained.".into(),
    };
    Ok((b, r))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FragmentIdentity {
    pub schema: u32,
    pub revision: String,
    pub source: OriginalProfile,
    pub compiler: CompilerIdentity,
    pub raw_sha256: String,
    pub domain: Domain,
    pub naga_version: String,
    pub converter_revision: String,
}
impl FragmentIdentity {
    pub fn validate(&self) -> Result<(), ShaderError> {
        self.domain.validate()?;
        if self.schema != 1
            || self.revision != REVISION
            || !is_profile(&self.source)
            || self.raw_sha256 != RAW_SHA
            || self.naga_version != crate::NAGA_VERSION
            || self.converter_revision != crate::CONVERTER_REVISION
            || self.compiler.version != "vkd3d-shader 2.1"
            || self.compiler.declared_upstream_archive_sha256
                != compiler::VKD3D_SOURCE_ARCHIVE_SHA256
            || self.compiler.module_sha256.len() != 64
            || !self
                .compiler
                .module_sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(bad(
                "complete fragment source/compiler/static cache identity",
            ));
        }
        Ok(())
    }
    pub fn key(&self) -> Result<String, ShaderError> {
        self.validate()?;
        Ok(sha256(
            &serde_json::to_vec(self).map_err(|e| bad(&e.to_string()))?,
        ))
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FragmentProgram {
    pub identity: FragmentIdentity,
    pub shader: ConvertedShader,
    pub lowering: LoweringReport,
}
pub fn translate(
    s: &TerrainSources,
    c: &CompilerModule,
) -> Result<(Vec<u8>, Vec<compiler::DescriptorBinding>, String), ShaderError> {
    c.translate(&profile(), s.code(terrain::OriginalTerrainStage::Fragment))
}
fn convert_inner(
    raw: &[u8],
    w: &Inputs,
    c: &CompilerIdentity,
) -> Result<(FragmentProgram, Vec<u8>), ShaderError> {
    let identity = FragmentIdentity {
        schema: 1,
        revision: REVISION.into(),
        source: profile(),
        compiler: c.clone(),
        raw_sha256: sha256(raw),
        domain: domain(),
        naga_version: crate::NAGA_VERSION.into(),
        converter_revision: crate::CONVERTER_REVISION.into(),
    };
    identity.validate()?;
    let (b, report) = specialize(raw, w)?;
    let options = ConversionOptions {
        r32_uint_bindings: vec![],
        draw_base_instance: None,
        triangle_list_only: true,
    };
    let (mut shader, b) = crate::convert_inner(&b, &options, &views(), None, true)?;
    if shader.integer_legalization.floating_instructions_changed != 0 {
        return Err(bad("unexpected floating instruction rewrite"));
    }
    let m = naga::front::wgsl::parse_str(&shader.wgsl).map_err(|e| bad(&e.to_string()))?;
    shader.layout = crate::reflection::reflect(&m)?;
    for view in views() {
        let r = shader
            .layout
            .resources
            .iter_mut()
            .find(|r| r.group == view.group && r.binding == view.binding)
            .ok_or_else(|| bad("actual typed view reflection"))?;
        r.source_view_format = Some(format!("{:?}", view.format));
    }
    shader.input_sha256 = sha256(raw);
    Ok((
        FragmentProgram {
            identity,
            shader,
            lowering: report,
        },
        b,
    ))
}
/// Requires actual source/caller objects; summaries and serialized cache identity
/// alone never obtain the consumed-bank/current resource or geometry authority.
pub fn convert(
    raw: &[u8],
    s: &TerrainSources,
    w: &Inputs,
    c: &CompilerIdentity,
) -> Result<(FragmentProgram, Vec<u8>), ShaderError> {
    if s.identities() != domain().stages {
        return Err(bad("present original sources"));
    }
    convert_inner(raw, w, c)
}
pub fn validate(
    s: &TerrainSources,
    w: &Inputs,
    p: &FragmentProgram,
    b: &[u8],
) -> Result<(), ShaderError> {
    w.validate()?;
    p.identity.validate()?;
    if p.identity.domain != domain() || s.identities() != p.identity.domain.stages {
        return Err(bad("present source/owned consumed-bank mismatch"));
    }
    // Source-bound reconstruction, not a provisional final pin or a self-hash.
    // The exact raw program may be cached locally; it is never bundled in Git.
    let (expected, bytes) = convert_inner(&p.lowering.raw_spirv, w, &p.identity.compiler)?;
    if bytes != b
        || serde_json::to_value(expected).map_err(|e| bad(&e.to_string()))?
            != serde_json::to_value(p).map_err(|e| bad(&e.to_string()))?
    {
        return Err(bad(
            "whole raw-source->transport->final artifact reconstruction",
        ));
    }
    Ok(())
}
#[derive(Serialize, Deserialize)]
struct Payload {
    program: FragmentProgram,
    lowered: Vec<u8>,
}
#[derive(Serialize, Deserialize)]
struct Envelope {
    payload_sha256: String,
    payload: Vec<u8>,
}
pub fn load(
    directory: &Path,
    s: &TerrainSources,
    w: &Inputs,
    i: &FragmentIdentity,
) -> Result<Option<(FragmentProgram, Vec<u8>)>, ShaderError> {
    i.validate()?;
    let file = directory.join(format!("{}.json", i.key()?));
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if bytes.len() > 64 * 1024 * 1024 {
        return Err(bad("bounded local cache envelope"));
    }
    let e: Envelope = serde_json::from_slice(&bytes).map_err(|e| bad(&e.to_string()))?;
    if sha256(&e.payload) != e.payload_sha256 {
        return Err(bad("cache payload checksum"));
    }
    let p: Payload = serde_json::from_slice(&e.payload).map_err(|e| bad(&e.to_string()))?;
    if serde_json::to_value(&p.program.identity).map_err(|e| bad(&e.to_string()))?
        != serde_json::to_value(i).map_err(|e| bad(&e.to_string()))?
    {
        return Err(bad("cache identity"));
    }
    validate(s, w, &p.program, &p.lowered)?;
    Ok(Some((p.program, p.lowered)))
}
pub fn store(
    directory: &Path,
    s: &TerrainSources,
    w: &Inputs,
    p: &FragmentProgram,
    b: &[u8],
) -> Result<(), ShaderError> {
    validate(s, w, p, b)?;
    std::fs::create_dir_all(directory)?;
    let path = directory.join(format!("{}.json", p.identity.key()?));
    let payload = serde_json::to_vec(&Payload {
        program: p.clone(),
        lowered: b.to_vec(),
    })
    .map_err(|e| bad(&e.to_string()))?;
    let bytes = serde_json::to_vec(&Envelope {
        payload_sha256: sha256(&payload),
        payload,
    })
    .map_err(|e| bad(&e.to_string()))?;
    if path.exists() {
        let (a, old) =
            load(directory, s, w, &p.identity)?.ok_or_else(|| bad("cache disappeared"))?;
        if old != b
            || serde_json::to_value(a).map_err(|e| bad(&e.to_string()))?
                != serde_json::to_value(p).map_err(|e| bad(&e.to_string()))?
        {
            return Err(bad("immutable cache differs"));
        }
        return Ok(());
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| bad("cache clock"))?
        .as_nanos();
    let temp = directory.join(format!(".{}-{nonce}.tmp", std::process::id()));
    let result = (|| {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
        match std::fs::hard_link(&temp, &path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                load(directory, s, w, &p.identity)?.ok_or_else(|| bad("cache publication race"))?;
                Ok(())
            }
            Err(e) => Err(e.into()),
        }
    })();
    let _ = std::fs::remove_file(temp);
    result
}
#[derive(Clone, Debug, Serialize)]
pub struct PairReceipt {
    pub revision: String,
    pub key: String,
    pub vertex_sha256: String,
    pub fragment_key: String,
    pub matching_varyings: usize,
    pub geometry: crate::terrain::GeometryAbi,
    pub original_source_dimension: String,
    pub native_domain_cycle_authority: bool,
    pub current_resource_or_raster_authority: bool,
}
pub fn link(
    s: &TerrainSources,
    w: &Inputs,
    v: &TerrainProgram,
    vb: &[u8],
    p: &FragmentProgram,
    pb: &[u8],
) -> Result<PairReceipt, ShaderError> {
    terrain::validate_composed_vertex(s, v, vb)?;
    validate(s, w, p, pb)?;
    if p.shader.layout.resources.iter().any(|r| r.group == 2) {
        return Err(bad(
            "OUR geometry group2 collides with complete original PS reflection",
        ));
    }
    let count = crate::reflection::validate_vertex_fragment_pair(&v.layout, &p.shader.layout)?;
    if count != 4 {
        return Err(bad("four original terrain perspective varyings"));
    }
    let fk = p.identity.key()?;
    let key = sha256(
        &serde_json::to_vec(&(PAIR_REVISION, &v.spirv_sha256, &fk, domain()))
            .map_err(|e| bad(&e.to_string()))?,
    );
    Ok(PairReceipt{revision:PAIR_REVISION.into(),key,vertex_sha256:v.spirv_sha256.clone(),fragment_key:fk,matching_varyings:count,geometry:v.geometry.clone(),original_source_dimension:"3_CONTROL_POINT_PATCHLIST -> exact fixed-factor1 original VS/DS math with EXPLICIT separately owned domain/cycle bits".into(),native_domain_cycle_authority:false,current_resource_or_raster_authority:false})
}

#[cfg(test)]
#[path = "terrain_scene_tests.rs"]
mod tests;
