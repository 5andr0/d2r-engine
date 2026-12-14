//! Precise immediate `mov` is a raw 32-bit copy for every bit pattern.
//!
//! Source semantics: "Floating-point rules (Direct3D 11)": denormal flushing applies to
//! floating-point mathematical operations, "Exceptions are made for any I/O or data movement
//! operation that doesn't manipulate the data", and NaN bit patterns need not survive "unless the
//! operation is a raw move instruction". The lifter stores immediate lanes as u32 literal bits;
//! these tests prove the bits through receipt, SPIR-V words, stock import and HLSL text.
//! The consuming precise add keeps its own D3D semantics (denormal flush is its unresolved gate).
use crate::precision_carrier::prepare_spirv;

const SPECIAL: [u32; 10] = [
    0x0000_0000, // +0
    0x8000_0000, // -0
    0x0000_0001, // smallest +denormal
    0x8000_0001, // smallest -denormal
    0x007f_ffff, // largest +denormal
    0x807f_ffff, // largest -denormal
    0x7f80_0000, // +inf
    0xff80_0000, // -inf
    0x7fc0_0001, // quiet NaN with payload
    0xff80_0001, // signalling-pattern NaN, sign set
];

/// cs_5_0: mov [precise(w)] r0.w, l(bits) ; add [precise(w)] r0.w, r0.wwww, l(2.0)
fn container(bits: u32) -> Vec<u8> {
    let mut w: Vec<u32> = vec![
        0x50050, 0, 0x0100086a, 0x02000068, 1, 0x0400009b, 1, 1, 1,
        (5 << 24) | (8 << 19) | 54, 0x00100082, 0, 0x00004001, bits,
        (7 << 24) | (8 << 19), 0x00100082, 0, 0x00100ff6, 0, 0x00004001, 0x4000_0000,
        0x0100003e,
    ];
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

#[test]
fn exact_signed_zero_denormal_inf_nan_immediates_stay_bit_exact_end_to_end() {
    let mut joined_bits = vec![];
    for bits in SPECIAL {
        let p = iridia_dxbc::lift(&container(bits)).unwrap();
        // Receipt: the discharged exact move holds the raw source bits.
        let moves = p.precision.exact_moves();
        assert_eq!(moves.len(), 1);
        let lanes: Vec<u32> = moves[0].assignments.iter().flat_map(|a| a.lanes.iter().map(|l| l.bits)).collect();
        assert_eq!(lanes, [bits], "{bits:#x}");
        // Producer: the stored value is the u32 literal, never an f32 literal.
        let f = &p.module.entry_points[0].function;
        assert!(f.expressions.iter().any(|(_, e)| matches!(e, iridia_naga::Expression::Literal(iridia_naga::Literal::U32(v)) if *v == bits)));
        p.precision.validate(&p.module, p.provenance.source_hash.as_deref()).unwrap();
        // Carrier + import: the same bits reach the precise add operand in the imported module.
        let a = prepare_spirv(&p, &Default::default()).unwrap();
        let uses = a.exact_joined();
        assert_eq!(uses.len(), 1, "{bits:#x}");
        assert_eq!(uses[0].bits, bits);
        // SPIR-V: an OpConstant (43) of the u32 type carries the exact word.
        let w = a.words();
        let mut found = false;
        let mut at = 5;
        while at < w.len() {
            let (count, op) = ((w[at] >> 16) as usize, w[at] & 0xffff);
            if op == 43 && count == 4 && w[at + 3] == bits {
                found = true;
            }
            at += count;
        }
        assert!(found, "{bits:#x}");
        // Consumer: HLSL writes the raw unsigned literal and reinterprets it with asfloat.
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
        naga::back::hlsl::Writer::new(&mut text, &options, &Default::default()).write(m, &info, None).unwrap();
        assert!(text.contains(&format!("{bits}u")), "{bits:#x}\n{text}");
        assert!(text.contains("asfloat("));
        if bits == 0x8000_0000 {
            if let Some(dir) = std::env::var_os("D2R_IRIDIA_HLSL_DUMP") { let _ = std::fs::write(std::path::Path::new(&dir).join("exact849c-negzero.hlsl"), &text); }
        }
        joined_bits.push(uses[0].bits);
    }
    // +0 and -0 (and every other pattern) stay distinct.
    let mut unique = joined_bits.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), SPECIAL.len());
}

#[test]
fn exact_raw_copy_reference_is_bitwise() {
    // Reference: a data-movement copy of the 32-bit word. Rust f32 round-trips every pattern
    // through from_bits/to_bits, including -0, denormals and NaN payloads, with no flush.
    for bits in SPECIAL {
        assert_eq!(f32::from_bits(bits).to_bits(), bits);
    }
    assert_ne!(0.0f32.to_bits(), (-0.0f32).to_bits());
    assert!(f32::from_bits(1).is_subnormal());
}

#[test]
fn other_exact_move_refusals_are_unchanged() {
    let refuse = |w: Vec<u32>| -> &'static str {
        let mut v: Vec<u32> = vec![0x50050, 0, 0x0100086a, 0x02000068, 1, 0x0400009b, 1, 1, 1];
        v.extend(w);
        v.push(0x0100003e);
        v[1] = v.len() as u32;
        let bytes: Vec<u8> = v.iter().flat_map(|w| w.to_le_bytes()).collect();
        let mut c = Vec::new();
        let chunks = [
            (*b"ISGN", vec![0u8, 0, 0, 0, 8, 0, 0, 0]),
            (*b"OSGN", vec![0, 0, 0, 0, 8, 0, 0, 0]),
            (*b"SHEX", bytes),
        ];
        c.extend(b"DXBC");
        c.extend([0; 16]);
        let len = 44 + chunks.iter().map(|(_, b)| 8 + b.len()).sum::<usize>();
        for x in [1, len as u32, 3] {
            c.extend(x.to_le_bytes())
        }
        let mut off = 44u32;
        for (_, d) in &chunks {
            c.extend(off.to_le_bytes());
            off += 8 + d.len() as u32;
        }
        for (tag, d) in chunks {
            c.extend(tag);
            c.extend((d.len() as u32).to_le_bytes());
            c.extend(d)
        }
        match iridia_dxbc::precision_inventory(&c).unwrap() {
            Ok(_) => "admitted",
            Err(d) => d.reason,
        }
    };
    // mov_sat [precise(w)] r0.w, l(-0): saturate is still not a raw copy.
    assert_eq!(
        refuse(vec![(5 << 24) | (8 << 19) | (1 << 13) | 54, 0x00100082, 0, 0x00004001, 0x8000_0000]),
        "ExactMoveModifierUnsupported"
    );
    // mov [precise(w)] r0.w, -l(...) style source modifier is not a raw copy either.
    assert_eq!(
        refuse(vec![(6 << 24) | (8 << 19) | 54, 0x00100082, 0, 0x80004001, 0x41, 0]),
        "ExactMoveModifierUnsupported"
    );
}
