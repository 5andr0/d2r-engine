//! Exact strict UNIT transport; unreachable reads are not D3D12 zero results.
use crate::{
    ShaderError,
    compiler::{OriginalProfile, Stage},
    standard_rock_unit::{self as unit, UnitWitness},
};
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub revision: String,
    pub input_sha256: String,
    pub output_sha256: String,
    pub compatible_null_results: Vec<crate::null_srv::NullSrvReport>,
    pub unobserved_mismatched_array_results: Vec<crate::null_srv::NullSrvReport>,
    pub unobserved_semantics: String,
    pub witness: unit::Summary,
}
pub fn specialize(
    bytes: &[u8],
    p: &OriginalProfile,
    w: &UnitWitness,
) -> Result<(Vec<u8>, Report), ShaderError> {
    if !unit::is_profile(p) || crate::sha256(bytes) != unit::expected_spirv(p.stage) {
        return Err(ShaderError::Unsupported(
            "strict UNIT exact source/profile".into(),
        ));
    }
    let mut current = bytes.to_vec();
    let mut compatible = vec![];
    let mut unobserved = vec![];
    if p.stage == Stage::Fragment {
        for f in &w.summary().null_images {
            let (next, r) = if (62..=64).contains(&f.binding) {
                crate::null_srv::lower_unobserved(&current, f)?
            } else {
                crate::null_srv::lower_checked(&current, f)?
            };
            current = next;
            if (62..=64).contains(&f.binding) {
                unobserved.push(r)
            } else {
                compatible.push(r)
            }
        }
    }
    let report=Report{revision:unit::REVISION.into(),input_sha256:crate::sha256(bytes),output_sha256:crate::sha256(&current),compatible_null_results:compatible,unobserved_mismatched_array_results:unobserved,unobserved_semantics:"UNOBSERVED under sealed UNIT low6count0; inert CopyObject typedConstantNull is not a native zero-read claim; original loops/math/realbuffer/high-byteUNIT retained".into(),witness:w.summary().clone()};
    Ok((current, report))
}
