//! grass_clutter CPU tests. The translation tests read the installed game (`D2R_GAME_FILES`).
use super::*;
use std::path::PathBuf;

fn container() -> Vec<u8> {
    installed(CS_BIN)
}

#[test]
fn contract_matches_the_declarations() {
    // Three CBs, s3, t36, t41, u0, u1.
    let c = placement_contract();
    assert_eq!(c.resources.len(), 8);
    assert_eq!(RECORD_CAPACITY, 5184 * 39);
}

#[test]
fn installed_cs_translates() {
    let bin = container();
    let dxbc = dxbc_from_container(&bin).unwrap();
    println!("CLUTTER_CS_DXBC {}", compiler::sha256(&dxbc));
    assert!(compiler::sha256(&dxbc).starts_with(REFERENCE_DXBC_SHA256));
    let t0 = std::time::Instant::now();
    let w = translate(&dxbc).unwrap();
    println!("CLUTTER_CS_TRANSLATE_MS {:.0} bytes {}", t0.elapsed().as_secs_f64() * 1e3, w.len());
    assert_eq!(w, translate(&dxbc).unwrap(), "deterministic");
    assert!(w.contains("@workgroup_size(8, 8, 1)") || w.contains("@workgroup_size(8,8,1)"), "8x8x1 group");
    if let Some(out) = std::env::var_os("D2R_GRASS_TRANSLATE_OUT") {
        std::fs::write(PathBuf::from(out).join("clutter-cs.wgsl"), &w).unwrap();
    }
}

fn installed(rel: &str) -> Vec<u8> {
    d2r_assets::gamefiles::require().read(rel).unwrap_or_else(|e| panic!("{rel}: {}", e.0))
}

#[test]
fn installed_draw_pairs_translate() {
    let (vs, ps) = (installed(VS_BIN), installed(PS_BIN));
    let ps = permutation(&ps, PS_KEY, PS_BIN).unwrap();
    println!("CLUTTER_PS_DXBC {}", compiler::sha256(&ps));
    for key in [VS_KEY_PLAIN, VS_KEY_COLOUR] {
        let v = permutation(&vs, key, VS_BIN).unwrap();
        println!("CLUTTER_VS{key}_DXBC {}", compiler::sha256(&v));
        let t0 = std::time::Instant::now();
        let p = translate_draw(&v, &ps, 18 * 5184).unwrap_or_else(|e| panic!("VS key {key}: {e}"));
        println!("CLUTTER_DRAW{key}_MS {:.0}", t0.elapsed().as_secs_f64() * 1e3);
        println!("CLUTTER_DRAW{key}_CLEARED {:?}", p.cleared);
        println!("CLUTTER_DRAW{key}_INPUTS {}", p.prepared.vertex.manifest()["prepared_interface"]["inputs"]);
        // The draw module binds each vertex attribute at its ATTR index (GPU hold P4): the WGSL
        // must declare exactly that location, although the D3D register is one higher (v0 = SV_InstanceID).
        let wgsl = p.prepared.vertex.wgsl().unwrap();
        let attrs = crate::map_foliage_gpu::vertex_locations(p.prepared.vertex.manifest()).unwrap();
        assert_eq!(attrs.len(), if key == VS_KEY_COLOUR { 5 } else { 4 });
        for (index, register) in attrs {
            assert_eq!(register, index + 1, "VS key {key} ATTR{index}");
            assert!(wgsl.contains(&format!("@location({index}) ATTR{index}_")), "VS key {key}: ATTR{index} not at @location({index})");
        }
        for r in &p.vertex.resources {
            println!("  vs g{} b{} {:?} {}", r.group, r.binding, r.class, r.register);
        }
        println!("  ps resources {}", p.pixel.resources.len());
        if let Some(out) = std::env::var_os("D2R_GRASS_TRANSLATE_OUT") {
            let out = PathBuf::from(out);
            std::fs::write(out.join(format!("clutter-vs{key}-1129.wgsl")), p.prepared.vertex.wgsl().unwrap()).unwrap();
            std::fs::write(out.join(format!("clutter-fs{key}-1129.wgsl")), p.prepared.fragment.wgsl().unwrap()).unwrap();
        }
    }
}

#[test]
fn refused_precise_marks_clear_only_their_word() {
    let e = r#"VS: Unsupported("DXBC lift: DXBC at word 76: PrecisionDiagnostic { reason: \"PreciseOpcodeUnsupported\", record: Some(..) }")"#;
    assert_eq!(super::precise_refusal(e), Some((76, "PreciseOpcodeUnsupported".to_owned())));
    assert_eq!(super::precise_refusal("DXBC at word 3: PrecisionDiagnostic { reason: \"ExactMoveModifierUnsupported\" }"), Some((3, "ExactMoveModifierUnsupported".to_owned())));
    assert_eq!(super::precise_refusal("DXBC at word 3: unsupported opcode"), None);
    assert_eq!(super::precise_refusal("clutter draw pair: no such word"), None);
    // DXBC header (32 bytes, one chunk) + offset table + SHEX chunk of 3 program words.
    let mut b = vec![0u8; 36];
    b[..4].copy_from_slice(b"DXBC");
    b[28..32].copy_from_slice(&1u32.to_le_bytes());
    b[32..36].copy_from_slice(&36u32.to_le_bytes());
    b.extend_from_slice(b"SHEX");
    b.extend_from_slice(&12u32.to_le_bytes());
    for w in [0x0001_0050u32, 3, 0x0A20_0023] {
        b.extend_from_slice(&w.to_le_bytes());
    }
    let before = b.clone();
    super::clear_precise(&mut b, 2).unwrap();
    assert_eq!(u32::from_le_bytes(b[52..56].try_into().unwrap()), 0x0A00_0023);
    assert_eq!(b[..52], before[..52]);
    assert!(super::clear_precise(&mut b, 2).is_err(), "no mark left");
    assert_eq!(super::precise_words(&before).unwrap(), [2]);
    assert!(super::precise_words(&b).unwrap().is_empty());
    assert!(super::clear_precise(&mut b, 9).is_err(), "outside the program");
}

