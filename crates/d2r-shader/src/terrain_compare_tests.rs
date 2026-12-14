use crate::{
    lower::{Instruction, parse},
    terrain,
    terrain_compare::*,
};
use std::{fs, path::PathBuf, sync::Arc};

#[test]
fn hypothesis_enumeration_is_fixed_exhaustive_and_not_oracle_selected() {
    let c = coordinates();
    assert_eq!(c.len(), 12);
    assert_eq!(
        c.iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        12
    );
    for (i, d) in c.iter().enumerate() {
        assert_eq!(d.iter().filter(|x| **x == 1f32.to_bits()).count(), 1);
        assert_eq!(d[i / 4], 1f32.to_bits());
        assert!(d.iter().all(|x| matches!(*x, 0 | 0x80000000 | 0x3f800000)));
    }
    assert_eq!(
        PERMUTATIONS
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        6
    );
    for p in PERMUTATIONS {
        let mut s = p;
        s.sort();
        assert_eq!(s, [0, 1, 2]);
    }
}
#[test]
fn malformed_modules_are_diagnostics_not_panics() {
    for n in 0..512 {
        assert!(matches!(
            std::panic::catch_unwind(|| Module::read(&vec![0; n])),
            Ok(Err(_))
        ));
    }
    for op in [5, 11, 12, 15, 30, 33, 65, 71, 72, 80] {
        for n in 0..5 {
            let mut w = vec![0x07230203u32, 0x10000, 0, 10, 0];
            Instruction::new(op, vec![0; n]).emit(&mut w);
            let b: Vec<_> = w.into_iter().flat_map(u32::to_le_bytes).collect();
            assert!(
                matches!(std::panic::catch_unwind(|| Module::read(&b)), Ok(Err(_))),
                "op{op} n{n}"
            );
        }
    }
}
// Unit-test access is deliberately private; arbitrary modules have no public admission.
use crate::terrain_compare::{Memory, Module};
fn sources() -> terrain::TerrainSources {
    let root =
        PathBuf::from(std::env::var_os("D2R_TERRAIN_SOURCE").expect("explicit source root"));
    terrain::TerrainSources::load(|p| Ok(fs::read(root.join(p))?)).unwrap()
}
fn fixture() -> (
    terrain::TerrainSources,
    Arc<[u8]>,
    Arc<[u8]>,
    Vec<u8>,
    Vec<u8>,
) {
    let s = sources();
    let (_, b) = terrain::compose(&s).unwrap();
    let read = |name: &str| {
        fs::read(std::env::var_os(name).unwrap_or_else(|| panic!("explicit {name}"))).unwrap()
    };
    (
        s,
        Arc::from(read("D2R_TERRAIN_PACKET")),
        Arc::from(read("D2R_TERRAIN_HOST")),
        read("D2R_TERRAIN_ORACLE"),
        b,
    )
}
fn changed(b: &[u8], mut f: impl FnMut(&mut Vec<Instruction>)) -> Vec<u8> {
    let (mut w, mut i) = parse(b).unwrap();
    f(&mut i);
    for x in i {
        x.emit(&mut w)
    }
    w.into_iter().flat_map(u32::to_le_bytes).collect()
}

