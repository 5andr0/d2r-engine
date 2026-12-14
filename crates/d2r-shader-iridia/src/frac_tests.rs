//! Precise DXBC `frc` reproducing the measured WARP result bit-exactly.
//!
//! Evidence: D3D12 WARP (Microsoft Basic Render Driver, d3d10warp.dll 10.0.26100.9818) ran fxc
//! (SDK 10.0.26100.0) `frc [precise(x)]` (cs_5_0) and dxc `Frc` (cs_6_0) over all 2^32 input bit
//! patterns: zero mismatches against `warp_frc` below (FNV-1a64 of all outputs
//! 0x70886210a6a3bc7c); 859,832,320 negative inputs give 0x3f7fffff where `x - floor(x)` rounds
//! to 1.0. The table `WARP_FRC` holds measured rows (input bits, WARP output bits).
//! CPU tests of the measured contract and of the actual lifted IR only; no GPU/DXC/Vulkan claim.
use crate::frac_warp_table::WARP_FRC;
use crate::precision_carrier::prepare_spirv;
use iridia::precision::ProducerRole;
use iridia_naga as ir;

/// The measured WARP function (same definition as warp865_all.cpp's model).
pub(crate) fn warp_frc(b: u32) -> u32 {
    if b & 0x7f80_0000 == 0x7f80_0000 {
        return if b & 0x007f_ffff != 0 { b | 0x0040_0000 } else { 0xffc0_0000 };
    }
    let flushed = if b & 0x7f80_0000 == 0 { b & 0x8000_0000 } else { b };
    let x = f32::from_bits(flushed);
    let d = (x - x.floor()).to_bits();
    if d == 0x3f80_0000 { 0x3f7f_ffff } else { d }
}

#[test]
fn frac_model_reproduces_the_measured_warp_table() {
    assert!(WARP_FRC.len() > 300);
    for &(input, warp) in WARP_FRC {
        assert_eq!(warp_frc(input), warp, "{input:#010x}");
    }
    // The document formula without the clamp differs exactly where it rounds to 1.0.
    let t = |b: u32| WARP_FRC.iter().find(|r| r.0 == b).unwrap().1;
    assert_eq!(t(0xb300_0000), 0x3f7f_ffff); // -2^-25: 1 + x rounds to 1.0
    let x = f32::from_bits(0xb300_0000);
    assert_eq!((x - x.floor()).to_bits(), 0x3f80_0000);
    assert_eq!(t(0x8000_0000), 0); // -0 -> +0
    assert_eq!(t(0x8000_0001), 0); // -denorm -> +0
    assert_eq!(t(0x807f_ffff), 0);
    assert_eq!(t(0x8080_0000), 0x3f7f_ffff); // -min normal
    assert_eq!(t(0xbf7f_ffff), 0x3380_0000);
    assert_eq!(t(0xcb00_0001), 0); // large magnitudes
    assert_eq!(t(0x7f80_0000), 0xffc0_0000); // +inf
    assert_eq!(t(0xff80_0000), 0xffc0_0000); // -inf
    assert_eq!(t(0x7f80_0001), 0x7fc0_0001); // NaN payload quietened, sign kept
    assert_eq!(t(0xff80_0001), 0xffc0_0001);
}

#[test]
fn frac_model_sweep_matches_its_definition_classes() {
    // Every denormal of both signs -> +0; every output is in [0, 0x3f7fffff] or NaN.
    for m in 1u32..=0x007f_ffff {
        assert_eq!(warp_frc(m), 0);
        assert_eq!(warp_frc(0x8000_0000 | m), 0);
    }
    let mut seed = 0x865d_0001u32;
    for _ in 0..4_000_000 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let o = warp_frc(seed);
        let nan = seed & 0x7f80_0000 == 0x7f80_0000;
        assert!(nan || o <= 0x3f7f_ffff, "{seed:#x} -> {o:#x}");
    }
}

// ---------------------------------------------------------------- synthetic DXBC

