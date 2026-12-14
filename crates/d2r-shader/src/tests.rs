use super::*;
use std::collections::BTreeMap;

fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}
fn module(instructions: &[(u16, &[u32])]) -> Vec<u8> {
    let mut words = vec![0x07230203, 0x10000, 0, 1000, 0];
    for (op, args) in instructions {
        lower::Instruction::new(*op, args.to_vec()).emit(&mut words);
    }
    bytes(&words)
}
fn options() -> ConversionOptions {
    ConversionOptions {
        r32_uint_bindings: vec![BufferBinding {
            group: 0,
            binding: 36,
            original_register: "vs:t4".into(),
            format: "R32_UINT".into(),
        }],
        draw_base_instance: Some(draw::DrawBaseInstanceBinding {
            group: 0,
            binding: 127,
        }),
        triangle_list_only: true,
    }
}

#[test]
fn malformed_type_never_panics() {
    for opcode in 19..=39 {
        let input = bytes(&[0x07230203, 0x10000, 0, 2, 0, (1 << 16) | opcode]);
        let result = std::panic::catch_unwind(|| convert_spirv(&input, &options()));
        assert!(
            matches!(result, Ok(Err(ShaderError::Invalid(_)))),
            "opcode {opcode}: {result:?}"
        );
    }
}
#[test]
fn malformed_extents_rejected() {
    for input in [
        vec![],
        bytes(&[0x07230203, 0x10000, 0, 1, 0, 0]),
        bytes(&[0x07230203, 0x10000, 0, 1, 0, (7 << 16) | 21]),
    ] {
        assert!(convert_spirv(&input, &options()).is_err());
    }
}
#[test]
fn first_instance_uniform_preserves_all_bits() {
    for first in [0, 7, 65535, 0x7fffffff, 0x80000000, 0xffffff00] {
        let payload = draw::uniform_bytes(first);
        assert_eq!(u32::from_le_bytes(payload[..4].try_into().unwrap()), first);
        assert_eq!(&payload[4..], &[0; 12]);
        for local in [0u32, 1, 3, 31, 127] {
            // SPIR-V InstanceIndex includes draw.first_instance. Source's
            // subtraction must produce local index, including bit31 cases.
            let builtin = first.wrapping_add(local);
            assert_eq!((builtin as i32).wrapping_sub(first as i32) as u32, local);
        }
    }
}
#[test]
fn point_size_requires_reviewed_triangle_contract() {
    let input = module(&[
        (22, &[1, 32]),
        (43, &[1, 2, 0x3f800000]),
        (71, &[3, 11, 1]),
        (59, &[4, 3, 3]),
        (54, &[1, 15, 0, 16]),
        (62, &[3, 2]),
        (56, &[]),
    ]);
    assert!(topology::lower_point_size(&input, false).is_err());
    assert_eq!(
        topology::lower_point_size(&input, true)
            .unwrap()
            .1
            .unwrap()
            .constant_one_stores_removed,
        1
    );
    let read = module(&[
        (22, &[1, 32]),
        (43, &[1, 2, 0x3f800000]),
        (71, &[3, 11, 1]),
        (59, &[4, 3, 3]),
        (54, &[1, 15, 0, 16]),
        (62, &[3, 2]),
        (61, &[1, 9, 3]),
        (56, &[]),
    ]);
    assert!(topology::lower_point_size(&read, true).is_err());
    // Literal3 equals the output variable ID, but is not an ID use. Global
    // constants must not cause the function-use scanner to reject a valid pass.
    let literal = module(&[
        (22, &[1, 32]),
        (21, &[6, 32, 0]),
        (43, &[6, 8, 3]),
        (43, &[1, 2, 0x3f800000]),
        (71, &[3, 11, 1]),
        (59, &[4, 3, 3]),
        (54, &[1, 15, 0, 16]),
        (62, &[3, 2]),
        (56, &[]),
    ]);
    assert!(topology::lower_point_size(&literal, true).is_ok());
}
#[test]
fn integer_legalization_preserves_float_instructions() {
    let source = module(&[
        (21, &[1, 32, 1]),
        (21, &[2, 32, 0]),
        (22, &[3, 32]),
        (43, &[1, 4, 0xffffffff]),
        (43, &[2, 5, 2]),
        (194, &[2, 6, 4, 5]),
        (128, &[2, 7, 4, 5]),
        (129, &[3, 9, 10, 11]),
    ]);
    let (lowered, report) = integer::legalize_integer_kinds(&source).unwrap();
    assert_eq!(report.rewrites.len(), 2);
    assert_eq!(report.floating_instructions_changed, 0);
    let (_, ins) = lower::parse(&lowered).unwrap();
    assert!(ins.iter().any(|i| i.op == 129 && i.args == [3, 9, 10, 11]));
    assert!(ins.iter().any(|i| i.op == 124 && i.args[2] == 4));
    // Logical right shift differs from arithmetic for this original sign bit.
    assert_eq!(u32::MAX >> 2, 0x3fffffff);
    assert_ne!(((-1i32) >> 2) as u32, u32::MAX >> 2);
}

