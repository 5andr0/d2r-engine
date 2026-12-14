use crate::{ConversionOptions, cache, compiler, lower, typed_buffer::*};
use std::collections::BTreeMap;
fn run(helper: &BufferHelper, index: u32, data: &[u32]) -> Vec<u32> {
    let lanes = if helper.view.format == ViewFormat::Float4 {
        4
    } else {
        1
    };
    assert_eq!(data.len() % lanes, 0);
    let mut words = vec![0x07230203, 0x10000, 0, 1_048_576, 0];
    words.extend_from_slice(&helper.helper_words);
    let bytes: Vec<_> = words.into_iter().flat_map(u32::to_le_bytes).collect();
    let (_, ins) = lower::parse(&bytes).unwrap();
    let labels: BTreeMap<_, _> = ins
        .iter()
        .enumerate()
        .filter(|(_, i)| i.op == 248)
        .map(|(at, i)| (i.args[0], at))
        .collect();
    let mut vals = BTreeMap::new();
    vals.insert(helper.zero_scalar_id, vec![0]);
    vals.insert(helper.zero_id, vec![0; lanes]);
    let mut pointers = BTreeMap::new();
    let (mut current, mut previous, mut at) = (0, 0, 0);
    for _ in 0..100 {
        let i = &ins[at];
        match i.op {
            54 | 247 => {}
            55 => {
                assert_eq!(i.args[1], helper.parameter_id);
                vals.insert(i.args[1], vec![index]);
            }
            248 => {
                previous = current;
                current = i.args[0];
            }
            68 => {
                assert_eq!(i.args[2], helper.buffer_id);
                vals.insert(i.args[1], vec![(data.len() / lanes) as u32]);
            }
            176 => {
                vals.insert(
                    i.args[1],
                    vec![u32::from(vals[&i.args[2]][0] < vals[&i.args[3]][0])],
                );
            }
            250 => {
                at = labels[&i.args[if vals[&i.args[0]][0] != 0 { 1 } else { 2 }]];
                continue;
            }
            249 => {
                at = labels[&i.args[0]];
                continue;
            }
            65 => {
                assert_eq!(i.args[2], helper.buffer_id);
                assert_eq!(vals[&i.args[3]][0], 0);
                pointers.insert(i.args[1], vals[&i.args[4]][0] as usize * lanes);
            }
            61 => {
                let offset = pointers[&i.args[2]];
                vals.insert(i.args[1], data[offset..offset + lanes].to_vec());
            }
            245 => {
                let pair = i.args[2..]
                    .chunks_exact(2)
                    .find(|p| p[1] == previous)
                    .unwrap();
                vals.insert(i.args[1], vals[&pair[0]].clone());
            }
            254 => return vals[&i.args[0]].clone(),
            op => panic!("unexpected helper opcode{op}"),
        }
        at += 1;
    }
    panic!("helper did not return");
}
#[test]
fn explicit_view_rebase_and_invalid_ranges() {
    let view = StorageView {
        group: 1,
        binding: 40,
        original_register: "ps:t8".into(),
        format: ViewFormat::Float4,
        source_first_element: 1,
        source_num_elements: 2,
        source_stride_bytes: 16,
        source_resource_bytes: 64,
    };
    let resource: Vec<_> = (0..64).collect();
    assert_eq!(view.bytes(&resource).unwrap(), &resource[16..48]);
    let mut wrong = view.clone();
    wrong.source_first_element = 3;
    assert!(wrong.bytes(&resource).is_err());
    wrong = view.clone();
    wrong.source_num_elements = 0;
    assert!(wrong.range().is_err());
    wrong = view.clone();
    wrong.source_first_element = u64::MAX;
    assert!(wrong.range().is_err());
    wrong = view.clone();
    wrong.source_stride_bytes = 4;
    assert!(wrong.range().is_err());
    assert!(view.bytes(&resource[..63]).is_err());
    for shader in crate::actor::ActorShader::ALL {
        let profile = crate::actor::profile(shader);
        assert!(crate::actor::is_actor(&profile));
        let mut altered = profile.clone();
        altered.offset += 1;
        assert!(!crate::actor::is_actor(&altered));
    }
}
#[test]
#[ignore = "requires explicit original actor SPIR-V and source view fixture"]
fn original_actor_helpers_preserve_all_channel_bits() {
    let code =
        std::fs::read(std::env::var_os("D2R_ACTOR_TEST_SPV").expect("original actor SPIR-V"))
            .unwrap();
    let views: BTreeMap<String, Vec<StorageView>> = serde_json::from_slice(
        &std::fs::read(
            std::env::var_os("D2R_ACTOR_TEST_VIEWS").expect("explicit source view fixture"),
        )
        .unwrap(),
    )
    .unwrap();
    let views = &views["actor177-HairOpaque6-v1"];
    let (lowered, report) = lower(&code, views).unwrap();
    let (lowered2, _) = lower(&code, views).unwrap();
    assert_eq!(lowered, lowered2);
    assert_eq!(report.views.len(), 3);
    for helper in &report.views {
        let values = if helper.view.format == ViewFormat::Float4 {
            vec![
                0x80000000, 0x7fc12345, 0x7f800000, 0xff800000, 0x3f800000, 0x00800000, 0x00000001,
                0xffffffff,
            ]
        } else {
            vec![0, 0xffffffff, 0x80000000, 0x7fc12345, 0x12345678]
        };
        let lanes = if helper.view.format == ViewFormat::Float4 {
            4
        } else {
            1
        };
        for n in 0..values.len() / lanes {
            assert_eq!(
                run(helper, n as u32, &values),
                values[n * lanes..(n + 1) * lanes]
            );
        }
        for n in [values.len() as u32 / lanes as u32, u32::MAX, 0x80000000] {
            assert_eq!(run(helper, n, &values), vec![0; lanes]);
        }
        assert_eq!(run(helper, 0, &[]), vec![0; lanes]);
    }
    let float = report
        .views
        .iter()
        .find(|v| v.view.format == ViewFormat::Float4)
        .unwrap();
    assert!(float.signed_coordinate_bitcasts > 0);
    assert!(lower(&code, &views[..2]).is_err());
    let mut wrong = views.clone();
    wrong[2].format = ViewFormat::RawUintX;
    assert!(lower(&code, &wrong).is_err());
    let profile = crate::actor::profile(crate::actor::ActorShader::HairOpaque6);
    let ci = compiler::CompilerIdentity {
        module_sha256: "1".repeat(64),
        version: "test-identity-not-executed".into(),
        declared_upstream_archive_sha256: compiler::VKD3D_SOURCE_ARCHIVE_SHA256.into(),
    };
    let mut identity = cache::CacheIdentity::original_wgsl(
        &profile,
        &ci,
        &code,
        &ConversionOptions {
            r32_uint_bindings: vec![],
            draw_base_instance: None,
            triangle_list_only: true,
        },
    );
    identity.typed_buffer_views = views.clone();
    let key = identity.key().unwrap();
    identity.typed_buffer_views[2].source_first_element = 1;
    identity.typed_buffer_views[2].source_num_elements -= 1;
    assert_ne!(key, identity.key().unwrap());
}
