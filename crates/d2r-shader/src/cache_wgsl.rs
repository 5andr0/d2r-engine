//! Cache text is bound to accepted final SPIR-V, not its own self-hash.
//! Original->lowered lineage is still supplied by existing family/producer gates.
use crate::ShaderError;
pub(crate) const REVISION: &str = "accepted-lowered-canonical-wgsl-v1";
pub(crate) fn verify(lowered: &[u8], cached: &str) -> Result<(), ShaderError> {
    let canonical = crate::compiler::emit_final_spirv(lowered)?;
    if canonical.wgsl.as_bytes() != cached.as_bytes() {
        return Err(ShaderError::Invalid(format!(
            "canonical WGSL differs from accepted lowered SPIR-V ({REVISION})"
        )));
    }
    Ok(())
}
