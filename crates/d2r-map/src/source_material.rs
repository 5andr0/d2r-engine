//! Conditional fresh-initial scalar substage for four authenticated materials.
//! This is not a completed constructor, current native material, full bank or draw permit.
use crate::{
    authority::parse_sha,
    bank::{Error, Result},
    encoded,
    snapshot::Snapshot,
    source_request::{Association, RequestWitness, SourceRequestInput, UnsupportedReason},
};
use serde_json::Value;
use std::sync::Arc;

pub const SCALAR_PROFILE: &str = "RetainedStandardFreshInitial16V1";
pub const SCALAR_MANIFEST_SHA: &str = "adf41234af2bb2dc01d03854d67b4e886153c0a43aebe1e0d494833cb10fc905";
pub const SCALAR_CHECKS_SHA: &str = "039736eb1a8481d3c51d636d40ebcafec6c485f79cdf644a6d801166ffd501d6";
pub const SCALAR_RESULT_SHA: &str = "eb6bdc651e7d0418d539b43cbc4b80ec8253e494e30dd9f394a32737e659235b";
const TARGET_SHA: &str = "3a48fc674b3bbe8eb91651a4c2576d5d580c78fb6a6467b7c7e2cdad36bf7f49";
const CASES: [(usize, &str); 4] = [
    (4, "riverrocks_MAT_J"),
    (5, "fieldstone_MAT_A"),
    (6, "act1_outdoors_stones_act1_outdoors_stones_i"),
    (7, "fieldstone_MAT_A"),
];
/// Source-consumed names; absence is different from an explicit zero of any type.
pub const SCALAR_NAMES: [&str; 7] = [
    "PrimaryAlphaThresholdEnabled",
    "PrimaryAlphaThreshold",
    "SecondaryAlphaThresholdEnabled",
    "SecondaryAlphaThreshold",
    "MaterialThresholdEnabled",
    "MaterialThreshold",
    "EmissiveIntensity",
];
fn need(ok: bool, message: &'static str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Error::Invalid(message))
    }
}
fn pinned(snapshot: &Snapshot, sha: &str) -> Result<Value> {
    need(
        snapshot.sha256() == parse_sha(sha)?,
        "initial scalar evidence hash",
    )?;
    Ok(encoded::parse_json(snapshot.bytes())?)
}
fn require_absent<'a>(names: impl IntoIterator<Item = &'a str>) -> Result<()> {
    for name in names {
        need(
            !SCALAR_NAMES.contains(&name),
            "initial scalar requires seven absent source names",
        )?;
    }
    Ok(())
}
fn validate_checks(checks: &Value) -> Result<()> {
    let rows = checks["cases"]
        .as_array()
        .ok_or(Error::Invalid("initial scalar evidence cases"))?;
    need(rows.len() == CASES.len(), "initial scalar case count")?;
    for (row, (ordinal, material)) in rows.iter().zip(CASES) {
        need(
            row["case"].as_u64() == Some(ordinal as u64)
                && row["source_material"].as_str() == Some(material)
                && row["fresh_construction_scalar_block_hex"].as_str()
                    == Some("00000000000000000000000000000000"),
            "initial scalar exact case and bytes",
        )?;
        let fields = row["actual_fields"]
            .as_object()
            .ok_or(Error::Invalid("initial scalar source fields"))?;
        need(
            fields.len() == SCALAR_NAMES.len(),
            "initial scalar seven evidence names",
        )?;
        for name in SCALAR_NAMES {
            need(
                fields
                    .get(name)
                    .and_then(Value::as_array)
                    .is_some_and(Vec::is_empty),
                "initial scalar absent evidence field",
            )?;
        }
    }
    Ok(())
}

