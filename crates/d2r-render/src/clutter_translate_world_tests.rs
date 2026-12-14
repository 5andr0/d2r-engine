//! grass_clutter: clutter_translate's bind-group sampler test, moved unchanged from
//! `clutter_translate::tests` because it also checks `map_clutter_draw`'s sampler choice (the
//! world host side). `installed` is a copy of the helper in clutter_translate_tests.rs.
#![allow(unused_imports)]
use crate::clutter_translate::*;
use d2r_shader_iridia as compiler;

fn installed(rel: &str) -> Vec<u8> {
    d2r_assets::gamefiles::require().read(rel).unwrap_or_else(|e| panic!("{rel}: {}", e.0))
}

/// GPU holds P5/P6 failed in create_bind_group (a comparison sampler binding received a plain
/// sampler). This builds the clutter bind group layout entries exactly as the draw pipeline does
/// (`layout_entries` over the translated pair) and checks every sampler slot: whatever the region
/// Foliage draw-0 binds at that register (a comparison sampler, a plain sampler or nothing) and
/// whether its user textures are zero views, the chosen sampler's comparison flag (read from the
/// descriptor that creates it) equals the layout's, s6/s7 included. Textures and CBs reused from
/// the Foliage draw-0 come from the same PS program (same SHA) and so carry the same declarations;
/// the VS reuses no texture.
#[cfg(feature = "map-scene")]
#[test]
fn clutter_bind_group_samplers_match_the_layout() {
    use crate::map_clutter_draw as d;
    use crate::map_foliage_gpu as g;
    use d2r_shader_iridia::resource_contract::{RegisterClass, ResourceContractKind as K};
    let (vs, ps) = (installed(VS_BIN), installed(PS_BIN));
    let ps = permutation(&ps, PS_KEY, PS_BIN).unwrap();
    assert_eq!(compiler::sha256(&ps), crate::map_foliage::PS_SHA, "clutter PS is the region Foliage PS");
    for key in [VS_KEY_PLAIN, VS_KEY_COLOUR] {
        let v = permutation(&vs, key, VS_BIN).unwrap();
        let p = translate_draw(&v, &ps, 18 * 5184).unwrap_or_else(|e| panic!("VS key {key}: {e}"));
        let draw = p.prepared.vertex.draw_transport().unwrap().map(|t| (t.group, t.binding, t.uniform_bytes, t.first_instance_offset));
        let entries = g::layout_entries(&p.vertex, &p.pixel, draw).unwrap();
        let mut checked = vec![];
        for (contract, stage, visibility) in [(&p.vertex, 0u32, wgpu::ShaderStages::VERTEX), (&p.pixel, 1, wgpu::ShaderStages::FRAGMENT)] {
            for r in contract.resources.iter().filter(|r| !matches!(r.resource, K::UnreadDeclaration { .. })) {
                let e = entries
                    .get(&r.group)
                    .and_then(|l| l.iter().find(|e| e.binding == r.binding && e.visibility == visibility))
                    .unwrap_or_else(|| panic!("VS key {key}: stage {stage} {:?} {} has no layout entry", r.class, r.register));
                match &r.resource {
                    K::Sampler { comparison } => {
                        let layout = match e.ty {
                            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison) => true,
                            wgpu::BindingType::Sampler(_) => false,
                            other => panic!("VS key {key}: s{} layout {other:?}", r.register),
                        };
                        assert_eq!(layout, *comparison, "VS key {key}: s{} layout vs contract", r.register);
                        for foliage in [None, Some(true), Some(false)] {
                            for zero_users in [true, false] {
                                let choice = d::sampler_choice(*comparison, r.register, stage, foliage, zero_users)
                                    .unwrap_or_else(|e| panic!("VS key {key}: stage {stage} s{}: {e}", r.register));
                                let bound = choice.comparison(foliage).unwrap();
                                assert_eq!(bound, layout, "VS key {key}: stage {stage} s{} foliage {foliage:?} zero users {zero_users}: {choice:?}", r.register);
                            }
                        }
                        checked.push((stage, r.register, layout));
                    }
                    K::Texture { .. } => assert_eq!(stage, 1, "VS key {key}: the clutter VS reuses no texture (t{})", r.register),
                    K::ConstantBuffer { bound_bytes } => {
                        assert!(u64::from(*bound_bytes) <= u64::from(ROOT_BYTES), "VS key {key}: stage {stage} cb{} {bound_bytes} bytes", r.register)
                    }
                    _ => assert_eq!(r.class, RegisterClass::ShaderResource),
                }
            }
        }
        println!("CLUTTER_DRAW{key}_SAMPLERS (stage, register, comparison) {checked:?}");
        for s in [6, 7] {
            assert!(checked.iter().any(|&(st, r, c)| st == 1 && r == s && c), "VS key {key}: PS comparison sampler s{s} checked");
        }
    }
}
