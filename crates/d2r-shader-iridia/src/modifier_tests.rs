//! Float source-operand modifiers on precise add/mul/dp.
//!
//! Source semantics: Direct3D 11.3 Functional Specification, 22.18.1 `_abs` and 22.18.2 negate:
//! "For single and double precision floating point ... the negate modifier simply flips the sign
//! of the number(s) in the source operand, including on INF values. Applying negate on NaN
//! preserves NaN, although the particular NaN bit pattern that results is not defined." `_abs`
//! "forces the sign ... positive, including on INF values"; combined, "as if the _abs modifier is
//! applied first, then the negate". Microsoft Learn "add (sm4 - asm)" special-value table and
//! "Floating-point rules (Direct3D 11)" (denormals flushed to sign-preserved zero on input and
//! output of float math). CPU tests of the documented contract only; no GPU/DXC result.
use crate::precision_carrier::prepare_spirv;
use iridia::precision::{ProducerRole, operand_modifier};
use iridia_naga as ir;

// ---------------------------------------------------------------- numerical contract

fn neg(b: u32) -> u32 { b ^ 0x8000_0000 }
fn abs(b: u32) -> u32 { b & 0x7fff_ffff }
fn abs_neg(b: u32) -> u32 { b | 0x8000_0000 }
fn flush(b: u32) -> f32 {
    let x = f32::from_bits(b);
    if x.is_subnormal() { f32::from_bits(b & 0x8000_0000) } else { x }
}
/// D3D float add: denormal inputs and outputs flushed to sign-preserved zero, IEEE otherwise.
fn d3d_add(a: u32, b: u32) -> u32 {
    flush((flush(a) + flush(b)).to_bits()).to_bits()
}

#[test]
fn modifier_sign_operations_are_exact_including_zero_inf_nan() {
    // -(+0) = -0 and -(-0) = +0: a sign flip, not 0 - x.
    assert_eq!(neg(0.0f32.to_bits()), (-0.0f32).to_bits());
    assert_eq!(neg((-0.0f32).to_bits()), 0.0f32.to_bits());
    assert_eq!((-(0.0f32)).to_bits(), (-0.0f32).to_bits());
    // 0 - x would give +0 for x = +0: the modifier is not a subtraction from zero.
    assert_eq!((0.0f32 - 0.0f32).to_bits(), 0.0f32.to_bits());
    assert_eq!(f32::from_bits(neg(f32::INFINITY.to_bits())), f32::NEG_INFINITY);
    assert_eq!(f32::from_bits(neg(f32::NEG_INFINITY.to_bits())), f32::INFINITY);
    // NaN stays NaN; D3D leaves the resulting bit pattern (sign included) undefined.
    for nan in [0x7fc0_0000u32, 0xffc0_0000, 0x7f80_0001, 0xff80_0001] {
        assert!(f32::from_bits(neg(nan)).is_nan());
        assert!(f32::from_bits(abs(nan)).is_nan());
        assert!(f32::from_bits(abs_neg(nan)).is_nan());
    }
    // Rust/IEEE negate (SPIR-V OpFNegate, naga Unary Negate) is the same sign flip on non-NaN.
    let mut seed = 0x849b_0001u32;
    for _ in 0..1_000_000 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let x = f32::from_bits(seed);
        if x.is_nan() {
            continue;
        }
        assert_eq!((-x).to_bits(), neg(seed));
        assert_eq!(x.abs().to_bits(), abs(seed));
        assert_eq!((-x.abs()).to_bits(), abs_neg(seed));
    }
}

