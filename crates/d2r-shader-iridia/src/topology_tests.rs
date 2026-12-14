//! Triangle-strip is a link-level topology. The stage modules, the semantic linkage and the
//! first-instance draw transport are identical to a triangle list; other topologies stay refused.
//! Synthetic SM5 containers only (no original shader bytes).
use crate::stage_link::{
    DrawContract, DRAW_REVISION, LINK_REVISION, apply_draw_contract, check_link, link_pair,
};

/// One signature element: semantic, index, system value, component type (1 uint, 3 float),
/// register, mask and the second mask byte (outputs: lanes never written; inputs: lanes read).
pub(crate) type Element<'a> = (&'a str, u32, u32, u32, u32, u8, u8);

pub(crate) fn signature(rows: &[Element]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend((rows.len() as u32).to_le_bytes());
    b.extend(8u32.to_le_bytes());
    let mut names = Vec::new();
    for (name, index, system, kind, register, mask, second) in rows {
        let at = (8 + 24 * rows.len() + names.len()) as u32;
        let packed = u32::from(*mask) | (u32::from(*second) << 8);
        for w in [at, *index, *system, *kind, *register, packed] {
            b.extend(w.to_le_bytes());
        }
        names.extend(name.as_bytes());
        names.push(0);
    }
    b.extend(names);
    while b.len() % 4 != 0 {
        b.push(0);
    }
    b
}

pub(crate) fn container(inputs: &[Element], outputs: &[Element], mut words: Vec<u32>) -> Vec<u8> {
    words[1] = words.len() as u32;
    let chunks = [
        (*b"ISGN", signature(inputs)),
        (*b"OSGN", signature(outputs)),
        (*b"SHEX", words.iter().flat_map(|w| w.to_le_bytes()).collect()),
    ];
    let mut b = b"DXBC".to_vec();
    b.extend([0; 16]);
    let len = 44 + chunks.iter().map(|(_, c)| 8 + c.len()).sum::<usize>();
    for x in [1, len as u32, 3] {
        b.extend(x.to_le_bytes());
    }
    let mut at = 44u32;
    for (_, c) in &chunks {
        b.extend(at.to_le_bytes());
        at += 8 + c.len() as u32;
    }
    for (tag, c) in chunks {
        b.extend(tag);
        b.extend((c.len() as u32).to_le_bytes());
        b.extend(c);
    }
    b
}

/// vs_5_0 reading SV_InstanceID: o0 = position, o1.xy = TEXCOORD0 (float), o2.x = TEXCOORD1
/// (uint, the instance), o2.y = TEXCOORD2 (uint). TEXCOORD1 and TEXCOORD2 share register 2.
pub(crate) fn vertex() -> iridia::Program {
    let words = vec![
        0x0001_0050, 0, // vs_5_0, length
        0x0100_086a, // dcl_globalFlags refactoringAllowed
        0x0400_0060, 0x0010_1012, 0, 8, // dcl_input_sgv v0.x, instance_id
        0x0400_0067, 0x0010_20f2, 0, 1, // dcl_output_siv o0.xyzw, position
        0x0300_0065, 0x0010_2032, 1, // dcl_output o1.xy
        0x0300_0065, 0x0010_2032, 2, // dcl_output o2.xy
        0x0800_0036, 0x0010_20f2, 0, 0x0000_4002, 0, 0, 0, 0x3f80_0000, // mov o0, l(0,0,0,1)
        0x0800_0036, 0x0010_2032, 1, 0x0000_4002, 0x3f00_0000, 0x3e80_0000, 0, 0, // mov o1.xy, l(.5,.25,0,0)
        0x0500_0036, 0x0010_2012, 2, 0x0010_1006, 0, // mov o2.x, v0.x
        0x0800_0036, 0x0010_2022, 2, 0x0000_4002, 7, 7, 7, 7, // mov o2.y, l(7)
        0x0100_003e, // ret
    ];
    let bytes = container(
        &[("SV_InstanceID", 0, 8, 1, 0, 0x1, 0x1)],
        &[
            ("SV_Position", 0, 1, 3, 0, 0xf, 0),
            ("TEXCOORD", 0, 0, 3, 1, 0x3, 0),
            ("TEXCOORD", 1, 0, 1, 2, 0x1, 0),
            ("TEXCOORD", 2, 0, 1, 2, 0x2, 0),
        ],
        words,
    );
    iridia_dxbc::lift(&bytes).expect("synthetic vertex program lifts")
}

