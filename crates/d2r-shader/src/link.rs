//! Source-declared paired interpolation, without changing shader instructions.
use crate::{
    ConvertedShader, ShaderError,
    cache::CacheIdentity,
    lower::{Instruction, parse},
    reflection::{self, ShaderLayout},
    sha256,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub const UNIT_LINK_REVISION: &str = "d2r-shader192-sourcebank45-owned-unit-pair-v1";
pub const LINK_REVISION: &str = "d2r-shader192-original-flat-pair-v1";
pub const ACTOR_DEPTH_LINK_REVISION: &str = "d2r-shader192-accepted177-shadow4-velocity0-pair-v1";
pub const ACTOR_MATERIAL_LINK_REVISION: &str =
    "d2r-shader192-accepted177-general4-material152-104-6-7-pair-v1";
pub const RESOLVE_LINK_REVISION: &str = "d2r-shader192-accepted177-transparent-resolve0-pair-v1";
pub const WATER_MIXED_LINK_REVISION: &str =
    "d2r-shader192-controlled-source45-mixed160-water0-pair-v1";
pub const WATER_LINK_REVISION: &str = "d2r-shader192-original-water0-explicit-source45-pair-v1";
pub const WAVES_LINK_REVISION: &str = "d2r-shader192-original-water0-strict-waves26-pair-v1";
pub const DISPLAY_LINK_REVISION: &str = "d2r-shader192-accepted177-fullscreen-display-pairs-v1";
pub const DISPLAY_APPLY_LINK_REVISION: &str =
    "d2r-shader192-accepted177-fullscreen-apply2-input-projection-pair-v1";
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PairIdentity {
    pub vertex_stage_key: String,
    pub fragment_stage_key: String,
    pub link_revision: String,
    pub topology: String,
}
impl PairIdentity {
    pub fn key(&self) -> Result<String, ShaderError> {
        if !matches!(
            self.link_revision.as_str(),
            LINK_REVISION
                | UNIT_LINK_REVISION
                | ACTOR_DEPTH_LINK_REVISION
                | ACTOR_MATERIAL_LINK_REVISION
                | RESOLVE_LINK_REVISION
                | WATER_MIXED_LINK_REVISION
                | WATER_LINK_REVISION
                | WAVES_LINK_REVISION
                | DISPLAY_LINK_REVISION
                | DISPLAY_APPLY_LINK_REVISION
        ) || self.topology != "triangle-list"
        {
            return Err(ShaderError::Unsupported("pair revision/topology".into()));
        }
        Ok(sha256(
            &serde_json::to_vec(self).map_err(|e| ShaderError::Invalid(e.to_string()))?,
        ))
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QualifierCopy {
    pub location: u32,
    pub decoration: u32,
    pub original_vertex_omitted: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LinkedShaderPair {
    pub identity: PairIdentity,
    pub key: String,
    pub vertex_wgsl: String,
    pub fragment_wgsl: String,
    pub vertex_wgsl_sha256: String,
    pub fragment_wgsl_sha256: String,
    pub linked_vertex_spirv_sha256: String,
    pub vertex_layout: ShaderLayout,
    pub fragment_layout: ShaderLayout,
    pub consumed_varyings: usize,
    pub copied: Vec<QualifierCopy>,
    pub executable_instructions_unchanged: bool,
    pub cpu_validated: bool,
    pub gpu_equivalence_proved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fragment_input_projection: Option<crate::display_pair_input::InputProjectionReport>,
}
fn interface(
    ins: &[Instruction],
    storage: u32,
) -> Result<BTreeMap<u32, (u32, BTreeSet<u32>)>, ShaderError> {
    let variables: BTreeSet<_> = ins
        .iter()
        .filter(|i| i.op == 59 && i.args[2] == storage)
        .map(|i| i.args[1])
        .collect();
    let mut result = BTreeMap::new();
    for i in ins.iter().filter(|i| {
        i.op == 71 && i.args.len() == 3 && i.args[1] == 30 && variables.contains(&i.args[0])
    }) {
        let qualifiers = ins
            .iter()
            .filter(|d| {
                d.op == 71
                    && d.args.len() == 2
                    && d.args[0] == i.args[0]
                    && matches!(d.args[1], 13 | 14 | 16 | 17)
            })
            .map(|d| d.args[1])
            .collect();
        if result.insert(i.args[2], (i.args[0], qualifiers)).is_some() {
            return Err(ShaderError::Unsupported(
                "duplicate original interface location".into(),
            ));
        }
    }
    Ok(result)
}
/// Only the reviewed source-indexed pair is admitted in this first linkage rule.
/// Original SPIR-V provides explicit/omitted qualifier evidence; defaulted Naga
/// reflection alone is insufficient to distinguish an omitted VS declaration.
pub fn link_original_pair(
    vs: &ConvertedShader,
    ps: &ConvertedShader,
    vertex_lowered: &[u8],
    fragment_lowered: &[u8],
    vertex_identity: &CacheIdentity,
    fragment_identity: &CacheIdentity,
    topology: &str,
) -> Result<(LinkedShaderPair, Vec<u8>), ShaderError> {
    if topology != "triangle-list" {
        return Err(ShaderError::Unsupported(
            "selected pair requires triangle-list topology".into(),
        ));
    }
    let actor_pair = vertex_identity.source_profile == "actor177-ActorDepthVertex4-v1"
        && fragment_identity.source_profile == "actor177-HairDepthVelocity0-v1";
    let resolve_pair = vertex_identity.source_profile == crate::resolve::PROFILE_ID
        && fragment_identity.source_profile == crate::resolve::PROFILE_ID;
    let mixed_pair = vertex_identity.source_profile == crate::water_mixed::PROFILE_ID
        && fragment_identity.source_profile == crate::water_mixed::PROFILE_ID;
    if mixed_pair {
        for (i, a, b) in [
            (vertex_identity, vs, vertex_lowered),
            (fragment_identity, ps, fragment_lowered),
        ] {
            crate::water_mixed::validate_identity(i)?;
            crate::cache::validate(i, a, b)?;
        }
        if vertex_identity
            .water_mixed_inputs
            .as_ref()
            .map(|d| &d.host_provenance_sha256)
            != fragment_identity
                .water_mixed_inputs
                .as_ref()
                .map(|d| &d.host_provenance_sha256)
        {
            return Err(ShaderError::Unsupported(
                "mixed Water pair source domain mismatch".into(),
            ));
        }
    }
    let water_pair = vertex_identity.source_profile == crate::water::PROFILE_ID
        && fragment_identity.source_profile == crate::water::PROFILE_ID;
    let unit_pair = vertex_identity.source_profile == crate::standard_rock_unit::PROFILE_ID
        && fragment_identity.source_profile == crate::standard_rock_unit::PROFILE_ID;
    if unit_pair {
        if vertex_identity.standard_rock_unit_input != fragment_identity.standard_rock_unit_input {
            return Err(ShaderError::Unsupported(
                "UNIT pair witness mismatch".into(),
            ));
        }
        for (i, a, b) in [
            (vertex_identity, vs, vertex_lowered),
            (fragment_identity, ps, fragment_lowered),
        ] {
            crate::standard_rock_unit::validate_identity(i)?;
            crate::cache::validate(i, a, b)?;
        }
    }
    let rock_pair = vertex_identity.source_profile == crate::standard_rock::PROFILE_ID
        && fragment_identity.source_profile == crate::standard_rock::PROFILE_ID;
    if rock_pair {
        for (i, a, b) in [
            (vertex_identity, vs, vertex_lowered),
            (fragment_identity, ps, fragment_lowered),
        ] {
            crate::standard_rock::validate_identity(i)?;
            crate::cache::validate(i, a, b)?;
        }
    }
    let waves_pair = vertex_identity.source_profile == crate::water_waves::PROFILE_ID
        && fragment_identity.source_profile == crate::water_waves::PROFILE_ID;
    if waves_pair {
        for (i, a, b) in [
            (vertex_identity, vs, vertex_lowered),
            (fragment_identity, ps, fragment_lowered),
        ] {
            crate::water_waves::validate_identity(i)?;
            crate::cache::validate(i, a, b)?;
        }
    }
    if water_pair {
        for (i, a, b) in [
            (vertex_identity, vs, vertex_lowered),
            (fragment_identity, ps, fragment_lowered),
        ] {
            crate::water::validate_identity(i)?;
            crate::cache::validate(i, a, b)?;
        }
    }
    let display_pair = vertex_identity.source_profile
        == crate::display::profile(crate::display::DisplayGraphics::Fullscreen0).identity
        && crate::display::graphics_for_identity(&fragment_identity.source_profile)
            .is_some_and(|s| s != crate::display::DisplayGraphics::Fullscreen0);
    if display_pair {
        crate::display::validate_graphics_identity(vertex_identity)?;
        crate::display::validate_graphics_identity(fragment_identity)?;
        crate::cache::validate(vertex_identity, vs, vertex_lowered)?;
        crate::cache::validate(fragment_identity, ps, fragment_lowered)?;
    }
    if resolve_pair {
        crate::resolve::validate_identity(vertex_identity)?;
        crate::resolve::validate_identity(fragment_identity)?;
        crate::cache::validate(vertex_identity, vs, vertex_lowered)?;
        crate::cache::validate(fragment_identity, ps, fragment_lowered)?;
    }
    let material_shader = [
        crate::actor::ActorShader::HairOpaque6,
        crate::actor::ActorShader::HairWeighted7,
        crate::actor::ActorShader::ActorSkin152,
        crate::actor::ActorShader::ActorBody104,
    ]
    .into_iter()
    .find(|s| crate::actor::profile(*s).identity == fragment_identity.source_profile);
    let material_pair =
        vertex_identity.source_profile == "actor177-ActorVertex4-v1" && material_shader.is_some();
    if material_pair {
        let shader = material_shader.unwrap();
        for (identity, p, expected) in [
            (
                vertex_identity,
                crate::actor::profile(crate::actor::ActorShader::ActorVertex4),
                "c910c7b1c87c4ba4ae0c3a587349ad436b03a5acec5ccfa2e22dfe33fbfa79c7",
            ),
            (
                fragment_identity,
                crate::actor::profile(shader),
                crate::null_srv::expected_spirv(&fragment_identity.source_profile),
            ),
        ] {
            if identity.original_resource_sha256 != p.resource_sha256
                || identity.original_dxbc_sha256 != p.dxbc_sha256
                || identity.source_uri != format!("d2rvs://{}/{}.dxbc", p.identity, p.stage.name())
                || identity.translated_spirv_sha256 != expected
                || identity.descriptor_remap_revision
                    != crate::compiler::descriptor_remap_revision(&p)
                || !identity.options.r32_uint_bindings.is_empty()
                || identity.options.draw_base_instance.is_some()
            {
                return Err(ShaderError::Unsupported(
                    "exact accepted material source/cache contract".into(),
                ));
            }
        }
        if !vertex_identity.typed_buffer_views.is_empty()
            || vertex_identity.null_srv_fixture.is_some()
            || !vertex_identity.additional_null_srv_fixtures.is_empty()
            || fragment_identity.null_srv_fixture.is_none()
        {
            return Err(ShaderError::Unsupported(
                "accepted material stage fixture contract".into(),
            ));
        }
        crate::null_srv::validate_additional_set(
            &fragment_identity.source_profile,
            &fragment_identity.additional_null_srv_fixtures,
        )?;
        crate::cache::validate(vertex_identity, vs, vertex_lowered)?;
        crate::cache::validate(fragment_identity, ps, fragment_lowered)?;
    }
    if actor_pair {
        for (identity, shader, spv) in [
            (
                vertex_identity,
                crate::actor::ActorShader::ActorDepthVertex4,
                "815af864a4c9a684b173b960a379372feefa5f022a4a379d82ac7bb9e2adb692",
            ),
            (
                fragment_identity,
                crate::actor::ActorShader::HairDepthVelocity0,
                "a75b84ff65fdc776bc7ddb4c55f04d981ee95b3e8a4f6b338685845891aa5131",
            ),
        ] {
            let p = crate::actor::profile(shader);
            if identity.original_resource_sha256 != p.resource_sha256
                || identity.original_dxbc_sha256 != p.dxbc_sha256
                || identity.source_uri != format!("d2rvs://{}/{}.dxbc", p.identity, p.stage.name())
                || identity.descriptor_remap_revision
                    != crate::compiler::descriptor_remap_revision(&p)
                || identity.translated_spirv_sha256 != spv
                || !identity.typed_buffer_views.is_empty()
                || identity.null_srv_fixture.is_some()
                || !identity.additional_null_srv_fixtures.is_empty()
                || !identity.options.r32_uint_bindings.is_empty()
                || identity.options.draw_base_instance.is_some()
            {
                return Err(ShaderError::Unsupported(
                    "exact accepted scalp-depth source/cache contract".into(),
                ));
            }
        }
    }
    for (identity, artifact, bytes, stage) in [
        (vertex_identity, vs, vertex_lowered, "vs"),
        (fragment_identity, ps, fragment_lowered, "ps"),
    ] {
        if (!actor_pair
            && !material_pair
            && !resolve_pair
            && !display_pair
            && !mixed_pair
            && !water_pair
            && !waves_pair
            && !rock_pair
            && !unit_pair
            && identity.source_profile != "ice-bolt-original-mesh-snapshot-profile1")
            || identity.source_stage != stage
            || identity.translated_spirv_sha256 != artifact.input_sha256
            || sha256(bytes) != artifact.lowered_sha256
            || sha256(artifact.wgsl.as_bytes()) != artifact.wgsl_sha256
            || !artifact.cpu_validated
            || !identity.options.triangle_list_only
        {
            return Err(ShaderError::Unsupported(
                "pair source/converted-stage identity mismatch".into(),
            ));
        }
        identity.key()?;
    }
    let apply_pair = display_pair
        && fragment_identity.source_profile
            == crate::display::profile(crate::display::DisplayGraphics::BloomApply2).identity;
    let mut fragment_projection = None;
    let mut projected_artifact = None;
    let projected_bytes;
    if apply_pair {
        let (bytes, report) = crate::display_pair_input::lower(fragment_lowered, vertex_lowered)?;
        let (artifact, lowered) =
            crate::convert_inner(&bytes, &fragment_identity.options, &[], None, true)?;
        if lowered != bytes {
            return Err(ShaderError::Invalid(
                "pair input adapter changed by downstream lowering".into(),
            ));
        }
        projected_artifact = Some(artifact);
        fragment_projection = Some(report);
        projected_bytes = bytes;
    } else {
        projected_bytes = fragment_lowered.to_vec();
    }
    let paired_ps = projected_artifact.as_ref().unwrap_or(ps);
    let consumed = reflection::validate_vertex_fragment_pair(&vs.layout, &paired_ps.layout)?;
    if actor_pair && consumed != 2 {
        return Err(ShaderError::Unsupported(
            "accepted scalp-depth requires exactly two varyings".into(),
        ));
    }
    if (material_pair || unit_pair) && consumed != 4 {
        return Err(ShaderError::Unsupported(
            "accepted material requires exactly four varyings".into(),
        ));
    }
    if resolve_pair && consumed != 1 {
        return Err(ShaderError::Unsupported(
            "resolve requires exactly one varying".into(),
        ));
    }
    if display_pair && consumed != 1 {
        return Err(ShaderError::Unsupported(
            "display requires one original float4 varying".into(),
        ));
    }
    if (mixed_pair || water_pair || waves_pair) && consumed != 5 {
        return Err(ShaderError::Unsupported(
            "Water requires exactly five original varyings".into(),
        ));
    }
    let (mut header, vertex) = parse(vertex_lowered)?;
    let (_, fragment) = parse(&projected_bytes)?;
    let outputs = interface(&vertex, 3)?;
    let inputs = interface(&fragment, 1)?;
    if consumed != inputs.len() {
        return Err(ShaderError::Unsupported(
            "interface block or unassociated original varying".into(),
        ));
    }
    let mut additions = Vec::new();
    let mut copied = Vec::new();
    for (location, (_, requested)) in &inputs {
        let (variable, existing) = outputs
            .get(location)
            .ok_or_else(|| ShaderError::Unsupported("original VS output location absent".into()))?;
        for family in [&[13u32, 14][..], &[16u32, 17][..]] {
            let old: Vec<_> = existing
                .intersection(&family.iter().copied().collect())
                .copied()
                .collect();
            let new: Vec<_> = requested
                .intersection(&family.iter().copied().collect())
                .copied()
                .collect();
            if old.len() > 1 || new.len() > 1 {
                return Err(ShaderError::Unsupported(
                    "conflicting original qualifiers".into(),
                ));
            }
            if !old.is_empty() && old != new {
                return Err(ShaderError::Unsupported(format!(
                    "explicit original VS/PS qualifier conflict location{location}"
                )));
            }
            if old.is_empty() {
                for qualifier in new {
                    additions.push(Instruction::new(71, vec![*variable, qualifier]));
                    copied.push(QualifierCopy {
                        location: *location,
                        decoration: qualifier,
                        original_vertex_omitted: true,
                    });
                }
            }
        }
    }
    if (actor_pair
        || material_pair
        || resolve_pair
        || display_pair
        || mixed_pair
        || water_pair
        || waves_pair)
        && !copied.is_empty()
    {
        return Err(ShaderError::Unsupported(
            "accepted scalp-depth requires unchanged matching qualifiers".into(),
        ));
    }
    let mut output = Vec::new();
    let mut inserted = false;
    for instruction in &vertex {
        if !inserted && matches!(instruction.op, 19..=39) {
            for addition in &additions {
                addition.emit(&mut output);
            }
            inserted = true;
        }
        instruction.emit(&mut output);
    }
    if !inserted {
        return Err(ShaderError::Invalid(
            "original module type section absent".into(),
        ));
    }
    header.extend(output);
    let linked: Vec<u8> = header.into_iter().flat_map(u32::to_le_bytes).collect();
    // Only annotations are inserted. Every prior instruction, including all
    // declarations/function bodies and floating/integer expressions, is retained.
    let (_, check) = parse(&linked)?;
    let bodies = |ins: &[Instruction]| {
        ins.iter()
            .filter(|i| i.op != 71)
            .map(|i| (i.op, i.args.clone()))
            .collect::<Vec<_>>()
    };
    if bodies(&vertex) != bodies(&check) {
        return Err(ShaderError::Invalid(
            "pair pass changed non-annotation instructions".into(),
        ));
    }
    let module = naga::front::spv::parse_u8_slice(
        &linked,
        &naga::front::spv::Options {
            adjust_coordinate_space: false,
            strict_capabilities: true,
            block_ctx_dump_prefix: None,
        },
    )
    .map_err(|e| ShaderError::Validation(format!("linked SPIR-V:{e:?}")))?;
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .map_err(|e| ShaderError::Validation(format!("linked IR:{e:?}")))?;
    let text = naga::back::wgsl::write_string(
        &module,
        &info,
        naga::back::wgsl::WriterFlags::EXPLICIT_TYPES,
    )
    .map_err(|e| ShaderError::Validation(format!("linked WGSL:{e:?}")))?;
    let reparsed = naga::front::wgsl::parse_str(&text)
        .map_err(|e| ShaderError::Validation(format!("linked WGSL reparse:{e:?}")))?;
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&reparsed)
    .map_err(|e| ShaderError::Validation(format!("linked WGSL IR:{e:?}")))?;
    let layout = reflection::reflect(&reparsed)?;
    let fragment_module = naga::front::wgsl::parse_str(&paired_ps.wgsl)
        .map_err(|e| ShaderError::Validation(format!("fragment WGSL:{e:?}")))?;
    let fragment_layout = reflection::reflect(&fragment_module)?;
    reflection::validate_vertex_fragment_pair(&layout, &fragment_layout)?;
    let v = layout
        .entry_points
        .iter()
        .find(|e| e.stage == "Vertex")
        .ok_or_else(|| ShaderError::Unsupported("linked vertex entrypoint absent".into()))?;
    let p = fragment_layout
        .entry_points
        .iter()
        .find(|e| e.stage == "Fragment")
        .ok_or_else(|| ShaderError::Unsupported("linked fragment entrypoint absent".into()))?;
    for input in p.inputs.iter().filter(|i| i.location.is_some()) {
        let output = v
            .outputs
            .iter()
            .find(|o| o.location == input.location)
            .ok_or_else(|| ShaderError::Unsupported("linked varying absent".into()))?;
        if input.interpolation != output.interpolation || input.sampling != output.sampling {
            return Err(ShaderError::Validation(format!(
                "linked qualifier mismatch location{:?}",
                input.location
            )));
        }
    }
    let identity = PairIdentity {
        vertex_stage_key: vertex_identity.key()?,
        fragment_stage_key: fragment_identity.key()?,
        link_revision: if unit_pair {
            UNIT_LINK_REVISION
        } else if apply_pair {
            DISPLAY_APPLY_LINK_REVISION
        } else if display_pair {
            DISPLAY_LINK_REVISION
        } else if waves_pair {
            WAVES_LINK_REVISION
        } else if mixed_pair {
            WATER_MIXED_LINK_REVISION
        } else if water_pair {
            WATER_LINK_REVISION
        } else if resolve_pair {
            RESOLVE_LINK_REVISION
        } else if material_pair {
            ACTOR_MATERIAL_LINK_REVISION
        } else if actor_pair {
            ACTOR_DEPTH_LINK_REVISION
        } else {
            LINK_REVISION
        }
        .into(),
        topology: topology.into(),
    };
    let key = identity.key()?;
    Ok((
        LinkedShaderPair {
            identity,
            key,
            vertex_wgsl_sha256: sha256(text.as_bytes()),
            fragment_wgsl_sha256: paired_ps.wgsl_sha256.clone(),
            linked_vertex_spirv_sha256: sha256(&linked),
            vertex_wgsl: text,
            fragment_wgsl: paired_ps.wgsl.clone(),
            vertex_layout: layout,
            fragment_layout,
            consumed_varyings: consumed,
            copied,
            executable_instructions_unchanged: !apply_pair,
            cpu_validated: true,
            gpu_equivalence_proved: false,
            fragment_input_projection: fragment_projection,
        },
        linked,
    ))
}
