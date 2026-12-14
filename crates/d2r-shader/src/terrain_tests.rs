use crate::{
    terrain::{self, DrawParameters, OriginalTerrainStage as S},
    terrain_compose, terrain_tokens,
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
fn sources() -> terrain::TerrainSources {
    let root = PathBuf::from(
        std::env::var_os("D2R_TERRAIN_SOURCE").expect("explicit original Terrain source root"),
    );
    terrain::TerrainSources::load(|p| Ok(fs::read(root.join(p))?)).unwrap()
}
#[test]
fn original_four_stage_identity_and_no_fake_graphics_relabel() {
    let stages = S::ALL;
    assert_eq!(stages.map(|s| s.name()), ["vs", "hs", "ds", "ps"]);
    for stage in stages {
        let p = terrain::profile(stage);
        assert_eq!(p.offset, 236);
        assert_eq!(p.resource_bytes, p.offset + p.byte_count);
        assert_eq!(p.dxbc_sha256.len(), 64);
    }
    let p = terrain::fragment_profile();
    assert!(terrain::is_fragment(&p));
    assert_eq!(p.stage, crate::compiler::Stage::Fragment);
    let mut bad = p;
    bad.identity.push_str("-other");
    assert!(!terrain::is_fragment(&bad));
    assert!(!terrain::GeometryAbi::exact().native_domain_bits_or_cycle_proved);
}
#[test]
fn malformed_original_chunks_are_bounded_and_never_panic() {
    for n in 0..512 {
        let r = std::panic::catch_unwind(|| terrain_tokens::chunks(&vec![0; n]));
        assert!(matches!(r, Ok(Err(_))));
    }
    let mut b = vec![0; 32];
    b[..4].copy_from_slice(b"DXBC");
    b[24..28].copy_from_slice(&32u32.to_le_bytes());
    b[28..32].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(terrain_tokens::chunks(&b).is_err());
}
#[test]
fn explicit_storage_ranges_preserve_signed_bases_and_nonzero_first_vertex() {
    let mut d = DrawParameters {
        vertex_word_base: 7,
        index_word_base: 2,
        first_index: 1,
        generated_first_vertex: 19,
        domain_word_base: 3,
        source_base_vertex: -1,
        vertex_count: 3,
        generated_vertex_count: 3,
    };
    let vertices = vec![0; 28 + 3 * 28];
    let mut indices = vec![0; 6 * 4];
    for (n, value) in [1u32, 3, 2].into_iter().enumerate() {
        indices[(n + 3) * 4..(n + 4) * 4].copy_from_slice(&value.to_le_bytes());
    }
    let domains = vec![0; 12 + 3 * 12];
    d.validate_ranges(&vertices, &indices, &domains).unwrap();
    assert_eq!(
        u32::from_le_bytes(d.uniform_bytes()[12..16].try_into().unwrap()),
        19
    );
    d.generated_first_vertex = u32::MAX;
    assert!(d.validate_ranges(&vertices, &indices, &domains).is_err());
    d.generated_first_vertex = 19;
    d.source_base_vertex = -2;
    assert!(d.validate_ranges(&vertices, &indices, &domains).is_err());
    d.source_base_vertex = -1;
    assert!(
        d.validate_ranges(&vertices[..vertices.len() - 1], &indices, &domains)
            .is_err()
    );
    assert!(
        d.validate_ranges(&vertices, &indices, &domains[..domains.len() - 4])
            .is_err()
    );
    d.generated_vertex_count = 2;
    assert!(d.validate_ranges(&vertices, &indices, &domains).is_err());
}
fn cert_leaf(v: &terrain_compose::Leaf) -> Value {
    use terrain_compose::Leaf::*;
    match v {
        Node(n) if *n < 339 => json!(["node", format!("VS{}:{}", n / 113, n % 113)]),
        Node(n) => json!(["node", format!("DS:{}", n - 339)]),
        Literal(n) => json!(["literal32", n]),
        ControlInput {
            point,
            register,
            lane,
        } => json!(["raw_control_point", point, register, lane]),
        Constant { bank, row, lane } => json!(["cb", bank, row, lane]),
        Domain(n) => json!(["unresolved_domain_float32_bits", n]),
    }
}
#[test]
#[ignore = "requires actual original four-stage resources and independent402-node source certificate"]
fn actual_typed_composition_matches_all_source_nodes_and_outputs() {
    let s = sources();
    let t = terrain::inspect(&s).unwrap();
    let g = terrain_compose::graph(&t).unwrap();
    let cert: Value = serde_json::from_slice(
        &fs::read(std::env::var_os("D2R_TERRAIN_CERT").expect("independent source certificate"))
            .unwrap(),
    )
    .unwrap();
    let rows = cert["graph"]["nodes"].as_array().unwrap();
    assert_eq!(g.nodes.len(), rows.len());
    for (n, original) in g.nodes.iter().zip(rows) {
        let op = match n.op {
            terrain::Op::Add => "ADD",
            terrain::Op::Exp2 => "EXP",
            terrain::Op::Mad => "MAD",
            terrain::Op::Move => "MOV",
            terrain::Op::Multiply => "MUL",
        };
        assert_eq!(original["opcode"], op);
        assert_eq!(original["source_instruction"], n.source_instruction);
        assert_eq!(original["source_lane"], n.destination_lane);
        assert_eq!(
            original["operands"],
            json!(n.operands.iter().map(cert_leaf).collect::<Vec<_>>())
        );
    }
    assert_eq!(
        cert["graph"]["outputs"],
        json!(
            g.outputs
                .iter()
                .map(|r| r.iter().map(cert_leaf).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        )
    );
    let (a, b) = terrain::compose(&s).unwrap();
    let (a2, b2) = terrain::compose(&s).unwrap();
    assert_eq!(b, b2);
    assert_eq!(a.wgsl, a2.wgsl);
    assert_eq!(a.projection.len(), 402);
    assert_eq!(a.graph.outputs.iter().map(Vec::len).sum::<usize>(), 21);
    let (_, ops) = crate::lower::parse(&b).unwrap();
    for p in &a.projection {
        let i = ops
            .iter()
            .find(|x| x.args.get(1) == Some(&p.result_id) && x.op == p.opcode)
            .unwrap();
        let expected = if let Some(ext) = p.ext_opcode {
            let mut v = vec![i.args[2], ext];
            v.extend(&p.operand_ids);
            v
        } else {
            p.operand_ids.clone()
        };
        assert_eq!(i.args[2..], expected);
    }
    let m = naga::front::wgsl::parse_str(&a.wgsl).unwrap();
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&m)
    .unwrap();
    assert!(!a.automatic_native_domain_producer_supported);
    assert!(!a.native_numerical_or_raster_parity_proved);
    assert!(!ops.iter().any(|x| x.op == 17 && x.args == [3])); // no Tessellation capability hidden in a VS label
}
#[test]
#[ignore = "requires original sources; unknown source/permutation never accepted"]
fn actual_source_tampering_and_unproved_factor_domains_reject() {
    let root = PathBuf::from(std::env::var_os("D2R_TERRAIN_SOURCE").unwrap());
    for stage in S::ALL {
        let selected = terrain::profile(stage).path;
        assert!(
            terrain::TerrainSources::load(|p| {
                let mut b = fs::read(root.join(p))?;
                if p == selected {
                    let n = b.len() - 1;
                    b[n] ^= 1;
                }
                Ok(b)
            })
            .is_err()
        );
    }
    let s = sources();
    let mut h = s.code(S::Hull).to_vec();
    let chunks = terrain_tokens::chunks(&h).unwrap();
    let hs = chunks.get(b"SHEX").or_else(|| chunks.get(b"SHDR")).unwrap();
    let offset = h.windows(hs.len()).position(|w| w == hs).unwrap();
    let (ins, _, _) = terrain_tokens::instructions(S::Hull, s.code(S::Hull)).unwrap();
    for n in [1usize, 2, 3, 4, 5] {
        let mut b = h.clone();
        let at = offset + ins[n].offset * 4;
        b[at + 1] ^= 8;
        assert!(terrain::hull(&b).is_err());
    }
    let at = offset + (ins[16].offset + ins[16].words.len() - 1) * 4;
    h[at..at + 4].copy_from_slice(&2f32.to_bits().to_le_bytes());
    assert!(terrain::hull(&h).is_err());
}

#[test]
#[ignore = "requires exact original source for source-bound component cache controls"]
fn composed_vertex_cache_rederives_original_program_not_self_hash() {
    let s = sources();
    let (a, b) = terrain::compose(&s).unwrap();
    let key = terrain::composed_vertex_key(&s).unwrap();
    let dir = std::env::temp_dir().join(format!(
        "d2r-terrain27-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    assert!(terrain::load_composed_vertex(&dir, &s).unwrap().is_none());
    terrain::store_composed_vertex(&dir, &s, &a, &b).unwrap();
    let path = dir.join(format!("{key}.json"));
    let initial = fs::read(&path).unwrap();
    terrain::store_composed_vertex(&dir, &s, &a, &b).unwrap();
    assert_eq!(initial, fs::read(&path).unwrap());
    let (hit, hb) = terrain::load_composed_vertex(&dir, &s).unwrap().unwrap();
    assert_eq!(hb, b);
    assert_eq!(hit.wgsl, a.wgsl);
    let mut bad = a.clone();
    assert!(bad.wgsl.contains("fma("));
    bad.wgsl = bad.wgsl.replacen("fma(", "mix(", 1);
    bad.wgsl_sha256 = crate::sha256(bad.wgsl.as_bytes());
    let m = naga::front::wgsl::parse_str(&bad.wgsl).unwrap();
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&m)
    .unwrap();
    assert!(terrain::validate_composed_vertex(&s, &bad, &b).is_err());
    assert!(terrain::store_composed_vertex(&dir, &s, &bad, &b).is_err());
    let payload = serde_json::to_vec(&json!({"key":key,"program":bad,"spirv":b})).unwrap();
    fs::write(
        &path,
        serde_json::to_vec(&json!({"payload_sha256":crate::sha256(&payload),"payload":payload}))
            .unwrap(),
    )
    .unwrap();
    assert!(terrain::load_composed_vertex(&dir, &s).is_err());
    let (h, mut ins) = crate::lower::parse(&b).unwrap();
    let p = a.projection.iter().find(|p| p.opcode == 133).unwrap();
    let i = ins
        .iter_mut()
        .find(|i| i.op == 133 && i.args.get(1) == Some(&p.result_id))
        .unwrap();
    i.op = 136;
    let mut w = h;
    for i in ins {
        i.emit(&mut w)
    }
    let changed: Vec<u8> = w.into_iter().flat_map(u32::to_le_bytes).collect();
    let canonical = crate::compiler::emit_final_spirv(&changed).unwrap();
    let mut bad = a.clone();
    bad.spirv_sha256 = crate::sha256(&changed);
    bad.wgsl = canonical.wgsl;
    bad.wgsl_sha256 = crate::sha256(bad.wgsl.as_bytes());
    assert!(terrain::validate_composed_vertex(&s, &bad, &changed).is_err());
    let mut bad = a.clone();
    bad.graph.nodes[0].operands.reverse();
    assert!(terrain::validate_composed_vertex(&s, &bad, &b).is_err());
    let _ = fs::remove_file(&path);
    let _ = fs::remove_dir(&dir);
}

#[test]
#[ignore = "requires actual owned Native08 packet/host and original translated PS"]
fn native_owned_null_buffers_and_shadow_operations_preserve_other_code() {
    let s = sources();
    let packet: std::sync::Arc<[u8]> =
        std::sync::Arc::from(fs::read(std::env::var_os("D2R_TERRAIN_PACKET").unwrap()).unwrap());
    let host: std::sync::Arc<[u8]> =
        std::sync::Arc::from(fs::read(std::env::var_os("D2R_TERRAIN_HOST").unwrap()).unwrap());
    let inputs =
        crate::terrain_pixel::NativeTerrainInputs::seal(packet.clone(), host.clone(), &s).unwrap();
    assert_eq!(inputs.summary().final_ps_image_overrides, [34, 35, 36, 37]);
    assert!(!inputs.summary().source_or_world_authority);
    assert!(
        crate::terrain_pixel::NativeTerrainInputs::seal(
            std::sync::Arc::from([0u8; 24]),
            host.clone(),
            &s
        )
        .is_err()
    );
    assert!(
        crate::terrain_pixel::NativeTerrainInputs::seal(
            packet.clone(),
            std::sync::Arc::from([0u8; 24]),
            &s
        )
        .is_err()
    );
    let raw = fs::read(std::env::var_os("D2R_TERRAIN_PIXEL").unwrap()).unwrap();
    let (out, r) = crate::terrain_pixel::lower_required_nulls(&raw, &inputs).unwrap();
    assert_eq!(r.buffers.operations.len(), 23);
    assert_eq!(r.shadow39.operations.len(), 50);
    assert!(!r.other_resource_admission);
    assert!(!r.buffers.query_results_invented);
    assert_eq!(
        r.shadow39
            .operations
            .iter()
            .filter(|x| x.original_opcode == 88)
            .count(),
        10
    );
    assert_eq!(
        r.shadow39
            .operations
            .iter()
            .filter(|x| x.original_opcode == 90)
            .count(),
        40
    );
    let numeric = |b: &[u8]| {
        crate::lower::parse(b)
            .unwrap()
            .1
            .into_iter()
            .filter(|i| matches!(i.op,12|128..=200|224..=242|245..=255))
            .map(|i| (i.op, i.args))
            .collect::<Vec<_>>()
    };
    assert_eq!(numeric(&raw), numeric(&out));
    let (_h, original) = crate::lower::parse(&raw).unwrap();
    let (_, lowered) = crate::lower::parse(&out).unwrap();
    for binding in [62, 63, 64] {
        assert!(
            original
                .iter()
                .any(|i| i.op == 71 && i.args.len() == 3 && i.args[1..] == [33, binding])
        );
        assert!(
            lowered
                .iter()
                .any(|i| i.op == 71 && i.args.len() == 3 && i.args[1..] == [33, binding])
        );
    }
    let mut wrong = raw.clone();
    let at = wrong.len() - 4;
    wrong[at] ^= 1;
    assert!(crate::terrain_pixel::lower_required_nulls(&wrong, &inputs).is_err());
}
