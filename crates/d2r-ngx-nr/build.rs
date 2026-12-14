//! 907: locate the verified official NGX SDK pieces (D2R_NGX_SDK), check their pinned
//! hashes, derive the DLSS Neural Rendering parameter names from the official header and
//! link the official static-CRT NGX loader. No NVIDIA header or library is in the repo.
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, env, fs, path::PathBuf};

// SHA-256 of the files produced by tools/ngx-nr/fetch_ngx_sdk.py (NVIDIA/DLSS 9981c63 =
// DLSS 310.9.16 SDK, and the RTX Remix rtx-remix-ngx_sdk_dlnr@2 package). The hand-written
// FFI in src/ffi.rs was checked against exactly these headers.
const PINS: &[(&str, &str)] = &[
    ("include/nvsdk_ngx.h", "dc38e7467cf415379c9d12ae1b6e4a494c453ed92720fb53e92aecb523e7b848"),
    ("include/nvsdk_ngx_defs.h", "ea23f33497cd274860d1c25a97644fce807dcb0037c594547203343103fad03e"),
    ("include/nvsdk_ngx_defs_dlssnr.h", "16b0ff55b136e6dd65ab8ef23b530e91f2f4fcd11f36d75e1175b9d99d7e0c5c"),
    ("include/nvsdk_ngx_params.h", "943bc8cc5cdae03b6303016fbad3183636f2335ae27a2d18776798c3b4efabbc"),
    // 911 Vulkan route (src/vk.rs was checked against these).
    ("include/nvsdk_ngx_vk.h", "2d364ce7132881eb669e9498fd570d74cba563b1fbebc82c235f8e1ad2dd8b6d"),
    ("include/nvsdk_ngx_defs_vk.h", "0a24d0861ace7d6b9362a67b7f08bea1b33ea123c5ce730b19133de8a891d031"),
    ("include/nvsdk_ngx_helpers_vk.h", "c192bff72138f12f770db48e12c1d8f712dfc81ea0e8e055ebb27d8dd1b31623"),
    ("include/nvsdk_ngx_helpers_dlssnr_vk.h", "821f1434c8888db742310f09ce22571f3da4195afdf338c8d1c07f0296d8dce0"),
    ("lib/nvsdk_ngx_s.lib", "7b9a5239c1145af5f645ab472aa066f9ea79db36ac819562312aae69d65f3765"),
];

