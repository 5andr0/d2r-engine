//! Foliage23 caller profile. The unit tests use no original bytes; the pair test reads the
//! original stages from the paths in D2R_FOLIAGE_VS / D2R_FOLIAGE_PS (CPU only).
use super::*;
use crate::resource_contract::{BufferView, ResourceContract as R};

/// The physical original caller of one stage, as the source host binds it: bank roots of
/// 1536 bytes, the host grid (t4 count, t5 index grid, t8 records) and declared images.
pub(crate) fn physical(stage: Stage, t8_elements: u64) -> CallerContract {
    let group = if stage == Stage::Vertex { 0 } else { 1 };
    let mut resources = vec![];
    let mut add = |class, s: u32, resource| {
        resources.push(R { class, register: s, space: 0, count: 1, group,
            binding: match class { C::ConstantBuffer => s, C::ShaderResource => 32 + s, _ => 96 + s }, resource })
    };
    let cbs: &[u32] = if group == 0 { &[0, 3, 10] } else { &[0, 1, 2, 3, 6, 10] };
    for &s in cbs {
        add(C::ConstantBuffer, s, K::ConstantBuffer { bound_bytes: 1536 });
    }
    if group == 1 {
        for s in [0, 1, 3, 4, 6, 7] {
            add(C::Sampler, s, K::Sampler { comparison: s >= 6 });
        }
        for (s, n) in [(4u32, 4u32), (5, 1024)] {
            add(C::ShaderResource, s, K::StructuredBuffer { stride_bytes: n,
                view: BufferView { source_first_element: 0, source_num_elements: 1, source_stride_bytes: n.into(), source_resource_bytes: n.into() } });
        }
        add(C::ShaderResource, 8, K::TypedBuffer { format: "R32G32B32A32_FLOAT".into(),
            view: BufferView { source_first_element: 0, source_num_elements: t8_elements, source_stride_bytes: 16, source_resource_bytes: 16 * t8_elements } });
        for s in [10, 11, 12, 13, 30, 31, 32, 33, 34, 35, 37, 39, 40, 41, 42, 44, 45, 46, 47, 48] {
            add(C::ShaderResource, s, K::Texture {
                dimension: match s { 33 | 34 => "cube", 45..=48 => "d3", _ => "d2" }.into(),
                arrayed: matches!(s, 30..=32 | 39 | 40),
                multisampled: false,
                sample: if matches!(s, 33 | 39 | 40) { "depth" } else { "float" }.into(),
            });
        }
    }
    CallerContract { revision: RESOURCE_REVISION.into(), resources }
}

#[test]
fn source_host_null_descriptors_are_the_profile_fixtures() {
    for f in fixtures() {
        super::super::validate_fixture(PROFILE, PS, &f).unwrap();
    }
    // the host leaves t30-t32 as Texture2D NULL descriptors although the PS declares arrays
    for s in [30, 31, 32] {
        assert_eq!(fixture(s).dimension, "Texture2D");
        assert_eq!(fixture(s).array_layers, 0);
    }
    assert_eq!(fixture(33).dimension, "TextureCube");
    assert_eq!((fixture(39).dimension.as_str(), fixture(39).array_layers), ("Texture2DArray", 1));
    assert_eq!(fixture(45).dimension, "Texture3D");
    // a relabelled array, provenance or rule is not the source host's descriptor
    let mut bad = fixture(30);
    bad.dimension = "Texture2DArray".into();
    bad.array_layers = 1;
    assert!(super::super::validate_fixture(PROFILE, PS, &bad).is_err());
    let mut bad = fixture(39);
    bad.accepted_host_provenance_sha256 = "21007827dddb55b6876967ba355139956ce450442caafe9032451e0f3a0b789f".into();
    assert!(super::super::validate_fixture(PROFILE, PS, &bad).is_err());
    let mut bad = fixture(41);
    bad.rule_revision = "sourcebank45-owned-unit-null-unobserved-canonical-wgsl-v2".into();
    assert!(super::super::validate_fixture(PROFILE, PS, &bad).is_err());
}

#[test]
fn only_t39_can_leave_the_null_set_for_shadow_receivers() {
    for ps in [PS, PS0] {
        let full = fixtures_for(ps);
        assert_eq!(fixture_set(ps, &full), Some(false));
        let mut receiver = full.clone();
        receiver.retain(|f| f.binding != 32 + 39);
        assert_eq!(fixture_set(ps, &receiver), Some(true));

        // Missing t40 alone has the receiver's descriptor count but the wrong bindings.
        for mut incomplete in [full, receiver] {
            incomplete.retain(|f| f.binding != 32 + 40);
            assert_eq!(fixture_set(ps, &incomplete), None);
        }
    }
}

