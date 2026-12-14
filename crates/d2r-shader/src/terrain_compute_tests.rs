use super::*;
use std::{fs, path::PathBuf};
fn sources() -> TerrainSources {
    let root = PathBuf::from(
        std::env::var_os("D2R_TERRAIN_SOURCE").expect("explicit original source root"),
    );
    TerrainSources::load(|p| Ok(fs::read(root.join(p))?)).unwrap()
}
fn fixture() -> (TerrainSources, Arc<[u8]>, Arc<[u8]>) {
    let s = sources();
    let read =
        |k: &str| fs::read(std::env::var_os(k).unwrap_or_else(|| panic!("explicit {k}"))).unwrap();
    (
        s,
        Arc::from(read("D2R_TERRAIN_PACKET")),
        Arc::from(read("D2R_TERRAIN_HOST")),
    )
}
fn encode(mut header: Vec<u32>, v: &[Instruction]) -> Vec<u8> {
    for i in v {
        i.emit(&mut header)
    }
    header.into_iter().flat_map(u32::to_le_bytes).collect()
}

#[test]
fn diagnostic_abi_is_separate_and_explicit() {
    let a = Abi::exact();
    assert_eq!(
        (a.output_group, a.output_binding, a.output_view_bytes),
        (2, 4, 252)
    );
    assert_eq!(a.workgroup, [1, 1, 1]);
    assert_eq!(a.dispatch_groups_per_case, [3, 1, 1]);
    assert_eq!(a.output_record_bytes, 84);
    assert_eq!(a.output_words_per_dispatch, 63);
    assert_eq!((a.domains_bytes, a.draw_bytes), (144, 32));
    assert_eq!(a.native_cb_views, [(0, 0, 1536), (0, 3, 1536)]);
    assert!(a.output_must_not_alias_inputs && a.no_shader_bounds_guard);
    assert!(!a.native_domain_or_cycle_authority);
    assert_ne!(PROFILE, terrain::PROFILE);
    assert_ne!(REVISION, terrain::REVISION);
}
#[test]
fn literal_operand_roles_never_become_interface_id_uses() {
    assert_eq!(uses(&Instruction::new(43, vec![5, 99, 28])).unwrap(), [5]);
    assert_eq!(uses(&Instruction::new(71, vec![99, 11, 28])).unwrap(), [99]);
    assert_eq!(
        uses(&Instruction::new(12, vec![5, 99, 1, 50, 7, 8, 9])).unwrap(),
        [5, 1, 7, 8, 9]
    );
    assert_eq!(uses(&Instruction::new(23, vec![99, 5, 28])).unwrap(), [5]);
    assert_eq!(uses(&Instruction::new(32, vec![99, 28, 5])).unwrap(), [5]);
    assert!(uses(&Instruction::new(999, vec![])).is_err());
}
#[test]
fn entry_name_is_bounded_and_main_is_not_guessed() {
    assert!(entry_name_end(&[]).is_err());
    assert!(entry_name_end(&[0, 1, 0x61616161, 0x61616161]).is_err());
    let mut a = vec![0, 1];
    a.extend(string("main"));
    a.extend([20, 30]);
    assert_eq!(entry_name_end(&a).unwrap(), 4);
    a[2] = 0x6e69616f;
    assert!(entry_name_end(&a).is_err());
}
#[test]
#[ignore = "requires authenticated original four terrain sources"]
fn actual_compute_whole_instruction_projection_and_naga_interface() {
    let s = sources();
    let (v, original) = terrain::compose(&s).unwrap();
    let (a, bytes) = compose(&s).unwrap();
    validate(&s, &a, &bytes).unwrap();
    assert_eq!(a.source_vertex_spirv_sha256, sha256(&original));
    assert_eq!(a.delta.unchanged_source_numeric_nodes, 402);
    assert_eq!(a.delta.unchanged_original_external_loads, 426);
    assert_eq!(a.delta.original_output_composites_retained, 6);
    assert_eq!(a.delta.output_original_scalar_ids.len(), 21);
    assert!(
        !a.original_stages_relabelled && !a.shader_or_world_ready && !a.gpu_numerical_parity_proved
    );
    let (mut header, old) = parse(&original).unwrap();
    let (newheader, new) = parse(&bytes).unwrap();
    let mut reproduced = vec![];
    let replacements: BTreeMap<_, _> = a
        .delta
        .replacements
        .iter()
        .map(|r| (r.source_instruction, r))
        .collect();
    let insertions: BTreeMap<_, _> = a
        .delta
        .insertions
        .iter()
        .map(|r| (r.before_source_instruction, r))
        .collect();
    for (index, i) in old.iter().enumerate() {
        if let Some(x) = insertions.get(&index) {
            reproduced.extend(
                x.instructions
                    .iter()
                    .map(|v| Instruction::new(v.opcode, v.operands.clone())),
            );
        }
        if let Some(r) = replacements.get(&index) {
            assert_eq!(r.old, EncodedInstruction::from(i));
            reproduced.extend(
                r.new
                    .iter()
                    .map(|v| Instruction::new(v.opcode, v.operands.clone())),
            );
        } else {
            reproduced.push(i.clone());
        }
    }
    header[3] = newheader[3];
    assert_eq!(encode(header, &reproduced), bytes);
    for p in &v.projection {
        let old = old
            .iter()
            .find(|i| i.op == p.opcode && i.args.get(1) == Some(&p.result_id))
            .unwrap();
        assert_eq!(new.iter().filter(|i| eq(i, old)).count(), 1);
    }
    let introduced = a
        .delta
        .replacements
        .iter()
        .flat_map(|r| r.new.iter())
        .chain(
            a.delta
                .insertions
                .iter()
                .flat_map(|r| r.instructions.iter()),
        );
    for i in introduced {
        assert!(
            !matches!(i.opcode, 12 | 129 | 133 | 249 | 250 | 224 | 225),
            "new math/branch/barrier forbidden"
        );
    }
    assert_eq!(a.layout.entry_points.len(), 1);
    let ep = &a.layout.entry_points[0];
    assert_eq!(ep.stage, "Compute");
    assert_eq!(ep.workgroup_size, Some([1, 1, 1]));
    assert_eq!(ep.inputs.len(), 1);
    assert_eq!(ep.inputs[0].components, 3);
    assert_eq!(ep.inputs[0].scalar, "Uint");
    assert!(ep.outputs.is_empty());
    let namespace: BTreeSet<_> = a
        .layout
        .resources
        .iter()
        .map(|r| (r.group, r.binding))
        .collect();
    assert_eq!(
        namespace,
        BTreeSet::from([(0, 0), (0, 3), (2, 0), (2, 1), (2, 2), (2, 3), (2, 4)])
    );
    assert_eq!(a.entrypoint_used_resources.len(), 7);
    assert!(
        a.entrypoint_used_resources
            .iter()
            .all(|u| u.entrypoint_used)
    );
    let added_ids: BTreeSet<_> = a.delta.added_definition_ids.iter().copied().collect();
    assert_eq!(added_ids.len(), a.delta.added_definition_ids.len());
    assert!(
        added_ids
            .iter()
            .all(|id| *id >= parse(&original).unwrap().0[3] && *id < newheader[3])
    );
    // Input BufferBlock access declaration must remain NonWritable; output is distinct.
    let out = a
        .layout
        .resources
        .iter()
        .find(|r| (r.group, r.binding) == (2, 4))
        .unwrap();
    assert_eq!(out.kind, "storage-buffer-read-write");
    for b in 0..3 {
        assert_eq!(
            a.layout
                .resources
                .iter()
                .find(|r| (r.group, r.binding) == (2, b))
                .unwrap()
                .kind,
            "storage-buffer-readonly"
        );
    }
}

