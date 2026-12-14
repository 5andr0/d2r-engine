//! The patched iridia-dxbc lift of DXBC `ne x, x` / `eq x, x` (the NaN self-compare of the
//! original bloom downsample guard) is a bit test, not a float comparison.
//!
//! D3D: `ne` is an IEEE unordered compare, so `ne x, x` is all ones exactly for a NaN lane and `eq x, x`
//! all ones exactly for a non-NaN lane (Microsoft Learn "ne (sm4 - asm)", "eq (sm4 - asm)"; D3D11.3
//! Functional Specification 3.1.3). DXC without `-Gis` assumes finite math and folds `x != x` to false,
//! which removed the original guard on a real GPU (a black square at the Cold Plains border).
//! The pinned iridia-dxbc fork lowers both through `Builder::is_nan`, which checks
//! `(bits & 0x7fffffff) > 0x7f800000`. Distinct operands keep the plain comparison.
//!
//! The standalone adapter pins the same forks as the engine through its own
//! `[patch.crates-io]` table. These CPU tests inspect the lifted IR only.
use iridia_naga as ir;

const EQ: u32 = 24;
const NE: u32 = 57;
/// `op` token: opcode, instruction length in tokens.
fn op(opcode: u32, len: u32) -> u32 {
    opcode | (len << 24)
}
const R1_XYZ: u32 = 0x0010_0072; // dst r1.xyz
const R0_XYZX: u32 = 0x0010_0246; // src r0.xyzx
const R0_YZXY: u32 = 0x0010_0496; // src r0.yzxy
const IMM4: u32 = 0x0000_4002;