#[test]
fn the_generic_seal_cannot_create_the_foliage_capability() {
    let err = CallerCapability::seal(PROFILE, fixtures(), None).err().unwrap();
    assert!(err.contains("FoliageCapability::seal"), "{err}");
    // and the foliage fixtures do not seal another profile
    assert!(CallerCapability::seal("standard-rock0-sourcebank45-strict-owned-unit-v1", fixtures(), None).is_err());
}

#[test]
fn consumed_t4_gate_admits_only_point_light_counts() {
    assert_eq!(consumed_t4(&[0, 0, 0, 0]).unwrap(), [0, 0, 0, 0]);
    for points in [1u32, 5, 256] {
        assert!(consumed_t4(&(points << 6).to_le_bytes()).is_ok(), "{points}");
    }
    assert!(consumed_t4(&(257u32 << 6).to_le_bytes()).is_err(), "beyond the host grid");
    for count in [1u32, 63, 1 << 16, 1 << 24, 0x0100_0140] {
        assert!(consumed_t4(&count.to_le_bytes()).is_err(), "{count:#x}");
    }
    assert!(consumed_t4(&[0, 0, 0]).is_err());
    assert!(consumed_t4(&[0; 8]).is_err());
}

#[test]
fn operations_are_matched_null_or_unobserved_under_the_count() {
    for (slot, kind) in [(30, "gradient"), (31, "gradient"), (32, "gradient"), (33, "comparison-zero"), (40, "comparison-zero")] {
        assert_eq!(operation(slot, kind).unwrap(), "UnobservedUnderConsumedCount");
        assert_eq!(unread_reason(slot), "UnobservedSourceBranch");
    }
    for (slot, kind) in [(39, "comparison-zero"), (39, "exact"), (41, "exact"), (44, "exact"), (45, "exact"), (48, "exact")] {
        assert_eq!(operation(slot, kind).unwrap(), "DefinedMatchedNullZero");
        assert_eq!(unread_reason(slot), "MatchedNull");
    }
    // no unreviewed read family on a NULL image, and no read of a bound image
    for (slot, kind) in [(30, "exact"), (32, "bias"), (41, "gradient"), (33, "exact"), (10, "exact"), (34, "comparison-zero")] {
        assert!(operation(slot, kind).is_err(), "t{slot} {kind}");
    }
}

#[test]
fn physical_and_projected_callers_are_the_source_host_layout() {
    contract(Stage::Vertex, &physical(Stage::Vertex, 3), false).unwrap();
    let good = physical(Stage::Fragment, 3);
    contract(Stage::Fragment, &good, false).unwrap();
    contract(Stage::Fragment, &physical(Stage::Fragment, 3 * 256), false).unwrap();
    // the host t8 view holds whole 48-byte records
    for (n, bytes) in [(0, 0), (2, 32), (4, 64), (3 * 257, 16 * 3 * 257), (3, 64)] {
        let mut bad = good.clone();
        let r = bad.resources.iter_mut().find(|r| r.class == C::ShaderResource && r.register == 8).unwrap();
        if let K::TypedBuffer { view, .. } = &mut r.resource {
            view.source_num_elements = n;
            view.source_resource_bytes = bytes;
        }
        assert!(contract(Stage::Fragment, &bad, false).is_err(), "{n}");
    }
    // the declared array type stays an array even though the host NULL is 2D
    let mut bad = good.clone();
    let r = bad.resources.iter_mut().find(|r| r.class == C::ShaderResource && r.register == 30).unwrap();
    if let K::Texture { arrayed, .. } = &mut r.resource { *arrayed = false; }
    assert!(contract(Stage::Fragment, &bad, false).is_err());
    // a grid view of another extent is not the host grid
    let mut bad = good.clone();
    let r = bad.resources.iter_mut().find(|r| r.class == C::ShaderResource && r.register == 4).unwrap();
    if let K::StructuredBuffer { view, .. } = &mut r.resource { view.source_num_elements = 2; view.source_resource_bytes = 8; }
    assert!(contract(Stage::Fragment, &bad, false).is_err());
    // unread declarations only after projection, with the profile's reasons
    let projected = |reason_of: &dyn Fn(u32, C) -> Option<UnreadReason>| {
        let mut c = good.clone();
        for r in &mut c.resources {
            if let Some(reason) = reason_of(r.register, r.class) {
                r.resource = K::UnreadDeclaration { original_resource_sha256: "0".repeat(64), reason };
            }
        }
        c
    };
    let exact = |s: u32, class: C| match class {
        C::Sampler if DEAD_SAMPLERS.contains(&s) => Some(UnreadReason::UnusedProjectionDependency),
        C::ShaderResource if UNOBSERVED.contains(&s) => Some(UnreadReason::UnobservedSourceBranch),
        C::ShaderResource if NULLS.contains(&s) => Some(UnreadReason::MatchedNull),
        _ => None,
    };
    let p = projected(&exact);
    contract(Stage::Fragment, &p, true).unwrap();
    assert!(contract(Stage::Fragment, &p, false).is_err());
    let swapped = projected(&|s, class| match (s, class) {
        (30, C::ShaderResource) => Some(UnreadReason::MatchedNull),
        _ => exact(s, class),
    });
    assert!(contract(Stage::Fragment, &swapped, true).is_err(), "a mismatched NULL is never a matched NULL");
    let bound = projected(&|s, class| match (s, class) {
        (10, C::ShaderResource) => Some(UnreadReason::MatchedNull),
        _ => exact(s, class),
    });
    assert!(contract(Stage::Fragment, &bound, true).is_err(), "a bound source texture is never omitted");
}

