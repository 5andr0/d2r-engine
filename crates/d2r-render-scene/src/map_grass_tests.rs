use super::*;
use crate::map_draw::{NullKind, OriginalPrograms};

fn programs() -> std::sync::Arc<OriginalPrograms> {
    OriginalPrograms::load(d2r_assets::gamefiles::require().mirror()).unwrap()
}
fn stages() -> (Dxbc, Dxbc, Dxbc) {
    let p = programs();
    let d = |r| Dxbc::from_original(p.get(r).unwrap()).unwrap();
    (d(Program::GrassVertex), d(Program::GrassVisibilityPixel), d(Program::GrassLightingPixel))
}
/// Bank45 base pixel slot shape as map_draw builds it: typed NULL defaults, source point grid at
/// t4/t5/t8 and original texture overlays (identities here are labels only).
fn base_slots() -> Vec<Slot> {
    (0..2).flat_map(|stage| (0..64).map(move |slot| {
        let resource = match (stage, slot) {
            (1, 4 | 5 | 8) => ResourceRequirement::SourcePointGrid { packet: 0, slot },
            (1, 33 | 34 | 37 | 39 | 40) => ResourceRequirement::OriginalTexture(format!("base-t{slot}")),
            (1, 45..=48) => ResourceRequirement::TypedNull(NullKind::Texture3dFloat),
            _ => ResourceRequirement::TypedNull(NullKind::Texture2dFloat),
        };
        Slot { stage, slot, resource, original_header: None }
    })).collect()
}
fn cb(d: &Dxbc) -> Vec<(u32, u32)> { d.declarations.iter().filter_map(|d| match d { Declaration::ConstantBuffer { register, vectors } => Some((*register, *vectors)), _ => None }).collect() }

#[test]
fn original_signatures_and_declarations_match_the_reference() {
    let (vs, vis, lit) = stages();
    assert_eq!(vs.stage, ShaderStage::Vertex);
    assert_eq!(vs.inputs.iter().map(|e| e.system_value).collect::<Vec<_>>(), [system_value::VERTEX_ID, system_value::INSTANCE_ID]);
    assert_eq!(vs.outputs.len(), 6);
    assert_eq!(cb(&vs), [(3, 25), (4, 1)]);
    assert!(vs.declarations.contains(&Declaration::Resource { register: 4, dimension: ResourceDimension::Structured { stride: 160 } }));
    assert_eq!(vis.stage, ShaderStage::Pixel);
    assert_eq!(cb(&vis), [(4, 3521)]);
    assert!(vis.declarations.contains(&Declaration::Sampler { register: 1, comparison: false }));
    assert!(vis.declarations.contains(&Declaration::Resource { register: 10, dimension: ResourceDimension::Texture2dArray }));
    assert_eq!(vis.flat_registers.iter().copied().collect::<Vec<_>>(), [2]);
    assert_eq!(vis.inputs[0].rw_mask, 0, "visibility PS does not read SV_POSITION");
    assert_eq!(cb(&lit), [(10, 90), (3, 13), (0, 10), (6, 16), (1, 10), (2, 1), (4, 3521)]);
    let samplers: Vec<_> = lit.declarations.iter().filter_map(|d| match d { Declaration::Sampler { register, comparison } => Some((*register, *comparison)), _ => None }).collect();
    assert_eq!(samplers, [(0, false), (1, false), (3, false), (4, false), (6, true), (7, true)]);
    let resources: Vec<u32> = lit.declarations.iter().filter_map(|d| match d { Declaration::Resource { register, .. } => Some(*register), _ => None }).collect();
    assert_eq!(resources, [4, 5, 7, 8, 10, 11, 12, 30, 31, 32, 33, 34, 37, 39, 40, 45, 46, 47, 48]);
    for o in [opcode::SAMPLE_D, opcode::SAMPLE_C_LZ, opcode::SAMPLE_L, opcode::LD] { assert!(lit.opcodes.contains(&o)); }
    assert!(typed_null_carrier_admissible(&lit));
    assert_eq!(lit.consumed_inputs().map(|e| (e.system_value, e.rw_mask)).collect::<Vec<_>>(), [(system_value::POSITION, 0b0011)]);
}

