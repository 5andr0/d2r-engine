//! Locate the verified official NGX SDK pieces (D2R_NGX_SDK, the same pinned cache as
//! d2r-ngx-nr 907), check their hashes, derive the DLSS Super Resolution parameter names and
//! enum values from the official header and link the official static-CRT NGX loader.
//! No NVIDIA header, library or runtime DLL is in the repository.
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, env, fs, path::PathBuf};

// Same pins as crates/d2r-ngx-nr/build.rs (NVIDIA/DLSS 9981c63 = DLSS SDK 310.9.16).
const PINS: &[(&str, &str)] = &[
    ("include/nvsdk_ngx.h", "dc38e7467cf415379c9d12ae1b6e4a494c453ed92720fb53e92aecb523e7b848"),
    ("include/nvsdk_ngx_defs.h", "ea23f33497cd274860d1c25a97644fce807dcb0037c594547203343103fad03e"),
    ("include/nvsdk_ngx_params.h", "943bc8cc5cdae03b6303016fbad3183636f2335ae27a2d18776798c3b4efabbc"),
    ("lib/nvsdk_ngx_s.lib", "7b9a5239c1145af5f645ab472aa066f9ea79db36ac819562312aae69d65f3765"),
];

/// Official `NVSDK_NGX_Parameter_<NAME>` string parameters the SR owner uses.
const NAMES: &[&str] = &[
    "SuperSampling_Available",
    "SuperSampling_NeedsUpdatedDriver",
    "SuperSampling_MinDriverVersionMajor",
    "SuperSampling_MinDriverVersionMinor",
    "SuperSampling_FeatureInitResult",
    "Width",
    "Height",
    "OutWidth",
    "OutHeight",
    "Sharpness",
    "PerfQualityValue",
    "RTXValue",
    "CreationNodeMask",
    "VisibilityNodeMask",
    "DLSS_Feature_Create_Flags",
    "DLSS_Enable_Output_Subrects",
    "DLSSOptimalSettingsCallback",
    "DLSS_Get_Dynamic_Max_Render_Width",
    "DLSS_Get_Dynamic_Max_Render_Height",
    "DLSS_Get_Dynamic_Min_Render_Width",
    "DLSS_Get_Dynamic_Min_Render_Height",
    "Color",
    "Output",
    "Depth",
    "MotionVectors",
    "TransparencyMask",
    "ExposureTexture",
    "DLSS_Input_Bias_Current_Color_Mask",
    "Jitter_Offset_X",
    "Jitter_Offset_Y",
    "Reset",
    "MV_Scale_X",
    "MV_Scale_Y",
    "DLSS_Input_Color_Subrect_Base_X",
    "DLSS_Input_Color_Subrect_Base_Y",
    "DLSS_Input_Depth_Subrect_Base_X",
    "DLSS_Input_Depth_Subrect_Base_Y",
    "DLSS_Input_MV_SubrectBase_X",
    "DLSS_Input_MV_SubrectBase_Y",
    "DLSS_Output_Subrect_Base_X",
    "DLSS_Output_Subrect_Base_Y",
    "DLSS_Render_Subrect_Dimensions_Width",
    "DLSS_Render_Subrect_Dimensions_Height",
    "DLSS_Pre_Exposure",
    "DLSS_Exposure_Scale",
];

