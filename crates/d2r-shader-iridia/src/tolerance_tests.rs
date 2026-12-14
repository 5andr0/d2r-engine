//! Tolerance-checked precise `sincos` / `rsq` / `div` (by the measured l(30.0)).
//!
//! WARP evidence (d3d10warp.dll 10.0.26100.9818; fxc 10.0.26100.0 cs_5_0 `[precise]`; all 2^32 inputs):
//! edge results below are exact for every input of their class;
//! finite-normal accuracy: sin 2.674e-5 / cos 2.692e-5 max absolute error inside +-100*pi (Learn
//! sincos: 0.0008), rsq <= 1 ULP / relative 2^-23.4 (Learn rsq: 2^-21), x/30 0 ULP (D3D11.3 FS 3.1.3.2
//! two-step x*(1/y) bound). CPU tests of the integer edge graph and the carrier only.
use crate::precision_carrier::prepare_spirv;
use iridia::precision::{ProducerRole, ToleranceOp};
use iridia_naga as ir;

/// Measured WARP edge result for an input that is NaN, +-Inf, +-0 or +-denormal; for rsq also a
/// negative normal. None for a finite input on the intrinsic path.
pub(crate) fn warp_edge(op: ToleranceOp, b: u32) -> Option<u32> {
    let neg = b >> 31 != 0;
    let e = b & 0x7f80_0000;
    if e == 0x7f80_0000 && b & 0x7f_ffff != 0 {
        return Some(b | 0x40_0000);
    }
    let pick = |(n, p): (u32, u32)| if neg { n } else { p };
    if e == 0x7f80_0000 {
        return Some(pick(op.infinity()));
    }
    if e == 0 {
        return Some(pick(op.zero()));
    }
    (op == ToleranceOp::Rsq && neg).then_some(0xffc0_0000)
}

#[test]
fn tolerance_measured_edges_and_bounds_are_recorded() {
    use ToleranceOp::*;
    // Rows exactly as measured (class -> output), one representative per class.
    for (op, rows) in [
        (Sin, [(0x0000_0000u32, 0x0000_0000u32), (0x8000_0000, 0x8000_0000), (0x0000_0001, 0), (0x807f_ffff, 0x8000_0000), (0x7f80_0000, 0xffc0_0000), (0xff80_0000, 0xffc0_0000), (0x7f80_0001, 0x7fc0_0001)]),
        (Cos, [(0, 0x3f80_0000), (0x8000_0000, 0x3f80_0000), (1, 0x3f80_0000), (0x807f_ffff, 0x3f80_0000), (0x7f80_0000, 0xffc0_0000), (0xff80_0000, 0xffc0_0000), (0xffc0_0001, 0xffc0_0001)]),
        (Rsq, [(0, 0x7f80_0000), (0x8000_0000, 0xff80_0000), (1, 0x7f80_0000), (0x8000_0001, 0xff80_0000), (0x7f80_0000, 0), (0xff80_0000, 0xffc0_0000), (0xbf80_0000, 0xffc0_0000)]),
        (Div, [(0, 0), (0x8000_0000, 0x8000_0000), (1, 0), (0x8000_0001, 0x8000_0000), (0x7f80_0000, 0x7f80_0000), (0xff80_0000, 0xff80_0000), (0x7f80_0001, 0x7fc0_0001)]),
    ] {
        for (input, output) in rows {
            assert_eq!(warp_edge(op, input), Some(output), "{op:?} {input:#x}");
        }
    }
    // Measured maxima against the documented tolerances.
    assert!(2.692_404_57e-5_f64 <= 0.0008 && 2.674_478_53e-5_f64 <= 0.0008);
    assert!(8.940_696_32e-8_f64 <= 2f64.powi(-21));
    assert!(5.563_099_83e-8_f64 <= 2f64.powi(-23));
}

// ---------------------------------------------------------------- synthetic DXBC (original VS shapes)

const IMM1: u32 = 0x0000_4001;
fn container(body: &[u32]) -> Vec<u8> {
    let mut w: Vec<u32> = vec![0x50050, 0, 0x0100086a, 0x02000068, 4, 0x0400009b, 1, 1, 1];
    w.extend([0x08000036, 0x0010_00f2, 0, 0x0000_4002, 0x3fc0_0000, 0x8000_0001, 0x7f80_0001, 0xbf80_0000]);
    w.extend([0x08000036, 0x0010_00f2, 1, 0x0000_4002, 0, 0x7f80_0000, 0x4049_0fdb, 0x4120_0000]);
    w.extend([0x08000036, 0x0010_00f2, 3, 0x0000_4002, 0, 0x4170_0000, 0, 0]);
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
fn op(opcode: u32, len: u32, precise: u32, saturate: bool) -> u32 {
    opcode | (u32::from(saturate) << 13) | (precise << 19) | (len << 24)
}
const NULL: u32 = 0x0000_d000;
/// SHEX607: sincos [precise(y)] null, r0.y, r0.x
fn cos_body() -> Vec<u32> {
    vec![op(77, 6, 2, false), NULL, 0x0010_0022, 0, 0x0010_000a, 0]
}
/// SHEX629 shape: sincos [precise(x)] r1.x, null, r1.w
fn sin_body() -> Vec<u32> {
    vec![op(77, 6, 1, false), 0x0010_0012, 1, NULL, 0x0010_003a, 1]
}
/// SHEX705: rsq [precise(y)] r0.y, r0.y
fn rsq_body() -> Vec<u32> {
    vec![op(68, 5, 2, false), 0x0010_0022, 0, 0x0010_001a, 0]
}
/// SHEX1494: div [precise(w)] r0.w, r3.y, l(30.0)
fn div_body(divisor: u32) -> Vec<u32> {
    vec![op(14, 7, 8, false), 0x0010_0082, 0, 0x0010_001a, 3, IMM1, divisor]
}
fn refusal(body: &[u32]) -> &'static str {
    match iridia_dxbc::precision_inventory(&container(body)).unwrap() {
        Ok(_) => "admitted",
        Err(d) => d.reason,
    }
}