#[test]
#[ignore = "requires authenticated original four terrain sources"]
fn actual_output_transport_is_raw_disjoint_all63_words() {
    let s = sources();
    let (a, b) = compose(&s).unwrap();
    let (_, ins) = parse(&b).unwrap();
    let uint = ins
        .iter()
        .find(|i| i.op == 21 && i.args[1..] == [32, 0])
        .unwrap()
        .args[0];
    let constants: BTreeMap<_, _> = ins
        .iter()
        .filter(|i| i.op == 43 && i.args[0] == uint)
        .map(|i| (i.args[1], i.args[2]))
        .collect();
    let stores: Vec<_> = a
        .delta
        .replacements
        .iter()
        .filter(|r| r.old.opcode == 62)
        .collect();
    assert_eq!(stores.len(), 6);
    let mut all = BTreeMap::new();
    for ordinal in 0..3u32 {
        let mut values = constants.clone();
        values.insert(a.delta.original_generated_scalar_id, ordinal);
        let mut symbols = BTreeMap::new();
        let mut pointers = BTreeMap::new();
        for r in &stores {
            for i in &r.new {
                let x = &i.operands;
                match i.opcode {
                    132 => {
                        values.insert(x[1], values[&x[2]] * values[&x[3]]);
                    }
                    128 => {
                        values.insert(x[1], values[&x[2]] + values[&x[3]]);
                    }
                    124 => {
                        symbols.insert(x[1], x[2]);
                    }
                    65 => {
                        assert_eq!(x[2], a.delta.new_output_variable);
                        assert_eq!(values[&x[3]], 0);
                        pointers.insert(x[1], values[&x[4]]);
                    }
                    62 => {
                        let at = pointers[&x[0]];
                        assert!(at < 63);
                        assert!(all.insert(at, symbols[&x[1]]).is_none());
                    }
                    _ => panic!("unexpected output transport opcode"),
                }
            }
        }
    }
    assert_eq!(all.len(), 63);
    for n in 0..63 {
        assert_eq!(all[&n], a.delta.output_original_scalar_ids[n as usize % 21]);
    }
}

