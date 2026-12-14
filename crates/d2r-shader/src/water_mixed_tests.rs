use super::*;

#[test]
fn mixed_profile_keeps_entire_original_slice_and_distinct_uri() {
    for stage in [Stage::Vertex, Stage::Fragment] {
        let mut p = profile(stage);
        assert!(is_profile(&p));
        assert!(!crate::water::is_water(&p));
        p.identity = crate::water::PROFILE_ID.into();
        assert_eq!(p, crate::water::profile(stage));
        for h in [expected_spirv(stage), expected_lowered(stage)] {
            assert_eq!(h.len(), 64);
            assert!(
                h.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            );
        }
        for changed in 0..5 {
            let mut p = profile(stage);
            match changed {
                0 => p.offset += 1,
                1 => p.byte_count += 1,
                2 => p.resource_bytes += 1,
                3 => p.dxbc_sha256 = "0".repeat(64),
                _ => p.identity.push('!'),
            }
            assert!(!is_profile(&p));
        }
    }
}

#[test]
fn mixed_exact_view_is_not_constructor64_or_null_buffer() {
    let v = views();
    assert_eq!(
        v.iter()
            .map(|v| v.source_resource_bytes)
            .collect::<Vec<_>>(),
        [4, 1024, 160]
    );
    assert_eq!(v[2].source_num_elements, 10);
    assert_eq!(v[2].source_stride_bytes, 16); // FORMAT byte step; native structured stride is zero.
    assert_eq!(v[2].format, ViewFormat::Float4);
    for view in &v {
        view.range().unwrap();
        assert_eq!(view.source_first_element, 0);
    }
    for i in 0..v.len() {
        for change in 0..7 {
            let mut d = domain(Stage::Fragment);
            let v = &mut d.views[i];
            match change {
                0 => v.source_num_elements += 1,
                1 => v.source_first_element = 1,
                2 => v.source_stride_bytes += 4,
                3 => v.source_resource_bytes += 16,
                4 => v.binding += 1,
                5 => v.group = 0,
                _ => v.format = ViewFormat::Float4,
            }
            if change == 6 && i == 2 {
                d.views[i].format = ViewFormat::RawUintX;
            }
            assert!(d.validate(Stage::Fragment).is_err());
        }
    }
    let mut d = domain(Stage::Fragment);
    d.views[2].source_num_elements = 4;
    d.views[2].source_resource_bytes = 64;
    assert!(d.validate(Stage::Fragment).is_err());
    assert!(crate::water::validate_null(&nulls()[0]).is_err());
}

#[test]
fn mixed_nulls_preserve_descriptor_and_operation_provenance() {
    assert_eq!(
        nulls().iter().map(|f| f.binding - 32).collect::<Vec<_>>(),
        crate::water::NULL_SLOTS
    );
    for f in nulls() {
        f.validate().unwrap();
        let value = serde_json::to_value(&f).unwrap();
        for (field, v) in value.as_object().unwrap() {
            let mut m = value.clone();
            m[field] = match v {
                serde_json::Value::String(s) => format!("{s}!").into(),
                serde_json::Value::Bool(b) => (!b).into(),
                serde_json::Value::Number(n) => (n.as_u64().unwrap() + 1).into(),
                _ => panic!("fixture leaf"),
            };
            let m: NullSrvFixture = serde_json::from_value(m).unwrap();
            assert!(m.validate().is_err(), "{field}");
        }
    }
}

#[test]
fn mixed_static_domain_requires_all_fields_and_original_stage() {
    for stage in [Stage::Vertex, Stage::Fragment] {
        let d = domain(stage);
        d.validate(stage).unwrap();
        assert!(
            d.validate(if stage == Stage::Vertex {
                Stage::Fragment
            } else {
                Stage::Vertex
            })
            .is_err()
        );
        let value = serde_json::to_value(&d).unwrap();
        for f in [
            "revision",
            "host_profile",
            "settings_id",
            "host_provenance_sha256",
        ] {
            let mut m = value.clone();
            m[f] = "other".into();
            assert!(
                serde_json::from_value::<Domain>(m)
                    .unwrap()
                    .validate(stage)
                    .is_err()
            );
        }
        let mut m = value.clone();
        m["unknown"] = true.into();
        assert!(serde_json::from_value::<Domain>(m).is_err());
        let mut d = d;
        d.requires_current_scene_inputs = false;
        assert!(d.validate(stage).is_err());
    }
}

