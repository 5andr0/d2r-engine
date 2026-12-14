//! grass for parts: the AlphaThreshold pairs and the stride-20 foliage pair prepared from
//! the installed shader containers (`D2R_GAME_FILES`, `D2R_CASCLIB`; CPU only).
use super::*;
use compiler::caller_projection::{map_alpha_threshold as alpha, CallerCapability, CallerProjectionReport};
use std::collections::BTreeMap;

fn installed(rel: &str, key: u32, stage: Stage) -> SourceShader {
    d2r_assets::gamefiles::require();
    let g = d2r_assets::gamefiles::active().unwrap();
    let raw = g.read(rel).unwrap_or_else(|e| panic!("{rel}: {}", e.0));
    source(rel, &raw, key, stage).unwrap()
}
fn registers(c: &CallerContract) -> Vec<(C, u32)> {
    c.resources.iter().map(|r| (r.class, r.register)).collect()
}

#[test]
fn prepass_and_caster_pairs_prepare_for_both_vertex_keys() {
    let velocity = installed(VELOCITY_PS_BIN, 1, Stage::Fragment);
    let casters = installed(CASTERS_PS_BIN, 1, Stage::Fragment);
    for key in [0, 1] {
        let vs = installed(SHADOWS_VS_BIN, key, Stage::Vertex);
        let p = prepare_prepass(&vs, &velocity, &default_target()).unwrap();
        p.validate_artifact().unwrap();
        assert_eq!(registers(&p.fragment.resource_contract().unwrap()), [(C::ConstantBuffer, 3), (C::ConstantBuffer, 4), (C::Sampler, 0), (C::ShaderResource, 10)]);
        // the caster PS lists only s0/t10 in its RDEF; the lift declares b4 from the code read
        let c = prepare_casters(&vs, &casters, &default_target()).unwrap();
        c.validate_artifact().unwrap();
        assert_eq!(registers(&c.fragment.resource_contract().unwrap()), [(C::ConstantBuffer, 4), (C::Sampler, 0), (C::ShaderResource, 10)]);
        // key 1 (COLORS) also reads b10
        let vcb: Vec<_> = registers(&p.vertex.resource_contract().unwrap());
        assert_eq!(vcb.contains(&(C::ConstantBuffer, 10)), key == 1, "{vcb:?}");
    }
    assert!(prepare_prepass(&velocity, &casters, &default_target()).is_err());
}

#[test]
fn colour_pairs_prepare_under_the_map_authority() {
    let ps = installed(COLOUR_PS_BIN, 0, Stage::Fragment);
    for key in [0, 1] {
        let vs = installed(MODELS_VS_BIN, key, Stage::Vertex);
        let c = prepare_colour(&vs, &ps, &default_target()).unwrap();
        c.pair.validate_artifact().unwrap();
        // no t41 declared, so the host NULL set is the map table without it
        assert_eq!(c.null_images, [30, 31, 32, 33, 39, 40, 44, 45, 46, 47, 48]);
        let report: CallerProjectionReport = serde_json::from_value(c.pair.fragment.manifest()["caller_projection"].clone()).unwrap();
        let mut ops = BTreeMap::<u32, usize>::new();
        for op in &report.operations {
            assert_eq!(op.source_result_semantics, "DefinedMatchedNullZero");
            *ops.entry(op.source_register).or_default() += 1;
        }
        assert_eq!(ops.into_iter().collect::<Vec<_>>(), [(30, 1), (31, 1), (32, 6), (33, 4), (39, 50), (40, 4), (44, 1), (45, 1), (46, 1), (47, 1), (48, 1)]);
        assert!(report.unread_resources.iter().all(|u| u.reason == "MatchedNull") && report.unread_resources.len() == 11);
        assert_eq!(c.receipt["profile"], alpha::PROFILE);
    }
}

