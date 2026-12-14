//! Precise DXBC `round_ni` receipt -> producer -> carrier -> import -> consumer.
//!
//! Numerical reference: Microsoft Learn, "round_ni (sm4 - asm)" special-value table
//! (src -inf,-F,-denorm,-0,+0,+denorm,+F,+inf,NaN -> dest -inf,-F,-0,-0,+0,+0,+F,+inf,NaN;
//! "rounds toward -infinity, commonly known as floor()"), and "Floating-point rules
//! (Direct3D 11)": denorms are flushed to sign-preserved zero on input and output of any
//! floating-point mathematical operation; NaN input produces NaN, bit pattern not preserved.
//! These are CPU tests of the documented contract only. No GPU/DXC/Vulkan result is claimed.
use crate::precision_carrier::prepare_spirv;
use iridia::precision::ProducerRole;
use iridia_naga as ir;

// ---------------------------------------------------------------- numerical reference

/// D3D `round_ni` per the documented table (32-bit float rules: denorm in -> signed zero).
fn d3d_round_ni(bits: u32) -> u32 {
    let x = f32::from_bits(bits);
    if x.is_nan() {
        return 0x7fc0_0000; // any NaN; the payload is not required to survive
    }
    if x.is_subnormal() {
        return bits & 0x8000_0000; // sign-preserved zero
    }
    if x.is_infinite() || x == 0.0 {
        return bits;
    }
    // Finite normal: largest integral value not greater than x. Exact for every f32.
    x.floor().to_bits()
}
/// The lowering under an FTZ consumer: flush the input denormal, then IEEE floor.
fn ftz_floor(bits: u32) -> u32 {
    let x = f32::from_bits(bits);
    let x = if x.is_subnormal() { f32::from_bits(bits & 0x8000_0000) } else { x };
    x.floor().to_bits()
}
fn same(a: u32, b: u32) -> bool {
    let (x, y) = (f32::from_bits(a), f32::from_bits(b));
    (x.is_nan() && y.is_nan()) || a == b
}

#[test]
fn round_ni_documented_special_values() {
    let cases: &[(f32, f32)] = &[
        (f32::NEG_INFINITY, f32::NEG_INFINITY),
        (f32::INFINITY, f32::INFINITY),
        (-0.0, -0.0),
        (0.0, 0.0),
        (-0.5, -1.0),
        (0.5, 0.0),
        (-1.0, -1.0),
        (1.0, 1.0),
        (-1.5, -2.0),
        (2.5, 2.0),
        (-2.0000002, -3.0),
        (1.9999999, 1.0),
        (8388607.5, 8388607.0),   // 2^23 - 0.5: last f32 with a fraction
        (-8388607.5, -8388608.0),
        (8388608.0, 8388608.0),   // 2^23: every larger f32 is integral
        (-8388609.0, -8388609.0),
        (16777217.0, 16777216.0), // not representable: input is already 2^24
        (f32::MAX, f32::MAX),
        (f32::MIN, f32::MIN),
        (f32::MIN_POSITIVE, 0.0),   // smallest normal
        (-f32::MIN_POSITIVE, -1.0), // negative normal tiny -> -1 (it is -F, not -denorm)
    ];
    for &(x, want) in cases {
        let got = d3d_round_ni(x.to_bits());
        assert_eq!(got, want.to_bits(), "{x:e}");
        assert_eq!(ftz_floor(x.to_bits()), want.to_bits(), "{x:e}");
    }
    // Denormals: the documented table maps -denorm to -0 and +denorm to +0.
    for bits in [1u32, 0x007f_ffff, 0x0040_0000] {
        assert_eq!(d3d_round_ni(bits), 0);
        assert_eq!(d3d_round_ni(bits | 0x8000_0000), 0x8000_0000);
        // Without input flushing IEEE floor gives -1 for a negative denormal:
        // the consumer's FP32 denormal mode is load-bearing (unresolved off-CPU).
        assert_eq!(f32::from_bits(bits | 0x8000_0000).floor(), -1.0);
        assert_eq!(ftz_floor(bits | 0x8000_0000), 0x8000_0000);
    }
    for nan in [0x7fc0_0000u32, 0x7f80_0001, 0xffc0_0000, 0xff80_0001] {
        assert!(f32::from_bits(d3d_round_ni(nan)).is_nan());
        assert!(f32::from_bits(ftz_floor(nan)).is_nan());
    }
}

