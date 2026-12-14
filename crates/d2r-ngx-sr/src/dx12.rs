//! D3D12 SR owner: NGX init on wgpu's device, capability + optimal-settings queries, feature
//! create, and evaluations recorded into an own command-list ring and executed on wgpu's queue.
use crate::{consts as c, ffi, CreateSpec, EvalInput, Optimal, Result, SrError, SrMode, SrState, SrTextures};
use std::ffi::{c_char, c_int, c_void, CStr};
use std::io::Write;
use std::mem::{transmute_copy, ManuallyDrop};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use wgpu::hal::api::Dx12;
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO};
use windows::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};

/// Project identity of the retained C++ NGX hosts (ngx_nr165.h; same as d2r-ngx-nr), engine CUSTOM.
const PROJECT_ID: &CStr = c"17ce63f6-dbe0-4753-845b-8165b8fa2ad3";
const ENGINE_VERSION: &CStr = c"D2RVS";
const RING: usize = 3;

static NGX_LOG: Mutex<Option<std::fs::File>> = Mutex::new(None);

unsafe extern "C" fn ngx_log(message: *const c_char, level: c_int, source: c_int) {
    if message.is_null() {
        return;
    }
    let s = unsafe { CStr::from_ptr(message) }.to_string_lossy();
    if let Ok(mut g) = NGX_LOG.lock() {
        if let Some(f) = g.as_mut() {
            let _ = write!(f, "[level {level} feature {source}] {s}");
            if !s.ends_with('\n') {
                let _ = writeln!(f);
            }
        }
    }
}

fn wide(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn hr<T>(what: &str, r: windows::core::Result<T>) -> Result<T> {
    r.map_err(|e| SrError::Backend(format!("{what}: {e}")))
}

fn check(call: &'static str, r: ffi::NVSDK_NGX_Result) -> Result<()> {
    if ffi::failed(r) { Err(SrError::Ngx { call, code: r }) } else { Ok(()) }
}

fn d3d_state(s: SrState, read: bool) -> D3D12_RESOURCE_STATES {
    match s {
        SrState::CopyDst => D3D12_RESOURCE_STATE_COPY_DEST,
        SrState::CopySrc => D3D12_RESOURCE_STATE_COPY_SOURCE,
        SrState::Storage => D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        SrState::RenderTarget => D3D12_RESOURCE_STATE_RENDER_TARGET,
        SrState::Resource if read => D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
        SrState::Resource => D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
    }
}

fn transition(r: &ID3D12Resource, before: D3D12_RESOURCE_STATES, after: D3D12_RESOURCE_STATES) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: unsafe { transmute_copy(r) },
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: before,
                StateAfter: after,
            }),
        },
    }
}

fn uav_barrier(r: &ID3D12Resource) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 { UAV: ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER { pResource: unsafe { transmute_copy(r) } }) },
    }
}

fn raw(t: &wgpu::Texture) -> Result<ID3D12Resource> {
    Ok(unsafe { t.as_hal::<Dx12>().ok_or_else(|| SrError::Unavailable("wgpu texture is not DX12".into()))?.raw_resource().clone() })
}

struct Slot {
    alloc: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    fence_value: u64,
    ts_pending: bool,
}

/// A created SR feature (one per render/output size and mode).
pub struct SrFeature {
    handle: *mut ffi::NVSDK_NGX_Handle,
    pub spec: CreateSpec,
}

/// NGX on one wgpu DX12 device (D3D12 objects are free-threaded; NGX calls must stay on one thread).
pub struct SrNgx {
    /// dlsskeys step 3: this owner's hold on the device's one NGX Init (d2r_ngx_nr::owner); dropped
    /// after DestroyParameters, it runs Shutdown1 only when it was the last user.
    lease: Option<d2r_ngx_nr::owner::Lease>,
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    next_value: u64,
    slots: Vec<Slot>,
    next_slot: usize,
    params: *mut ffi::NVSDK_NGX_Parameter,
    timestamps: ID3D12QueryHeap,
    ts_readback: ID3D12Resource,
    ts_frequency: f64,
    gpu_ms: Vec<f64>,
    log: Vec<String>,
}