#[test]
fn colour_authority_refuses_other_null_sets() {
    let vs = installed(MODELS_VS_BIN, 0, Stage::Vertex);
    let ps = installed(COLOUR_PS_BIN, 0, Stage::Fragment);
    let physical = contract(&ps, 1).unwrap();
    // a physical image or a duplicate is no host NULL slot
    assert!(alpha::MapAlphaThresholdCapability::seal(&vs, &ps, &[10, 30]).is_err());
    assert!(alpha::MapAlphaThresholdCapability::seal(&vs, &ps, &[30, 30]).is_err());
    assert!(alpha::MapAlphaThresholdCapability::seal(&ps, &vs, &[30]).is_err());
    // a slot the PS does not declare (t41) is refused by the projection
    let cap = alpha::MapAlphaThresholdCapability::seal(&vs, &ps, &MAP_NULL_IMAGES).unwrap();
    assert!(compiler::projected_caller_contract(&ps, &physical, cap.projection()).is_err());
    // a declared NULL-table image left out of the host set is refused
    let cap = alpha::MapAlphaThresholdCapability::seal(&vs, &ps, &[30, 31, 32, 33, 39, 40, 44, 45, 46, 47]).unwrap();
    let e = compiler::projected_caller_contract(&ps, &physical, cap.projection()).unwrap_err().to_string();
    assert!(e.contains("t48"), "{e}");
    // the generic constructor cannot create this profile
    assert!(CallerCapability::seal(alpha::PROFILE, vec![], None).is_err());
}

/// The colour decal receiver (alpha-cutout decals): the installed colour PS keeps t30..t32 as float 2D arrays, the
/// only reads it projects are the other typed NULLs, and a host set that splits the decal arrays is refused.
#[test]
fn colour_decal_receiver_binds_the_decal_arrays() {
    let ps = installed(COLOUR_PS_BIN, 0, Stage::Fragment);
    for key in [0, 1] {
        let vs = installed(MODELS_VS_BIN, key, Stage::Vertex);
        let c = prepare_colour_decals(&vs, &ps, &default_target()).unwrap();
        c.pair.validate_artifact().unwrap();
        assert_eq!(c.null_images, [33, 39, 40, 44, 45, 46, 47, 48]);
        assert_eq!(c.receipt["profile"], alpha::DECAL_PROFILE);
        let report: CallerProjectionReport = serde_json::from_value(c.pair.fragment.manifest()["caller_projection"].clone()).unwrap();
        let mut ops = BTreeMap::<u32, usize>::new();
        for op in &report.operations {
            assert_eq!(op.source_result_semantics, "DefinedMatchedNullZero");
            *ops.entry(op.source_register).or_default() += 1;
        }
        // the decal loop's t30 x1, t31 x1, t32 x6 samples stay live
        assert_eq!(ops.into_iter().collect::<Vec<_>>(), [(33, 4), (39, 50), (40, 4), (44, 1), (45, 1), (46, 1), (47, 1), (48, 1)]);
        assert_eq!(report.unread_resources.len(), 8);
        let decal_images: Vec<_> = c.pair.fragment.resource_contract().unwrap().resources.iter()
            .filter(|r| r.class == C::ShaderResource && (30..=32).contains(&r.register))
            .map(|r| (r.register, r.binding, r.resource.clone())).collect();
        assert_eq!(decal_images.len(), 3, "{decal_images:?}");
        for (s, binding, resource) in decal_images {
            assert_eq!(binding, 32 + s);
            // bound as declared: the source float 2D array
            let declared = c.physical_fragment.resources.iter().find(|r| r.class == C::ShaderResource && r.register == s).unwrap();
            assert_eq!(resource, declared.resource, "t{s}");
            assert!(matches!(&resource, K::Texture { arrayed: true, sample, .. } if sample == "float"), "t{s}: {resource:?}");
        }
        // the typed-NULL pair of the same sources is unchanged
        assert_eq!(prepare_colour(&vs, &ps, &default_target()).unwrap().receipt["profile"], alpha::PROFILE);
    }
    let vs = installed(MODELS_VS_BIN, 0, Stage::Vertex);
    for split in [&[31, 32, 33, 39, 40, 44, 45, 46, 47, 48][..], &[30, 33, 39, 40, 44, 45, 46, 47, 48]] {
        assert!(alpha::MapAlphaThresholdCapability::seal(&vs, &ps, split).is_err(), "{split:?}");
    }
    // the generic constructor cannot create the decal profile either
    assert!(CallerCapability::seal(alpha::DECAL_PROFILE, vec![], None).is_err());
}