/// The stride-20 VS (key 0) caller: group-0 constant buffers b0 and b3 only.
fn physical_vs20() -> CallerContract {
    let mut c = physical(Stage::Vertex, 3);
    c.resources.retain(|r| r.register != 10);
    c
}

#[test]
fn both_vertex_keys_are_admitted_with_their_own_constant_buffers() {
    let id = |hash: &str, bytes: u64| SourceIdentity { path: "foliage23/vertex.dxbc".into(), resource_sha256: hash.into(),
        resource_bytes: bytes, offset: 0, byte_count: bytes, dxbc_sha256: hash.into(), stage: Stage::Vertex };
    source(&id(VS, VS_BYTES)).unwrap();
    source(&id(VS20, VS20_BYTES)).unwrap();
    assert!(source(&id(VS20, VS_BYTES)).is_err());
    assert!(source(&id(PS, PS_BYTES)).is_err());
    let mut ps_as_vs = id(VS20, VS20_BYTES);
    ps_as_vs.stage = Stage::Fragment;
    assert!(source(&ps_as_vs).is_err());
    // key 1 reads b0, b3, b10; key 0 reads b0, b3; neither caller fits the other key
    vertex_contract(VS, &physical(Stage::Vertex, 3)).unwrap();
    vertex_contract(VS20, &physical_vs20()).unwrap();
    assert!(vertex_contract(VS20, &physical(Stage::Vertex, 3)).is_err());
    assert!(vertex_contract(VS, &physical_vs20()).is_err());
    assert!(vertex_contract(PS, &physical_vs20()).is_err());
    // the receipt names the sealed VS; the key-1 receipt is unchanged
    assert_eq!(receipt(VS20, PS, &[0; 4], None, false)["vertex_dxbc_sha256"], VS20);
    assert_eq!(receipt(VS, PS, &[0; 4], None, false)["vertex_dxbc_sha256"], VS);
}

#[test]
fn evidence_refuses_relabelled_profile_or_provenance() {
    let e = CallerEvidence { revision: CALLER_REVISION.into(), profile: PROFILE.into(), original_dxbc_sha256: PS.into(),
        fixtures: fixtures(), unit_consumed_t4: None, null_buffers: vec![], grants_current_host_authority: false };
    evidence(&e).unwrap();
    let mut bad = e.clone();
    bad.profile = "standard-rock0-sourcebank45-strict-owned-unit-v1".into();
    assert!(evidence(&bad).is_err());
    let mut bad = e.clone();
    bad.unit_consumed_t4 = Some([0, 0, 0, 1]);
    assert!(evidence(&bad).is_err());
    let mut bad = e;
    bad.fixtures.pop();
    assert!(evidence(&bad).is_err());
}

