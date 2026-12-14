//! The viewer-side form of the precise SPIR-V artifact. The translator prepares it
//! (`prepare_precise_spirv`) and returns the words, digest, receipt summary, the payload the GPL
//! `ShaderPayload::controlled` builds from it and the result of `validate_payload` over its words.
//! The imported naga module is re-imported here from the words by the same checked import as the
//! translator (patched naga, MIT/Apache); its Debug digest must equal the translator's.
use crate::{Error, sha256};
use serde::{Deserialize, Serialize};

/// The receipt summary the viewer reads (`identity()`, `records().len()`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrecisionReceipt {
    pub identity: String,
    pub records: Vec<String>,
}
impl PrecisionReceipt {
    pub fn identity(&self) -> &str { &self.identity }
    pub fn records(&self) -> &[String] { &self.records }
}

/// Wire form produced by the translator.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedSpirvWire {
    pub words: Vec<u32>,
    pub digest: String,
    pub receipt: PrecisionReceipt,
    pub r2_dropped_integer_no_contraction: Option<Vec<u32>>,
    pub imported_debug_sha256: String,
    pub validate_payload: Result<(), String>,
    pub controlled: Result<crate::shader_payload::ShaderPayload, crate::Error>,
}

#[derive(Clone, Debug)]
pub struct PreparedSpirv {
    wire: PreparedSpirvWire,
    imported: naga::Module,
}

