//! The R2 carrier rule (CARRIER_RULE870) in the SPIR-V writer
//! and its exact inverse in the import. CPU tests of emitted words and the stock import only.
use crate::precision_carrier::prepare_spirv;
use iridia_naga as ir;

fn op(opcode: u32, len: u32, precise: u32) -> u32 {
    opcode | (precise << 19) | (len << 24)
}
fn container(body: &[u32]) -> Vec<u8> {
    let mut w: Vec<u32> = vec![0x50050, 0, 0x0100086a, 0x02000068, 2, 0x0400009b, 1, 1, 1];
    w.extend([0x08000036, 0x0010_00f2, 0, 0x0000_4002, 0xbfc0_0000, 0x4020_0000, 0x8000_0000, 0x4040_0000]);
    w.extend(body);
    w.push(0x0100003e);
    w[1] = w.len() as u32;
    let bytes: Vec<u8> = w.iter().flat_map(|w| w.to_le_bytes()).collect();
    let chunks = [(*b"ISGN", vec![0, 0, 0, 0, 8, 0, 0, 0]), (*b"OSGN", vec![0, 0, 0, 0, 8, 0, 0, 0]), (*b"SHEX", bytes)];
    let mut b = b"DXBC".to_vec();
    b.extend([0; 16]);
    let len = 44 + chunks.iter().map(|(_, b)| 8 + b.len()).sum::<usize>();
    for x in [1, len as u32, 3] {
        b.extend(x.to_le_bytes())
    }
    let mut at = 44u32;
    for (_, c) in &chunks {
        b.extend(at.to_le_bytes());
        at += 8 + c.len() as u32;
    }
    for (tag, c) in chunks {
        b.extend(tag);
        b.extend((c.len() as u32).to_le_bytes());
        b.extend(c)
    }
    b
}
const R0_XY: u32 = 0x0010_0032;
const R0_XYXX: u32 = 0x0010_0046;
const R1_X: u32 = 0x0010_0012;
const R0_XXXX: u32 = 0x0010_0006;
/// round_ni [precise(xy)] r0.xy (FC2 via the Floor control) ; mul [precise(xy)] r0.xy (float NC)
/// ; iadd [precise(x)] r1.x, r0.x, r0.x (integer NC)
fn fc2_body() -> Vec<u32> {
    vec![
        op(65, 5, 3), R0_XY, 0, R0_XYXX, 0,
        op(56, 7, 3), R0_XY, 0, R0_XYXX, 0, R0_XYXX, 0,
        op(30, 7, 1), R1_X, 1, R0_XXXX, 0, R0_XXXX, 0,
    ]
}
/// The same without the Floor: no FloatControls2, so no R2.
fn plain_body() -> Vec<u32> {
    vec![op(56, 7, 3), R0_XY, 0, R0_XYXX, 0, R0_XYXX, 0, op(30, 7, 1), R1_X, 1, R0_XXXX, 0, R0_XXXX, 0]
}
fn instructions(w: &[u32]) -> Vec<(u32, Vec<u32>)> {
    let mut out = vec![];
    let mut at = 5;
    while at < w.len() {
        let n = (w[at] >> 16) as usize;
        out.push((w[at] & 0xffff, w[at + 1..at + n].to_vec()));
        at += n;
    }
    out
}
fn parse(w: &[u32]) -> Result<naga::Module, String> {
    let options = naga::front::spv::Options { adjust_coordinate_space: false, strict_capabilities: true, block_ctx_dump_prefix: None };
    naga::front::spv::Frontend::new(w.iter().copied(), &options).parse().map_err(|e| e.to_string())
}

