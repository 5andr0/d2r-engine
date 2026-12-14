//! Minimal hand-written binding of the official C-linkage NGX D3D12 entry points used by
//! the retained C++ NR integration (artifacts/dlss-integration183/src/ngx_nr165.h), and (911)
//! the NVSDK_NGX_VULKAN_* entry points of nvsdk_ngx_vk.h / nvsdk_ngx_defs_vk.h.
//! Checked against the pinned headers in build.rs (DLSS 310.9.16 SDK, NVIDIA/DLSS 9981c63).
//! Only types needed by these calls are declared; parameter names come from build.rs.
#![allow(non_camel_case_types, non_snake_case, dead_code)]
use core::ffi::{c_char, c_int, c_uint, c_void};

pub type NVSDK_NGX_Result = c_uint;
pub const NVSDK_NGX_RESULT_SUCCESS: NVSDK_NGX_Result = 0x1;
/// NVSDK_NGX_FAILED(value): ((value) & 0xFFF00000) == NVSDK_NGX_Result_Fail (0xBAD00000)
pub fn failed(r: NVSDK_NGX_Result) -> bool {
    r & 0xFFF0_0000 == 0xBAD0_0000
}

#[repr(C)]
pub struct NVSDK_NGX_Parameter {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct NVSDK_NGX_Handle {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct NVSDK_NGX_PathListInfo {
    pub Path: *const *const u16,
    pub Length: c_uint,
}
pub type NVSDK_NGX_AppLogCallback = Option<unsafe extern "C" fn(message: *const c_char, level: c_int, source: c_int)>;
#[repr(C)]
pub struct NVSDK_NGX_LoggingInfo {
    pub LoggingCallback: NVSDK_NGX_AppLogCallback,
    pub MinimumLoggingLevel: c_int,
    pub DisableOtherLoggingSinks: bool,
}
#[repr(C)]
pub struct NVSDK_NGX_FeatureCommonInfo {
    pub PathListInfo: NVSDK_NGX_PathListInfo,
    pub InternalData: *mut c_void,
    pub LoggingInfo: NVSDK_NGX_LoggingInfo,
}
pub const NVSDK_NGX_LOGGING_LEVEL_ON: c_int = 1;

// ID3D12Device*, ID3D12GraphicsCommandList*, ID3D12Resource* are passed as raw COM pointers.
unsafe extern "C" {
    pub fn NVSDK_NGX_D3D12_Init_with_ProjectID(
        InProjectId: *const c_char,
        InEngineType: c_int,
        InEngineVersion: *const c_char,
        InApplicationDataPath: *const u16,
        InDevice: *mut c_void,
        InFeatureInfo: *const NVSDK_NGX_FeatureCommonInfo,
        InSDKVersion: c_int,
    ) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_D3D12_Shutdown1(InDevice: *mut c_void) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_D3D12_GetCapabilityParameters(OutParameters: *mut *mut NVSDK_NGX_Parameter) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_D3D12_DestroyParameters(InParameters: *mut NVSDK_NGX_Parameter) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_D3D12_CreateFeature(
        InCmdList: *mut c_void,
        InFeatureID: c_int,
        InParameters: *mut NVSDK_NGX_Parameter,
        OutHandle: *mut *mut NVSDK_NGX_Handle,
    ) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_D3D12_EvaluateFeature(
        InCmdList: *mut c_void,
        InFeatureHandle: *const NVSDK_NGX_Handle,
        InParameters: *const NVSDK_NGX_Parameter,
        InCallback: *const c_void,
    ) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_D3D12_ReleaseFeature(InHandle: *mut NVSDK_NGX_Handle) -> NVSDK_NGX_Result;

    pub fn NVSDK_NGX_Parameter_SetUI(InParameter: *mut NVSDK_NGX_Parameter, InName: *const c_char, InValue: c_uint);
    pub fn NVSDK_NGX_Parameter_SetI(InParameter: *mut NVSDK_NGX_Parameter, InName: *const c_char, InValue: c_int);
    pub fn NVSDK_NGX_Parameter_SetF(InParameter: *mut NVSDK_NGX_Parameter, InName: *const c_char, InValue: f32);
    pub fn NVSDK_NGX_Parameter_SetD3d12Resource(InParameter: *mut NVSDK_NGX_Parameter, InName: *const c_char, InValue: *mut c_void);
    pub fn NVSDK_NGX_Parameter_GetI(InParameter: *mut NVSDK_NGX_Parameter, InName: *const c_char, OutValue: *mut c_int) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_Parameter_GetUI(InParameter: *mut NVSDK_NGX_Parameter, InName: *const c_char, OutValue: *mut c_uint) -> NVSDK_NGX_Result;
    // nvsdk_ngx_params.h, for the DLSSNRGetStatsCallback stats query.
    pub fn NVSDK_NGX_Parameter_GetULL(InParameter: *mut NVSDK_NGX_Parameter, InName: *const c_char, OutValue: *mut u64) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_Parameter_GetVoidPointer(InParameter: *mut NVSDK_NGX_Parameter, InName: *const c_char, OutValue: *mut *mut c_void) -> NVSDK_NGX_Result;
}

// ---- 911: Vulkan (nvsdk_ngx_vk.h, nvsdk_ngx_defs_vk.h, nvsdk_ngx_defs.h discovery types) ----

/// NVSDK_NGX_ImageViewInfo_VK: VkImageView, VkImage, VkImageSubresourceRange, VkFormat, Width, Height.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct NVSDK_NGX_ImageViewInfo_VK {
    pub ImageView: u64,
    pub Image: u64,
    /// aspectMask, baseMipLevel, levelCount, baseArrayLayer, layerCount.
    pub SubresourceRange: [c_uint; 5],
    pub Format: c_int,
    pub Width: c_uint,
    pub Height: c_uint,
}
/// NVSDK_NGX_BufferInfo_VK (union member; only its size matters here).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct NVSDK_NGX_BufferInfo_VK {
    pub Buffer: u64,
    pub SizeInBytes: c_uint,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub union NVSDK_NGX_Resource_VK_Union {
    pub ImageViewInfo: NVSDK_NGX_ImageViewInfo_VK,
    pub BufferInfo: NVSDK_NGX_BufferInfo_VK,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct NVSDK_NGX_Resource_VK {
    pub Resource: NVSDK_NGX_Resource_VK_Union,
    /// NVSDK_NGX_Resource_VK_Type: 0 = VK_IMAGEVIEW, 1 = VK_BUFFER (checked in build.rs).
    pub Type: c_int,
    pub ReadWrite: bool,
}
pub const NVSDK_NGX_RESOURCE_VK_TYPE_VK_IMAGEVIEW: c_int = 0;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NVSDK_NGX_ProjectIdDescription {
    pub ProjectId: *const c_char,
    pub EngineType: c_int,
    pub EngineVersion: *const c_char,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub union NVSDK_NGX_Application_Identifier_v {
    pub ProjectDesc: NVSDK_NGX_ProjectIdDescription,
    pub ApplicationId: u64,
}
#[repr(C)]
pub struct NVSDK_NGX_Application_Identifier {
    /// NVSDK_NGX_Application_Identifier_Type: 1 = Project_Id.
    pub IdentifierType: c_int,
    pub v: NVSDK_NGX_Application_Identifier_v,
}
pub const NVSDK_NGX_APPLICATION_IDENTIFIER_TYPE_PROJECT_ID: c_int = 1;
#[repr(C)]
pub struct NVSDK_NGX_FeatureDiscoveryInfo {
    pub SDKVersion: c_int,
    pub FeatureID: c_int,
    pub Identifier: NVSDK_NGX_Application_Identifier,
    pub ApplicationDataPath: *const u16,
    pub FeatureInfo: *const NVSDK_NGX_FeatureCommonInfo,
}
/// A15: NVSDK_NGX_FeatureRequirement (nvsdk_ngx_defs.h; layout checked in build.rs). `FeatureSupported` is a
/// bitfield of NVSDK_NGX_Feature_Support_Result values (0 = supported), valid only when the query returned
/// NVSDK_NGX_Result_Success; `MinHWArchitecture` is an NvAPI NV_GPU_ARCHITECTURE_ID value.
#[repr(C)]
pub struct NVSDK_NGX_FeatureRequirement {
    pub FeatureSupported: c_uint,
    pub MinHWArchitecture: c_uint,
    pub MinOSVersion: [c_char; 255],
}
// A15 (nvsdk_ngx.h): "NVSDK_NGX_Init does NOT need to be called before calling this function." The adapter is
// the IDXGIAdapter* the graphics device was created on (raw COM pointer).
unsafe extern "C" {
    pub fn NVSDK_NGX_D3D12_GetFeatureRequirements(
        Adapter: *mut c_void,
        FeatureDiscoveryInfo: *const NVSDK_NGX_FeatureDiscoveryInfo,
        OutSupported: *mut NVSDK_NGX_FeatureRequirement,
    ) -> NVSDK_NGX_Result;
}
/// VkExtensionProperties.
#[repr(C)]
pub struct VkExtensionProperties {
    pub extensionName: [c_char; 256],
    pub specVersion: u32,
}

// VkInstance / VkPhysicalDevice / VkDevice / VkCommandBuffer are dispatchable handles (pointers);
// PFN_vkGetInstanceProcAddr / PFN_vkGetDeviceProcAddr are passed as raw function pointers.
unsafe extern "C" {
    pub fn NVSDK_NGX_VULKAN_GetFeatureInstanceExtensionRequirements(
        FeatureDiscoveryInfo: *const NVSDK_NGX_FeatureDiscoveryInfo,
        OutExtensionCount: *mut u32,
        OutExtensionProperties: *mut *mut VkExtensionProperties,
    ) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_VULKAN_GetFeatureDeviceExtensionRequirements(
        Instance: *mut c_void,
        PhysicalDevice: *mut c_void,
        FeatureDiscoveryInfo: *const NVSDK_NGX_FeatureDiscoveryInfo,
        OutExtensionCount: *mut u32,
        OutExtensionProperties: *mut *mut VkExtensionProperties,
    ) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_VULKAN_Init_with_ProjectID(
        InProjectId: *const c_char,
        InEngineType: c_int,
        InEngineVersion: *const c_char,
        InApplicationDataPath: *const u16,
        InInstance: *mut c_void,
        InPD: *mut c_void,
        InDevice: *mut c_void,
        InGIPA: *const c_void,
        InGDPA: *const c_void,
        InFeatureInfo: *const NVSDK_NGX_FeatureCommonInfo,
        InSDKVersion: c_int,
    ) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_VULKAN_Shutdown1(InDevice: *mut c_void) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_VULKAN_GetCapabilityParameters(OutParameters: *mut *mut NVSDK_NGX_Parameter) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_VULKAN_DestroyParameters(InParameters: *mut NVSDK_NGX_Parameter) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_VULKAN_CreateFeature1(
        InDevice: *mut c_void,
        InCmdList: *mut c_void,
        InFeatureID: c_int,
        InParameters: *mut NVSDK_NGX_Parameter,
        OutHandle: *mut *mut NVSDK_NGX_Handle,
    ) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_VULKAN_EvaluateFeature_C(
        InCmdList: *mut c_void,
        InFeatureHandle: *const NVSDK_NGX_Handle,
        InParameters: *const NVSDK_NGX_Parameter,
        InCallback: *const c_void,
    ) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_VULKAN_ReleaseFeature(InHandle: *mut NVSDK_NGX_Handle) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_Parameter_SetVoidPointer(InParameter: *mut NVSDK_NGX_Parameter, InName: *const c_char, InValue: *mut c_void);
    // A15 (nvsdk_ngx_vk.h): pre-Init requirements query on the VkInstance / VkPhysicalDevice in use.
    pub fn NVSDK_NGX_VULKAN_GetFeatureRequirements(
        Instance: *mut c_void,
        PhysicalDevice: *mut c_void,
        FeatureDiscoveryInfo: *const NVSDK_NGX_FeatureDiscoveryInfo,
        OutSupported: *mut NVSDK_NGX_FeatureRequirement,
    ) -> NVSDK_NGX_Result;
}
