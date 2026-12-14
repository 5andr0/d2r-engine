//! Whole original Terrain PS under the unchanged, owned Native08 bank fixture.
//! UNOBSERVED array results are not D3D12 NULL values. No raster/world permit.
use crate::{
    ConversionOptions, ConvertedShader, ShaderError,
    compiler::{self, CompilerIdentity, CompilerModule, OriginalProfile, Stage},
    lower::{Instruction, parse},
    null_srv::{NullSrvFixture, NullSrvReport},
    sha256,
    terrain::{self, TerrainProgram, TerrainSources},
    terrain_pixel::{self, NativeTerrainInputs, RequiredNullReport},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::Path,
    sync::Arc,
};
pub const PROFILE: &str = "original-terrain0-native08-bank16off-v1";
pub const REVISION: &str =
    "terrain-native08-unchanged-bank-unobserved-arrays-and-compatible-null-v1";
pub const PAIR_REVISION: &str = "terrain402-native08-bank16off-source-component-pair-v1";
pub const RAW_SHA: &str = "d174a92c9d2d3c9703051aadbdfadcc4e17d3e47f93377ae49a7e0315c4bebcb";
pub const BANK_SHA: &str = "0a3ba5b95f758c023dfc806e063cf2b2278c7068db259b3832050fbf06fe0106";
pub const PS_BANK2_SHA: &str = "80422bc3d307b4a25bdafcc84ac7fb01cb55a09810e8b0f37bb12e0edb5c48ca";
const OLD_URI: &str = "d2rvs://original-terrain0-pixel-source-v1/ps.dxbc";
const URI: &str = "d2rvs://original-terrain0-native08-bank16off-v1/ps.dxbc";
const MATCHING: [u32; 7] = [33, 40, 44, 45, 46, 47, 48];
fn bad(s: &str) -> ShaderError {
    ShaderError::Unsupported(format!("Terrain native08 exact bank fixture: {s}"))
}
pub fn profile() -> OriginalProfile {
    let mut p = terrain::fragment_profile();
    p.identity = PROFILE.into();
    p
}
pub fn is_profile(p: &OriginalProfile) -> bool {
    *p == profile()
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Domain {
    pub revision: String,
    pub stages: Vec<terrain::StageProfile>,
    pub packet_sha256: String,
    pub host_sha256: String,
    pub bank_sha256: String,
    pub ps_bank2_sha256: String,
    pub consumed_flag_word: u32,
    pub disabled_mask: u32,
    pub unchanged_owned_bank_upload_required: bool,
    pub current_world_authority: bool,
}
fn domain() -> Domain {
    Domain {
        revision: REVISION.into(),
        stages: terrain::OriginalTerrainStage::ALL
            .into_iter()
            .map(terrain::profile)
            .collect(),
        packet_sha256: terrain_pixel::PACKET_SHA.into(),
        host_sha256: terrain_pixel::HOST_SHA.into(),
        bank_sha256: BANK_SHA.into(),
        ps_bank2_sha256: PS_BANK2_SHA.into(),
        consumed_flag_word: 0,
        disabled_mask: 16,
        unchanged_owned_bank_upload_required: true,
        current_world_authority: false,
    }
}
impl Domain {
    pub fn validate(&self) -> Result<(), ShaderError> {
        if *self != domain() {
            return Err(bad("exact source/packet/unchanged consumed-bank domain"));
        }
        Ok(())
    }
}
/// No Deserialize/default/summary constructor. Retain this owner through actual
/// upload and latest use; byte validation alone is not a GPU allocation lease.
pub struct Inputs {
    native: NativeTerrainInputs,
    packet: Arc<[u8]>,
}
impl Inputs {
    pub fn seal(
        s: &TerrainSources,
        packet: Arc<[u8]>,
        host: Arc<[u8]>,
    ) -> Result<Self, ShaderError> {
        let native = NativeTerrainInputs::seal(Arc::clone(&packet), host, s)?;
        let w = Self { native, packet };
        w.validate()?;
        Ok(w)
    }
    pub fn domain(&self) -> Domain {
        domain()
    }
    pub fn banks(&self) -> &[u8] {
        &self.packet[24..43032]
    }
    pub fn vertices(&self) -> &[u8] {
        &self.packet[43032..46420]
    }
    pub fn indices(&self) -> &[u8] {
        &self.packet[46420..48820]
    }
    pub fn shared_packet_bytes(&self) -> Arc<[u8]> {
        Arc::clone(&self.packet)
    }
    pub fn validate_consumed_banks(&self, actual: &[u8]) -> Result<(), ShaderError> {
        self.validate()?;
        if actual != self.banks() {
            return Err(bad(
                "actual same-draw upload must be these unchanged owned banks, not a setter-mutated bank",
            ));
        }
        bank_guard(actual)
    }
    pub(crate) fn validate(&self) -> Result<(), ShaderError> {
        let s = self.native.summary();
        if (
            s.bank_offset,
            s.vertex_offset,
            s.index_offset,
            s.vertices,
            s.retained_part_indices,
        ) != (24, 43032, 46420, 121, 600)
            || s.packet_sha256 != terrain_pixel::PACKET_SHA
            || s.host_sha256 != terrain_pixel::HOST_SHA
            || s.stages != domain().stages
        {
            return Err(bad("actual Native08 seal and complete source version"));
        }
        bank_guard(self.banks())
    }
}
fn bank_guard(b: &[u8]) -> Result<(), ShaderError> {
    if b.len() != 43008 {
        return Err(bad("full28x1536 consumed-bank extent"));
    }
    let at = 16 * 1536 + 20 * 16;
    let flag = u32::from_le_bytes(b[at..at + 4].try_into().map_err(|_| bad("flag word"))?);
    if flag & 16 != 0
        || flag != 0
        || sha256(b) != BANK_SHA
        || sha256(&b[16 * 1536..17 * 1536]) != PS_BANK2_SHA
    {
        return Err(bad(
            "actual unchanged PS CB2[20].x bit16 disabled, whole bank identity required",
        ));
    }
    Ok(())
}
fn words(s: &str) -> Vec<u32> {
    let mut b = s.as_bytes().to_vec();
    b.push(0);
    while b.len() % 4 != 0 {
        b.push(0)
    }
    b.chunks_exact(4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        .collect()
}
pub(crate) fn source_uri(bytes: &[u8], from: &str, to: &str) -> Result<Vec<u8>, ShaderError> {
    let (mut h, mut ins) = parse(bytes)?;
    let mut count = 0;
    for i in &mut ins {
        if i.op == 7 {
            if i.args.first() != Some(&1) || i.args[1..] != words(from) {
                return Err(bad("sole exact same-ID source URI"));
            }
            let mut a = vec![1];
            a.extend(words(to));
            i.args = a;
            count += 1;
        }
    }
    if count != 1 {
        return Err(bad("exact one source-name string, no URI guessing"));
    }
    for i in ins {
        i.emit(&mut h)
    }
    Ok(h.into_iter().flat_map(u32::to_le_bytes).collect())
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FetchSite {
    pub block: u32,
    pub result: u32,
    pub binding: u32,
    pub operands: Vec<u32>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct GateProof {
    pub entry: u32,
    pub condition: u32,
    pub disabled_mask: u32,
    pub false_edge: u32,
    pub merge: u32,
    pub blocks: usize,
    pub false_reachable: usize,
    pub unobserved: Vec<FetchSite>,
}
/// Mechanical source CFG check. Full raw hash is checked before this proof;
/// this independently checks actual gate chain/resource uses/reachability.
pub(crate) fn prove_gate(raw: &[u8]) -> Result<GateProof, ShaderError> {
    if sha256(raw) != terrain_pixel::RAW_PIXEL_SHA {
        return Err(bad("whole canonical original pixel source"));
    }
    prove_gate_structure(raw)
}
fn prove_gate_structure(raw: &[u8]) -> Result<GateProof, ShaderError> {
    let (_, ins) = parse(raw)?;
    let chain: [(u16, &[u32]); 15] = [
        (65, &[190, 499, 56, 188, 498]),
        (61, &[6, 500, 499]),
        (79, &[179, 501, 500, 500, 0, 0]),
        (124, &[453, 502, 501]),
        (199, &[453, 504, 502, 503]),
        (124, &[179, 505, 504]),
        (61, &[6, 506, 11]),
        (79, &[6, 507, 506, 505, 0, 4, 5, 3]),
        (62, &[11, 507]),
        (66, &[211, 508, 11, 409]),
        (61, &[5, 509, 508]),
        (124, &[36, 510, 509]),
        (171, &[447, 511, 510, 188]),
        (247, &[512, 0]),
        (250, &[511, 514, 513]),
    ];
    let start = ins
        .iter()
        .position(|i| i.op == 65 && i.args == chain[0].1)
        .ok_or_else(|| bad("source flag access chain"))?;
    if ins[start..]
        .iter()
        .filter(|i| i.op != 8)
        .take(chain.len())
        .zip(chain)
        .any(|(i, (op, a))| i.op != op || i.args != a)
    {
        return Err(bad(
            "exact original bit16 register/control dependency chain",
        ));
    }
    for (op, a) in [
        (71, vec![56, 33, 2]),
        (71, vec![56, 34, 1]),
        (43, vec![36, 188, 0]),
        (43, vec![36, 498, 20]),
        (43, vec![36, 57, 16]),
        (43, vec![36, 212, 2]),
        (44, vec![453, 503, 57, 212]),
    ] {
        if !ins.iter().any(|i| i.op == op && i.args == a) {
            return Err(bad("original flag binding/type/constants"));
        }
    }
    if ins.iter().filter(|i| i.op == 54).count() != 1
        || ins.iter().any(|i| matches!(i.op, 57 | 251))
    {
        return Err(bad("unknown call/switch/control graph"));
    }
    let mut blocks = BTreeMap::<u32, Vec<u32>>::new();
    let mut block = None;
    let mut loads = BTreeMap::new();
    let mut sampled = BTreeMap::new();
    let mut bindings = BTreeMap::new();
    let mut fetches = vec![];
    for i in &ins {
        if i.op == 71 && i.args.len() == 3 && i.args[1] == 33 {
            bindings.insert(i.args[0], i.args[2]);
        }
    }
    for i in &ins {
        if i.op == 248 {
            if i.args.len() != 1 || blocks.insert(i.args[0], vec![]).is_some() {
                return Err(bad("unique original CFG labels"));
            }
            block = Some(i.args[0]);
        }
        if i.op == 61 && i.args.len() == 3 {
            loads.insert(i.args[1], i.args[2]);
        }
        if i.op == 86 && i.args.len() == 4 {
            sampled.insert(
                i.args[1],
                loads
                    .get(&i.args[2])
                    .copied()
                    .ok_or_else(|| bad("sampled image source"))?,
            );
        }
        if (87..=107).contains(&i.op) && i.args.len() > 2 {
            if let Some(v) = sampled.get(&i.args[2]).or_else(|| loads.get(&i.args[2])) {
                if let Some(binding @ 62..=64) = bindings.get(v) {
                    if i.op != 88 || i.args.len() != 7 || i.args[4] != 4 {
                        return Err(bad("array sample exact Grad form"));
                    }
                    fetches.push(FetchSite {
                        block: block.ok_or_else(|| bad("fetch block"))?,
                        result: i.args[1],
                        binding: *binding,
                        operands: i.args.clone(),
                    });
                }
            }
        }
        if i.op == 249 || i.op == 250 {
            let b = block.ok_or_else(|| bad("branch block"))?;
            let edges = if i.op == 249 {
                if i.args.len() != 1 {
                    return Err(bad("branch arity"));
                }
                i.args.clone()
            } else {
                if i.args.len() != 3 {
                    return Err(bad("conditional arity"));
                }
                i.args[1..].to_vec()
            };
            if !blocks[&b].is_empty() {
                return Err(bad("multiple block terminators"));
            }
            blocks.insert(b, edges);
        }
        if i.op == 56 {
            block = None;
        }
    }
    if blocks.get(&157) != Some(&vec![514, 513])
        || blocks.len() != 353
        || fetches.len() != 8
        || (62..=64)
            .map(|b| fetches.iter().filter(|f| f.binding == b).count())
            .collect::<Vec<_>>()
            != [1, 1, 6]
    {
        return Err(bad("exact source CFG/array use cardinality"));
    }
    let reach = |first: u32, cut: bool| -> Result<BTreeSet<u32>, ShaderError> {
        let mut seen = BTreeSet::new();
        let mut todo = vec![first];
        while let Some(b) = todo.pop() {
            if !seen.insert(b) {
                continue;
            }
            let edges = blocks.get(&b).ok_or_else(|| bad("unknown branch target"))?;
            if cut && b == 157 {
                todo.push(513)
            } else {
                todo.extend(edges);
            }
        }
        Ok(seen)
    };
    let no = reach(157, true)?;
    let yes = reach(514, false)?;
    if no.len() != 323
        || fetches
            .iter()
            .any(|f| no.contains(&f.block) || !yes.contains(&f.block))
    {
        return Err(bad(
            "all eight reads must be unreachable on exact false edge",
        ));
    }
    Ok(GateProof {
        entry: 157,
        condition: 511,
        disabled_mask: 16,
        false_edge: 513,
        merge: 512,
        blocks: blocks.len(),
        false_reachable: no.len(),
        unobserved: fetches,
    })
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
            40 => "Texture2DArray",
            45..=48 => "Texture3D",
            _ => "Texture2D",
        }
        .into(),
        format: "R32G32B32A32_FLOAT".into(),
        array_layers: if slot == 40 { 1 } else { 0 },
        mip_levels: 1,
        first_array_slice: 0,
        most_detailed_mip: 0,
        shader_component_mapping: 5768,
        plane_slice: 0,
        resource_min_lod_clamp_bits: 0,
        accepted_host_provenance_sha256: terrain_pixel::HOST_SHA.into(),
        rule_revision: REVISION.into(),
    }
}
pub(crate) fn validate_null(f: &NullSrvFixture) -> Result<(), ShaderError> {
    if ![30, 31, 32, 33, 40, 44, 45, 46, 47, 48]
        .iter()
        .any(|slot| *f == fixture(*slot))
    {
        return Err(bad("exact retained native descriptor/source provenance"));
    }
    Ok(())
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UnobservedResult {
    pub native_result_observed: bool,
    pub native_descriptor_dimension: String,
    pub source_dimension: String,
    pub qualification: String,
    pub transport: NullSrvReport,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LoweringReport {
    pub revision: String,
    pub raw_spirv: Vec<u8>,
    pub input_sha256: String,
    pub canonical_source_sha256: String,
    pub required_native_nulls: RequiredNullReport,
    pub restored_source_uri_sha256: String,
    pub gate: GateProof,
    pub unobserved: Vec<UnobservedResult>,
    pub matching_nulls: Vec<NullSrvReport>,
    pub output_sha256: String,
    pub original_numeric_control_unchanged: bool,
}
pub fn specialize(raw: &[u8], w: &Inputs) -> Result<(Vec<u8>, LoweringReport), ShaderError> {
    w.validate()?;
    if sha256(raw) != RAW_SHA {
        return Err(bad("complete new URI original pixel raw fingerprint"));
    }
    let canonical = source_uri(raw, URI, OLD_URI)?;
    let gate = prove_gate(&canonical)?;
    let (b, required) = terrain_pixel::lower_required_nulls(&canonical, &w.native)?;
    let mut b = source_uri(&b, OLD_URI, URI)?;
    let restored = sha256(&b);
    let mut unobserved = vec![];
    for slot in [30, 31, 32] {
        let (next, r) = crate::null_srv::lower_terrain_unobserved(&b, &fixture(slot), w)?;
        b = next;
        unobserved.push(UnobservedResult{native_result_observed:false,native_descriptor_dimension:"Texture2D".into(),source_dimension:"Texture2DArray".into(),qualification:"UNOBSERVED: exact unchanged consumed-bank false edge. Typed inert SSA is NOT the native result of a mismatched NULL descriptor.".into(),transport:r});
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
        required_native_nulls: required,
        restored_source_uri_sha256: restored,
        gate,
        unobserved,
        matching_nulls: matching,
        output_sha256: sha256(&b),
        original_numeric_control_unchanged: true,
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
        domain: w.domain(),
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
    let (mut shader, b) = crate::convert_inner(&b, &options, &[], None, true)?;
    if shader.integer_legalization.floating_instructions_changed != 0 {
        return Err(bad("unexpected floating instruction rewrite"));
    }
    let m = naga::front::wgsl::parse_str(&shader.wgsl).map_err(|e| bad(&e.to_string()))?;
    shader.layout = crate::reflection::reflect(&m)?;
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
    if s.identities() != w.domain().stages {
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
    if p.identity.domain != w.domain() || s.identities() != p.identity.domain.stages {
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
        &serde_json::to_vec(&(PAIR_REVISION, &v.spirv_sha256, &fk, w.domain()))
            .map_err(|e| bad(&e.to_string()))?,
    );
    Ok(PairReceipt{revision:PAIR_REVISION.into(),key,vertex_sha256:v.spirv_sha256.clone(),fragment_key:fk,matching_varyings:count,geometry:v.geometry.clone(),original_source_dimension:"3_CONTROL_POINT_PATCHLIST -> exact fixed-factor1 original VS/DS math with EXPLICIT separately owned domain/cycle bits".into(),native_domain_cycle_authority:false,current_resource_or_raster_authority:false})
}
#[cfg(test)]
#[path = "terrain_fixture_tests.rs"]
mod tests;
