//! Controlled-pair linkage is validated on the SPIR-V words the backend consumes
//! (locations, built-ins, component types, interpolation), not on WGSL-form debug names.
//! Synthetic SM5 containers only, except the ignored original Foliage23 pair test.
use super::*;
use crate::spirv_interface::{self as spirv, Component, Interpolation, Kind, Sampling};
use crate::stage_link::{link_payload_pair, LinkManifest};
use crate::topology_tests::{container, pixel_reading_texcoord0, vertex};

fn words(p: &crate::shader_payload::ShaderPayload) -> Vec<u32> {
    match p {
        crate::shader_payload::ShaderPayload::ControlledSpirv { words, .. } => words.to_vec(),
        _ => panic!("controlled SPIR-V payload"),
    }
}
/// Drop OpName/OpMemberName: debug names are not part of the stage interface.
fn strip_names(w: &[u32]) -> Vec<u32> {
    let mut out = w[..5].to_vec();
    let mut at = 5;
    while at < w.len() {
        let n = (w[at] >> 16) as usize;
        if !matches!(w[at] & 0xffff, 5 | 6) {
            out.extend_from_slice(&w[at..at + n]);
        }
        at += n;
    }
    out
}
/// The id decorated with `Location location` in the module's Input or Output storage.
fn location_target(w: &[u32], location: u32, storage: u32) -> u32 {
    let (mut decorated, mut vars) = (vec![], std::collections::BTreeMap::new());
    let mut at = 5;
    while at < w.len() {
        let n = (w[at] >> 16) as usize;
        match w[at] & 0xffff {
            71 if w[at + 2] == 30 && w[at + 3] == location => decorated.push(w[at + 1]),
            59 => {
                vars.insert(w[at + 2], w[at + 3]);
            }
            _ => {}
        }
        at += n;
    }
    decorated.into_iter().find(|id| vars.get(id) == Some(&storage)).expect("decorated variable")
}
fn insert_decoration(w: &[u32], target: u32, decoration: &[u32]) -> Vec<u32> {
    // after the last OpDecorate, so the annotation section stays in place
    let mut last = 0;
    let mut at = 5;
    while at < w.len() {
        let n = (w[at] >> 16) as usize;
        if w[at] & 0xffff == 71 {
            last = at + n;
        }
        at += n;
    }
    let mut out = w[..last].to_vec();
    out.push(((2 + decoration.len() as u32) << 16) | 71);
    out.push(target);
    out.extend_from_slice(decoration);
    out.extend_from_slice(&w[last..]);
    out
}
fn rows<'a>(linkage: &'a LinkManifest, inputs: &[serde_json::Value]) -> Rows<'a> {
    linkage
        .consumed
        .iter()
        .map(|row| {
            let b = inputs
                .iter()
                .find(|v| v["system"].is_null() && v["label"]["name"].as_str().unwrap().eq_ignore_ascii_case(&row.semantic)
                    && v["label"]["index"] == row.index)
                .unwrap()
                .clone();
            (row, b)
        })
        .collect()
}
fn inputs_of(p: &iridia::Program) -> Vec<serde_json::Value> {
    serde_json::to_value(&p.interface).unwrap()["inputs"].as_array().unwrap().clone()
}

/// ps_5_0 reading SV_Position.xy, TEXCOORD0.xy (noperspective centroid) and TEXCOORD1.x (uint).
fn pixel_reading_three() -> iridia::Program {
    let words = vec![
        0x0000_0050, 0, // ps_5_0, length
        0x0100_086a, // dcl_globalFlags refactoringAllowed
        0x0400_2064, 0x0010_1032, 0, 1, // dcl_input_ps_siv linear noperspective v0.xy, position
        0x0300_2862, 0x0010_1032, 1, // dcl_input_ps linear noperspective centroid v1.xy
        0x0300_0862, 0x0010_1012, 2, // dcl_input_ps constant v2.x
        0x0300_0065, 0x0010_20f2, 0, // dcl_output o0.xyzw
        0x0500_0036, 0x0010_2032, 0, 0x0010_1046, 1, // mov o0.xy, v1.xyxx
        0x0500_0036, 0x0010_2042, 0, 0x0010_1006, 2, // mov o0.z, v2.x
        0x0500_0036, 0x0010_2082, 0, 0x0010_1006, 0, // mov o0.w, v0.x
        0x0100_003e, // ret
    ];
    let bytes = container(
        &[
            ("SV_Position", 0, 1, 3, 0, 0xf, 0x1),
            ("TEXCOORD", 0, 0, 3, 1, 0x3, 0x3),
            ("TEXCOORD", 1, 0, 1, 2, 0x1, 0x1),
        ],
        &[("SV_Target", 0, 0, 3, 0, 0xf, 0)],
        words,
    );
    iridia_dxbc::lift(&bytes).expect("synthetic pixel program lifts")
}

