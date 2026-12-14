//! D3D12 recorder: NGX feature 18 on the wgpu device; evaluations are recorded on the recorder
//! thread into an own command-list ring and executed by the frame thread on wgpu's queue
//! between two wgpu submits (see context.rs).
use crate::context::{wide, ngx_log, Job, Recorded, Recorder, Shared, Textures, ENGINE_VERSION, PROJECT_ID, RING};
use crate::{consts as c, ffi, NrError, NrSettings, Recreated, Result};
use std::ffi::{c_int, CStr};
use std::mem::{transmute_copy, ManuallyDrop};
use std::path::Path;
use std::sync::Arc;
use wgpu::hal::api::Dx12;
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};

/// COM pointer moved to the recorder thread (D3D12 objects are free-threaded).
pub(crate) struct SendCom<T>(pub T);
unsafe impl<T> Send for SendCom<T> {}

fn hr<T>(what: &str, r: windows::core::Result<T>) -> Result<T> {
    r.map_err(|e| NrError::Backend(format!("{what}: {e}")))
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
    Ok(unsafe { t.as_hal::<Dx12>().ok_or_else(|| NrError::Unavailable("wgpu texture is not DX12".into()))?.raw_resource().clone() })
}

/// One recorded evaluation: the closed list and the fence value to signal after it.
pub(crate) struct ListToRun {
    list: SendCom<ID3D12CommandList>,
    fence_value: u64,
}

/// Frame-thread side: executes recorded lists on wgpu's queue.
pub(crate) struct Dx12Runner {
    queue: ID3D12CommandQueue,
    pub(crate) fence: ID3D12Fence,
}
impl Dx12Runner {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Self> {
        let raw_device = unsafe { device.as_hal::<Dx12>() }.ok_or_else(|| NrError::Unavailable("wgpu device is not DX12".into()))?.raw_device().clone();
        let raw_queue = unsafe { queue.as_hal::<Dx12>() }.ok_or_else(|| NrError::Unavailable("wgpu queue is not DX12".into()))?.as_raw().clone();
        let fence: ID3D12Fence = hr("CreateFence", unsafe { raw_device.CreateFence(0, D3D12_FENCE_FLAG_NONE) })?;
        Ok(Self { queue: raw_queue, fence })
    }
    pub fn execute(&self, l: ListToRun) -> Result<()> {
        unsafe { self.queue.ExecuteCommandLists(&[Some(l.list.0)]) };
        hr("Signal", unsafe { self.queue.Signal(&self.fence, l.fence_value) })
    }
}

struct Slot {
    alloc: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    fence_value: u64,
}

pub(crate) struct Dx12Recorder {
    /// dlsskeys step 3: this recorder's hold on the device's one NGX Init (owner); dropped after the
    /// feature release, it runs Shutdown1 only when it was the last user.
    lease: Option<crate::owner::Lease>,
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    slots: Vec<Slot>,
    params: *mut ffi::NVSDK_NGX_Parameter,
    handle: *mut ffi::NVSDK_NGX_Handle,
    input: ID3D12Resource,
    output: ID3D12Resource,
    depth: ID3D12Resource,
    mvec: ID3D12Resource,
    timestamps: ID3D12QueryHeap,
    ts_readback: ID3D12Resource,
    ts_frequency: f64,
    ts_pending: [bool; RING],
    width: u32,
    height: u32,
    settings: NrSettings,
    shared: Arc<Shared>,
    /// Own fence (and last value) for keep-Init re-creations, apart from the
    /// evaluation fence values `job_value`.
    create_fence: Option<(ID3D12Fence, u64)>,
}

// Raw COM and NGX pointers; used only on the recorder thread after construction.
unsafe impl Send for Dx12Recorder {}

/// Fence value the frame thread signals after evaluation `index` (1 = feature creation).
fn job_value(index: u64) -> u64 {
    index + 2
}