fn main() {
    println!("cargo:rerun-if-env-changed=D2R_NGX_SDK");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(ngx_sdk)");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("ngx_consts.rs");
    let windows = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") && env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let sdk = env::var_os("D2R_NGX_SDK").map(PathBuf::from);
    let Some(sdk) = sdk.filter(|_| windows) else {
        fs::write(&out, "// D2R_NGX_SDK not set or not windows-msvc: NR stub build\n").unwrap();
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
    // 911: the hand-written Vulkan structs/functions in src/ffi.rs follow these official declarations.
    let flat = |rel: &str| fs::read_to_string(sdk.join(rel)).unwrap().split_whitespace().collect::<Vec<_>>().join(" ");
    let defs_vk = flat("include/nvsdk_ngx_defs_vk.h");
    for need in [
        "typedef enum NVSDK_NGX_Resource_VK_Type { NVSDK_NGX_RESOURCE_VK_TYPE_VK_IMAGEVIEW, NVSDK_NGX_RESOURCE_VK_TYPE_VK_BUFFER }",
        "typedef struct NVSDK_NGX_ImageViewInfo_VK { VkImageView ImageView; VkImage Image; VkImageSubresourceRange SubresourceRange; VkFormat Format; unsigned int Width; unsigned int Height; }",
        "typedef struct NVSDK_NGX_BufferInfo_VK { VkBuffer Buffer; unsigned int SizeInBytes; }",
        "NVSDK_NGX_BufferInfo_VK BufferInfo; } Resource; NVSDK_NGX_Resource_VK_Type Type; bool ReadWrite; } NVSDK_NGX_Resource_VK;",
    ] {
        assert!(defs_vk.contains(need), "nvsdk_ngx_defs_vk.h layout changed: {need}");
    }
    let defs_flat = flat("include/nvsdk_ngx_defs.h");
    for need in [
        "typedef struct NVSDK_NGX_FeatureDiscoveryInfo { NVSDK_NGX_Version SDKVersion; NVSDK_NGX_Feature FeatureID; NVSDK_NGX_Application_Identifier Identifier; const wchar_t* ApplicationDataPath; const NVSDK_NGX_FeatureCommonInfo* FeatureInfo; }",
        "typedef struct NVSDK_NGX_ProjectIdDescription { const char* ProjectId; NVSDK_NGX_EngineType EngineType; const char* EngineVersion; }",
        "NVSDK_NGX_Application_Identifier_Type_Project_Id = 1,",
        // A15: src/ffi.rs NVSDK_NGX_FeatureRequirement.
        "typedef struct NVSDK_NGX_FeatureRequirement {",
        "NVSDK_NGX_Feature_Support_Result FeatureSupported;",
        "unsigned int MinHWArchitecture;",
        "char MinOSVersion[255]; } NVSDK_NGX_FeatureRequirement;",
    ] {
        assert!(defs_flat.contains(need), "nvsdk_ngx_defs.h layout changed: {need}");
    }
    // A15: runtime_search.rs NGX_SUPPORT_* are the official NVSDK_NGX_Feature_Support_Result bits.
    for (name, v) in [("Supported", 0), ("CheckNotPresent", 1), ("DriverVersionUnsupported", 2), ("AdapterUnsupported", 4), ("OSVersionBelowMinimumSupported", 8), ("NotImplemented", 16)] {
        assert_eq!(enum_value(&defs, &format!("NVSDK_NGX_FeatureSupportResult_{name}")), v, "official header: NVSDK_NGX_FeatureSupportResult_{name} changed");
    }
    assert!(
        flat("include/nvsdk_ngx.h").contains("NVSDK_NGX_D3D12_GetFeatureRequirements(IDXGIAdapter *Adapter, const NVSDK_NGX_FeatureDiscoveryInfo *FeatureDiscoveryInfo, NVSDK_NGX_FeatureRequirement *OutSupported);"),
        "nvsdk_ngx.h declaration changed: NVSDK_NGX_D3D12_GetFeatureRequirements"
    );
    let vk_h = flat("include/nvsdk_ngx_vk.h");
    for need in [
        "NVSDK_NGX_VULKAN_Init_with_ProjectID(const char *InProjectId, NVSDK_NGX_EngineType InEngineType, const char *InEngineVersion, const wchar_t *InApplicationDataPath, VkInstance InInstance, VkPhysicalDevice InPD, VkDevice InDevice, PFN_vkGetInstanceProcAddr InGIPA, PFN_vkGetDeviceProcAddr InGDPA, const NVSDK_NGX_FeatureCommonInfo *InFeatureInfo, NVSDK_NGX_Version InSDKVersion);",
        "NVSDK_NGX_VULKAN_CreateFeature1(VkDevice InDevice, VkCommandBuffer InCmdList, NVSDK_NGX_Feature InFeatureID, NVSDK_NGX_Parameter *InParameters, NVSDK_NGX_Handle **OutHandle);",
        "NVSDK_NGX_VULKAN_EvaluateFeature_C(VkCommandBuffer InCmdList, const NVSDK_NGX_Handle *InFeatureHandle, const NVSDK_NGX_Parameter *InParameters, PFN_NVSDK_NGX_ProgressCallback_C InCallback);",
        "NVSDK_NGX_VULKAN_GetFeatureDeviceExtensionRequirements(VkInstance Instance, VkPhysicalDevice PhysicalDevice, const NVSDK_NGX_FeatureDiscoveryInfo *FeatureDiscoveryInfo, uint32_t *OutExtensionCount, VkExtensionProperties **OutExtensionProperties);",
        // A15: src/ffi.rs NVSDK_NGX_VULKAN_GetFeatureRequirements.
        "NVSDK_NGX_VULKAN_GetFeatureRequirements(const VkInstance Instance, const VkPhysicalDevice PhysicalDevice, const NVSDK_NGX_FeatureDiscoveryInfo *FeatureDiscoveryInfo, NVSDK_NGX_FeatureRequirement *OutSupported);",
    ] {
        assert!(vk_h.contains(need), "nvsdk_ngx_vk.h declaration changed: {need}");
    }
    let nr = fs::read_to_string(sdk.join("include/nvsdk_ngx_defs_dlssnr.h")).unwrap();
    // Lib.rs NR_RENDER_PRESETS is this official enum, value for value.
    for (letter, v) in [("Default", 0), ("A", 1), ("B", 2), ("C", 3), ("D", 4), ("E", 5), ("F", 6), ("G", 7)] {
        assert_eq!(enum_value(&nr, &format!("NVSDK_NGX_DLSSNR_Hint_Render_Preset_{letter}")), v, "official header: DLSSNR render preset {letter} changed");
    }
    assert!(flat("include/nvsdk_ngx_defs_dlssnr.h").contains("#define NVSDK_NGX_Parameter_DLSSNR_Hint_Render_Preset \"DLSSNR.Hint.Render.Preset\""), "official header: DLSSNR.Hint.Render.Preset changed");

    let mut code = String::from("// Generated by build.rs from the pinned official NVIDIA headers.\n");
    // String parameter names: #define NVSDK_NGX_Parameter_<NAME> "<value>"
    let mut names = BTreeMap::new();
    for src in [&defs, &nr] {
        for line in src.lines() {
            let mut it = line.split_whitespace();
            if it.next() != Some("#define") {
                continue;
            }
            let (Some(k), Some(v)) = (it.next(), it.next()) else { continue };
            if let (Some(k), true) = (k.strip_prefix("NVSDK_NGX_Parameter_"), v.starts_with('"') && v.ends_with('"') && v.len() > 2) {
                names.insert(k.to_string(), v.to_string());
            }
        }
    }
    for need in ["SizeInBytes", "DLSSNRGetStatsCallback", "Jitter_Offset_X", "Jitter_Offset_Y", "DLSSNR_Available", "DLSSNR_Color", "DLSSNR_Output", "DLSSNR_Depth", "DLSSNR_MVec", "DLSSNR_Style", "DLSSNR_SkinStructureStrength"] {
        assert!(names.contains_key(need), "official header lacks NVSDK_NGX_Parameter_{need}");
    }
    for (k, v) in &names {
        // SizeInBytes for the official DLSSNRGetStatsCallback stats query.
        if k.starts_with("DLSSNR") || k.starts_with("Jitter_Offset") || k == "SizeInBytes" {
            code += &format!("pub const {}: &core::ffi::CStr = c{};\n", k.to_uppercase(), v);
        }
    }
    // Feature id: NVSDK_NGX_Feature_DLSSNR = NVSDK_NGX_Feature_Reserved18 = <n>
    assert!(nr.contains("#define NVSDK_NGX_Feature_DLSSNR ((NVSDK_NGX_Feature)NVSDK_NGX_Feature_Reserved18)"));
    let reserved18 = enum_value(&defs, "NVSDK_NGX_Feature_Reserved18");
    code += &format!("pub const FEATURE_DLSSNR: i32 = {reserved18};\n");
    let api = defs.lines().find_map(|l| l.strip_prefix("#define NVSDK_NGX_VERSION_API_MACRO")).expect("version macro");
    let api = api.split_whitespace().next().unwrap();
    code += &format!("pub const NGX_VERSION_API: i32 = {};\n", i32::from_str_radix(api.trim_start_matches("0x"), 16).unwrap());
    code += &format!("pub const ENGINE_TYPE_CUSTOM: i32 = {};\n", enum_value(&defs, "NVSDK_NGX_ENGINE_TYPE_CUSTOM"));
    for (rust, c) in [("MASK_BLEND_NONE", "NVSDK_NGX_DLSSNR_Mask_Blend_Mode_None"), ("MASK_BLEND_MIN", "NVSDK_NGX_DLSSNR_Mask_Blend_Mode_Min")] {
        code += &format!("pub const {rust}: i32 = {};\n", enum_value(&nr, c));
    }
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
                let v = v.split_whitespace().next().unwrap().trim_end_matches(',');
                return if let Some(h) = v.strip_prefix("0x") { i64::from_str_radix(h, 16).unwrap() } else { v.parse().unwrap() };
            }
        }
    }
    panic!("official header lacks enum value {name}");
}