impl SrNgx {
    /// NGX init (project id, engine CUSTOM, runtime search path = `runtime_dirs`, NGX logs into
    /// `log_dir`) and capability parameters.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, runtime_dirs: &[PathBuf], log_dir: &Path) -> Result<Self> {
        let raw_device = unsafe { device.as_hal::<Dx12>() }.ok_or_else(|| SrError::Unavailable("wgpu device is not DX12".into()))?.raw_device().clone();
        let raw_queue = unsafe { queue.as_hal::<Dx12>() }.ok_or_else(|| SrError::Unavailable("wgpu queue is not DX12".into()))?.as_raw().clone();
        Self::new_raw(raw_device, raw_queue, runtime_dirs, log_dir)
    }

    /// As [`SrNgx::new`] on raw D3D12 objects.
    pub fn new_raw(raw_device: ID3D12Device, raw_queue: ID3D12CommandQueue, runtime_dirs: &[PathBuf], log_dir: &Path) -> Result<Self> {
        let _ = std::fs::create_dir_all(log_dir);
        if let Ok(f) = std::fs::File::create(log_dir.join("ngx_sr_callback.log")) {
            *NGX_LOG.lock().unwrap() = Some(f);
        }
        let fence: ID3D12Fence = hr("CreateFence", unsafe { raw_device.CreateFence(0, D3D12_FENCE_FLAG_NONE) })?;
        let mut timestamps: Option<ID3D12QueryHeap> = None;
        hr("CreateQueryHeap", unsafe { raw_device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: (2 * RING) as u32, NodeMask: 0 }, &mut timestamps) })?;
        let mut ts_readback: Option<ID3D12Resource> = None;
        let rb_desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Alignment: 0,
            Width: (16 * RING) as u64,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN,
            SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_NONE,
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
        hr("CreateCommittedResource(readback)", unsafe { raw_device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &rb_desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut ts_readback) })?;
        let ts_frequency = hr("GetTimestampFrequency", unsafe { raw_queue.GetTimestampFrequency() })? as f64;
        let mut slots = Vec::new();
        for _ in 0..RING {
            let alloc: ID3D12CommandAllocator = hr("CreateCommandAllocator", unsafe { raw_device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT) })?;
            let list: ID3D12GraphicsCommandList = hr("CreateCommandList", unsafe { raw_device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None) })?;
            hr("Close", unsafe { list.Close() })?;
            slots.push(Slot { alloc, list, fence_value: 0, ts_pending: false });
        }
        let mut me = SrNgx {
            lease: None,
            device: raw_device,
            queue: raw_queue,
            fence,
            next_value: 1,
            slots,
            next_slot: 0,
            params: std::ptr::null_mut(),
            timestamps: timestamps.ok_or_else(|| SrError::Backend("no query heap".into()))?,
            ts_readback: ts_readback.ok_or_else(|| SrError::Backend("no readback".into()))?,
            ts_frequency,
            gpu_ms: Vec::new(),
            log: Vec::new(),
        };
        // dlsskeys step 3: the device's one NGX Init (owner): the first user initialises with its runtime
        // folders first and every registered runtime folder after them; a later user shares that Init.
        let lease = d2r_ngx_nr::owner::acquire(me.device.as_raw() as usize, runtime_dirs, "DLSS SR", |dirs| me.init_call(dirs, log_dir), shutdown(&me.device));
        let r = match &lease {
            Ok(l) => l.init_code,
            Err(r) => *r,
        };
        me.log.push(format!("Init=0x{r:X}{}", if lease.as_ref().is_ok_and(|l| !l.did_init) { " (shared with the device's other NGX user)" } else { "" }));
        check("Init", r)?;
        me.lease = lease.ok();
        let mut p = std::ptr::null_mut();
        let r = unsafe {
            let _c = d2r_ngx_nr::owner::calls();
            ffi::NVSDK_NGX_D3D12_GetCapabilityParameters(&mut p)
        };
        me.log.push(format!("GetCapabilityParameters=0x{r:X}"));
        check("GetCapabilityParameters", r)?;
        me.params = p;
        Ok(me)
    }

    fn init_call(&self, runtime_dirs: &[PathBuf], log_dir: &Path) -> ffi::NVSDK_NGX_Result {
        let wides: Vec<Vec<u16>> = runtime_dirs.iter().map(|d| wide(d)).collect();
        let paths: Vec<*const u16> = wides.iter().map(|w| w.as_ptr()).collect();
        let info = ffi::NVSDK_NGX_FeatureCommonInfo {
            PathListInfo: ffi::NVSDK_NGX_PathListInfo { Path: paths.as_ptr(), Length: paths.len() as u32 },
            InternalData: std::ptr::null_mut(),
            LoggingInfo: ffi::NVSDK_NGX_LoggingInfo { LoggingCallback: Some(ngx_log), MinimumLoggingLevel: ffi::NVSDK_NGX_LOGGING_LEVEL_ON, DisableOtherLoggingSinks: false },
        };
        let logs_w = wide(log_dir);
        unsafe { ffi::NVSDK_NGX_D3D12_Init_with_ProjectID(PROJECT_ID.as_ptr(), c::ENGINE_TYPE_CUSTOM, ENGINE_VERSION.as_ptr(), logs_w.as_ptr(), self.device.as_raw(), &info, c::NGX_VERSION_API) }
    }

    /// Diagnostic: a second Init on the same device (does NGX accept a second owner, e.g. NR
    /// beside SR?). Returns the raw result code.
    pub fn second_init_code(&self, runtime_dirs: &[PathBuf], log_dir: &Path) -> u32 {
        self.init_call(runtime_dirs, log_dir)
    }

    /// Lines logged by init / create / evaluate (result codes).
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// Capability query (official SuperSampling.* names); read-only diagnostics.
    pub fn capability(&self) -> Vec<String> {
        let p = self.params;
        let mut out = Vec::new();
        for (name, key) in [("SuperSampling.Available", c::P_SUPERSAMPLING_AVAILABLE), ("SuperSampling.NeedsUpdatedDriver", c::P_SUPERSAMPLING_NEEDSUPDATEDDRIVER), ("SuperSampling.FeatureInitResult", c::P_SUPERSAMPLING_FEATUREINITRESULT)] {
            let mut v: c_int = -1;
            let r = unsafe { ffi::NVSDK_NGX_Parameter_GetI(p, key.as_ptr(), &mut v) };
            out.push(format!("{name}={v} (0x{:X}) get=0x{r:X}", v as u32));
        }
        for (name, key) in [("SuperSampling.MinDriverVersionMajor", c::P_SUPERSAMPLING_MINDRIVERVERSIONMAJOR), ("SuperSampling.MinDriverVersionMinor", c::P_SUPERSAMPLING_MINDRIVERVERSIONMINOR)] {
            let mut v: u32 = 0;
            let r = unsafe { ffi::NVSDK_NGX_Parameter_GetUI(p, key.as_ptr(), &mut v) };
            out.push(format!("{name}={v} get=0x{r:X}"));
        }
        out
    }

    pub fn available(&self) -> bool {
        let mut v: c_int = 0;
        let r = unsafe { ffi::NVSDK_NGX_Parameter_GetI(self.params, c::P_SUPERSAMPLING_AVAILABLE.as_ptr(), &mut v) };
        !ffi::failed(r) && v != 0
    }

    /// The official NGX_DLSS_GET_OPTIMAL_SETTINGS logic (nvsdk_ngx_helpers.h): the runtime's
    /// DLSSOptimalSettingsCallback with Width/Height/PerfQualityValue/RTXValue set; reads
    /// OutWidth/OutHeight, the dynamic min/max render size and Sharpness.
    pub fn optimal(&self, mode: SrMode, out_w: u32, out_h: u32) -> Optimal {
        let p = self.params;
        let mut o = Optimal { mode, out_w, out_h, render_w: out_w, render_h: out_h, min_w: 0, min_h: 0, max_w: 0, max_h: 0, sharpness: 0.0, result: 0 };
        let mut cb: *mut c_void = std::ptr::null_mut();
        unsafe { ffi::NVSDK_NGX_Parameter_GetVoidPointer(p, c::P_DLSSOPTIMALSETTINGSCALLBACK.as_ptr(), &mut cb) };
        if cb.is_null() {
            o.result = 0xBAD0_0001; // NVSDK_NGX_Result_FAIL_OutOfDate, as the official helper returns
            return o;
        }
        unsafe {
            ffi::NVSDK_NGX_Parameter_SetUI(p, c::P_WIDTH.as_ptr(), out_w);
            ffi::NVSDK_NGX_Parameter_SetUI(p, c::P_HEIGHT.as_ptr(), out_h);
            ffi::NVSDK_NGX_Parameter_SetI(p, c::P_PERFQUALITYVALUE.as_ptr(), perf_quality(mode));
            ffi::NVSDK_NGX_Parameter_SetI(p, c::P_RTXVALUE.as_ptr(), 0);
            let f: ffi::OptimalSettingsCallback = std::mem::transmute(cb);
            o.result = f(p);
            if ffi::failed(o.result) {
                return o;
            }
            ffi::NVSDK_NGX_Parameter_GetUI(p, c::P_OUTWIDTH.as_ptr(), &mut o.render_w);
            ffi::NVSDK_NGX_Parameter_GetUI(p, c::P_OUTHEIGHT.as_ptr(), &mut o.render_h);
            o.max_w = o.render_w;
            o.max_h = o.render_h;
            o.min_w = o.render_w;
            o.min_h = o.render_h;
            ffi::NVSDK_NGX_Parameter_GetUI(p, c::P_DLSS_GET_DYNAMIC_MAX_RENDER_WIDTH.as_ptr(), &mut o.max_w);
            ffi::NVSDK_NGX_Parameter_GetUI(p, c::P_DLSS_GET_DYNAMIC_MAX_RENDER_HEIGHT.as_ptr(), &mut o.max_h);
            ffi::NVSDK_NGX_Parameter_GetUI(p, c::P_DLSS_GET_DYNAMIC_MIN_RENDER_WIDTH.as_ptr(), &mut o.min_w);
            ffi::NVSDK_NGX_Parameter_GetUI(p, c::P_DLSS_GET_DYNAMIC_MIN_RENDER_HEIGHT.as_ptr(), &mut o.min_h);
            ffi::NVSDK_NGX_Parameter_GetF(p, c::P_SHARPNESS.as_ptr(), &mut o.sharpness);
        }
        o
    }

    fn wait(&self, value: u64) -> Result<()> {
        if value > 0 && unsafe { self.fence.GetCompletedValue() } < value {
            hr("SetEventOnCompletion", unsafe { self.fence.SetEventOnCompletion(value, HANDLE::default()) })?;
        }
        Ok(())
    }

    /// Takes the next ring slot (waits for its previous use and collects its GPU timestamps).
    fn begin(&mut self) -> Result<(usize, ID3D12GraphicsCommandList)> {
        let slot = self.next_slot;
        self.next_slot = (self.next_slot + 1) % RING;
        self.wait(self.slots[slot].fence_value)?;
        self.collect(slot);
        let s = &self.slots[slot];
        hr("Allocator.Reset", unsafe { s.alloc.Reset() })?;
        hr("List.Reset", unsafe { s.list.Reset(&s.alloc, None) })?;
        Ok((slot, s.list.clone()))
    }

    fn collect(&mut self, slot: usize) {
        if !self.slots[slot].ts_pending {
            return;
        }
        self.slots[slot].ts_pending = false;
        let mut ptr = std::ptr::null_mut();
        let range = D3D12_RANGE { Begin: 16 * slot, End: 16 * slot + 16 };
        if unsafe { self.ts_readback.Map(0, Some(&range), Some(&mut ptr)) }.is_ok() {
            let t = unsafe { std::slice::from_raw_parts((ptr as *const u8).add(16 * slot) as *const u64, 2) };
            if t[1] >= t[0] {
                self.gpu_ms.push((t[1] - t[0]) as f64 * 1e3 / self.ts_frequency);
            }
            unsafe { self.ts_readback.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 })) };
        }
    }

    /// Closes and executes the slot's list on wgpu's queue, signals the next fence value.
    fn finish(&mut self, slot: usize, list: ID3D12GraphicsCommandList) -> Result<u64> {
        hr("List.Close", unsafe { list.Close() })?;
        let generic: ID3D12CommandList = hr("cast", list.cast())?;
        unsafe { self.queue.ExecuteCommandLists(&[Some(generic)]) };
        let value = self.next_value;
        self.next_value += 1;
        hr("Signal", unsafe { self.queue.Signal(&self.fence, value) })?;
        self.slots[slot].fence_value = value;
        Ok(value)
    }

    /// Creates the SR feature (the official NGX_D3D12_CREATE_DLSS_EXT parameter set) on an own
    /// list executed on wgpu's queue, and waits for it.
    pub fn create(&mut self, spec: CreateSpec) -> Result<SrFeature> {
        let p = self.params;
        unsafe {
            ffi::NVSDK_NGX_Parameter_SetUI(p, c::P_CREATIONNODEMASK.as_ptr(), 1);
            ffi::NVSDK_NGX_Parameter_SetUI(p, c::P_VISIBILITYNODEMASK.as_ptr(), 1);
            ffi::NVSDK_NGX_Parameter_SetUI(p, c::P_WIDTH.as_ptr(), spec.render_w);
            ffi::NVSDK_NGX_Parameter_SetUI(p, c::P_HEIGHT.as_ptr(), spec.render_h);
            ffi::NVSDK_NGX_Parameter_SetUI(p, c::P_OUTWIDTH.as_ptr(), spec.out_w);
            ffi::NVSDK_NGX_Parameter_SetUI(p, c::P_OUTHEIGHT.as_ptr(), spec.out_h);
            ffi::NVSDK_NGX_Parameter_SetI(p, c::P_PERFQUALITYVALUE.as_ptr(), perf_quality(spec.mode));
            ffi::NVSDK_NGX_Parameter_SetI(p, c::P_DLSS_FEATURE_CREATE_FLAGS.as_ptr(), spec.flags);
            ffi::NVSDK_NGX_Parameter_SetI(p, c::P_DLSS_ENABLE_OUTPUT_SUBRECTS.as_ptr(), 0);
        }
        let (slot, list) = self.begin()?;
        let mut handle = std::ptr::null_mut();
        let r = unsafe {
            let _c = d2r_ngx_nr::owner::calls();
            ffi::NVSDK_NGX_D3D12_CreateFeature(list.as_raw(), c::FEATURE_SUPER_SAMPLING, p, &mut handle)
        };
        let value = self.finish(slot, list)?;
        self.wait(value)?;
        self.log.push(format!("Create {} render {}x{} out {}x{} flags 0x{:X} = 0x{r:X}", spec.mode.name(), spec.render_w, spec.render_h, spec.out_w, spec.out_h, spec.flags));
        check("Create", r)?;
        Ok(SrFeature { handle, spec })
    }

    /// Records and executes one evaluation on wgpu's queue (call after the wgpu submit that
    /// writes the inputs and before the submit that reads the output). Returns the fence value.
    pub fn evaluate(&mut self, f: &SrFeature, t: &SrTextures, e: &EvalInput) -> Result<u64> {
        let p = self.params;
        let color = raw(t.color.0)?;
        let depth = raw(t.depth.0)?;
        let mvec = raw(t.mvec.0)?;
        let output = raw(t.output.0)?;
        let exposure = match t.exposure {
            Some((tex, s)) => Some((raw(tex)?, s)),
            None => None,
        };
        let read = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let uav = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        let mut to = Vec::new();
        let mut back = Vec::new();
        let mut add = |r: &ID3D12Resource, s: SrState, want: D3D12_RESOURCE_STATES| {
            let have = d3d_state(s, true);
            if have != want {
                to.push(transition(r, have, want));
                back.push(transition(r, want, have));
            }
        };
        add(&color, t.color.1, read);
        add(&depth, t.depth.1, read);
        add(&mvec, t.mvec.1, read);
        if let Some((r, s)) = &exposure {
            add(r, *s, read);
        }
        add(&output, t.output.1, uav);
        let (slot, list) = self.begin()?;
        let null = std::ptr::null_mut();
        unsafe {
            if !to.is_empty() {
                list.ResourceBarrier(&to);
            }
            use ffi::{NVSDK_NGX_Parameter_SetD3d12Resource as res, NVSDK_NGX_Parameter_SetF as sf, NVSDK_NGX_Parameter_SetI as si, NVSDK_NGX_Parameter_SetUI as su};
            res(p, c::P_COLOR.as_ptr(), color.as_raw());
            res(p, c::P_OUTPUT.as_ptr(), output.as_raw());
            res(p, c::P_DEPTH.as_ptr(), depth.as_raw());
            res(p, c::P_MOTIONVECTORS.as_ptr(), mvec.as_raw());
            res(p, c::P_TRANSPARENCYMASK.as_ptr(), null);
            res(p, c::P_EXPOSURETEXTURE.as_ptr(), exposure.as_ref().map_or(null, |(r, _)| r.as_raw()));
            res(p, c::P_DLSS_INPUT_BIAS_CURRENT_COLOR_MASK.as_ptr(), null);
            sf(p, c::P_JITTER_OFFSET_X.as_ptr(), e.jitter.0);
            sf(p, c::P_JITTER_OFFSET_Y.as_ptr(), e.jitter.1);
            sf(p, c::P_SHARPNESS.as_ptr(), e.sharpness);
            si(p, c::P_RESET.as_ptr(), e.reset as i32);
            sf(p, c::P_MV_SCALE_X.as_ptr(), if e.mv_scale.0 == 0.0 { 1.0 } else { e.mv_scale.0 });
            sf(p, c::P_MV_SCALE_Y.as_ptr(), if e.mv_scale.1 == 0.0 { 1.0 } else { e.mv_scale.1 });
            for k in [
                c::P_DLSS_INPUT_COLOR_SUBRECT_BASE_X,
                c::P_DLSS_INPUT_COLOR_SUBRECT_BASE_Y,
                c::P_DLSS_INPUT_DEPTH_SUBRECT_BASE_X,
                c::P_DLSS_INPUT_DEPTH_SUBRECT_BASE_Y,
                c::P_DLSS_INPUT_MV_SUBRECTBASE_X,
                c::P_DLSS_INPUT_MV_SUBRECTBASE_Y,
                c::P_DLSS_OUTPUT_SUBRECT_BASE_X,
                c::P_DLSS_OUTPUT_SUBRECT_BASE_Y,
            ] {
                su(p, k.as_ptr(), 0);
            }
            su(p, c::P_DLSS_RENDER_SUBRECT_DIMENSIONS_WIDTH.as_ptr(), e.render_w);
            su(p, c::P_DLSS_RENDER_SUBRECT_DIMENSIONS_HEIGHT.as_ptr(), e.render_h);
            sf(p, c::P_DLSS_PRE_EXPOSURE.as_ptr(), if e.pre_exposure == 0.0 { 1.0 } else { e.pre_exposure });
            sf(p, c::P_DLSS_EXPOSURE_SCALE.as_ptr(), 1.0);
            list.EndQuery(&self.timestamps, D3D12_QUERY_TYPE_TIMESTAMP, (2 * slot) as u32);
        }
        let r = unsafe {
            let _c = d2r_ngx_nr::owner::calls();
            ffi::NVSDK_NGX_D3D12_EvaluateFeature(list.as_raw(), f.handle, p, std::ptr::null())
        };
        unsafe {
            list.ResourceBarrier(&[uav_barrier(&output)]);
            list.EndQuery(&self.timestamps, D3D12_QUERY_TYPE_TIMESTAMP, (2 * slot + 1) as u32);
            list.ResolveQueryData(&self.timestamps, D3D12_QUERY_TYPE_TIMESTAMP, (2 * slot) as u32, 2, &self.ts_readback, (16 * slot) as u64);
            if !back.is_empty() {
                list.ResourceBarrier(&back);
            }
        }
        self.slots[slot].ts_pending = true;
        let value = self.finish(slot, list)?;
        if ffi::failed(r) {
            self.log.push(format!("Evaluate=0x{r:X}"));
        }
        check("Evaluate", r)?;
        Ok(value)
    }

    /// Waits for every submitted SR list and returns the collected per-evaluation GPU ms.
    pub fn drain_gpu_ms(&mut self) -> Vec<f64> {
        let _ = self.wait(self.next_value - 1);
        for s in 0..RING {
            self.collect(s);
        }
        std::mem::take(&mut self.gpu_ms)
    }

    /// GPU ms of the evaluations whose timestamps were already collected (non-blocking; slots are
    /// collected when the ring reuses them).
    pub fn take_gpu_ms(&mut self) -> Vec<f64> {
        for s in 0..RING {
            if self.slots[s].ts_pending && unsafe { self.fence.GetCompletedValue() } >= self.slots[s].fence_value {
                self.collect(s);
            }
        }
        std::mem::take(&mut self.gpu_ms)
    }

    pub fn release(&mut self, f: SrFeature) -> u32 {
        let _ = self.wait(self.next_value - 1);
        let _c = d2r_ngx_nr::owner::calls();
        unsafe { ffi::NVSDK_NGX_D3D12_ReleaseFeature(f.handle) }
    }
}