#[test]
#[ignore = "requires original sources and actual owned native08 packet/host"]
fn actual_inputs_keep_same_owner_candidate_order_and_exact_dispatch_domain() {
    let (s, p, h) = fixture();
    let owner = Inputs::seal(&s, p.clone(), h.clone()).unwrap();
    assert!(Arc::ptr_eq(&owner.packet, &p));
    assert_eq!(owner.vertex_bytes().len(), 3388);
    assert_eq!(owner.index_bytes().len(), 2400);
    assert_eq!(owner.bank_bytes().len(), 43008);
    assert_eq!(owner.domain_bytes().len(), 144);
    assert_eq!(
        owner.vertex_bytes().as_ptr(),
        p.as_ptr().wrapping_add(43032)
    );
    assert_eq!(owner.index_bytes().as_ptr(), p.as_ptr().wrapping_add(46420));
    assert_eq!(owner.bank_bytes().as_ptr(), p.as_ptr().wrapping_add(24));
    let coordinates = crate::terrain_compare::coordinates();
    for case in 0..4 {
        let words: Vec<_> = owner
            .draw_bytes(case)
            .unwrap()
            .chunks_exact(4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
            .collect();
        assert_eq!(words, [0, 0, 0, 0, 9 * case as u32, 0, 121, 3]);
        owner
            .validate_dispatch(case, [3, 1, 1], [1, 1, 1], 252)
            .unwrap();
        for ordinal in 0..3 {
            let c = owner.candidate(case as u32, ordinal).unwrap();
            assert_eq!(c.cpu_coordinate_index, ordinal * 4 + case as u32);
            assert_eq!(
                c.raw_xyz_bits,
                coordinates[c.cpu_coordinate_index as usize]
            );
        }
        for groups in [[0, 1, 1], [1, 1, 1], [4, 1, 1], [3, 2, 1], [3, 1, 2]] {
            assert!(
                owner
                    .validate_dispatch(case, groups, [1, 1, 1], 252)
                    .is_err()
            );
        }
        for size in [0, 4, 248, 251, 256, 1024] {
            assert!(
                owner
                    .validate_dispatch(case, [3, 1, 1], [1, 1, 1], size)
                    .is_err()
            );
        }
        assert!(
            owner
                .validate_dispatch(case, [3, 1, 1], [2, 1, 1], 252)
                .is_err()
        );
    }
    assert!(owner.candidate(4, 0).is_err());
    assert!(owner.candidate(0, 3).is_err());
    assert!(owner.draw_bytes(4).is_err());
    assert!(
        owner
            .validate_dispatch(4, [3, 1, 1], [1, 1, 1], 252)
            .is_err()
    );
    let mut changed = h.to_vec();
    changed[0] ^= 1;
    assert!(Inputs::seal(&s, p, Arc::from(changed)).is_err());
}

#[test]
#[ignore = "requires authenticated original four terrain sources"]
fn actual_source_canonical_module_text_abi_report_key_tamper_reject() {
    let s = sources();
    let (a, b) = compose(&s).unwrap();
    let mut changed = a.clone();
    changed
        .wgsl
        .push_str("\n// still valid WGSL, not canonical text\n");
    changed.wgsl_sha256 = sha256(changed.wgsl.as_bytes());
    assert!(validate(&s, &changed, &b).is_err());
    let mut changed = a.clone();
    assert!(changed.wgsl.contains("bitcast<u32>("));
    changed.wgsl = changed.wgsl.replacen("bitcast<u32>(", "bitcast<u32>(-", 1);
    changed.wgsl_sha256 = sha256(changed.wgsl.as_bytes());
    let module = naga::front::wgsl::parse_str(&changed.wgsl).unwrap();
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .unwrap();
    assert!(validate(&s, &changed, &b).is_err());
    for n in 0..6 {
        let mut changed = a.clone();
        match n {
            0 => changed.static_key.push('0'),
            1 => changed.abi.workgroup = [2, 1, 1],
            2 => changed.abi.output_view_bytes = 256,
            3 => changed.delta.output_original_scalar_ids.swap(0, 1),
            4 => changed.source_vertex_spirv_sha256 = "00".repeat(32),
            _ => changed.layout.resources[0].minimum_binding_size = Some(4),
        }
        assert!(validate(&s, &changed, &b).is_err());
    }
    let (h, mut ins) = parse(&b).unwrap();
    ins.iter_mut().find(|i| i.op == 133).unwrap().op = 129;
    let altered = encode(h, &ins);
    let emitted = compiler::emit_final_spirv(&altered).unwrap();
    let mut changed = a.clone();
    changed.compute_spirv_sha256 = sha256(&altered);
    changed.wgsl = emitted.wgsl;
    changed.wgsl_sha256 = sha256(changed.wgsl.as_bytes());
    changed.static_key = sha256(
        &serde_json::to_vec(&(
            PROFILE,
            REVISION,
            crate::NAGA_VERSION,
            s.identities(),
            &changed.source_vertex_spirv_sha256,
            &changed.compute_spirv_sha256,
            &changed.abi,
        ))
        .unwrap(),
    );
    assert!(validate(&s, &changed, &altered).is_err());
}

#[test]
#[ignore = "requires authenticated original four terrain sources"]
fn actual_interface_alias_collision_and_unknown_forms_fail_closed() {
    let s = sources();
    let (p, b) = terrain::compose(&s).unwrap();
    let (h, old) = parse(&b).unwrap();
    let input = old
        .iter()
        .find(|i| i.op == 71 && i.args.len() == 3 && i.args[1..] == [11, 42])
        .unwrap()
        .args[0];
    let output = old.iter().find(|i| i.op == 59 && i.args[2] == 3).unwrap();
    let outputvar = output.args[1];
    let outputptr = output.args[0];
    let mut cases = vec![];
    let mut v = old.clone();
    let n = v.iter().position(|i| i.op == 253).unwrap();
    v.insert(n, Instruction::new(83, vec![outputptr, h[3], outputvar]));
    cases.push(v);
    let mut v = old.clone();
    v.iter_mut()
        .find(|i| {
            i.op == 71
                && i.args.len() == 3
                && i.args[1..] == [33, 3]
                && old
                    .iter()
                    .any(|d| d.op == 71 && d.args == [i.args[0], 34, 2])
        })
        .unwrap()
        .args[2] = 4;
    cases.push(v);
    let mut v = old.clone();
    let n = v.iter().position(|i| i.op == 253).unwrap();
    v.insert(n, Instruction::new(249, vec![1]));
    cases.push(v);
    let mut v = old.clone();
    v.iter_mut()
        .find(|i| i.op == 61 && i.args[2] == input)
        .unwrap()
        .args
        .truncate(2);
    cases.push(v);
    for v in cases {
        let mut header = h.clone();
        header[3] += 1;
        let altered = encode(header, &v);
        let mut source = p.clone();
        source.spirv_sha256 = sha256(&altered);
        assert!(
            std::panic::catch_unwind(|| wrap(&source, &altered))
                .unwrap()
                .is_err()
        );
    }
}
