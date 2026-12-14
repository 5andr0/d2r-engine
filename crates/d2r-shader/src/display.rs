//! Exact original display programs; host/pass bindings remain explicit.
use crate::{
    ShaderError,
    compiler::{ComputeStage, OriginalComputeProfile, OriginalProfile, Stage},
};
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum DisplayGraphics {
    Fullscreen0,
    Tonemap0,
    BloomCutoff0,
    BloomDownsample1,
    BloomApply2,
}
impl DisplayGraphics {
    pub const ALL: [Self; 5] = [
        Self::Fullscreen0,
        Self::Tonemap0,
        Self::BloomCutoff0,
        Self::BloomDownsample1,
        Self::BloomApply2,
    ];
}
pub fn profile(shader: DisplayGraphics) -> OriginalProfile {
    use DisplayGraphics::*;
    let (id, stage, file, resource, bytes, offset, count, dxbc, descriptors) = match shader {
        Fullscreen0 => (
            "fullscreen0",
            Stage::Vertex,
            "vs_fullscreen_v.bin",
            "a266bd1a1ca6e1822b5841168b2ef518ffc2e87be2942f0e96713bc333195742",
            720,
            236,
            484,
            "1564f4db2b4f0b7dab1e4348b36a414f6c68ad8503775bc74b14b5af86c3e302",
            1,
        ),
        Tonemap0 => (
            "tonemap0",
            Stage::Fragment,
            "ps_tonemap_p.bin",
            "2079363c4d0e676cf43131574ee02297af57beef984fd32021fd868c7106fe5d",
            1036,
            236,
            800,
            "92ddaeffd38a25fe9ac093080a9eb0c09fa43f059dac8377b2927842c19c641c",
            4,
        ),
        BloomCutoff0 => (
            "bloom-cutoff0",
            Stage::Fragment,
            "ps_bloom_cutoff_p.bin",
            "f29d52be1e23def589bc2cbeda55c9141dfdb2e88fbfa2c0ab2f254b3df17114",
            804,
            236,
            568,
            "c93b122b49a07edd8f8eb6b89f190259a669f8b5bc389d160d1fec744a286a93",
            3,
        ),
        BloomDownsample1 => (
            "bloom-downsample1",
            Stage::Fragment,
            "ps_bloom_downsample_p.bin",
            "96c26e6f57ffe213dceb4bddd4968190d0f0cd63bbf1fa4c30fb44fa1e9aff73",
            2936,
            1376,
            1560,
            "5a4f49ae826fe558ba7e2e47831357faf307c9eacbcbab3c96e8d8c61a0fc29d",
            3,
        ),
        BloomApply2 => (
            "bloom-apply2",
            Stage::Fragment,
            "ps_bloom_apply_p.bin",
            "89d69a1203f8689dde6f29ac3270d2af408e361199b87e703e43868840983c41",
            7004,
            1740,
            1080,
            "3ada55ffe9cbed56ada9c82979ca0bc53575a3c35bf51f84a912680b73977aae",
            3,
        ),
    };
    OriginalProfile {
        identity: format!("accepted177-display-{id}-v1"),
        stage,
        path: format!("data/hd/shaders/{file}"),
        resource_sha256: resource.into(),
        resource_bytes: bytes,
        offset,
        byte_count: count,
        dxbc_sha256: dxbc.into(),
        descriptor_count: descriptors,
    }
}
pub fn validate_profile(p: &OriginalProfile) -> Result<(), ShaderError> {
    if DisplayGraphics::ALL.into_iter().any(|s| profile(s) == *p) {
        Ok(())
    } else {
        Err(ShaderError::Unsupported(
            "exact original accepted display graphics profile required".into(),
        ))
    }
}
pub fn graphics_for_identity(id: &str) -> Option<DisplayGraphics> {
    DisplayGraphics::ALL
        .into_iter()
        .find(|&s| profile(s).identity == id)
}
pub fn expected_graphics_spirv(s: DisplayGraphics) -> &'static str {
    match s {
        DisplayGraphics::Fullscreen0 => {
            "31d35a5cbf3004a1d6c365908278d39526a81d63c57abfdfa675951d277aa413"
        }
        DisplayGraphics::Tonemap0 => {
            "1e01f98fa722ac7fa8cd521be52cb542d30e2eaed6bff4d638c9e2ca606d0a7a"
        }
        DisplayGraphics::BloomCutoff0 => {
            "0e4a7ad550189e3d10329c6b38aec1ab8ebc02c5952863caa55f0c7f66cf420d"
        }
        DisplayGraphics::BloomDownsample1 => {
            "b0e0f902b9507476813d49d9c75b24487ae21b669548f6e2d531da4de538486e"
        }
        DisplayGraphics::BloomApply2 => {
            "73454a851b5e85d1353cdb03ab47c41d98ae72b469017a6e56c1dbd85aac4ee6"
        }
    }
}
pub fn validate_graphics_identity(i: &crate::cache::CacheIdentity) -> Result<(), ShaderError> {
    let s = graphics_for_identity(&i.source_profile)
        .ok_or_else(|| ShaderError::Unsupported("display graphics identity".into()))?;
    let p = profile(s);
    if i.original_resource_sha256 != p.resource_sha256
        || i.original_dxbc_sha256 != p.dxbc_sha256
        || i.source_stage != p.stage.name()
        || i.source_uri != format!("d2rvs://{}/{}.dxbc", p.identity, p.stage.name())
        || i.translated_spirv_sha256 != expected_graphics_spirv(s)
        || i.descriptor_remap_revision != crate::compiler::descriptor_remap_revision(&p)
        || !i.typed_buffer_views.is_empty()
        || i.null_srv_fixture.is_some()
        || !i.additional_null_srv_fixtures.is_empty()
        || i.lut_storage_view.is_some()
        || i.display_register_revision.as_deref()
            != if s == DisplayGraphics::BloomApply2 {
                Some(crate::display_apply_registers::REVISION)
            } else {
                None
            }
        || !i.options.r32_uint_bindings.is_empty()
        || i.options.draw_base_instance.is_some()
        || !i.options.triangle_list_only
    {
        return Err(ShaderError::Unsupported(
            "exact display graphics cache/source contract".into(),
        ));
    }
    Ok(())
}
pub fn convert_graphics(
    bytes: &[u8],
    p: &OriginalProfile,
    options: &crate::ConversionOptions,
) -> Result<(crate::ConvertedShader, Vec<u8>), ShaderError> {
    validate_profile(p)?;
    let s = graphics_for_identity(&p.identity).unwrap();
    if crate::sha256(bytes) != expected_graphics_spirv(s)
        || !options.r32_uint_bindings.is_empty()
        || options.draw_base_instance.is_some()
        || !options.triangle_list_only
    {
        return Err(ShaderError::Unsupported(
            "exact translated display graphics/options".into(),
        ));
    }
    if s == DisplayGraphics::BloomApply2 {
        let (specialized, report) = crate::display_apply_registers::transform(bytes)?;
        let (mut artifact, lowered) = crate::convert_inner(&specialized, options, &[], None, true)?;
        artifact.input_sha256 = crate::sha256(bytes);
        artifact.display_register_lowering = Some(report);
        Ok((artifact, lowered))
    } else {
        crate::convert_inner(bytes, options, &[], None, true)
    }
}
pub fn validate_compute_identity(i: &crate::cache::CacheIdentity) -> Result<(), ShaderError> {
    let p = compute_profile();
    let view = i
        .lut_storage_view
        .as_ref()
        .ok_or_else(|| ShaderError::Unsupported("explicit LUT storage view required".into()))?;
    view.validate(&i.compiler)?;
    if i.source_profile != p.identity
        || i.source_stage != "cs"
        || i.source_uri != format!("d2rvs://{}/cs.dxbc", p.identity)
        || i.original_resource_sha256 != p.resource_sha256
        || i.original_dxbc_sha256 != p.dxbc_sha256
        || i.translated_spirv_sha256 != crate::display_storage::INPUT_SHA
        || i.descriptor_remap_revision != crate::compiler::COMPUTE_REMAP_REVISION
        || !i.typed_buffer_views.is_empty()
        || i.null_srv_fixture.is_some()
        || !i.additional_null_srv_fixtures.is_empty()
        || !i.options.r32_uint_bindings.is_empty()
        || i.options.draw_base_instance.is_some()
        || i.options.triangle_list_only
        || i.display_register_revision.is_some()
    {
        return Err(ShaderError::Unsupported(
            "exact LUT compute cache/source contract".into(),
        ));
    }
    Ok(())
}
pub fn convert_compute(
    bytes: &[u8],
    p: &OriginalComputeProfile,
    compiler: &crate::compiler::CompilerIdentity,
    view: &crate::display_storage::LutStorageView,
) -> Result<(crate::ConvertedShader, Vec<u8>), ShaderError> {
    validate_compute_profile(p)?;
    let (specialized, report) = crate::display_storage::lower(bytes, view, compiler)?;
    let options = crate::ConversionOptions {
        r32_uint_bindings: vec![],
        draw_base_instance: None,
        triangle_list_only: false,
    };
    let (mut artifact, lowered) = crate::convert_inner(&specialized, &options, &[], None, true)?;
    artifact.input_sha256 = crate::sha256(bytes);
    artifact.display_storage_lowering = Some(report);
    Ok((artifact, lowered))
}
pub fn compute_profile() -> OriginalComputeProfile {
    OriginalComputeProfile {
        identity: "accepted177-display-lut-combine1-v1".into(),
        stage: ComputeStage::Compute,
        path: "data/hd/shaders/cs_lut_combine_c.bin".into(),
        resource_sha256: "d151dbb0d79af4bd3daf505ca8cb91499c7955cc9ff212e90a8bdf04de32809d".into(),
        resource_bytes: 9084,
        offset: 936,
        byte_count: 8148,
        dxbc_sha256: "1b63a86b1604c28719c5dc9169ddac555269ae55247c98f322dea6e1461f046b".into(),
        descriptor_count: 4,
    }
}
pub fn validate_compute_profile(p: &OriginalComputeProfile) -> Result<(), ShaderError> {
    if *p == compute_profile() {
        Ok(())
    } else {
        Err(ShaderError::Unsupported(
            "exact original LUT_COMBINE1 compute profile required".into(),
        ))
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImageDeclaration {
    pub result_id: u32,
    pub sampled_type: u32,
    pub dimension: u32,
    pub depth: u32,
    pub arrayed: u32,
    pub multisampled: u32,
    pub sampled: u32,
    pub format: u32,
}
/// Reports original translated storage format before any descriptor legalization.
/// Numeric enumerants are SPIR-V declarations, not an inferred D3D12 view.
pub fn inspect_images(bytes: &[u8]) -> Result<Vec<ImageDeclaration>, ShaderError> {
    let (_, ins) = crate::lower::parse(bytes)?;
    if ins.iter().any(|i| i.op == 25 && i.args.len() < 8) {
        return Err(ShaderError::Invalid("image declaration extent".into()));
    }
    Ok(ins
        .iter()
        .filter(|i| i.op == 25)
        .map(|i| ImageDeclaration {
            result_id: i.args[0],
            sampled_type: i.args[1],
            dimension: i.args[2],
            depth: i.args[3],
            arrayed: i.args[4],
            multisampled: i.args[5],
            sampled: i.args[6],
            format: i.args[7],
        })
        .collect())
}

/// Original final-output programs: the R8 vignette mask producer (`create_vignette_p`) and the
/// final upsample (`upsample_p`). Kept apart from [`DisplayGraphics`] so the accepted display
/// catalogue and its translated-SPIR-V pins are unchanged.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum FinalDisplayGraphics {
    CreateVignette0,
    Upsample0,
}
impl FinalDisplayGraphics {
    pub const ALL: [Self; 2] = [Self::CreateVignette0, Self::Upsample0];
}
/// Installed resources of the pinned game storage (whole resource, DXBC at 236).
pub fn final_profile(shader: FinalDisplayGraphics) -> OriginalProfile {
    use FinalDisplayGraphics::*;
    let (id, file, resource, bytes, count, dxbc, descriptors) = match shader {
        CreateVignette0 => (
            "create-vignette0",
            "ps_create_vignette_p.bin",
            "bf60c8c8a37b0ccff2613c04eaaa2f0cfae106da45a5b30d4e0cd42aebf00c7f",
            2524,
            2288,
            "b8c4395239005d236e23c98fb7ae95985b83e0796121a5380e08e55ed3943405",
            3,
        ),
        Upsample0 => (
            "upsample0",
            "ps_upsample_p.bin",
            "31cec92ddf2c28d4990c597a4c70541f52e65d9dcc6d5eaf5ad097a515f63cdb",
            1420,
            1184,
            "fd41614a296da82a1d79db559e3f71b5de0dd486694382b648ada8c0a35dddbb",
            5,
        ),
    };
    OriginalProfile {
        identity: format!("light1124-display-{id}-v1"),
        stage: Stage::Fragment,
        path: format!("data/hd/shaders/{file}"),
        resource_sha256: resource.into(),
        resource_bytes: bytes,
        offset: 236,
        byte_count: count,
        dxbc_sha256: dxbc.into(),
        descriptor_count: descriptors,
    }
}
pub fn validate_final_profile(p: &OriginalProfile) -> Result<(), ShaderError> {
    if FinalDisplayGraphics::ALL.into_iter().any(|s| final_profile(s) == *p) {
        Ok(())
    } else {
        Err(ShaderError::Unsupported(
            "exact original final display graphics profile required".into(),
        ))
    }
}