fn original(var: &str, stage: Stage, hash: &str, bytes: u64) -> SourceShader {
    let path = std::env::var(var).unwrap_or_else(|_| panic!("{var} names the original stage"));
    let data = std::fs::read(&path).unwrap();
    let id = SourceIdentity { path: format!("foliage23/{}", if stage == Stage::Vertex { "vertex.dxbc" } else { "pixel.dxbc" }),
        resource_sha256: hash.into(), resource_bytes: bytes, offset: 0, byte_count: bytes, dxbc_sha256: hash.into(), stage };
    crate::extract_original(&id, |_| Ok(data)).unwrap()
}
pub(crate) fn originals() -> (SourceShader, SourceShader) {
    (original("D2R_FOLIAGE_VS", Stage::Vertex, VS, VS_BYTES), original("D2R_FOLIAGE_PS", Stage::Fragment, PS, PS_BYTES))
}
pub(crate) fn target() -> crate::TargetContract {
    crate::TargetContract { revision: "d2r-iridia50-target-v1".into(), backend: "vulkan".into(), max_bind_groups: 2,
        max_bindings_per_bind_group: 128, max_uniform_buffer_binding_size: 1536, max_storage_buffer_binding_size: 1024, compute: None }
}
pub(crate) fn draw() -> crate::stage_link::DrawContract {
    crate::stage_link::DrawContract { revision: crate::stage_link::DRAW_REVISION.into(), topology: "triangle-list".into(), base_group: 0, base_binding: 127 }
}
pub(crate) fn prepare() -> crate::PreparedGraphics {
    let (vs, ps) = originals();
    let cap = FoliageCapability::seal(&vs, &ps, fixtures(), &[0; 4]).unwrap();
    crate::prepare_foliage_graphics(&vs, &ps, &physical(Stage::Vertex, 3), &physical(Stage::Fragment, 3), &draw(), &target(), &cap).unwrap()
}

#[test]
#[ignore = "original Foliage23 stages from D2R_FOLIAGE_VS/PS; CPU only"]
fn original_pair_links_under_the_source_host_profile() {
    let (vs, ps) = originals();
    // seal refusals: wrong grid count, incomplete descriptors, swapped roles
    assert!(FoliageCapability::seal(&vs, &ps, fixtures(), &0x0100_0140u32.to_le_bytes()).is_err());
    let mut short = fixtures();
    short.retain(|f| f.binding != 32 + 40);
    assert!(FoliageCapability::seal(&vs, &ps, short, &[0; 4]).is_err());
    assert!(FoliageCapability::seal(&ps, &vs, fixtures(), &[0; 4]).is_err());
    let cap = FoliageCapability::seal(&vs, &ps, fixtures(), &[0; 4]).unwrap();
    assert!(!cap.receiver());
    let mut receiver = fixtures();
    receiver.retain(|f| f.binding != 32 + 39);
    let shadow = FoliageCapability::seal(&vs, &ps, receiver, &[0; 4]).unwrap();
    assert!(shadow.receiver());
    // the profile requires its own typed capability
    let projected = crate::projected_caller_contract(&ps, &physical(Stage::Fragment, 3), cap.projection()).unwrap();
    contract(Stage::Fragment, &projected, true).unwrap();
    assert!(crate::prepare_controlled_graphics(PROFILE, &vs, &ps, &physical(Stage::Vertex, 3), &projected, &draw(), &target(), Some(cap.projection())).is_err());
    let pair = crate::prepare_foliage_graphics(&vs, &ps, &physical(Stage::Vertex, 3), &physical(Stage::Fragment, 3), &draw(), &target(), &cap).unwrap();
    pair.validate_for_profile(PROFILE, vs.identity(), ps.identity()).unwrap();
    assert_eq!(pair.vertex.payload().kind(), "controlled-spirv104");
    assert_eq!(pair.fragment.payload().kind(), "controlled-spirv104");
    assert_eq!(pair.fragment.resource_contract().unwrap(), projected);
    cached(&pair.vertex).unwrap();
    cached(&pair.fragment).unwrap();
    // every NULL image read is projected exactly once with the profile's semantics
    let report: super::super::CallerProjectionReport = serde_json::from_value(pair.fragment.manifest()["caller_projection"].clone()).unwrap();
    let mut counts = std::collections::BTreeMap::<u32, usize>::new();
    for op in &report.operations {
        assert_eq!(op.source_result_semantics, operation(op.source_register, &op.source_kind).unwrap());
        *counts.entry(op.source_register).or_default() += 1;
    }
    assert_eq!(counts.into_iter().collect::<Vec<_>>(),
        vec![(30, 1), (31, 1), (32, 6), (33, 4), (39, 50), (40, 4), (41, 1), (44, 1), (45, 1), (46, 1), (47, 1), (48, 1)]);
    // a receipt of another grid or profile does not revalidate
    let mut bad = serde_json::to_value(&pair.fragment).unwrap();
    bad["caller_contract"][RECEIPT_KEY]["consumed_t4_le"] = json!([1, 0, 0, 0]);
    let bad: PreparedShader = serde_json::from_value(bad).unwrap();
    assert!(cached(&bad).is_err());
    let mut bad = serde_json::to_value(&pair.fragment).unwrap();
    bad["caller_contract"]["profile"] = json!("standard-rock0-sourcebank45-strict-owned-unit-v1");
    let bad: PreparedShader = serde_json::from_value(bad).unwrap();
    assert!(cached(&bad).is_err());
    let mut bad = pair.clone();
    let mut value = serde_json::to_value(&bad.vertex).unwrap();
    value["caller_contract"][RECEIPT_KEY] = receipt(VS, PS, &[0, 1, 0, 0], None, false);
    bad.vertex = serde_json::from_value(value).unwrap();
    assert!(bad.validate_artifact().is_err());
    if let Some(dir) = std::env::var_os("D2R_IRIDIA_SPIRV_DUMP") {
        for (name, p) in [("foliage883-vertex.spv", &pair.vertex), ("foliage883-fragment.spv", &pair.fragment)] {
            let crate::shader_payload::ShaderPayload::ControlledSpirv { words, .. } = p.payload() else { panic!("controlled") };
            let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            std::fs::write(std::path::Path::new(&dir).join(name), bytes).unwrap();
        }
    }
}

