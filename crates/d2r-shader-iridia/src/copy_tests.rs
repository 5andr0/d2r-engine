//! Precise temp-to-temp `mov` as the existing bit-exact register copy.
//!
//! Source evidence: Microsoft Learn "mov (sm4 - asm)": "The absence of modifiers just moves data
//! without altering bits." D3D11.3 Functional Specification 3.1.3.2: the denorm-flush exception
//! covers "executing mov instruction ... must not alter data at all (so a denorm remains
//! denorm)". CPU tests of the actual lifted IR and emitted SPIR-V words only.
use crate::precision_carrier::prepare_spirv;
use iridia::precision::ProducerRole;
use iridia_naga as ir;

const MOV: u32 = 54;
const ADD: u32 = 0;
fn op(opcode: u32, len: u32, precise: u32, saturate: bool) -> u32 {
    opcode | (u32::from(saturate) << 13) | (precise << 19) | (len << 24)
}
const R1_Y: u32 = 0x0010_0022;
const R1_XY: u32 = 0x0010_0032;
const R0_Y_SCALAR: u32 = 0x0010_000a | (1 << 4);
const R0_YYYY: u32 = 0x0010_0556;
const R0_X: u32 = 0x0010_0012;
const R1_YYYY: u32 = 0x0010_0556;
const IMM4: u32 = 0x0000_4002;

fn container(body: &[u32], flags: bool) -> Vec<u8> {
    let mut w: Vec<u32> = vec![0x50050, 0];
    if flags {
        w.push(0x0100086a);
    }
    w.extend([0x02000068, 2, 0x0400009b, 1, 1, 1]);
    // mov r0.xyzw, l(-0.0, -denormal, NaN payload, 1.0): ordinary producer with special bits.
    w.extend([0x08000036, 0x0010_00f2, 0, IMM4, 0x8000_0000, 0x8000_0001, 0x7f80_0001, 0x3f80_0000]);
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
/// The original VS shape: mov [precise(y)] r1.y, r0.y ; add [precise(x)] r0.x, r1.yyyy, r1.yyyy
fn vs_body() -> Vec<u32> {
    vec![
        op(MOV, 5, 2, false), R1_Y, 1, R0_Y_SCALAR, 0,
        op(ADD, 7, 1, false), R0_X, 0, R1_YYYY, 1, R1_YYYY, 1,
    ]
}
fn refusal(body: &[u32], flags: bool) -> &'static str {
    match iridia_dxbc::precision_inventory(&container(body, flags)).unwrap() {
        Ok(_) => "admitted",
        Err(d) => d.reason,
    }
}

#[test]
fn copy_temp_copy_binds_the_existing_bit_exact_register_copy() {
    let p = iridia_dxbc::lift(&container(&vs_body(), true)).unwrap();
    let copies: Vec<_> = p.precision.bindings().iter().filter(|b| b.role == ProducerRole::RegisterCopy).collect();
    assert_eq!(copies.len(), 1);
    let b = copies[0];
    assert!(!b.controlled);
    assert_eq!(b.control(), None);
    assert_eq!(b.original_lanes, [1]);
    assert_eq!(b.input_widths[0].get(), 4);
    let f = &p.module.entry_points[0].function;
    // The producer is one lane of the u32 r0 load; nothing float touches it.
    let ir::Expression::AccessIndex { base, index: 1 } = f.expressions[b.producer.expression] else { panic!() };
    assert!(matches!(f.expressions[base], ir::Expression::Load { .. }));
    assert!(f.expression_controls.get(&b.producer.expression).is_none());
    p.precision.validate(&p.module, p.provenance.source_hash.as_deref()).unwrap();
    // A copy from the wrong register or lane is refused by the receipt.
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
    let mut m = p.module.clone();
    m.entry_points[0].function.expressions[b.producer.expression] = ir::Expression::AccessIndex { base, index: 2 };
    assert!(reseal(&m).is_err());
}

#[test]
fn copy_refuses_what_is_not_a_raw_temp_copy() {
    assert_eq!(refusal(&vs_body(), true), "admitted");
    // A partially precise copy is still a raw copy of every written lane.
    assert_eq!(refusal(&[op(MOV, 5, 2, false), R1_XY, 1, R0_YYYY, 0], true), "admitted");
    // _sat, -src, |src| and minimum precision interpret the data as float: refused.
    assert_eq!(refusal(&[op(MOV, 5, 2, true), R1_Y, 1, R0_Y_SCALAR, 0], true), "ExactMoveModifierUnsupported");
    for ext in [0x41u32, 0x81] {
        assert_eq!(refusal(&[op(MOV, 6, 2, false), R1_Y, 1, R0_YYYY | 0x8000_0000, ext, 0], true), "ExactMoveModifierUnsupported");
    }
    assert_eq!(
        refusal(&[op(MOV, 6, 2, false), R1_Y, 1, R0_YYYY | 0x8000_0000, 0x4001, 0], true),
        "ExactMoveMinimumPrecisionUnsupported"
    );
    assert_eq!(refusal(&vs_body(), false), "PreciseWithoutRefactoringAllowed");
}

#[test]
fn copy_carrier_checks_the_emitted_extract_and_bits_survive() {
    let p = iridia_dxbc::lift(&container(&vs_body(), true)).unwrap();
    let c = prepare_spirv(&p, &Default::default()).unwrap();
    let rows: Vec<_> = c.bit_exact().iter().filter(|j| j.opcode == 81).collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].width, 1);
    c.validate_payload(c.words()).unwrap();
    // The copied lane (r0.y = 0x80000001, a negative denormal) is never interpreted as float
    // between the u32 load and the u32 store: the emitted extract reads the u32 vector directly.
    let w = c.words();
    let mut at = 5;
    let mut extract = None;
    while at < w.len() {
        let n = (w[at] >> 16) as usize;
        if w[at] & 0xffff == 81 && w[at + 2] == rows[0].result_id {
            extract = Some(at);
        }
        at += n;
    }
    let at = extract.unwrap();
    assert_eq!(w[at + 3], rows[0].input_ids[0]);
    assert_eq!(w[at + 4], 1);
    let mut words = w.to_vec();
    words[at + 4] = 2;
    assert!(crate::bit_carrier::join(c.receipt(), c.emitted_for_bit_test(), &words).is_err());
}
