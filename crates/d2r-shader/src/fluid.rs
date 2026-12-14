//! Exact original fluid compute profiles; no invented wave implementation.
use crate::{
    ShaderError,
    compiler::{ComputeStage, OriginalComputeProfile},
};
use serde::{Deserialize, Serialize};
pub const REVISION: &str = "original-fluid-fixed-domain-storage-private-bits-v2";
pub fn validate_reports(
    stage: FluidStage,
    a: &crate::fluid_storage::FluidStorageReport,
    b: &crate::fluid_registers::FluidRegisterReport,
) -> Result<(), ShaderError> {
    let expected = match stage {
        FluidStage::Update0 => "d098e7df6a007c5728a31a95b162c457296dc3cc9d543efe918dfedb2cb76b02",
        FluidStage::Cull0 => "84941df4d24053a5e56b76fc3fd6277e8e2ecf00175ae7f80b422510b6d65766",
        FluidStage::Accumulate0 => {
            "2149e7940c98d81abe0ae03669e6678983c1314596c0a821d437361bad30615f"
        }
    };
    if crate::sha256(&serde_json::to_vec(&(a, b)).map_err(|e| ShaderError::Invalid(e.to_string()))?)
        != expected
    {
        return Err(ShaderError::Invalid(
            "complete exact fluid authored transport metadata fingerprint".into(),
        ));
    }
    Ok(())
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum FluidStage {
    Update0,
    Cull0,
    Accumulate0,
}
impl FluidStage {
    pub const ALL: [Self; 3] = [Self::Update0, Self::Cull0, Self::Accumulate0];
}
pub fn profile(stage: FluidStage) -> OriginalComputeProfile {
    let (id, file, hash, size, count, dxbc, descriptors) = match stage {
        FluidStage::Update0 => (
            "update0",
            "cs_fluid_sim_update_c.bin",
            "5ae8595cc19dffd5533ab175c95f0b8db3e0b062431a3ba9bfab18836200e523",
            2456,
            2220,
            "9a53383159e23dbb29afb122ee8ff450da11b736c2b82fe28b04de584f73254c",
            3,
        ),
        FluidStage::Cull0 => (
            "cull0",
            "cs_fluid_sim_cull_c.bin",
            "3991eabd8d0dd6d20d13417d5c0710227871e8e177b25087e1f26f7eff216817",
            1308,
            1072,
            "76ee74f83a47b6df2ae832f05d49d0c235bd0c7533082599234f751fb709a0e2",
            2,
        ),
        FluidStage::Accumulate0 => (
            "accumulate0",
            "cs_fluid_sim_accumulate_c.bin",
            "3eae7fe191d46067b237433f0e264bde47c485a370d36e9f56f74649d057dda0",
            2148,
            1912,
            "0cf26ec0a31b381ba0f987a93fda48093ca44f0e28071ed657f4bc1171c090f1",
            3,
        ),
    };
    OriginalComputeProfile {
        identity: format!("original-fluid-{id}-v1"),
        stage: ComputeStage::Compute,
        path: format!("data/hd/shaders/{file}"),
        resource_sha256: hash.into(),
        resource_bytes: size,
        offset: 236,
        byte_count: count,
        dxbc_sha256: dxbc.into(),
        descriptor_count: descriptors,
    }
}
pub fn validate_profile(p: &OriginalComputeProfile) -> Result<(), ShaderError> {
    if FluidStage::ALL.into_iter().any(|s| profile(s) == *p) {
        Ok(())
    } else {
        Err(ShaderError::Unsupported(
            "exact original fluid compute profile required".into(),
        ))
    }
}
pub fn stage_for(p: &OriginalComputeProfile) -> Result<FluidStage, ShaderError> {
    FluidStage::ALL
        .into_iter()
        .find(|s| profile(*s) == *p)
        .ok_or_else(|| ShaderError::Unsupported("exact fluid stage".into()))
}
pub fn expected_spirv(stage: FluidStage) -> &'static str {
    match stage {
        FluidStage::Update0 => "c76fc85983f0b2a8fb2e2264f64f715710eaf075dd544785e70441c3df3f7af6",
        FluidStage::Cull0 => "e3729d41c066eb96b9b8f853f4535706a0d887a1525f6e8c1b45f20a918fefbb",
        FluidStage::Accumulate0 => {
            "76871ee2514f7822e0915c5e7e617ad0358aafb4da3b347e39a88d118cbbf5d8"
        }
    }
}
pub fn expected_lowered(stage: FluidStage) -> &'static str {
    match stage {
        FluidStage::Update0 => "4eb60d709ce7d19f16328dc8b11362dc33ab249c80ccbf2f9a6facea37d7aaa3",
        FluidStage::Cull0 => "d42571bb2c6a1f53adb934558b7c678b6e4b327df46bc00424c837b32a8a6a45",
        FluidStage::Accumulate0 => {
            "44cc3641f72b1ea77c2135855e38dc9e1bd6dc84815067c3d440e0d48150fafa"
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FluidDomain {
    pub revision: String,
    pub stage: FluidStage,
    pub dispatch: [u32; 3],
    pub record_stride_bytes: u32,
    pub record_count: u32,
    pub records_view_bytes: u32,
    pub masks_stride_bytes: u32,
    pub masks_count: u32,
    pub masks_view_bytes: u32,
    pub field_size: [u32; 3],
    pub field_format: String,
}
impl FluidDomain {
    pub fn retained_component(stage: FluidStage) -> Self {
        Self {
            revision: "original-fluid-fixed-inbounds-512-1024-256-v1".into(),
            stage,
            dispatch: match stage {
                FluidStage::Update0 => [8, 1, 1],
                FluidStage::Cull0 => [4, 4, 1],
                FluidStage::Accumulate0 => [32, 32, 1],
            },
            record_stride_bytes: 32,
            record_count: 512,
            records_view_bytes: 16384,
            masks_stride_bytes: 64,
            masks_count: 1024,
            masks_view_bytes: 65536,
            field_size: [256, 256, 1],
            field_format: "Rgba32Float".into(),
        }
    }
    pub fn validate(&self, stage: FluidStage) -> Result<(), ShaderError> {
        if *self == Self::retained_component(stage) {
            Ok(())
        } else {
            Err(ShaderError::Unsupported(
                "exact proved fluid dispatch/view domain required; OOB semantics unavailable"
                    .into(),
            ))
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StructuredViewContract {
    pub original_register: String,
    pub group: u32,
    pub binding: u32,
    pub byte_offset: u64,
    pub exact_view_bytes: u64,
    pub logical_record_stride: u32,
    pub logical_records: u32,
    pub raw_word_stride: u32,
    pub source_reads: bool,
    pub source_writes: bool,
    pub portable_access: String,
}
impl StructuredViewContract {
    /// Descriptor comparison metadata, not an ownership/execution capability.
    /// Derive the expected contract from the authenticated profile, not a caller.
    pub fn validate_bound_range(&self, offset: u64, bytes: u64) -> Result<(), ShaderError> {
        if offset != self.byte_offset || bytes != self.exact_view_bytes {
            return Err(ShaderError::Unsupported(
                "exact zero-offset fluid storage view required".into(),
            ));
        }
        Ok(())
    }
}
pub fn structured_views(stage: FluidStage) -> Vec<StructuredViewContract> {
    let mut v = vec![StructuredViewContract {
        original_register: "u0".into(),
        group: 2,
        binding: 96,
        byte_offset: 0,
        exact_view_bytes: 16384,
        logical_record_stride: 32,
        logical_records: 512,
        raw_word_stride: 4,
        source_reads: stage != FluidStage::Update0,
        source_writes: stage == FluidStage::Update0,
        portable_access: "read_write".into(),
    }];
    if stage != FluidStage::Update0 {
        v.push(StructuredViewContract {
            original_register: "u1".into(),
            group: 2,
            binding: 97,
            byte_offset: 0,
            exact_view_bytes: 65536,
            logical_record_stride: 64,
            logical_records: 1024,
            raw_word_stride: 4,
            source_reads: stage == FluidStage::Accumulate0,
            source_writes: stage == FluidStage::Cull0,
            portable_access: "read_write".into(),
        })
    }
    v
}
pub fn convert(
    bytes: &[u8],
    p: &OriginalComputeProfile,
    domain: &FluidDomain,
) -> Result<(crate::ConvertedShader, Vec<u8>), ShaderError> {
    let stage = stage_for(p)?;
    domain.validate(stage)?;
    let (storage, sr) = crate::fluid_storage::lower(bytes, stage, domain)?;
    let (neutral, rr) = crate::fluid_registers::lower(&storage, stage)?;
    validate_reports(stage, &sr, &rr)?;
    let options = crate::ConversionOptions {
        r32_uint_bindings: vec![],
        draw_base_instance: None,
        triangle_list_only: false,
    };
    let (mut artifact, lowered) = crate::convert_inner(&neutral, &options, &[], None, true)?;
    if crate::sha256(&lowered) != expected_lowered(stage) {
        return Err(ShaderError::Invalid(
            "exact fluid final instruction identity".into(),
        ));
    }
    artifact.input_sha256 = crate::sha256(bytes);
    artifact.fluid_storage_lowering = Some(sr);
    artifact.fluid_register_lowering = Some(rr);
    Ok((artifact, lowered))
}
pub fn validate_identity(i: &crate::cache::CacheIdentity) -> Result<(), ShaderError> {
    let s = FluidStage::ALL
        .into_iter()
        .find(|s| profile(*s).identity == i.source_profile)
        .ok_or_else(|| ShaderError::Unsupported("fluid cache stage".into()))?;
    let p = profile(s);
    let domain = i
        .fluid_domain
        .as_ref()
        .ok_or_else(|| ShaderError::Unsupported("explicit fluid domain required".into()))?;
    domain.validate(s)?;
    if i.fluid_lowering_revision.as_deref() != Some(REVISION)
        || i.original_resource_sha256 != p.resource_sha256
        || i.original_dxbc_sha256 != p.dxbc_sha256
        || i.source_stage != "cs"
        || i.source_uri != format!("d2rvs://{}/cs.dxbc", p.identity)
        || i.translated_spirv_sha256 != expected_spirv(s)
        || i.descriptor_remap_revision != crate::compiler::COMPUTE_REMAP_REVISION
        || !i.typed_buffer_views.is_empty()
        || i.null_srv_fixture.is_some()
        || !i.additional_null_srv_fixtures.is_empty()
        || i.lut_storage_view.is_some()
        || i.display_register_revision.is_some()
        || !i.options.r32_uint_bindings.is_empty()
        || i.options.draw_base_instance.is_some()
        || i.options.triangle_list_only
    {
        return Err(ShaderError::Unsupported(
            "exact fluid cache/source/options domain".into(),
        ));
    }
    Ok(())
}
