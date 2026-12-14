//! The project's own prepared-artifact data definitions and accessors (copied from
//! d2r-shader-iridia cache.rs and graphics.rs, same serde form). Revalidation runs in the translator.
use crate::stage_link::LinkManifest;
use crate::{Error, Result, SourceIdentity, sha256};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
/// Sort every object recursively, independent of serde_json's map feature set.
/// Array order and numeric representations remain unchanged.
fn canonical_bytes(value: &impl Serialize) -> Result<Vec<u8>> {
    fn sorted(v: Value) -> Value {
        match v {
            Value::Object(map) => Value::Object(
                map.into_iter()
                    .map(|(k, v)| (k, sorted(v)))
                    .collect::<BTreeMap<_, _>>()
                    .into_iter()
                    .collect(),
            ),
            Value::Array(a) => Value::Array(a.into_iter().map(sorted).collect()),
            v => v,
        }
    }
    Ok(serde_json::to_vec(&sorted(serde_json::to_value(value)?))?)
}
/// Canonical metadata digest used by preparation receipts and external audits.
pub fn canonical_metadata_sha256(value: &impl Serialize) -> Result<String> {
    Ok(sha256(&canonical_bytes(value)?))
}
/// Complete converter/caller identity. Equality is necessary before replay.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CacheIdentity {
    pub schema: String,
    pub source: SourceIdentity,
    pub adapter_revision: String,
    pub dependency_lock_sha256: String,
    pub build_identity_qualification: String,
    pub consumed_build_identity_sha256: String,
    pub iridia_version: String,
    pub decoder_version: String,
    pub iridia_naga_version: String,
    pub stock_naga_version: String,
    pub program_version: u32,
    pub lifter_version: u32,
    pub precision_receipt_revision: u32,
    pub precision_policy_revision: u32,
    pub passes: BTreeMap<String, u32>,
    pub caller_contract_sha256: String,
    pub linked_interface_sha256: String,
    pub target_capabilities_sha256: String,
    pub manifest_sha256: String,
    pub payload_kind: String,
    pub payload_sha256: String,
    pub payload_bytes_sha256: String,
}
/// Owned renderer boundary. No forked Naga type or platform compiler module.
impl CacheIdentity {
    pub fn key(&self) -> Result<String> {
        Ok(sha256(&canonical_bytes(self)?))
    }
}
/// No hashing of data at load time or at runtime: the process-local mark
/// that this exact value passed `validate_artifact` or came validated from a translator preparation.
/// It replaces the former validated set keyed by the SHA-256 of the artifact JSON. It is not
/// serialized, compared or printed; a clone keeps it (the content of a `PreparedShader` cannot change:
/// its fields are private and it has no `&mut self` method); a deserialized value starts unmarked.
/// 0 = unmarked, else a process-unique id (a [`PreparedGraphics`] seal names its shaders by it).
#[derive(Default)]
pub(crate) struct ShaderMark(std::sync::atomic::AtomicU64);
impl Clone for ShaderMark {
    fn clone(&self) -> Self {
        Self(std::sync::atomic::AtomicU64::new(self.id()))
    }
}
impl PartialEq for ShaderMark {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for ShaderMark {}
impl ShaderMark {
    fn id(&self) -> u64 {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }
    /// Marks the value (idempotent) and returns its id.
    fn set(&self) -> u64 {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let cur = self.id();
        if cur != 0 {
            return cur;
        }
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        match self.0.compare_exchange(0, id, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => id,
            Err(existing) => existing,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PreparedShader {
    identity: CacheIdentity,
    caller_contract: Value,
    linked_interface: Value,
    target_capabilities: Value,
    manifest: Value,
    payload: crate::shader_payload::ShaderPayload,
    /// See [`ShaderMark`].
    #[serde(skip)]
    mark: ShaderMark,
}
/// Same output as the derived form (the mark is not printed).
impl std::fmt::Debug for PreparedShader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedShader")
            .field("identity", &self.identity)
            .field("caller_contract", &self.caller_contract)
            .field("linked_interface", &self.linked_interface)
            .field("target_capabilities", &self.target_capabilities)
            .field("manifest", &self.manifest)
            .field("payload", &self.payload)
            .finish()
    }
}
impl PreparedShader {
    /// This value passed validation in this process (no hash).
    pub(crate) fn validated(&self) -> bool {
        self.mark.id() != 0
    }
    /// Records that this value passed validation; returns its mark id.
    pub(crate) fn mark_validated(&self) -> u64 {
        self.mark.set()
    }
    pub fn identity(&self) -> &CacheIdentity {
        &self.identity
    }
    pub fn payload(&self) -> &crate::shader_payload::ShaderPayload { &self.payload }
    pub fn wgsl(&self) -> Result<&str> { self.payload.wgsl() }
    pub fn wgsl_sha256(&self) -> Result<String> { Ok(sha256(self.wgsl()?.as_bytes())) }
    pub fn manifest(&self) -> &Value {
        &self.manifest
    }
    pub fn caller_contract(&self) -> &Value {
        &self.caller_contract
    }
    pub fn linked_interface(&self) -> &Value {
        &self.linked_interface
    }
    pub fn target_capabilities(&self) -> &Value {
        &self.target_capabilities
    }
    pub fn stage(&self) -> crate::Stage {
        self.identity.source.stage
    }
    pub fn entry_point(&self) -> Result<&str> {
        self.manifest["entry_point"]
            .as_str()
            .ok_or_else(|| Error::Invalid("prepared entry point".into()))
    }
    pub fn binding_layout(&self) -> Result<crate::resource_contract::BindingManifest> {
        Ok(serde_json::from_value(self.manifest["bindings"].clone())?)
    }
    pub fn resource_contract(&self) -> Result<crate::resource_contract::CallerContract> {
        Ok(serde_json::from_value(
            self.caller_contract["resources"].clone(),
        )?)
    }
    pub fn draw_transport(&self) -> Result<Option<crate::stage_link::DrawManifest>> {
        Ok(serde_json::from_value(self.manifest["draw"].clone())?)
    }
    pub fn target_contract(&self) -> Result<crate::TargetContract> {
        Ok(serde_json::from_value(self.target_capabilities.clone())?)
    }
    /// Revalidate a decoded prepared artifact; this does not attest actual GPU
    /// resource presence or execution.
    pub fn validate_artifact(&self) -> Result<()> {
        crate::rpc::validate_shader(self)
    }
}
pub const GRAPHICS_SCHEMA: &str = "d2r-iridia50-graphics-v1";

/// What a validated [`PreparedGraphics`] was: its own fields and the mark ids of its
/// two shaders. The fields of `PreparedGraphics` are public, so a clone can be changed (another
/// profile, linkage or shader); such a value no longer matches its seal and is validated again.
struct GraphicsSeal {
    schema: String,
    profile: String,
    requires_host_profile_admission: bool,
    linkage: LinkManifest,
    vertex: u64,
    fragment: u64,
}
/// The process-local validation seal of a [`PreparedGraphics`] (not serialized,
/// compared or printed; a clone keeps it; a deserialized value starts unsealed).
#[derive(Default)]
pub(crate) struct GraphicsMark(std::sync::Mutex<Option<std::sync::Arc<GraphicsSeal>>>);
impl GraphicsMark {
    fn get(&self) -> Option<std::sync::Arc<GraphicsSeal>> {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}
impl Clone for GraphicsMark {
    fn clone(&self) -> Self {
        Self(std::sync::Mutex::new(self.get()))
    }
}
impl PartialEq for GraphicsMark {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for GraphicsMark {}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedGraphics {
    pub schema: String,
    pub profile: String,
    pub requires_host_profile_admission: bool,
    pub vertex: PreparedShader,
    pub fragment: PreparedShader,
    pub linkage: LinkManifest,
    /// See [`GraphicsMark`].
    #[serde(skip)]
    mark: GraphicsMark,
}
/// Same output as the derived form (the seal is not printed).
impl std::fmt::Debug for PreparedGraphics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedGraphics")
            .field("schema", &self.schema)
            .field("profile", &self.profile)
            .field("requires_host_profile_admission", &self.requires_host_profile_admission)
            .field("vertex", &self.vertex)
            .field("fragment", &self.fragment)
            .field("linkage", &self.linkage)
            .finish()
    }
}
impl PreparedGraphics {
    /// This value, as it is now, passed validation in this process: its seal names
    /// its current shaders and its other fields compare equal (structure only, no hash).
    pub(crate) fn validated(&self) -> bool {
        self.mark.get().is_some_and(|s| {
            s.vertex != 0
                && s.fragment != 0
                && s.vertex == self.vertex.mark.id()
                && s.fragment == self.fragment.mark.id()
                && s.schema == self.schema
                && s.profile == self.profile
                && s.requires_host_profile_admission == self.requires_host_profile_admission
                && s.linkage == self.linkage
        })
    }
    /// Records that this value passed validation (validating a graphics artifact
    /// validates both of its shaders, so they are marked too).
    pub(crate) fn mark_validated(&self) {
        let seal = GraphicsSeal {
            schema: self.schema.clone(),
            profile: self.profile.clone(),
            requires_host_profile_admission: self.requires_host_profile_admission,
            linkage: self.linkage.clone(),
            vertex: self.vertex.mark_validated(),
            fragment: self.fragment.mark_validated(),
        };
        *self.mark.0.lock().unwrap_or_else(|p| p.into_inner()) = Some(std::sync::Arc::new(seal));
    }
    /// Internal source/caller/WGSL consistency, not catalogue or GPU authority (runs in the translator).
    pub fn validate_artifact(&self) -> Result<()> {
        crate::rpc::validate_graphics(self)
    }
    /// The consumer passes identities obtained from its already-validated
    /// catalogue. This never manufactures that catalogue's authority.
    pub fn validate_for_profile(
        &self,
        profile: &str,
        vertex: &SourceIdentity,
        fragment: &SourceIdentity,
    ) -> Result<()> {
        if self.profile != profile
            || &self.vertex.identity().source != vertex
            || &self.fragment.identity().source != fragment
        {
            return Err(Error::Identity(
                "prepared graphics differs from consumer catalogue selection".into(),
            ));
        }
        self.validate_artifact()
    }
}