#[test]
fn round_ni_ftz_floor_matches_reference_on_all_denormals_and_a_full_exponent_sweep() {
    let mut diverge_without_ftz = 0u64;
    // Every denormal of both signs.
    for m in 1u32..=0x007f_ffff {
        for s in [0, 0x8000_0000] {
            let b = s | m;
            assert!(same(ftz_floor(b), d3d_round_ni(b)));
            if f32::from_bits(b).floor().to_bits() != d3d_round_ni(b) {
                diverge_without_ftz += 1;
            }
        }
    }
    // Only every negative denormal diverges under plain IEEE floor.
    assert_eq!(diverge_without_ftz, 0x007f_ffff);
    // Every exponent with mantissa edge cases plus a fixed pseudo-random sweep.
    let mut seed = 0x8490_0001u32;
    for e in 0u32..=255 {
        for m in [0u32, 1, 2, 0x0040_0000, 0x007f_fffe, 0x007f_ffff] {
            for s in [0, 0x8000_0000] {
                let b = s | (e << 23) | m;
                assert!(same(ftz_floor(b), d3d_round_ni(b)), "{b:#x}");
            }
        }
        for _ in 0..4096 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let b = (seed & 0x807f_ffff) | (e << 23);
            assert!(same(ftz_floor(b), d3d_round_ni(b)), "{b:#x}");
        }
    }
}

// ---------------------------------------------------------------- synthetic DXBC

const ROUND_NI: u32 = 65;
const MOV: u32 = 54;
const MUL: u32 = 56;
fn op(opcode: u32, len: u32, precise: u32, saturate: bool) -> u32 {
    opcode | (u32::from(saturate) << 13) | (precise << 19) | (len << 24)
}
const R0_XY: u32 = 0x0010_0032;
const R0_XYZW: u32 = 0x0010_00f2;
const R0_ZW: u32 = 0x0010_00c2;
const R0_XYXX: u32 = 0x0010_0046;
const R0_XXXY: u32 = 0x0010_0406;
const IMM4: u32 = 0x0000_4002;

fn container(body: &[u32], flags: bool) -> Vec<u8> {
    let mut w: Vec<u32> = vec![0x50050, 0];
    if flags {
        w.push(0x0100086a); // dcl_globalFlags refactoringAllowed
    }
    w.extend([0x02000068, 1, 0x0400009b, 1, 1, 1]);
    // mov r0.xyzw, l(-1.5, 2.5, -0.0, 3.0): ordinary producer of the floor input.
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
/// round_ni [precise(xy)] r0.xy, r0.xyxx ; mul [precise(zw)] r0.zw, r0.xxxy, l(0,0,.5,.5)
fn precise_body() -> Vec<u32> {
    vec![
        op(ROUND_NI, 5, 3, false), R0_XY, 0, R0_XYXX, 0,
        op(MUL, 10, 12, false), R0_ZW, 0, R0_XXXY, 0, IMM4, 0, 0, 0x3f00_0000, 0x3f00_0000,
    ]
}
fn refusal(body: &[u32], flags: bool) -> &'static str {
    match iridia_dxbc::precision_inventory(&container(body, flags)).unwrap() {
        Ok(_) => "admitted",
        Err(d) => d.reason,
    }
}