#[test]
fn mixed_host_pins_and_owned_seal_refuse_asserted_or_missing_data() {
    for role in HostInput::ALL {
        let (h, n) = role.expected();
        assert_eq!(h.len(), 64, "{}", role.name());
        assert!(n > 0);
    }
    assert_eq!(
        host_provenance(),
        "ee52435be416bc59f13402d3f2da3d203f84756eb36a5330e3240c8e645c4795"
    );
    assert!(
        SourceWitness::seal(|_| Ok(vec![]), |_| panic!("missing host must fail first")).is_err()
    );
    assert!(
        SourceWitness::seal(
            |_| Ok(vec![0; 64]),
            |_| panic!("invented host must fail first")
        )
        .is_err()
    );
}

#[test]
fn mixed_bounded_reader_refuses_overflow_truncation_and_bad_packet() {
    for n in 0..32 {
        assert!(walk_packet(&vec![0; n]).is_err());
    }
    let mut r = Reader {
        bytes: &[0; 8],
        at: usize::MAX,
    };
    assert!(r.take(1).is_err());
    let mut r = Reader {
        bytes: &[0; 8],
        at: 0,
    };
    assert!(r.take(9).is_err());
    assert_eq!(r.at, 0);
    // Parser-only malformed fixture. It cannot pass the production source SHA seal.
    let mut bytes = b"WATR4501".to_vec();
    bytes.extend(12870u32.to_le_bytes());
    bytes.extend(73728u32.to_le_bytes());
    bytes.resize(646816, 0);
    bytes.extend(11u32.to_le_bytes());
    for slot in [10, 11, 12, 13, 34, 35, 36, 37, 38, 39, 39] {
        for w in [2u32, slot, 2, 1, 1, 1, 1, 2] {
            bytes.extend(w.to_le_bytes());
        }
        bytes.extend(0u64.to_le_bytes());
    }
    assert!(walk_packet(&bytes).is_err()); // required NULL39 override
    bytes[351904..351908].copy_from_slice(&12870u32.to_le_bytes());
    assert!(walk_packet(&bytes).is_err());
}

#[test]
fn mixed_settings_are_explicit_not_inherited_environment() {
    for value in [
        serde_json::json!({}),
        serde_json::json!({"schema":"CurrentControlledWaterMixed35-v1","settings":{"layout28":true}}),
    ] {
        assert!(frame_from_config(&serde_json::to_vec(&value).unwrap()).is_err());
    }
    assert!(serde_json::from_slice::<Domain>(b"{}").is_err());
}