#[test]
fn r2_fc2_module_carries_the_r2_form_and_round_trips_controls() {
    let p = iridia_dxbc::lift(&container(&fc2_body())).unwrap();
    let a = prepare_spirv(&p, &Default::default()).unwrap();
    let w = a.words();
    let ins = instructions(w);
    let r2 = a.emission_report().r2_865.clone().expect("FC2 module carries R2");
    // Float NoContraction (the vec2 mul) -> FPFastMathMode 0x7; the Floor keeps its strict 0.
    assert_eq!(r2.fp_fast_math_0x7.len(), 1);
    assert_eq!(r2.dropped_integer_no_contraction.len(), 1);
    assert!(ins.iter().any(|(o, x)| *o == 71 && *x == vec![r2.fp_fast_math_0x7[0], 40, 7]));
    // R3: the Floor plus its strict operand and result bitcasts.
    assert_eq!(ins.iter().filter(|(o, x)| *o == 71 && x[1] == 40 && x[2] == 0).count(), 3);
    assert!(!ins.iter().any(|(o, x)| *o == 71 && x[1] == 42), "no NoContraction remains in an R2 module");
    // OpExecutionModeId %entry FPFastMathDefault %f32 %c and %c = OpConstant %u32 0x7000F, last id.
    assert!(ins.iter().any(|(o, x)| *o == 331 && *x == vec![r2.entry_ids[0], 6028, r2.f32_type_id, r2.default_constant_id]));
    assert!(ins.iter().any(|(o, x)| *o == 43 && *x == vec![r2.u32_type_id, r2.default_constant_id, 0x7000F]));
    assert_eq!(w[3], r2.default_constant_id + 1);
    // The import maps 0x7 back to NoContraction and the recorded integer drop is restored.
    let i = a.import_report().r2_865.clone().unwrap();
    assert_eq!(i.fp_fast_math_0x7, r2.fp_fast_math_0x7);
    let m = a.imported_module();
    let controls: Vec<_> = m.entry_points.iter().flat_map(|e| e.function.expression_controls.values().copied())
        .chain(m.functions.iter().flat_map(|(_, f)| f.expression_controls.values().copied())).collect();
    assert_eq!(controls.iter().filter(|c| **c == naga::ArithmeticControl::NoContraction).count(), 2);
    assert_eq!(controls.iter().filter(|c| **c == naga::ArithmeticControl::FloorF32NoRefactoringV1).count(), 1);
    a.validate_payload(a.words()).unwrap();
    // The plain stock parse (no restore) sees only the float control: the integer one was dropped.
    let plain = parse(w).unwrap();
    let n = plain.entry_points.iter().flat_map(|e| e.function.expression_controls.values())
        .chain(plain.functions.iter().flat_map(|(_, f)| f.expression_controls.values())).count();
    assert_eq!(n, 2);
}

#[test]
fn r2_module_without_fc2_is_unchanged() {
    let p = iridia_dxbc::lift(&container(&plain_body())).unwrap();
    let a = prepare_spirv(&p, &Default::default()).unwrap();
    assert!(a.emission_report().r2_865.is_none());
    assert!(a.import_report().r2_865.is_none());
    let ins = instructions(a.words());
    assert_eq!(ins.iter().filter(|(o, x)| *o == 71 && x[1] == 42).count(), 2, "float and integer NoContraction kept");
    assert!(!ins.iter().any(|(o, x)| *o == 331 || (*o == 17 && x[0] == 6029)));
}

#[test]
fn r2_import_refuses_mixed_or_altered_r2_forms() {
    let p = iridia_dxbc::lift(&container(&fc2_body())).unwrap();
    let a = prepare_spirv(&p, &Default::default()).unwrap();
    let w = a.words().to_vec();
    parse(&w).unwrap();
    let r2 = a.emission_report().r2_865.clone().unwrap();
    let find = |w: &[u32], f: &dyn Fn(u32, &[u32]) -> bool| -> usize {
        let mut at = 5;
        while at < w.len() {
            let n = (w[at] >> 16) as usize;
            if f(w[at] & 0xffff, &w[at + 1..at + n]) {
                return at;
            }
            at += n;
        }
        panic!("not found")
    };
    // Wrong default constant value.
    let mut x = w.clone();
    let at = find(&x, &|o, a| o == 43 && a[1] == r2.default_constant_id);
    x[at + 3] = 0x7000E;
    assert!(parse(&x).is_err());
    // R2 decoration without the default (execution mode removed).
    let mut x = w.clone();
    let at = find(&x, &|o, _| o == 331);
    x.drain(at..at + 5);
    assert!(parse(&x).is_err());
    // Another fast-math mask on the float op.
    let mut x = w.clone();
    let at = find(&x, &|o, a| o == 71 && a[1] == 40 && a[2] == 7);
    x[at + 3] = 0x3;
    assert!(parse(&x).is_err());
    // A NoContraction mixed into the R2 module.
    let mut x = w.clone();
    let at = find(&x, &|o, a| o == 71 && a[1] == 40 && a[2] == 7);
    let id = x[at + 1];
    x.splice(at..at + 4, [(3 << 16) | 71, id, 42]);
    assert!(parse(&x).is_err());
    // A default for another type.
    let mut x = w.clone();
    let at = find(&x, &|o, _| o == 331);
    x[at + 3] = r2.u32_type_id;
    assert!(parse(&x).is_err());
    let _ = ir::ArithmeticControl::NoContraction;
}

// The R2 record travels with the controlled payload. Without it the payload re-import (`module()`,
// used by `validate` and every final backend) loses the dropped integer controls, so the final-module
// identity check refuses every R2 module with a precise integer Add/Sub/Mul (doomknight3 wrist-mesh VS).
fn controls_of(m: &naga::Module) -> Vec<(String, naga::ArithmeticControl)> {
    let mut out: Vec<_> = m.entry_points.iter().flat_map(|e| e.function.expression_controls.iter().map(|(h, c)| (format!("{h:?} {:?}", e.function.expressions[*h]), *c)).collect::<Vec<_>>())
        .chain(m.functions.iter().flat_map(|(_, f)| f.expression_controls.iter().map(|(h, c)| (format!("{h:?} {:?}", f.expressions[*h]), *c)).collect::<Vec<_>>()))
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}
fn payload_json(a: &crate::precision_carrier::PreparedSpirv) -> serde_json::Value {
    serde_json::to_value(crate::shader_payload::ShaderPayload::controlled(a).unwrap()).unwrap()
}
fn from_json(v: serde_json::Value) -> crate::shader_payload::ShaderPayload {
    serde_json::from_value(v).unwrap()
}

