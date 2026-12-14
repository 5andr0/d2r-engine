use super::*;
use std::{fs, path::PathBuf};
fn root() -> PathBuf {
    std::env::var_os("D2R_TERRAIN_WITNESS_ROOT")
        .expect("private original evidence root")
        .into()
}
fn sources() -> Sources {
    Sources::load(|p| {
        Ok(fs::read(
            root()
                .join("artifacts/synchronous-water/native08/source")
                .join(p),
        )?)
    })
    .unwrap()
}
#[test]
fn missing_originals_never_select_a_native_fallback() {
    assert!(Sources::load(|_| Ok(vec![])).is_err());
}
#[test]
#[ignore = "actual original resources and canonical source evidence required"]
fn complete_original_prefix_same_program_and_no_stage_relabelling() {
    let s = sources();
    let p = prepare_prefix(&s).unwrap();
    let q = prepare_prefix(&s).unwrap();
    assert_eq!(p.spirv, q.spirv);
    assert_eq!(p.canonical.wgsl, q.canonical.wgsl);
    assert_eq!(p.canonical.graph.nodes.len(), 402);
    assert!(p.lifts.iter().all(|r| r.validated));
    assert!(p.lifts[1..].iter().all(|r| r.module_entry_points == 0));
    let old = root().join("artifacts/rust-migration192/shader/terrain-scene40/probe01");
    assert_eq!(p.spirv, fs::read(old.join("vertex.spv")).unwrap());
    assert_eq!(
        p.canonical.wgsl,
        fs::read_to_string(old.join("vertex.wgsl")).unwrap()
    );
    let old: Value =
        serde_json::from_slice(&fs::read(old.join("vertex-program.json")).unwrap()).unwrap();
    let new = serde_json::to_value(&p.canonical).unwrap();
    assert_eq!(old, new);
    assert!(
        !p.general_tessellation_supported
            && !p.native_compiler_called
            && !p.native_compiler_fallback_available
    );
    validate_prefix(&s, &p).unwrap();
}
#[test]
#[ignore = "original sources/source reconstruction required"]
fn rehashed_wgsl_graph_type_and_metadata_mutants_reject() {
    let s = sources();
    for change in 0..6 {
        let mut p = prepare_prefix(&s).unwrap();
        match change {
            0 => {
                p.canonical
                    .wgsl
                    .push_str("\n// valid but noncanonical mutant\n");
                p.canonical.wgsl_sha256 = sha256(p.canonical.wgsl.as_bytes());
            }
            1 => {
                let op = &mut p.canonical.graph.nodes[0].op;
                *op = if *op == terrain::Op::Multiply {
                    terrain::Op::Add
                } else {
                    terrain::Op::Multiply
                };
            }
            2 => p.lifts[1].original.dxbc_sha256 = "0".repeat(64),
            3 => p.automatic_native_domain_producer = true,
            4 => p.canonical.layout.resources[0].minimum_binding_size = Some(68),
            _ => {
                p.spirv[20] ^= 1;
                p.canonical.spirv_sha256 = sha256(&p.spirv);
            }
        }
        assert!(validate_prefix(&s, &p).is_err(), "mutant{change}");
    }
}
#[test]
#[ignore = "original resource/permutation guards required"]
fn corrupt_each_stage_resource_and_instruction_domain_rejects() {
    let r = root().join("artifacts/synchronous-water/native08/source");
    for stage in Stage::ALL {
        let path = terrain::profile(stage).path;
        for at in [0usize, 236, 300] {
            assert!(
                Sources::load(|p| {
                    let mut b = fs::read(r.join(p))?;
                    if p == path {
                        b[at] ^= 1;
                    }
                    Ok(b)
                })
                .is_err()
            );
        }
    }
}