/// A cs_5_0 container: dcl_globalFlags refactoringAllowed (as the game programs), dcl_temps 2, dcl_thread_group 1,1,1, mov r0.xyzw, l(lanes), `body`, ret.
fn container(body: &[u32]) -> Vec<u8> {
    let mut w: Vec<u32> = vec![0x50050, 0, 0x0100086a, 0x02000068, 2, 0x0400009b, 1, 1, 1];
    w.extend([0x08000036, 0x0010_00f2, 0, IMM4, 0x3f80_0000, 0x4000_0000, 0x4040_0000, 0x4080_0000]);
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

fn function(body: &[u32]) -> ir::Function {
    let p = iridia_dxbc::lift(&container(body)).expect("lift");
    p.module.entry_points[0].function.clone()
}

fn float_compares(f: &ir::Function) -> Vec<ir::BinaryOperator> {
    // A float compare's sources are float register reads (registers are held as bits and read through a
    // bitcast to float); integer-side values (bits, u32 literals) belong to the mask and flow lowering.
    let is_int = |h: ir::Handle<ir::Expression>| match f.expressions[h] {
        ir::Expression::As { kind: ir::ScalarKind::Uint | ir::ScalarKind::Sint, .. } => true,
        ir::Expression::Literal(ir::Literal::U32(_) | ir::Literal::I32(_)) => true,
        ir::Expression::Splat { value, .. } => matches!(f.expressions[value], ir::Expression::Literal(ir::Literal::U32(_) | ir::Literal::I32(_))),
        _ => false,
    };
    let is_float = |h: ir::Handle<ir::Expression>| match f.expressions[h] {
        ir::Expression::As { kind: ir::ScalarKind::Float, .. } => true,
        _ => !is_int(h) && matches!(f.expressions[h], ir::Expression::Swizzle { .. } | ir::Expression::Load { .. } | ir::Expression::Literal(ir::Literal::F32(_))),
    };
    f.expressions
        .iter()
        .filter_map(|(_, e)| match *e {
            ir::Expression::Binary { op: op @ (ir::BinaryOperator::Equal | ir::BinaryOperator::NotEqual), left, right } if is_float(left) && is_float(right) => Some(op),
            _ => None,
        })
        .collect()
}

/// CPU evaluation of the lowering's IR subset. `inputs` substitutes an expression with lane values (bits).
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
        ir::Expression::As { expr, convert: None, .. } => eval(f, expr, inputs),
        ir::Expression::Unary { op: ir::UnaryOperator::LogicalNot, expr } => eval(f, expr, inputs).into_iter().map(|x| u32::from(x == 0)).collect(),
        ir::Expression::Binary { op, left, right } => {
            let (a, b) = (eval(f, left, inputs), eval(f, right, inputs));
            match op {
                ir::BinaryOperator::And => zip(a, b, &|x, y| x & y),
                ir::BinaryOperator::Greater => zip(a, b, &|x, y| u32::from(x > y)),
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

/// The bit test of `is_nan`: Greater(And(As(src), 0x7fffffff), 0x7f800000). Returns (test, src).
fn nan_tests(f: &ir::Function) -> Vec<(ir::Handle<ir::Expression>, ir::Handle<ir::Expression>)> {
    let lit = |h: ir::Handle<ir::Expression>, v: u32| match f.expressions[h] {
        ir::Expression::Literal(ir::Literal::U32(x)) => x == v,
        ir::Expression::Splat { value, .. } => matches!(f.expressions[value], ir::Expression::Literal(ir::Literal::U32(x)) if x == v),
        _ => false,
    };
    f.expressions
        .iter()
        .filter_map(|(h, e)| {
            let ir::Expression::Binary { op: ir::BinaryOperator::Greater, left, right } = *e else { return None };
            if !lit(right, 0x7f80_0000) {
                return None;
            }
            let ir::Expression::Binary { op: ir::BinaryOperator::And, left: bits, right: abs } = f.expressions[left] else { return None };
            if !lit(abs, 0x7fff_ffff) {
                return None;
            }
            let ir::Expression::As { expr, kind: ir::ScalarKind::Uint, convert: None } = f.expressions[bits] else { return None };
            Some((h, expr))
        })
        .collect()
}

/// The D3D mask of the result: Select(cond, 0xffffffff, 0) whose condition reaches `test`.
fn mask_over(f: &ir::Function, test: ir::Handle<ir::Expression>) -> ir::Handle<ir::Expression> {
    f.expressions
        .iter()
        .find(|(_, e)| match **e {
            ir::Expression::Select { condition, .. } => condition == test || matches!(f.expressions[condition], ir::Expression::Unary { op: ir::UnaryOperator::LogicalNot, expr } if expr == test),
            _ => false,
        })
        .map(|(h, _)| h)
        .expect("mask select over the NaN test")
}

fn lanes() -> Vec<u32> {
    vec![
        0x0000_0000, 0x8000_0000, 0x0000_0001, 0x807f_ffff, 0x3f80_0000, 0xbf80_0000, 0x7f7f_ffff, 0xff7f_ffff, // finite
        0x7f80_0000, 0xff80_0000, // infinities (not NaN)
        0x7fc0_0000, 0xffc0_0000, 0x7f80_0001, 0xff80_0001, 0x7fff_ffff, 0xffff_ffff, // NaNs
    ]
}
fn d3d_ne_self(x: u32) -> u32 {
    if f32::from_bits(x).is_nan() { u32::MAX } else { 0 }
}

#[test]
fn nan_ne_self_is_a_bit_test_with_the_d3d_result() {
    let f = function(&[op(NE, 7), R1_XYZ, 1, R0_XYZX, 0, R0_XYZX, 0]);
    assert!(float_compares(&f).is_empty(), "ne x, x must not stay a float comparison: {:?}", float_compares(&f));
    let tests = nan_tests(&f);
    assert_eq!(tests.len(), 1, "one is_nan bit test");
    let (test, src) = tests[0];
    let mask = mask_over(&f, test);
    for &x in &lanes() {
        for &y in &[0x3f80_0000u32, 0x7fc0_0000] {
            let got = eval(&f, mask, &[(src, vec![x, y, x])]);
            assert_eq!(got, vec![d3d_ne_self(x), d3d_ne_self(y), d3d_ne_self(x)], "ne {x:#x}");
        }
    }
}

#[test]
fn nan_eq_self_is_the_negated_bit_test() {
    let f = function(&[op(EQ, 7), R1_XYZ, 1, R0_XYZX, 0, R0_XYZX, 0]);
    assert!(float_compares(&f).is_empty(), "eq x, x must not stay a float comparison: {:?}", float_compares(&f));
    let tests = nan_tests(&f);
    assert_eq!(tests.len(), 1);
    let (test, src) = tests[0];
    let mask = mask_over(&f, test);
    for &x in &lanes() {
        let got = eval(&f, mask, &[(src, vec![x, x, x])]);
        assert_eq!(got, vec![!d3d_ne_self(x); 3], "eq {x:#x}");
    }
}

#[test]
fn nan_distinct_operands_keep_the_plain_comparison() {
    for (code, want) in [(NE, ir::BinaryOperator::NotEqual), (EQ, ir::BinaryOperator::Equal)] {
        let f = function(&[op(code, 7), R1_XYZ, 1, R0_XYZX, 0, R0_YZXY, 0]);
        assert_eq!(float_compares(&f), vec![want]);
        assert!(nan_tests(&f).is_empty(), "no NaN bit test for distinct operands");
    }
}
