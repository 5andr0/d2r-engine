//! A vertex program linked to a pixel program that declares packed inputs it never reads.
//! The consumer's unread TEXCOORD1 (two float lanes in v1.zw) retypes the producer's TEXCOORD1
//! (one uint lane in o2.x, packed with TEXCOORD2 in o2.y). The rebuilt result structure must keep
//! its members apart, and a retype no consumer lane observes is no approximation note.
//! Synthetic SM5 containers only (no original shader bytes).
use crate::topology_tests::{container, vertex};
use iridia_naga as ir;

/// ps_5_0 reading only SV_Position.xy. TEXCOORD0 (v1.xy) and TEXCOORD1 (v1.zw) are declared in the
/// signature with read mask 0.
fn pixel_reading_position_only() -> iridia::Program {
    let words = vec![
        0x0000_0050, 0, // ps_5_0, length
        0x0100_086a, // dcl_globalFlags refactoringAllowed
        0x0400_2064, 0x0010_1032, 0, 1, // dcl_input_ps_siv linear noperspective v0.xy, position
        0x0300_0065, 0x0010_20f2, 0, // dcl_output o0.xyzw
        0x0500_0036, 0x0010_20f2, 0, 0x0010_1446, 0, // mov o0.xyzw, v0.xyxy
        0x0100_003e, // ret
    ];
    let bytes = container(
        &[
            ("SV_Position", 0, 1, 3, 0, 0xf, 0x3),
            ("TEXCOORD", 0, 0, 3, 1, 0x3, 0),
            ("TEXCOORD", 1, 0, 3, 1, 0xc, 0),
        ],
        &[("SV_Target", 0, 0, 3, 0, 0xf, 0)],
        words,
    );
    iridia_dxbc::lift(&bytes).expect("synthetic pixel program lifts")
}

/// The vertex entry point's result members as (name, offset, size), checked apart and in bounds.
fn result_layout(module: &ir::Module) -> Vec<(String, u32, u32)> {
    let result = module.entry_points[0].function.result.as_ref().expect("a result");
    let ir::TypeInner::Struct { members, span } = &module.types[result.ty].inner else {
        panic!("a result structure")
    };
    let mut end = 0;
    let rows = members
        .iter()
        .map(|m| {
            let size = module.types[m.ty].inner.size(module.to_ctx());
            assert!(m.offset >= end, "{:?} at {} overlaps the member before (ends {end})", m.name, m.offset);
            end = m.offset + size;
            (m.name.clone().unwrap_or_default(), m.offset, size)
        })
        .collect::<Vec<_>>();
    assert!(end <= *span, "members end at {end}, span {span}");
    rows
}

fn validate(module: &ir::Module) {
    ir::valid::Validator::new(ir::valid::ValidationFlags::all(), ir::valid::Capabilities::all())
        .validate(module)
        .unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn unread_packed_consumer_inputs_keep_the_result_members_apart() {
    let (vs, ps) = (vertex(), pixel_reading_position_only());
    let unread = ps.interface.inputs.iter().filter(|v| !v.used && v.system.is_none()).count();
    assert_eq!(unread, 2, "TEXCOORD0 and TEXCOORD1 are declared and unread");
    let pipeline = iridia::emit::Pipeline {
        bindings: crate::resource_contract::pipeline_bindings(&vs),
        feeds: Some(&ps.interface),
        ..Default::default()
    };
    let prepared = iridia::emit::prepare_module(&vs, &pipeline).expect("the unread inputs link");
    assert!(prepared.notes.is_empty(), "an unread retype is no note: {:?}", prepared.notes);
    validate(&prepared.module);
    let layout = result_layout(&prepared.module);
    assert_eq!(layout.len(), 4);
    // the controlled SPIR-V route and the WGSL route both take the pair
    let spirv = crate::precision_carrier::prepare_spirv(&vs, &pipeline).expect("controlled SPIR-V");
    // the payload read back by stock naga validates as well
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(spirv.imported_module())
        .unwrap_or_else(|e| panic!("{e:?}"));
    if let Some(dir) = std::env::var_os("D2R_IRIDIA_SPIRV_DUMP") {
        let words: Vec<u8> = spirv.words().iter().flat_map(|w| w.to_le_bytes()).collect();
        std::fs::write(std::path::Path::new(&dir).join("interface_layout881-vertex.spv"), words).unwrap();
    }
    let linked = crate::stage_link::link_pair(&vs, &ps, "triangle-strip").expect("WGSL link");
    assert!(linked.manifest.consumed.is_empty(), "the pixel program consumes no varying");
    assert!(linked.manifest.emitted_notes.is_empty());
}

#[test]
fn a_read_widened_input_is_laid_out_apart_and_still_noted() {
    // the same pair, with the consumer reading TEXCOORD1's two lanes: the retype is observable,
    // so it stays a note (the adapter refuses it), and the widened member still may not overlap
    let vs = vertex();
    let mut consumer = pixel_reading_position_only().interface;
    let texcoord1 = consumer
        .inputs
        .iter_mut()
        .find(|v| v.label.name.eq_ignore_ascii_case("TEXCOORD") && v.label.index == 1)
        .expect("TEXCOORD1");
    texcoord1.used = true;
    let pipeline = iridia::emit::Pipeline {
        bindings: crate::resource_contract::pipeline_bindings(&vs),
        feeds: Some(&consumer),
        ..Default::default()
    };
    let prepared = iridia::emit::prepare_module(&vs, &pipeline).expect("the read input links");
    assert!(
        prepared.notes.iter().any(|n| n.contains("more lanes than written")),
        "{:?}",
        prepared.notes
    );
    assert!(prepared.notes.iter().any(|n| n.contains("reinterpreted")), "{:?}", prepared.notes);
    validate(&prepared.module);
    let layout = result_layout(&prepared.module);
    let widened = layout.iter().find(|(name, ..)| name.contains("TEXCOORD1")).expect("TEXCOORD1");
    assert_eq!(widened.2, 8, "two float lanes");
    assert!(crate::precision_carrier::prepare_spirv(&vs, &pipeline)
        .unwrap_err()
        .contains("unapproved pipeline transformations"));
}

#[test]
fn a_pair_without_retypes_keeps_its_original_offsets() {
    let (vs, ps) = (vertex(), crate::topology_tests::pixel_reading_texcoord0());
    let original = result_layout(&vs.module);
    let pipeline = iridia::emit::Pipeline {
        bindings: crate::resource_contract::pipeline_bindings(&vs),
        feeds: Some(&ps.interface),
        ..Default::default()
    };
    let prepared = iridia::emit::prepare_module(&vs, &pipeline).unwrap();
    let offsets = |rows: &[(String, u32, u32)]| rows.iter().map(|r| (r.1, r.2)).collect::<Vec<_>>();
    assert_eq!(offsets(&result_layout(&prepared.module)), offsets(&original));
}
