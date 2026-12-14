//! Precise DXBC `max` reproducing the measured WARP result bit-exactly.
//!
//! Evidence: D3D12 WARP (d3d10warp.dll 10.0.26100.9818), fxc `max [precise]` (cs_5_0):
//! zero mismatches against `warp_max` on 1,573,440 measured pairs and on all 2^32 inputs of
//! `max r, x, l(0)` (FNV-1a64 0x2336bab1c41d0383). D3D11.3 FS 3.1.3.1/3.1.3.2 allow the result to
//! be unflushed and zero order to depend on operands; WARP returns flush(src) and src1 on ties.
//! CPU tests of the measured contract and of the actual lifted IR only; no GPU/DXC/Vulkan claim.
use crate::max_warp_table::WARP_MAX;
use crate::precision_carrier::prepare_spirv;
use iridia::precision::ProducerRole;
use iridia_naga as ir;

fn flush(b: u32) -> u32 {
    if b & 0x7f80_0000 == 0 { b & 0x8000_0000 } else { b }
}
fn nan(b: u32) -> bool {
    b & 0x7fff_ffff > 0x7f80_0000
}
/// Measured WARP DXBC `max dest, s0, s1`.
pub(crate) fn warp_max(s0: u32, s1: u32) -> u32 {
    if nan(s1) {
        return s0;
    }
    if nan(s0) {
        return flush(s1);
    }
    let (a, b) = (flush(s0), flush(s1));
    if f32::from_bits(a) > f32::from_bits(b) { a } else { b }
}

#[test]
fn max_model_reproduces_the_measured_warp_table() {
    assert_eq!(WARP_MAX.len(), 576);
    for &(s0, s1, out) in WARP_MAX {
        assert_eq!(warp_max(s0, s1), out, "max({s0:#x}, {s1:#x})");
    }
    let t = |a: u32, b: u32| WARP_MAX.iter().find(|r| r.0 == a && r.1 == b).unwrap().2;
    assert_eq!(t(0x8000_0000, 0), 0); // -0 vs +0 -> src1
    assert_eq!(t(0, 0x8000_0000), 0x8000_0000);
    assert_eq!(t(1, 0x8000_0000), 0x8000_0000); // denormal compares as zero, result flushed
    assert_eq!(t(0x7fc0_0000, 1), 0); // NaN src0 -> flush(src1)
    assert_eq!(t(1, 0x7fc0_0000), 1); // NaN src1 -> raw src0 (denormal kept)
    assert_eq!(t(0xffc0_0000, 0x7fc0_0000), 0xffc0_0000); // both NaN -> src0
}

// ---------------------------------------------------------------- synthetic DXBC

const MAX: u32 = 52;
fn op(opcode: u32, len: u32, precise: u32, saturate: bool) -> u32 {
    opcode | (u32::from(saturate) << 13) | (precise << 19) | (len << 24)
}
const R2_XYZ: u32 = 0x0010_0072;
const R0_XYZX: u32 = 0x0010_0246;
const R1_XYZX: u32 = 0x0010_0246;
const IMM4: u32 = 0x0000_4002;

fn container(body: &[u32], flags: bool) -> Vec<u8> {
    let mut w: Vec<u32> = vec![0x50050, 0];
    if flags {
        w.push(0x0100086a);
    }
    w.extend([0x02000068, 3, 0x0400009b, 1, 1, 1]);
    w.extend([0x08000036, 0x0010_00f2, 0, IMM4, 0x8000_0001, 0x7fc0_0000, 0xbf80_0000, 0]);
    w.extend([0x08000036, 0x0010_00f2, 1, IMM4, 0, 1, 0x7f80_0001, 0]);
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
/// The original VS shape: max [precise(xyz)] r2.xyz, r0.xyzx, l(0,0,0,0)
fn vs_body() -> Vec<u32> {
    vec![op(MAX, 10, 7, false), R2_XYZ, 2, R0_XYZX, 0, IMM4, 0, 0, 0, 0]
}
/// Two temps: max [precise(xyz)] r2.xyz, r0.xyzx, r1.xyzx
fn temps_body() -> Vec<u32> {
    vec![op(MAX, 7, 7, false), R2_XYZ, 2, R0_XYZX, 0, R1_XYZX, 1]
}
fn refusal(body: &[u32], flags: bool) -> &'static str {
    match iridia_dxbc::precision_inventory(&container(body, flags)).unwrap() {
        Ok(_) => "admitted",
        Err(d) => d.reason,
    }
}

