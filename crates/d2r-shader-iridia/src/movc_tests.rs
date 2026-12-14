//! Precise DXBC `movc` as an uncontrolled raw conditional move.
//!
//! Source evidence: Microsoft Learn "movc (sm4 - asm)": "if the corresponding component in src0
//! (POS-swizzle) has any bit set { copy this component (POS-swizzle) from src1 into dest } else
//! { copy this component (POS-swizzle) from src2 into dest }"; "The modifiers on src1 and src2,
//! other than swizzle, assume the data is floating point. The absence of modifiers just moves
//! data without altering bits." D3D11.3 Functional Specification 3.1.3.2: the denorm-flush
//! exception covers "executing mov instruction or conditional move/swap instruction (excluding
//! min or max instructions)", which "must not alter data at all (so a denorm remains denorm)".
//! CPU tests of that contract and of the actual lifted IR / emitted SPIR-V words only.
use crate::precision_carrier::prepare_spirv;
use iridia::precision::ProducerRole;
use iridia_naga as ir;

const MOVC: u32 = 55;
fn op(opcode: u32, len: u32, precise: u32, saturate: bool) -> u32 {
    opcode | (u32::from(saturate) << 13) | (precise << 19) | (len << 24)
}
const R1_XYZW: u32 = 0x0010_00f2;
const R0_WWWW: u32 = 0x0010_0ff6;
const R0_XYZW_SRC: u32 = 0x0010_0e46;
const IMM4: u32 = 0x0000_4002;

fn container(body: &[u32], flags: bool) -> Vec<u8> {
    let mut w: Vec<u32> = vec![0x50050, 0];
    if flags {
        w.push(0x0100086a);
    }
    w.extend([0x02000068, 2, 0x0400009b, 1, 1, 1]);
    // mov r0.xyzw, l(0x80000000, 0x00000001, 0x7fc00001, 0xffffffff): ordinary condition source.
    w.extend([0x08000036, 0x0010_00f2, 0, IMM4, 0x8000_0000, 0x0000_0001, 0x7fc0_0001, 0xffff_ffff]);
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
/// The original VS shape: movc [precise(xyzw)] r1.xyzw, r0.wwww, l(1,0,-1,-0), l(0,1,-0,-1).
const A: [u32; 4] = [0x3f80_0000, 0, 0xbf80_0000, 0x8000_0000];
const B: [u32; 4] = [0, 0x3f80_0000, 0x8000_0000, 0xbf80_0000];
fn vs_body() -> Vec<u32> {
    let mut v = vec![op(MOVC, 15, 15, false), R1_XYZW, 1, R0_WWWW, 0, IMM4];
    v.extend(A);
    v.push(IMM4);
    v.extend(B);
    v
}
/// movc [precise(xyzw)] r1.xyzw, r0.xyzw, l(denormals/NaN/-0 bits), r0.xyzw
fn mixed_body() -> Vec<u32> {
    let mut v = vec![op(MOVC, 12, 15, false), R1_XYZW, 1, R0_XYZW_SRC, 0, IMM4];
    v.extend([0x8000_0001, 0x007f_ffff, 0x7f80_0001, 0x8000_0000]);
    v.extend([R0_XYZW_SRC, 0]);
    v
}
fn refusal(body: &[u32], flags: bool) -> &'static str {
    match iridia_dxbc::precision_inventory(&container(body, flags)).unwrap() {
        Ok(_) => "admitted",
        Err(d) => d.reason,
    }
}

/// Evaluate the lifted Select / NotEqual / literal subset with the source register substituted.
fn eval(f: &ir::Function, h: ir::Handle<ir::Expression>, inputs: &[(ir::Handle<ir::Expression>, Vec<u32>)]) -> Vec<u32> {
    if let Some((_, v)) = inputs.iter().find(|(x, _)| *x == h) {
        return v.clone();
    }
    match f.expressions[h] {
        ir::Expression::Literal(ir::Literal::U32(v)) => vec![v],
        ir::Expression::Splat { size, value } => vec![eval(f, value, inputs)[0]; size as usize],
        ir::Expression::Compose { ref components, .. } => components.iter().flat_map(|c| eval(f, *c, inputs)).collect(),
        ir::Expression::Binary { op: ir::BinaryOperator::NotEqual, left, right } => {
            let (a, b) = (eval(f, left, inputs), eval(f, right, inputs));
            let n = a.len().max(b.len());
            (0..n).map(|i| u32::from(a[i % a.len()] != b[i % b.len()])).collect()
        }
        ir::Expression::Select { condition, accept, reject } => {
            let (c, a, r) = (eval(f, condition, inputs), eval(f, accept, inputs), eval(f, reject, inputs));
            (0..c.len().max(a.len())).map(|i| if c[i % c.len()] != 0 { a[i % a.len()] } else { r[i % r.len()] }).collect()
        }
        ref e => panic!("unexpected {e:?}"),
    }
}

