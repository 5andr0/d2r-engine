//! Minimal hand-written binding of the official C-linkage NGX D3D12 entry points used for DLSS
//! Super Resolution. Checked against the pinned headers in build.rs (DLSS SDK 310.9.16,
//! NVIDIA/DLSS 9981c63); the same entry points as crates/d2r-ngx-nr/src/ffi.rs plus the
//! getters the official optimal-settings helper uses.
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

/// PFN_NVSDK_NGX_DLSS_GetOptimalSettingsCallback (stored in the capability parameters under
/// NVSDK_NGX_Parameter_DLSSOptimalSettingsCallback by the SR runtime).
pub type OptimalSettingsCallback = unsafe extern "C" fn(InParams: *mut NVSDK_NGX_Parameter) -> NVSDK_NGX_Result;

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
    pub fn NVSDK_NGX_D3D12_CreateFeature(InCmdList: *mut c_void, InFeatureID: c_int, InParameters: *mut NVSDK_NGX_Parameter, OutHandle: *mut *mut NVSDK_NGX_Handle) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_D3D12_EvaluateFeature(InCmdList: *mut c_void, InFeatureHandle: *const NVSDK_NGX_Handle, InParameters: *const NVSDK_NGX_Parameter, InCallback: *const c_void) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_D3D12_ReleaseFeature(InHandle: *mut NVSDK_NGX_Handle) -> NVSDK_NGX_Result;

    pub fn NVSDK_NGX_Parameter_SetUI(InParameter: *mut NVSDK_NGX_Parameter, InName: *const c_char, InValue: c_uint);
    pub fn NVSDK_NGX_Parameter_SetI(InParameter: *mut NVSDK_NGX_Parameter, InName: *const c_char, InValue: c_int);
    pub fn NVSDK_NGX_Parameter_SetF(InParameter: *mut NVSDK_NGX_Parameter, InName: *const c_char, InValue: f32);
    pub fn NVSDK_NGX_Parameter_SetD3d12Resource(InParameter: *mut NVSDK_NGX_Parameter, InName: *const c_char, InValue: *mut c_void);
    pub fn NVSDK_NGX_Parameter_GetI(InParameter: *mut NVSDK_NGX_Parameter, InName: *const c_char, OutValue: *mut c_int) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_Parameter_GetUI(InParameter: *mut NVSDK_NGX_Parameter, InName: *const c_char, OutValue: *mut c_uint) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_Parameter_GetF(InParameter: *mut NVSDK_NGX_Parameter, InName: *const c_char, OutValue: *mut f32) -> NVSDK_NGX_Result;
    pub fn NVSDK_NGX_Parameter_GetVoidPointer(InParameter: *mut NVSDK_NGX_Parameter, InName: *const c_char, OutValue: *mut *mut c_void) -> NVSDK_NGX_Result;
}