#[test]
fn controlled_pair_links_on_spirv_locations_without_debug_names() {
    let (vs, ps) = (vertex(), pixel_reading_texcoord0());
    let linked = link_payload_pair(&vs, &ps, "triangle-list", true).unwrap();
    let (vw, fw) = (strip_names(&words(&linked.vertex)), strip_names(&words(&linked.fragment)));
    assert!(vw.len() < words(&linked.vertex).len(), "the writer emitted debug names to strip");
    let v = spirv::reflect(&vw).unwrap();
    let f = spirv::reflect(&fw).unwrap();
    let f2 = Component { kind: Kind::Float, width: 32, lanes: 2 };
    assert_eq!(f.interface.inputs.get(&0).map(|c| c.component), Some(f2));
    assert_eq!(v.interface.outputs.get(&0).map(|c| (c.component, c.interpolation, c.sampling)), Some((f2, Interpolation::Smooth, Sampling::Center)));
    assert!(v.interface.builtin_outputs.contains_key(&spirv::BUILTIN_POSITION));
    let inputs = inputs_of(&ps);
    spirv_interface_linkage(&v, &f, &inputs, &rows(&linked.manifest, &inputs)).unwrap();
    // the stripped module has no names, so the WGSL-form tie could not hold
    let module = naga::front::spv::Frontend::new(fw.iter().copied(), &naga::front::spv::Options { adjust_coordinate_space: false, strict_capabilities: true, block_ctx_dump_prefix: None }).parse().unwrap();
    assert!(module.entry_points[0].function.arguments.iter().all(|a| a.name.is_none()));
}

#[test]
fn interpolation_builtins_and_unconsumed_outputs_are_reflected() {
    let (vs, ps) = (vertex(), pixel_reading_three());
    let linked = link_payload_pair(&vs, &ps, "triangle-list", true).unwrap();
    let v = spirv::reflect(&words(&linked.vertex)).unwrap();
    let f = spirv::reflect(&words(&linked.fragment)).unwrap();
    assert_eq!(linked.manifest.consumed.len(), 2);
    let tc0 = f.interface.inputs[&0];
    assert_eq!((tc0.interpolation, tc0.sampling), (Interpolation::NoPerspective, Sampling::Centroid));
    let tc1 = f.interface.inputs[&1];
    assert_eq!((tc1.component.kind, tc1.interpolation), (Kind::Uint, Interpolation::Flat));
    assert_eq!(f.interface.builtin_inputs.get(&15), Some(&Component { kind: Kind::Float, width: 32, lanes: 4 }));
    // the producer's TEXCOORD2 is not consumed: it takes a location after the consumer's
    assert!(v.interface.outputs.keys().any(|l| !f.interface.inputs.contains_key(l)));
    let inputs = inputs_of(&ps);
    spirv_interface_linkage(&v, &f, &inputs, &rows(&linked.manifest, &inputs)).unwrap();
}

