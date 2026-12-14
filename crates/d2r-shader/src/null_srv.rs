//! Explicit accepted-host D3D12 null-SRV fixture specialization.
//! This is not the original game's non-null shadow resource or a default provider.
use crate::{
    ShaderError, actor,
    compiler::OriginalProfile,
    lower::{Instruction, parse},
    sha256,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const REVISION: &str = "accepted177-explicit-null-t39-sample-results-v1";
pub const PROVENANCE: &str = "bccd73046620c254dbda9b66c2782cf33d57302216e2f67e0115c7bd9cd85321";
pub const ADDITIONAL_REVISION: &str = "accepted177-explicit-null-material-image-results-usage-v3";
pub const ADDITIONAL_PROVENANCE: &str =
    "1303ee4f8c7e7d33028ac125edebaaed563ca99f7eb753e30b785a0c66eb003c";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NullSrvFixture {
    pub profile: String,
    pub original_dxbc_sha256: String,
    pub group: u32,
    pub binding: u32,
    pub original_register: String,
    pub api: String,
    pub resource_is_null: bool,
    pub dimension: String,
    pub format: String,
    pub array_layers: u32,
    pub mip_levels: u32,
    pub first_array_slice: u32,
    pub most_detailed_mip: u32,
    pub shader_component_mapping: u32,
    pub plane_slice: u32,
    pub resource_min_lod_clamp_bits: u32,
    pub accepted_host_provenance_sha256: String,
    pub rule_revision: String,
}
impl NullSrvFixture {
    pub fn validate(&self) -> Result<(), ShaderError> {
        if self.profile == crate::terrain_scene::PROFILE {
            return crate::terrain_scene::validate_null(self);
        }
        if self.profile == crate::terrain_fixture::PROFILE {
            return crate::terrain_fixture::validate_null(self);
        }
        if self.profile == crate::terrain::PIXEL_PROFILE {
            return crate::terrain_pixel::validate_null(self);
        }
        if self.profile == crate::standard_rock_unit::PROFILE_ID {
            return crate::standard_rock_unit::validate_null(self);
        }
        if self.profile == crate::standard_rock::PROFILE_ID {
            return crate::standard_rock::validate_null(self);
        }
        if self.profile == crate::water_waves::PROFILE_ID {
            return crate::water_waves::validate_image(self);
        }
        if self.profile == crate::water_mixed::PROFILE_ID {
            return crate::water_mixed::validate_null(self);
        }
        if self.profile == crate::water::PROFILE_ID {
            return crate::water::validate_null(self);
        }
        let p = material_profile(&self.profile)?;
        let slot = self
            .binding
            .checked_sub(32)
            .ok_or_else(|| unsupported("image binding namespace"))?;
        let (dimension, layers, provenance, revision) = if slot == 39 {
            ("Texture2DArray", 1, PROVENANCE, REVISION)
        } else {
            if !additional_slots(&self.profile)?.contains(&slot) {
                return Err(unsupported("unreviewed null image slot"));
            }
            let dimension = match slot {
                33 => "TextureCube",
                30..=32 | 40 => "Texture2DArray",
                45..=48 => "Texture3D",
                _ => "Texture2D",
            };
            // Zero is an explicit not-applicable marker for descriptor variants
            // without an ArraySize field, not a submitted zero-layer resource.
            (
                dimension,
                if dimension == "Texture2DArray" { 1 } else { 0 },
                ADDITIONAL_PROVENANCE,
                ADDITIONAL_REVISION,
            )
        };
        if self.original_dxbc_sha256 != p.dxbc_sha256
            || self.group != 1
            || self.original_register != format!("ps:t{slot}")
            || self.api != "D3D12-descriptor-table-null-SRV"
            || !self.resource_is_null
            || self.dimension != dimension
            || self.format != "R32G32B32A32_FLOAT"
            || self.array_layers != layers
            || self.mip_levels != 1
            || self.first_array_slice != 0
            || self.most_detailed_mip != 0
            || self.accepted_host_provenance_sha256 != provenance
            || self.shader_component_mapping != 5768
            || self.plane_slice != 0
            || self.resource_min_lod_clamp_bits != 0
            || self.rule_revision != revision
        {
            return Err(unsupported(
                "exact accepted-host null descriptor/profile/provenance required",
            ));
        }
        Ok(())
    }
}
pub fn additional_slots(profile: &str) -> Result<Vec<u32>, ShaderError> {
    material_profile(profile)?;
    let mut slots = vec![33, 40, 44, 45, 46, 47, 48];
    if matches!(
        profile,
        "actor177-ActorSkin152-v1" | "actor177-ActorBody104-v1"
    ) {
        slots.extend([20, 21, 22, 23, 24, 30, 31, 32]);
    }
    slots.sort_unstable();
    Ok(slots)
}

/// Validate the complete, explicit reviewed image-null set. Incomplete sets are
/// not silently completed from packet absence or constructor policy.
pub fn validate_additional_set(
    profile: &str,
    fixtures: &[NullSrvFixture],
) -> Result<(), ShaderError> {
    let expected = additional_slots(profile)?;
    let mut slots = Vec::new();
    for f in fixtures {
        f.validate()?;
        if f.profile != profile || f.rule_revision != ADDITIONAL_REVISION {
            return Err(unsupported("additional image fixture profile/revision"));
        }
        slots.push(f.binding - 32);
    }
    slots.sort_unstable();
    if slots != expected {
        return Err(unsupported(
            "complete exact additional null-image set required",
        ));
    }
    Ok(())
}
fn unsupported(s: &str) -> ShaderError {
    ShaderError::Unsupported(format!("null-SRV: {s}"))
}
pub(crate) fn material_profile(name: &str) -> Result<OriginalProfile, ShaderError> {
    use actor::ActorShader::*;
    [HairOpaque6, HairWeighted7, ActorSkin152, ActorBody104]
        .into_iter()
        .map(actor::profile)
        .find(|p| p.identity == name)
        .ok_or_else(|| unsupported("unreviewed source profile"))
}
pub(crate) fn expected_spirv(name: &str) -> &'static str {
    match name {
        "actor177-HairOpaque6-v1" => {
            "e3bd8f1ee7398868fbd663c6b0d541f1eecd52905db053369f7d49341756a89d"
        }
        "actor177-HairWeighted7-v1" => {
            "355e7e0d028f527aa82ebdc97d22b993903252338898bd9d3573286f6ae455a0"
        }
        "actor177-ActorSkin152-v1" => {
            "eac3021979bc0e308ac1fe1224d68ef4f5edcc1a63f7f264e4ba93baed9236f9"
        }
        "actor177-ActorBody104-v1" => {
            "b1642370253f4626ec6e7a1719838d734bb411f263395164fb1b90499000bb65"
        }
        _ => "",
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ZeroSample {
    pub original_instruction_index: usize,
    pub original_opcode: u16,
    pub original_result_id: u32,
    pub result_type_id: u32,
    pub zero_id: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NullSrvReport {
    pub fixture: NullSrvFixture,
    pub input_sha256: String,
    pub output_sha256: String,
    pub operations: Vec<ZeroSample>,
    pub removed_instruction_indices: Vec<usize>,
    pub unchanged_instruction_count: usize,
    pub private_source_use_graph_fully_checked: bool,
}

/// Exact source profile + explicit caller-declared null fixture only. No contract
/// is inferred from a missing binding. The hash gate includes compiler source URI.
pub fn lower(
    bytes: &[u8],
    profile: &OriginalProfile,
    fixture: &NullSrvFixture,
) -> Result<(Vec<u8>, NullSrvReport), ShaderError> {
    fixture.validate()?;
    if fixture.rule_revision != REVISION {
        return Err(unsupported(
            "single-fixture entrypoint admits only original t39 rule",
        ));
    }
    if !actor::is_actor(profile)
        || profile.identity != fixture.profile
        || profile.dxbc_sha256 != fixture.original_dxbc_sha256
        || sha256(bytes) != expected_spirv(&profile.identity)
    {
        return Err(unsupported(
            "original profile/translated byte identity mismatch",
        ));
    }
    lower_checked(bytes, fixture)
}

/// Full explicit accepted-host material fixture. First preserves the existing
/// t39 pass, then applies additional slots in canonical binding order.
pub fn lower_all(
    bytes: &[u8],
    profile: &OriginalProfile,
    primary: &NullSrvFixture,
    additional: &[NullSrvFixture],
) -> Result<(Vec<u8>, NullSrvReport, Vec<NullSrvReport>), ShaderError> {
    validate_additional_set(&profile.identity, additional)?;
    let (mut output, first) = lower(bytes, profile, primary)?;
    let mut fixtures = additional.to_vec();
    fixtures.sort_by_key(|f| (f.group, f.binding));
    let mut reports = Vec::new();
    for f in fixtures {
        let (next, report) = lower_checked(&output, &f)?;
        output = next;
        reports.push(report);
    }
    Ok((output, first, reports))
}

// Also used by structural negative controls. It never bypasses the public source
// hash gate; malformed synthetic modules cannot obtain a production artifact.
pub(crate) fn lower_checked(
    bytes: &[u8],
    fixture: &NullSrvFixture,
) -> Result<(Vec<u8>, NullSrvReport), ShaderError> {
    lower_closed(bytes, fixture, false)
}
/// Only strict UNIT's independently proved unreachable mismatched-array uses.
/// This NEVER claims a defined D3D12 NULL result for the mismatched descriptor.
pub(crate) fn lower_unobserved(
    bytes: &[u8],
    fixture: &NullSrvFixture,
) -> Result<(Vec<u8>, NullSrvReport), ShaderError> {
    if fixture.profile != crate::standard_rock_unit::PROFILE_ID
        || !(62..=64).contains(&fixture.binding)
    {
        return Err(unsupported("unobserved profile/slot"));
    }
    lower_closed(bytes, fixture, true)
}
/// Exact owned Native08 consumed-bank proof; never widens generic NULL rules.
pub(crate) fn lower_terrain_unobserved(
    bytes: &[u8],
    fixture: &NullSrvFixture,
    inputs: &crate::terrain_fixture::Inputs,
) -> Result<(Vec<u8>, NullSrvReport), ShaderError> {
    inputs.validate()?;
    if fixture.profile != crate::terrain_fixture::PROFILE || !(62..=64).contains(&fixture.binding) {
        return Err(unsupported("unobserved Terrain profile/slot"));
    }
    lower_closed(bytes, fixture, true)
}
/// Separately sealed current SourceBank predicate, no Native08/UNIT authority transfer.
pub(crate) fn lower_terrain_scene_unobserved(
    bytes: &[u8],
    fixture: &NullSrvFixture,
    inputs: &crate::terrain_scene::Inputs,
) -> Result<(Vec<u8>, NullSrvReport), ShaderError> {
    inputs.validate()?;
    if fixture.profile != crate::terrain_scene::PROFILE || !(62..=64).contains(&fixture.binding) {
        return Err(unsupported("unobserved current Terrain profile/slot"));
    }
    lower_closed(bytes, fixture, true)
}
fn lower_closed(
    bytes: &[u8],
    fixture: &NullSrvFixture,
    unobserved: bool,
) -> Result<(Vec<u8>, NullSrvReport), ShaderError> {
    fixture.validate()?;
    let (mut header, ins) = parse(bytes)?;
    let mut decorations = BTreeMap::<u32, BTreeMap<u32, u32>>::new();
    for i in &ins {
        if i.op == 71 && i.args.len() == 3 && matches!(i.args[1], 33 | 34) {
            if decorations
                .entry(i.args[0])
                .or_default()
                .insert(i.args[1], i.args[2])
                .is_some()
            {
                return Err(unsupported("duplicate binding/set decoration"));
            }
        }
    }
    let targets: Vec<_> = decorations
        .iter()
        .filter(|(_, d)| d.get(&33) == Some(&fixture.binding) && d.get(&34) == Some(&fixture.group))
        .map(|(&v, _)| v)
        .collect();
    if targets.len() != 1 {
        return Err(unsupported("exact single declared null image required"));
    }
    let var = targets[0];
    let vars: Vec<_> = ins
        .iter()
        .enumerate()
        .filter(|(_, i)| i.op == 59 && i.args[1] == var)
        .collect();
    if vars.len() != 1 || vars[0].1.args.len() != 3 || vars[0].1.args[2] != 0 {
        return Err(unsupported(
            "null image UniformConstant variable declaration",
        ));
    }
    let ptr = ins
        .iter()
        .find(|i| i.op == 32 && i.args[0] == vars[0].1.args[0])
        .ok_or_else(|| unsupported("image pointer type absent"))?;
    if ptr.args != [ptr.args[0], 0, ptr.args[2]] {
        return Err(unsupported("image pointer storage"));
    }
    let ty = ins
        .iter()
        .find(|i| i.op == 25 && i.args[0] == ptr.args[2])
        .ok_or_else(|| unsupported("image type absent"))?;
    let source_dimension = if unobserved {
        "Texture2DArray"
    } else {
        fixture.dimension.as_str()
    };
    let (dim, arrayed) = match source_dimension {
        "TextureCube" => (3, 0),
        "Texture3D" => (2, 0),
        "Texture2DArray" => (1, 1),
        "Texture2D" => (1, 0),
        _ => return Err(unsupported("image dimension")),
    };
    if ty.args.len() != 8 || ty.args[2..] != [dim, 2, arrayed, 0, 1, 0] {
        return Err(unsupported(
            "expected exact float sampled image dimension declaration",
        ));
    }
    let scalar = ty.args[1];
    if !ins.iter().any(|i| i.op == 22 && i.args == [scalar, 32]) {
        return Err(unsupported("float32 sampled component required"));
    }
    let vector: BTreeSet<_> = ins
        .iter()
        .filter(|i| i.op == 23 && i.args[1..] == [scalar, 4])
        .map(|i| i.args[0])
        .collect();
    let mut removed = BTreeSet::new();
    removed.insert(vars[0].0);
    let mut image_loads = BTreeSet::new();
    for (n, i) in ins.iter().enumerate() {
        if i.op == 61 && i.args[2] == var {
            if i.args.len() != 3 || i.args[0] != ty.args[0] {
                return Err(unsupported("unexpected image load shape"));
            }
            image_loads.insert(i.args[1]);
            removed.insert(n);
        }
    }
    if image_loads.is_empty() {
        return Err(unsupported("unconsumed null fixture"));
    }
    let mut couples = BTreeSet::new();
    for (n, i) in ins.iter().enumerate() {
        if i.op == 86 && i.args.len() >= 3 && image_loads.contains(&i.args[2]) {
            if i.args.len() != 4
                || !ins
                    .iter()
                    .any(|t| t.op == 27 && t.args == [i.args[0], ty.args[0]])
            {
                return Err(unsupported("unexpected sampled-image construction"));
            }
            couples.insert(i.args[1]);
            removed.insert(n);
        }
    }
    let mut operations = Vec::new();
    let mut zeros = BTreeMap::new();
    let mut next_id = header[3];
    let mut replacements = BTreeMap::new();
    let slot = fixture.binding - 32;
    let (allowed_op, mask, expected_len, expected_count) = match slot {
        43 if fixture.profile == crate::water_waves::PROFILE_ID => (87, 0, 4, 1),
        39 => (0, 2, 0, 50),
        33 | 40 => (90, 2, 7, 4),
        20..=24 => (87, 1, 6, 1),
        30 | 31 => (88, 4, 7, 1),
        32 => (88, 4, 7, 6),
        41 if fixture.profile == crate::standard_rock_unit::PROFILE_ID => (88, 2, 6, 1),
        44..=48 => (88, 2, 6, 1),
        _ => return Err(unsupported("read operation profile")),
    };
    for (n, i) in ins.iter().enumerate() {
        if matches!(i.op, 87 | 88 | 90) && i.args.len() >= 3 && couples.contains(&i.args[2]) {
            let actual_len = if slot == 39 {
                if i.op == 88 { 6 } else { 7 }
            } else {
                expected_len
            };
            let mask_at = if i.op == 90 { 5 } else { 4 };
            if (slot == 39 && !matches!(i.op, 88 | 90))
                || (slot != 39 && i.op != allowed_op)
                || i.args.len() != actual_len
                || (slot != 43 && i.args[mask_at] != mask)
                || (i.op != 90 && !vector.contains(&i.args[0]))
                || (i.op == 90 && i.args[0] != scalar)
            {
                return Err(unsupported("explicit-LOD result type/operand form"));
            }
            let zero = *zeros.entry(i.args[0]).or_insert_with(|| {
                let id = next_id;
                next_id += 1;
                id
            });
            operations.push(ZeroSample {
                original_instruction_index: n,
                original_opcode: i.op,
                original_result_id: i.args[1],
                result_type_id: i.args[0],
                zero_id: zero,
            });
            replacements.insert(n, Instruction::new(83, vec![i.args[0], i.args[1], zero]));
        }
    }
    if operations.len() != expected_count
        || (slot == 39
            && operations
                .iter()
                .filter(|o| o.original_opcode == 88)
                .count()
                != 10)
    {
        return Err(unsupported(
            "exact reviewed per-slot read operation count required",
        ));
    }
    // Conservative exhaustive operand check: false-positive literal collisions
    // reject rather than admitting an unclassified handle alias or escape. Debug
    // string words are not IDs; only their declared target is inspected.
    for (n, i) in ins.iter().enumerate() {
        if i.op == 5
            && (i.args[0] == var
                || image_loads.contains(&i.args[0])
                || couples.contains(&i.args[0]))
        {
            removed.insert(n);
            continue;
        }
        if i.op == 71 && i.args[0] == var {
            if i.args.len() != 3 || !matches!(i.args[1], 33 | 34) {
                return Err(unsupported("unexpected image decoration"));
            }
            removed.insert(n);
            continue;
        }
        for (at, &id) in i.args.iter().enumerate() {
            if i.op == 5 && at > 0 {
                break;
            }
            // OpLine operands1/2 are source line/column literals, never IDs.
            if i.op == 8 && at > 0 {
                continue;
            }
            // SPIR-V OpConstant's numeric payload is a literal, not an IdRef.
            // Only this exact scalar32 form is classified here. Composite
            // constituents, type/result IDs, malformed and unknown-width forms
            // remain exhaustively checked as possible real handle uses.
            if i.op == 43
                && at == 2
                && i.args.len() == 3
                && (id == var || image_loads.contains(&id) || couples.contains(&id))
            {
                let declarations: Vec<_> = ins
                    .iter()
                    .filter(|t| (19..=39).contains(&t.op) && t.args.first() == Some(&i.args[0]))
                    .collect();
                if declarations.len() == 1 {
                    let ty = declarations[0];
                    if (ty.op == 21 && ty.args.len() == 3 && ty.args[1] == 32 && ty.args[2] <= 1)
                        || (ty.op == 22 && ty.args.len() == 2 && ty.args[1] == 32)
                    {
                        continue;
                    }
                }
            }
            let admitted = if id == var {
                (i.op == 59 && at == 1) || (i.op == 61 && at == 2)
            } else if image_loads.contains(&id) {
                (i.op == 61 && at == 1) || (i.op == 86 && at == 2)
            } else if couples.contains(&id) {
                (i.op == 86 && at == 1)
                    || (matches!(i.op, 87 | 88 | 90) && at == 2 && replacements.contains_key(&n))
            } else {
                continue;
            };
            if !admitted {
                return Err(ShaderError::Unsupported(format!(
                    "null-SRV: unclassified image handle use/alias/literal collision at instruction{n} opcode{} operand{at} id{id}",
                    i.op
                )));
            }
        }
    }
    if next_id > 1_048_576 {
        return Err(ShaderError::Invalid("SPIR-V bound overflow".into()));
    }
    header[3] = next_id;
    let mut words = header;
    let mut inserted = false;
    let mut unchanged = 0;
    for (n, i) in ins.iter().enumerate() {
        if i.op == 54 && !inserted {
            for (&ty, &zero) in &zeros {
                Instruction::new(46, vec![ty, zero]).emit(&mut words);
            }
            inserted = true;
        }
        if removed.contains(&n) {
            continue;
        }
        if let Some(r) = replacements.get(&n) {
            r.emit(&mut words);
        } else {
            i.emit(&mut words);
            unchanged += 1;
        }
    }
    if !inserted {
        return Err(unsupported("function body absent"));
    }
    let output: Vec<_> = words.into_iter().flat_map(u32::to_le_bytes).collect();
    let report = NullSrvReport {
        fixture: fixture.clone(),
        input_sha256: sha256(bytes),
        output_sha256: sha256(&output),
        operations,
        removed_instruction_indices: removed.into_iter().collect(),
        unchanged_instruction_count: unchanged,
        private_source_use_graph_fully_checked: true,
    };
    Ok((output, report))
}