/// Evaluate the u32 edge graph with the controlled intrinsic's result substituted.
fn eval(f: &ir::Function, h: ir::Handle<ir::Expression>, inputs: &[(ir::Handle<ir::Expression>, u32)]) -> u32 {
    if let Some((_, v)) = inputs.iter().find(|(x, _)| *x == h) {
        return *v;
    }
    match f.expressions[h] {
        ir::Expression::Literal(ir::Literal::U32(v)) => v,
        ir::Expression::Literal(ir::Literal::F32(v)) => v.to_bits(),
        ir::Expression::Splat { value, .. } => eval(f, value, inputs),
        ir::Expression::As { expr, convert: None, .. } => eval(f, expr, inputs),
        ir::Expression::Binary { op, left, right } => {
            let (a, b) = (eval(f, left, inputs), eval(f, right, inputs));
            match op {
                ir::BinaryOperator::And => a & b,
                ir::BinaryOperator::InclusiveOr => a | b,
                ir::BinaryOperator::Equal => u32::from(a == b),
                ir::BinaryOperator::NotEqual => u32::from(a != b),
                _ => panic!("unexpected {op:?}"),
            }
        }
        ir::Expression::Select { condition, accept, reject } => {
            if eval(f, condition, inputs) != 0 { eval(f, accept, inputs) } else { eval(f, reject, inputs) }
        }
        ref e => panic!("unexpected {e:?}"),
    }
}

fn lifted(body: &[u32], role: ProducerRole) -> (iridia::Program, iridia::precision::ProducerBinding) {
    let p = iridia_dxbc::lift(&container(body)).unwrap();
    let v: Vec<_> = p.precision.bindings().iter().filter(|b| b.role == role).cloned().collect();
    assert_eq!(v.len(), 1, "{role:?}");
    let b = v[0].clone();
    (p, b)
}

#[test]
fn tolerance_edge_graph_reproduces_warp_and_passes_finite_results() {
    use ToleranceOp::*;
    let mut seed = 0x865c_7001u32;
    for (op, body, role) in [(Cos, cos_body(), ProducerRole::ToleranceCos), (Sin, sin_body(), ProducerRole::ToleranceSin),
        (Rsq, rsq_body(), ProducerRole::ToleranceRsq), (Div, div_body(0x41f0_0000), ProducerRole::ToleranceDiv)] {
        let (p, b) = lifted(&body, role);
        assert!(b.controlled);
        assert_eq!(b.control(), Some(ir::ArithmeticControl::ToleranceF32NoRefactoringV1));
        let f = &p.module.entry_points[0].function;
        let (bits, _, result) = iridia::precision::tolerance_graph(f, op, b.producer.expression).unwrap();
        let mut inputs: Vec<u32> = vec![0, 0x8000_0000, 1, 0x8000_0001, 0x007f_ffff, 0x807f_ffff, 0x7f80_0000, 0xff80_0000,
            0x7f80_0001, 0xff80_0001, 0x7fc0_0000, 0xffc0_0000, 0x7fff_ffff, 0x3f80_0000, 0xbf80_0000, 0x0080_0000, 0x8080_0000];
        for _ in 0..20_000 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            inputs.push(seed);
        }
        for x in inputs {
            // The intrinsic's result is opaque here: a normal sentinel, a denormal one and -0.
            for sentinel in [0x3e80_0000u32, 0x8000_0005, 0x8000_0000] {
                let got = eval(f, result, &[(bits, x), (b.producer.expression, sentinel)]);
                let flushed = if sentinel & 0x7f80_0000 == 0 { sentinel & 0x8000_0000 } else { sentinel };
                assert_eq!(got, warp_edge(op, x).unwrap_or(flushed), "{op:?} {x:#x} {sentinel:#x}");
            }
        }
    }
}