#[test]
fn round_ni_receipt_and_producer_preserve_control() {
    let p = iridia_dxbc::lift(&container(&precise_body(), true)).unwrap();
    let rounds: Vec<_> = p
        .precision
        .bindings()
        .iter()
        .filter(|b| b.role == ProducerRole::RoundNi)
        .collect();
    assert_eq!(rounds.len(), 1);
    let b = rounds[0];
    assert!(b.controlled);
    assert_eq!(b.original_lanes, [0, 1]);
    assert_eq!(b.packed_positions, [0, 1]);
    assert_eq!(b.width.get(), 2);
    assert_eq!(b.control(), Some(ir::ArithmeticControl::FloorF32NoRefactoringV1));
    let f = &p.module.entry_points[0].function;
    assert!(matches!(
        f.expressions[b.producer.expression],
        ir::Expression::Math { fun: ir::MathFunction::Floor, arg1: None, .. }
    ));
    assert_eq!(
        f.expression_controls.get(&b.producer.expression),
        Some(&ir::ArithmeticControl::FloorF32NoRefactoringV1)
    );
    // The precise consumer keeps its own source control.
    let mul = p
        .precision
        .bindings()
        .iter()
        .find(|b| b.role == ProducerRole::Elementwise && b.controlled)
        .unwrap();
    assert_eq!(mul.control(), Some(ir::ArithmeticControl::NoContraction));
    p.precision
        .validate(&p.module, p.provenance.source_hash.as_deref())
        .unwrap();
    // Dropping or substituting the control is detected, never silently accepted.
    let mut dropped = p.module.clone();
    dropped.entry_points[0]
        .function
        .expression_controls
        .shift_remove(&b.producer.expression);
    // The sealed receipt is bound to the lifted module identity.
    assert_eq!(
        p.precision.validate(&dropped, p.provenance.source_hash.as_deref()).unwrap_err(),
        "PreciseStaleModuleIdentity"
    );
    // A receipt freshly sealed against the altered module still refuses at the producer.
    let mut r = iridia::precision::PrecisionReceipt::new(p.precision.records().to_vec());
    for w in p.precision.visited() {
        r.visit(*w)
    }
    for b in p.precision.bindings() {
        r.bind(b.clone())
    }
    assert_eq!(
        r.seal_initial(&dropped, p.provenance.source_hash.as_deref()).unwrap_err(),
        "PreciseProducerMismatch"
    );
    let mut swapped = p.module.clone();
    swapped.entry_points[0]
        .function
        .expression_controls
        .insert(b.producer.expression, ir::ArithmeticControl::NoContraction);
    assert!(p.precision.validate(&swapped, p.provenance.source_hash.as_deref()).is_err());
    assert!(
        ir::valid::Validator::new(ir::valid::ValidationFlags::all(), ir::valid::Capabilities::all())
            .validate(&swapped)
            .is_err()
    );
}

#[test]
fn round_ni_ordinary_round_ni_stays_uncontrolled() {
    let body = [op(ROUND_NI, 5, 0, false), R0_XY, 0, R0_XYXX, 0];
    let p = iridia_dxbc::lift(&container(&body, true)).unwrap();
    assert!(p.precision.bindings().iter().all(|b| b.role != ProducerRole::RoundNi));
    let f = &p.module.entry_points[0].function;
    assert!(f.expressions.iter().any(|(_, e)| matches!(e, ir::Expression::Math { fun: ir::MathFunction::Floor, .. })));
    assert!(f.expression_controls.is_empty());
}