impl Drop for SrNgx {
    fn drop(&mut self) {
        let _ = self.wait(self.next_value - 1);
        if !self.params.is_null() {
            let _c = d2r_ngx_nr::owner::calls();
            unsafe { ffi::NVSDK_NGX_D3D12_DestroyParameters(self.params) };
        }
        // dlsskeys step 3: Shutdown1 only when this was the device's last NGX user (owner).
        drop(self.lease.take());
        if let Ok(mut g) = NGX_LOG.lock() {
            *g = None;
        }
    }
}

/// dlsskeys step 3: the device's Shutdown1 call for owner (keeps a device reference until it runs).
fn shutdown(device: &ID3D12Device) -> Box<dyn Fn() -> u32 + Send> {
    struct Dev(ID3D12Device);
    // SAFETY: ID3D12Device is free-threaded (D3D12 rule); the owner calls Shutdown1 once, under its call lock.
    unsafe impl Send for Dev {}
    let d = Dev(device.clone());
    Box::new(move || unsafe { ffi::NVSDK_NGX_D3D12_Shutdown1(d.0.as_raw()) })
}

fn perf_quality(m: SrMode) -> i32 {
    match m {
        SrMode::Quality => c::PQ_MAXQUALITY,
        SrMode::Balanced => c::PQ_BALANCED,
        SrMode::Performance => c::PQ_MAXPERF,
        SrMode::UltraPerformance => c::PQ_ULTRAPERFORMANCE,
        SrMode::UltraQuality => c::PQ_ULTRAQUALITY,
    }
}