impl Dx12Recorder {
    #[allow(clippy::too_many_arguments)]
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, tex: &Textures, width: u32, height: u32, settings: NrSettings, runtime_dir: &Path, log_dir: &Path, fence: ID3D12Fence, shared: Arc<Shared>) -> Result<Self> {
        let raw_device = unsafe { device.as_hal::<Dx12>() }.ok_or_else(|| NrError::Unavailable("wgpu device is not DX12".into()))?.raw_device().clone();
        let raw_queue = unsafe { queue.as_hal::<Dx12>() }.ok_or_else(|| NrError::Unavailable("wgpu queue is not DX12".into()))?.as_raw().clone();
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
            slots.push(Slot { alloc, list, fence_value: 0 });
        }
        let mut rec = Dx12Recorder {
            lease: None,
            device: raw_device,
            queue: raw_queue,
            fence,
            slots,
            params: std::ptr::null_mut(),
            handle: std::ptr::null_mut(),
            input: raw(&tex.input)?,
            output: raw(&tex.output)?,
            depth: raw(&tex.depth)?,
            mvec: raw(&tex.mvec)?,
            timestamps: timestamps.ok_or_else(|| NrError::Backend("no query heap".into()))?,
            ts_readback: ts_readback.ok_or_else(|| NrError::Backend("no readback".into()))?,
            ts_frequency,
            ts_pending: [false; RING],
            width,
            height,
            settings,
            shared,
            create_fence: None,
        };
        rec.init_ngx(runtime_dir, log_dir)?;
        Ok(rec)
    }

    fn init_ngx(&mut self, runtime_dir: &Path, log_dir: &Path) -> Result<()> {
        // dlsskeys step 3: the device's one NGX Init (owner): the first user initialises with its runtime
        // folder first and every registered runtime folder after it; a later user shares that Init.
        let logs_w = wide(log_dir);
        let device = self.device.clone();
        let init = |dirs: &[std::path::PathBuf]| {
            let wides: Vec<Vec<u16>> = dirs.iter().map(|d| wide(d)).collect();
            let paths: Vec<*const u16> = wides.iter().map(|w| w.as_ptr()).collect();
            let info = ffi::NVSDK_NGX_FeatureCommonInfo {
                PathListInfo: ffi::NVSDK_NGX_PathListInfo { Path: paths.as_ptr(), Length: paths.len() as u32 },
                InternalData: std::ptr::null_mut(),
                LoggingInfo: ffi::NVSDK_NGX_LoggingInfo { LoggingCallback: Some(ngx_log), MinimumLoggingLevel: ffi::NVSDK_NGX_LOGGING_LEVEL_ON, DisableOtherLoggingSinks: false },
            };
            unsafe { ffi::NVSDK_NGX_D3D12_Init_with_ProjectID(PROJECT_ID.as_ptr(), c::ENGINE_TYPE_CUSTOM, ENGINE_VERSION.as_ptr(), logs_w.as_ptr(), device.as_raw(), &info, c::NGX_VERSION_API) }
        };
        // A15: NGX's documented pre-Init requirements query for this runtime on this graphics card. Only NGX's own
        // AdapterUnsupported verdict stops here (Init and CreateFeature are not called); every other answer, or a failed
        // query, is reported and the route goes on as before. Nothing is set or overridden in NGX by this query.
        if let Some(req) = requirements(&self.device, runtime_dir, &logs_w, &self.shared) {
            if req.adapter_unsupported() {
                return Err(NrError::Unsupported { feature_supported: req.feature_supported, min_arch: req.min_arch, min_os: req.min_os });
            }
        }
        let t_init = std::time::Instant::now(); // Per-step times
        let lease = crate::owner::acquire(self.device.as_raw() as usize, &[runtime_dir.to_path_buf()], "DLSS NR", init, shutdown(&self.device));
        let init_ms = t_init.elapsed().as_secs_f64() * 1e3;
        let r = match &lease {
            Ok(l) => l.init_code,
            Err(r) => *r,
        };
        self.shared.check("Init", r)?;
        self.lease = lease.ok();
        let mut p = std::ptr::null_mut();
        let r = unsafe {
            let _c = crate::owner::calls();
            ffi::NVSDK_NGX_D3D12_GetCapabilityParameters(&mut p)
        };
        self.shared.check("Capability", r)?;
        self.params = p;
        capability_report(p, &self.shared);
        // dlsskeys TEST ONLY (GPU holds, never set by the viewer): D2R_NR_TEST_BAD_CREATE=1 hands NGX a 0 width,
        // so the real CreateFeature fails after the real (shared) Init and the recorder's real cleanup runs.
        let bad = std::env::var("D2R_NR_TEST_BAD_CREATE").is_ok_and(|v| v.trim() == "1");
        if bad {
            println!("1245 TEST ONLY (D2R_NR_TEST_BAD_CREATE=1): DLSS NR CreateFeature gets width 0 and must fail");
        }
        unsafe {
            ffi::NVSDK_NGX_Parameter_SetUI(p, c::DLSSNR_WIDTH.as_ptr(), if bad { 0 } else { self.width });
            ffi::NVSDK_NGX_Parameter_SetUI(p, c::DLSSNR_HEIGHT.as_ptr(), self.height);
            ffi::NVSDK_NGX_Parameter_SetI(p, c::DLSSNR_HINT_RENDER_PRESET.as_ptr(), self.settings.preset);
        }
        // Creation runs on its own list, executed and waited for here (fence value 1).
        let s = &self.slots[0];
        hr("Allocator.Reset", unsafe { s.alloc.Reset() })?;
        hr("List.Reset", unsafe { s.list.Reset(&s.alloc, None) })?;
        let mut handle = std::ptr::null_mut();
        let t_create = std::time::Instant::now();
        let r = unsafe {
            let _c = crate::owner::calls();
            ffi::NVSDK_NGX_D3D12_CreateFeature(s.list.as_raw(), c::FEATURE_DLSSNR, p, &mut handle)
        };
        let create_call_ms = t_create.elapsed().as_secs_f64() * 1e3;
        hr("List.Close", unsafe { s.list.Close() })?;
        let generic: ID3D12CommandList = hr("cast", s.list.cast())?;
        unsafe { self.queue.ExecuteCommandLists(&[Some(generic)]) };
        hr("Signal", unsafe { self.queue.Signal(&self.fence, 1) })?;
        self.slots[0].fence_value = 1;
        self.shared.check("Create", r)?;
        self.handle = handle;
        self.wait(1)?;
        let step = format!("1245 NGX step (full route): Init {init_ms:.0} ms, CreateFeature call {create_call_ms:.0} ms, its GPU list {:.0} ms; NR snippet VRAM {} (DLSSNRGetStatsCallback SizeInBytes)", t_create.elapsed().as_secs_f64() * 1e3 - create_call_ms, self.stats_text());
        println!("{step}");
        self.shared.line(step);
        let module = loaded_runtime();
        self.shared.line(format!("loaded nvngx_dlssnr.dll: {}", module.as_deref().unwrap_or("NOT LOADED")));
        Ok(())
    }

    /// CreateFeature with `s` on slot 0's list, executed on the queue and waited
    /// for on the own creation fence (NGX already initialised, capability parameters kept).
    fn create(&mut self, s: &NrSettings) -> Result<()> {
        let p = self.params;
        unsafe {
            ffi::NVSDK_NGX_Parameter_SetUI(p, c::DLSSNR_WIDTH.as_ptr(), self.width);
            ffi::NVSDK_NGX_Parameter_SetUI(p, c::DLSSNR_HEIGHT.as_ptr(), self.height);
            ffi::NVSDK_NGX_Parameter_SetI(p, c::DLSSNR_HINT_RENDER_PRESET.as_ptr(), s.preset);
        }
        if self.create_fence.is_none() {
            let f: ID3D12Fence = hr("CreateFence(1245)", unsafe { self.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) })?;
            self.create_fence = Some((f, 0));
        }
        let sl = &self.slots[0];
        hr("Allocator.Reset", unsafe { sl.alloc.Reset() })?;
        hr("List.Reset", unsafe { sl.list.Reset(&sl.alloc, None) })?;
        let mut handle = std::ptr::null_mut();
        let t_create = std::time::Instant::now();
        let r = unsafe {
            let _c = crate::owner::calls();
            ffi::NVSDK_NGX_D3D12_CreateFeature(sl.list.as_raw(), c::FEATURE_DLSSNR, p, &mut handle)
        };
        let create_call_ms = t_create.elapsed().as_secs_f64() * 1e3;
        hr("List.Close", unsafe { sl.list.Close() })?;
        let generic: ID3D12CommandList = hr("cast", sl.list.cast())?;
        let (fence, last) = self.create_fence.as_mut().unwrap();
        *last += 1;
        let value = *last;
        unsafe { self.queue.ExecuteCommandLists(&[Some(generic)]) };
        hr("Signal(1245)", unsafe { self.queue.Signal(&*fence, value) })?;
        if unsafe { fence.GetCompletedValue() } < value {
            hr("SetEventOnCompletion(1245)", unsafe { fence.SetEventOnCompletion(value, HANDLE::default()) })?;
        }
        self.slots[0].fence_value = 0; // complete: the next record on slot 0 need not wait
        let step = format!("1245 NGX step (keep-Init): CreateFeature call {create_call_ms:.0} ms, its GPU list {:.0} ms (preset={} style={}); NR snippet VRAM after the create {} (DLSSNRGetStatsCallback SizeInBytes)", t_create.elapsed().as_secs_f64() * 1e3 - create_call_ms, s.preset, s.style, self.stats_text());
        println!("{step}");
        self.shared.line(step);
        self.shared.check("Create", r)?;
        self.handle = handle;
        Ok(())
    }

    /// Bytes the NR snippet has allocated, by the official stats query
    /// (nvsdk_ngx_defs_dlssnr.h: DLSSNRGetStatsCallback writes NVSDK_NGX_Parameter_SizeInBytes; call
    /// order as the official NGX_DLSS_GET_STATS helper). None when the runtime does not register it.
    fn stats_bytes(&self) -> Option<u64> {
        if self.params.is_null() {
            return None;
        }
        let mut cb: *mut std::ffi::c_void = std::ptr::null_mut();
        unsafe { ffi::NVSDK_NGX_Parameter_GetVoidPointer(self.params, c::DLSSNRGETSTATSCALLBACK.as_ptr(), &mut cb) };
        if cb.is_null() {
            return None;
        }
        // SAFETY: the runtime registered this pointer as PFN_NVSDK_NGX_DLSSNR_GetStatsCallback.
        let f: unsafe extern "C" fn(*mut ffi::NVSDK_NGX_Parameter) -> ffi::NVSDK_NGX_Result = unsafe { std::mem::transmute(cb) };
        if ffi::failed(unsafe { f(self.params) }) {
            return None;
        }
        let mut bytes = 0u64;
        (!ffi::failed(unsafe { ffi::NVSDK_NGX_Parameter_GetULL(self.params, c::SIZEINBYTES.as_ptr(), &mut bytes) })).then_some(bytes)
    }
    fn stats_text(&self) -> String {
        self.stats_bytes().map_or("n/a".into(), |b| format!("{:.1} MiB", b as f64 / (1u64 << 20) as f64))
    }

    fn wait(&self, value: u64) -> Result<()> {
        if value > 0 && unsafe { self.fence.GetCompletedValue() } < value {
            // Null event: the call blocks (recorder thread) until the fence reaches `value`.
            hr("SetEventOnCompletion", unsafe { self.fence.SetEventOnCompletion(value, HANDLE::default()) })?;
        }
        Ok(())
    }
}

