use super::*;
use std::path::PathBuf;
#[test]
fn only_written_texture_channels_may_observe_depth_x() {
    use dxbc_reader::Selection::{Mask, Swizzle};
    assert!(written_channels_only_x(Mask(8), Swizzle([1, 2, 3, 0])));
    assert!(written_channels_only_x(Mask(1), Swizzle([0, 1, 2, 3])));
    assert!(written_channels_only_x(Mask(15), Swizzle([0; 4])));
    for mask in [0, 2, 4, 8, 15] {
        assert!(!written_channels_only_x(Mask(mask), Swizzle([0, 1, 2, 3])));
    }
}
fn root() -> PathBuf {
    std::env::var_os("D2R_TERRAIN_WITNESS_ROOT")
        .expect("private original sources")
        .into()
}
fn sources() -> Sources {
    Sources::load(|p| {
        Ok(fs::read(
            root()
                .join("artifacts/synchronous-water/native08/source")
                .join(p),
        )?)
    })
    .unwrap()
}
fn witness(s: &Sources) -> SceneWitness {
    load_manifest(
        s,
        Path::new(&std::env::var_os("D2R_TERRAIN_SCENE").expect("authentic source40 inputs")),
    )
    .unwrap()
}
#[test]
#[ignore = "actual source and real producer fullsetter/light payloads"]
fn original_source_operation_map_and_genuine_consumed_bank_gate() {
    let s = sources();
    let w = witness(&s);
    w.validate().unwrap();
    let rows = original_samples(&s).unwrap();
    assert_eq!(rows.len(), 75);
    assert_eq!(rows.iter().filter(|r| r.unobserved).count(), 8);
    assert_eq!(rows.iter().filter(|r| r.matched_null).count(), 63);
    let (p, sites) = projected(&s, &w).unwrap();
    assert_eq!(sites.len(), 71);
    assert_eq!(p.interface.resources.len(), 30);
    assert_eq!(sites.iter().filter(|s| s.kind == "UNOBSERVED").count(), 8);
    assert_eq!(p.module.entry_points.len(), 1);
}
#[test]
#[ignore = "actual complete original Terrain resources and caller data"]
fn complete_pixel_has_exact_real_views_no_null_substitutes_and_sourcebound_payload() {
    let s = sources();
    let w = witness(&s);
    let p = prepare_pixel(&s, &w).unwrap();
    assert!(!p.physical_null_substitutes && !p.current_world_or_gpu_authority);
    assert!(!p.projection["original_iridia_notes"].as_array().unwrap().is_empty());
    assert!(p.projection["remaining_iridia_notes"].as_array().unwrap().is_empty());
    assert_eq!(p.projection["resource_pass_functions_and_entrypoints_exact"], true);
    let rows = p.bindings["resources"].as_array().unwrap();
    assert_eq!(rows.len(), 30);
    assert_eq!(
        rows.iter()
            .filter(|r| r["physical_binding_required"] == true)
            .count(),
        15
    );
    assert_eq!(
        rows.iter()
            .filter(|r| r["resource"]["kind"] == "unread_declaration")
            .count(),
        15
    );
    for r in rows
        .iter()
        .filter(|r| r["physical_binding_required"] == true)
    {
        assert_eq!(r["group"], 1);
    }
    validate_pixel(&s, &w, &p).unwrap();
}
#[test]
#[ignore = "source reconstructed pixel WGSL/caller contract mutants"]
fn rehashed_pixel_output_and_provenance_mutants_reject() {
    let s = sources();
    let w = witness(&s);
    for k in 0..4 {
        let mut p = prepare_pixel(&s, &w).unwrap();
        match k {
            0 => {
                p.wgsl
                    .push_str("\n// independently rehashed noncanonical text\n");
                p.wgsl_sha256 = sha256(p.wgsl.as_bytes());
            }
            1 => p.projection["unobserved"] = 7.into(),
            2 => p.bindings["resources"][0]["binding"] = 999.into(),
            _ => p.current_world_or_gpu_authority = true,
        }
        assert!(validate_pixel(&s, &w, &p).is_err(), "mutant{k}");
    }
}
#[test]
#[ignore = "actual negative producer bank only; no fabricated positive banks"]
fn actual_bit16_enabled_bank_cannot_reuse_unobserved_array_capability() {
    let s = sources();
    let file: PathBuf = std::env::var_os("D2R_TERRAIN_SCENE").unwrap().into();
    let mut manifest: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    let mut frame: Value =
        serde_json::from_slice(&fs::read(manifest["frame"].as_str().unwrap()).unwrap()).unwrap();
    let d: PathBuf = std::env::var_os("D2R_TERRAIN_TEST_OUTPUT")
        .expect("fresh negative evidence")
        .into();
    assert!(!d.exists());
    fs::create_dir_all(&d).unwrap();
    let mut banks = fs::read(frame["banks"].as_str().unwrap()).unwrap();
    banks[16 * 1536 + 320] |= 16;
    let bad_bank = d.join("negative-bit16-bank.bin");
    fs::write(&bad_bank, banks).unwrap();
    frame["banks"] = bad_bank.to_str().unwrap().into();
    let bad_frame = d.join("negative-frame.json");
    fs::write(&bad_frame, serde_json::to_vec_pretty(&frame).unwrap()).unwrap();
    manifest["frame"] = bad_frame.to_str().unwrap().into();
    let bad_manifest = d.join("negative-manifest.json");
    fs::write(&bad_manifest, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
    assert!(load_manifest(&s, &bad_manifest).is_err());
}