#[derive(Clone)]
pub struct InitialScalarEvidence {
    pub scalar_manifest_snapshot: Snapshot,
    pub scalar_checks_snapshot: Snapshot,
    pub scalar_result_snapshot: Snapshot,
}
struct CasePayload {
    ordinal: usize,
    material: &'static str,
    bytes: [u8; 16],
}
struct Profile {
    // Preserve the exact authenticated immutable evidence owners, without per-draw copies.
    _evidence: InitialScalarEvidence,
    cases: [CasePayload; 4],
    upload: ConditionalScalarUploadEvidence,
}
#[derive(Clone)]
pub struct RetainedStandardFreshInitial16 {
    inner: Arc<Profile>,
}
impl RetainedStandardFreshInitial16 {
    pub fn load(evidence: InitialScalarEvidence) -> Result<Self> {
        let manifest = pinned(&evidence.scalar_manifest_snapshot, SCALAR_MANIFEST_SHA)?;
        let checks = pinned(&evidence.scalar_checks_snapshot, SCALAR_CHECKS_SHA)?;
        let result = pinned(&evidence.scalar_result_snapshot, SCALAR_RESULT_SHA)?;
        need(
            manifest["schema"].as_str() == Some("private-standard-material-source32/v1")
                && result["target_sha256"].as_str() == Some(TARGET_SHA),
            "initial scalar source profile",
        )?;
        let refs = manifest["refs"]
            .as_array()
            .ok_or(Error::Invalid("initial scalar evidence references"))?;
        for expected in [SCALAR_CHECKS_SHA, SCALAR_RESULT_SHA] {
            need(
                refs.iter().any(|r| r["sha256"].as_str() == Some(expected)),
                "initial scalar evidence binding",
            )?;
        }
        validate_checks(&checks)?;
        Ok(Self {
            inner: Arc::new(Profile {
                _evidence: evidence,
                // Exact admitted fresh-zero initializer + seven absent fields, not a general fallback.
                cases: CASES.map(|(ordinal, material)| CasePayload {
                    ordinal,
                    material,
                    bytes: [0; 16],
                }),
                upload: ConditionalScalarUploadEvidence { _sealed: () },
            }),
        })
    }
    pub fn derive(&self, association: &Association) -> Result<ScalarAssociation> {
        association.check_current()?;
        let witness = match association {
            Association::Unsupported(reason) => {
                return Ok(ScalarAssociation::Unsupported(UnsupportedScalars {
                    input: reason.input().clone(),
                    reason: reason.reason(),
                }));
            }
            Association::Matched(witness) => witness,
        };
        need(
            witness.proof_sha256() == parse_sha(crate::source_request::PROOF_SHA)?
                && witness.settings_id() == crate::source_request::PROFILE,
            "initial scalar retained witness profile",
        )?;
        let index = self
            .inner
            .cases
            .iter()
            .position(|c| c.ordinal == witness.case_ordinal())
            .ok_or(Error::Invalid("initial scalar unproved case"))?;
        let facts = witness.input().material_facts()?;
        let material = facts.selected()?;
        need(
            facts.material_index() == 0 && material.name == self.inner.cases[index].material,
            "initial scalar source material association",
        )?;
        need(
            material.extended.present() && !material.extended.is_null(),
            "initial scalar original ExtendedData",
        )?;
        // Reject any present consumed name regardless of type, width, value or duplicates.
        require_absent(material.extended.fields().iter().map(|f| f.name()))?;
        witness.check_current()?;
        Ok(ScalarAssociation::Supported(InitialScalarView {
            witness: witness.clone(),
            profile: self.clone(),
            index,
        }))
    }
    /// Descriptive physical payload size; evidence/owner metadata is separate from the texture Domain.
    pub fn payload_bytes(&self) -> usize {
        4 * 16
    }
}