impl Recorder for Dx12Recorder {
    fn record(&mut self, job: &Job) -> Result<Recorded> {
        let slot = (job.index % RING as u64) as usize;
        self.wait(self.slots[slot].fence_value)?;
        if self.ts_pending[slot] {
            self.ts_pending[slot] = false;
            let mut ptr = std::ptr::null_mut();
            let range = D3D12_RANGE { Begin: 16 * slot, End: 16 * slot + 16 };
            if unsafe { self.ts_readback.Map(0, Some(&range), Some(&mut ptr)) }.is_ok() {
                let t = unsafe { std::slice::from_raw_parts((ptr as *const u8).add(16 * slot) as *const u64, 2) };
                if t[1] >= t[0] {
                    if let Ok(mut g) = self.shared.gpu_ms.lock() {
                        g.push((t[1] - t[0]) as f64 * 1e3 / self.ts_frequency);
                    }
                }
                unsafe { self.ts_readback.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 })) };
            }
        }
        let s = &self.slots[slot];
        hr("Allocator.Reset", unsafe { s.alloc.Reset() })?;
        hr("List.Reset", unsafe { s.list.Reset(&s.alloc, None) })?;
        let list = s.list.clone();
        let p = self.params;
        let (inp, out, dep, mv) = (&self.input, &self.output, &self.depth, &self.mvec);
        let npsr = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let uav = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        let mut to = vec![transition(inp, D3D12_RESOURCE_STATE_COPY_DEST, npsr), transition(out, D3D12_RESOURCE_STATE_COPY_SOURCE, uav)];
        let mut back = vec![transition(inp, npsr, D3D12_RESOURCE_STATE_COPY_DEST), transition(out, uav, D3D12_RESOURCE_STATE_COPY_SOURCE)];
        if self.settings.guides {
            to.push(transition(dep, uav, npsr));
            to.push(transition(mv, D3D12_RESOURCE_STATE_RENDER_TARGET, npsr));
            back.push(transition(dep, npsr, uav));
            back.push(transition(mv, npsr, D3D12_RESOURCE_STATE_RENDER_TARGET));
        }
        let reset = job.reset as i32;
        unsafe {
            list.ResourceBarrier(&to);
            let null = std::ptr::null_mut();
            let g = self.settings.guides;
            set_eval_params(p, &self.settings, self.width, self.height, reset, |name, which| {
                let r = match which {
                    Res::Color => inp.as_raw(),
                    Res::Output => out.as_raw(),
                    Res::Depth if g => dep.as_raw(),
                    Res::MVec if g => mv.as_raw(),
                    _ => null,
                };
                ffi::NVSDK_NGX_Parameter_SetD3d12Resource(p, name.as_ptr(), r);
            });
            list.EndQuery(&self.timestamps, D3D12_QUERY_TYPE_TIMESTAMP, (2 * slot) as u32);
        }
        let r = unsafe {
            let _c = crate::owner::calls();
            ffi::NVSDK_NGX_D3D12_EvaluateFeature(list.as_raw(), self.handle, p, std::ptr::null())
        };
        unsafe {
            list.ResourceBarrier(&[uav_barrier(out)]);
            list.EndQuery(&self.timestamps, D3D12_QUERY_TYPE_TIMESTAMP, (2 * slot + 1) as u32);
            list.ResolveQueryData(&self.timestamps, D3D12_QUERY_TYPE_TIMESTAMP, (2 * slot) as u32, 2, &self.ts_readback, (16 * slot) as u64);
            list.ResourceBarrier(&back);
        }
        hr("List.Close", unsafe { list.Close() })?;
        log_evaluation(&self.shared, job, &self.settings, r)?;
        let value = job_value(job.index);
        let generic: ID3D12CommandList = hr("cast", list.cast())?;
        Ok(Recorded::Dx12(ListToRun { list: SendCom(generic), fence_value: value }))
    }

    fn submitted(&mut self, index: u64) {
        let slot = (index % RING as u64) as usize;
        self.slots[slot].fence_value = job_value(index);
        self.ts_pending[slot] = true;
    }

    fn wait_executed(&mut self, executed: u64) {
        let last = if executed == 0 { 1 } else { job_value(executed - 1) };
        let _ = self.wait(last);
    }

    /// Remix `NGXNeuralRenderingContext::initialize` order (wait for idle,
    /// release the feature, create it) with NGX kept initialised.
    fn recreate(&mut self, settings: NrSettings, executed: u64) -> Recreated {
        let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1e3;
        let t = std::time::Instant::now();
        self.wait_executed(executed);
        // Every submitted evaluation is complete. The one recorded ahead for index `executed` was
        // never executed: its slot must not wait for its fence value, nor read its timestamps.
        for s in &mut self.slots {
            s.fence_value = 0;
        }
        self.ts_pending[(executed % RING as u64) as usize] = false;
        let wait_ms = ms(t);
        let t = std::time::Instant::now();
        if !self.handle.is_null() {
            let r = unsafe {
                let _c = crate::owner::calls();
                ffi::NVSDK_NGX_D3D12_ReleaseFeature(self.handle)
            };
            self.handle = std::ptr::null_mut();
            self.shared.line(format!("1245 Release=0x{r:X} (NGX stays initialised)"));
            println!("1245 NGX step (keep-Init): ReleaseFeature 0x{r:X}; NR snippet VRAM after the release, before the create {} (DLSSNRGetStatsCallback SizeInBytes)", self.stats_text());
        }
        let release_ms = ms(t);
        let t = std::time::Instant::now();
        let result = self.create(&settings);
        let create_ms = ms(t);
        if result.is_ok() {
            self.settings = settings;
            return Recreated { result, restore: None, wait_ms, release_ms, create_ms, restore_ms: 0.0 };
        }
        let t = std::time::Instant::now();
        let previous = self.settings.clone();
        let restore = self.create(&previous);
        Recreated { result, restore: Some(restore), wait_ms, release_ms, create_ms, restore_ms: ms(t) }
    }
}