const FRC: u32 = 26;
fn op(opcode: u32, len: u32, precise: u32, saturate: bool) -> u32 {
    opcode | (u32::from(saturate) << 13) | (precise << 19) | (len << 24)
}
const R1_XYZ: u32 = 0x0010_0072;
const R0_XYZX: u32 = 0x0010_0246;
const IMM4: u32 = 0x0000_4002;

fn container(body: &[u32], flags: bool) -> Vec<u8> {
    let mut w: Vec<u32> = vec![0x50050, 0];
    if flags {
        w.push(0x0100086a);
    }
    w.extend([0x02000068, 2, 0x0400009b, 1, 1, 1]);
    w.extend([0x08000036, 0x0010_00f2, 0, IMM4, 0xb300_0000, 0x8000_0001, 0x7f80_0001, 0x3fc0_0000]);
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
/// The original VS shape: frc [precise(xyz)] r1.xyz, r0.xyzx
fn vs_body() -> Vec<u32> {
    vec![op(FRC, 5, 7, false), R1_XYZ, 1, R0_XYZX, 0]
}
fn refusal(body: &[u32], flags: bool) -> &'static str {
    match iridia_dxbc::precision_inventory(&container(body, flags)).unwrap() {
        Ok(_) => "admitted",
        Err(d) => d.reason,
    }
}