#[test]
fn r2_payload_reimport_restores_dropped_integer_controls() {
    let p = iridia_dxbc::lift(&container(&fc2_body())).unwrap();
    let a = prepare_spirv(&p, &Default::default()).unwrap();
    let r2 = a.emission_report().r2_865.clone().unwrap();
    assert_eq!(r2.dropped_integer_no_contraction.len(), 1);
    let payload = crate::shader_payload::ShaderPayload::controlled(&a).expect("R2 payload with an integer drop");
    payload.validate().unwrap();
    let m = payload.module().unwrap();
    // The re-imported final module equals the prepared import, control for control.
    assert_eq!(format!("{m:?}"), format!("{:?}", a.imported_module()));
    let c = controls_of(&m);
    assert_eq!(c.iter().filter(|(e, k)| *k == naga::ArithmeticControl::NoContraction && e.contains("Binary { op: Add")).count(), 1);
    assert_eq!(c.iter().filter(|(_, k)| *k == naga::ArithmeticControl::NoContraction).count(), 2);
    // The plain import of the same words still lacks it (the words cannot carry it).
    assert_eq!(controls_of(&parse(a.words()).unwrap()).len() + 1, c.len());
    // The record serializes with the payload; serde round trip keeps the restore.
    let v = serde_json::to_value(&payload).unwrap();
    assert_eq!(v["evidence"]["r2_dropped_integer_no_contraction"], serde_json::json!(r2.dropped_integer_no_contraction));
    from_json(v).validate().unwrap();
    // Final DX12 HLSL carries `precise` for the integer add (and for the float mul lanes).
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&m).unwrap();
    let mut opts = naga::back::hlsl::Options::default();
    opts.shader_model = naga::back::hlsl::ShaderModel::V6_2;
    opts.experimental_arithmetic_control_out_results = true;
    let mut text = String::new();
    naga::back::hlsl::Writer::new(&mut text, &opts, &Default::default()).write(&m, &info, None).unwrap();
    assert_eq!(text.matches("precise uint result = operands[0] + operands[1];").count(), 1, "{text}");
}

#[test]
fn r2_payload_without_integer_drop_serializes_unchanged() {
    // Non-R2 module: no record field, identical serialized form to a payload without the record.
    let p = iridia_dxbc::lift(&container(&plain_body())).unwrap();
    let a = prepare_spirv(&p, &Default::default()).unwrap();
    let v = payload_json(&a);
    assert!(v["evidence"].get("r2_dropped_integer_no_contraction").is_none());
    let m = from_json(v).module().unwrap();
    assert_eq!(controls_of(&m).len(), 2, "float and integer NoContraction kept in the words");
}

#[test]
fn r2_payload_refuses_altered_records() {
    let p = iridia_dxbc::lift(&container(&fc2_body())).unwrap();
    let a = prepare_spirv(&p, &Default::default()).unwrap();
    let r2 = a.emission_report().r2_865.clone().unwrap();
    let v = payload_json(&a);
    let with = |ids: serde_json::Value| { let mut x = v.clone(); x["evidence"]["r2_dropped_integer_no_contraction"] = ids; from_json(x) };
    // Record removed: the re-import loses the control and the final-module identity refuses.
    let mut x = v.clone();
    x["evidence"].as_object_mut().unwrap().remove("r2_dropped_integer_no_contraction");
    assert!(matches!(from_json(x).validate(), Err(crate::Error::Identity(_))));
    // A float target (already NoContraction through 0x7), an unknown id, a duplicate: refused at the restore.
    assert!(with(serde_json::json!([r2.fp_fast_math_0x7[0]])).module().is_err());
    assert!(with(serde_json::json!([0xffff_fff0u32])).module().is_err());
    let d = r2.dropped_integer_no_contraction[0];
    assert!(with(serde_json::json!([d, d])).module().is_err());
    // A record attached to words without the R2 form is refused.
    let plain = iridia_dxbc::lift(&container(&plain_body())).unwrap();
    let b = prepare_spirv(&plain, &Default::default()).unwrap();
    let mut y = payload_json(&b);
    y["evidence"]["r2_dropped_integer_no_contraction"] = serde_json::json!([1]);
    let e = from_json(y).module().unwrap_err().to_string();
    assert!(e.contains("R2DroppedIntegerWithoutR2Import"), "{e}");
}