/// ps_5_0 reading TEXCOORD0.xy (linear) into SV_Target0.
pub(crate) fn pixel_reading_texcoord0() -> iridia::Program {
    let words = vec![
        0x0000_0050, 0, // ps_5_0, length
        0x0100_086a, // dcl_globalFlags refactoringAllowed
        0x0300_1062, 0x0010_1032, 1, // dcl_input_ps linear v1.xy
        0x0300_0065, 0x0010_20f2, 0, // dcl_output o0.xyzw
        0x0500_0036, 0x0010_20f2, 0, 0x0010_1446, 1, // mov o0.xyzw, v1.xyxy
        0x0100_003e, // ret
    ];
    let bytes = container(
        &[("TEXCOORD", 0, 0, 3, 1, 0x3, 0x3)],
        &[("SV_Target", 0, 0, 3, 0, 0xf, 0)],
        words,
    );
    iridia_dxbc::lift(&bytes).expect("synthetic pixel program lifts")
}

fn draw(topology: &str) -> DrawContract {
    DrawContract {
        revision: DRAW_REVISION.into(),
        topology: topology.into(),
        base_group: 0,
        base_binding: 127,
    }
}

#[test]
fn triangle_strip_draw_transport_is_the_triangle_list_transport() {
    let mut list = vertex();
    let list_manifest = apply_draw_contract(&mut list, &draw("triangle-list")).unwrap();
    let mut strip = vertex();
    let strip_manifest = apply_draw_contract(&mut strip, &draw("triangle-strip")).unwrap();
    assert!(list_manifest.is_some(), "the instance ID is normalized");
    assert_eq!(list_manifest, strip_manifest);
    assert_eq!(format!("{:?}", list.module), format!("{:?}", strip.module));
    for refused in ["point-list", "line-list", "line-strip", "triangle-fan", "TriangleStrip", ""] {
        let mut v = vertex();
        let before = format!("{:?}", v.module);
        assert!(apply_draw_contract(&mut v, &draw(refused)).is_err(), "{refused}");
        assert_eq!(format!("{:?}", v.module), before, "a refusal leaves the program unchanged");
    }
}

#[test]
fn triangle_strip_link_is_the_triangle_list_link() {
    let (vs, ps) = (vertex(), pixel_reading_texcoord0());
    let list = link_pair(&vs, &ps, "triangle-list").unwrap();
    let strip = link_pair(&vs, &ps, "triangle-strip").unwrap();
    assert_eq!(list.vertex_wgsl, strip.vertex_wgsl);
    assert_eq!(list.fragment_wgsl, strip.fragment_wgsl);
    assert_eq!(list.manifest.consumed, strip.manifest.consumed);
    assert_eq!(strip.manifest.revision, LINK_REVISION);
    assert_eq!(strip.manifest.topology, "triangle-strip");
    assert_eq!(list.manifest.topology, "triangle-list");
    assert_eq!(strip.manifest.consumed.len(), 1);
    let controlled = crate::stage_link::link_payload_pair(&vs, &ps, "triangle-strip", true).unwrap();
    assert_eq!(controlled.manifest.topology, "triangle-strip");
    for refused in ["point-list", "line-strip", "triangle-strip-adjacency"] {
        assert!(check_link(&vs, &ps, refused).is_err(), "{refused}");
        assert!(link_pair(&vs, &ps, refused).is_err(), "{refused}");
    }
}
