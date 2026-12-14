//! Four retained split-prefix request associations, not live shader policy or uploads.
//!
//! The opaque fixture includes omitted loading, empty earlier handles and a stop
//! before the main graphics builder. Immutable evidence never confers draw authority.
use crate::{
    authority::parse_sha,
    bank::{Error, GeometryView, MaterialFactsView, RawGeometryLease, Result},
    bank_material::ExtendedFacts,
    bank_scene::{DrawView, SourceDrawIdentity},
    encoded,
    snapshot::Snapshot,
};
use serde_json::Value;
use std::sync::Arc;

pub const PROFILE: &str = "Props20RetainedSplitPrefixV1";
pub const APPROVAL_SHA: &str = "f91a509375fb1cf8ab9611bbfa8937e0f2821e95d954f722242b6523d537de8b";
pub const PROOF_SHA: &str = "9fb142434b79d0a946ea05cac8f5fd395b64b720476a3868ecb33eee8abbcde9";
pub const AUDIT_SHA: &str = "089b95a17eb0f8841ede2a011da630d5c5d556c6718d1b566fcbce6c6ccb073b";
pub const EXACT_INPUTS_SHA: &str =
    "8a0326dbac1562a29289e535cb6b2d74aa00dbcde8856ab19192a653ece1c2df";
pub const LAYOUT_SHAS: [&str; 3] = [
    "b9417350cd971411db26b7cd7e69777b0e440f6e053f29134d25ceae4c069504",
    "1372a285c510d247e78724482472df2bcd168bc0948154b8c006ef7ab4d57410",
    "4074dd7b1e307df7110a6f1c23c10cc0b00898e979008cf71940d21181a6291d",
];
const MODEL_SHAS: [&str; 3] = [
    "2d37efc853422d92ee277ad7304b68bc5f6c6d0ea4c22a67c4abb2d184db107c",
    "d46c10ae78fbe1c34c0541f3df5df41ab0ca7b7d635a6062512ef7003ac1ecf6",
    "9adc48744012dc65195a5f1586601e6a89336a337e1a05b5a6fec2cab49de6da",
];
const CASES: [(usize, usize, usize); 4] = [(4, 0, 0), (5, 0, 1), (6, 1, 0), (7, 2, 0)];

fn need(ok: bool, why: &'static str) -> Result<()> {
    if ok { Ok(()) } else { Err(Error::Invalid(why)) }
}
fn arr<'a>(v: &'a Value, key: &str) -> Result<&'a [Value]> {
    v.get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or(Error::Invalid("request evidence array"))
}
fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or(Error::Invalid("request evidence string"))
}
fn uint(v: &Value, key: &str) -> Result<u64> {
    v.get(key)
        .and_then(Value::as_u64)
        .ok_or(Error::Invalid("request evidence integer"))
}
fn pinned(s: &Snapshot, expected: &str) -> Result<Value> {
    need(
        s.sha256() == parse_sha(expected)?,
        "request evidence pinned SHA",
    )?;
    Ok(encoded::parse_json(s.bytes())?)
}

/// Caller-acquired immutable snapshots, reauthenticated by the named loader.
/// Layout order: fieldstone06, rock_river01, stone01. No target code executes.
#[derive(Clone)]
pub struct RequestEvidence {
    pub approval: Snapshot,
    pub exact_inputs: Snapshot,
    pub proof: Snapshot,
    pub source_audit: Snapshot,
    pub layouts: [Snapshot; 3],
}

/// This is an opaque historical fixture setting, not renderer quality/pass flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestSettings {
    RetainedSplitPrefixV1,
    Unavailable,
    DiagnosticModelTypeOverride(u32),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnsupportedReason {
    SettingsNotProved,
    SourceCaseNotRetained,
}