fn eval(f: &ir::Function, h: ir::Handle<ir::Expression>, inputs: &[(ir::Handle<ir::Expression>, Vec<u32>)]) -> Vec<u32> {
    if let Some((_, v)) = inputs.iter().find(|(x, _)| *x == h) {
        return v.clone();
    }
    let zip = |a: Vec<u32>, b: Vec<u32>, g: &dyn Fn(u32, u32) -> u32| -> Vec<u32> {
        let n = a.len().max(b.len());
        (0..n).map(|i| g(a[i % a.len()], b[i % b.len()])).collect()
    };
    match f.expressions[h] {
        ir::Expression::Literal(ir::Literal::U32(v)) => vec![v],
        ir::Expression::Splat { size, value } => vec![eval(f, value, inputs)[0]; size as usize],
        ir::Expression::Compose { ref components, .. } => components.iter().flat_map(|c| eval(f, *c, inputs)).collect(),
        ir::Expression::As { expr, convert: None, .. } => eval(f, expr, inputs),
        ir::Expression::Binary { op, left, right } => {
            let (a, b) = (eval(f, left, inputs), eval(f, right, inputs));
            match op {
                ir::BinaryOperator::And => zip(a, b, &|x, y| x & y),
                ir::BinaryOperator::Equal => zip(a, b, &|x, y| u32::from(x == y)),
                ir::BinaryOperator::Greater => zip(a, b, &|x, y| u32::from(x > y)),
                ir::BinaryOperator::Less => zip(a, b, &|x, y| u32::from(f32::from_bits(x) < f32::from_bits(y))),
                _ => panic!("unexpected op {op:?}"),
            }
        }
        ir::Expression::Select { condition, accept, reject } => {
            let (c, a, r) = (eval(f, condition, inputs), eval(f, accept, inputs), eval(f, reject, inputs));
            let n = c.len().max(a.len()).max(r.len());
            (0..n).map(|i| if c[i % c.len()] != 0 { a[i % a.len()] } else { r[i % r.len()] }).collect()
        }
        ref e => panic!("unexpected expression {e:?}"),
    }
}

fn lifted(body: &[u32]) -> (iridia::Program, iridia::precision::ProducerBinding) {
    let p = iridia_dxbc::lift(&container(body, true)).unwrap();
    let v: Vec<_> = p.precision.bindings().iter().filter(|b| b.role == ProducerRole::MaxCompare).cloned().collect();
    assert_eq!(v.len(), 1);
    let b = v[0].clone();
    (p, b)
}

#[test]
fn max_lifted_ir_reproduces_warp_bit_exactly() {
    // Two temps: every measured row through the actual IR.
    let (p, b) = lifted(&temps_body());
    let f = &p.module.entry_points[0].function;
    let (b0, b1, result) = iridia::precision::max_graph(f, b.producer.expression).unwrap();
    for rows in WARP_MAX.chunks(3) {
        let s0: Vec<u32> = rows.iter().map(|r| r.0).collect();
        let s1: Vec<u32> = rows.iter().map(|r| r.1).collect();
        if s0.len() != 3 {
            continue;
        }
        let got = eval(f, result, &[(b0, s0.clone()), (b1, s1.clone())]);
        assert_eq!(got, rows.iter().map(|r| r.2).collect::<Vec<_>>(), "{s0:x?} {s1:x?}");
    }
    let mut seed = 0x865e_0e0eu32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for _ in 0..100_000 {
        let s0 = vec![next(), next(), next()];
        let s1 = vec![next(), s0[1] ^ 0x8000_0000, next() & 0x807f_ffff];
        let got = eval(f, result, &[(b0, s0.clone()), (b1, s1.clone())]);
        assert_eq!(got, (0..3).map(|k| warp_max(s0[k], s1[k])).collect::<Vec<_>>());
    }
    // The VS shape with the immediate +0: only src0 is substituted; src1 is the actual literal.
    let (p, b) = lifted(&vs_body());
    let f = &p.module.entry_points[0].function;
    let (b0, _, result) = iridia::precision::max_graph(f, b.producer.expression).unwrap();
    for e in 0u32..=255 {
        for m in [0u32, 1, 0x40_0000, 0x7f_ffff] {
            let v = vec![(e << 23) | m, 0x8000_0000 | (e << 23) | m, (e << 23) | (m ^ 1)];
            let got = eval(f, result, &[(b0, v.clone())]);
            assert_eq!(got, v.iter().map(|x| warp_max(*x, 0)).collect::<Vec<_>>(), "{v:x?}");
        }
    }
}

