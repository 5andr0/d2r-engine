//! Read-only fragment UAV buffer transport (`ld_structured` from `u#` in a pixel shader).
//! Synthetic SM5 containers, plus the ignored original PPR resolve pair (vs_fullscreen_v +
//! ps_ppr_reflection_p) from a local extracted corpus.
use crate::resource_contract::{
    BufferView, CallerContract, RegisterClass, ResourceContract, ResourceContractKind as K, RESOURCE_REVISION,
};
use crate::topology_tests::{container, Element};
use crate::{SourceIdentity, SourceShader, Stage, TargetContract};

fn source(bytes: Vec<u8>, stage: Stage, name: &str) -> SourceShader {
    let hash = crate::sha256(&bytes);
    let id = SourceIdentity {
        path: format!("synthetic894/{name}.dxbc"),
        resource_sha256: hash.clone(),
        resource_bytes: bytes.len() as u64,
        offset: 0,
        byte_count: bytes.len() as u64,
        dxbc_sha256: hash,
        stage,
    };
    crate::extract_original(&id, |_| Ok(bytes)).unwrap()
}
const OUT: &[Element<'static>] = &[("SV_Position", 0, 1, 3, 0, 0xf, 0), ("TEXCOORD", 0, 0, 3, 1, 0x3, 0)];
/// vs_5_0: o0 = position (0,0,0,1), o1.xy = TEXCOORD0 = (0.5, 0.25).
fn vertex() -> SourceShader {
    let words = vec![
        0x0001_0050, 0, // vs_5_0, length
        0x0100_086a, // dcl_globalFlags refactoringAllowed
        0x0400_0067, 0x0010_20f2, 0, 1, // dcl_output_siv o0.xyzw, position
        0x0300_0065, 0x0010_2032, 1, // dcl_output o1.xy
        0x0800_0036, 0x0010_20f2, 0, 0x0000_4002, 0, 0, 0, 0x3f80_0000, // mov o0, l(0,0,0,1)
        0x0800_0036, 0x0010_2032, 1, 0x0000_4002, 0x3f00_0000, 0x3e80_0000, 0, 0, // mov o1.xy, l(.5,.25,0,0)
        0x0100_003e, // ret
    ];
    source(container(&[], OUT, words), Stage::Vertex, "vertex")
}
/// ps_5_0 with `dcl_uav_structured u0, 4`; reads u0[ftou(TEXCOORD0.x)] (and optionally stores).
fn pixel(store: bool) -> SourceShader {
    let mut words = vec![
        0x0000_0050, 0, // ps_5_0, length
        0x0100_086a, // dcl_globalFlags refactoringAllowed
        0x0400_009e, 0x0011_e000, 0, 4, // dcl_uav_structured u0, 4
        0x0300_1062, 0x0010_1012, 1, // dcl_input_ps linear v1.x
        0x0300_0065, 0x0010_20f2, 0, // dcl_output o0.xyzw
        0x0200_0068, 2, // dcl_temps 2
        0x0500_001c, 0x0010_0012, 1, 0x0010_1006, 1, // ftou r1.x, v1.x
        // ld_structured r0.x, r1.x, l(0), u0.xxxx
        0x0900_00a7, 0x0010_0012, 0, 0x0010_0006, 1, 0x0000_4001, 0, 0x0011_e006, 0,
    ];
    if store {
        // store_structured u0.x, l(1), l(0), r0.x
        words.extend([0x0900_00a8, 0x0011_e012, 0, 0x0000_4001, 1, 0x0000_4001, 0, 0x0010_0006, 0]);
    }
    words.extend([
        0x0500_0036, 0x0010_20f2, 0, 0x0010_0006, 0, // mov o0.xyzw, r0.xxxx
        0x0100_003e, // ret
    ]);
    source(
        container(&[("TEXCOORD", 0, 0, 3, 1, 0x3, 0x1)], &[("SV_Target", 0, 0, 3, 0, 0xf, 0)], words),
        Stage::Fragment,
        if store { "pixel-store" } else { "pixel-load" },
    )
}
fn uav(access: &str) -> CallerContract {
    let view = BufferView { source_first_element: 0, source_num_elements: 64, source_stride_bytes: 4, source_resource_bytes: 256 };
    CallerContract {
        revision: RESOURCE_REVISION.into(),
        resources: vec![ResourceContract {
            class: RegisterClass::UnorderedAccess,
            register: 0,
            space: 0,
            count: 1,
            group: 1,
            binding: 80,
            resource: K::StorageBuffer { access: access.into(), stride_bytes: 4, view },
        }],
    }
}
fn none() -> CallerContract {
    CallerContract { revision: RESOURCE_REVISION.into(), resources: vec![] }
}
fn target() -> TargetContract {
    TargetContract {
        revision: "d2r-iridia50-target-v1".into(),
        backend: "dx12".into(),
        max_bind_groups: 2,
        max_bindings_per_bind_group: 128,
        max_uniform_buffer_binding_size: 1536,
        max_storage_buffer_binding_size: 1024,
        compute: None,
    }
}
fn draw() -> crate::stage_link::DrawContract {
    crate::stage_link::DrawContract { revision: crate::stage_link::DRAW_REVISION.into(), topology: "triangle-list".into(), base_group: 0, base_binding: 127 }
}
fn prepare(ps: &SourceShader, fragment: &CallerContract, controlled: bool) -> crate::Result<crate::PreparedGraphics> {
    let f = if controlled { crate::prepare_controlled_graphics } else { crate::prepare_graphics_pair };
    f("synthetic894", &vertex(), ps, &none(), fragment, &draw(), &target(), None)
}

#[test]
fn source_inventory_reports_a_loaded_only_uav_as_read() {
    let inv = crate::inspect_source(&pixel(false)).unwrap();
    let r = &inv.interface["resources"][0];
    assert_eq!(r["kind"]["storage"]["access"], "read", "{r}");
    assert_eq!(r["kind"]["storage"]["target"]["buffer"]["structured"]["stride"], 4, "{r}");
    let inv = crate::inspect_source(&pixel(true)).unwrap();
    assert_eq!(inv.interface["resources"][0]["kind"]["storage"]["access"], "read_write");
}

#[test]
fn fragment_read_only_uav_buffer_prepares_and_validates() {
    for controlled in [false, true] {
        let pair = prepare(&pixel(false), &uav("read"), controlled).unwrap();
        pair.validate_artifact().unwrap();
        let m = pair.fragment.manifest();
        assert_eq!(
            m["storage_buffer_transport"],
            serde_json::json!([{"group":1,"binding":80,"source_access":"read","wgsl_access":"read","entrypoint_reads":true,"rule":"same-read-access"}])
        );
        // The fragment module declares exactly a read-only storage word array at the caller binding.
        let module = pair.fragment.payload().module().unwrap();
        let g = module.global_variables.iter().find(|(_, g)| g.binding == Some(naga::ResourceBinding { group: 1, binding: 80 })).unwrap().1;
        assert_eq!(g.space, naga::AddressSpace::Storage { access: naga::StorageAccess::LOAD });
        // D3D out-of-range reads return 0: the lift guards the element index against the
        // bound view length and selects 0 otherwise.
        if let Ok(text) = pair.fragment.payload().wgsl() {
            assert!(text.contains("< arrayLength((&u0_)))") && text.contains("u0_[select(0u, "), "{text}");
        }
        // Fragment stages without storage buffers keep their manifest shape (no transport key).
        assert!(pair.vertex.manifest().get("storage_buffer_transport").is_none());
    }
}

#[test]
fn fragment_uav_writes_and_relabelled_access_stay_refused() {
    // A store makes the source access read_write: fragment UAV writes are not admitted.
    let e = prepare(&pixel(true), &uav("read_write"), false).unwrap_err().to_string();
    assert!(e.contains("fragment storage-buffer transport admits only source read-only access"), "{e}");
    // The caller cannot relabel the source access.
    assert!(prepare(&pixel(true), &uav("read"), false).is_err());
    assert!(prepare(&pixel(false), &uav("read_write"), false).is_err());
    // A tampered transport report is refused by artifact validation.
    let mut pair = serde_json::to_value(prepare(&pixel(false), &uav("read"), false).unwrap()).unwrap();
    pair["fragment"]["manifest"]["storage_buffer_transport"][0]["rule"] = "same-read-write-access".into();
    let pair: crate::PreparedGraphics = serde_json::from_value(pair).unwrap();
    assert!(pair.validate_artifact().is_err());
}

/// The original PPR resolve pair. Caller contracts follow the map_reflections layout:
/// CB r, SRV 16+r, UAV 80+r, sampler 96+r in group 1 (fragment) / group 0 (vertex); u3 is the
/// 1920x1080 projection hash (structured, stride 4).
#[test]
#[ignore = "requires D2R_PPR_SOURCE_ROOT (extracted corpus root containing data/hd/shaders)"]
fn original_ppr_resolve_pair_prepares_and_validates() {
    let root = std::path::PathBuf::from(std::env::var_os("D2R_PPR_SOURCE_ROOT").expect("D2R_PPR_SOURCE_ROOT"));
    let original = |path: &str, sha: &str, bytes: u64, offset: u64, count: u64, dxbc: &str, stage| {
        let id = SourceIdentity { path: path.into(), resource_sha256: sha.into(), resource_bytes: bytes, offset, byte_count: count, dxbc_sha256: dxbc.into(), stage };
        crate::extract_original(&id, |p| Ok(std::fs::read(root.join(p))?)).unwrap()
    };
    let vs = original("data/hd/shaders/vs_fullscreen_v.bin", "a266bd1a1ca6e1822b5841168b2ef518ffc2e87be2942f0e96713bc333195742", 720, 236, 484, "1564f4db2b4f0b7dab1e4348b36a414f6c68ad8503775bc74b14b5af86c3e302", Stage::Vertex);
    let ps = original("data/hd/shaders/ps_ppr_reflection_p.bin", "9aa728f9a2ab61056ba1fe0222a5858bd8feee08b184dede7c5a194473f562e4", 9356, 236, 9120, "bd5584a7a102bdd1e12fbffab23ad5a0c7a17473bb2569a9e689f7270b8f05c7", Stage::Fragment);
    let contract = |s: &SourceShader, group: u32| {
        let inv = crate::inspect_source(s).unwrap();
        let mut resources = vec![];
        for r in inv.interface["resources"].as_array().unwrap() {
            let d = &r["provenance"]["d3d"];
            let register = d["register"].as_u64().unwrap() as u32;
            let k = &r["kind"];
            let (class, resource, binding) = match d["class"].as_str().unwrap() {
                "constant_buffer" => (RegisterClass::ConstantBuffer, K::ConstantBuffer { bound_bytes: k["constant_buffer"]["layout"]["size"].as_u64().unwrap() as u32 }, register),
                "shader_resource" => (RegisterClass::ShaderResource, K::Texture { dimension: "d2".into(), arrayed: false, multisampled: false, sample: "float".into() }, 16 + register),
                "sampler" => (RegisterClass::Sampler, K::Sampler { comparison: false }, 96 + register),
                "unordered_access" => {
                    assert_eq!(k["storage"]["target"]["buffer"]["structured"]["stride"], 4, "{k}");
                    let n = 1920 * 1080;
                    let view = BufferView { source_first_element: 0, source_num_elements: n, source_stride_bytes: 4, source_resource_bytes: n * 4 };
                    (RegisterClass::UnorderedAccess, K::StorageBuffer { access: k["storage"]["access"].as_str().unwrap().into(), stride_bytes: 4, view }, 80 + register)
                }
                c => panic!("unexpected class {c}"),
            };
            resources.push(ResourceContract { class, register, space: 0, count: 1, group, binding, resource });
        }
        CallerContract { revision: RESOURCE_REVISION.into(), resources }
    };
    let (vc, pc) = (contract(&vs, 0), contract(&ps, 1));
    let u3 = pc.resources.iter().find(|r| r.class == RegisterClass::UnorderedAccess).unwrap();
    assert_eq!((u3.register, &u3.resource), (3, &u3.resource));
    assert!(matches!(&u3.resource, K::StorageBuffer { access, .. } if access == "read"), "{:?}", u3.resource);
    let target = TargetContract {
        revision: "d2r-iridia50-target-v1".into(),
        backend: "dx12".into(),
        max_bind_groups: 3,
        max_bindings_per_bind_group: 128,
        max_uniform_buffer_binding_size: 1536,
        max_storage_buffer_binding_size: 134_217_728,
        compute: None,
    };
    for controlled in [false, true] {
        let f = if controlled { crate::prepare_controlled_graphics } else { crate::prepare_graphics_pair };
        let pair = f("original-ppr893-streamed-map-v1", &vs, &ps, &vc, &pc, &draw(), &target, None)
            .unwrap_or_else(|e| panic!("controlled={controlled}: {e}"));
        pair.validate_artifact().unwrap();
        let t = &pair.fragment.manifest()["storage_buffer_transport"];
        assert_eq!(t, &serde_json::json!([{"group":1,"binding":83,"source_access":"read","wgsl_access":"read","entrypoint_reads":true,"rule":"same-read-access"}]));
        eprintln!("controlled={controlled} kind={} fragment payload {}", pair.fragment.payload().kind(), pair.fragment.payload().bytes_sha256());
        if let (Ok(text), Some(out)) = (pair.fragment.payload().wgsl(), std::env::var_os("D2R_PPR_WGSL_OUT")) {
            std::fs::write(out, text).unwrap();
        }
    }
}