/// Tiny independent interpreter for the emitted guard's actual control flow.
/// Unsupported opcodes fail; this is not a shader/VM production interpreter.
fn evaluate_guard(report: &lower::LoweringReport, index: u32, data: &[u32]) -> u32 {
    let mut header = vec![0x07230203, 0x10000, 0, 1_048_576, 0];
    header.extend_from_slice(&report.helper_words);
    let (_, ins) = lower::parse(&bytes(&header)).unwrap();
    let labels: BTreeMap<u32, usize> = ins
        .iter()
        .enumerate()
        .filter(|(_, i)| i.op == 248)
        .map(|(at, i)| (i.args[0], at))
        .collect();
    let mut values = BTreeMap::new();
    values.insert(report.helper_zero_id.unwrap(), 0u32);
    let mut pointers = BTreeMap::new();
    let (mut current, mut previous, mut at) = (0u32, 0u32, 0usize);
    for _ in 0..100 {
        let i = &ins[at];
        match i.op {
            54 | 247 => {}
            55 => {
                values.insert(i.args[1], index);
            }
            248 => {
                previous = current;
                current = i.args[0];
            }
            68 => {
                assert_eq!(i.args[2], report.helper_buffer_id.unwrap());
                assert_eq!(i.args[3], 0);
                values.insert(i.args[1], data.len() as u32);
            }
            176 => {
                values.insert(
                    i.args[1],
                    u32::from(values[&i.args[2]] < values[&i.args[3]]),
                );
            }
            250 => {
                at = labels[&i.args[if values[&i.args[0]] != 0 { 1 } else { 2 }]];
                continue;
            }
            249 => {
                at = labels[&i.args[0]];
                continue;
            }
            65 => {
                assert_eq!(i.args[2], report.helper_buffer_id.unwrap());
                assert_eq!(values[&i.args[3]], 0);
                pointers.insert(i.args[1], values[&i.args[4]] as usize);
            }
            61 => {
                values.insert(i.args[1], data[pointers[&i.args[2]]]);
            }
            245 => {
                let pair = i.args[2..]
                    .chunks_exact(2)
                    .find(|p| p[1] == previous)
                    .unwrap();
                values.insert(i.args[1], values[&pair[0]]);
            }
            254 => return values[&i.args[0]],
            op => panic!("unexpected guard opcode {op}"),
        }
        at += 1;
    }
    panic!("guard did not return");
}