#[test]
fn max_receipt_binds_one_controlled_ordered_compare() {
    let (p, b) = lifted(&vs_body());
    assert!(b.controlled);
    assert_eq!(b.control(), Some(ir::ArithmeticControl::LessF32NoRefactoringV1));
    assert_eq!(b.original_lanes, [0, 1, 2]);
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
    for (old, new) in [(0x7fff_ffffu32, 0xffff_ffffu32), (0x7f80_0000, 0x7f80_0001), (0x8000_0000, 0)] {
        let mut m = p.module.clone();
        let fm = &mut m.entry_points[0].function;
        let hs: Vec<_> = fm.expressions.iter().filter(|(_, e)| matches!(e, ir::Expression::Literal(ir::Literal::U32(x)) if *x == old)).map(|(h, _)| h).collect();
        assert!(!hs.is_empty(), "{old:#x}");
        for h in hs {
            fm.expressions[h] = ir::Expression::Literal(ir::Literal::U32(new));
        }
        assert!(reseal(&m).is_err(), "{old:#x}");
    }
    // Swapped compare operands (min instead of max) or swapped pick arms are refused.
    let mut m = p.module.clone();
    let fm = &mut m.entry_points[0].function;
    let ir::Expression::Binary { left, right, .. } = fm.expressions[b.producer.expression] else { panic!() };
    fm.expressions[b.producer.expression] = ir::Expression::Binary { op: ir::BinaryOperator::Less, left: right, right: left };
    assert!(reseal(&m).is_err());
    let mut m = p.module.clone();
    let fm = &mut m.entry_points[0].function;
    let (pick, _) = fm.expressions.iter().find(|(_, e)| matches!(e, ir::Expression::Select { condition, .. } if *condition == b.producer.expression)).unwrap();
    let ir::Expression::Select { condition, accept, reject } = fm.expressions[pick] else { panic!() };
    fm.expressions[pick] = ir::Expression::Select { condition, accept: reject, reject: accept };
    assert!(reseal(&m).is_err());
    let mut m = p.module.clone();
    m.entry_points[0].function.expression_controls.shift_remove(&b.producer.expression);
    assert!(reseal(&m).is_err());
}

#[test]
fn max_refuses_what_was_not_measured() {
    assert_eq!(refusal(&vs_body(), true), "admitted");
    assert_eq!(refusal(&temps_body(), true), "admitted");
    assert_eq!(refusal(&[op(MAX, 7, 3, false), R2_XYZ, 2, R0_XYZX, 0, R1_XYZX, 1], true), "PreciseMaxPartialPrecisionUnsupported");
    assert_eq!(refusal(&[op(MAX, 7, 7, true), R2_XYZ, 2, R0_XYZX, 0, R1_XYZX, 1], true), "PreciseMaxModifierOrControlUnsupported");
    for ext in [0x41u32, 0x81, 0x4001] {
        assert_eq!(
            refusal(&[op(MAX, 8, 7, false), R2_XYZ, 2, R0_XYZX | 0x8000_0000, ext, 0, R1_XYZX, 1], true),
            "PreciseMaxModifierOrControlUnsupported"
        );
    }
    // An immediate src0 (not a measured shape) is refused.
    assert_eq!(refusal(&[op(MAX, 10, 7, false), R2_XYZ, 2, IMM4, 0, 0, 0, 0, R0_XYZX, 0], true), "PreciseMaxInputDomainUnsupported");
    assert_eq!(refusal(&vs_body(), false), "PreciseWithoutRefactoringAllowed");
}

#[test]
fn max_carrier_import_and_hlsl() {
    let p = iridia_dxbc::lift(&container(&vs_body(), true)).unwrap();
    let a = prepare_spirv(&p, &Default::default()).unwrap();
    assert_eq!(a.ordered_less().len(), 1);
    let j = &a.ordered_less()[0];
    assert_eq!(j.opcode, 184);
    let w = a.words();
    assert!(w.windows(4).any(|x| x == [(4 << 16) | 71, j.result_id, 40, 0]));
    a.validate_payload(a.words()).unwrap();
    // The imported selection graph is checked.
    let mut m = a.imported_module().clone();
    let f = match j.imported.owner {
        naga::correspondence::Owner::Function(h) => &mut m.functions[h],
        naga::correspondence::Owner::EntryPoint(k) => &mut m.entry_points[k].function,
    };
    let (pick, _) = f.expressions.iter().find(|(_, e)| matches!(e, naga::Expression::Select { condition, .. } if *condition == j.imported.expression)).unwrap();
    let naga::Expression::Select { condition, accept, reject } = f.expressions[pick] else { panic!() };
    f.expressions[pick] = naga::Expression::Select { condition, accept: reject, reject: accept };
    assert_eq!(
        crate::compare_carrier::join(a.receipt(), &m, a.emission_report(), a.import_report()).unwrap_err(),
        "MaxImportedGraphMismatch"
    );
    let m = a.imported_module();
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(m).unwrap();
    let mut text = String::new();
    let options = naga::back::hlsl::Options {
        shader_model: naga::back::hlsl::ShaderModel::V6_0,
        experimental_arithmetic_control_out_results: true,
        ..Default::default()
    };
    naga::back::hlsl::Writer::new(&mut text, &options, &naga::back::hlsl::PipelineOptions::default()).write(m, &info, None).unwrap();
    if let Some(dir) = std::env::var_os("D2R_IRIDIA_HLSL_DUMP") { let _ = std::fs::write(std::path::Path::new(&dir).join("max865e-synthetic.hlsl"), &text); }
    assert_eq!(text.lines().filter(|l| l.trim_start().starts_with("gen_naga_less_no_refactoring_v1_(gen_naga_operands")).count(), 3);
    assert!(text.contains("2147483647u") && text.contains("2139095040u"));
}
