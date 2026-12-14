//! prep P5: CPU test of the patched wgpu-hal DXIL result cache.
const DXC: &str = "C:/Program Files (x86)/Windows Kits/10/bin/10.0.26100.0/x64/dxcompiler.dll";
/// The pinned compiler with internal validation (as `cpu_integration` and the viewer's device).
fn compiler_options() -> wgpu::Dx12BackendOptions {
    wgpu::Dx12BackendOptions {
        shader_compiler: wgpu::Dx12Compiler::DynamicDxc { dxc_path: DXC.into() },
        dxc_denormal_mode: Some(wgpu::DxcDenormalMode::FlushToZero),
        experimental_arithmetic_control_out_results: true,
        experimental_dxc_validator_path: None,
        ..Default::default()
    }
}
/// prep P5 (patched wgpu-hal `DxilCache`), through the CPU compile path (same argument
/// builder, compile body and internal validation as pipelines; no device): a miss compiles and
/// stores DXIL + digest, a hit returns the same bytes without writing, another source is
/// another entry, and a corrupt entry is compiled again and repaired. clientload (stall 2325): the file is
/// written by the hal's background writer (`D2R_DXIL_CACHE_ASYNC=0`: at the compile), so the checks wait for it.
#[test]
#[ignore = "loads the pinned Windows SDK DXC with internal validation; CPU only (no device); sets D2R_DXIL_CACHE_DIR"]
fn dxil_cache_hit_miss_repair() {
    let dir = std::env::temp_dir().join(format!("d2r-dxil-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // SAFETY: the only test of this binary that reads or writes this variable.
    unsafe { std::env::set_var("D2R_DXIL_CACHE_DIR", &dir) };
    let files = || -> Vec<std::path::PathBuf> {
        let mut v: Vec<_> = std::fs::read_dir(&dir).map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "dxil")).collect()).unwrap_or_default();
        v.sort();
        v
    };
    // stall 2325: the background writer lands the file shortly after the compile returns.
    let settle = |want: usize, path: Option<&std::path::Path>, bytes: Option<&[u8]>| {
        let t = std::time::Instant::now();
        while t.elapsed().as_secs() < 10 {
            let ok = files().len() == want && path.zip(bytes).is_none_or(|(p, b)| std::fs::read(p).is_ok_and(|r| r == b));
            if ok {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    let o = compiler_options();
    let src = "RWStructuredBuffer<float> o : register(u0);\n[numthreads(1, 1, 1)] void main(uint3 i : SV_DispatchThreadID) { o[i.x] = o[i.x] * 2.0 + 1.0; }\n";
    let t = std::time::Instant::now();
    let first = wgpu::hal::dx12::experimental_cpu_compile300(&o, src, "main", "cs_6_2").unwrap();
    let miss_ms = t.elapsed().as_secs_f64() * 1e3;
    settle(1, None, None);
    let f = files();
    assert_eq!(f.len(), 1, "one entry after a miss");
    let stored = std::fs::read(&f[0]).unwrap();
    assert_eq!(&stored[..stored.len() - 32], &first[..], "entry = DXIL + digest");
    assert_eq!(&first[..4], b"DXBC");
    let written = std::fs::metadata(&f[0]).unwrap().modified().unwrap();
    let t = std::time::Instant::now();
    let second = wgpu::hal::dx12::experimental_cpu_compile300(&o, src, "main", "cs_6_2").unwrap();
    let hit_ms = t.elapsed().as_secs_f64() * 1e3;
    assert_eq!(first, second, "hit returns the stored DXIL");
    assert_eq!(std::fs::metadata(&f[0]).unwrap().modified().unwrap(), written, "a hit writes nothing");
    let other = src.replace("2.0", "3.0");
    wgpu::hal::dx12::experimental_cpu_compile300(&o, &other, "main", "cs_6_2").unwrap();
    settle(2, None, None);
    assert_eq!(files().len(), 2, "another source = another entry");
    std::fs::write(&f[0], b"DXBC broken entry, digest missing.....................").unwrap();
    let third = wgpu::hal::dx12::experimental_cpu_compile300(&o, src, "main", "cs_6_2").unwrap();
    assert_eq!(third, first, "a corrupt entry is compiled again");
    settle(2, Some(&f[0]), Some(&stored));
    assert_eq!(std::fs::read(&f[0]).unwrap(), stored, "and repaired");
    unsafe { std::env::remove_var("D2R_DXIL_CACHE_DIR") };
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!("DXIL cache: miss {miss_ms:.1} ms, hit {hit_ms:.1} ms ({} bytes)", first.len());
}

/// Solid Zstd-5 `dxil/bundle.zstb` roundtrip, hit-without-individual-files,
/// and legacy `.dxil` migration + pruning.
#[test]
#[ignore = "loads the pinned Windows SDK DXC with internal validation; CPU only (no device); sets D2R_DXIL_CACHE_DIR"]
fn dxil_cache_solid_bundle_roundtrip_and_migration() {
    let dir = std::env::temp_dir().join(format!("d2r-dxil-bundle-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // SAFETY: ignored test run in isolation.
    unsafe { std::env::set_var("D2R_DXIL_CACHE_DIR", &dir) };
    wgpu::hal::dx12::prewarm_dxil_cache1204(dir.clone());
    let o = compiler_options();
    let src_a = "RWStructuredBuffer<float> o : register(u0);\n[numthreads(1, 1, 1)] void main(uint3 i : SV_DispatchThreadID) { o[i.x] = o[i.x] * 4.0 + 1.0; }\n";
    let src_b = "RWStructuredBuffer<float> o : register(u0);\n[numthreads(1, 1, 1)] void main(uint3 i : SV_DispatchThreadID) { o[i.x] = o[i.x] * 5.0 + 2.0; }\n";
    let a1 = wgpu::hal::dx12::experimental_cpu_compile300(&o, src_a, "main", "cs_6_2").unwrap();
    let b1 = wgpu::hal::dx12::experimental_cpu_compile300(&o, src_b, "main", "cs_6_2").unwrap();
    wgpu::hal::dx12::flush_dxil_bundle1204();

    let bundle_path = dir.join("bundle1204.zstb");
    assert!(bundle_path.is_file(), "bundle1204.zstb must exist after flush");
    let dxil_files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "dxil"))
        .collect();
    assert_eq!(dxil_files.len(), 0, "solid bundle writes zero individual .dxil files");

    let (count, bytes, _) = wgpu::hal::dx12::scan_dxil_cache1204(&dir);
    assert_eq!(count, 2, "scan reports 2 bundled DXIL entries");
    assert!(bytes > 0, "bundle size > 0");

    // Prewarming the same directory merges the disk bundle into the existing in-memory map.
    wgpu::hal::dx12::prewarm_dxil_cache1204(dir.clone());
    let a2 = wgpu::hal::dx12::experimental_cpu_compile300(&o, src_a, "main", "cs_6_2").unwrap();
    let b2 = wgpu::hal::dx12::experimental_cpu_compile300(&o, src_b, "main", "cs_6_2").unwrap();
    assert_eq!(a1, a2, "bundle hit A matches byte-for-byte");
    assert_eq!(b1, b2, "bundle hit B matches byte-for-byte");

    // Give each legacy payload its own key and matching SHA-256 trailer. The reader strips
    // the trailer before checking the DXBC header and declared container size.
    let write_legacy = |key: u8, payload: &[u8]| {
        let path = dir.join(format!("{key:064x}.dxil"));
        let mut bytes = payload.to_vec();
        bytes.extend_from_slice(&<sha2::Sha256 as sha2::Digest>::digest(payload));
        std::fs::write(&path, bytes).unwrap();
        path
    };
    let legacy_path = write_legacy(1, &a1);
    let short_header = write_legacy(2, b"DXBClegacy_payload_1204"); // 23 bytes, minimum 32
    let truncated = write_legacy(3, &a1[..a1.len() - 1]);
    let mut bad_magic = a1.clone();
    bad_magic[0] = 0;
    let malformed = write_legacy(4, &bad_magic);

    wgpu::hal::dx12::prewarm_dxil_cache1204(dir.clone());
    wgpu::hal::dx12::flush_dxil_bundle1204();
    assert!(
        !legacy_path.exists(),
        "migrated legacy .dxil file should be pruned"
    );
    // The scan also counts loose files. Remove rejected probes before counting bundled entries.
    for path in [short_header, truncated, malformed] {
        assert!(path.is_file(), "invalid entry was pruned: {path:?}");
        std::fs::remove_file(path).unwrap();
    }
    let (count_after, _, _) = wgpu::hal::dx12::scan_dxil_cache1204(&dir);
    assert_eq!(count_after, 3, "migrated legacy entry preserved in bundle");

    unsafe { std::env::remove_var("D2R_DXIL_CACHE_DIR") };
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!("DXIL solid bundle: 2 entries -> {bytes} bytes compressed, migration verified");
}