#[test]
fn modifier_precise_add_with_negated_source_matches_d3d_table() {
    let z = 0.0f32.to_bits();
    let nz = (-0.0f32).to_bits();
    // add(-src0, src1): -(+0) + (+0) = (-0) + (+0) = +0 ; -(+0) + (-0) = -0 ; -(-0) + (-0) = +0 + -0 = +0.
    assert_eq!(d3d_add(neg(z), z), z);
    assert_eq!(d3d_add(neg(z), nz), nz);
    assert_eq!(d3d_add(neg(nz), nz), z);
    // -(denorm) is flushed by the add to a sign-preserved zero.
    assert_eq!(d3d_add(neg(1), z), z); // -denorm + +0 = +0 (table)
    assert_eq!(d3d_add(neg(1), nz), nz); // -denorm + -0 = -0 (table)
    // A sub fold (b - a) would be value-identical to b + (-a) in IEEE arithmetic on non-NaN input;
    // an FMA fold is not. The carrier must keep explicit negate and NoContraction regardless.
    let mut seed = 0x0849_b002u32;
    for _ in 0..1_000_000 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let a = seed;
        let b = seed.rotate_left(11) ^ 0x5a5a_5a5a;
        if f32::from_bits(a).is_nan() || f32::from_bits(b).is_nan() {
            continue;
        }
        let plus_neg = f32::from_bits(b) + f32::from_bits(neg(a));
        let minus = f32::from_bits(b) - f32::from_bits(a);
        assert_eq!(plus_neg.to_bits(), minus.to_bits());
    }
    let (a, b) = (1.0f32 + f32::EPSILON, 1.0f32 - f32::EPSILON);
    let separate = -(a * b) + 1.0;
    let fused = (-a).mul_add(b, 1.0);
    assert_eq!(separate, 0.0);
    assert_ne!(fused, separate, "contraction of mul(-a,b)+c changes the result");
}

// ---------------------------------------------------------------- synthetic DXBC

const ADD: u32 = 0;
const MUL: u32 = 56;
const DP2: u32 = 15;
const IADD: u32 = 30;
const MOV: u32 = 54;
fn op(opcode: u32, len: u32, precise: u32, saturate: bool) -> u32 {
    opcode | (u32::from(saturate) << 13) | (precise << 19) | (len << 24)
}
const R0_X: u32 = 0x0010_0012;
const R0_ZW: u32 = 0x0010_00c2;
const R0_XYZW: u32 = 0x0010_00f2;
const R0_ZZZW: u32 = 0x0010_0ea6;
const R0_XXXY: u32 = 0x0010_0406;
const R0_XYXX: u32 = 0x0010_0046;
const EXT: u32 = 0x8000_0000;
const NEG: u32 = 0x41;
const ABS: u32 = 0x81;
const ABS_NEG: u32 = 0xc1;
const IMM4: u32 = 0x0000_4002;

fn container(body: &[u32]) -> Vec<u8> {
    let mut w: Vec<u32> = vec![0x50050, 0, 0x0100086a, 0x02000068, 1, 0x0400009b, 1, 1, 1];
    w.extend([op(MOV, 8, 0, false), R0_XYZW, 0, IMM4, 0xbfc0_0000, 0x4020_0000, 0x8000_0000, 0x4040_0000]);
    w.extend(body);
    w.push(0x0100003e);
    w[1] = w.len() as u32;
    let bytes: Vec<u8> = w.iter().flat_map(|w| w.to_le_bytes()).collect();
    let chunks = [
        (*b"ISGN", vec![0, 0, 0, 0, 8, 0, 0, 0]),
        (*b"OSGN", vec![0, 0, 0, 0, 8, 0, 0, 0]),
        (*b"SHEX", bytes),
    ];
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
/// `<opcode> [precise(mask)] r0.zw, <modifier>r0.zzzw, r0.xxxy` (the SHEX100 shape for add/neg).
fn two_source(opcode: u32, precise: u32, modifier: u32) -> Vec<u32> {
    vec![op(opcode, 8, precise, false), R0_ZW, 0, R0_ZZZW | EXT, modifier, 0, R0_XXXY, 0]
}
fn refusal(body: &[u32]) -> &'static str {
    match iridia_dxbc::precision_inventory(&container(body)).unwrap() {
        Ok(_) => "admitted",
        Err(d) => d.reason,
    }
}
fn controlled(p: &iridia::Program) -> Vec<&iridia::precision::ProducerBinding> {
    p.precision.bindings().iter().filter(|b| b.controlled).collect()
}

