//! Immutable captured-output playback, separate from original program execution.
//! No filesystem, clock, camera, trajectory or renderer defaults exist here.
use crate::{Error, Result, fail};
use d2r_assets::source::AssetBytes;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::Arc,
};

#[derive(Debug, Clone)]
pub struct ByteView {
    data: AssetBytes,
    range: Range<usize>,
}
impl ByteView {
    pub fn new(data: AssetBytes, range: Range<usize>) -> Result<Self> {
        if range.start > range.end || range.end > data.bytes().len() {
            return fail("captured byte range out of bounds");
        }
        Ok(Self { data, range })
    }
    pub fn bytes(&self) -> &[u8] {
        &self.data.bytes()[self.range.clone()]
    }
    pub fn backing(&self) -> &AssetBytes {
        &self.data
    }
    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpectedFile {
    pub key: String,
    pub sha256: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordingManifest {
    pub schema: u32,
    pub profile: String,
    pub provenance: String,
    pub limitations: Vec<String>,
    pub original_source: ExpectedFile,
    pub files: Vec<ExpectedFile>,
    pub ribbon_channel: String,
    pub light_channel: String,
    /// Exact captured absolute names -> declared snapshot keys. No basename/path guessing.
    pub path_bindings: BTreeMap<String, String>,
}
#[derive(Debug)]
pub struct RecordingSnapshot {
    manifest: RecordingManifest,
    identity: AssetBytes,
    files: BTreeMap<String, AssetBytes>,
}
impl RecordingSnapshot {
    pub fn new(identity: AssetBytes, inputs: Vec<AssetBytes>) -> Result<Arc<Self>> {
        let manifest: RecordingManifest =
            serde_json::from_slice(identity.bytes()).map_err(|e| Error(e.to_string()))?;
        if manifest.schema != 1
            || manifest.profile != "captured-effect-playback-v1"
            || manifest.provenance != "derived-capture-qualified-host"
            || manifest.limitations.is_empty()
        {
            return fail("unqualified recording profile/provenance");
        }
        let valid_key = |key: &str| !key.is_empty() && !key.contains('\0');
        if !valid_key(&manifest.original_source.key) {
            return fail("invalid original source key");
        }
        let mut expected_keys = BTreeSet::new();
        expected_keys.insert(manifest.original_source.key.as_str());
        let mut derived_keys = BTreeSet::new();
        for expected in &manifest.files {
            if !valid_key(&expected.key) {
                return fail("invalid expected snapshot key");
            }
            if !expected_keys.insert(expected.key.as_str()) {
                return fail("duplicate expected key or original source collision");
            }
            derived_keys.insert(expected.key.as_str());
        }
        let mut files = BTreeMap::new();
        for input in inputs {
            if !valid_key(input.original_path()) {
                return fail("invalid input snapshot key");
            }
            if files
                .insert(input.original_path().to_string(), input)
                .is_some()
            {
                return fail("duplicate snapshot key");
            }
        }
        let actual_keys: BTreeSet<&str> = files.keys().map(String::as_str).collect();
        if actual_keys != expected_keys {
            return fail("snapshot input key set differs from declared distinct key set");
        }
        let original = files
            .get(&manifest.original_source.key)
            .ok_or_else(|| Error("original source input absent".into()))?;
        if original.sha256_hex() != manifest.original_source.sha256 {
            return fail("original source hash mismatch");
        }
        for expected in &manifest.files {
            let value = files
                .get(&expected.key)
                .ok_or_else(|| Error(format!("snapshot input absent: {}", expected.key)))?;
            if value.sha256_hex() != expected.sha256 {
                return fail("snapshot hash mismatch");
            }
        }
        for (captured_path, target) in &manifest.path_bindings {
            if !valid_key(captured_path) || !valid_key(target) {
                return fail("invalid captured path binding");
            }
            // A binding is either one declared derived file or one complete
            // declared draw folder. Directory names are namespaces, not files;
            // all three mandatory packet keys must be present and hash-verified.
            let file_binding = derived_keys.contains(target.as_str());
            let draw_folder_binding = ["mesh-preview.d12", "samplers.d12", "textures.d12"]
                .iter()
                .all(|name| derived_keys.contains(format!("{target}/{name}").as_str()));
            if !file_binding && !draw_folder_binding {
                return fail(
                    "captured path binding target is not a declared file or complete draw folder",
                );
            }
        }
        Ok(Arc::new(Self {
            manifest,
            identity,
            files,
        }))
    }
    pub fn identity(&self) -> &AssetBytes {
        &self.identity
    }
    pub fn manifest(&self) -> &RecordingManifest {
        &self.manifest
    }
    pub fn get(&self, key: &str) -> Result<AssetBytes> {
        self.files
            .get(key)
            .cloned()
            .ok_or_else(|| Error(format!("snapshot key absent: {key}")))
    }
    pub fn recorded_path(&self, path: &str) -> Result<&str> {
        self.manifest
            .path_bindings
            .get(path)
            .map(String::as_str)
            .ok_or_else(|| Error("captured path has no explicit snapshot binding".into()))
    }
}
struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}
impl<'a> Reader<'a> {
    fn new(b: &'a [u8]) -> Self {
        Self { b, at: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self
            .at
            .checked_add(n)
            .ok_or_else(|| Error("packet offset overflow".into()))?;
        let out = self
            .b
            .get(self.at..end)
            .ok_or_else(|| Error("captured packet truncated".into()))?;
        self.at = end;
        Ok(out)
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_bits(self.u32()?))
    }
    fn string(&mut self) -> Result<String> {
        let n = self.u32()? as usize;
        if n > 32768 {
            return fail("captured string length bound");
        }
        String::from_utf8(self.take(n)?.to_vec()).map_err(|e| Error(e.to_string()))
    }
    fn done(&self) -> Result<()> {
        if self.at != self.b.len() {
            return fail("captured packet trailing data");
        }
        Ok(())
    }
}
#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub record: ByteView,
    pub position_bits: [u32; 4],
    pub scale_bits: [u32; 4],
    pub orientation_bits: [u32; 4],
    pub raw: ByteView,
    pub enabled: u32,
}
#[derive(Debug, Clone)]
pub struct CapturedDraw {
    pub part: u32,
    pub additive: bool,
    pub frames: Vec<CapturedFrame>,
    pub fps: f32,
    pub original_vs: ByteView,
    pub original_ps: ByteView,
    pub material_words: [u32; 28],
    pub physical_exposure: u32,
    pub samplers: ByteView,
    pub textures: ByteView,
    pub packet_identity: AssetBytes,
    pub source_billboard: bool,
    pub camera_axis_stream: Option<ByteView>,
}
fn view(data: &AssetBytes, start: usize, len: usize) -> Result<ByteView> {
    ByteView::new(
        data.clone(),
        start
            ..start
                .checked_add(len)
                .ok_or_else(|| Error("view overflow".into()))?,
    )
}
impl CapturedDraw {
    fn read(snapshot: &RecordingSnapshot, folder: &str, part: u32, additive: bool) -> Result<Self> {
        let packet_identity = snapshot.get(&format!("{folder}/mesh-preview.d12"))?;
        let mut r = Reader::new(packet_identity.bytes());
        if r.take(8)? != b"D2ICE001" {
            return fail("unsupported captured mesh packet");
        }
        let count = r.u32()? as usize;
        let fps = r.f32()?;
        if !(2..=600).contains(&count) || fps != 60. {
            return fail("unsupported captured frame count/rate");
        }
        let n = r.u32()? as usize;
        if n == 0 || n > 1024 * 1024 {
            return fail("original VS length bound");
        }
        let mut original_vs = view(&packet_identity, r.at, n)?;
        r.take(n)?;
        let n = r.u32()? as usize;
        if n == 0 || n > 1024 * 1024 {
            return fail("original PS length bound");
        }
        let mut original_ps = view(&packet_identity, r.at, n)?;
        r.take(n)?;
        let mut material_words = [0; 28];
        for word in &mut material_words {
            *word = r.u32()?;
        }
        let physical_exposure = r.u32()?;
        let mut frames = Vec::with_capacity(count);
        for _ in 0..count {
            let start = r.at;
            let mut words = [0; 12];
            for word in &mut words {
                *word = r.u32()?;
            }
            let raw = view(&packet_identity, r.at, 256)?;
            r.take(256)?;
            let enabled = r.u32()?;
            frames.push(CapturedFrame {
                record: view(&packet_identity, start, 308)?,
                position_bits: words[..4].try_into().unwrap(),
                scale_bits: words[4..8].try_into().unwrap(),
                orientation_bits: words[8..].try_into().unwrap(),
                raw,
                enabled,
            });
        }
        r.done()?;
        let samplers = snapshot.get(&format!("{folder}/samplers.d12"))?;
        let mut s = Reader::new(samplers.bytes());
        if s.take(8)? != b"D2SAMP01" {
            return fail("unknown captured sampler schema");
        }
        let a = s.u32()?;
        if ![1, 2, 4, 8, 16].contains(&a) {
            return fail("unsupported sampler anisotropy");
        }
        for _ in 0..8 {
            if ![1, 3].contains(&s.u32()?) {
                return fail("unsupported sampler address mode");
            }
        }
        s.done()?;
        let textures = snapshot.get(&format!("{folder}/textures.d12"))?;
        let mut t = Reader::new(textures.bytes());
        for _ in 0..10 {
            let path = t.string()?;
            if !path.is_empty() {
                snapshot.get(snapshot.recorded_path(&path)?)?;
            }
        }
        t.done()?;
        let source_billboard = if let Some(packet) = snapshot
            .files
            .get(&format!("{folder}/billboard-source.d12"))
        {
            let mut r = Reader::new(packet.bytes());
            if r.take(8)? != b"D2NVB101" || r.u32()? as usize != count {
                return fail("unknown source billboard override");
            }
            let n = r.u32()? as usize;
            if n == 0 || n > 1024 * 1024 {
                return fail("billboard VS bound");
            }
            original_vs = view(packet, r.at, n)?;
            r.take(n)?;
            let n = r.u32()? as usize;
            if n == 0 || n > 1024 * 1024 {
                return fail("billboard PS bound");
            }
            original_ps = view(packet, r.at, n)?;
            r.take(n)?;
            r.done()?;
            true
        } else {
            false
        };
        let camera_axis_stream = if let Some(packet) = snapshot
            .files
            .get(&format!("{folder}/source-camera-axis.d12"))
        {
            let mut r = Reader::new(packet.bytes());
            if r.take(8)? != b"D2CAM001" || r.u32()? as usize != count {
                return fail("unknown camera axis stream");
            }
            let bytes = view(packet, r.at, count * 20)?;
            r.take(count * 20)?;
            r.done()?;
            Some(bytes)
        } else {
            None
        };
        Ok(Self {
            part,
            additive,
            frames,
            fps,
            original_vs,
            original_ps,
            material_words,
            physical_exposure,
            samplers: view(&samplers, 0, samplers.bytes().len())?,
            textures: view(&textures, 0, textures.bytes().len())?,
            packet_identity,
            source_billboard,
            camera_axis_stream,
        })
    }
}
/// Exact host interchange geometry, not the renderer's separate VFX76 layout.
#[derive(Debug, Clone)]
pub struct CapturedMeshPart {
    pub name: String,
    pub texture_names: [String; 3],
    pub vertex_count: u32,
    pub index_count: u32,
    pub vertices64: ByteView,
    pub indices32: ByteView,
}
pub const HOST_VERTEX64_ATTRIBUTES: [(&str, usize, usize); 5] = [
    ("position_f32", 0, 3),
    ("normal_f32", 12, 3),
    ("uv_f32", 24, 2),
    ("joints_u32", 32, 4),
    ("weights_f32", 48, 4),
];
/// Geometry parts of a D2NATIVE packet / draws of a prepared bundle (was 512, package.py's
/// AUTHORED policy, not a source value). AUTHORED bound: the prepared cast packs (packaging) of large programs such as the
/// Meteor target indicator exceed 512 parts. The D2FXSC01 scene reader keeps its own 512 bound.
pub const CAPTURED_PART_LIMIT: usize = 4096;
/// Product scene-composition588 public wrapper (identical line), used by map particles 887.
pub fn read_captured_geometry(data:&AssetBytes)->Result<Vec<CapturedMeshPart>>{geometry(data)}
fn geometry(data: &AssetBytes) -> Result<Vec<CapturedMeshPart>> {
    let mut r = Reader::new(data.bytes());
    if r.take(8)? != b"D2NATIVE" || r.u32()? != 1 {
        return fail("unknown capture geometry packet");
    }
    let count = r.u32()?;
    if count as usize > CAPTURED_PART_LIMIT || r.u32()? != 1 || r.u32()? != 1 {
        return fail("only recorded static one-bone geometry supported");
    }
    r.f32()?;
    r.f32()?;
    r.string()?;
    r.string()?;
    let bytes = u64::from_le_bytes(r.take(8)?.try_into().unwrap());
    if bytes != 64 {
        return fail("capture geometry matrix bytes");
    }
    r.take(64)?;
    let mut parts = Vec::new();
    for _ in 0..count {
        let name = r.string()?;
        let texture_names = [r.string()?, r.string()?, r.string()?];
        let vertex_count = r.u32()?;
        let index_count = r.u32()?;
        if r.u32()? != 0
            || vertex_count > 1_000_000
            || index_count > 3_000_000
            || index_count % 3 != 0
        {
            return fail("unsupported captured mesh shape");
        }
        let vertices64 = view(data, r.at, vertex_count as usize * 64)?;
        r.take(vertex_count as usize * 64)?;
        let indices32 = view(data, r.at, index_count as usize * 4)?;
        for bytes in r.take(index_count as usize * 4)?.chunks_exact(4) {
            if u32::from_le_bytes(bytes.try_into().unwrap()) >= vertex_count {
                return fail("captured mesh index out of bounds");
            }
        }
        parts.push(CapturedMeshPart {
            name,
            texture_names,
            vertex_count,
            index_count,
            vertices64,
            indices32,
        });
    }
    r.done()?;
    Ok(parts)
}
#[derive(Debug)]
pub struct RecordedScene {
    snapshot: Arc<RecordingSnapshot>,
    scene_identity: AssetBytes,
    geometry_packet: AssetBytes,
    mesh_parts: Vec<CapturedMeshPart>,
    duration: f32,
    bounds_bits: [u32; 6],
    draws: Vec<CapturedDraw>,
}
#[derive(Debug, Clone, Copy)]
pub struct ClockInput {
    pub absolute_scene_time: f32,
    pub effect_local_age: f32,
}
#[derive(Debug, Clone, Copy)]
pub enum PlaybackPolicy {
    Finite,
    ClampCapturedEnd,
    RepeatCaptured { loop_start: f32 },
}
#[derive(Debug, Clone)]
pub struct EmitterSnapshot {
    pub transform_bits: [u32; 16],
    pub basis_id: String,
    pub placement_provenance: String,
    pub owner: u64,
    pub session: u64,
    pub generation: u64,
    pub tick: u64,
}
#[derive(Debug, Clone)]
pub struct SampledDraw {
    pub source_frame: usize,
    pub frame: CapturedFrame,
    pub part: u32,
    pub additive: bool,
    pub original_vs: ByteView,
    pub original_ps: ByteView,
    pub material_words: [u32; 28],
    pub physical_exposure: u32,
    pub samplers: ByteView,
    pub textures: ByteView,
    pub source_billboard: bool,
    pub camera_axis_record: Option<ByteView>,
}
#[derive(Debug, Clone)]
pub struct SceneSample {
    pub snapshot: Arc<RecordingSnapshot>,
    pub clocks: ClockInput,
    pub source_sample_time: Option<f32>,
    pub emitter: Arc<EmitterSnapshot>,
    pub draws: Vec<SampledDraw>,
    pub ribbon_channel: ChannelState,
    pub light_channel: ChannelState,
    pub full_live_vm: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelState {
    AbsentFromSelectedRecording,
    UnsupportedUnvalidatedPacket,
}
impl RecordedScene {
    pub fn snapshot(&self) -> &Arc<RecordingSnapshot> {
        &self.snapshot
    }
    pub fn scene_identity(&self) -> &AssetBytes {
        &self.scene_identity
    }
    pub fn geometry_packet(&self) -> &AssetBytes {
        &self.geometry_packet
    }
    pub fn mesh_parts(&self) -> &[CapturedMeshPart] {
        &self.mesh_parts
    }
    pub fn duration(&self) -> f32 {
        self.duration
    }
    pub fn bounds_bits(&self) -> [u32; 6] {
        self.bounds_bits
    }
    pub fn draws(&self) -> &[CapturedDraw] {
        &self.draws
    }
    pub fn read(
        snapshot: Arc<RecordingSnapshot>,
        scene_key: &str,
        geometry_key: &str,
    ) -> Result<Self> {
        let scene_identity = snapshot.get(scene_key)?;
        let geometry_packet = snapshot.get(geometry_key)?;
        let mesh_parts = geometry(&geometry_packet)?;
        let mut r = Reader::new(scene_identity.bytes());
        if r.take(8)? != b"D2FXSC01" {
            return fail("unknown captured scene schema");
        }
        let count = r.u32()? as usize;
        let duration = r.f32()?;
        if count > 512 || !duration.is_finite() || duration <= 0. || duration > 10. {
            return fail("captured scene bounds");
        }
        let mut bounds_bits = [0; 6];
        for x in &mut bounds_bits {
            *x = r.u32()?;
            if !f32::from_bits(*x).is_finite() {
                return fail("nonfinite capture bounds");
            }
        }
        let mut draws = Vec::with_capacity(count);
        for _ in 0..count {
            let part = r.u32()?;
            if part as usize >= mesh_parts.len() {
                return fail("captured geometry part missing");
            }
            let additive = r.u32()? != 0;
            let folder = r.string()?;
            let key = snapshot.recorded_path(&folder)?;
            draws.push(CapturedDraw::read(&snapshot, key, part, additive)?);
        }
        r.done()?;
        Ok(Self {
            snapshot,
            scene_identity,
            geometry_packet,
            mesh_parts,
            duration,
            bounds_bits,
            draws,
        })
    }
    pub fn sample(
        &self,
        clocks: ClockInput,
        policy: PlaybackPolicy,
        emitter: Arc<EmitterSnapshot>,
    ) -> Result<SceneSample> {
        if !clocks.absolute_scene_time.is_finite()
            || !clocks.effect_local_age.is_finite()
            || clocks.absolute_scene_time < 0.
            || clocks.effect_local_age < 0.
        {
            return fail("explicit nonnegative finite scene/effect clocks required");
        }
        if emitter.basis_id.is_empty()
            || emitter.placement_provenance.is_empty()
            || emitter
                .transform_bits
                .iter()
                .any(|v| !f32::from_bits(*v).is_finite())
        {
            return fail("explicit finite emitter transform/basis/provenance required");
        }
        let age = clocks.effect_local_age;
        let sample = match policy {
            PlaybackPolicy::Finite => {
                if age >= self.duration {
                    None
                } else {
                    Some(age)
                }
            }
            PlaybackPolicy::ClampCapturedEnd => Some(age),
            PlaybackPolicy::RepeatCaptured { loop_start } => {
                if !loop_start.is_finite() || loop_start < 0. || loop_start >= self.duration {
                    return fail("explicit capture loop invalid");
                }
                Some(if loop_start == 0. {
                    age % self.duration
                } else if age < self.duration {
                    age
                } else {
                    loop_start + (age - self.duration) % (self.duration - loop_start)
                })
            }
        };
        let mut draws = Vec::new();
        if let Some(time) = sample {
            for d in &self.draws {
                let frame_position = time * d.fps;
                if !frame_position.is_finite() || frame_position >= u32::MAX as f32 {
                    return fail("capture frame arithmetic exceeds frozen sampler domain");
                }
                let source_frame = (frame_position as usize).min(d.frames.len() - 1);
                let camera_axis_record = d
                    .camera_axis_stream
                    .as_ref()
                    .map(|stream| {
                        view(stream.backing(), stream.range.start + source_frame * 20, 20)
                    })
                    .transpose()?;
                draws.push(SampledDraw {
                    source_frame,
                    frame: d.frames[source_frame].clone(),
                    part: d.part,
                    additive: d.additive,
                    original_vs: d.original_vs.clone(),
                    original_ps: d.original_ps.clone(),
                    material_words: d.material_words,
                    physical_exposure: d.physical_exposure,
                    samplers: d.samplers.clone(),
                    textures: d.textures.clone(),
                    source_billboard: d.source_billboard,
                    camera_axis_record,
                });
            }
        }
        let channel = |name: &str| {
            if name == "absent-from-selected-recording" {
                ChannelState::AbsentFromSelectedRecording
            } else {
                ChannelState::UnsupportedUnvalidatedPacket
            }
        };
        Ok(SceneSample {
            snapshot: Arc::clone(&self.snapshot),
            clocks,
            source_sample_time: sample,
            emitter,
            draws,
            ribbon_channel: channel(&self.snapshot.manifest.ribbon_channel),
            light_channel: channel(&self.snapshot.manifest.light_channel),
            full_live_vm: false,
        })
    }
}
#[derive(Debug, Clone)]
pub struct SequenceLayer {
    pub stage: Stage,
    pub effect_id: String,
    pub position_bits: [u32; 3],
    pub rotation_bits: [u32; 4],
    pub scale_bits: [u32; 3],
    pub flight_pitch_bits: u32,
}
#[derive(Debug, Clone)]
pub struct RecordedSequence {
    pub identity: AssetBytes,
    pub name: String,
    pub actor: String,
    pub cast_clip: String,
    pub idle_clip: String,
    pub socket: u32,
    pub socket_inverse_bits: [u32; 16],
    pub socket_offset_bits: [u32; 3],
    pub timeline: PhaseTimeline,
    pub speed_bits: u32,
    pub layers: Vec<SequenceLayer>,
}
impl RecordedSequence {
    pub fn read(identity: AssetBytes) -> Result<Self> {
        let mut r = Reader::new(identity.bytes());
        if r.take(8)? != b"D2SEQ002" {
            return fail("unsupported sequence schema/extensions");
        }
        let name = r.string()?;
        let actor = r.string()?;
        let cast_clip = r.string()?;
        let idle_clip = r.string()?;
        let socket = r.u32()?;
        let mut socket_inverse_bits = [0; 16];
        for v in &mut socket_inverse_bits {
            *v = r.u32()?;
        }
        let mut socket_offset_bits = [0; 3];
        for v in &mut socket_offset_bits {
            *v = r.u32()?;
        }
        let timeline = PhaseTimeline {
            release: r.f32()?,
            cast: r.f32()?,
            travel: r.f32()?,
            impact: r.f32()?,
            persistent: r.f32()?,
            cycle: r.f32()?,
        };
        timeline.validate()?;
        let speed_bits = r.u32()?;
        let count = r.u32()?;
        if count == 0 || count > 16 {
            return fail("sequence layer count");
        }
        let mut layers = Vec::new();
        for _ in 0..count {
            let stage = match r.u32()? {
                0 => Stage::Cast,
                1 => Stage::Projectile,
                2 => Stage::Impact,
                3 => Stage::Persistent,
                4 => Stage::Burst,
                _ => return fail("unsupported D2SEQ002 stage"),
            };
            let effect_id = r.string()?;
            if effect_id.len() != 12
                || !effect_id
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return fail("sequence effect identity");
            }
            let mut position_bits = [0; 3];
            for v in &mut position_bits {
                *v = r.u32()?;
            }
            let mut rotation_bits = [0; 4];
            for v in &mut rotation_bits {
                *v = r.u32()?;
            }
            let mut scale_bits = [0; 3];
            for v in &mut scale_bits {
                *v = r.u32()?;
            }
            let flight_pitch_bits = r.u32()?;
            layers.push(SequenceLayer {
                stage,
                effect_id,
                position_bits,
                rotation_bits,
                scale_bits,
                flight_pitch_bits,
            });
        }
        r.done()?;
        if socket_inverse_bits
            .iter()
            .chain(&socket_offset_bits)
            .chain(std::iter::once(&speed_bits))
            .chain(layers.iter().flat_map(|l| {
                l.position_bits
                    .iter()
                    .chain(&l.rotation_bits)
                    .chain(&l.scale_bits)
                    .chain(std::iter::once(&l.flight_pitch_bits))
            }))
            .any(|v| !f32::from_bits(*v).is_finite())
        {
            return fail("nonfinite captured sequence value");
        }
        Ok(Self {
            identity,
            name,
            actor,
            cast_clip,
            idle_clip,
            socket,
            socket_inverse_bits,
            socket_offset_bits,
            timeline,
            speed_bits,
            layers,
        })
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Cast,
    Projectile,
    Impact,
    Persistent,
    Burst,
    Target,
    Ground,
}
#[derive(Debug, Clone, Copy)]
pub struct PhaseTimeline {
    pub release: f32,
    pub cast: f32,
    pub travel: f32,
    pub impact: f32,
    pub persistent: f32,
    pub cycle: f32,
}
#[derive(Debug, Clone, Copy)]
pub struct PhaseMoment {
    pub active: bool,
    pub age: f32,
}
impl PhaseTimeline {
    pub fn validate(&self) -> Result<()> {
        let v = [
            self.release,
            self.cast,
            self.travel,
            self.impact,
            self.persistent,
            self.cycle,
        ];
        if v.iter().any(|v| !v.is_finite() || *v < 0.)
            || self.cast <= 0.
            || self.release > self.cast
            || self.travel <= 0.
            || self.cycle
                <= self
                    .cast
                    .max(self.release + self.travel + self.impact)
                    .max(self.release + self.persistent)
        {
            return fail("invalid explicit authored phase timeline");
        }
        Ok(())
    }
    pub fn local(&self, elapsed: f32) -> Result<f32> {
        self.validate()?;
        if !elapsed.is_finite() {
            return fail("nonfinite sequence elapsed");
        }
        Ok(elapsed.max(0.) % self.cycle)
    }
    pub fn at(&self, stage: Stage, local: f32) -> Result<PhaseMoment> {
        self.validate()?;
        if !local.is_finite() || local < 0. {
            return fail("invalid explicit local sequence time");
        }
        let (start, end) = match stage {
            Stage::Cast => (0., self.cast),
            Stage::Projectile | Stage::Target => (self.release, self.release + self.travel),
            Stage::Impact => (
                self.release + self.travel,
                self.release + self.travel + self.impact,
            ),
            Stage::Persistent => (self.release, self.release + self.persistent),
            Stage::Burst => (self.release, self.release + self.impact),
            Stage::Ground => (
                self.release + self.travel,
                self.release + self.travel + self.persistent,
            ),
        };
        Ok(PhaseMoment {
            active: local >= start && local < end,
            age: (local - start).max(0.),
        })
    }
    /// Corrected100 source-world capture owns movement/stop/children; no second host trajectory.
    pub fn captured_lifecycle(&self, local: f32, source_duration: f32) -> Result<PhaseMoment> {
        self.validate()?;
        if !local.is_finite() || !source_duration.is_finite() || source_duration <= 0. {
            return fail("invalid capture lifetime");
        }
        let age = local - self.release;
        Ok(PhaseMoment {
            active: age >= 0. && age < source_duration,
            age: age.max(0.),
        })
    }
}
