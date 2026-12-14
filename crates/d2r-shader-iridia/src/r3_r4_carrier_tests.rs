//! Carrier rules R3 (strict float bitcasts adjacent to strict round_ni/compare producers) and
//! R4 (strict saturated precise add), CARRIER_RULE865D. CPU tests of words, import and IR only.
use crate::precision_carrier::prepare_spirv;
use iridia::precision::ProducerRole;
use iridia_naga as ir;

fn op(opcode: u32, len: u32, precise: u32, saturate: bool) -> u32 {
    opcode | (u32::from(saturate) << 13) | (precise << 19) | (len << 24)
}
fn container(body: &[u32]) -> Vec<u8> {
    let mut w: Vec<u32> = vec![0x50050, 0, 0x0100086a, 0x02000068, 2, 0x0400009b, 1, 1, 1];
    w.extend([0x08000036, 0x0010_00f2, 0, 0x0000_4002, 0xbe4c_cccd, 0x8000_0001, 0x7f80_0001, 0x3f80_0000]);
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
/// SHEX1626 shape: add_sat [precise(w)] r0.w, r0.w, l(0.2)
fn add_sat_body(addend: u32) -> Vec<u32> {
    vec![op(0, 7, 8, true), 0x0010_0082, 0, 0x0010_003a, 0, 0x0000_4001, addend]
}
/// frc [precise(xyz)] r1.xyz, r0.xyzx: a strict graph with R3 bitcasts.
fn frc_body() -> Vec<u32> {
    vec![op(26, 5, 7, false), 0x0010_0072, 1, 0x0010_0246, 0]
}
fn instructions(w: &[u32]) -> Vec<(usize, u32, Vec<u32>)> {
    let mut out = vec![];
    let mut at = 5;
    while at < w.len() {
        let n = (w[at] >> 16) as usize;
        out.push((at, w[at] & 0xffff, w[at + 1..at + n].to_vec()));
        at += n;
    }
    out
}
fn parse(w: &[u32]) -> Result<naga::Module, String> {
    let options = naga::front::spv::Options { adjust_coordinate_space: false, strict_capabilities: true, block_ctx_dump_prefix: None };
    naga::front::spv::Frontend::new(w.iter().copied(), &options).parse().map_err(|e| e.to_string())
}
/// saturate(rn(x + 0.2f)) as WARP returns it.
fn warp_add_sat02(b: u32) -> u32 {
    let s = f32::from_bits(b) + f32::from_bits(0x3e4c_cccd);
    (if s.is_nan() { 0.0f32 } else if s <= 0.0 { 0.0 } else if s >= 1.0 { 1.0 } else { s }).to_bits()
}

#[test]
fn r3_strict_bitcasts_are_exactly_the_adjacent_ones_and_round_trip() {
    let p = iridia_dxbc::lift(&container(&frc_body())).unwrap();
    let a = prepare_spirv(&p, &Default::default()).unwrap();
    let w = a.words();
    let ins = instructions(w);
    let e = a.emission_report().strict_bitcasts865.clone();
    let i = a.import_report().strict_bitcasts865.clone();
    // frc: asfloat(flushed) feeds the strict Floor (and the R2 subtract); asuint(x - floor x) is
    // not adjacent to a strict producer (the subtract is R2 0x7), so exactly one strict bitcast.
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!(i.iter().map(|x| x.0).collect::<Vec<_>>(), e.iter().map(|x| x.1).collect::<Vec<_>>());
    for (_, id) in &e {
        assert!(ins.iter().any(|(_, o, x)| *o == 71 && *x == vec![*id, 40, 0]));
        assert!(ins.iter().any(|(_, o, x)| *o == 124 && x[1] == *id));
    }
    a.validate_payload(a.words()).unwrap();
    // Stripping the strict decoration from the adjacent bitcast is refused.
    let id = e[0].1;
    let (at, _, _) = ins.iter().find(|(_, o, x)| *o == 71 && *x == vec![id, 40, 0]).cloned().unwrap();
    let mut x = w.to_vec();
    x.drain(at..at + 4);
    assert!(parse(&x).is_err());
    // Adding a strict decoration to a non-adjacent bitcast is refused.
    let other = ins.iter().find(|(_, o, x)| *o == 124 && x[1] != id).map(|(_, _, x)| x[1]).unwrap();
    let first_decorate = ins.iter().find(|(_, o, _)| *o == 71).map(|(at, _, _)| *at).unwrap();
    let mut x = w.to_vec();
    x.splice(first_decorate..first_decorate, [(4 << 16) | 71, other, 40, 0]);
    assert!(parse(&x).is_err());
}

#[test]
fn r4_add_sat_lifted_ir_reproduces_warp() {
    let p = iridia_dxbc::lift(&container(&add_sat_body(0x3e4c_cccd))).unwrap();
    let b = p.precision.bindings().iter().find(|b| b.role == ProducerRole::SaturateAdd).cloned().unwrap();
    assert_eq!(b.control(), Some(ir::ArithmeticControl::AddF32StrictV1));
    let f = &p.module.entry_points[0].function;
    let (x, _, result) = iridia::precision::add_sat_graph(f, b.producer.expression).unwrap();
    fn eval(f: &ir::Function, h: ir::Handle<ir::Expression>, x: ir::Handle<ir::Expression>, v: u32) -> u32 {
        if h == x {
            return v;
        }
        match f.expressions[h] {
            ir::Expression::Literal(ir::Literal::U32(v)) => v,
            ir::Expression::Literal(ir::Literal::F32(v)) => v.to_bits(),
            ir::Expression::As { expr, convert: None, .. } => eval(f, expr, x, v),
            ir::Expression::Binary { op, left, right } => {
                let (a, b) = (eval(f, left, x, v), eval(f, right, x, v));
                match op {
                    ir::BinaryOperator::Add => (f32::from_bits(a) + f32::from_bits(b)).to_bits(),
                    ir::BinaryOperator::Less => u32::from(a < b),
                    ir::BinaryOperator::LessEqual => u32::from(a <= b),
                    _ => panic!("{op:?}"),
                }
            }
            ir::Expression::Select { condition, accept, reject } => {
                if eval(f, condition, x, v) != 0 { eval(f, accept, x, v) } else { eval(f, reject, x, v) }
            }
            ref e => panic!("{e:?}"),
        }
    }
    let mut inputs = vec![0u32, 0x8000_0000, 1, 0x8000_0001, 0x7f80_0000, 0xff80_0000, 0x7fc0_0000, 0xffc0_0001, 0xbe4c_cccd, 0x3f4c_cccd, 0x3f4c_cccc, 0x3f4c_ccce, 0xbe4c_ccce, 0xbe4c_cccc];
    let mut seed = 0x865d_5a7u32;
    for _ in 0..1_000_000 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        inputs.push(seed);
    }
    for v in inputs {
        // Edge results as measured: NaN -> 0, +inf -> 1, -inf -> 0, +-0/+-denormal -> 0.2.
        let want = if v & 0x7f80_0000 == 0 { 0x3e4c_cccd } else { warp_add_sat02(v) };
        assert_eq!(eval(f, result, x, v), want, "{v:#x}");
    }
    assert_eq!(warp_add_sat02(0x7fc0_0000), 0);
    assert_eq!(warp_add_sat02(0x7f80_0000), 0x3f80_0000);
    assert_eq!(warp_add_sat02(0xff80_0000), 0);
}