impl Drop for Dx12Recorder {
    fn drop(&mut self) {
        let t = std::time::Instant::now(); // Per-step times
        unsafe {
            let _c = crate::owner::calls();
            if !self.handle.is_null() {
                let r = ffi::NVSDK_NGX_D3D12_ReleaseFeature(self.handle);
                self.shared.line(format!("Release=0x{r:X}"));
            }
            if !self.params.is_null() {
                ffi::NVSDK_NGX_D3D12_DestroyParameters(self.params);
            }
        }
        let release_ms = t.elapsed().as_secs_f64() * 1e3;
        // dlsskeys step 3: Shutdown1 only when this was the device's last NGX user (owner).
        let t = std::time::Instant::now();
        let last = self.lease.as_ref().is_some_and(|_| crate::owner::users(self.device.as_raw() as usize) <= 1);
        drop(self.lease.take());
        self.shared.line(format!("Shutdown {}", if last { "by the owner (last NGX user)" } else { "not run (another NGX user remains, or no Init)" }));
        println!("1245 NGX step (full route): ReleaseFeature {release_ms:.0} ms, NGX end {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
    }
}

/// A15: `NVSDK_NGX_D3D12_GetFeatureRequirements` for DLSSNR with `runtime_dir` on the adapter `device` was created on
/// (nvsdk_ngx.h: "NVSDK_NGX_Init does NOT need to be called before calling this function. Applications may wish to
/// use this function to determine whether a desired feature is supported before initializing the complete SDK").
/// The discovery info carries what Init gets (project id, engine, data path, this runtime folder, NGX logging). The
/// answer is written to nr.log; None when the query is turned off (`D2R_NR_REQUIREMENTS=0`) or the adapter
/// cannot be found. UNTESTED on hardware: what NGX answers for feature 18 on an unsupported card is not yet seen.
fn requirements(device: &ID3D12Device, runtime_dir: &Path, logs_w: &[u16], shared: &Shared) -> Option<crate::runtime_search::Requirements> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory4};
    if requirements_off(Some(shared)) {
        return None;
    }
    let adapter = unsafe { CreateDXGIFactory1::<IDXGIFactory4>() }.and_then(|f| unsafe { f.EnumAdapterByLuid::<IDXGIAdapter>(device.GetAdapterLuid()) });
    let adapter = match adapter {
        Ok(a) => a,
        Err(e) => {
            shared.line(format!("requirements DLSSNR not queried (no DXGI adapter for the device: {e})"));
            return None;
        }
    };
    Some(requirements_query(runtime_dir, logs_w, Some(shared), |d, o| unsafe { ffi::NVSDK_NGX_D3D12_GetFeatureRequirements(adapter.as_raw(), d, o) }))
}

