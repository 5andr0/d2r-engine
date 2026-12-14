//! Named retained visible source46/Selection90 association, never live-world authority.
//! Owns actual source bytes; no model parser, synthesized world or digest-only seal.
use crate::{
    ShaderError, sha256,
    standard_rock_unit::{self as unit, OwnedUnitInput, UnitWitness},
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
pub const REVISION: &str = "shore27-original-wet-rock46-selection90-owned-instance-v1";
pub const SOURCE_BANK_SHA: &str =
    "ff51fa558dbc61d2c66dd640b26dd41f4f8286103527c029e93beb8cb9d94070";
const PACKET_SHA: &str = "ae32706d94ae750b1dfd8c8047cc56288744369ed2524783fdff32398678560e";
const MODEL_SHA: &str = "74071f8871283d08f0e8ffb42a70ef1bb136759c3b048cb3550c0d9f607cfc2f";
const VB_SHA: &str = "6b81a7dd69b9895a8280c251e9e645a0d8ca3c350ed1c231db433fe170c4ffc5";
const IB_SHA: &str = "d1c7fdc77bd7f79a818acd32a808eaf391588f9d473fdddfaf4e875dcd31f16d";
const ENTITY: &str = "rock_river01_wet_05";
const ENTITY_ID: u64 = 1888005961;
const MODEL_URI: &str = "data/hd/env/model/global/prop/act1/outdoors/act1_outdoors_rocks_wet/rock_river01_wet_lod0.model";
const PART: &str = "rock_river01_wetShape";
fn bad(s: &str) -> ShaderError {
    ShaderError::Unsupported(format!("visible retained wet-rock instance: {s}"))
}
/// Actual data supplied by the existing original decoder/source loader.
/// Every byte owner and group is inspected; labels/digests alone are insufficient.
#[derive(Clone)]
pub struct OwnedSourceInstance {
    pub packet: Arc<[u8]>,
    pub original_model: Arc<[u8]>,
    pub original_preset: Arc<[u8]>,
    pub original_selection: Arc<[u8]>,
    pub declaration_audit: Arc<[u8]>,
    pub material_audit: Arc<[u8]>,
    pub actual_source_join_audit: Arc<[u8]>,
    pub raw_vertices: Arc<[u8]>,
    pub whole_indices: Arc<[u32]>,
    pub mesh_index: u32,
    pub group_index: u32,
    pub group_first_index: u32,
    pub group_index_count: u32,
    pub material_index: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct InstanceSummary {
    pub revision: String,
    pub selection: u32,
    pub retained_draw: u32,
    pub packet_sha256: String,
    pub model_sha256: String,
    pub source_bank_sha256: String,
    pub bank_offset: u64,
    pub vertex_offset: u64,
    pub index_offset: u64,
    pub vertex_sha256: String,
    pub index_sha256: String,
    pub mesh_index: u32,
    pub group_index: u32,
    pub group_first_index: u32,
    pub group_index_count: u32,
    pub material_index: u32,
    pub source_world_words: [u32; 16],
    pub actual_source_and_audit_hashes: Vec<String>,
    pub current_world_authority: bool,
}
fn expected_world() -> [u32; 16] {
    [
        1071692696, 0, 0, 0, 0, 1071692696, 0, 0, 0, 0, 1071692696, 0, 1124354359, 3218644515,
        1076883930, 1065353216,
    ]
}
fn expected_summary() -> InstanceSummary {
    InstanceSummary {
        revision: REVISION.into(),
        selection: 90,
        retained_draw: 46,
        packet_sha256: PACKET_SHA.into(),
        model_sha256: MODEL_SHA.into(),
        source_bank_sha256: SOURCE_BANK_SHA.into(),
        bank_offset: 228715212,
        vertex_offset: 228758220,
        index_offset: 228761640,
        vertex_sha256: VB_SHA.into(),
        index_sha256: IB_SHA.into(),
        mesh_index: 0,
        group_index: 0,
        group_first_index: 0,
        group_index_count: 882,
        material_index: 0,
        source_world_words: expected_world(),
        actual_source_and_audit_hashes: vec![
            "d66840844e7ab98c7991898c202dd85eaa5754c795ac58efd5669df3a88f4202".into(),
            "a472ebdee28d6a5fbd8e86afe8938782f97fb7a5ac78c97a8bac1f72767dd855".into(),
            "55a5067871d7c5b2cb332f10d6e8fdd05204881709d4d2be19bf9457301fa9bd".into(),
            "72c12c802f84a4eaa92536c4dfff85874658487e0d4facd1ed98cfa8581fab20".into(),
            "cce983f4d2108cb87d3cc397c35fb32a94449db9c0de714e4056138521087389".into(),
        ],
        current_world_authority: false,
    }
}
impl InstanceSummary {
    pub fn validate(&self) -> Result<(), ShaderError> {
        if *self != expected_summary() {
            return Err(bad("exact named retained46source association required"));
        }
        Ok(())
    }
}
pub struct SourceInstance {
    input: OwnedSourceInstance,
    summary: InstanceSummary,
}
fn json(b: &[u8]) -> Result<serde_json::Value, ShaderError> {
    serde_json::from_slice(b).map_err(|e| bad(&e.to_string()))
}
fn pin(b: &[u8], n: usize, h: &str) -> Result<(), ShaderError> {
    if b.len() != n || sha256(b) != h {
        return Err(bad("actual original/source/audit bytes/version"));
    }
    Ok(())
}
fn hex(b: &str) -> Result<Vec<u8>, ShaderError> {
    if b.len() % 2 != 0 || b.len() > 6840 {
        return Err(bad("bounded actual raw20 audit"));
    }
    b.as_bytes()
        .chunks_exact(2)
        .map(|x| {
            let s = std::str::from_utf8(x).map_err(|_| bad("hex UTF8"))?;
            u8::from_str_radix(s, 16).map_err(|_| bad("raw20 hex"))
        })
        .collect()
}
fn find_entity<'a>(v: &'a serde_json::Value, out: &mut Vec<&'a serde_json::Value>) {
    match v {
        serde_json::Value::Object(m) => {
            if m.get("id").and_then(|x| x.as_u64()) == Some(ENTITY_ID)
                && m.get("name").and_then(|x| x.as_str()) == Some(ENTITY)
            {
                out.push(v)
            }
            for x in m.values() {
                find_entity(x, out)
            }
        }
        serde_json::Value::Array(a) => {
            for x in a {
                find_entity(x, out)
            }
        }
        _ => {}
    }
}
impl SourceInstance {
    /// Exact named factory. No arbitrary selection or caller world parameter.
    pub fn seal_shore_draw(input: OwnedSourceInstance) -> Result<Self, ShaderError> {
        let expected = expected_summary();
        pin(&input.packet, 256467912, PACKET_SHA)?;
        pin(&input.original_model, 11284, MODEL_SHA)?;
        for (b, n, h) in [
            (
                &input.original_preset,
                176228,
                expected.actual_source_and_audit_hashes[0].as_str(),
            ),
            (
                &input.original_selection,
                2010989,
                expected.actual_source_and_audit_hashes[1].as_str(),
            ),
            (
                &input.declaration_audit,
                7792,
                expected.actual_source_and_audit_hashes[2].as_str(),
            ),
            (
                &input.material_audit,
                12835,
                expected.actual_source_and_audit_hashes[3].as_str(),
            ),
            (
                &input.actual_source_join_audit,
                38983,
                expected.actual_source_and_audit_hashes[4].as_str(),
            ),
        ] {
            pin(b, n, h)?;
        }
        if (
            input.mesh_index,
            input.group_index,
            input.group_first_index,
            input.group_index_count,
            input.material_index,
        ) != (0, 0, 0, 882, 0)
        {
            return Err(bad("actual whole mesh/group/material0 range0..882"));
        }
        pin(&input.raw_vertices, 3420, VB_SHA)?;
        if input.whole_indices.len() != 882 {
            return Err(bad("actual whole original 882 index words"));
        }
        let index_le: Vec<u8> = input
            .whole_indices
            .iter()
            .flat_map(|x| x.to_le_bytes())
            .collect();
        pin(&index_le, 3528, IB_SHA)?;
        if input.packet.get(228758220..228761640) != Some(input.raw_vertices.as_ref())
            || !input.packet[228761640..228765168]
                .chunks_exact(4)
                .zip(input.whole_indices.iter())
                .all(|(b, x)| u32::from_le_bytes(b.try_into().unwrap()) == *x)
        {
            return Err(bad(
                "actual normal-decoder geometry differs from selected packet source",
            ));
        }
        for &x in input.whole_indices.iter() {
            if x >= 171 {
                return Err(bad("whole original index bound"));
            }
        }
        let banks = &input.packet[228715212..228758220];
        pin(banks, 43008, SOURCE_BANK_SHA)?;
        let original_bank = &input.packet[228615084..228658092];
        pin(
            original_bank,
            43008,
            "4f0ff72272cd5743804de1206de8c9cfe8cfd4c80f6bb22b291511d0b24e4065",
        )?;
        let differences: Vec<_> = (0..10752)
            .filter(|n| banks[n * 4..n * 4 + 4] != original_bank[n * 4..n * 4 + 4])
            .collect();
        if differences
            != [
                0, 1, 2, 4, 5, 6, 8, 9, 10, 12, 13, 14, 32, 33, 34, 36, 37, 38, 40, 41, 42,
            ]
        {
            return Err(bad("actual invariant bank controls, never44world patch"));
        }
        let world: [u32; 16] = std::array::from_fn(|n| {
            u32::from_le_bytes(banks[n * 4..n * 4 + 4].try_into().unwrap())
        });
        if world != expected.source_world_words {
            return Err(bad("actual all16 captured source46 world words"));
        }
        let declaration = json(&input.declaration_audit)?;
        let vertices = &declaration[0]["PrimaryVertexData"]["Vertices"];
        if declaration[0]["Name"] != PART
            || vertices["count"] != 171
            || vertices["stride"] != 20
            || hex(vertices["bytes"]
                .as_str()
                .ok_or_else(|| bad("actual declaration stream"))?)?
                != input.raw_vertices.as_ref()
        {
            return Err(bad(
                "original model declaration/raw20 audit vs real decoder",
            ));
        }
        let names: Vec<_> = vertices["fields"]
            .as_array()
            .ok_or_else(|| bad("raw declaration fields"))?
            .iter()
            .map(|f| f["name"].as_str())
            .collect();
        if names
            != [
                Some("Position"),
                Some("Normal"),
                Some("Tangent"),
                Some("TextureCoordinates0"),
            ]
        {
            return Err(bad("original complete four-lane raw declaration"));
        }
        let material = json(&input.material_audit)?;
        if material["meshes"][0]["name"] != PART
            || material["meshes"][0]["materials"][0]["name"]
                != "act1_outdoors_stones_act1_outdoors_stones_i"
        {
            return Err(bad("actual original material0 audit"));
        }
        let selection = json(&input.original_selection)?;
        let joins = json(&input.actual_source_join_audit)?;
        let rows = joins["rows"]
            .as_array()
            .ok_or_else(|| bad("actual original source join rows"))?;
        let selected: Vec<_> = rows
            .iter()
            .filter(|r| r["actualCheckedProducerDraw"]["instance"] == 90)
            .collect();
        if selected.len() != 1 {
            return Err(bad("unique actual original selection90"));
        }
        let selected = selected[0];
        let actual = &selected["actualCheckedProducerDraw"];
        let framing = &selected["framing"];
        if actual["source"] != MODEL_URI
            || actual["part"] != PART
            || actual["rawSha256"] != VB_SHA
            || actual["fullIBSha256"] != IB_SHA
            || actual["materialSourceSha256"] != MODEL_SHA
            || actual["group"] != serde_json::json!([0, 882, 0])
            || framing["retainedDraw"] != 46
            || framing["selectionRow"] != 90
            || framing["entity"] != ENTITY
            || selection["placements"][90] != framing["placementRecord"]
        {
            return Err(bad(
                "actual selected source model/material/group/preset placement association",
            ));
        }
        for n in 0..16 {
            if actual["worldF32"][n / 4][n % 4].as_u64() != Some(world[n] as u64) {
                return Err(bad(
                    "actual source producer world differs from captured bank",
                ));
            }
        }
        let preset = json(&input.original_preset)?;
        let mut entities = vec![];
        find_entity(&preset, &mut entities);
        if entities.len() != 1 {
            return Err(bad("unique original source wet05entity"));
        }
        let transform = entities[0]["components"]
            .as_array()
            .ok_or_else(|| bad("original entity components"))?
            .iter()
            .find(|c| c["type"] == "TransformDefinitionComponent")
            .ok_or_else(|| bad("actual original source transform"))?;
        if *transform != framing["sourceChain"][0]["transform"]
            || framing["sourceChain"][0]["id"].as_u64() != Some(ENTITY_ID)
        {
            return Err(bad("actual original preset transform, not old44entity"));
        }
        Ok(Self {
            input,
            summary: expected,
        })
    }
    pub fn summary(&self) -> &InstanceSummary {
        &self.summary
    }
    pub fn source_banks(&self) -> &[u8] {
        &self.input.packet[228715212..228758220]
    }
    pub fn vertices(&self) -> &[u8] {
        &self.input.raw_vertices
    }
    pub fn whole_indices(&self) -> &[u32] {
        &self.input.whole_indices
    }
    pub fn shared_packet_bytes(&self) -> Arc<[u8]> {
        Arc::clone(&self.input.packet)
    }
    pub(crate) fn validate_source_banks(&self, banks: &[u8]) -> Result<(), ShaderError> {
        self.summary.validate()?;
        if banks != self.source_banks() {
            return Err(bad(
                "actual source46 bank owner byte equality, no summary-only gate",
            ));
        }
        Ok(())
    }
    /// Digest construction is not authority; the frame seal separately checks
    /// every original UNIT/source/frame invariant and retains this owner.
    pub fn frame_cohort(&self, input: &OwnedUnitInput) -> Result<String, ShaderError> {
        self.validate_source_banks(&input.source_banks)?;
        unit::instance_cohort(input, self)
    }
}
pub struct InstanceWitness {
    unit: UnitWitness,
}
impl InstanceWitness {
    pub fn seal(source: Arc<SourceInstance>, input: OwnedUnitInput) -> Result<Self, ShaderError> {
        Ok(Self {
            unit: UnitWitness::seal_instance(input, source)?,
        })
    }
    pub fn unit(&self) -> &UnitWitness {
        &self.unit
    }
    pub fn upload_bytes(&self) -> &OwnedUnitInput {
        self.unit.upload_bytes()
    }
}
/// Full normal cache validation AND the current actual association/upload witness.
pub fn validate_cached_for_witness(
    i: &crate::cache::CacheIdentity,
    a: &crate::ConvertedShader,
    b: &[u8],
    w: &InstanceWitness,
) -> Result<(), ShaderError> {
    if w.unit().source_instance().is_none() {
        return Err(bad("actual source association owner absent"));
    }
    unit::validate_cached_for_witness(i, a, b, w.unit())
}
#[cfg(test)]
#[path = "standard_rock_instance_tests.rs"]
mod tests;
