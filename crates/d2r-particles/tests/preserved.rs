//! Local evidence tests use retained assets outside Git. No original bytes are compiled in.
use d2r_particles::{bytecode, context::*, vm::*};
use serde_json::Value as Json;
use std::{collections::BTreeMap, fs, path::PathBuf};
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}
fn json(path: &str) -> Json {
    serde_json::from_slice(&fs::read(root().join(path)).unwrap()).unwrap()
}
fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}
fn frame(path: &str) -> (Frame, u32) {
    let text = fs::read_to_string(root().join(path)).unwrap();
    let t: Vec<_> = text.split_whitespace().collect();
    assert_eq!(t[0], "context19-v1");
    assert_eq!(&t[1..3], &["contract", "original-noninterpolated-v1"]);
    assert_eq!(t[3], "selector");
    assert_eq!(t[5], "history-alpha");
    assert_eq!(t[7], "history-alpha-stride");
    assert_eq!(&t[9..11], &["varying-owner-stream", "1"]);
    assert_eq!(t[11], "owner");
    assert_eq!(t[13], "stored-vectors");
    assert_eq!(t.len(), 30);
    let owner = t[12].parse().unwrap();
    let v: OwnerVectors =
        std::array::from_fn(|i| std::array::from_fn(|j| t[14 + i * 4 + j].parse().unwrap()));
    (
        Frame {
            selector: Some(t[4].parse().unwrap()),
            history_alpha: Some(t[6].parse().unwrap()),
            history_alpha_stride: Some(t[8].parse().unwrap()),
            varying_owner_stream: true,
            admitted_noninterpolated_contract: true,
            owners: BTreeMap::from([(owner, v)]),
        },
        owner,
    )
}
fn vm() -> Vm {
    let b = json("artifacts/rust-migration192/particles/bindings.json");
    let p = b
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["scope"] == "time_fixed")
        .unwrap();
    let mut v = Vm::new(unhex(p["constant_pool_hex"].as_str().unwrap()), [16; 4]);
    for x in p["externals"].as_array().unwrap() {
        let canonical = x["canonical_slot"].as_u64().unwrap() as u16;
        v.external_slots
            .insert(x["slot"].as_u64().unwrap() as u16, canonical);
        v.externals.insert(canonical, Value::default());
    }
    v.externals.insert(10, Value::scalar(0.));
    v
}
#[test]
#[ignore = "requires preserved local original corpus"]
fn original_prefixes_match() {
    let code = fs::read(root().join("artifacts/rust-migration192/particles/original-program.bin"))
        .unwrap();
    let ins = bytecode::decode(&code).unwrap();
    let curve = Curve {
        times: [0., 1.],
        values: [0., 240.],
        interpolator: 1,
        tangents_present: false,
    };
    let context = CurveContext {
        direct_scalar_no_cache: true,
        unbounded: true,
    };
    let reference = json("artifacts/macos-port187/source18/final-extracted02/curve-prefix.json");
    for case in reference["cases"].as_array().unwrap() {
        let mut v = vm();
        v.externals.insert(
            22,
            Value::scalar(f32::from_bits(
                case["explicit_host_dt_bits"].as_u64().unwrap() as u32,
            )),
        );
        for i in ins.iter().take_while(|i| i.offset < 157) {
            if i.offset == 36 {
                let value = curve
                    .sample(v.read(i.extra[1]).unwrap().f(0), context)
                    .unwrap();
                assert_eq!(
                    value.to_bits(),
                    case["produced_curve_bits"].as_u64().unwrap() as u32
                );
                v.write(i.operands[4], Value::scalar(value)).unwrap();
            } else {
                v.step(i).unwrap();
            }
        }
        let produced = v.read(0x23600000).unwrap();
        let expected = case["produced_rotation_register_bits"].as_array().unwrap();
        for k in 0..4 {
            assert_eq!(produced.words[k], expected[k].as_u64().unwrap() as u32);
        }
    }
    let dir = root().join("artifacts/macos-port187/source19/prefix-final19");
    let mut count = 0;
    let mut admitted = 0;
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().to_string();
        let reference: Json =
            serde_json::from_slice(&fs::read(entry.path().join("context-prefix.json")).unwrap())
                .unwrap();
        let case = &reference["case"];
        let (f, owner) = frame(&format!(
            "artifacts/macos-port187/source19/contexts-final19/{name}.txt"
        ));
        let mut registry = Registry::default();
        let ticket = registry.publish(f).unwrap();
        let mut v = vm();
        v.externals.insert(
            22,
            Value::scalar(f32::from_bits(
                case["explicit_host_dt_bits"].as_u64().unwrap() as u32,
            )),
        );
        v.externals.insert(
            13,
            Value {
                words: [ticket, 0, 0, 0],
                bank: 0,
                count: 1,
            },
        );
        let mut stop = 217;
        for i in ins.iter().take_while(|i| i.offset < 217) {
            match i.offset {
                36 => {
                    let value = curve
                        .sample(v.read(i.extra[1]).unwrap().f(0), context)
                        .unwrap();
                    v.write(i.operands[4], Value::scalar(value)).unwrap();
                }
                164 | 180 => {
                    let f = registry
                        .acquire(v.read(i.extra[1]).unwrap().words[0])
                        .unwrap();
                    let index = usize::from(i.offset == 180);
                    let axis = f
                        .evaluate(owner, if index == 0 { Axis::Forward } else { Axis::Up })
                        .unwrap();
                    for k in 0..3 {
                        assert_eq!(
                            axis[k].to_bits(),
                            case["forward_up_result_bits"][index][k].as_u64().unwrap() as u32
                        );
                    }
                    v.write(i.operands[4], Value::floats(0x22, &axis)).unwrap();
                }
                196 => {
                    let f = v.read(i.extra[1]).unwrap();
                    let u = v.read(i.extra[3]).unwrap();
                    let selector = registry.acquire(ticket).unwrap().selector.unwrap();
                    match orientation_forward_up(
                        selector,
                        [f.f(0), f.f(1), f.f(2)],
                        [u.f(0), u.f(1), u.f(2)],
                    ) {
                        Ok(q) => {
                            admitted += 1;
                            for k in 0..4 {
                                assert_eq!(
                                    q[k].to_bits(),
                                    case["orientation_result_bits"][k].as_u64().unwrap() as u32
                                );
                            }
                            v.write(i.operands[4], Value::floats(0x25, &q)).unwrap();
                        }
                        Err(_) => {
                            stop = 196;
                            break;
                        }
                    }
                }
                _ => v.step(i).unwrap(),
            }
        }
        assert_eq!(stop, case["next_unexecuted_offset"].as_u64().unwrap());
        let lease = registry.acquire(ticket).unwrap();
        registry.revoke(ticket).unwrap();
        assert!(registry.acquire(ticket).is_err());
        lease.evaluate(owner, Axis::Forward).unwrap();
        count += 1;
    }
    assert_eq!(count, 36);
    assert_eq!(admitted, 2);
}
#[test]
#[ignore = "requires preserved local original corpus"]
fn retained_axes_match() {
    let original = json("artifacts/macos-port187/source19/axis-controls19.json");
    for case in original["cases"].as_array().unwrap() {
        for owner in 0..2 {
            let path = format!(
                "artifacts/macos-port187/source19/contexts-final19/{}-s{}-o{}.txt",
                case["ownerFixture"].as_str().unwrap(),
                case["selector"],
                owner
            );
            let (f, owner) = frame(&path);
            let axis = f
                .evaluate(
                    owner,
                    if case["builtin"] == "axisUp" {
                        Axis::Up
                    } else {
                        Axis::Forward
                    },
                )
                .unwrap();
            let bytes: Vec<u8> = axis.iter().flat_map(|f| f.to_le_bytes()).collect();
            assert_eq!(
                bytes,
                unhex(case["rawHex"][owner as usize].as_str().unwrap())
            );
        }
    }
}
#[test]
fn unsupported_diagnostics() {
    assert!(bytecode::decode(&[0x69, 0]).is_err());
    assert!(bytecode::decode(&[0xff]).is_err());
    assert!(orientation_forward_up(0, [1., 2., 3.], [0., 1., 0.]).is_err());
    let curve = Curve {
        times: [0., 1.],
        values: [0., 240.],
        interpolator: 1,
        tangents_present: false,
    };
    assert!(
        curve
            .sample(
                0.5,
                CurveContext {
                    direct_scalar_no_cache: false,
                    unbounded: true
                }
            )
            .is_err()
    );
}
#[test]
#[ignore = "requires preserved local original corpus"]
fn original_container_programs_match() {
    let bytes=fs::read(root().join(".local/extracted/data/hd/vfx/particles/missiles/ice_bolt/fx_ice_projectile_bolt_fr_a.particles")).unwrap();
    let model = d2r_particles::pkb::read(&bytes).unwrap();
    assert_eq!(model.objects.len(), 2086);
    let layer = model.object(0x23).unwrap();
    let backends = layer.field("BlobCache_Backends").unwrap().words().unwrap();
    let mut scopes = 0;
    for uid in backends {
        let program = model.program(uid).unwrap();
        if program.code.len() == 547 {
            assert_eq!(
                program.code,
                fs::read(root().join("artifacts/rust-migration192/particles/original-program.bin"))
                    .unwrap()
            );
            let v = vm();
            assert_eq!(program.constants, v.constants);
            assert_eq!(program.functions[13], "samplerCurve1:sample_float");
            assert_eq!(program.externals[1].name, "ParticleContextI");
            assert_eq!(program.externals[10].name, "effect.dt");
            scopes += 1;
        }
    }
    assert_eq!(scopes, 2);
}
#[test]
#[ignore = "requires preserved local original corpus"]
fn source_api_matches() {
    let bytes = fs::read(
        root()
            .join(".local/extracted")
            .join(d2r_particles::profile::ICE_BOLT_PATH),
    )
    .unwrap();
    let source = d2r_assets::source::AssetBytes::new(d2r_particles::profile::ICE_BOLT_PATH, bytes);
    let prefix = d2r_particles::profile::IceBoltPrefix::read(&source).unwrap();
    let context = CurveContext {
        direct_scalar_no_cache: true,
        unbounded: true,
    };
    let actual = prefix.execute(1. / 60., context, None).unwrap();
    assert_eq!(actual.next_unsupported_offset, 157);
    let (f, owner) = frame("artifacts/macos-port187/source19/contexts-final19/identity-s0-o0.txt");
    let mut registry = Registry::default();
    let ticket = registry.publish(f).unwrap();
    let actual = prefix
        .execute(1. / 60., context, Some((&registry, ticket, owner)))
        .unwrap();
    assert_eq!(actual.next_unsupported_offset, 217);
    assert_eq!(actual.orientation_bits, Some([0, 1065353216, 0, 0]));
}
#[test]
#[ignore = "requires preserved local original corpus"]
fn source_api_all_prefixes_match() {
    let bytes = fs::read(
        root()
            .join(".local/extracted")
            .join(d2r_particles::profile::ICE_BOLT_PATH),
    )
    .unwrap();
    let source = d2r_assets::source::AssetBytes::new(d2r_particles::profile::ICE_BOLT_PATH, bytes);
    let prefix = d2r_particles::profile::IceBoltPrefix::read(&source).unwrap();
    let context = CurveContext {
        direct_scalar_no_cache: true,
        unbounded: true,
    };
    let references = json("artifacts/macos-port187/source18/final-extracted02/curve-prefix.json");
    for case in references["cases"].as_array().unwrap() {
        let receipt = prefix
            .execute(
                f32::from_bits(case["explicit_host_dt_bits"].as_u64().unwrap() as u32),
                context,
                None,
            )
            .unwrap();
        assert_eq!(
            receipt.age_bits,
            case["produced_age_bits"].as_u64().unwrap() as u32
        );
        assert_eq!(
            receipt.curve_bits,
            case["produced_curve_bits"].as_u64().unwrap() as u32
        );
        assert_eq!(
            serde_json::to_value(receipt.rotation_bits).unwrap(),
            case["produced_rotation_register_bits"]
        );
        assert_eq!(receipt.next_unsupported_offset, 157);
    }
    let mut count = 0;
    for e in fs::read_dir(root().join("artifacts/macos-port187/source19/prefix-final19")).unwrap() {
        let e = e.unwrap();
        let name = e.file_name().to_string_lossy().to_string();
        let reference: Json =
            serde_json::from_slice(&fs::read(e.path().join("context-prefix.json")).unwrap())
                .unwrap();
        let case = &reference["case"];
        let text = fs::read_to_string(root().join(format!(
            "artifacts/macos-port187/source19/contexts-final19/{name}.txt"
        )))
        .unwrap();
        let (frame, owner) = Frame::parse_explicit(&text).unwrap();
        let mut registry = Registry::default();
        let ticket = registry.publish(frame).unwrap();
        let receipt = prefix
            .execute(
                f32::from_bits(case["explicit_host_dt_bits"].as_u64().unwrap() as u32),
                context,
                Some((&registry, ticket, owner)),
            )
            .unwrap();
        assert_eq!(
            serde_json::to_value(receipt.forward_up_bits).unwrap(),
            case["forward_up_result_bits"]
        );
        assert_eq!(
            serde_json::to_value(receipt.orientation_bits).unwrap(),
            case["orientation_result_bits"]
        );
        assert_eq!(
            receipt.instructions_traversed,
            case["source_instructions_traversed"].as_u64().unwrap() as usize
        );
        assert_eq!(
            receipt.next_unsupported_offset,
            case["next_unexecuted_offset"].as_u64().unwrap() as usize
        );
        count += 1;
    }
    assert_eq!(count, 36);
}
#[test]
#[ignore = "requires preserved local original corpus"]
fn vfx76_matches_original_bridge() {
    let bytes =
        fs::read(root().join("artifacts/macos-port187/source08/fixture02/vertices76.bin")).unwrap();
    assert_eq!(bytes.len(), 209 * 76);
    for chunk in bytes.chunks_exact(76) {
        let v = d2r_particles::packing::VfxVertex::from_le_bytes(chunk.try_into().unwrap());
        assert_eq!(v.to_le_bytes().as_slice(), chunk);
    }
}
#[test]
#[ignore = "requires preserved local original corpus"]
fn append_matches_112_retained_cases() {
    use d2r_particles::events::*;
    let reference =
        json("artifacts/macos-port187/source16/final-extracted04/native-append-controls.json");
    let mut count = 0;
    for case in reference["cases"].as_array().unwrap() {
        let kind = case["kind"].as_str().unwrap();
        let fill = case["fill"].as_u64().unwrap() as u8;
        let order = case["reversedRegistry"].as_bool().unwrap();
        let (name_b, name_p, key_b, key_p) = if order {
            (0xfedcba98u32, 0x89abcdefu32, u32::MAX, 0)
        } else {
            (0x13579bdf, 0x2468ace0, 37, 91)
        };
        let mut baked = vec![fill; 88];
        let mut payload = vec![fill; 32];
        for (offset, value) in [
            (0, 3u32),
            (
                4,
                if kind == "disabledHeader" {
                    0
                } else {
                    0xaabbccdd
                },
            ),
            (8, 0x10203040),
            (12, 0x80fe0101),
        ] {
            baked[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        for (offset, value) in [
            (0, u32::MAX),
            (4, 0x01020304u32),
            (8, 0x89abcdef),
            (12, 0xfedcba98),
        ] {
            payload[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        let before = baked.clone();
        let mut rows = vec![
            Row {
                active: false,
                name: name_b,
                key: key_b,
                data: baked.clone(),
                address: 0x2205000,
            },
            Row {
                active: true,
                name: name_b ^ 0x80000000,
                key: key_b,
                data: baked.clone(),
                address: 0x2205000,
            },
            Row {
                active: kind != "inactiveBaked",
                name: name_b ^ u32::from(kind == "wrongBakedName"),
                key: key_b ^ u32::from(kind == "wrongBakedKey"),
                data: baked,
                address: 0x2205000,
            },
            Row {
                active: kind != "inactivePayload",
                name: name_p ^ u32::from(kind == "wrongPayloadName"),
                key: key_p ^ u32::from(kind == "wrongPayloadKey"),
                data: payload.clone(),
                address: 0x2206000,
            },
        ];
        if order {
            rows.reverse();
        }
        let index = case["index"].as_u64().unwrap() as u32;
        let alias = kind == "alias";
        let mut output = if alias { key_b } else { 0xdeadbeefu32 }.to_le_bytes();
        let list = if kind == "emptyRegistry" {
            &mut rows[..0]
        } else {
            &mut rows[..]
        };
        let result = append(
            AppendContext {
                wrapper_present: kind != "noFrameWrapper",
                compiled_storage_present: kind != "noCompiledStorage",
                event_count: 3,
                rows: list,
                baked_name: name_b,
                payload_name: name_p,
            },
            AppendInput {
                event_index: case["eventIndex"].as_u64().unwrap() as u32,
                baked_key: key_b,
                payload_key: key_p,
                index,
                alias,
            },
            &mut output,
        )
        .unwrap();
        assert_eq!(
            result.descriptor_written,
            case["descriptorWritten"].as_bool().unwrap()
        );
        assert_eq!(
            u32::from_le_bytes(output),
            case["outputWord"].as_u64().unwrap() as u32
        );
        let target = if order { &rows[1].data } else { &rows[2].data };
        let descriptor = if index < 3 {
            target[16 + index as usize * 24..16 + index as usize * 24 + 24].to_vec()
        } else {
            vec![fill; 24]
        };
        assert_eq!(descriptor, unhex(case["descriptorHex"].as_str().unwrap()));
        for k in 0..88 {
            if !result.descriptor_written
                || k < 16 + index as usize * 24
                || k >= 16 + index as usize * 24 + 20
            {
                assert_eq!(target[k], before[k]);
            }
        }
        assert_eq!(if order { &rows[0].data } else { &rows[3].data }, &payload);
        count += 1;
    }
    assert_eq!(count, 112);
}
#[test]
#[ignore = "requires preserved local original corpus"]
fn six_orientation_controls_match() {
    let reference = json("artifacts/macos-port187/source19/controls-final19.json");
    for case in reference["orientation"]["cases"].as_array().unwrap() {
        let f = std::array::from_fn(|i| case["forward"][i].as_f64().unwrap() as f32);
        let u = std::array::from_fn(|i| case["up"][i].as_f64().unwrap() as f32);
        let q = orientation_forward_up(case["selector"].as_u64().unwrap() as u32, f, u).unwrap();
        assert_eq!(
            serde_json::to_value(q.map(f32::to_bits)).unwrap(),
            case["result_bits"]
        );
    }
}
#[test]
fn missing_context_never_defaults() {
    let good = Frame {
        selector: Some(0),
        history_alpha: Some(0.),
        history_alpha_stride: Some(0),
        varying_owner_stream: true,
        admitted_noninterpolated_contract: true,
        owners: BTreeMap::from([(
            37,
            [
                [1., 2., 3., 4.],
                [5., 6., 7., 8.],
                [9., 10., 11., 12.],
                [13., 14., 15., 16.],
            ],
        )]),
    };
    for kind in 0..8 {
        let mut bad = good.clone();
        let mut owner = 37;
        match kind {
            0 => bad.selector = None,
            1 => bad.history_alpha = None,
            2 => bad.history_alpha = Some(0.5),
            3 => bad.history_alpha_stride = None,
            4 => bad.history_alpha_stride = Some(4),
            5 => bad.varying_owner_stream = false,
            6 => bad.admitted_noninterpolated_contract = false,
            _ => owner = 38,
        }
        assert!(bad.evaluate(owner, Axis::Forward).is_err());
    }
    let mut registry = Registry::default();
    let ticket = registry.publish(good).unwrap();
    let held = registry.acquire(ticket).unwrap();
    registry.revoke(ticket).unwrap();
    assert!(registry.acquire(ticket).is_err());
    held.evaluate(37, Axis::Forward).unwrap();
    for (f, u) in [
        ([1., 2., 3.], [0., 1., 0.]),
        ([0., 0., -0.000001], [0., 1., 0.]),
        ([0., 0., -1.], [1., 0., 0.]),
    ] {
        assert!(orientation_forward_up(0, f, u).is_err());
    }
    assert!(orientation_forward_up(1, [0., 0., -1.], [0., 1., 0.]).is_err());
}
#[test]
#[ignore = "requires preserved local original corpus"]
fn retained_typed_slices_match() {
    use d2r_particles::profile::*;
    let bytes = fs::read(root().join(".local/extracted").join(ICE_BOLT_PATH)).unwrap();
    let source = d2r_assets::source::AssetBytes::new(ICE_BOLT_PATH, bytes);
    let prefix = IceBoltPrefix::read(&source).unwrap();
    let capability = SliceCapability {
        exact_original_profile: true,
    };
    let absent = SliceCapability {
        exact_original_profile: false,
    };
    let v = json("artifacts/macos-port187/source15/final-init08/visibility-slice.json");
    assert_eq!(
        prefix.visibility_slice(capability, Some(false)).unwrap(),
        v["explicit_host_false_bits"].as_u64().unwrap() as u32
    );
    assert_eq!(
        prefix.visibility_slice(capability, Some(true)).unwrap(),
        v["explicit_host_true_bits"].as_u64().unwrap() as u32
    );
    assert!(prefix.visibility_slice(capability, None).is_err());
    assert!(prefix.visibility_slice(absent, Some(true)).is_err());
    let t = json("artifacts/macos-port187/source15/final-init08/empty-transform-slice.json");
    let context = EmptyTransformContext {
        payload_absent: true,
        owner_handle_stream_absent: true,
    };
    assert_eq!(
        serde_json::to_value(
            prefix
                .empty_transform_slice(capability, Some(context))
                .unwrap()
        )
        .unwrap(),
        t["actual_output_words"]
    );
    for (p, o) in [(false, false), (false, true), (true, false)] {
        assert!(
            prefix
                .empty_transform_slice(
                    capability,
                    Some(EmptyTransformContext {
                        payload_absent: p,
                        owner_handle_stream_absent: o
                    })
                )
                .is_err()
        );
    }
    assert!(prefix.empty_transform_slice(capability, None).is_err());
    assert!(prefix.empty_transform_slice(absent, Some(context)).is_err());
}