/// A15: `D2R_NR_REQUIREMENTS=0` turns the requirements query off on every backend (said in nr.log).
pub(crate) fn requirements_off(shared: Option<&Shared>) -> bool {
    let off = std::env::var("D2R_NR_REQUIREMENTS").is_ok_and(|v| v.trim() == "0");
    if let (true, Some(s)) = (off, shared) {
        s.line("requirements DLSSNR not queried (D2R_NR_REQUIREMENTS=0)".into());
    }
    off
}

/// A15: the NGX part of the requirements query, shared by D3D12 and Vulkan. Builds the discovery info Init gets
/// (project id, custom engine, `data_w` data path, `runtime_dir` as the only runtime folder, NGX logging) and runs
/// `call` (the backend's `*_GetFeatureRequirements`) under the NGX call lock. The answer goes to nr.log when
/// `shared` is given.
pub(crate) fn requirements_query(
    runtime_dir: &Path,
    data_w: &[u16],
    shared: Option<&Shared>,
    call: impl FnOnce(*const ffi::NVSDK_NGX_FeatureDiscoveryInfo, *mut ffi::NVSDK_NGX_FeatureRequirement) -> ffi::NVSDK_NGX_Result,
) -> crate::runtime_search::Requirements {
    let runtime_w = wide(runtime_dir);
    let paths = [runtime_w.as_ptr()];
    let info = ffi::NVSDK_NGX_FeatureCommonInfo {
        PathListInfo: ffi::NVSDK_NGX_PathListInfo { Path: paths.as_ptr(), Length: 1 },
        InternalData: std::ptr::null_mut(),
        LoggingInfo: ffi::NVSDK_NGX_LoggingInfo { LoggingCallback: Some(ngx_log), MinimumLoggingLevel: ffi::NVSDK_NGX_LOGGING_LEVEL_ON, DisableOtherLoggingSinks: false },
    };
    let discovery = ffi::NVSDK_NGX_FeatureDiscoveryInfo {
        SDKVersion: c::NGX_VERSION_API,
        FeatureID: c::FEATURE_DLSSNR,
        Identifier: ffi::NVSDK_NGX_Application_Identifier {
            IdentifierType: ffi::NVSDK_NGX_APPLICATION_IDENTIFIER_TYPE_PROJECT_ID,
            v: ffi::NVSDK_NGX_Application_Identifier_v { ProjectDesc: ffi::NVSDK_NGX_ProjectIdDescription { ProjectId: PROJECT_ID.as_ptr(), EngineType: c::ENGINE_TYPE_CUSTOM, EngineVersion: ENGINE_VERSION.as_ptr() } },
        },
        ApplicationDataPath: data_w.as_ptr(),
        FeatureInfo: &info,
    };
    let mut out = ffi::NVSDK_NGX_FeatureRequirement { FeatureSupported: 0, MinHWArchitecture: 0, MinOSVersion: [0; 255] };
    let result = {
        let _c = crate::owner::calls();
        call(&discovery as *const _, &mut out as *mut _)
    };
    // The output is valid if and only if the call returned NVSDK_NGX_Result_Success (header).
    let ok = result == ffi::NVSDK_NGX_RESULT_SUCCESS;
    let os = out.MinOSVersion.iter().take_while(|&&b| b != 0).map(|&b| b as u8).collect::<Vec<u8>>();
    let req = crate::runtime_search::Requirements {
        result,
        feature_supported: if ok { out.FeatureSupported } else { 0 },
        min_arch: if ok { out.MinHWArchitecture } else { 0 },
        min_os: if ok { String::from_utf8_lossy(&os).trim().to_string() } else { String::new() },
    };
    if let Some(shared) = shared {
        shared.line(req.log_line());
        if ok {
            shared.line(format!(
                "requirements DLSSNR: {} (minimum GPU architecture {})",
                crate::runtime_search::support_words(req.feature_supported),
                crate::runtime_search::gpu_arch_text(req.min_arch)
            ));
        }
    }
    req
}