#[test]
fn round_ni_refuses_what_it_cannot_preserve() {
    assert_eq!(refusal(&precise_body(), true), "admitted");
    // Partially precise write mask.
    assert_eq!(
        refusal(&[op(ROUND_NI, 5, 1, false), R0_XY, 0, R0_XYXX, 0], true),
        "PreciseRoundNiPartialPrecisionUnsupported"
    );
    // _sat.
    assert_eq!(
        refusal(&[op(ROUND_NI, 5, 3, true), R0_XY, 0, R0_XYXX, 0], true),
        "PreciseRoundNiModifierOrControlUnsupported"
    );
    // -src and |src| (extended operand modifier token).
    for modifier in [0x41u32, 0x81, 0xc1] {
        assert_eq!(
            refusal(&[op(ROUND_NI, 6, 3, false), R0_XY, 0, R0_XYXX | 0x8000_0000, modifier, 0], true),
            "PreciseRoundNiModifierOrControlUnsupported"
        );
    }
    // Minimum-precision source.
    assert_eq!(
        refusal(&[op(ROUND_NI, 6, 3, false), R0_XY, 0, R0_XYXX | 0x8000_0000, 0x4001, 0], true),
        "PreciseRoundNiModifierOrControlUnsupported"
    );
    // Precise without refactoringAllowed remains the existing global refusal.
    assert_eq!(refusal(&precise_body(), false), "PreciseWithoutRefactoringAllowed");
}

#[test]
fn round_ni_naga_validation_binds_control_to_f32_floor_only() {
    let mut p = iridia_dxbc::lift(&container(&precise_body(), true)).unwrap();
    let v = || ir::valid::Validator::new(ir::valid::ValidationFlags::all(), ir::valid::Capabilities::all());
    v().validate(&p.module).unwrap();
    let f = &mut p.module.entry_points[0].function;
    let mul = f
        .expression_controls
        .iter()
        .find(|(_, c)| **c == ir::ArithmeticControl::NoContraction)
        .map(|(h, _)| *h)
        .unwrap();
    f.expression_controls.insert(mul, ir::ArithmeticControl::FloorF32NoRefactoringV1);
    assert!(v().validate(&p.module).is_err());
}

// ---------------------------------------------------------------- carrier, import, consumer

fn prepared() -> crate::precision_carrier::PreparedSpirv {
    let p = iridia_dxbc::lift(&container(&precise_body(), true)).unwrap();
    prepare_spirv(&p, &Default::default()).unwrap()
}

#[test]
fn round_ni_carrier_and_import_join() {
    let a = prepared();
    let j = a.round_ni();
    assert_eq!(j.len(), 1);
    let j = &j[0];
    assert_eq!(j.instruction, 8);
    assert_eq!(j.original_lanes, [0, 1]);
    assert_eq!(j.control, naga::ArithmeticControl::FloorF32NoRefactoringV1);
    let w = a.words();
    // OpCapability FloatControls2 and OpDecorate %floor FPFastMathMode None.
    assert!(w.windows(2).any(|x| x == [(2 << 16) | 17, 6029]));
    assert!(w.windows(4).any(|x| x == [(4 << 16) | 71, j.result_id, 40, 0]));
    let f = crate::unary_carrier::function(a.imported_module(), j.imported);
    assert_eq!(
        f.expression_controls.get(&j.imported.expression),
        Some(&naga::ArithmeticControl::FloorF32NoRefactoringV1)
    );
    a.validate_payload(a.words()).unwrap();
}

