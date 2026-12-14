//! Exact original transparent-resolve0 source profiles of the accepted display set.
//! Its fourth texture is an actual host-created zero resource, not a null SRV.
use crate::{
    ShaderError,
    compiler::{OriginalProfile, Stage},
};
pub const PROFILE_ID: &str = "accepted177-transparent-resolve0-v1";
pub fn profile(stage: Stage) -> OriginalProfile {
    let (file, resource, bytes, count, dxbc, descriptors) = match stage {
        Stage::Vertex => (
            "vs_transparent_resolve.bin",
            "b5055eacb3141560dff4a82b0a4724b8a435a155a0c35630461b6999d8d86f9b",
            664,
            428,
            "a23789185ad92ecd1f4fda84538b3e114498e0d3d68da36dcff0c3a81ca9a177",
            1,
        ),
        Stage::Fragment => (
            "ps_transparent_resolve.bin",
            "67278bd86fcdfcc88fe1f77c7f13f337b73279bcb57843d9d4fc9d8729050c59",
            992,
            756,
            "37c94a4e28eae010f720e258267f9035b8b9fcfe83c3ffa5486eadddfac4364c",
            5,
        ),
    };
    OriginalProfile {
        identity: PROFILE_ID.into(),
        stage,
        path: format!("data/hd/shaders/{file}"),
        resource_sha256: resource.into(),
        resource_bytes: bytes,
        offset: 236,
        byte_count: count,
        dxbc_sha256: dxbc.into(),
        descriptor_count: descriptors,
    }
}
pub fn is_resolve(p: &OriginalProfile) -> bool {
    let q = profile(p.stage);
    p.identity == q.identity
        && p.path == q.path
        && p.resource_sha256 == q.resource_sha256
        && p.resource_bytes == q.resource_bytes
        && p.offset == q.offset
        && p.byte_count == q.byte_count
        && p.dxbc_sha256 == q.dxbc_sha256
        && p.descriptor_count == q.descriptor_count
}
/// Structural profile guard, with no missing/default source resource policy.
pub fn validate_profile(p: &OriginalProfile) -> Result<(), ShaderError> {
    if !is_resolve(p) {
        return Err(ShaderError::Unsupported(
            "exact original transparent resolve profile required".into(),
        ));
    }
    Ok(())
}
pub fn expected_spirv(stage: Stage) -> &'static str {
    match stage {
        Stage::Vertex => "31fbeca628dee9f1bd99c222a946e14bcb515844fcf93738edf29a53929d0331",
        Stage::Fragment => "8a3924506f4fd7ea6b24676dd87ec9427fa213f56bd0d3559f6bb693a405b8e4",
    }
}
pub fn validate_identity(i: &crate::cache::CacheIdentity) -> Result<(), ShaderError> {
    let stage = match i.source_stage.as_str() {
        "vs" => Stage::Vertex,
        "ps" => Stage::Fragment,
        _ => return Err(ShaderError::Unsupported("resolve stage identity".into())),
    };
    let p = profile(stage);
    if i.source_profile != PROFILE_ID
        || i.original_resource_sha256 != p.resource_sha256
        || i.original_dxbc_sha256 != p.dxbc_sha256
        || i.source_uri != format!("d2rvs://{PROFILE_ID}/{}.dxbc", stage.name())
        || i.translated_spirv_sha256 != expected_spirv(stage)
        || i.descriptor_remap_revision != crate::compiler::descriptor_remap_revision(&p)
        || !i.typed_buffer_views.is_empty()
        || i.null_srv_fixture.is_some()
        || !i.additional_null_srv_fixtures.is_empty()
        || !i.options.r32_uint_bindings.is_empty()
        || i.options.draw_base_instance.is_some()
        || !i.options.triangle_list_only
    {
        return Err(ShaderError::Unsupported(
            "exact resolve source/cache contract required".into(),
        ));
    }
    Ok(())
}
/// Source-hash-gated resolve conversion, including explicit static entrypoint
/// usage. Resource contents/pass state are the Bevy renderer's supplied inputs.
pub fn convert(
    bytes: &[u8],
    p: &OriginalProfile,
    options: &crate::ConversionOptions,
) -> Result<(crate::ConvertedShader, Vec<u8>), ShaderError> {
    validate_profile(p)?;
    if crate::sha256(bytes) != expected_spirv(p.stage)
        || !options.r32_uint_bindings.is_empty()
        || options.draw_base_instance.is_some()
        || !options.triangle_list_only
    {
        return Err(ShaderError::Unsupported(
            "exact translated resolve bytes/options required".into(),
        ));
    }
    crate::convert_inner(bytes, options, &[], None, true)
}