#[test]
fn source_strip_domain_is_admitted_with_exact_state_and_reported_compiler_refusal() {
    let (vs, vis, lit) = stages();
    let a = admit_strip(&vs, &[&vis, &lit], REFERENCE_HOST_INDIRECT).unwrap();
    assert_eq!(a.primitive.topology, wgpu::PrimitiveTopology::TriangleStrip);
    assert_eq!(a.primitive.strip_index_format, None);
    assert_eq!(a.primitive.cull_mode, None);
    assert!(!a.primitive.unclipped_depth);
    assert_eq!(a.primitive.polygon_mode, wgpu::PolygonMode::Fill);
    assert_eq!((a.first_instance, a.reset_vertices_per_instance, a.indirect_stride), (0, 11, 16));
    assert_eq!(a.compiler, TOPOLOGY_REFUSAL);
}

#[test]
fn strip_domain_refuses_unproved_vertex_pixel_and_indirect_inputs() {
    let (vs, vis, lit) = stages();
    let mut ia = vs.clone();
    ia.inputs.push(SignatureElement { name: "POSITION".into(), index: 0, system_value: 0, component_type: 3, register: 2, mask: 7, rw_mask: 7 });
    assert!(admit_strip(&ia, &[&vis], REFERENCE_HOST_INDIRECT).is_err());
    let mut prim = lit.clone();
    prim.inputs.push(SignatureElement { name: "SV_PrimitiveID".into(), index: 0, system_value: system_value::PRIMITIVE_ID, component_type: 1, register: 3, mask: 1, rw_mask: 1 });
    assert!(admit_strip(&vs, &[&vis, &prim], REFERENCE_HOST_INDIRECT).is_err());
    let mut face = vis.clone();
    face.inputs.push(SignatureElement { name: "SV_IsFrontFace".into(), index: 0, system_value: system_value::IS_FRONT_FACE, component_type: 1, register: 3, mask: 1, rw_mask: 1 });
    assert!(admit_strip(&vs, &[&face], REFERENCE_HOST_INDIRECT).is_err());
    let mut other = vs.clone();
    other.sha256[0] ^= 1;
    assert!(admit_strip(&other, &[&vis], REFERENCE_HOST_INDIRECT).is_err(), "flat outputs inspected only for the exact VS");
    assert!(admit_strip(&other, &[&lit], REFERENCE_HOST_INDIRECT).is_ok(), "lighting consumes no flat varyings");
    for layout in [IndirectLayout { kind: IndirectKind::DrawIndexed, stride: 20, reset: [11, 0, 0, 0] }, IndirectLayout { stride: 20, ..REFERENCE_HOST_INDIRECT }, IndirectLayout { reset: [11, 0, 0, 1], ..REFERENCE_HOST_INDIRECT }, IndirectLayout { reset: [11, 0, 3, 0], ..REFERENCE_HOST_INDIRECT }] {
        assert!(admit_strip(&vs, &[&vis], layout).is_err());
    }
    assert!(admit_strip(&vis, &[&lit], REFERENCE_HOST_INDIRECT).is_err());
}

#[test]
fn lighting_interface_carrier_elides_only_unread_inputs() {
    let (vs, _, lit) = stages();
    let c = lighting_interface_carrier(&vs, &lit).unwrap();
    assert_eq!(c.linked_position_register, 0);
    assert_eq!(c.elided_unread_inputs, [("TEXCOORD".to_string(), 0), ("TEXCOORD".to_string(), 1)]);
    assert_eq!(c.compiler, LIGHTING_LINK_REFUSAL);
    let mut reads_uv = lit.clone();
    reads_uv.inputs[1].rw_mask = 0b11;
    assert!(lighting_interface_carrier(&vs, &reads_uv).is_err());
    let mut reads_w = lit.clone();
    reads_w.inputs[0].rw_mask = 0b1111;
    assert!(lighting_interface_carrier(&vs, &reads_w).is_err());
}