/// CPU evaluation of the lifted IR subset (u32 lanes; f32 ops on bit patterns).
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
        ir::Expression::Math { fun: ir::MathFunction::Floor, arg, .. } => {
            eval(f, arg, inputs).into_iter().map(|b| f32::from_bits(b).floor().to_bits()).collect()
        }
        ir::Expression::Binary { op, left, right } => {
            let (a, b) = (eval(f, left, inputs), eval(f, right, inputs));
            match op {
                ir::BinaryOperator::And => zip(a, b, &|x, y| x & y),
                ir::BinaryOperator::InclusiveOr => zip(a, b, &|x, y| x | y),
                ir::BinaryOperator::Equal => zip(a, b, &|x, y| u32::from(x == y)),
                ir::BinaryOperator::NotEqual => zip(a, b, &|x, y| u32::from(x != y)),
                ir::BinaryOperator::Subtract => {
                    zip(a, b, &|x, y| (f32::from_bits(x) - f32::from_bits(y)).to_bits())
                }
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

fn lifted() -> (iridia::Program, iridia::precision::ProducerBinding, iridia::precision::ProducerBinding) {
    let p = iridia_dxbc::lift(&container(&vs_body(), true)).unwrap();
    let get = |r| {
        let v: Vec<_> = p.precision.bindings().iter().filter(|b| b.role == r).cloned().collect();
        assert_eq!(v.len(), 1, "{r:?}");
        v[0].clone()
    };
    let (fl, sub) = (get(ProducerRole::FracFloor), get(ProducerRole::FracSubtract));
    (p, fl, sub)
}

#[test]
fn frac_lifted_ir_reproduces_warp_bit_exactly() {
    let (p, _, sub) = lifted();
    let f = &p.module.entry_points[0].function;
    let (source, result) = iridia::precision::frac_graph(f, sub.producer.expression).unwrap();
    // Every measured row, three lanes at a time (lane order varied), through the actual IR.
    for chunk in WARP_FRC.chunks(3) {
        let mut ins: Vec<u32> = chunk.iter().map(|r| r.0).collect();
        while ins.len() < 3 {
            ins.push(0);
        }
        let got = eval(f, result, &[(source, ins.clone())]);
        let want: Vec<u32> = ins.iter().map(|b| WARP_FRC.iter().find(|r| r.0 == *b).map_or(warp_frc(*b), |r| r.1)).collect();
        assert_eq!(got, want, "{ins:x?}");
    }
    // A pseudo-random sweep through the actual IR against the exhaustively measured function.
    let mut seed = 0x0865_d0d0u32;
    for _ in 0..200_000 {
        let mut v = [0u32; 3];
        for x in &mut v {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            *x = seed;
        }
        let got = eval(f, result, &[(source, v.to_vec())]);
        assert_eq!(got, v.iter().map(|b| warp_frc(*b)).collect::<Vec<_>>(), "{v:x?}");
    }
}

#[test]
fn frac_receipt_binds_controlled_floor_and_subtract() {
    let (p, fl, sub) = lifted();
    assert!(fl.controlled && sub.controlled);
    assert_eq!(fl.control(), Some(ir::ArithmeticControl::FloorF32NoRefactoringV1));
    assert_eq!(sub.control(), Some(ir::ArithmeticControl::NoContraction));
    assert_eq!(fl.original_lanes, [0, 1, 2]);
    assert_eq!(sub.operands[1].expression, fl.producer.expression);
    let f = &p.module.entry_points[0].function;
    assert_eq!(f.expression_controls.len(), 2);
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
    // Every documented constant is load-bearing.
    for (old, new) in [(0x3f80_0000u32, 0x3f80_0001u32), (0x3f7f_ffff, 0x3f80_0000), (0x0040_0000, 0), (0xffc0_0000, 0x7fc0_0000), (0x007f_ffff, 0x007f_fffe), (0x8000_0000, 0)] {
        let mut m = p.module.clone();
        let fm = &mut m.entry_points[0].function;
        let hs: Vec<_> = fm.expressions.iter().filter(|(_, e)| matches!(e, ir::Expression::Literal(ir::Literal::U32(x)) if *x == old)).map(|(h, _)| h).collect();
        assert!(!hs.is_empty(), "{old:#x}");
        for h in hs {
            fm.expressions[h] = ir::Expression::Literal(ir::Literal::U32(new));
        }
        assert!(reseal(&m).is_err(), "{old:#x}");
    }
    // Dropping either control, or letting the unclamped float result escape, is refused.
    for h in [fl.producer.expression, sub.producer.expression] {
        let mut m = p.module.clone();
        m.entry_points[0].function.expression_controls.shift_remove(&h);
        assert!(reseal(&m).is_err());
    }
    let mut m = p.module.clone();
    let fm = &mut m.entry_points[0].function;
    fm.expressions.append(
        ir::Expression::As { expr: sub.producer.expression, kind: ir::ScalarKind::Uint, convert: None },
        Default::default(),
    );
    assert!(reseal(&m).is_err());
    // Swapping the special-value select arms is refused.
    let mut m = p.module.clone();
    let fm = &mut m.entry_points[0].function;
    let (_, result) = iridia::precision::frac_graph(fm, sub.producer.expression).unwrap();
    let ir::Expression::Select { condition, accept, reject } = fm.expressions[result] else { panic!() };
    fm.expressions[result] = ir::Expression::Select { condition, accept: reject, reject: accept };
    assert!(reseal(&m).is_err());
}

#[test]
fn frac_ordinary_frc_stays_unbound() {
    let p = iridia_dxbc::lift(&container(&[op(FRC, 5, 0, false), R1_XYZ, 1, R0_XYZX, 0], true)).unwrap();
    assert!(p.precision.bindings().is_empty());
    assert!(p.module.entry_points[0].function.expression_controls.is_empty());
}

#[test]
fn frac_refuses_what_it_cannot_reproduce() {
    assert_eq!(refusal(&vs_body(), true), "admitted");
    assert_eq!(refusal(&[op(FRC, 5, 3, false), R1_XYZ, 1, R0_XYZX, 0], true), "PreciseFracPartialPrecisionUnsupported");
    assert_eq!(refusal(&[op(FRC, 5, 7, true), R1_XYZ, 1, R0_XYZX, 0], true), "PreciseFracModifierOrControlUnsupported");
    for ext in [0x41u32, 0x81, 0xc1, 0x4001] {
        assert_eq!(
            refusal(&[op(FRC, 6, 7, false), R1_XYZ, 1, R0_XYZX | 0x8000_0000, ext, 0], true),
            "PreciseFracModifierOrControlUnsupported"
        );
    }
    assert_eq!(refusal(&[op(FRC, 8, 7, false), R1_XYZ, 1, IMM4, 0, 0, 0, 0], true), "PreciseFracInputDomainUnsupported");
    assert_eq!(refusal(&vs_body(), false), "PreciseWithoutRefactoringAllowed");
}

fn prepared() -> crate::precision_carrier::PreparedSpirv {
    let p = iridia_dxbc::lift(&container(&vs_body(), true)).unwrap();
    prepare_spirv(&p, &Default::default()).unwrap()
}

#[test]
fn frac_carrier_and_import_join() {
    let a = prepared();
    assert_eq!(a.frac().len(), 1);
    assert_eq!(a.round_ni().len(), 1); // the frc Floor, through the round_ni Floor join
    let j = &a.frac()[0];
    assert_eq!(j.original_lanes, [0, 1, 2]);
    let w = a.words();
    // R2 (FC2 module): OpDecorate %sub FPFastMathMode 0x7 (the R2 NoContraction form).
    assert!(w.windows(4).any(|x| x == [(4 << 16) | 71, j.result_id, 40, 7]));
    assert!(!w.windows(3).any(|x| x[0] == (3 << 16) | 71 && x[2] == 42));
    assert!(w.windows(5).any(|x| x[0] == (5 << 16) | 131 && x[2] == j.result_id && x[3] == j.operands[0].0 && x[4] == j.operands[1].0));
    let floor = &a.round_ni()[0];
    assert!(w.windows(4).any(|x| x == [(4 << 16) | 71, floor.result_id, 40, 0]));
    a.validate_payload(a.words()).unwrap();
    // The imported graph is checked: a changed clamp constant in the stock module is refused.
    let mut m = a.imported_module().clone();
    let f = match j.imported.owner {
        naga::correspondence::Owner::Function(h) => &mut m.functions[h],
        naga::correspondence::Owner::EntryPoint(k) => &mut m.entry_points[k].function,
    };
    let d = j.imported.expression;
    let naga::Expression::Binary { left, right, .. } = f.expressions[d] else { panic!() };
    f.expressions[d] = naga::Expression::Binary { op: naga::BinaryOperator::Subtract, left: right, right: left };
    assert!(crate::frac_carrier::join(a.receipt(), &m, a.emission_report(), a.import_report(), a.round_ni()).is_err());
    assert!(crate::frac_carrier::stock_frac_graph(a.imported_module(), crate::unary_carrier::function(a.imported_module(), j.imported), d));
    // The floor join must agree.
    assert!(crate::frac_carrier::join(a.receipt(), a.imported_module(), a.emission_report(), a.import_report(), &[]).is_err());
}

#[test]
fn frac_hlsl_consumer_isolates_floor_and_subtract_per_lane() {
    let a = prepared();
    let m = a.imported_module();
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(m).unwrap();
    let hlsl = |model, experimental| {
        let mut text = String::new();
        let options = naga::back::hlsl::Options {
            shader_model: model,
            experimental_arithmetic_control_out_results: experimental,
            ..Default::default()
        };
        naga::back::hlsl::Writer::new(&mut text, &options, &naga::back::hlsl::PipelineOptions::default())
            .write(m, &info, None)
            .map(|_| text)
    };
    let text = hlsl(naga::back::hlsl::ShaderModel::V6_0, true).unwrap();
    if let Some(dir) = std::env::var_os("D2R_IRIDIA_HLSL_DUMP") { let _ = std::fs::write(std::path::Path::new(&dir).join("frac865d-synthetic.hlsl"), &text); }
    assert!(text.contains("precise float result = floor(operands[0]);"));
    assert!(text.contains("precise float result = operands[0] - operands[1];"));
    assert_eq!(text.lines().filter(|l| l.trim_start().starts_with("gen_naga_floor_no_refactoring_v1_(gen_naga_operands")).count(), 3);
    for c in ["1065353216u", "1065353215u", "4290772992u", "4194304u", "8388607u", "2139095040u", "2147483648u"] {
        assert!(text.contains(c), "{c}");
    }
    assert!(hlsl(naga::back::hlsl::ShaderModel::V5_1, true).is_err());
    assert!(hlsl(naga::back::hlsl::ShaderModel::V6_0, false).is_err());
}