/// No large-data hashing on load: the parity check of [`PreparedSpirv::from_wire`] formats the
/// re-imported module with `Debug` (several MB for a foliage stage) and hashes it, once per stage on
/// every start, including every answer served from the translator result cache. It is not a cache key
/// (`imported_debug_sha256` is computed by the translator and only compared here); it proves that this
/// viewer's checked import (patched naga and [`restore_r2_dropped_integers`]) equals the translator's.
/// That is a property of the two builds and of the import path, so it now runs on the first wire of each
/// import path in a process (index 0: plain import, 1: with the R2 integer restore); a mismatch still
/// refuses that wire, and a later wire of a path that passed is trusted.
/// `D2R_PRECISE_IMPORT_CHECK=all` checks every wire (tracing).
static IMPORT_PARITY: [std::sync::atomic::AtomicBool; 2] = [std::sync::atomic::AtomicBool::new(false), std::sync::atomic::AtomicBool::new(false)];
fn import_check_all() -> bool {
    static ALL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ALL.get_or_init(|| std::env::var("D2R_PRECISE_IMPORT_CHECK").is_ok_and(|v| v.trim() == "all"))
}
impl PreparedSpirv {
    pub fn from_wire(wire: PreparedSpirvWire) -> crate::Result<Self> {
        let options = naga::front::spv::Options { adjust_coordinate_space: false, strict_capabilities: true, block_ctx_dump_prefix: None };
        let (mut imported, report) = naga::front::spv::Frontend::new(wire.words.iter().copied(), &options)
            .parse_with_report()
            .map_err(|e| Error::Validation(e.to_string()))?;
        if let Some(dropped) = &wire.r2_dropped_integer_no_contraction {
            restore_r2_dropped_integers(&mut imported, &report, dropped).map_err(Error::Validation)?;
        }
        // See [`IMPORT_PARITY`].
        let parity = &IMPORT_PARITY[usize::from(wire.r2_dropped_integer_no_contraction.is_some())];
        if import_check_all() || !parity.load(std::sync::atomic::Ordering::Acquire) {
            if sha256(format!("{imported:?}").as_bytes()) != wire.imported_debug_sha256 {
                return Err(Error::Io("PRETRANS ERROR: precise module re-import differs from the translator's imported module".into()));
            }
            parity.store(true, std::sync::atomic::Ordering::Release);
        }
        Ok(Self { wire, imported })
    }
    pub fn wire(&self) -> &PreparedSpirvWire { &self.wire }
    pub fn words(&self) -> &[u32] { &self.wire.words }
    pub fn payload_sha256(&self) -> &str { &self.wire.digest }
    pub fn receipt(&self) -> &PrecisionReceipt { &self.wire.receipt }
    pub fn imported_module(&self) -> &naga::Module { &self.imported }
    /// The translator's `validate_payload` over these words; other words cannot be checked here.
    pub fn validate_payload(&self, words: &[u32]) -> Result<(), String> {
        if words != self.wire.words.as_slice() {
            return Err("PRETRANS ERROR: validate_payload over foreign words runs only in the translator".into());
        }
        self.wire.validate_payload.clone()
    }
}
fn stock_function(m: &naga::Module, r: naga::correspondence::ExpressionRef) -> &naga::Function {
    match r.owner {
        naga::correspondence::Owner::Function(h) => &m.functions[h],
        naga::correspondence::Owner::EntryPoint(i) => &m.entry_points[i].function,
    }
}
fn stock_type(
    m: &naga::Module,
    r: naga::correspondence::ExpressionRef,
) -> Result<(naga::ScalarKind, u8, u8), String> {
    let f = stock_function(m, r);
    let mut t = naga::front::Typifier::new();
    t.grow(
        r.expression,
        &f.expressions,
        &naga::proc::ResolveContext::with_locals(m, &f.local_variables, &f.arguments),
    )
    .map_err(|e| e.to_string())?;
    match t.get(r.expression, &m.types) {
        naga::TypeInner::Scalar(s) => Ok((s.kind, s.width, 1)),
        naga::TypeInner::Vector { size, scalar } => Ok((scalar.kind, scalar.width, *size as u8)),
        _ => Err("unsupported carrier type".into()),
    }
}
/// R2 (carrier rule 4): restores the integer `NoContraction` controls that the writer
/// dropped from an R2 module (no legal SPIR-V form: NoContraction is invalid with FPFastMathDefault,
/// FPFastMathMode is float-only), from that writer execution's record `dropped` (result ids).
/// Every id must name exactly one direct imported integer Add/Subtract/Multiply without a control;
/// the restored module is revalidated. Shared by `prepare_spirv` and every payload re-import.
pub fn restore_r2_dropped_integers(
    imported: &mut naga::Module,
    import_report: &naga::correspondence::ImportReport,
    dropped: &[u32],
) -> Result<(), String> {
    if import_report.r2_865.is_none() {
        return Err("R2DroppedIntegerWithoutR2Import".into());
    }
    for id in dropped {
        let rows: Vec<_> = import_report
            .arithmetic
            .iter()
            .filter_map(|r| match r {
                naga::correspondence::ImportedArithmetic::Direct { result_id, producer, .. } if result_id == id => Some(*producer),
                _ => None,
            })
            .collect();
        let [producer] = rows[..] else { return Err("R2DroppedIntegerImportMissing".into()) };
        let integer = stock_type(imported, producer)
            .is_ok_and(|t| matches!(t.0, naga::ScalarKind::Uint | naga::ScalarKind::Sint));
        let f = match producer.owner {
            naga::correspondence::Owner::Function(h) => &mut imported.functions[h],
            naga::correspondence::Owner::EntryPoint(k) => &mut imported.entry_points[k].function,
        };
        let shape = matches!(f.expressions[producer.expression], naga::Expression::Binary {
            op: naga::BinaryOperator::Add | naga::BinaryOperator::Subtract | naga::BinaryOperator::Multiply, .. });
        if !integer || !shape
            || f.expression_controls.insert(producer.expression, naga::ArithmeticControl::NoContraction).is_some()
        {
            return Err("R2DroppedIntegerRestoreMismatch".into());
        }
    }
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(imported)
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// The re-import parity check runs on the first wire of an import path in
/// a process and refuses a mismatch there; later wires of that path are trusted (unless `=all`).
#[cfg(test)]
mod import_parity_tests {
    use super::*;
    use std::sync::atomic::Ordering::Acquire;

    fn wire(imported_debug_sha256: String, words: Vec<u32>) -> PreparedSpirvWire {
        PreparedSpirvWire {
            words,
            digest: "d".into(),
            receipt: PrecisionReceipt { identity: "i".into(), records: vec![] },
            r2_dropped_integer_no_contraction: None,
            imported_debug_sha256,
            validate_payload: Ok(()),
            controlled: Err(Error::Invalid("test wire".into())),
        }
    }

    #[test]
    fn import_parity_once_per_path() {
        let m = naga::front::wgsl::parse_str("@vertex fn main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> { return vec4<f32>(f32(i), 0.0, 0.0, 1.0); }").unwrap();
        let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&m).unwrap();
        let words = naga::back::spv::write_vec(&m, &info, &Default::default(), None).unwrap();
        let options = naga::front::spv::Options { adjust_coordinate_space: false, strict_capabilities: true, block_ctx_dump_prefix: None };
        let (reimported, _) = naga::front::spv::Frontend::new(words.iter().copied(), &options).parse_with_report().unwrap();
        // The translator's value: the same digest of the same checked import.
        let good = sha256(format!("{reimported:?}").as_bytes());
        let bad = "0".repeat(64);
        if !IMPORT_PARITY[0].load(Acquire) {
            assert!(PreparedSpirv::from_wire(wire(bad.clone(), words.clone())).is_err(), "the first wire of a path is checked");
            assert!(!IMPORT_PARITY[0].load(Acquire), "a refused wire establishes no parity");
        }
        let p = PreparedSpirv::from_wire(wire(good, words.clone())).unwrap();
        assert!(IMPORT_PARITY[0].load(Acquire));
        let later = PreparedSpirv::from_wire(wire(bad, words.clone()));
        if import_check_all() {
            assert!(later.is_err(), "D2R_PRECISE_IMPORT_CHECK=all checks every wire");
        } else {
            let later = later.unwrap();
            assert_eq!(format!("{:?}", later.imported_module()), format!("{:?}", p.imported_module()));
            assert_eq!(later.words(), words.as_slice());
        }
    }
}
