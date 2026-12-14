//! The original doomknight3 wrist-mesh vertex shader (vs_popcorn_uber_mesh_v, VERTEX_DISPLACEMENT,
//! DXBC 3059305c...) through the controlled SPIR-V carrier and the payload re-import (CPU).
//! Its FloatControls2 (R2) module drops four precise integer `iadd` controls from the words
//! (CARRIER_RULE870 rule 4); the payload record restores them on every re-import.
use crate::precision_carrier::prepare_spirv;

fn controls(m: &naga::Module) -> Vec<(String, naga::ArithmeticControl)> {
    let mut out: Vec<_> = m.entry_points.iter().flat_map(|e| e.function.expression_controls.iter().map(|(h, c)| (format!("{h:?} {:?}", e.function.expressions[*h]), *c)).collect::<Vec<_>>())
        .chain(m.functions.iter().flat_map(|(_, f)| f.expression_controls.iter().map(|(h, c)| (format!("{h:?} {:?}", f.expressions[*h]), *c)).collect::<Vec<_>>()))
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[test]
#[ignore = "requires D2R_WRIST_VS (original vs_popcorn_uber_mesh_v DXBC 3059305c, private)"]
fn original_wrist_mesh_vs_payload_keeps_integer_controls() {
    use sha2::Digest;
    let bytes = std::fs::read(std::env::var_os("D2R_WRIST_VS").expect("D2R_WRIST_VS")).unwrap();
    assert_eq!(format!("{:x}", sha2::Sha256::digest(&bytes)), "3059305c2a61eadc88c7e2c1a285f683afd8db582cc10a09da2e9dc10db52d84");
    let p = iridia_dxbc::lift(&bytes).unwrap();
    let a = prepare_spirv(&p, &Default::default()).unwrap();
    let r2 = a.emission_report().r2_865.clone().expect("FC2 module");
    assert_eq!(r2.dropped_integer_no_contraction.len(), 4);
    assert_eq!(r2.fp_fast_math_0x7.len(), 45);
    let payload = crate::shader_payload::ShaderPayload::controlled(&a).expect("payload identity");
    let m = payload.module().unwrap();
    assert_eq!(format!("{m:?}"), format!("{:?}", a.imported_module()));
    let plain = naga::front::spv::Frontend::new(a.words().iter().copied(), &naga::front::spv::Options { adjust_coordinate_space: false, strict_capabilities: true, block_ctx_dump_prefix: None }).parse().unwrap();
    let (full, words_only) = (controls(&m), controls(&plain));
    let restored: Vec<_> = full.iter().filter(|c| !words_only.contains(c)).collect();
    assert_eq!((full.len(), words_only.len(), restored.len()), (50, 46, 4));
    assert!(restored.iter().all(|(e, k)| *k == naga::ArithmeticControl::NoContraction && e.contains("Binary { op: Add")), "{restored:?}");
    // Final DX12 HLSL: four more precise integer adds than the words alone carry.
    let hlsl = |m: &naga::Module| {
        let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(m).unwrap();
        let mut opts = naga::back::hlsl::Options::default();
        opts.shader_model = naga::back::hlsl::ShaderModel::V6_2;
        opts.experimental_arithmetic_control_out_results = true;
        let mut text = String::new();
        naga::back::hlsl::Writer::new(&mut text, &opts, &Default::default()).write(m, &info, None).unwrap();
        text
    };
    let (t, u) = (hlsl(&m), hlsl(&plain));
    let n = |t: &str| t.matches("precise uint result = operands[0] + operands[1];").count();
    assert_eq!(n(&t), n(&u) + 4);
    assert_eq!(t.matches("precise").count(), 50);
    if let Some(out) = std::env::var_os("D2R_WRIST_OUT") {
        let out = std::path::PathBuf::from(out);
        std::fs::write(out.join("wrist909-vs.private.hlsl"), &t).unwrap();
        std::fs::write(out.join("wrist909-vs.private.spv"), a.words().iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
    }
}
