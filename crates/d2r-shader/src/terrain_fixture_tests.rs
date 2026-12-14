use super::*;
#[test]
fn fixture_profile_is_complete_distinct_original_pixel_tuple() {
    let p = profile();
    assert!(is_profile(&p));
    assert!(!terrain::is_fragment(&p));
    let mut old = p.clone();
    old.identity = terrain::PIXEL_PROFILE.into();
    assert_eq!(old, terrain::fragment_profile());
    for change in 0..5 {
        let mut p = p.clone();
        match change {
            0 => p.offset += 1,
            1 => p.byte_count += 1,
            2 => p.resource_bytes += 1,
            3 => p.identity.push('!'),
            _ => p.stage = Stage::Vertex,
        }
        assert!(!is_profile(&p));
    }
    for h in [RAW_SHA, BANK_SHA, PS_BANK2_SHA] {
        assert_eq!(h.len(), 64);
    }
}
#[test]
fn fixture_domain_is_not_an_asserted_current_bank_permit() {
    domain().validate().unwrap();
    let value = serde_json::to_value(domain()).unwrap();
    for (field, v) in value.as_object().unwrap() {
        if field == "stages" {
            continue;
        }
        let mut m = value.clone();
        m[field] = match v {
            serde_json::Value::String(s) => format!("{s}!").into(),
            serde_json::Value::Bool(b) => (!b).into(),
            serde_json::Value::Number(n) => (n.as_u64().unwrap() + 1).into(),
            _ => panic!("domain leaf"),
        };
        assert!(
            serde_json::from_value::<Domain>(m)
                .unwrap()
                .validate()
                .is_err(),
            "{field}"
        );
    }
    let mut d = domain();
    d.stages[0].offset += 1;
    assert!(d.validate().is_err());
    let mut m = value;
    m["unknown"] = true.into();
    assert!(serde_json::from_value::<Domain>(m).is_err());
}
#[test]
fn bank_flag_zero_alone_never_authenticates_fixture() {
    for n in [0, 1536, 43007, 43009] {
        assert!(bank_guard(&vec![0; n]).is_err());
    }
    let mut b = vec![0; 43008];
    assert!(bank_guard(&b).is_err());
    b[16 * 1536 + 320..16 * 1536 + 324].copy_from_slice(&16u32.to_le_bytes());
    assert!(bank_guard(&b).is_err());
}
#[test]
fn fixture_matching_null_and_unobserved_descriptor_fields_do_not_mix() {
    for slot in [30, 31, 32, 33, 40, 44, 45, 46, 47, 48] {
        let f = fixture(slot);
        f.validate().unwrap();
        assert_eq!(
            f.dimension,
            if slot == 33 {
                "TextureCube"
            } else if slot == 40 {
                "Texture2DArray"
            } else if slot >= 45 {
                "Texture3D"
            } else {
                "Texture2D"
            }
        );
        let value = serde_json::to_value(&f).unwrap();
        for (field, v) in value.as_object().unwrap() {
            let mut m = value.clone();
            m[field] = match v {
                serde_json::Value::String(s) => format!("{s}!").into(),
                serde_json::Value::Bool(b) => (!b).into(),
                serde_json::Value::Number(n) => (n.as_u64().unwrap() + 1).into(),
                _ => panic!("descriptor leaf"),
            };
            let m: NullSrvFixture = serde_json::from_value(m).unwrap();
            assert!(m.validate().is_err(), "{slot}/{field}");
        }
    }
}
#[test]
fn uri_only_transport_rejects_alias_literal_or_extra_string() {
    let make = |id, u: &str, extra: bool| {
        let mut w = vec![0x07230203, 0x10000, 0, 2, 0];
        let mut a = vec![id];
        a.extend(words(u));
        Instruction::new(7, a.clone()).emit(&mut w);
        if extra {
            Instruction::new(7, a).emit(&mut w)
        }
        w.into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>()
    };
    let original = make(1, OLD_URI, false);
    let changed = source_uri(&original, OLD_URI, URI).unwrap();
    assert_eq!(source_uri(&changed, URI, OLD_URI).unwrap(), original);
    for b in [
        make(2, OLD_URI, false),
        make(1, "unrelated", false),
        make(1, OLD_URI, true),
    ] {
        assert!(source_uri(&b, OLD_URI, URI).is_err());
    }
    assert!(prove_gate(&original).is_err());
}
#[test]
#[ignore = "requires authentic new Terrain36 normal source products and owned Native08 fixture"]
fn exact_terrain_source_fixture_cache_projection_and_mutants() {
    let base = std::path::PathBuf::from(std::env::var_os("D2R_TERRAIN_FIXTURE_PROBE").expect("probe"));
    let source =
        std::path::PathBuf::from(std::env::var_os("D2R_TERRAIN_SOURCE").expect("source"));
    let packet: Arc<[u8]> = Arc::from(
        std::fs::read(std::env::var_os("D2R_TERRAIN_PACKET").expect("packet")).unwrap(),
    );
    let host: Arc<[u8]> =
        Arc::from(std::fs::read(std::env::var_os("D2R_TERRAIN_HOST").expect("host")).unwrap());
    let sources = TerrainSources::load(|p| Ok(std::fs::read(source.join(p))?)).unwrap();
    let w = Inputs::seal(&sources, packet.clone(), host.clone()).unwrap();
    w.validate_consumed_banks(w.banks()).unwrap();
    assert!(Arc::ptr_eq(&w.shared_packet_bytes(), &packet));
    for offset in [0, 16 * 1536 + 320, 43007] {
        let mut b = w.banks().to_vec();
        b[offset] ^= 16;
        assert!(w.validate_consumed_banks(&b).is_err());
    }
    let mut altered = packet.to_vec();
    altered[24920] ^= 16;
    assert!(Inputs::seal(&sources, Arc::from(altered), host.clone()).is_err());
    let mut altered = host.to_vec();
    altered[0] ^= 1;
    assert!(Inputs::seal(&sources, packet, Arc::from(altered)).is_err());
    let raw = std::fs::read(base.join("pixel-translated.spv")).unwrap();
    let p: FragmentProgram =
        serde_json::from_slice(&std::fs::read(base.join("fragment-program.json")).unwrap())
            .unwrap();
    let b = std::fs::read(base.join("pixel-lowered.spv")).unwrap();
    validate(&sources, &w, &p, &b).unwrap();
    let again = convert(&raw, &sources, &w, &p.identity.compiler).unwrap();
    assert_eq!(again.1, b);
    assert_eq!(
        serde_json::to_value(again.0).unwrap(),
        serde_json::to_value(&p).unwrap()
    );
    let (specialized, r) = specialize(&raw, &w).unwrap();
    assert_eq!(r.gate.unobserved.len(), 8);
    assert_eq!(r.gate.false_reachable, 323);
    assert_eq!(
        r.unobserved
            .iter()
            .map(|r| r.transport.operations.len())
            .collect::<Vec<_>>(),
        [1, 1, 6]
    );
    assert_eq!(
        r.matching_nulls
            .iter()
            .map(|r| r.operations.len())
            .collect::<Vec<_>>(),
        [4, 4, 1, 1, 1, 1, 1]
    );
    assert!(r.unobserved.iter().all(|r| !r.native_result_observed
        && r.native_descriptor_dimension == "Texture2D"
        && r.source_dimension == "Texture2DArray"));
    assert_eq!(
        specialized,
        std::fs::read(base.join("pixel-specialized.spv")).unwrap()
    );
    let canonical = source_uri(&raw, URI, OLD_URI).unwrap();
    for change in 0..5 {
        let (mut head, mut instructions) = parse(&canonical).unwrap();
        match change {
            0 => {
                instructions
                    .iter_mut()
                    .find(|i| i.op == 199 && i.args.get(1) == Some(&504))
                    .unwrap()
                    .op = 197
            }
            1 => instructions
                .iter_mut()
                .find(|i| i.op == 250 && i.args == [511, 514, 513])
                .unwrap()
                .args
                .swap(1, 2),
            2 => {
                instructions
                    .iter_mut()
                    .find(|i| i.op == 43 && i.args.get(1) == Some(&498))
                    .unwrap()
                    .args[2] = 21
            }
            3 => {
                instructions
                    .iter_mut()
                    .find(|i| i.op == 71 && i.args == [56, 33, 2])
                    .unwrap()
                    .args[2] = 3
            }
            _ => {
                instructions
                    .iter_mut()
                    .find(|i| i.op == 171 && i.args.get(1) == Some(&511))
                    .unwrap()
                    .op = 170
            }
        }
        for i in instructions {
            i.emit(&mut head)
        }
        let mutated: Vec<u8> = head.into_iter().flat_map(u32::to_le_bytes).collect();
        assert!(
            prove_gate_structure(&mutated).is_err(),
            "gate mutant{change}"
        );
    }
    let (required, _) = terrain_pixel::lower_required_nulls(&canonical, &w.native).unwrap();
    let restored = source_uri(&required, OLD_URI, URI).unwrap();
    assert!(crate::null_srv::lower_checked(&restored, &fixture(30)).is_err()); // wrong dimension NEVER native zero
    // The actual original uint32 payload85 collides with t32's variable85.
    // Exercise the shared role classifier after the first two exact removals.
    let (before, _) =
        crate::null_srv::lower_terrain_unobserved(&restored, &fixture(30), &w).unwrap();
    let (before, _) =
        crate::null_srv::lower_terrain_unobserved(&before, &fixture(31), &w).unwrap();
    let (after, _) =
        crate::null_srv::lower_terrain_unobserved(&before, &fixture(32), &w).unwrap();
    let (_, actual) = parse(&after).unwrap();
    assert!(
        actual
            .iter()
            .any(|i| i.op == 43 && i.args == [36, 10076, 85])
    );
    // One definite Float32 literal collision is also legal. No new result is used.
    let (mut head, mut ins) = parse(&before).unwrap();
    let fresh = head[3];
    head[3] += 1;
    let first = ins.iter().position(|i| i.op == 54).unwrap();
    ins.insert(first, Instruction::new(43, vec![5, fresh, 85]));
    for i in ins {
        i.emit(&mut head)
    }
    let positive: Vec<u8> = head.into_iter().flat_map(u32::to_le_bytes).collect();
    assert!(crate::null_srv::lower_terrain_unobserved(&positive, &fixture(32), &w).is_ok());
    for mode in 0..7 {
        let (mut head, mut ins) = parse(&before).unwrap();
        let n = ins
            .iter()
            .position(|i| i.op == 43 && i.args == [36, 10076, 85])
            .unwrap();
        match mode {
            0 => ins[n].args[0] = 85, // actual result-type ID collision
            1 => ins[n].args[1] = 85, // actual result ID collision
            2 => ins[n] = Instruction::new(44, vec![6, 10076, 85, 85, 85, 85]), // constituents are IDs
            3 => ins[n].args.push(0), // malformed32-bit payload count
            4 => {
                let id = head[3];
                head[3] += 1;
                ins[n].args[0] = id;
                ins.insert(n, Instruction::new(21, vec![id, 64, 0]));
            }
            5 => {
                let id = head[3];
                head[3] += 1;
                ins[n].args[0] = id;
            } // unknown type
            _ => {
                let id = head[3];
                head[3] += 1;
                ins.insert(n, Instruction::new(83, vec![36, id, 85]));
            } // true alias escape
        }
        for i in ins {
            i.emit(&mut head)
        }
        let negative: Vec<u8> = head.into_iter().flat_map(u32::to_le_bytes).collect();
        assert!(
            crate::null_srv::lower_terrain_unobserved(&negative, &fixture(32), &w).is_err(),
            "constant role mutant{mode}"
        );
    }
    for n in 0..128 {
        let mut m = raw.clone();
        m[n % raw.len()] ^= 1;
        assert!(specialize(&m, &w).is_err());
    }
    let mut p_bad = p.clone();
    p_bad.lowering.gate.false_edge = 514;
    assert!(validate(&sources, &w, &p_bad, &b).is_err());
    let mut p_bad = p.clone();
    p_bad.lowering.unobserved[0].native_result_observed = true;
    assert!(validate(&sources, &w, &p_bad, &b).is_err());
    let mut p_bad = p.clone();
    p_bad.lowering.unobserved[0].transport.operations[0].original_result_id += 1;
    assert!(validate(&sources, &w, &p_bad, &b).is_err());
    let mut p_bad = p.clone();
    p_bad.lowering.raw_spirv[24] ^= 1;
    p_bad.lowering.input_sha256 = sha256(&p_bad.lowering.raw_spirv);
    assert!(validate(&sources, &w, &p_bad, &b).is_err());
    let mut p_bad = p.clone();
    p_bad.identity.domain.consumed_flag_word = 16;
    assert!(p_bad.identity.key().is_err());
    let mut p_bad = p.clone();
    p_bad.identity.source.identity = terrain::PIXEL_PROFILE.into();
    assert!(p_bad.identity.key().is_err());
    let mut p_bad = p.clone();
    p_bad.shader.wgsl =
        p_bad
            .shader
            .wgsl
            .replacen("return FragmentOutput(", "return FragmentOutput(-", 1);
    assert_ne!(p_bad.shader.wgsl, p.shader.wgsl);
    let m = naga::front::wgsl::parse_str(&p_bad.shader.wgsl).unwrap();
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&m)
    .unwrap();
    p_bad.shader.wgsl_sha256 = sha256(p_bad.shader.wgsl.as_bytes());
    assert!(validate(&sources, &w, &p_bad, &b).is_err());
    let (mut h, mut ins) = parse(&b).unwrap();
    let ty = ins
        .iter()
        .find(|i| i.op == 22 && i.args[1..] == [32])
        .unwrap()
        .args[0];
    let c = ins
        .iter_mut()
        .find(|i| i.op == 43 && i.args.len() == 3 && i.args[0] == ty && i.args[2] == 0x3f800000)
        .unwrap();
    c.args[2] = 0x40000000;
    for i in ins {
        i.emit(&mut h)
    }
    let mutant: Vec<u8> = h.into_iter().flat_map(u32::to_le_bytes).collect();
    let mut p_bad = p.clone();
    p_bad.shader.wgsl = compiler::emit_final_spirv(&mutant).unwrap().wgsl;
    p_bad.shader.wgsl_sha256 = sha256(p_bad.shader.wgsl.as_bytes());
    p_bad.shader.lowered_sha256 = sha256(&mutant);
    assert!(validate(&sources, &w, &p_bad, &mutant).is_err());
    let generic = crate::cache::CacheIdentity::original_wgsl(
        &profile(),
        &p.identity.compiler,
        &raw,
        &ConversionOptions {
            r32_uint_bindings: vec![],
            draw_base_instance: None,
            triangle_list_only: true,
        },
    );
    assert!(generic.key().is_err()); // typed fixture reconstruction is mandatory
    let ep = &p.shader.layout.entry_points[0];
    assert_eq!(ep.stage, "Fragment");
    assert_eq!(
        ep.outputs
            .iter()
            .map(|o| (o.location, o.components, o.scalar.as_str()))
            .collect::<Vec<_>>(),
        [(Some(0), 4, "Float"), (Some(1), 4, "Float")]
    );
    let cache = Path::new(&std::env::var_os("D2R_TERRAIN_FIXTURE_TEST_CACHE").expect("fresh cache"))
        .to_path_buf();
    store(&cache, &sources, &w, &p, &b).unwrap();
    store(&cache, &sources, &w, &p, &b).unwrap();
    let (loaded, bytes) = load(&cache, &sources, &w, &p.identity).unwrap().unwrap();
    validate(&sources, &w, &loaded, &bytes).unwrap();
    assert_eq!(bytes, b);
    let forged = cache.join("forged");
    std::fs::create_dir(&forged).unwrap();
    let mut changed = p.clone();
    changed.shader.wgsl =
        changed
            .shader
            .wgsl
            .replacen("return FragmentOutput(", "return FragmentOutput(-", 1);
    changed.shader.wgsl_sha256 = sha256(changed.shader.wgsl.as_bytes());
    let payload = serde_json::to_vec(&Payload {
        program: changed,
        lowered: b.clone(),
    })
    .unwrap();
    std::fs::write(
        forged.join(format!("{}.json", p.identity.key().unwrap())),
        serde_json::to_vec(&Envelope {
            payload_sha256: sha256(&payload),
            payload,
        })
        .unwrap(),
    )
    .unwrap();
    assert!(load(&forged, &sources, &w, &p.identity).is_err());
    assert!(store(&cache, &sources, &w, &p_bad, &mutant).is_err());
    let (v, vb) = terrain::compose(&sources).unwrap();
    let pair = link(&sources, &w, &v, &vb, &p, &b).unwrap();
    assert_eq!(pair.matching_varyings, 4);
    assert!(!pair.native_domain_cycle_authority);
    assert!(!pair.current_resource_or_raster_authority);
    assert!(
        !p.shader
            .layout
            .resources
            .iter()
            .any(|r| r.group == 1
                && [62, 63, 64, 65, 71, 72, 76, 77, 78, 79, 80].contains(&r.binding))
    );
}