// Unit lights. The single-cell grid lists point records (3 float4) then unit records
// (4 float4) in the t5 offset row; float4[2].w of a unit record is its shadow slot.
fn unit_grid(points: u32, slots: &[u32]) -> ([u8; 4], Vec<u8>, Vec<u8>) {
    let count = (points << 6) | ((slots.len() as u32) << 24);
    let mut t5 = vec![0u8; T5_ROW_BYTES];
    let mut t8 = vec![0u8; 16 * (3 * points as usize + 4 * slots.len())];
    for i in 0..points {
        t5[4 * i as usize..4 * i as usize + 4].copy_from_slice(&(3 * i).to_le_bytes());
    }
    for (j, slot) in slots.iter().enumerate() {
        let base = 3 * points + 4 * j as u32;
        let at = 4 * (points as usize + j);
        t5[at..at + 4].copy_from_slice(&base.to_le_bytes());
        let w = (base as usize + 2) * 16 + 12;
        t8[w..w + 4].copy_from_slice(&slot.to_le_bytes());
        // position/power, RGB/range: the original player record's power 159.155 (not read by the gate)
        t8[base as usize * 16 + 12..base as usize * 16 + 16].copy_from_slice(&159.154_94f32.to_le_bytes());
    }
    (count.to_le_bytes(), t5, t8)
}
const OUTDOOR: u32 = u32::MAX; // shadow slot -1 (original indoor flag 0)

#[test]
fn unit_records_with_a_nonzero_shadow_slot_keep_t33_unobserved() {
    let (t4, t5, t8) = unit_grid(2, &[OUTDOOR]);
    let (_, u) = consumed_units(&t4, &t5, &t8).unwrap();
    assert_eq!(u.t8_elements, 10);
    assert_eq!(u.records, vec![UnitRecord { list_index: 2, t8_base: 6, shadow_slot_bits: OUTDOOR }]);
    assert_eq!(u.t5_sha256, crate::sha256(&t5));
    // two units without points; any normal nonzero slot word skips t33
    let (t4, t5, t8) = unit_grid(0, &[OUTDOOR, 1.0f32.to_bits()]);
    assert_eq!(consumed_units(&t4, &t5, &t8).unwrap().1.records.len(), 2);
    // slot 0 (indoor point shadow) or a denormal word would sample the NULL cube
    for slot in [0, 1, 0x8000_0001] {
        let (t4, t5, t8) = unit_grid(1, &[slot]);
        assert!(consumed_units(&t4, &t5, &t8).unwrap_err().contains("NULL t33 cube"));
    }
    // decal or spot lights stay refused; a unit-light grid needs a unit
    let (t4, t5, t8) = unit_grid(1, &[OUTDOOR]);
    for extra in [1u32, 1 << 16] {
        let bad = (u32::from_le_bytes(t4) | extra).to_le_bytes();
        assert!(consumed_units(&bad, &t5, &t8).is_err());
    }
    assert!(consumed_units(&(1u32 << 6).to_le_bytes(), &t5, &t8).is_err());
    // the record must lie inside the consumed t8 view, the row must be one 1024-byte element
    assert!(consumed_units(&t4, &t5, &t8[..t8.len() - 16]).is_err());
    assert!(consumed_units(&t4, &t5[..512], &t8).is_err());
    let mut far = t5.clone();
    far[4..8].copy_from_slice(&1000u32.to_le_bytes());
    assert!(consumed_units(&t4, &far, &t8).is_err());
    // the point-only seal still refuses a unit count
    assert!(consumed_t4(&t4).is_err());
}