#[test]
#[ignore = "requires authenticated four original sources,packet/host and corrected native28 oracle"]
fn actual_emitted_module_graph_and_all_fixed_hypotheses_execute() {
    let (s, p, h, o, b) = fixture();
    let d = Diagnostic::seal(&s, p, h, &o, &b).unwrap();
    let r = d.evaluate_candidates().unwrap();
    assert_eq!(r.evaluations.len(), 12);
    assert_eq!(r.hypotheses.len(), 384);
    assert_eq!(
        r.hypotheses
            .iter()
            .filter(|h| h.baseline_positive_zero)
            .count(),
        6
    );
    for e in &r.evaluations {
        assert_eq!(e.all_nodes.len(), 402);
        assert_eq!(e.output_bits.len(), 21);
        assert!(e.instruction_and_graph_all_bits_equal);
    }
    for h in &r.hypotheses {
        assert_eq!(h.components.len(), 63);
        assert_eq!(
            h.exact_word_differences,
            h.components
                .iter()
                .filter(|c| c.oracle_bits != c.translated_bits)
                .count()
        );
    }
    assert_eq!(r.native_oracle_words.len(), 63);
    assert!(!r.native_domain_or_cycle_resolved);
    assert!(!r.native_numerical_parity_proved);
    assert!(!r.gpu_executed);
}
#[test]
#[ignore = "requires original Terrain sources and native28 fixture"]
fn actual_source_input_oracle_and_valid_wrong_module_guards() {
    let (s, p, h, o, b) = fixture();
    let mut wrong_o = o.clone();
    wrong_o[0] ^= 1;
    assert!(Diagnostic::seal(&s, p.clone(), h.clone(), &wrong_o, &b).is_err());
    assert!(Diagnostic::seal(&s, p.clone(), Arc::from(vec![0; h.len()]), &o, &b).is_err());
    let cases = [
        changed(&b, |i| {
            i.iter_mut().find(|x| x.op == 133).unwrap().op = 129;
        }),
        changed(&b, |i| {
            let x = i
                .iter_mut()
                .find(|x| x.op == 12 && x.args[3] == 29)
                .unwrap();
            x.args[3] = 50;
        }),
        changed(&b, |i| {
            i.iter_mut().find(|x| x.op == 65).unwrap().args[3] = u32::MAX;
        }),
        changed(&b, |i| {
            i.insert(i.len() - 2, Instruction::new(249, vec![1]));
        }),
    ];
    for mutated in cases {
        assert!(Diagnostic::seal(&s, p.clone(), h.clone(), &o, &mutated).is_err());
    }
    let mut wrong = p.to_vec();
    wrong[43032] ^= 1;
    assert!(Diagnostic::seal(&s, Arc::from(wrong), h, &o, &b).is_err());
}
#[test]
#[ignore = "requires original Terrain sources and exact packet"]
fn actual_interpreter_addresses_types_unknown_effects_fail_closed() {
    let (_, p, _, _, b) = fixture();
    let module = Module::read(&b).unwrap();
    let domains: Vec<_> = [[1f32.to_bits(), 0, 0]; 3]
        .into_iter()
        .flatten()
        .flat_map(u32::to_le_bytes)
        .collect();
    let d = terrain::DrawParameters {
        vertex_word_base: 0,
        index_word_base: 0,
        first_index: 0,
        generated_first_vertex: 0,
        domain_word_base: 0,
        source_base_vertex: 0,
        vertex_count: 121,
        generated_vertex_count: 3,
    };
    let mem = Memory {
        vb: &p[43032..46420],
        ib: &p[46420..48820],
        banks: &p[24..43032],
        domains: &domains,
        draw: d.uniform_bytes(),
    };
    assert!(module.execute(&mem, 0).is_ok());
    let mut bad_mem = Memory {
        vb: &[],
        ib: mem.ib,
        banks: mem.banks,
        domains: mem.domains,
        draw: mem.draw,
    };
    assert!(module.execute(&bad_mem, 0).is_err());
    bad_mem.vb = mem.vb;
    bad_mem.draw[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(module.execute(&bad_mem, 0).is_err());
    assert!(
        Module::read(&changed(&b, |i| {
            i.insert(i.len() - 2, Instruction::new(224, vec![1, 1, 1]));
        }))
        .is_err()
    );
    assert!(
        Module::read(&changed(&b, |i| {
            i.iter_mut().find(|x| x.op == 21).unwrap().args[1] = 64;
        }))
        .is_err()
    );
}
#[test]
#[ignore = "requires original Terrain sources and exact packet"]
fn actual_independent_numeric_trace_rejects_executable_math_and_transport_mutants() {
    let (s, p, _, _, b) = fixture();
    let (program, _) = terrain::compose(&s).unwrap();
    let domains: Vec<_> = [[1f32.to_bits(), 0, 0]; 3]
        .into_iter()
        .flatten()
        .flat_map(u32::to_le_bytes)
        .collect();
    let draw = terrain::DrawParameters {
        vertex_word_base: 0,
        index_word_base: 0,
        first_index: 0,
        generated_first_vertex: 0,
        domain_word_base: 0,
        source_base_vertex: 0,
        vertex_count: 121,
        generated_vertex_count: 3,
    };
    let mem = Memory {
        vb: &p[43032..46420],
        ib: &p[46420..48820],
        banks: &p[24..43032],
        domains: &domains,
        draw: draw.uniform_bytes(),
    };
    let cases = [
        changed(&b, |i| {
            i.iter_mut().find(|x| x.op == 133).unwrap().op = 129;
        }),
        changed(&b, |i| {
            let x = i
                .iter_mut()
                .find(|x| x.op == 12 && x.args[3] == 50)
                .unwrap();
            x.args[4] = x.args[6];
        }),
    ];
    for altered in cases {
        let m = Module::read(&altered).unwrap();
        let values = m.execute(&mem, 0).unwrap();
        assert!(super::crosscheck(&program, &m, &values, &mem, [1f32.to_bits(), 0, 0]).is_err());
    }
}
#[test]
fn cpu_ieee_model_classification_and_zero_terms_are_explicit() {
    for bits in [
        0, 0x80000000, 1, 0x80000001, 0x3f800000, 0xbf800000, 0x7f800000, 0xff800000, 0x7fc00001,
        0xffc12345,
    ] {
        let f = f32::from_bits(bits);
        assert_eq!(f.to_bits(), bits);
    }
    let a = f32::from_bits(0x3f800001);
    let b = f32::from_bits(0x3f7ffffe);
    let c = -1f32;
    assert_ne!(a.mul_add(b, c).to_bits(), ((a * b) + c).to_bits());
    assert!((0f32 * f32::INFINITY).is_nan());
    assert_eq!((-0f32 * 1f32).to_bits(), 0x80000000);
    assert_eq!((f32::from_bits(1) + f32::from_bits(1)).to_bits(), 2);
    assert_eq!(0f32.exp2().to_bits(), 1f32.to_bits());
    assert_eq!(f32::NEG_INFINITY.exp2().to_bits(), 0);
    assert!(f32::INFINITY.exp2().is_infinite());
    for (bits, label) in [
        (0, "+zero"),
        (0x80000000, "-zero"),
        (1, "subnormal"),
        (0x7f800000, "+Inf"),
        (0xff800000, "-Inf"),
        (0x7fc00001, "NaN"),
        (0xffc12345, "NaN"),
        (0x3f800000, "finite"),
    ] {
        assert_eq!(super::class(bits), label);
    }
    let nonfinite = super::component(0, 0, 0, 0x7fc00001);
    assert!(nonfinite.signed_delta.is_none());
    assert!(nonfinite.ulp_distance.is_none());
    let signedzero = super::component(0, 0, 0, 0x80000000);
    assert_ne!(signedzero.oracle_bits, signedzero.translated_bits);
    assert_eq!(signedzero.absolute_delta, Some(0.));
}