/// dlsskeys step 3: the device's Shutdown1 call for owner (keeps a device reference until it runs).
pub(crate) fn shutdown(device: &ID3D12Device) -> Box<dyn Fn() -> u32 + Send> {
    struct Dev(ID3D12Device);
    // SAFETY: ID3D12Device is free-threaded (D3D12 rule); the owner calls Shutdown1 once, under its call lock.
    unsafe impl Send for Dev {}
    let d = Dev(device.clone());
    Box::new(move || unsafe { ffi::NVSDK_NGX_D3D12_Shutdown1(d.0.as_raw()) })
}

/// NR resource parameter slots (resolved per backend).
pub(crate) enum Res {
    Color,
    Output,
    Depth,
    MVec,
    ControlMask,
}

/// Sets every DLSSNR evaluation parameter (the 907 / ngx_nr165.h set, including the original
/// MV scale -(W, H) for original-encoding vectors) on every evaluation. Resources go through
/// `set_res` (D3D12 resource or Vulkan NVSDK_NGX_Resource_VK pointer).
pub(crate) unsafe fn set_eval_params(p: *mut ffi::NVSDK_NGX_Parameter, s: &NrSettings, w: u32, h: u32, reset: i32, mut set_res: impl FnMut(&CStr, Res)) {
    use ffi::{NVSDK_NGX_Parameter_SetF as f, NVSDK_NGX_Parameter_SetI as i, NVSDK_NGX_Parameter_SetUI as ui};
    set_res(c::DLSSNR_COLOR, Res::Color);
    set_res(c::DLSSNR_OUTPUT, Res::Output);
    set_res(c::DLSSNR_DEPTH, Res::Depth);
    set_res(c::DLSSNR_MVEC, Res::MVec);
    set_res(c::DLSSNR_CONTROLMASK, Res::ControlMask);
    unsafe {
        let rect = |bx: &CStr, by: &CStr, rw: &CStr, rh: &CStr| {
            ui(p, bx.as_ptr(), 0);
            ui(p, by.as_ptr(), 0);
            ui(p, rw.as_ptr(), w);
            ui(p, rh.as_ptr(), h);
        };
        rect(c::DLSSNR_COLORSUBRECTBASEX, c::DLSSNR_COLORSUBRECTBASEY, c::DLSSNR_COLORSUBRECTWIDTH, c::DLSSNR_COLORSUBRECTHEIGHT);
        rect(c::DLSSNR_OUTPUTSUBRECTBASEX, c::DLSSNR_OUTPUTSUBRECTBASEY, c::DLSSNR_OUTPUTSUBRECTWIDTH, c::DLSSNR_OUTPUTSUBRECTHEIGHT);
        if s.guides {
            rect(c::DLSSNR_DEPTHSUBRECTBASEX, c::DLSSNR_DEPTHSUBRECTBASEY, c::DLSSNR_DEPTHSUBRECTWIDTH, c::DLSSNR_DEPTHSUBRECTHEIGHT);
            rect(c::DLSSNR_MVECSUBRECTBASEX, c::DLSSNR_MVECSUBRECTBASEY, c::DLSSNR_MVECSUBRECTWIDTH, c::DLSSNR_MVECSUBRECTHEIGHT);
        }
        // The original game's jitter belongs to its DLSS SR/TAA path; the NR hosts pass 0.
        f(p, c::JITTER_OFFSET_X.as_ptr(), 0.0);
        f(p, c::JITTER_OFFSET_Y.as_ptr(), 0.0);
        i(p, c::DLSSNR_ENABLED.as_ptr(), 1);
        i(p, c::DLSSNR_RESET.as_ptr(), reset);
        i(p, c::DLSSNR_DEPTHINVERTED.as_ptr(), s.depth_inverted as i32);
        i(p, c::DLSSNR_UICORRECTION.as_ptr(), 0);
        f(p, c::DLSSNR_INTENSITY.as_ptr(), s.intensity);
        f(p, c::DLSSNR_LOCALTONESTRENGTH.as_ptr(), s.local_tone);
        f(p, c::DLSSNR_LOCALSTRUCTURESTRENGTH.as_ptr(), s.local_structure);
        ui(p, c::DLSSNR_STYLE.as_ptr(), s.style);
        i(p, c::DLSSNR_USEAUTOMASK.as_ptr(), s.auto_mask);
        f(p, c::DLSSNR_SKINSTRUCTURESTRENGTH.as_ptr(), s.skin_structure);
        i(p, c::DLSSNR_MASKBLENDMODE.as_ptr(), c::MASK_BLEND_NONE);
        // Original game: MV scale -(renderWidth, renderHeight) on (cur - prev) UV vectors.
        let (sx, sy) = if s.guides && s.motion { (-(w as f32), -(h as f32)) } else { (1.0, 1.0) };
        f(p, c::DLSSNR_MVECSCALEX.as_ptr(), sx);
        f(p, c::DLSSNR_MVECSCALEY.as_ptr(), sy);
    }
}