/// The colour and grunge shadow receivers. Both installed PS keep t39 / t40 as depth 2D arrays (their
/// comparison reads), the only reads projected are the other typed NULLs, and a host set that splits t39 / t40 is
/// refused. The decal and shadow receivers combine.
#[test]
fn colour_shadow_receivers_bind_the_shadow_arrays() {
    const GRUNGE_PS_BIN: &str = "data/hd/shaders/ps_grunge_p.bin";
    let colour = installed(COLOUR_PS_BIN, 0, Stage::Fragment);
    let grunge = installed(GRUNGE_PS_BIN, 0, Stage::Fragment);
    let vs = installed(MODELS_VS_BIN, 0, Stage::Vertex);
    let cases = [
        (&colour, ColourVariant { decals: false, shadows: true }, vec![30, 31, 32, 33, 44, 45, 46, 47, 48], alpha::SHADOW_PROFILE),
        (&colour, ColourVariant { decals: true, shadows: true }, vec![33, 44, 45, 46, 47, 48], alpha::DECAL_SHADOW_PROFILE),
        // ps_grunge_p also declares t41 (the terrain blend height): it stays NULL
        (&grunge, ColourVariant { decals: false, shadows: true }, vec![30, 31, 32, 33, 41, 44, 45, 46, 47, 48], alpha::SHADOW_PROFILE),
        (&grunge, ColourVariant::TYPED_NULL, vec![30, 31, 32, 33, 39, 40, 41, 44, 45, 46, 47, 48], alpha::PROFILE),
    ];
    for (n, (ps, variant, nulls, profile)) in cases.into_iter().enumerate() {
        let c = prepare_colour_variant(&vs, ps, &default_target(), variant).unwrap_or_else(|e| panic!("case {n}: {e}"));
        c.pair.validate_artifact().unwrap();
        assert_eq!(c.null_images, nulls, "case {n}");
        assert_eq!(c.receipt["profile"], profile, "case {n}");
        let report: CallerProjectionReport = serde_json::from_value(c.pair.fragment.manifest()["caller_projection"].clone()).unwrap();
        let projected: std::collections::BTreeSet<u32> = report.operations.iter().map(|op| op.source_register).collect();
        assert!(projected.iter().all(|r| nulls.contains(r)), "case {n}: projected {projected:?}");
        assert_eq!(projected.contains(&39), !variant.shadows, "case {n}");
        let images: Vec<_> = c.pair.fragment.resource_contract().unwrap().resources.iter()
            .filter(|r| r.class == C::ShaderResource && (r.register == 39 || r.register == 40))
            .map(|r| (r.register, r.binding, r.resource.clone())).collect();
        assert_eq!(images.len(), 2, "case {n}: {images:?}");
        for (s, binding, resource) in images {
            assert_eq!(binding, 32 + s);
            if !variant.shadows {
                // typed NULL: the declaration stays listed as an unread matched NULL
                assert!(matches!(&resource, K::UnreadDeclaration { .. }), "case {n} t{s}: {resource:?}");
                continue;
            }
            assert!(matches!(&resource, K::Texture { arrayed: true, .. }), "case {n} t{s}: {resource:?}");
            let declared = c.physical_fragment.resources.iter().find(|r| r.class == C::ShaderResource && r.register == s).unwrap();
            assert_eq!(resource, declared.resource, "case {n} t{s}: bound as declared");
        }
        if variant.shadows {
            // the comparison sampler s6 and the PCSS point sampler s3 are live
            let samplers: Vec<u32> = c.pair.fragment.resource_contract().unwrap().resources.iter().filter(|r| r.class == C::Sampler).map(|r| r.register).collect();
            assert!(samplers.contains(&3) && samplers.contains(&6), "case {n}: {samplers:?}");
        }
    }
    // t39 / t40 split, and a bound decal array set split, are refused
    for split in [&[30, 31, 32, 33, 39, 44, 45, 46, 47, 48][..], &[30, 31, 32, 33, 40, 44, 45, 46, 47, 48], &[30, 33, 44, 45, 46, 47, 48]] {
        assert!(alpha::MapAlphaThresholdCapability::seal(&vs, &colour, split).is_err(), "{split:?}");
    }
    // the generic constructor cannot create the receiver profiles
    assert!(CallerCapability::seal(alpha::SHADOW_PROFILE, vec![], None).is_err());
    assert!(CallerCapability::seal(alpha::DECAL_SHADOW_PROFILE, vec![], None).is_err());
}

