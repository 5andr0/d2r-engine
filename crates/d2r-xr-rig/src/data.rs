//! The synthetic test data in git (`crates/d2r-xr-rig/data`).

use crate::hand::HandSequence;
use crate::ik::ArmPath;

pub const HAND_SEQUENCES_JSON: &str = include_str!("../data/hand_sequences.json");
pub const ARM_PATHS_JSON: &str = include_str!("../data/arm_paths.json");

pub fn hand_sequences() -> crate::Result<Vec<HandSequence>> {
    let v: serde_json::Value = serde_json::from_str(HAND_SEQUENCES_JSON).map_err(|e| crate::Error::Invalid(format!("hand sequences: {e}")))?;
    serde_json::from_value(v["sequences"].clone()).map_err(|e| crate::Error::Invalid(format!("hand sequences: {e}")))
}
pub fn arm_paths() -> crate::Result<Vec<ArmPath>> {
    let v: serde_json::Value = serde_json::from_str(ARM_PATHS_JSON).map_err(|e| crate::Error::Invalid(format!("arm paths: {e}")))?;
    serde_json::from_value(v["paths"].clone()).map_err(|e| crate::Error::Invalid(format!("arm paths: {e}")))
}
