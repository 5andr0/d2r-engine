use super::*;

fn blob() -> Vec<u8> {
    let mut b = b"DXBC".to_vec();
    b.extend((1..=16u8).collect::<Vec<_>>());
    b.extend(std::iter::repeat_n(7u8, 200));
    b
}
fn compiled(dxil: Vec<u8>) -> TerrainDxil {
    TerrainDxil {
        format: RingFormat::Rgba8Unorm,
        shader_model: hlsl::ShaderModel::V6_8,
        hlsl: "// hlsl".into(),
        hlsl_sha256: sha(b"// hlsl"),
        entry: "main".into(),
        args: vec!["cs.hlsl".into(), "-E".into(), "main".into(), "-T".into(), "cs_6_8".into(), "-Od".into()],
        dxil_sha256: sha(&dxil),
        dxil,
        signed: true,
        dxc_identity: "dxc-a".into(),
        dxc_version: (1, 8),
    }
}
fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("dxil-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn stored_dxil_loads_back_and_every_key_field_misses() {
    let root = tmp("keys");
    let limits = crate::terrain_cache_compute::cache_limits();
    let k = DxilKey { format: RingFormat::Rgba8Unorm, shader_model: hlsl::ShaderModel::V6_8, dxc_identity: "dxc-a", writer_version: 1, limits: &limits };
    assert!(load_at(&root, "lift-a", &k).is_err(), "empty store misses");
    let d = compiled(blob());
    store_at(&root, "lift-a", &k, "payload-a", &json!({"adapter":"test"}), &d).unwrap();
    let p = load_at(&root, "lift-a", &k).unwrap();
    assert_eq!(p.dxil.dxil, d.dxil);
    assert_eq!((p.dxil.entry.as_str(), p.dxil.args.clone(), p.dxil.dxc_version, p.payload_sha256.as_str()), ("main", d.args.clone(), (1, 8), "payload-a"));
    assert!(p.dxil.hlsl.is_empty());
    // Every key field misses.
    assert!(load_at(&root, "lift-b", &k).is_err());
    assert!(load_at(&root, "lift-a", &DxilKey { format: RingFormat::Rgba32Float, ..k.clone() }).is_err());
    assert!(load_at(&root, "lift-a", &DxilKey { shader_model: hlsl::ShaderModel::V6_7, ..k.clone() }).is_err());
    assert!(load_at(&root, "lift-a", &DxilKey { dxc_identity: "dxc-b", ..k.clone() }).is_err());
    assert!(load_at(&root, "lift-a", &DxilKey { writer_version: 2, ..k.clone() }).is_err());
    let other = wgpu::Limits { max_samplers_per_shader_stage: limits.max_samplers_per_shader_stage + 1, ..limits.clone() };
    let changed = serde_json::to_string(&crate::terrain_cache_compute::target(&other)).unwrap() != serde_json::to_string(&crate::terrain_cache_compute::target(&limits)).unwrap();
    if changed {
        assert!(load_at(&root, "lift-a", &DxilKey { limits: &other, ..k.clone() }).is_err());
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn corrupt_or_unsigned_dxil_is_not_used() {
    d2r_assets::prepared_bundle::set_thread_override_for_test(Some(false));
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            d2r_assets::prepared_bundle::set_thread_override_for_test(None);
        }
    }
    let _g = Guard;
    let root = tmp("corrupt");
    let limits = crate::terrain_cache_compute::cache_limits();
    let k = DxilKey { format: RingFormat::Rgba8Unorm, shader_model: hlsl::ShaderModel::V6_8, dxc_identity: "dxc-a", writer_version: 1, limits: &limits };
    let dir = store_at(&root, "lift-a", &k, "payload-a", &json!(null), &compiled(blob())).unwrap();
    // No hash on load: one flipped byte is not noticed (the risk of a damaged file
    // is accepted; its SHA-256 was checked when it was stored).
    let good = std::fs::read(dir.join(DXIL)).unwrap();
    let mut b = good.clone();
    b[100] ^= 1;
    std::fs::write(dir.join(DXIL), &b).unwrap();
    assert_eq!(load_at(&root, "lift-a", &k).unwrap().dxil.dxil, b, "DXIL bytes not hashed on load");
    // Structure is still checked: a truncated DXIL, an unsigned container, an unparsable facts file.
    std::fs::write(dir.join(DXIL), &good[..good.len() - 1]).unwrap();
    assert!(load_at(&root, "lift-a", &k).unwrap_err().contains("length"));
    let mut u = good.clone();
    u[4..20].fill(0);
    std::fs::write(dir.join(DXIL), &u).unwrap();
    assert!(load_at(&root, "lift-a", &k).unwrap_err().contains("signed"));
    std::fs::write(dir.join(DXIL), &good).unwrap();
    let facts = std::fs::read(dir.join(FACTS)).unwrap();
    std::fs::write(dir.join(FACTS), &facts[..facts.len() / 2]).unwrap();
    assert!(load_at(&root, "lift-a", &k).unwrap_err().contains("facts"));
    // The full key is stored and compared byte for byte (the folder name is a 16-digit hash of it).
    let mut f: Value = serde_json::from_slice(&facts).unwrap();
    assert_eq!(f["key"].as_str(), Some(key_text("lift-a", &k).as_str()));
    assert_eq!(dir.file_name().unwrap().to_string_lossy(), name16(&key_text("lift-a", &k)));
    f["key"] = json!(format!("{} ", key_text("lift-a", &k)));
    std::fs::write(dir.join(FACTS), serde_json::to_vec(&f).unwrap()).unwrap();
    assert_eq!(load_at(&root, "lift-a", &k).unwrap_err(), "key differs");
    // The key text carries the target contract itself, not a digest of it.
    let target = serde_json::to_string(&crate::terrain_cache_compute::target(&limits)).unwrap();
    assert!(key_text("lift-a", &k).ends_with(&format!("target={target}")));
    assert!(!key_text("lift-a", &k).contains("target_sha256"));
    // Storing again replaces the folder that does not load.
    store_at(&root, "lift-a", &k, "payload-a", &json!(null), &compiled(blob())).unwrap();
    assert!(load_at(&root, "lift-a", &k).is_ok());
    // An unsigned container is never stored.
    let mut u = blob();
    u[4..20].fill(0);
    assert!(store_at(&root, "lift-a", &k, "payload-a", &json!(null), &compiled(u)).is_err());
    // A compile for another key is never stored under this one.
    assert!(store_at(&root, "lift-a", &DxilKey { shader_model: hlsl::ShaderModel::V6_7, ..k.clone() }, "p", &json!(null), &compiled(blob())).is_err());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn bundled_dxil_roundtrip_and_zero_loose_files() {
    d2r_assets::prepared_bundle::set_thread_override_for_test(Some(true));
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            d2r_assets::prepared_bundle::set_thread_override_for_test(None);
        }
    }
    let _g = Guard;
    let root = tmp("bundle1204");
    let limits = crate::terrain_cache_compute::cache_limits();
    let k = DxilKey { format: RingFormat::Rgba8Unorm, shader_model: hlsl::ShaderModel::V6_8, dxc_identity: "dxc-a", writer_version: 1, limits: &limits };
    let d = compiled(blob());
    store_at(&root, "lift-a", &k, "payload-a", &json!({"adapter":"test"}), &d).unwrap();
    let p = load_at(&root, "lift-a", &k).unwrap();
    assert_eq!(p.dxil.dxil, d.dxil);
    let mut names: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, vec![d2r_assets::prepared_bundle::BIN_FILE.to_string(), d2r_assets::prepared_bundle::IDX_FILE.to_string()]);
    let _ = std::fs::remove_dir_all(&root);
}