#[derive(Clone)]
pub enum ScalarAssociation {
    Supported(InitialScalarView),
    Unsupported(UnsupportedScalars),
}
impl ScalarAssociation {
    pub fn input(&self) -> &SourceRequestInput {
        match self {
            Self::Supported(v) => v.witness.input(),
            Self::Unsupported(v) => &v.input,
        }
    }
    pub fn check_current(&self) -> Result<()> {
        self.input().check_current()
    }
    pub fn check(&self) -> Result<()> {
        self.check_current()
    }
    pub fn require_input(&self, input: &SourceRequestInput) -> Result<()> {
        self.check_current()?;
        input.check_current()?;
        need(
            self.input().same_input(input),
            "initial scalar foreign input owner",
        )
    }
}
#[derive(Clone)]
pub struct UnsupportedScalars {
    input: SourceRequestInput,
    reason: UnsupportedReason,
}
impl UnsupportedScalars {
    pub fn input(&self) -> &SourceRequestInput {
        &self.input
    }
    pub fn check_current(&self) -> Result<()> {
        self.input.check_current()
    }
    pub fn reason(&self) -> UnsupportedReason {
        self.reason
    }
}
#[derive(Clone)]
pub struct InitialScalarView {
    witness: RequestWitness,
    profile: RetainedStandardFreshInitial16,
    index: usize,
}
impl InitialScalarView {
    pub fn check_current(&self) -> Result<()> {
        self.witness.check_current()
    }
    pub fn check(&self) -> Result<()> {
        self.check_current()
    }
    pub fn require_input(&self, input: &SourceRequestInput) -> Result<()> {
        self.check_current()?;
        input.check_current()?;
        need(
            self.witness.input().same_input(input),
            "initial scalar foreign input owner",
        )
    }
    /// Instantaneous source-liveness observation, not a future bind/draw or current native material permit.
    pub fn bytes(&self) -> Result<&[u8; 16]> {
        self.check_current()?;
        Ok(&self.profile.inner.cases[self.index].bytes)
    }
    pub fn witness(&self) -> &RequestWitness {
        &self.witness
    }
    pub fn case_ordinal(&self) -> usize {
        self.profile.inner.cases[self.index].ordinal
    }
    pub fn profile_id(&self) -> &'static str {
        SCALAR_PROFILE
    }
    pub fn source_proof_sha256(&self) -> [u8; 32] {
        parse_sha(SCALAR_MANIFEST_SHA).expect("constant SHA")
    }
    pub fn same_payload_allocation(&self, other: &Self) -> bool {
        self.index == other.index && Arc::ptr_eq(&self.profile.inner, &other.profile.inner)
    }
    pub fn upload_evidence(&self) -> Result<&ConditionalScalarUploadEvidence> {
        self.check_current()?;
        Ok(&self.profile.inner.upload)
    }
}
/// Source-only description. No actual offset/resource/pass/root identity is supplied.
pub struct ConditionalScalarUploadEvidence {
    _sealed: (),
}
impl ConditionalScalarUploadEvidence {
    pub fn copy_bytes(&self) -> usize {
        16
    }
    pub fn original_allocation_alignment(&self) -> usize {
        256
    }
    pub fn conditional_mapping(&self) -> &'static str {
        "key21 -> PS b4/space0 ONLY under Source32 retained root layout; actual selected pass/root/backend unavailable"
    }
    pub fn scope(&self) -> &'static str {
        "fresh initial scalar substage conditional on constructor reachability; no helper success/current state/full bank/Ready"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn valid_checks() -> Value {
        json!({"cases":CASES.map(|(ordinal, material)|json!({"case":ordinal,"source_material":material,
            "fresh_construction_scalar_block_hex":"00000000000000000000000000000000",
            "actual_fields":SCALAR_NAMES.into_iter().map(|n|(n,Vec::<u8>::new())).collect::<std::collections::BTreeMap<_,_>>() }))})
    }
    #[test]
    fn every_present_scalar_name_rejects_including_explicit_zero_and_duplicates() {
        assert!(require_absent(["technique", "IsDoubleSided"]).is_ok());
        for name in SCALAR_NAMES {
            // Neither a value nor storage/type is consulted: even zero/malformed/pointer fields cannot pass.
            assert!(require_absent(["technique", name]).is_err());
            assert!(require_absent([name, name]).is_err());
        }
        assert!(require_absent(["EmissiveIntensity"]).is_err());
    }
    #[test]
    fn case_order_field_absence_and_initial_bits_are_exact() {
        let good = valid_checks();
        validate_checks(&good).unwrap();
        for i in 0..4 {
            let mut v = good.clone();
            v["cases"][i]["case"] = json!(99);
            assert!(validate_checks(&v).is_err());
            let mut v = good.clone();
            v["cases"][i]["source_material"] = json!("unrelated");
            assert!(validate_checks(&v).is_err());
            let mut v = good.clone();
            v["cases"][i]["fresh_construction_scalar_block_hex"] =
                json!("00000080000000000000000000000000");
            assert!(validate_checks(&v).is_err());
            for name in SCALAR_NAMES {
                for value in [
                    json!([0]),
                    json!(null),
                    json!(0),
                    json!({"type":"Real32","bytes":"00000000"}),
                ] {
                    let mut v = good.clone();
                    v["cases"][i]["actual_fields"][name] = value;
                    assert!(validate_checks(&v).is_err());
                }
                let mut v = good.clone();
                v["cases"][i]["actual_fields"]
                    .as_object_mut()
                    .unwrap()
                    .remove(name);
                assert!(validate_checks(&v).is_err());
            }
        }
        let mut v = good.clone();
        v["cases"].as_array_mut().unwrap().pop();
        assert!(validate_checks(&v).is_err());
    }
    #[test]
    fn arbitrary_immutable_evidence_cannot_mint_initial_payload_profile() {
        let a = d2r_assets::source::AssetBytes::new("negative", b"{}".to_vec());
        let s = Snapshot::admit(&a, 2, a.sha256()).unwrap();
        assert!(
            RetainedStandardFreshInitial16::load(InitialScalarEvidence {
                scalar_manifest_snapshot: s.clone(),
                scalar_checks_snapshot: s.clone(),
                scalar_result_snapshot: s
            })
            .is_err()
        );
    }
}