#[test]
fn round_ni_carrier_refuses_dropped_or_altered_correspondence() {
    let a = prepared();
    let join = |e: &ir::correspondence::EmissionReport, i: &naga::correspondence::ImportReport| {
        crate::round_ni_carrier::join(a.receipt(), a.imported_module(), e, i)
    };
    join(a.emission_report(), a.import_report()).unwrap();
    // Emission control dropped.
    let mut e = a.emission_report().clone();
    e.floor[0].control = None;
    assert!(join(&e, a.import_report()).is_err());
    // Emission row missing.
    let mut e = a.emission_report().clone();
    e.floor.clear();
    assert_eq!(join(&e, a.import_report()).unwrap_err(), "RoundNiEmissionMissingOrAmbiguous");
    // Import control dropped / substituted / row unsupported.
    for mutate in 0..3 {
        let mut i = a.import_report().clone();
        match &mut i.floor[0] {
            naga::correspondence::ImportedFloor::Direct { control, result_id, function_id, .. } => match mutate {
                0 => *control = None,
                1 => *control = Some(naga::ArithmeticControl::NoContraction),
                _ => {
                    let (r, f) = (*result_id, *function_id);
                    i.floor[0] = naga::correspondence::ImportedFloor::Unsupported { function_id: f, result_id: r };
                }
            },
            _ => panic!("expected a direct floor import"),
        }
        assert!(join(a.emission_report(), &i).is_err());
    }
    // The imported module losing its control.
    let mut m = a.imported_module().clone();
    let j = &a.round_ni()[0];
    match j.imported.owner {
        naga::correspondence::Owner::Function(h) => {
            m.functions[h].expression_controls.shift_remove(&j.imported.expression);
        }
        naga::correspondence::Owner::EntryPoint(k) => {
            m.entry_points[k].function.expression_controls.shift_remove(&j.imported.expression);
        }
    }
    assert!(
        crate::round_ni_carrier::join(a.receipt(), &m, a.emission_report(), a.import_report())
            .is_err()
    );
}

#[test]
fn round_ni_spirv_frontend_refuses_control_without_float_controls2() {
    let a = prepared();
    let mut w = a.words().to_vec();
    // Remove OpCapability FloatControls2: the decoration can no longer be admitted.
    let at = w.windows(2).position(|x| x == [(2 << 16) | 17, 6029]).unwrap();
    w.drain(at..at + 2);
    let options = naga::front::spv::Options {
        adjust_coordinate_space: false,
        strict_capabilities: true,
        block_ctx_dump_prefix: None,
    };
    assert!(naga::front::spv::Frontend::new(w.iter().copied(), &options).parse().is_err());
}

#[test]
fn round_ni_hlsl_consumer_isolates_precise_floor_per_lane() {
    let a = prepared();
    let m = a.imported_module();
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(m)
        .unwrap();
    let hlsl = |model, experimental| {
        let mut text = String::new();
        let options = naga::back::hlsl::Options {
            shader_model: model,
            experimental_arithmetic_control_out_results: experimental,
            ..Default::default()
        };
        let pipeline = naga::back::hlsl::PipelineOptions::default();
        naga::back::hlsl::Writer::new(&mut text, &options, &pipeline)
            .write(m, &info, None)
            .map(|_| text)
    };
    let text = hlsl(naga::back::hlsl::ShaderModel::V6_0, true).unwrap();
    assert_eq!(text.matches("precise float result = floor(operands[0]);").count(), 1);
    if let Some(dir) = std::env::var_os("D2R_IRIDIA_HLSL_DUMP") { let _ = std::fs::write(std::path::Path::new(&dir).join("round_ni849-synthetic.hlsl"), &text); }
    // The namer may prefix/suffix the helper name; its isolated body is exact.
    assert_eq!(
        text.matches("naga_floor_no_refactoring_v1_(inout float operands[1]) {\n    precise float result = floor(operands[0]);\n    operands[0] = result;\n}")
            .count(),
        1
    );
    assert!(text.contains("[noinline]\nvoid gen_naga_floor_no_refactoring_v1_(inout float"));
    // One isolated helper call per written lane (x, y).
    assert_eq!(
        text.lines()
            .filter(|l| l.trim_start().starts_with("gen_naga_floor_no_refactoring_v1_(gen_naga_operands"))
            .count(),
        2
    );
    // The precise mul consumer keeps its own isolated helper.
    assert!(text.contains("precise float result = operands[0] * operands[1];"));
    // A consumer that cannot preserve the control refuses instead of dropping it.
    assert!(hlsl(naga::back::hlsl::ShaderModel::V5_1, true).is_err());
    assert!(hlsl(naga::back::hlsl::ShaderModel::V6_0, false).is_err());
}