/// The source-host foliage callers (foliage_policy): VS group-0 roots, PS bank roots, host
/// grid and every declared image.
fn foliage_physical(vs_cbs: &[u32]) -> (CallerContract, CallerContract) {
    let row = |class, s: u32, group, resource| ResourceContract { class, register: s, space: 0, count: 1, group,
        binding: match class { C::ConstantBuffer => s, C::ShaderResource => 32 + s, _ => 96 + s }, resource };
    let vertex = vs_cbs.iter().map(|&s| row(C::ConstantBuffer, s, 0, K::ConstantBuffer { bound_bytes: 1536 })).collect();
    let mut f: Vec<_> = [0, 1, 2, 3, 6, 10].map(|s| row(C::ConstantBuffer, s, 1, K::ConstantBuffer { bound_bytes: 1536 })).into();
    f.extend([0, 1, 3, 4, 6, 7].map(|s| row(C::Sampler, s, 1, K::Sampler { comparison: s >= 6 })));
    f.extend([(4u32, 4u32), (5, 1024)].map(|(s, n)| row(C::ShaderResource, s, 1, K::StructuredBuffer { stride_bytes: n, view: view(1, n.into()) })));
    f.push(row(C::ShaderResource, 8, 1, K::TypedBuffer { format: "R32G32B32A32_FLOAT".into(), view: view(3, 16) }));
    for s in [10, 11, 12, 13, 30, 31, 32, 33, 34, 35, 37, 39, 40, 41, 42, 44, 45, 46, 47, 48] {
        f.push(row(C::ShaderResource, s, 1, K::Texture {
            dimension: match s { 33 | 34 => "cube", 45..=48 => "d3", _ => "d2" }.into(),
            arrayed: matches!(s, 30..=32 | 39 | 40),
            multisampled: false,
            sample: if matches!(s, 33 | 39 | 40) { "depth" } else { "float" }.into(),
        }));
    }
    (CallerContract { revision: RESOURCE_REVISION.into(), resources: vertex }, CallerContract { revision: RESOURCE_REVISION.into(), resources: f })
}

#[test]
fn foliage_pair_prepares_with_the_stride20_vertex_program() {
    use compiler::caller_projection::foliage_policy::{self as foliage, FoliageCapability};
    let ps = installed("data/hd/shaders/ps_foliage_p.bin", 1, Stage::Fragment);
    assert_eq!(ps.identity().dxbc_sha256, foliage::PS);
    for (key, hash, cbs) in [(0u32, foliage::VS20, &[0u32, 3][..]), (1, foliage::VS, &[0, 3, 10][..])] {
        let vs = installed(MODELS_VS_BIN, key, Stage::Vertex);
        assert_eq!(vs.identity().dxbc_sha256, hash);
        let (vc, pc) = foliage_physical(cbs);
        let cap = FoliageCapability::seal(&vs, &ps, foliage::fixtures(), &[0; 4]).unwrap();
        let pair = compiler::prepare_foliage_graphics(&vs, &ps, &vc, &pc, &triangle_list(), &default_target(), &cap).unwrap();
        pair.validate_artifact().unwrap();
        assert_eq!(pair.vertex.caller_contract()[foliage::RECEIPT_KEY]["vertex_dxbc_sha256"], hash);
        // the other key's vertex caller does not fit
        let (other, _) = foliage_physical(if key == 0 { &[0, 3, 10] } else { &[0, 3] });
        assert!(compiler::prepare_foliage_graphics(&vs, &ps, &other, &pc, &triangle_list(), &default_target(), &cap).is_err());
    }
}