#[test]
fn spirv_interface_mismatches_are_refused() {
    let (vs, ps) = (vertex(), pixel_reading_three());
    let linked = link_payload_pair(&vs, &ps, "triangle-list", true).unwrap();
    let (vw, fw) = (words(&linked.vertex), words(&linked.fragment));
    let v = spirv::reflect(&vw).unwrap();
    let f = spirv::reflect(&fw).unwrap();
    let inputs = inputs_of(&ps);
    let r = rows(&linked.manifest, &inputs);
    let refused = |v: &spirv::Reflected, f: &spirv::Reflected, inputs: &[serde_json::Value], r: &Rows<'_>| {
        spirv_interface_linkage(v, f, inputs, r).unwrap_err().to_string()
    };
    // a consumer interpolation the producer does not write
    let mut g = spirv::reflect(&fw).unwrap();
    g.interface.inputs.get_mut(&0).unwrap().interpolation = Interpolation::Smooth;
    assert!(refused(&v, &g, &inputs, &r).contains("type/interpolation mismatch"));
    // a type the source does not report, in both stages
    let (mut w, mut g) = (spirv::reflect(&vw).unwrap(), spirv::reflect(&fw).unwrap());
    w.interface.outputs.get_mut(&1).unwrap().component.kind = Kind::Sint;
    g.interface.inputs.get_mut(&1).unwrap().component.kind = Kind::Sint;
    assert!(refused(&w, &g, &inputs, &r).contains("semantic type differs"));
    // a consumed semantic at a location the writer did not allocate to it
    let mut g = spirv::reflect(&fw).unwrap();
    let x = g.interface.inputs.remove(&0).unwrap();
    g.interface.inputs.insert(5, x);
    assert!(refused(&v, &g, &inputs, &r).contains("location 5"));
    // the source interface in another order moves the semantic locations
    let mut swapped = inputs.clone();
    swapped.swap(1, 2);
    let r2 = rows(&linked.manifest, &swapped);
    assert!(spirv_interface_linkage(&v, &f, &swapped, &r2).is_err());
    // no vertex position, an unknown fragment built-in, a missing used built-in
    let mut w = spirv::reflect(&vw).unwrap();
    w.interface.builtin_outputs.clear();
    assert!(refused(&w, &f, &inputs, &r).contains("position"));
    let mut g = spirv::reflect(&fw).unwrap();
    g.interface.builtin_inputs.insert(17, Component { kind: Kind::Bool, width: 32, lanes: 1 });
    assert!(refused(&v, &g, &inputs, &r).contains("built-in 17"));
    let mut g = spirv::reflect(&fw).unwrap();
    g.interface.builtin_inputs.clear();
    assert!(refused(&v, &g, &inputs, &r).contains("system input absent"));
    // stage roles
    assert!(refused(&f, &v, &inputs, &r).contains("execution models"));
    // decorations the reflection does not model are refused, never ignored
    let target = location_target(&fw, 0, 1);
    assert!(spirv::reflect(&insert_decoration(&fw, target, &[31, 0])).is_err(), "Component");
    let flat = insert_decoration(&fw, target, &[14]);
    assert!(spirv::reflect(&flat).is_err(), "Flat with NoPerspective conflicts");
    let target = location_target(&fw, 1, 1);
    let relocated = {
        let mut w = fw.clone();
        let mut at = 5;
        while at < w.len() {
            let n = (w[at] >> 16) as usize;
            if w[at] & 0xffff == 71 && w[at + 1] == target && w[at + 2] == 30 {
                w[at + 3] = 0;
            }
            at += n;
        }
        w
    };
    assert!(spirv::reflect(&relocated).unwrap_err().contains("duplicate input location 0"));
    assert!(spirv::reflect(&fw[..4]).is_err());
}

#[test]
#[ignore = "original Foliage23 stages from D2R_FOLIAGE_VS/PS; CPU only"]
fn original_foliage_pair_links_on_its_spirv_interface() {
    use crate::caller_projection::foliage_policy::foliage_tests::prepare;
    let pair = prepare();
    let v = spirv::reflect(&words(pair.vertex.payload())).unwrap();
    let f = spirv::reflect(&words(pair.fragment.payload())).unwrap();
    eprintln!("vertex outputs {:?}\nvertex built-ins {:?}\nfragment inputs {:?}\nfragment built-ins {:?}",
        v.interface.outputs, v.interface.builtin_outputs, f.interface.inputs, f.interface.builtin_inputs);
    let inputs = pair.fragment.manifest()["prepared_interface"]["inputs"].as_array().unwrap().clone();
    assert_eq!(pair.linkage.consumed.len(), 4, "NORMAL0, TANGENT0, TEXCOORD0, TEXCOORD1");
    spirv_interface_linkage(&v, &f, &inputs, &rows(&pair.linkage, &inputs)).unwrap();
    // the same pair without debug names still links: names are never the tie
    let stripped = |p: &PreparedShader| {
        let mut value = serde_json::to_value(p).unwrap();
        let w = strip_names(&words(p.payload()));
        value["payload"]["words"] = serde_json::json!(w);
        serde_json::from_value::<PreparedShader>(value).unwrap()
    };
    validate_graphics_linkage(&stripped(&pair.vertex), &stripped(&pair.fragment), &pair.linkage).unwrap();
    // a WGSL stage cannot pair with a SPIR-V stage
    let mut value = serde_json::to_value(&pair.fragment).unwrap();
    value["payload"] = serde_json::json!({"kind":"Wgsl","text":"@fragment fn main(){}"});
    let wgsl: PreparedShader = serde_json::from_value(value).unwrap();
    assert!(validate_graphics_linkage(&pair.vertex, &wgsl, &pair.linkage).unwrap_err().to_string().contains("mixed"));
    // the pinned SPIR-V validator accepts both payloads under Vulkan 1.3
    if let Some(tool) = std::env::var_os("D2R_SPIRV_VAL") {
        let dir = std::env::temp_dir().join(format!("d2r-spirv883-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, p) in [("vertex.spv", &pair.vertex), ("fragment.spv", &pair.fragment)] {
            let path = dir.join(name);
            std::fs::write(&path, words(p.payload()).iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>()).unwrap();
            let out = std::process::Command::new(&tool).args(["--target-env", "vulkan1.3"]).arg(&path).output().unwrap();
            assert!(out.status.success(), "{name}: {}", String::from_utf8_lossy(&out.stderr));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