#[test]
#[ignore = "requires actual controlled35 source witness and fresh normal compiler products"]
fn mixed_actual_owned_source_full_pair_cache_and_semantic_negatives() {
    let base = std::path::PathBuf::from(std::env::var_os("D2R_WATER_MIXED_PROBE").expect("probe"));
    let host = std::path::PathBuf::from(std::env::var_os("D2R_WATER_MIXED_HOST").expect("host"));
    let source =
        std::path::PathBuf::from(std::env::var_os("D2R_WATER_MIXED_SOURCE").expect("source"));
    let config =
        std::path::PathBuf::from(std::env::var_os("D2R_WATER_MIXED_CONFIG").expect("config"));
    let paths = [
        "native/src/source_water45.h",
        "native/src/source_light_grid26.h",
        "native/src/particle_capture_loop.h",
        "native/src/main.cpp",
        "layout28/water.bin",
        "waypoint26/lights.bin",
        "unit-world.bin",
    ];
    let w = SourceWitness::seal(
        |role| {
            Ok(std::fs::read(if role == HostInput::ControlledConfig {
                config.clone()
            } else {
                host.join(paths[role.index()])
            })?)
        },
        |p| Ok(std::fs::read(source.join(p))?),
    )
    .unwrap();
    // Each real role must be owned and authenticated, not merely a serialized domain.
    for changed in HostInput::ALL {
        assert!(
            SourceWitness::seal(
                |role| {
                    let mut data = w.blobs[role.index()].to_vec();
                    if role == changed {
                        data[0] ^= 1;
                    }
                    Ok(data)
                },
                |_| panic!("host tamper must reject before shader read")
            )
            .is_err()
        );
    }
    for stage in [Stage::Vertex, Stage::Fragment] {
        let p = profile(stage);
        assert!(
            SourceWitness::seal(
                |role| Ok(w.blobs[role.index()].to_vec()),
                |path| {
                    let mut data = std::fs::read(source.join(path))?;
                    if path == p.path {
                        data[p.offset] ^= 1;
                    }
                    Ok(data)
                }
            )
            .is_err()
        );
    }
    let mut config_value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&config).unwrap()).unwrap();
    config_value["settings"]["diagnosticLightTest30"] = "inherited-unrecorded".into();
    assert!(frame_from_config(&serde_json::to_vec(&config_value).unwrap()).is_err());
    let mut config_value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&config).unwrap()).unwrap();
    config_value["frame"]["view_row_major_f32_bits"][0] = 0x7fc00000u32.into();
    assert!(frame_from_config(&serde_json::to_vec(&config_value).unwrap()).is_err());
    assert_eq!(w.source_frame_index((-0.0f32).to_bits()).unwrap(), 0);
    assert_eq!(w.captured_banks().len(), 43008);
    let shared_packet = w.shared_packet_bytes();
    let second_owner = w.shared_packet_bytes();
    assert!(Arc::ptr_eq(&shared_packet, &second_owner));
    assert!(Arc::ptr_eq(
        &shared_packet,
        &w.blobs[HostInput::Packet.index()]
    ));
    assert_eq!(shared_packet.len(), HostInput::Packet.expected().1);
    assert_eq!(w.captured_banks(), &shared_packet[w.walk.banks.clone()]);
    for image in w.packet_images() {
        for range in &image.payloads {
            let part = &shared_packet[range.clone()];
            let original = &w.blobs[HostInput::Packet.index()][range.clone()];
            assert_eq!(part.as_ptr(), original.as_ptr());
            assert_eq!(part.len(), original.len());
        }
    }
    assert_eq!(w.retained_vertices().len(), 308880);
    assert_eq!(w.retained_indices().len(), 294912);
    assert_eq!(w.packet_images().len(), 11);
    assert_eq!(w.controlled_frame().seconds_bits, 0x3ff33333);
    assert!(!w.controlled_frame().current_render_authority);
    assert_eq!(w.point_world_records(0).unwrap().len(), 0);
    assert_eq!(w.point_world_records(1).unwrap().len(), 0);
    assert_eq!(w.point_world_records(2).unwrap().len(), 96);
    assert!(w.point_world_records(240).is_err());
    assert_eq!(w.unit_world_record().len(), 64);
    for (t, index) in [
        (0., 0),
        (1., 60),
        (3.99, 239),
        (4., 60),
        (7., 60),
        (8., 120),
    ] {
        assert_eq!(w.source_frame_index((t as f32).to_bits()).unwrap(), index);
    }
    for b in [0x7fc00000, 0x7f800000, 0xff800000] {
        assert!(w.source_frame_index(b).is_err());
    }
    let receipt: serde_json::Value =
        serde_json::from_slice(&std::fs::read(base.join("receipt.json")).unwrap()).unwrap();
    let mut stages = vec![];
    for stage in [Stage::Vertex, Stage::Fragment] {
        let p = profile(stage);
        let raw = std::fs::read(base.join(format!("{}-translated.spv", stage.name()))).unwrap();
        let identity: crate::cache::CacheIdentity = serde_json::from_value(
            receipt["stages"][if stage == Stage::Vertex { 0 } else { 1 }]["identity"].clone(),
        )
        .unwrap();
        let (a, b) = convert(&raw, &p, &w, &identity.options).unwrap();
        validate_cached_for_witness(&identity, &a, &b, &w).unwrap();
        assert_eq!(
            b,
            std::fs::read(base.join(format!("{}-lowered.spv", stage.name()))).unwrap()
        );
        assert_eq!(
            a.wgsl,
            std::fs::read_to_string(base.join(format!("{}.wgsl", stage.name()))).unwrap()
        );
        assert_eq!(
            serde_json::to_value(&a).unwrap(),
            receipt["stages"][if stage == Stage::Vertex { 0 } else { 1 }]["artifact"]
        );
        for n in 0..128 {
            let mut m = raw.clone();
            m[n % raw.len()] ^= 1;
            assert!(convert(&m, &p, &w, &identity.options).is_err());
        }
        let mut id = identity.clone();
        id.water_mixed_inputs = None;
        assert!(id.key().is_err());
        let mut id = identity.clone();
        id.source_profile = crate::water::PROFILE_ID.into();
        assert!(id.key().is_err());
        let mut id = identity.clone();
        id.water_mixed_inputs
            .as_mut()
            .unwrap()
            .requires_current_scene_inputs = false;
        assert!(id.key().is_err());
        let mut a_mut = a.clone();
        let pattern = if stage == Stage::Vertex {
            "return VertexOutput("
        } else {
            "return FragmentOutput("
        };
        assert!(a_mut.wgsl.contains(pattern));
        a_mut.wgsl = a_mut.wgsl.replacen(pattern, &format!("{pattern}-"), 1);
        let module = naga::front::wgsl::parse_str(&a_mut.wgsl).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap();
        a_mut.wgsl_sha256 = sha256(a_mut.wgsl.as_bytes());
        assert!(validate_cached_for_witness(&identity, &a_mut, &b, &w).is_err());
        let (mut header, mut ins) = crate::lower::parse(&b).unwrap();
        let float = ins
            .iter()
            .find(|i| i.op == 22 && i.args[1..] == [32])
            .unwrap()
            .args[0];
        let c = ins
            .iter_mut()
            .find(|i| {
                i.op == 43 && i.args.len() == 3 && i.args[0] == float && i.args[2] == 0x3f800000
            })
            .unwrap();
        c.args[2] = 0x40000000;
        for i in ins {
            i.emit(&mut header)
        }
        let mutant: Vec<u8> = header.into_iter().flat_map(u32::to_le_bytes).collect();
        let text = crate::compiler::emit_final_spirv(&mutant).unwrap().wgsl;
        let mut a_mut = a.clone();
        a_mut.lowered_sha256 = sha256(&mutant);
        a_mut.wgsl = text;
        a_mut.wgsl_sha256 = sha256(a_mut.wgsl.as_bytes());
        assert!(validate_cached_for_witness(&identity, &a_mut, &mutant, &w).is_err());
        stages.push((a, b, identity));
    }
    let (v, vb, vi) = &stages[0];
    let (p, pb, pi) = &stages[1];
    let (pair, b) = crate::link::link_original_pair(v, p, vb, pb, vi, pi, "triangle-list").unwrap();
    assert_eq!(b, *vb);
    assert_eq!(pair.consumed_varyings, 5);
    assert_eq!(pair.key, receipt["pair"]["key"]);
    assert_eq!(
        pair.identity.link_revision,
        crate::link::WATER_MIXED_LINK_REVISION
    );
    let mut bad = pi.clone();
    bad.water_mixed_inputs.as_mut().unwrap().views[2].source_num_elements = 4;
    assert!(crate::link::link_original_pair(v, p, vb, pb, vi, &bad, "triangle-list").is_err());
    assert!(crate::link::link_original_pair(v, p, vb, pb, vi, pi, "patch-list3").is_err());
}