#[test]
fn modifier_receipt_and_producer_carry_negate_abs_and_abs_neg() {
    for (opcode, modifier, code) in [
        (ADD, NEG, 1u32),
        (ADD, ABS, 2),
        (ADD, ABS_NEG, 3),
        (MUL, NEG, 1),
        (MUL, ABS_NEG, 3),
    ] {
        let p = iridia_dxbc::lift(&container(&two_source(opcode, 12, modifier))).unwrap();
        let bs = controlled(&p);
        assert_eq!(bs.len(), 1);
        let b = bs[0];
        assert_eq!(b.role, ProducerRole::Elementwise);
        assert_eq!(b.control(), Some(ir::ArithmeticControl::NoContraction));
        let f = &p.module.entry_points[0].function;
        assert_eq!(operand_modifier(f, b.operands[0].expression), code);
        assert_eq!(operand_modifier(f, b.operands[1].expression), 0);
        // The producer stays the source operation (never Subtract/FMA) with the negated operand.
        let want = if opcode == ADD { ir::BinaryOperator::Add } else { ir::BinaryOperator::Multiply };
        assert!(matches!(f.expressions[b.producer.expression],
            ir::Expression::Binary { op, left, .. } if op == want && left == b.operands[0].expression));
        assert_eq!(
            f.expression_controls.get(&b.producer.expression),
            Some(&ir::ArithmeticControl::NoContraction)
        );
        p.precision.validate(&p.module, p.provenance.source_hash.as_deref()).unwrap();
    }
    // dp2 [precise(x)] r0.x, -r0.xyxx, r0.xyxx
    let dot = [op(DP2, 8, 1, false), R0_X, 0, R0_XYXX | EXT, NEG, 0, R0_XYXX, 0];
    let p = iridia_dxbc::lift(&container(&dot)).unwrap();
    let b = controlled(&p)[0];
    assert_eq!(b.role, ProducerRole::DotBroadcast);
    let f = &p.module.entry_points[0].function;
    assert_eq!(operand_modifier(f, b.operands[0].expression), 1);
    p.precision.validate(&p.module, p.provenance.source_hash.as_deref()).unwrap();
}

#[test]
fn modifier_partially_precise_write_keeps_modifier_on_both_halves() {
    // add [precise(z)] r0.zw, -r0.zzzw, r0.xxxy: controlled z and ordinary w both see the negate.
    let p = iridia_dxbc::lift(&container(&two_source(ADD, 4, NEG))).unwrap();
    let f = &p.module.entry_points[0].function;
    let adds: Vec<_> = p.precision.bindings().iter().filter(|b| b.role == ProducerRole::Elementwise).collect();
    assert_eq!(adds.len(), 2);
    for b in adds {
        assert_eq!(operand_modifier(f, b.operands[0].expression), 1);
    }
    p.precision.validate(&p.module, p.provenance.source_hash.as_deref()).unwrap();
    // Both halves are joined through the words and the import with the negate intact.
    let a = prepare_spirv(&p, &Default::default()).unwrap();
    assert_eq!(a.joined().len(), 2);
    assert!(a.joined().iter().all(|j| j.modifiers == [1, 0]));
    assert_eq!(a.joined().iter().filter(|j| j.controlled).count(), 1);
}

#[test]
fn modifier_receipt_detects_a_dropped_or_changed_modifier() {
    let p = iridia_dxbc::lift(&container(&two_source(ADD, 12, NEG))).unwrap();
    let b = controlled(&p)[0].clone();
    let reseal = |m: &ir::Module| {
        let mut r = iridia::precision::PrecisionReceipt::new(p.precision.records().to_vec());
        for w in p.precision.visited() {
            r.visit(*w)
        }
        for b in p.precision.bindings() {
            r.bind(b.clone())
        }
        for mov in p.precision.exact_moves() {
            for a in &mov.assignments {
                r.bind_exact_assignment(mov.source_word, a.pointer.clone(), a.value.clone(), a.lanes.clone());
            }
        }
        r.seal_initial(m, p.provenance.source_hash.as_deref())
    };
    reseal(&p.module).unwrap();
    let h = b.operands[0].expression;
    let ir::Expression::Unary { expr: inner, .. } = p.module.entry_points[0].function.expressions[h] else {
        panic!("negate operand expected")
    };
    // Negate replaced by abs: modifier changed.
    let mut m = p.module.clone();
    m.entry_points[0].function.expressions[h] = ir::Expression::Math {
        fun: ir::MathFunction::Abs, arg: inner, arg1: None, arg2: None, arg3: None,
    };
    assert_eq!(reseal(&m).unwrap_err(), "PreciseProducerMismatch");
    // Negate replaced by a plain copy of its operand's bits (dropped modifier).
    let mut m = p.module.clone();
    m.entry_points[0].function.expressions[h] = ir::Expression::Swizzle {
        size: ir::VectorSize::Bi, vector: inner, pattern: [ir::SwizzleComponent::X, ir::SwizzleComponent::Y, ir::SwizzleComponent::X, ir::SwizzleComponent::X],
    };
    assert!(reseal(&m).is_err());
}