#[test]
fn visibility_and_lighting_resource_domains_are_complete_and_sized() {
    let (vs, vis, lit) = stages();
    let v = visibility_domains(&vs, &vis).unwrap();
    let doms: Vec<_> = v.entries.iter().map(|e| e.domain.clone()).collect();
    assert_eq!(doms, [Domain::BankRoot { root: 3 }, Domain::ZeroBiome256 { root: 4 }, Domain::Records, Domain::GrassConstants { root: 18 }, Domain::HostSampler { register: 1, comparison: false }, Domain::SourceAtlas]);
    let l = lighting_domains(&lit, &base_slots()).unwrap();
    assert_eq!(l.entries.len(), 7 + 6 + 19);
    let find = |r: u32| l.entries.iter().find(|e| matches!(e.declaration, Declaration::Resource { register, .. } if register == r)).unwrap().domain.clone();
    assert_eq!(find(4), Domain::LightGrid { slot: 4 });
    assert_eq!(find(8), Domain::LightGrid { slot: 8 });
    assert_eq!(find(7), Domain::Records);
    assert_eq!((find(10), find(11), find(12)), (Domain::CurrentIds, Domain::CurrentUv, Domain::SourceAtlas));
    for r in 30..=32 { assert_eq!(find(r), Domain::TypedNullZero); }
    assert_eq!(find(39), Domain::BaseView { slot: 39, original: Some("base-t39".into()) });
    assert_eq!(find(45), Domain::BaseView { slot: 45, original: None });
    let cbs: Vec<_> = l.entries.iter().filter(|e| matches!(e.declaration, Declaration::ConstantBuffer { .. })).map(|e| e.domain.clone()).collect();
    assert_eq!(cbs, [Domain::BankRoot { root: 24 }, Domain::BankRoot { root: 17 }, Domain::BankRoot { root: 14 }, Domain::BankRoot { root: 20 }, Domain::BankRoot { root: 15 }, Domain::ZeroBiome256 { root: 16 }, Domain::GrassConstants { root: 18 }]);
}

#[test]
fn domains_refuse_view_queries_oversized_banks_and_missing_slots() {
    let (vs, vis, lit) = stages();
    let mut q = lit.clone();
    q.opcodes.insert(opcode::RESINFO);
    assert!(lighting_domains(&q, &base_slots()).is_err(), "typed NULL zero texel is not a NULL view under resinfo");
    let mut big = vis.clone();
    big.declarations[0] = Declaration::ConstantBuffer { register: 4, vectors: 3522 };
    assert!(visibility_domains(&vs, &big).is_err());
    let mut bigvs = vs.clone();
    bigvs.declarations[0] = Declaration::ConstantBuffer { register: 3, vectors: 97 };
    assert!(visibility_domains(&bigvs, &vis).is_err());
    let mut stray = vis.clone();
    stray.declarations.push(Declaration::Resource { register: 11, dimension: ResourceDimension::Texture2d });
    assert!(visibility_domains(&vs, &stray).is_err());
    assert!(lighting_domains(&lit, &base_slots()[..64]).is_err(), "pixel base slots absent");
    let mut null_grid = base_slots();
    null_grid[64 + 4].resource = ResourceRequirement::TypedNull(NullKind::Structured4);
    assert!(lighting_domains(&lit, &null_grid).is_err(), "typed NULL buffer has no zero-texel carrier");
}

#[test]
fn composed_stage_domains_never_grant_a_draw() {
    let p = programs();
    let d = GrassStageDomains::from_programs(p.get(Program::GrassVertex).unwrap(), p.get(Program::GrassVisibilityPixel).unwrap(), p.get(Program::GrassLightingPixel).unwrap(), &base_slots()).unwrap();
    assert!(!d.draw_ready());
    assert_eq!(d.compiler_refusals(), [TOPOLOGY_REFUSAL, LIGHTING_LINK_REFUSAL]);
    assert!(GrassStageDomains::from_programs(p.get(Program::GrassVisibilityPixel).unwrap(), p.get(Program::GrassVertex).unwrap(), p.get(Program::GrassLightingPixel).unwrap(), &base_slots()).is_err());
    let desc = typed_null_zero_descriptor();
    assert_eq!((desc.size.width, desc.size.height, desc.size.depth_or_array_layers, desc.format), (1, 1, 1, wgpu::TextureFormat::Rgba32Float));
}

#[test]
fn container_reader_refuses_truncation_resizing_and_identity_mismatch() {
    let p = programs();
    let vs = p.get(Program::GrassVertex).unwrap();
    let bytes = vs.original_dxbc().to_vec();
    assert!(Dxbc::parse(&bytes[..bytes.len() - 4]).is_err());
    let mut resized = bytes.clone();
    resized[24] ^= 4;
    assert!(Dxbc::parse(&resized).is_err());
    let mut magic = bytes.clone();
    magic[0] = b'X';
    assert!(Dxbc::parse(&magic).is_err());
    let mut body = bytes.clone();
    let shex = body.windows(4).position(|w| w == b"SHEX").unwrap();
    body[shex + 12] ^= 0x40; // SHEX declared length
    assert!(Dxbc::parse(&body).is_err());
    let mutated = Dxbc::parse(&{ let mut b = bytes.clone(); b[60] ^= 0; b }).unwrap();
    assert_eq!(mutated.sha256, vs.sha256);
}