fn main() {
    println!("cargo:rerun-if-env-changed=D2R_NGX_SDK");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(ngx_sdk)");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("ngx_sr_consts.rs");
    let windows = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") && env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let sdk = env::var_os("D2R_NGX_SDK").map(PathBuf::from);
    let Some(sdk) = sdk.filter(|_| windows) else {
        fs::write(&out, "// D2R_NGX_SDK not set or not windows-msvc: SR stub build\n").unwrap();
        return;
    };
    for (rel, want) in PINS {
        let p = sdk.join(rel);
        println!("cargo:rerun-if-changed={}", p.display());
        let bytes = fs::read(&p).unwrap_or_else(|e| panic!("D2R_NGX_SDK: {} unreadable: {e}; run tools/ngx-nr/fetch_ngx_sdk.py", p.display()));
        let got = format!("{:x}", Sha256::digest(&bytes));
        assert_eq!(&got, want, "D2R_NGX_SDK: {rel} does not match the pinned official file");
    }
    let defs = fs::read_to_string(sdk.join("include/nvsdk_ngx_defs.h")).unwrap();
    let flat = |rel: &str| fs::read_to_string(sdk.join(rel)).unwrap().split_whitespace().collect::<Vec<_>>().join(" ");
    // The hand-written FFI in src/ffi.rs follows these official declarations.
    let ngx_h = flat("include/nvsdk_ngx.h");
    for need in [
        "NVSDK_NGX_D3D12_Init_with_ProjectID(const char *InProjectId, NVSDK_NGX_EngineType InEngineType, const char *InEngineVersion, const wchar_t *InApplicationDataPath, ID3D12Device *InDevice, const NVSDK_NGX_FeatureCommonInfo *InFeatureInfo, NVSDK_NGX_Version InSDKVersion);",
        "NVSDK_NGX_D3D12_CreateFeature(ID3D12GraphicsCommandList *InCmdList, NVSDK_NGX_Feature InFeatureID, NVSDK_NGX_Parameter *InParameters, NVSDK_NGX_Handle **OutHandle);",
        "NVSDK_NGX_D3D12_EvaluateFeature(ID3D12GraphicsCommandList *InCmdList, const NVSDK_NGX_Handle *InFeatureHandle, const NVSDK_NGX_Parameter *InParameters, PFN_NVSDK_NGX_ProgressCallback InCallback = NULL);",
        "NVSDK_NGX_D3D12_GetCapabilityParameters(NVSDK_NGX_Parameter** OutParameters);",
        "NVSDK_NGX_D3D12_ReleaseFeature(NVSDK_NGX_Handle *InHandle);",
        "NVSDK_NGX_D3D12_Shutdown1(ID3D12Device *InDevice);",
    ] {
        assert!(ngx_h.contains(need), "nvsdk_ngx.h declaration changed: {need}");
    }
    let params_h = flat("include/nvsdk_ngx_params.h");
    for need in [
        "NVSDK_NGX_Parameter_GetVoidPointer(NVSDK_NGX_Parameter *InParameter, const char * InName, void **OutValue);",
        "NVSDK_NGX_Parameter_GetF(NVSDK_NGX_Parameter *InParameter, const char * InName, float *OutValue);",
        "NVSDK_NGX_Parameter_SetD3d12Resource(NVSDK_NGX_Parameter *InParameter, const char * InName, ID3D12Resource *InValue);",
    ] {
        assert!(params_h.contains(need), "nvsdk_ngx_params.h declaration changed: {need}");
    }

    let mut code = String::from("// Generated by build.rs from the pinned official NVIDIA headers (1162 SR).\n");
    let mut names = BTreeMap::new();
    for line in defs.lines() {
        let mut it = line.split_whitespace();
        if it.next() != Some("#define") {
            continue;
        }
        let (Some(k), Some(v)) = (it.next(), it.next()) else { continue };
        if let (Some(k), true) = (k.strip_prefix("NVSDK_NGX_Parameter_"), v.starts_with('"') && v.ends_with('"') && v.len() > 2) {
            names.insert(k.to_string(), v.to_string());
        }
    }
    for n in NAMES {
        let v = names.get(*n).unwrap_or_else(|| panic!("official header lacks NVSDK_NGX_Parameter_{n}"));
        code += &format!("pub const P_{}: &core::ffi::CStr = c{};\n", n.to_uppercase(), v);
    }
    for (rust, c) in [
        ("FEATURE_SUPER_SAMPLING", "NVSDK_NGX_Feature_SuperSampling"),
        ("ENGINE_TYPE_CUSTOM", "NVSDK_NGX_ENGINE_TYPE_CUSTOM"),
        ("FLAG_IS_HDR", "NVSDK_NGX_DLSS_Feature_Flags_IsHDR"),
        ("FLAG_MV_LOW_RES", "NVSDK_NGX_DLSS_Feature_Flags_MVLowRes"),
        ("FLAG_MV_JITTERED", "NVSDK_NGX_DLSS_Feature_Flags_MVJittered"),
        ("FLAG_DEPTH_INVERTED", "NVSDK_NGX_DLSS_Feature_Flags_DepthInverted"),
        ("FLAG_AUTO_EXPOSURE", "NVSDK_NGX_DLSS_Feature_Flags_AutoExposure"),
    ] {
        code += &format!("pub const {rust}: i32 = {};\n", enum_value(&defs, c));
    }
    // NVSDK_NGX_PerfQuality_Value is a plain sequential enum (no explicit values): read its order.
    let pq = defs.split("typedef enum NVSDK_NGX_PerfQuality_Value").nth(1).expect("PerfQuality enum").split('}').next().unwrap();
    let order: Vec<&str> = pq.lines().map(|l| l.trim().trim_end_matches(',')).filter(|l| l.starts_with("NVSDK_NGX_PerfQuality_Value_")).collect();
    assert!(order.iter().all(|l| !l.contains('=')), "PerfQuality enum got explicit values: {order:?}");
    for (i, n) in order.iter().enumerate() {
        code += &format!("pub const PQ_{}: i32 = {i};\n", n.trim_start_matches("NVSDK_NGX_PerfQuality_Value_").to_uppercase());
    }
    let api = defs.lines().find_map(|l| l.strip_prefix("#define NVSDK_NGX_VERSION_API_MACRO")).expect("version macro");
    let api = api.split_whitespace().next().unwrap();
    code += &format!("pub const NGX_VERSION_API: i32 = {};\n", i32::from_str_radix(api.trim_start_matches("0x"), 16).unwrap());
    fs::write(&out, code).unwrap();

    println!("cargo:rustc-cfg=ngx_sdk");
    println!("cargo:rustc-link-search=native={}", sdk.join("lib").display());
    println!("cargo:rustc-link-lib=static=nvsdk_ngx_s");
    for sys in ["advapi32", "version", "shell32", "ole32", "user32", "crypt32", "wintrust", "setupapi", "cfgmgr32", "shlwapi"] {
        println!("cargo:rustc-link-lib=dylib={sys}");
    }
}

fn enum_value(src: &str, name: &str) -> i64 {
    for line in src.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix(name) {
            let rest = rest.trim_start();
            if let Some(v) = rest.strip_prefix('=') {
                let v = v.trim().trim_end_matches(',').trim();
                let v = v.split_whitespace().collect::<Vec<_>>().join(" ");
                let v = v.trim_end_matches(',');
                // "1 << 3" form (feature flags) or a plain number.
                if let Some((a, b)) = v.split_once("<<") {
                    let a: i64 = a.trim().parse().unwrap();
                    let b: i64 = b.trim().trim_end_matches(',').split_whitespace().next().unwrap().trim_end_matches(',').parse().unwrap();
                    return a << b;
                }
                let v = v.split_whitespace().next().unwrap().trim_end_matches(',');
                return if let Some(h) = v.strip_prefix("0x") { i64::from_str_radix(h, 16).unwrap() } else { v.parse().unwrap() };
            }
        }
    }
    panic!("official header lacks enum value {name}");
}