#[test]
fn modifier_refuses_what_the_proof_does_not_cover() {
    assert_eq!(refusal(&two_source(ADD, 12, NEG)), "admitted");
    // _sat with a source modifier stays refused (R4 admits only the measured add_sat shape).
    let mut sat = two_source(ADD, 12, NEG);
    sat[0] = op(ADD, 8, 12, true);
    assert_eq!(refusal(&sat), "PreciseAddSatModifierOrControlUnsupported");
    // Integer negate is 2's complement: not covered by the float proof.
    assert_eq!(refusal(&two_source(IADD, 12, NEG)), "PreciseCompoundModifierUnresolved");
    // Minimum precision on a negated source stays refused.
    assert_eq!(refusal(&two_source(ADD, 12, NEG | 0x4000)), "PreciseMinimumPrecisionUnresolved");
}

// ---------------------------------------------------------------- carrier, import, consumer

fn prepared() -> crate::precision_carrier::PreparedSpirv {
    let p = iridia_dxbc::lift(&container(&two_source(ADD, 12, NEG))).unwrap();
    prepare_spirv(&p, &Default::default()).unwrap()
}

#[test]
fn modifier_carrier_and_import_keep_explicit_fnegate_and_no_contraction() {
    let a = prepared();
    let j: Vec<_> = a.joined().iter().filter(|j| j.controlled).collect();
    assert_eq!(j.len(), 1);
    let j = j[0];
    assert_eq!(j.modifiers, [1, 0]);
    assert_eq!(j.opcode, 129); // OpFAdd, not OpFSub (131) and no FMA ext-inst
    let w = a.words();
    // OpDecorate %add NoContraction.
    assert!(w.windows(3).any(|x| x == [(3 << 16) | 71, j.result_id, 42]));
    let defs = crate::modifier_carrier::defs(w).unwrap();
    assert_eq!(defs.modifier(j.operands[0].0), 1);
    assert_eq!(defs.modifier(j.operands[1].0), 0);
    // No GLSL.std.450 Fma (50) instruction anywhere in the carrier.
    let mut at = 5;
    while at < w.len() {
        let (count, opcode) = ((w[at] >> 16) as usize, w[at] & 0xffff);
        assert!(!(opcode == 12 && w.get(at + 4) == Some(&50)), "Fma emitted");
        assert_ne!(opcode, 131, "OpFSub emitted");
        at += count;
    }
    let f = crate::unary_carrier::function(a.imported_module(), j.imported);
    assert_eq!(crate::modifier_carrier::imported_modifier(f, j.operands[0].1.expression), 1);
    assert_eq!(
        f.expression_controls.get(&j.imported.expression),
        Some(&naga::ArithmeticControl::NoContraction)
    );
    assert!(matches!(f.expressions[j.imported.expression],
        naga::Expression::Binary { op: naga::BinaryOperator::Add, .. }));
    a.validate_payload(a.words()).unwrap();
}

#[test]
fn modifier_hlsl_consumer_negates_before_the_isolated_precise_add() {
    let a = prepared();
    let m = a.imported_module();
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(m)
        .unwrap();
    let mut text = String::new();
    let options = naga::back::hlsl::Options {
        shader_model: naga::back::hlsl::ShaderModel::V6_0,
        experimental_arithmetic_control_out_results: true,
        ..Default::default()
    };
    let pipeline = naga::back::hlsl::PipelineOptions::default();
    naga::back::hlsl::Writer::new(&mut text, &options, &pipeline).write(m, &info, None).unwrap();
    if let Some(dir) = std::env::var_os("D2R_IRIDIA_HLSL_DUMP") { let _ = std::fs::write(std::path::Path::new(&dir).join("modifier849b-synthetic.hlsl"), &text); }
    // The isolated precise helper is a plain add; the negate is a separately baked operand.
    assert!(text.contains("precise float result = operands[0] + operands[1];"));
    assert!(!text.contains("operands[0] - operands[1]"));
    let negated: Vec<_> = text.lines().filter(|l| l.contains(" = -(")).collect();
    assert_eq!(negated.len(), 1, "{text}");
    let name = negated[0].split('=').next().unwrap().split_whitespace().last().unwrap().to_string();
    let calls: Vec<_> = text.lines().filter(|l| l.contains("naga_operands") && l.contains(&format!("({name})"))).collect();
    assert_eq!(calls.len(), 2, "{text}");
}