struct Input {
    draw: DrawView,
    geometry: GeometryView,
    facts: MaterialFactsView,
    raw: RawGeometryLease,
}
#[derive(Clone)]
pub struct SourceRequestInput {
    inner: Arc<Input>,
}
impl SourceRequestInput {
    pub fn from_draw(draw: DrawView) -> Result<Self> {
        let geometry = draw.geometry()?;
        let facts = geometry.material_facts()?;
        let raw = geometry.raw()?;
        let id = draw.identity()?;
        need(
            id.model_sha256() == geometry.source_sha256()
                && facts.source_sha256() == id.model_sha256(),
            "request same draw/model/facts",
        )?;
        let group = geometry.topology_group();
        let groups = geometry.source_groups()?;
        need(
            groups
                .first()
                .is_some_and(|g| [g.first_index, g.index_count, g.material] == group)
                && group[2] == facts.material_index(),
            "request source topology/material group",
        )?;
        let model = facts.model()?;
        let mesh = model
            .meshes
            .get(facts.mesh_index())
            .ok_or(Error::Invalid("request source mesh"))?;
        need(mesh.name == id.request().part, "request source mesh/part")?;
        need(
            std::ptr::eq(
                model.binding(facts.mesh_index(), group[2])?,
                facts.selected()?,
            ),
            "request source material node",
        )?;
        let result = Self {
            inner: Arc::new(Input {
                draw,
                geometry,
                facts,
                raw,
            }),
        };
        result.check_current()?;
        Ok(result)
    }
    pub fn check_current(&self) -> Result<()> {
        self.inner.draw.identity()?;
        self.inner.facts.selected()?;
        Ok(())
    }
    pub fn check(&self) -> Result<()> {
        self.check_current()
    }
    pub fn identity(&self) -> Result<&SourceDrawIdentity> {
        self.inner.draw.identity()
    }
    pub fn material_facts(&self) -> Result<&MaterialFactsView> {
        self.check_current()?;
        Ok(&self.inner.facts)
    }
    pub fn same_input(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

struct ProfileData {
    _evidence: RequestEvidence,
    approval: Value,
    exact_inputs: Value,
    proof: Value,
    audit: Value,
    layouts: [Value; 3],
}
#[derive(Clone)]
pub struct RetainedSplitPrefixV1 {
    inner: Arc<ProfileData>,
}
impl RetainedSplitPrefixV1 {
    pub fn load(evidence: RequestEvidence) -> Result<Self> {
        let approval = pinned(&evidence.approval, APPROVAL_SHA)?;
        let exact_inputs = pinned(&evidence.exact_inputs, EXACT_INPUTS_SHA)?;
        let proof = pinned(&evidence.proof, PROOF_SHA)?;
        let audit = pinned(&evidence.source_audit, AUDIT_SHA)?;
        let layouts = [
            pinned(&evidence.layouts[0], LAYOUT_SHAS[0])?,
            pinned(&evidence.layouts[1], LAYOUT_SHAS[1])?,
            pinned(&evidence.layouts[2], LAYOUT_SHAS[2])?,
        ];
        need(
            text(&approval, "settings_profile_name_proposed")? == PROFILE
                && text(&proof, "sourceAuditSHA256")? == AUDIT_SHA,
            "request profile identity",
        )?;
        for (key, expected) in [
            (
                "targetSHA256",
                "3a48fc674b3bbe8eb91651a4c2576d5d580c78fb6a6467b7c7e2cdad36bf7f49",
            ),
            (
                "harnessSHA256",
                "2f242ac85993faced32d38abc4f9d5a8ff814e1a90dc0668cecd3ad806a9130c",
            ),
            (
                "baseHarnessSHA256",
                "eea9597ecefc505ab79282ec266b8a8e8af33ab28f5abedb038e033de2e49e48",
            ),
            (
                "registrationSHA256",
                "650e3db88183a75cd91717ba96928ccddf1c3a935ad981fb15b4565cca47d881",
            ),
        ] {
            need(
                text(&proof, key)? == expected,
                "request retained execution version",
            )?;
        }
        need(
            arr(&approval, "rows")?.len() == 4 && arr(&proof, "cases")?.len() == 16,
            "request retained case count",
        )?;
        need(
            arr(&exact_inputs, "rows")?.len() == 4,
            "request exact input count",
        )?;
        for ((row, exact), &(ordinal, layout, mesh)) in arr(&approval, "rows")?
            .iter()
            .zip(arr(&exact_inputs, "rows")?)
            .zip(&CASES)
        {
            let case = &arr(&proof, "cases")?[ordinal];
            need(
                uint(row, "proof_case_zero_based")? == ordinal as u64
                    && uint(row, "source_mesh_index")? == mesh as u64
                    && uint(row, "source_material_index")? == 0
                    && text(row, "source_uri")? == text(case, "source")?
                    && text(row, "source_material_name")? == text(case, "material")?
                    && text(case, "sourceLayoutSHA256")? == LAYOUT_SHAS[layout]
                    && case.get("diagnosticModelTypeOverride") == Some(&Value::Null)
                    && row.get("recorded_request_sequence") == case.get("requests")
                    && row.get("recorded_selected_request") == case.get("selectedRequest")
                    && row.get("recorded_resolver_result") == case.get("resolved"),
                "request approved case/proof join",
            )?;
            need(
                uint(exact, "case")? == ordinal as u64
                    && text(exact, "source_model_sha256_from_retained_inventory")?
                        == MODEL_SHAS[layout]
                    && text(exact, "source_uri")? == text(case, "source")?
                    && text(exact, "layout_sha256")? == LAYOUT_SHAS[layout]
                    && uint(exact, "mesh_index")? == mesh as u64
                    && uint(exact, "material_index")? == 0,
                "request exact model input contract",
            )?;
            need(
                arr(&layouts[layout], "layouts")?.iter().all(|l| {
                    l.get("members").and_then(Value::as_array).is_some_and(|m| {
                        m.iter().all(|f| {
                            f.get("name").and_then(Value::as_str)
                                != Some("needsSingleJointSkinning")
                        })
                    })
                }),
                "request supplied bone helper schema boundary",
            )?;
        }
        Ok(Self {
            inner: Arc::new(ProfileData {
                _evidence: evidence,
                approval,
                exact_inputs,
                proof,
                audit,
                layouts,
            }),
        })
    }
    /// All request output is immutable retained evidence. This does not select a live shader.
    pub fn associate(
        &self,
        input: &SourceRequestInput,
        settings: RequestSettings,
    ) -> Result<Association> {
        input.check_current()?;
        if settings != RequestSettings::RetainedSplitPrefixV1 {
            return Ok(Association::Unsupported(UnsupportedRequest {
                input: input.clone(),
                reason: UnsupportedReason::SettingsNotProved,
            }));
        }
        let id = input.identity()?;
        let facts = &input.inner.facts;
        let rows = arr(&self.inner.approval, "rows")?;
        let mut matched = None;
        for (index, row) in rows.iter().enumerate() {
            if text(row, "source_uri")? == id.physical_model() {
                need(
                    id.model_sha256() == parse_sha(MODEL_SHAS[CASES[index].1])?,
                    "request original physical model hash",
                )?;
                if uint(row, "source_mesh_index")? == facts.mesh_index() as u64 {
                    need(
                        matched.replace(index).is_none(),
                        "request ambiguous retained case",
                    )?;
                }
            }
        }
        let Some(index) = matched else {
            return Ok(Association::Unsupported(UnsupportedRequest {
                input: input.clone(),
                reason: UnsupportedReason::SourceCaseNotRetained,
            }));
        };
        let row = &rows[index];
        let (ordinal, layout, mesh_index) = CASES[index];
        let case = &arr(&self.inner.proof, "cases")?[ordinal];
        let model = facts.model()?;
        let material = facts.selected()?;
        need(
            facts.material_index() == 0
                && material.name == text(row, "source_material_name")?
                && id.request().part == text(row, "source_mesh_name")?,
            "request exact source mesh/material association",
        )?;
        let original_layout = &self.inner.layouts[layout];
        compare_fields(&model.root, arr(original_layout, "rootExtendedData")?)?;
        need(
            model.root.u32("modelType")? == Some(uint(case, "sourceModelType")? as u32),
            "request actual modelType",
        )?;
        let declared = arr(original_layout, "layouts")?
            .iter()
            .filter(|l| {
                l.get("members")
                    .and_then(Value::as_array)
                    .and_then(|m| m.first())
                    .and_then(|f| f.get("name"))
                    .and_then(Value::as_str)
                    == Some("Position")
            })
            .collect::<Vec<_>>();
        need(declared.len() == 1, "request unique source raw declaration")?;
        need(
            declared[0].get("members")
                == arr(&self.inner.exact_inputs, "rows")?[index].get("raw_declaration_members"),
            "request exact declaration contract",
        )?;
        compare_declaration(&input.inner.raw, declared[0])?;
        let records = arr(&self.inner.audit, "materialRecords")?
            .iter()
            .filter(|r| r.get("source").and_then(Value::as_str) == Some(id.physical_model()))
            .collect::<Vec<_>>();
        need(records.len() == 1, "request unique original source audit")?;
        let mesh = arr(&records[0]["materials"], "meshes")?
            .get(mesh_index)
            .ok_or(Error::Invalid("request audited mesh index"))?;
        need(
            text(mesh, "name")? == id.request().part,
            "request original audited mesh name",
        )?;
        let materials = arr(mesh, "materials")?;
        need(
            materials.len() == 1 && text(&materials[0], "name")? == material.name,
            "request exact audited material index",
        )?;
        compare_fields(&material.extended, arr(&materials[0], "extendedData")?)?;
        validate_lookups(&material.extended)?;
        let technique = material
            .extended
            .unique("technique")?
            .ok_or(Error::Invalid("request required technique"))?;
        need(
            technique.kind() == 8
                && technique.array_count() == 0
                && technique.text() == Some("StandardMaterial"),
            "request exact source technique tag",
        )?;
        input.check_current()?;
        Ok(Association::Matched(RequestWitness {
            input: input.clone(),
            profile: self.clone(),
            case_index: index,
        }))
    }
    /// Descriptive evidence identity, not a current source permit.
    pub fn proof_sha256(&self) -> [u8; 32] {
        parse_sha(PROOF_SHA).expect("fixed SHA")
    }
    pub fn settings_context(&self) -> &Value {
        &self.inner.approval["known_harness_inputs"]
    }
    pub fn proof_limits(&self) -> &Value {
        &self.inner.proof["limits"]
    }
    pub fn input_contract(&self) -> &Value {
        &self.inner.exact_inputs
    }
}

#[derive(Clone)]
pub enum Association {
    Matched(RequestWitness),
    Unsupported(UnsupportedRequest),
}
impl Association {
    pub fn input(&self) -> &SourceRequestInput {
        match self {
            Self::Matched(w) => &w.input,
            Self::Unsupported(u) => &u.input,
        }
    }
    pub fn check_current(&self) -> Result<()> {
        self.input().check_current()
    }
    pub fn check(&self) -> Result<()> {
        self.check_current()
    }
    /// Exact input owner identity, never equality of model/world hashes.
    pub fn require_input(&self, input: &SourceRequestInput) -> Result<()> {
        self.check_current()?;
        input.check_current()?;
        need(
            self.input().same_input(input),
            "foreign request input owner",
        )
    }
}
#[derive(Clone)]
pub struct UnsupportedRequest {
    input: SourceRequestInput,
    reason: UnsupportedReason,
}
impl UnsupportedRequest {
    pub fn check_current(&self) -> Result<()> {
        self.input.check_current()
    }
    pub fn check(&self) -> Result<()> {
        self.check_current()
    }
    pub fn input(&self) -> &SourceRequestInput {
        &self.input
    }
    pub fn reason(&self) -> UnsupportedReason {
        self.reason
    }
}
#[derive(Clone)]
pub struct RequestWitness {
    input: SourceRequestInput,
    profile: RetainedSplitPrefixV1,
    case_index: usize,
}
impl RequestWitness {
    pub fn check_current(&self) -> Result<()> {
        self.input.check_current()
    }
    pub fn check(&self) -> Result<()> {
        self.check_current()
    }
    pub fn input(&self) -> &SourceRequestInput {
        &self.input
    }
    pub fn case_ordinal(&self) -> usize {
        CASES[self.case_index].0
    }
    pub fn proof_sha256(&self) -> [u8; 32] {
        self.profile.proof_sha256()
    }
    pub fn settings_id(&self) -> &'static str {
        PROFILE
    }
    pub fn record(&self) -> Result<&Value> {
        self.check_current()?;
        Ok(&arr(&self.profile.inner.proof, "cases")?[self.case_ordinal()])
    }
    pub fn requests(&self) -> Result<&Value> {
        Ok(&self.record()?["requests"])
    }
    pub fn selected_request(&self) -> Result<&Value> {
        Ok(&self.record()?["selectedRequest"])
    }
    pub fn resolver_results(&self) -> Result<&Value> {
        Ok(&self.record()?["resolved"])
    }
    pub fn same_case_allocation(&self, other: &Self) -> bool {
        self.case_index == other.case_index
            && Arc::ptr_eq(&self.profile.inner, &other.profile.inner)
    }
}

fn kind(name: &str) -> Result<u32> {
    Ok(match name {
        "Int32" => 19,
        "UInt32" => 20,
        "Real32" => 10,
        "String" => 8,
        "Reference" => 2,
        "ReferenceToArray" => 3,
        "BinormalInt16" => 17,
        "BinormalInt8" => 13,
        "Real16" => 21,
        _ => return Err(Error::Invalid("request original primitive type")),
    })
}
fn hex(s: &str) -> Result<Vec<u8>> {
    need(
        s.len().is_multiple_of(2) && s.is_ascii(),
        "request evidence hex",
    )?;
    (0..s.len())
        .step_by(2)
        .map(|i| {
            u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| Error::Invalid("request evidence hex"))
        })
        .collect()
}
/// The historical .NET audit relocates pointers into a flattened stream. Compare
/// all nonpointer bytes and ordered typed fields; never compare flattened pointer
/// words to original GR2 section-relative relocation storage as if identical.
fn compare_fields(actual: &ExtendedFacts, expected: &[Value]) -> Result<()> {
    need(
        actual.present() && !actual.is_null() && actual.fields().len() == expected.len(),
        "request ordered field presence/count",
    )?;
    for (a, e) in actual.fields().iter().zip(expected) {
        need(
            a.name() == text(e, "name")?
                && a.kind() == kind(text(e, "type")?)?
                && a.array_count() as u64 == uint(e, "arraySize")?,
            "request ordered field name/type/array",
        )?;
        let old = hex(text(e, "bytes")?)?;
        need(
            a.bytes().len() == old.len(),
            "request source field byte length",
        )?;
        for (i, (&byte, &reference)) in a.bytes().iter().zip(&old).enumerate() {
            if !a
                .pointers()
                .iter()
                .any(|p| i >= p.storage_offset as usize && i < p.storage_offset as usize + 8)
            {
                need(byte == reference, "request exact scalar bits")?;
            }
        }
        if a.kind() == 8 && a.array_count() == 0 {
            need(
                a.text() == e.get("value").and_then(Value::as_str),
                "request original string value",
            )?;
        }
    }
    Ok(())
}
fn compare_declaration(raw: &RawGeometryLease, declaration: &Value) -> Result<()> {
    compare_raw_fields(raw.stride(), raw.fields(), declaration)
}
fn compare_raw_fields(
    stride: u32,
    actual: &[d2r_assets::model::RawVertexField],
    declaration: &Value,
) -> Result<()> {
    need(
        stride as u64 == uint(declaration, "totalBytes")?,
        "request source declaration stride",
    )?;
    let fields = arr(declaration, "members")?;
    need(
        actual.len() == fields.len(),
        "request declaration field count",
    )?;
    for (a, e) in actual.iter().zip(fields) {
        need(
            a.name == text(e, "name")?
                && a.original_kind == kind(text(e, "type")?)?
                && a.offset as u64 == uint(e, "offset")?
                && a.byte_size as u64 == uint(e, "size")?
                && a.array_len as u64 == uint(e, "arraySize")?
                && a.name != "BoneWeights"
                && a.name != "DiffuseColor0",
            "request exact original declaration",
        )?;
    }
    Ok(())
}
fn validate_lookups(facts: &ExtendedFacts) -> Result<()> {
    validate_lookup_rows(facts.fields().iter().map(|f| Lookup {
        name: f.name(),
        kind: f.kind(),
        count: f.array_count(),
        bytes: f.bytes(),
        pointers: !f.pointers().is_empty(),
    }))
}
#[derive(Clone, Copy)]
struct Lookup<'a> {
    name: &'a str,
    kind: u32,
    count: u32,
    bytes: &'a [u8],
    pointers: bool,
}
fn validate_lookup_rows<'a>(rows: impl Iterator<Item = Lookup<'a>> + Clone) -> Result<()> {
    for name in [
        "SkinShading",
        "PrimaryAlphaThresholdEnabled",
        "SecondaryAlphaThresholdEnabled",
        "MaterialThresholdEnabled",
    ] {
        need(
            !rows.clone().any(|f| f.name == name),
            "request expected absent lookup",
        )?;
    }
    let mut found = rows.filter(|f| f.name == "IsDoubleSided");
    let f = found
        .next()
        .ok_or(Error::Invalid("request present Int32 lookup"))?;
    need(found.next().is_none(), "request ambiguous original lookup")?;
    need(
        f.kind == 19 && f.count == 0 && f.bytes == [0, 0, 0, 0] && !f.pointers,
        "request Int32 zero bits",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lookup_presence_type_bits_and_duplicate_guards() {
        let good = Lookup {
            name: "IsDoubleSided",
            kind: 19,
            count: 0,
            bytes: &[0; 4],
            pointers: false,
        };
        assert!(validate_lookup_rows([good].into_iter()).is_ok());
        assert!(validate_lookup_rows([].into_iter()).is_err());
        assert!(validate_lookup_rows([good, good].into_iter()).is_err());
        for bad in [
            Lookup { kind: 20, ..good },
            Lookup { count: 1, ..good },
            Lookup {
                bytes: &[0],
                ..good
            },
            Lookup {
                bytes: &[1, 0, 0, 0],
                ..good
            },
            Lookup {
                pointers: true,
                ..good
            },
        ] {
            assert!(validate_lookup_rows([bad].into_iter()).is_err());
        }
        for name in [
            "SkinShading",
            "PrimaryAlphaThresholdEnabled",
            "SecondaryAlphaThresholdEnabled",
            "MaterialThresholdEnabled",
        ] {
            assert!(validate_lookup_rows([good, Lookup { name, ..good }].into_iter()).is_err());
        }
    }
    #[test]
    fn declaration_is_ordered_original_fields_not_stride_only() {
        use d2r_assets::model::RawVertexField as F;
        let f = F {
            name: "Position".into(),
            original_kind: 17,
            array_len: 4,
            offset: 0,
            byte_size: 8,
        };
        let d = json!({"totalBytes":8,"members":[{"name":"Position","type":"BinormalInt16","arraySize":4,"offset":0,"size":8}]});
        assert!(compare_raw_fields(8, &[f.clone()], &d).is_ok());
        assert!(compare_raw_fields(20, &[f.clone()], &d).is_err());
        for bad in [
            F {
                name: "BoneWeights".into(),
                ..f.clone()
            },
            F {
                original_kind: 18,
                ..f.clone()
            },
            F {
                array_len: 3,
                ..f.clone()
            },
            F {
                offset: 4,
                ..f.clone()
            },
            F {
                byte_size: 4,
                ..f.clone()
            },
        ] {
            assert!(compare_raw_fields(8, &[bad], &d).is_err());
        }
        assert!(compare_raw_fields(8, &[f.clone(), f], &d).is_err());
    }
    #[test]
    fn arbitrary_immutable_json_does_not_mint_profile() {
        let a = d2r_assets::source::AssetBytes::new("source-free negative", b"{}".to_vec());
        let s = Snapshot::admit(&a, 2, a.sha256()).unwrap();
        assert!(
            RetainedSplitPrefixV1::load(RequestEvidence {
                approval: s.clone(),
                exact_inputs: s.clone(),
                proof: s.clone(),
                source_audit: s.clone(),
                layouts: [s.clone(), s.clone(), s]
            })
            .is_err()
        );
    }
}