fn binding(p: &iridia::Program) -> iridia::precision::ProducerBinding {
    let v: Vec<_> = p.precision.bindings().iter().filter(|b| b.role == ProducerRole::ConditionalMove).cloned().collect();
    assert_eq!(v.len(), 1);
    v[0].clone()
}

#[test]
fn movc_lifted_ir_is_a_raw_any_bit_conditional_move() {
    let p = iridia_dxbc::lift(&container(&vs_body(), true)).unwrap();
    let b = binding(&p);
    let f = &p.module.entry_points[0].function;
    // Conditions: any set bit selects src1, including -0.0 bits, a denormal and NaN bits;
    // only all-zero bits select src2 (no float interpretation of src0).
    for (cond, take_a) in [(0u32, false), (0x8000_0000, true), (1, true), (0x7fc0_0001, true), (u32::MAX, true), (0x3f80_0000, true)] {
        let got = eval(f, b.producer.expression, &[(b.operands[0].expression, vec![cond; 4])]);
        assert_eq!(got, if take_a { A.to_vec() } else { B.to_vec() }, "{cond:#x}");
    }
    // Data bits move unaltered: -0, denormals and a NaN payload survive bit-exactly.
    let p = iridia_dxbc::lift(&container(&mixed_body(), true)).unwrap();
    let b = binding(&p);
    let f = &p.module.entry_points[0].function;
    let src = vec![0x8000_0000, 0, 0x7fc0_0001, 0x0000_0001];
    let got = eval(f, b.producer.expression, &[(b.operands[0].expression, src.clone()), (b.operands[2].expression, src.clone())]);
    assert_eq!(got, vec![0x8000_0001, 0, 0x7f80_0001, 0x8000_0000]);
}

#[test]
fn movc_receipt_binds_an_uncontrolled_bit_exact_select() {
    let p = iridia_dxbc::lift(&container(&vs_body(), true)).unwrap();
    let b = binding(&p);
    assert!(!b.controlled);
    assert_eq!(b.control(), None);
    assert_eq!(b.original_lanes, [0, 1, 2, 3]);
    assert_eq!(b.width.get(), 4);
    let f = &p.module.entry_points[0].function;
    assert!(f.expression_controls.is_empty());
    p.precision.validate(&p.module, p.provenance.source_hash.as_deref()).unwrap();
    let reseal = |m: &ir::Module, bind: &[iridia::precision::ProducerBinding]| {
        let mut r = iridia::precision::PrecisionReceipt::new(p.precision.records().to_vec());
        for w in p.precision.visited() {
            r.visit(*w)
        }
        for b in bind {
            r.bind(b.clone())
        }
        r.seal_initial(m, p.provenance.source_hash.as_deref())
    };
    reseal(&p.module, p.precision.bindings()).unwrap();
    // Swapped data operands, a changed immediate bit, and a changed condition zero all refuse.
    let mut m = p.module.clone();
    let fm = &mut m.entry_points[0].function;
    let ir::Expression::Select { condition, accept, reject } = fm.expressions[b.producer.expression] else { panic!() };
    fm.expressions[b.producer.expression] = ir::Expression::Select { condition, accept: reject, reject: accept };
    assert!(reseal(&m, p.precision.bindings()).is_err());
    for (old, new) in [(0x3f80_0000u32, 0x3f80_0001u32), (0xbf80_0000, 0xbf80_0001)] {
        let mut m = p.module.clone();
        let fm = &mut m.entry_points[0].function;
        let hs: Vec<_> = fm.expressions.iter().filter(|(_, e)| matches!(e, ir::Expression::Literal(ir::Literal::U32(x)) if *x == old)).map(|(h, _)| h).collect();
        assert!(!hs.is_empty());
        fm.expressions[hs[0]] = ir::Expression::Literal(ir::Literal::U32(new));
        assert!(reseal(&m, p.precision.bindings()).is_err(), "{old:#x}");
    }
    let mut m = p.module.clone();
    let fm = &mut m.entry_points[0].function;
    let ir::Expression::Binary { right, .. } = fm.expressions[condition] else { panic!() };
    let zero = match fm.expressions[right] { ir::Expression::Splat { value, .. } => value, _ => right };
    fm.expressions[zero] = ir::Expression::Literal(ir::Literal::U32(1));
    assert!(reseal(&m, p.precision.bindings()).is_err());
    // A controlled conditional move is not a receipt this domain admits.
    let mut bad = p.precision.bindings().to_vec();
    for x in &mut bad {
        if x.role == ProducerRole::ConditionalMove {
            x.controlled = true;
        }
    }
    assert!(reseal(&p.module, &bad).is_err());
}

