//! The original Diablo fire-mesh vertex shader (vfx_DiabloFire_Skill3 layer 1, vs_popcorn_uber_mesh_v
//! VERTEX_DISPLACEMENT, DXBC 970e7dc3...) through the raw_loads admission and the SPIR-V carrier (CPU).
//! Its precise instruction set equals the wrist-mesh VS (3059305c) except the scalar raw load source (r0.w, not r3.x),
//! the precise iadd that produces it, and the final output register.
use crate::precision_carrier::prepare_spirv;
use iridia::precision::ProducerRole;
use iridia_naga::{Expression as E, Handle};

const DIABFIRE: &str = "970e7dc3e4708cc9fc87688bbbe72e67c4c15f40bdd0bce69b83e240ce0f4f4e";

fn original() -> iridia::Program {
    use sha2::Digest;
    let bytes = std::fs::read(std::env::var_os("D2R_DIABFIRE_VS").expect("D2R_DIABFIRE_VS")).unwrap();
    assert_eq!(format!("{:x}", sha2::Sha256::digest(&bytes)), DIABFIRE);
    iridia_dxbc::lift(&bytes).unwrap()
}

/// Evaluates only the checked uint raw-read graph (both select arms are visited).
fn eval(f: &iridia_naga::Function, h: Handle<E>, address: Handle<E>, offset: u32, words: &[u32]) -> Vec<u32> {
    if h == address { return vec![offset]; }
    let scalar = |h| eval(f, h, address, offset, words)[0];
    match &f.expressions[h] {
        E::Literal(iridia_naga::Literal::U32(x)) => vec![*x],
        E::Compose { components, .. } => components.iter().flat_map(|h| eval(f, *h, address, offset, words)).collect(),
        E::ArrayLength(_) => vec![words.len() as u32],
        E::Binary { op, left, right } => vec![match op {
            iridia_naga::BinaryOperator::Add => scalar(*left).wrapping_add(scalar(*right)),
            iridia_naga::BinaryOperator::ShiftRight => scalar(*left) >> scalar(*right),
            iridia_naga::BinaryOperator::Less => (scalar(*left) < scalar(*right)) as u32,
            _ => panic!("nonraw operation"),
        }],
        E::Select { condition, accept, reject } => {
            let a = eval(f, *accept, address, offset, words);
            let b = eval(f, *reject, address, offset, words);
            if scalar(*condition) != 0 { a } else { b }
        }
        E::Load { pointer } => {
            let E::Access { index, .. } = f.expressions[*pointer] else { panic!("not raw pointer") };
            vec![*words.get(scalar(index) as usize).expect("unsafe guarded load")]
        }
        _ => panic!("nonraw expression {h:?}"),
    }
}

#[test]
#[ignore = "requires D2R_DIABFIRE_VS (original vs_popcorn_uber_mesh_v DXBC 970e7dc3, private)"]
fn diabfire_vs_raw_loads_match_ld_raw_semantics_and_carry() {
    let p = original();
    p.validate().unwrap();
    let loads = p.precision.bindings().iter().filter(|b| b.role == ProducerRole::RawLoad582).collect::<Vec<_>>();
    assert_eq!(loads.iter().map(|b| (b.source_word, b.width.get())).collect::<Vec<_>>(), [(126, 4), (201, 1), (247, 4), (326, 4), (402, 4), (411, 4)]);
    assert!(loads.iter().all(|b| b.kind == iridia::build::Kind::U && !b.controlled));
    // ld_raw (SM5): dest lane k reads uint word (byte_offset >> 2) + swizzle[k] of t4; out of bounds reads 0.
    // Vector loads use .xyzw; the scalar load at word 201 is `ld_raw r0.w, r0.w, t4.x` (one lane, component 0).
    let words = (0..128u32).map(|i| i.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995).collect::<Vec<_>>();
    let f = &p.module.entry_points[0].function;
    for b in &loads {
        let lanes = b.width.get() as u64;
        for offset in [0u32, 4, 156, 496, 500, 504, 508, 512, 0xffff_fffc] {
            let actual = eval(f, b.producer.expression, b.operands[0].expression, offset, &words);
            let expected = (0..lanes).map(|lane| words.get((offset as u64 / 4 + lane) as usize).copied().unwrap_or(0)).collect::<Vec<_>>();
            assert_eq!(actual, expected, "word {} offset {offset}", b.source_word);
        }
    }
    let c = prepare_spirv(&p, &Default::default()).unwrap();
    assert_eq!(c.raw_loads().iter().map(|j| (j.source_word, j.component_ids.len())).collect::<Vec<_>>(), [(126, 4), (201, 1), (247, 4), (326, 4), (402, 4), (411, 4)]);
    c.validate_payload(c.words()).unwrap();
    crate::shader_payload::ShaderPayload::controlled(&c).expect("payload identity");
}

#[test]
#[ignore = "requires D2R_DIABFIRE_VS (original vs_popcorn_uber_mesh_v DXBC 970e7dc3, private)"]
fn diabfire_raw_admission_is_structural() {
    let p = original();
    let records = p.precision.records();
    let load = |w: usize| records.iter().find(|r| r.word == w).unwrap().clone();
    for w in [126, 201, 247, 326, 402, 411] {
        iridia::precision::raw_load_source582(&load(w)).unwrap();
        // The scalar `.w <- t4.x` form is recognised by its form, not by source and word
        assert_eq!(iridia::precision::raw_scalar582(&load(w)), w == 201);
    }
    // The same instruction bytes under another source or at another word are the same form.
    for (w, sha, word) in [(201, "sha256:3059305c2a61eadc88c7e2c1a285f683afd8db582cc10a09da2e9dc10db52d84", 201), (201, "sha256:970e7dc3e4708cc9fc87688bbbe72e67c4c15f40bdd0bce69b83e240ce0f4f4e", 195), (126, "sha256:2babfc57080b5033e58490aef43f90eb1952207599a55b2353b864f07b237cc0", 126)] {
        let mut r = load(w); r.source_sha = sha.into(); r.word = word; r.instruction.word = word;
        iridia::precision::raw_load_source582(&r).unwrap_or_else(|e| panic!("{w} as {sha} @{word}: {e}"));
    }
    // A record whose tokens no longer match its decoded instruction refuses.
    let mut r = load(126); r.words[8] = 5;
    assert!(iridia::precision::raw_load_source582(&r).is_err());
}