#[test]
fn tolerance_receipt_refuses_tampering_and_unmeasured_domains() {
    let (p, b) = lifted(&rsq_body(), ProducerRole::ToleranceRsq);
    p.precision.validate(&p.module, p.provenance.source_hash.as_deref()).unwrap();
    let reseal = |m: &ir::Module| {
        let mut r = iridia::precision::PrecisionReceipt::new(p.precision.records().to_vec());
        for w in p.precision.visited() {
            r.visit(*w)
        }
        for b in p.precision.bindings() {
            r.bind(b.clone())
        }
        r.seal_initial(m, p.provenance.source_hash.as_deref())
    };
    reseal(&p.module).unwrap();
    for (old, new) in [(0xffc0_0000u32, 0x7fc0_0000u32), (0x7f80_0000, 0x7f80_0001), (0xff80_0000, 0x8000_0000), (0x0040_0000, 0), (0x007f_ffff, 0x007f_fffe)] {
        let mut m = p.module.clone();
        let fm = &mut m.entry_points[0].function;
        let hs: Vec<_> = fm.expressions.iter().filter(|(_, e)| matches!(e, ir::Expression::Literal(ir::Literal::U32(x)) if *x == old)).map(|(h, _)| h).collect();
        assert!(!hs.is_empty(), "{old:#x}");
        for h in hs {
            fm.expressions[h] = ir::Expression::Literal(ir::Literal::U32(new));
        }
        assert!(reseal(&m).is_err(), "{old:#x}");
    }
    let mut m = p.module.clone();
    m.entry_points[0].function.expression_controls.shift_remove(&b.producer.expression);
    assert!(reseal(&m).is_err());
    // An extra use of the unflushed intrinsic result is refused.
    let mut m = p.module.clone();
    m.entry_points[0].function.expressions.append(
        ir::Expression::As { expr: b.producer.expression, kind: ir::ScalarKind::Uint, convert: None },
        Default::default(),
    );
    assert!(reseal(&m).is_err());
    // Domains.
    assert_eq!(refusal(&cos_body()), "admitted");
    assert_eq!(refusal(&sin_body()), "admitted");
    assert_eq!(refusal(&rsq_body()), "admitted");
    assert_eq!(refusal(&div_body(0x41f0_0000)), "admitted");
    assert_eq!(refusal(&div_body(0x4200_0000)), "PreciseToleranceDivisorNotMeasured");
    assert_eq!(refusal(&[op(77, 7, 1, false), 0x0010_0012, 1, 0x0010_0022, 1, 0x0010_003a, 1]), "PreciseToleranceDestinationUnsupported");
    assert_eq!(refusal(&[op(68, 5, 2, true), 0x0010_0022, 0, 0x0010_001a, 0]), "PreciseToleranceModifierOrControlUnsupported");
    assert_eq!(refusal(&[op(68, 6, 2, false), 0x0010_0022, 0, 0x8010_001a, 0x41, 0]), "PreciseToleranceModifierOrControlUnsupported");
    assert_eq!(refusal(&[op(68, 5, 2, false), 0x0010_0032, 0, 0x0010_0016, 0]), "PreciseTolerancePartialPrecisionUnsupported");
}

#[test]
fn tolerance_carrier_import_and_hlsl() {
    for (body, needle, kind) in [(cos_body(), "cos(operands[0])", 14u32), (sin_body(), "sin(operands[0])", 13), (rsq_body(), "rsqrt(operands[0])", 32),
        (div_body(0x41f0_0000), "operands[0] / operands[1]", naga::correspondence::TOLERANCE_KIND_FDIV865)] {
        let p = iridia_dxbc::lift(&container(&body)).unwrap();
        let a = prepare_spirv(&p, &Default::default()).unwrap();
        assert_eq!(a.tolerance().len(), 1);
        let j = &a.tolerance()[0];
        assert_eq!(j.kind, kind);
        let w = a.words();
        assert!(w.windows(4).any(|x| x == [(4 << 16) | 71, j.result_id, 40, 0]), "strict control kept");
        assert!(w.windows(3).any(|x| x[0] == (5 << 16) | 331 && x[2] == 6028), "R2 default in the FC2 module");
        let f = crate::unary_carrier::function(a.imported_module(), j.imported);
        assert_eq!(f.expression_controls.get(&j.imported.expression), Some(&naga::ArithmeticControl::ToleranceF32NoRefactoringV1));
        a.validate_payload(a.words()).unwrap();
        // A tampered imported edge constant is refused by the join.
        let mut m = a.imported_module().clone();
        let fm = match j.imported.owner {
            naga::correspondence::Owner::Function(h) => &mut m.functions[h],
            naga::correspondence::Owner::EntryPoint(k) => &mut m.entry_points[k].function,
        };
        let r = j.imported.expression;
        fm.expression_controls.shift_remove(&r);
        assert!(crate::tolerance_carrier::join(a.receipt(), &m, a.emission_report(), a.import_report()).is_err());
        let m = a.imported_module();
        let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(m).unwrap();
        let mut text = String::new();
        let options = naga::back::hlsl::Options {
            shader_model: naga::back::hlsl::ShaderModel::V6_0,
            experimental_arithmetic_control_out_results: true,
            ..Default::default()
        };
        naga::back::hlsl::Writer::new(&mut text, &options, &naga::back::hlsl::PipelineOptions::default()).write(m, &info, None).unwrap();
        assert!(text.contains(&format!("precise float result = {needle};")), "{needle}\n{text}");
        assert!(text.contains("4194304u"), "quiet-bit NaN selection present");
    }
}