#[test]
fn movc_refuses_what_it_cannot_move_raw() {
    assert_eq!(refusal(&vs_body(), true), "admitted");
    assert_eq!(refusal(&mixed_body(), true), "admitted");
    // movc_sat saturates the moved data as a float.
    let mut sat = vs_body();
    sat[0] = op(MOVC, 15, 15, true);
    assert_eq!(refusal(&sat, true), "PreciseConditionalMoveModifierUnsupported");
    // -src1 / |src2| / minimum precision assume float data.
    for ext in [0x41u32, 0x81, 0x4001] {
        let mut v = vec![op(MOVC, 10, 15, false), R1_XYZW, 1, R0_WWWW, 0, R0_XYZW_SRC | 0x8000_0000, ext, 0];
        v.extend([R0_XYZW_SRC, 0]);
        v.truncate(10);
        assert_eq!(refusal(&v, true), "PreciseConditionalMoveModifierUnsupported", "{ext:#x}");
    }
    // An immediate condition is outside the admitted domain.
    let mut v = vec![op(MOVC, 18, 15, false), R1_XYZW, 1, IMM4, 0, 0, 0, 1, IMM4];
    v.extend(A);
    v.push(IMM4);
    v.extend(B);
    assert_eq!(refusal(&v, true), "PreciseConditionalMoveOperandDomainUnsupported");
    assert_eq!(refusal(&vs_body(), false), "PreciseWithoutRefactoringAllowed");
}

#[test]
fn movc_ordinary_movc_stays_unbound() {
    let mut v = vs_body();
    v[0] = op(MOVC, 15, 0, false);
    let p = iridia_dxbc::lift(&container(&v, true)).unwrap();
    assert!(p.precision.bindings().iter().all(|b| b.role != ProducerRole::ConditionalMove));
}

#[test]
fn movc_carrier_checks_actual_select_words() {
    let p = iridia_dxbc::lift(&container(&vs_body(), true)).unwrap();
    let c = prepare_spirv(&p, &Default::default()).unwrap();
    let rows: Vec<_> = c.bit_exact().iter().filter(|j| j.opcode == 169).collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].input_ids.len(), 3);
    assert_eq!(rows[0].width, 4);
    c.validate_payload(c.words()).unwrap();
    // Replacing the emitted OpSelect's data operands (swap) or its condition is refused.
    let result = rows[0].result_id;
    let mut at = 5;
    let mut select = None;
    let w = c.words();
    while at < w.len() {
        let n = (w[at] >> 16) as usize;
        if w[at] & 0xffff == 169 && w[at + 2] == result {
            select = Some(at);
        }
        at += n;
    }
    let at = select.unwrap();
    let mut words = w.to_vec();
    words.swap(at + 4, at + 5);
    assert!(crate::bit_carrier::join(c.receipt(), c.emitted_for_bit_test(), &words).is_err());
    let mut words = w.to_vec();
    words[at + 3] = words[at + 4];
    assert!(crate::bit_carrier::join(c.receipt(), c.emitted_for_bit_test(), &words).is_err());
}