pub(crate) fn capability_report(p: *mut ffi::NVSDK_NGX_Parameter, shared: &Shared) {
    // Capability query (official DLSSNR names); read-only diagnostics.
    for (name, key) in [("DLSSNR.Available", c::DLSSNR_AVAILABLE), ("DLSSNR.NeedsUpdatedDriver", c::DLSSNR_NEEDSUPDATEDDRIVER), ("DLSSNR.FeatureInitResult", c::DLSSNR_FEATUREINITRESULT)] {
        let mut v: c_int = -1;
        let r = unsafe { ffi::NVSDK_NGX_Parameter_GetI(p, key.as_ptr(), &mut v) };
        shared.line(format!("query {name}={v} (get=0x{r:X})"));
    }
    for (name, key) in [("DLSSNR.MinDriverVersionMajor", c::DLSSNR_MINDRIVERVERSIONMAJOR), ("DLSSNR.MinDriverVersionMinor", c::DLSSNR_MINDRIVERVERSIONMINOR)] {
        let mut v: u32 = 0;
        let r = unsafe { ffi::NVSDK_NGX_Parameter_GetUI(p, key.as_ptr(), &mut v) };
        shared.line(format!("query {name}={v} (get=0x{r:X})"));
    }
}

pub(crate) fn log_evaluation(shared: &Shared, job: &Job, s: &NrSettings, r: ffi::NVSDK_NGX_Result) -> Result<()> {
    let n = job.index + 1;
    if n <= 3 || n % 60 == 0 || ffi::failed(r) {
        let mv = if s.guides && s.motion { "original-encoding" } else if s.guides { "zero" } else { "null" };
        shared.line(format!("evaluation {n} reset={} mvec={mv}", job.reset as i32));
        shared.check("Evaluate", r)
    } else {
        Ok(())
    }
}

pub(crate) fn loaded_runtime() -> Option<String> {
    let h = unsafe { GetModuleHandleW(PCWSTR(wide(Path::new("nvngx_dlssnr.dll")).as_ptr())) }.ok()?;
    let mut buf = [0u16; 32768];
    let n = unsafe { GetModuleFileNameW(Some(h), &mut buf) } as usize;
    Some(String::from_utf16_lossy(&buf[..n]))
}