#[test]
#[ignore = "requires explicit locally retained original shaders and original stream fixture"]
fn original_pair_and_emitted_guard_controls() {
    let directory = std::path::PathBuf::from(
        std::env::var_os("D2R_SHADER_TEST_SPV_DIR").expect("explicit original SPIR-V directory"),
    );
    let stream = std::fs::read(
        std::env::var_os("D2R_SHADER_TEST_STREAM").expect("explicit original stream path"),
    )
    .unwrap();
    assert_eq!(stream.len() % 4, 0);
    let data: Vec<u32> = stream
        .chunks_exact(4)
        .map(|v| u32::from_le_bytes(v.try_into().unwrap()))
        .collect();
    assert!(!data.is_empty());
    let vs = std::fs::read(directory.join("ice-remapped.vert.spv")).unwrap();
    let ps = std::fs::read(directory.join("ice-remapped.frag.spv")).unwrap();
    let (v, lowered) = convert_spirv(&vs, &options()).unwrap();
    let (v2, lowered2) = convert_spirv(&vs, &options()).unwrap();
    assert_eq!(lowered, lowered2);
    assert_eq!(v.wgsl, v2.wgsl);
    let (p, _) = convert_spirv(
        &ps,
        &ConversionOptions {
            r32_uint_bindings: vec![],
            draw_base_instance: None,
            triangle_list_only: true,
        },
    )
    .unwrap();
    assert_eq!(
        reflection::validate_vertex_fragment_pair(&v.layout, &p.layout).unwrap(),
        11
    );
    assert_eq!(v.lowering.bindings.len(), 1);
    assert_eq!(v.draw_lowering.as_ref().unwrap().loads_replaced, 1);
    for n in 0..data.len() {
        assert_eq!(evaluate_guard(&v.lowering, n as u32, &data), data[n]);
    }
    for n in [
        data.len() as u32,
        data.len() as u32 + 1,
        u32::MAX,
        0x80000000,
    ] {
        assert_eq!(evaluate_guard(&v.lowering, n, &data), 0);
    }
    assert_eq!(evaluate_guard(&v.lowering, 0, &[]), 0);
    let float_ops = |b: &[u8]| {
        lower::parse(b)
            .unwrap()
            .1
            .into_iter()
            .filter(|i| matches!(i.op,12|129|131|133|136|140|141|142..=148|180..=191))
            .map(|i| (i.op, i.args))
            .collect::<Vec<_>>()
    };
    assert_eq!(float_ops(&vs), float_ops(&lowered));
    let identity = cache::CacheIdentity::original_wgsl(
        &compiler::selected_ice_profile(compiler::Stage::Vertex),
        &compiler::CompilerIdentity {
            module_sha256: "1".repeat(64),
            version: "test-identity-not-executed".into(),
            declared_upstream_archive_sha256: compiler::VKD3D_SOURCE_ARCHIVE_SHA256.into(),
        },
        &vs,
        &options(),
    );
    let dir = std::env::temp_dir().join(format!(
        "d2r-shader192-cache-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    assert!(cache::load(&dir, &identity).unwrap().is_none());
    // Source07 guard/math evidence remains useful, but this synthetic compiler
    // version and older URI are not the source-attested original cache domain.
    // Authenticated cache publish/hit/checksum controls live in the thirteen
    // exact-domain test; do not weaken its production guard for this fixture.
    let error = cache::store(&dir, &identity, &v, &lowered).unwrap_err();
    assert!(error.to_string().contains("original-final attestation"));
    assert!(!dir.exists());
    let mut changed = identity.clone();
    changed.compiler.module_sha256 = "2".repeat(64);
    assert_ne!(identity.key().unwrap(), changed.key().unwrap());
    assert!(cache::load(&dir, &changed).unwrap().is_none());
    changed = identity.clone();
    changed.source_uri.push_str("-changed");
    assert_ne!(identity.key().unwrap(), changed.key().unwrap());
    changed = identity.clone();
    changed.options.triangle_list_only = false;
    assert_ne!(identity.key().unwrap(), changed.key().unwrap());
    changed = identity.clone();
    changed.target = "msl".into();
    assert!(changed.key().is_err());
    // Negative tests prove these are explicit requirements, not defaults.
    let mut absent = options();
    absent.r32_uint_bindings.clear();
    assert!(convert_spirv(&vs, &absent).is_err());
    absent = options();
    absent.draw_base_instance = None;
    assert!(convert_spirv(&vs, &absent).is_err());
    absent = options();
    absent.triangle_list_only = false;
    assert!(convert_spirv(&vs, &absent).is_err());
    absent = options();
    absent.draw_base_instance = Some(draw::DrawBaseInstanceBinding {
        group: 0,
        binding: 36,
    });
    assert!(convert_spirv(&vs, &absent).is_err());
    // Every truncated instruction of the actual input is rejected without panic.
    let (_, original) = lower::parse(&vs).unwrap();
    for i in original {
        for count in 0..i.args.len() {
            let truncated = module(&[(i.op, &i.args[..count])]);
            assert!(std::panic::catch_unwind(|| convert_spirv(&truncated, &options())).is_ok());
        }
    }
}

#[test]
#[ignore = "requires explicit locally retained original shader pair"]
fn original_pair_link_controls() {
    let dir = std::path::PathBuf::from(
        std::env::var_os("D2R_SHADER_TEST_SPV_DIR").expect("explicit original SPIR-V directory"),
    );
    let vs = std::fs::read(dir.join("ice-remapped.vert.spv")).unwrap();
    let ps = std::fs::read(dir.join("ice-remapped.frag.spv")).unwrap();
    let po = ConversionOptions {
        r32_uint_bindings: vec![],
        draw_base_instance: None,
        triangle_list_only: true,
    };
    let (v, vl) = convert_spirv(&vs, &options()).unwrap();
    let (p, pl) = convert_spirv(&ps, &po).unwrap();
    let compiler = compiler::CompilerIdentity {
        module_sha256: "1".repeat(64),
        version: "test-identity-not-executed".into(),
        declared_upstream_archive_sha256: compiler::VKD3D_SOURCE_ARCHIVE_SHA256.into(),
    };
    let vi = cache::CacheIdentity::original_wgsl(
        &compiler::selected_ice_profile(compiler::Stage::Vertex),
        &compiler,
        &vs,
        &options(),
    );
    let pi = cache::CacheIdentity::original_wgsl(
        &compiler::selected_ice_profile(compiler::Stage::Fragment),
        &compiler,
        &ps,
        &po,
    );
    let (a, linked) =
        link::link_original_pair(&v, &p, &vl, &pl, &vi, &pi, "triangle-list").unwrap();
    let (b, linked2) =
        link::link_original_pair(&v, &p, &vl, &pl, &vi, &pi, "triangle-list").unwrap();
    assert_eq!(a.key, b.key);
    assert_eq!(linked, linked2);
    assert_eq!(a.vertex_wgsl, b.vertex_wgsl);
    assert_eq!(a.fragment_wgsl, p.wgsl);
    assert_eq!(
        a.copied.iter().map(|c| c.location).collect::<Vec<_>>(),
        vec![5, 6, 7, 8, 9, 10, 12]
    );
    assert!(
        a.copied
            .iter()
            .all(|c| c.decoration == 14 && c.original_vertex_omitted)
    );
    assert_eq!(a.consumed_varyings, 11);
    assert!(link::link_original_pair(&v, &p, &vl, &pl, &vi, &pi, "point-list").is_err());
    let mut changed = pi.clone();
    changed.compiler.module_sha256 = "2".repeat(64);
    let (c, _) =
        link::link_original_pair(&v, &p, &vl, &pl, &vi, &changed, "triangle-list").unwrap();
    assert_ne!(a.key, c.key);
    // Introduce an explicit conflicting original NoPerspective declaration. It
    // must not be silently overwritten by the fragment's Flat request.
    let (header, mut instructions) = lower::parse(&vl).unwrap();
    let variable = instructions
        .iter()
        .find(|i| i.op == 71 && i.args.len() == 3 && i.args[1] == 30 && i.args[2] == 5)
        .unwrap()
        .args[0];
    let at = instructions
        .iter()
        .position(|i| matches!(i.op, 19..=39))
        .unwrap();
    instructions.insert(at, lower::Instruction::new(71, vec![variable, 13]));
    let mut words = header;
    for instruction in instructions {
        instruction.emit(&mut words);
    }
    let corrupt = bytes(&words);
    let mut altered = v.clone();
    altered.lowered_sha256 = sha256(&corrupt);
    assert!(
        link::link_original_pair(&altered, &p, &corrupt, &pl, &vi, &pi, "triangle-list").is_err()
    );
    let mut wrong = p.clone();
    wrong.layout.entry_points[0]
        .inputs
        .iter_mut()
        .find(|i| i.location == Some(5))
        .unwrap()
        .components = 3;
    assert!(link::link_original_pair(&v, &wrong, &vl, &pl, &vi, &pi, "triangle-list").is_err());
}