#[test]
fn unit_light_caller_binds_exactly_the_consumed_records() {
    let (t4, t5, t8) = unit_grid(2, &[OUTDOOR]);
    let (_, u) = consumed_units(&t4, &t5, &t8).unwrap();
    contract_with(Stage::Fragment, &physical(Stage::Fragment, u.t8_elements), false, Some(u.t8_elements)).unwrap();
    // 10 elements is no point-only layout; a different t8 view is not the consumed one
    assert!(contract(Stage::Fragment, &physical(Stage::Fragment, 10), false).is_err());
    assert!(contract_with(Stage::Fragment, &physical(Stage::Fragment, 9), false, Some(10)).is_err());
    // the receipt carries the consumed unit proof; the point-only receipt is unchanged
    let r = receipt(VS, PS, &t4, Some(&u), false);
    assert_eq!(r["unit_lights"]["records"][0]["shadow_slot_bits"], OUTDOOR);
    assert!(receipt(VS, PS, &[0; 4], None, false).get("unit_lights").is_none());
}

#[test]
#[ignore = "original Foliage23 stages from D2R_FOLIAGE_VS/PS; CPU only"]
fn original_pair_admits_outdoor_unit_lights() {
    let (vs, ps) = originals();
    let (t4, t5, t8) = unit_grid(1, &[OUTDOOR]);
    // an indoor record (slot 0) and a mismatched t8 view are refused
    let (i4, i5, i8) = unit_grid(1, &[0]);
    assert!(FoliageCapability::seal_unit_lights(&vs, &ps, fixtures(), &i4, &i5, &i8).is_err());
    let cap = FoliageCapability::seal_unit_lights(&vs, &ps, fixtures(), &t4, &t5, &t8).unwrap();
    let n = cap.unit_lights().unwrap().t8_elements;
    assert_eq!(n, 7);
    assert!(crate::prepare_foliage_graphics(&vs, &ps, &physical(Stage::Vertex, 3), &physical(Stage::Fragment, 3), &draw(), &target(), &cap).is_err());
    let pair = crate::prepare_foliage_graphics(&vs, &ps, &physical(Stage::Vertex, 3), &physical(Stage::Fragment, n), &draw(), &target(), &cap).unwrap();
    pair.validate_for_profile(PROFILE, vs.identity(), ps.identity()).unwrap();
    cached(&pair.vertex).unwrap();
    cached(&pair.fragment).unwrap();
    assert_eq!(pair.fragment.caller_contract()[RECEIPT_KEY]["unit_lights"]["records"][0]["shadow_slot_bits"], OUTDOOR);
    // the projection is the point-only one: same NULL operations and semantics
    let point_only = crate::prepare_foliage_graphics(&vs, &ps, &physical(Stage::Vertex, 3), &physical(Stage::Fragment, 3), &draw(), &target(),
        &FoliageCapability::seal(&vs, &ps, fixtures(), &[0; 4]).unwrap()).unwrap();
    assert_eq!(pair.fragment.manifest()["caller_projection"], point_only.fragment.manifest()["caller_projection"]);
    assert_eq!(pair.fragment.payload().bytes_sha256(), point_only.fragment.payload().bytes_sha256());
    // a cached receipt relabelled to slot 0 or to another record count does not revalidate
    for (key, value) in [("shadow_slot_bits", json!(0)), ("list_index", json!(0))] {
        let mut bad = serde_json::to_value(&pair.fragment).unwrap();
        bad["caller_contract"][RECEIPT_KEY]["unit_lights"]["records"][0][key] = value;
        let bad: PreparedShader = serde_json::from_value(bad).unwrap();
        assert!(cached(&bad).is_err());
    }
    let mut bad = serde_json::to_value(&pair.fragment).unwrap();
    bad["caller_contract"][RECEIPT_KEY]["consumed_t4_le"] = json!([64, 0, 0, 0]);
    let bad: PreparedShader = serde_json::from_value(bad).unwrap();
    assert!(cached(&bad).is_err());
}
