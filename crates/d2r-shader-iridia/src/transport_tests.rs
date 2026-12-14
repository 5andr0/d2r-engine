//! Authored graphics transport probes; no game assets, GPU, or admission.
use crate::{shader_payload::ShaderPayload, precision_carrier::internal_spirv_options};
use iridia_naga as ir;

fn transport(text: &str, old: bool) -> (Vec<u32>, naga::Module) {
    let m = ir::front::wgsl::parse_str(text).unwrap();
    let info = ir::valid::Validator::new(
        ir::valid::ValidationFlags::all(), ir::valid::Capabilities::all(),
    ).validate(&m).unwrap();
    let options = if old {
        crate::precision_carrier::stock_debug_spirv_options()
    } else { internal_spirv_options() };
    let (words, _) = ir::back::spv::write_vec_with_report(
        &m, &info, &options, Some(&ir::back::spv::PipelineOptions {
            shader_stage: m.entry_points[0].stage, entry_point: "main".into(),
        }),
    ).unwrap();
    let payload = ShaderPayload::AuthoredSpirv { words: words.clone().into() };
    payload.validate().unwrap();
    (words, payload.module().unwrap())
}

fn operations(m: &naga::Module) -> (usize, usize) {
    let mut negate = 0;
    let mut clamp = 0;
    for f in m.functions.iter().map(|(_, f)| f)
        .chain(m.entry_points.iter().map(|e| &e.function)) {
        for (_, e) in f.expressions.iter() {
            match e {
                naga::Expression::Unary { op: naga::UnaryOperator::Negate, .. } => negate += 1,
                naga::Expression::Math { fun: naga::MathFunction::Clamp, .. } => clamp += 1,
                _ => {},
            }
        }
    }
    (negate, clamp)
}

#[test]
fn internal_graphics_transport_preserves_coordinate_and_depth_operations() {
    let mut rows = Vec::new();
    // Distinct, asymmetric coordinates prevent a symmetric fixture hiding a Y flip.
    for y in [0.625f32, -0.375f32] {
        let text = format!("@vertex fn main()->@builtin(position) vec4<f32>{{return vec4<f32>(0.25,{y},0.375,1.0);}}");
        let (old, old_module) = transport(&text, true);
        let (fixed, fixed_module) = transport(&text, false);
        assert_eq!(operations(&old_module), (1, 0));
        assert_eq!(operations(&fixed_module), (0, 0));
        rows.push(serde_json::json!({"stage":"vertex", "expected":[0.25,y,0.375,1.0], "old":old,"fixed":fixed}));
    }
    // Outside [0,1] is intentional: transport must not implement rasterization policy.
    for depth in [-0.25f32, 0.0, 0.375, 1.0, 1.25] {
        let text = format!("@fragment fn main()->@builtin(frag_depth) f32{{return {depth};}}");
        let (old, old_module) = transport(&text, true);
        let (fixed, fixed_module) = transport(&text, false);
        assert_eq!(operations(&old_module).1, 1);
        assert_eq!(operations(&fixed_module), (0, 0));
        rows.push(serde_json::json!({"stage":"fragment", "expected":[depth], "old":old,"fixed":fixed}));
    }
    if let Some(path) = std::env::var_os("D2R_TRANSPORT_WORDS") {
        std::fs::write(path, serde_json::to_vec_pretty(&rows).unwrap()).unwrap();
    }
}