/// Path and file version of the `nvngx_dlss.dll` NGX loaded into this process, if any.
pub fn loaded_runtime() -> Option<(String, String)> {
    let h = unsafe { GetModuleHandleW(PCWSTR(wide(Path::new("nvngx_dlss.dll")).as_ptr())) }.ok()?;
    let mut buf = [0u16; 32768];
    let n = unsafe { GetModuleFileNameW(Some(h), &mut buf) } as usize;
    let path = String::from_utf16_lossy(&buf[..n]);
    Some((path.clone(), file_version(&path).unwrap_or_else(|| "?".into())))
}

fn file_version(path: &str) -> Option<String> {
    let w = wide(Path::new(path));
    let size = unsafe { GetFileVersionInfoSizeW(PCWSTR(w.as_ptr()), None) };
    if size == 0 {
        return None;
    }
    let mut data = vec![0u8; size as usize];
    unsafe { GetFileVersionInfoW(PCWSTR(w.as_ptr()), Some(0), size, data.as_mut_ptr() as *mut c_void) }.ok()?;
    let mut ptr: *mut c_void = std::ptr::null_mut();
    let mut len = 0u32;
    let root: Vec<u16> = "\\".encode_utf16().chain(Some(0)).collect();
    if !unsafe { VerQueryValueW(data.as_ptr() as *const c_void, PCWSTR(root.as_ptr()), &mut ptr, &mut len) }.as_bool() || ptr.is_null() {
        return None;
    }
    let fi = unsafe { &*(ptr as *const VS_FIXEDFILEINFO) };
    Some(format!("{}.{}.{}.{}", fi.dwFileVersionMS >> 16, fi.dwFileVersionMS & 0xFFFF, fi.dwFileVersionLS >> 16, fi.dwFileVersionLS & 0xFFFF))
}