#[test]
fn r4_add_sat_receipt_carrier_and_refusals() {
    let refusal = |body: &[u32]| match iridia_dxbc::precision_inventory(&container(body)).unwrap() {
        Ok(_) => "admitted",
        Err(d) => d.reason,
    };
    assert_eq!(refusal(&add_sat_body(0x3e4c_cccd)), "admitted");
    assert_eq!(refusal(&add_sat_body(0x3e80_0000)), "PreciseAddSatAddendNotMeasured");
    assert_eq!(refusal(&[op(0, 7, 8, true), 0x0010_00c2, 0, 0x0010_03fa, 0, 0x0000_4001, 0x3e4c_cccd]), "PreciseAddSatPartialPrecisionUnsupported");
    assert_eq!(refusal(&[op(0, 8, 8, true), 0x0010_0082, 0, 0x8010_003a, 0x41, 0, 0x0000_4001, 0x3e4c_cccd]), "PreciseAddSatModifierOrControlUnsupported");
    let p = iridia_dxbc::lift(&container(&add_sat_body(0x3e4c_cccd))).unwrap();
    let b = p.precision.bindings().iter().find(|b| b.role == ProducerRole::SaturateAdd).cloned().unwrap();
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
    for (old, new) in [(0x3f80_0000u32, 0x3f7f_ffffu32), (0x7f80_0000, 0x7f80_0001), (0x0080_0000, 0)] {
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
    m.entry_points[0].function.expression_controls.insert(b.producer.expression, ir::ArithmeticControl::NoContraction);
    assert!(reseal(&m).is_err(), "an R2 NoContraction add_sat is refused");
    let a = prepare_spirv(&p, &Default::default()).unwrap();
    assert_eq!(a.add_sat().len(), 1);
    let j = &a.add_sat()[0];
    let w = a.words();
    assert!(w.windows(4).any(|x| x == [(4 << 16) | 71, j.result_id, 40, 0]), "strict mask 0, not R2 0x7");
    assert!(!w.windows(4).any(|x| x == [(4 << 16) | 71, j.result_id, 40, 7]));
    assert_eq!(a.emission_report().strict_bitcasts865.len(), 2, "asfloat(x) operand and asuint(sum) consumer");
    a.validate_payload(a.words()).unwrap();
    let m = a.imported_module();
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(m).unwrap();
    let mut text = String::new();
    let options = naga::back::hlsl::Options {
        shader_model: naga::back::hlsl::ShaderModel::V6_0,
        experimental_arithmetic_control_out_results: true,
        ..Default::default()
    };
    naga::back::hlsl::Writer::new(&mut text, &options, &naga::back::hlsl::PipelineOptions::default()).write(m, &info, None).unwrap();
    assert!(text.contains("precise float result = operands[0] + operands[1];"));
    assert!(text.contains("1065353216u") && text.contains("2139095040u") && text.contains("8388608u"));
}