/// Result of [`preflight`]: NGX init, capability and optimal-settings queries on a temporary
/// device, before the renderer's own device exists.
#[derive(Clone, Debug)]
pub struct Preflight {
    pub adapter: String,
    pub log: Vec<String>,
    pub capability: Vec<String>,
    pub available: bool,
    pub optimal: Option<Optimal>,
}

/// Opens a temporary D3D12 device on the high-performance adapter (the adapter wgpu's
/// HighPerformance request picks), initialises NGX with the game's runtime, queries SR capability
/// and the optimal render size of `mode` for `out`, then shuts NGX down and releases the device.
/// Lets a host pick its render size (or native size when SR is refused) before it builds anything.
pub fn preflight(runtime_dirs: &[PathBuf], log_dir: &Path, mode: SrMode, out: (u32, u32)) -> Result<Preflight> {
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, IDXGIAdapter1, IDXGIFactory6, DXGI_CREATE_FACTORY_FLAGS, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE};
    let factory: IDXGIFactory6 = hr("CreateDXGIFactory2", unsafe { CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)) })?;
    let adapter: IDXGIAdapter1 = hr("EnumAdapterByGpuPreference", unsafe { factory.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE) })?;
    let desc = hr("GetDesc1", unsafe { adapter.GetDesc1() })?;
    let name = String::from_utf16_lossy(&desc.Description).trim_end_matches(char::from(0)).to_string();
    let mut device: Option<ID3D12Device> = None;
    hr("D3D12CreateDevice", unsafe { D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device) })?;
    let device = device.ok_or_else(|| SrError::Backend("D3D12CreateDevice returned no device".into()))?;
    let queue: ID3D12CommandQueue = hr("CreateCommandQueue", unsafe { device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }) })?;
    let mut ngx = SrNgx::new_raw(device, queue, runtime_dirs, log_dir)?;
    let capability = ngx.capability();
    let available = ngx.available();
    let optimal = available.then(|| ngx.optimal(mode, out.0, out.1));
    let log = ngx.take_log();
    drop(ngx);
    Ok(Preflight { adapter: name, log, capability, available, optimal })
}
