//! 911 Vulkan recorder: NGX feature 18 through the official NVSDK_NGX_VULKAN_* entry points on
//! the wgpu Vulkan device (raw VkInstance / VkPhysicalDevice / VkDevice from wgpu-hal).
//! Every evaluation (barriers, timestamps, EvaluateFeature) is recorded into the raw
//! VkCommandBuffer of a wgpu command encoder in the raw encoding API (`as_hal_mut`), so the
//! frame thread submits it with wgpu between the input and readback segments of the frame:
//! wgpu keeps exclusive ownership of the VkQueue. Same inputs, settings and parameter sequence
//! as the D3D12 path (official nvsdk_ngx_helpers_dlssnr_vk.h: resources as NVSDK_NGX_Resource_VK
//! through NVSDK_NGX_Parameter_SetVoidPointer).
use crate::context::{ngx_log, wide, Job, Recorded, Recorder, Shared, Textures, ENGINE_VERSION, PROJECT_ID, RING};
use crate::dx12::{capability_report, log_evaluation, loaded_runtime, requirements_off, requirements_query, set_eval_params, Res};
use crate::{consts as c, ffi, NrError, NrSettings, Result};
use ash::vk;
use ash::vk::Handle;
use std::ffi::{c_void, CStr};
use std::path::Path;
use std::sync::Arc;
use wgpu::hal::api::Vulkan;

const IMAGES: usize = 4; // input, output, depth guide, motion

struct Raw {
    device: ash::Device,
    instance: vk::Instance,
    physical: vk::PhysicalDevice,
    gipa: vk::PFN_vkGetInstanceProcAddr,
    gdpa: vk::PFN_vkGetDeviceProcAddr,
    timestamp_period: f32,
    instance_ext: Vec<String>,
    device_ext: Vec<String>,
}

fn raw_parts(device: &wgpu::Device) -> Result<Raw> {
    let hal = unsafe { device.as_hal::<Vulkan>() }.ok_or_else(|| NrError::Unavailable("wgpu device is not Vulkan".into()))?;
    let shared = hal.shared_instance();
    let inst = shared.raw_instance();
    let physical = hal.raw_physical_device();
    let props = unsafe { inst.get_physical_device_properties(physical) };
    Ok(Raw {
        device: hal.raw_device().clone(),
        instance: inst.handle(),
        physical,
        gipa: shared.entry().static_fn().get_instance_proc_addr,
        gdpa: inst.fp_v1_0().get_device_proc_addr,
        timestamp_period: props.limits.timestamp_period,
        instance_ext: shared.extensions().iter().map(|s| s.to_string_lossy().into_owned()).collect(),
        device_ext: hal.enabled_device_extensions().iter().map(|s| s.to_string_lossy().into_owned()).collect(),
    })
}

fn ext_names(p: *mut ffi::VkExtensionProperties, n: u32) -> Vec<String> {
    if p.is_null() {
        return Vec::new();
    }
    (0..n as usize).map(|k| unsafe { CStr::from_ptr((*p.add(k)).extensionName.as_ptr()) }.to_string_lossy().into_owned()).collect()
}

/// Instance / device extensions NGX feature 18 requires on this adapter (official discovery
/// API). A host that creates the Vulkan device itself adds these to its extension lists.
pub fn required_extensions(instance: vk::Instance, physical: vk::PhysicalDevice, runtime_dir: &Path) -> Result<(Vec<String>, Vec<String>)> {
    let runtime_w = wide(runtime_dir);
    let paths = [runtime_w.as_ptr()];
    let info = ffi::NVSDK_NGX_FeatureCommonInfo {
        PathListInfo: ffi::NVSDK_NGX_PathListInfo { Path: paths.as_ptr(), Length: 1 },
        InternalData: std::ptr::null_mut(),
        LoggingInfo: ffi::NVSDK_NGX_LoggingInfo { LoggingCallback: Some(ngx_log), MinimumLoggingLevel: ffi::NVSDK_NGX_LOGGING_LEVEL_ON, DisableOtherLoggingSinks: false },
    };
    let data_w = wide(runtime_dir);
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
    let (mut ni, mut pi) = (0u32, std::ptr::null_mut());
    let r = unsafe { ffi::NVSDK_NGX_VULKAN_GetFeatureInstanceExtensionRequirements(&discovery, &mut ni, &mut pi) };
    if ffi::failed(r) {
        return Err(NrError::Ngx { call: "GetFeatureInstanceExtensionRequirements", code: r });
    }
    let inst = ext_names(pi, ni);
    let (mut nd, mut pd) = (0u32, std::ptr::null_mut());
    let r = unsafe { ffi::NVSDK_NGX_VULKAN_GetFeatureDeviceExtensionRequirements(instance.as_raw() as *mut c_void, physical.as_raw() as *mut c_void, &discovery, &mut nd, &mut pd) };
    if ffi::failed(r) {
        return Err(NrError::Ngx { call: "GetFeatureDeviceExtensionRequirements", code: r });
    }
    Ok((inst, ext_names(pd, nd)))
}

/// A15: NGX's requirements for feature 18 with `runtime_dir` on this VkInstance / VkPhysicalDevice
/// (`NVSDK_NGX_VULKAN_GetFeatureRequirements`; nvsdk_ngx_vk.h: NGX Init is not needed first). Pre-device form for hosts
/// that create the Vulkan device themselves (data path = the runtime folder, as [`required_extensions`]). None when
/// turned off (`D2R_NR_REQUIREMENTS=0`).
pub fn feature_requirements(instance: vk::Instance, physical: vk::PhysicalDevice, runtime_dir: &Path) -> Option<crate::runtime_search::Requirements> {
    if requirements_off(None) {
        return None;
    }
    let data_w = wide(runtime_dir);
    Some(requirements_query(runtime_dir, &data_w, None, |d, o| unsafe {
        ffi::NVSDK_NGX_VULKAN_GetFeatureRequirements(instance.as_raw() as *mut c_void, physical.as_raw() as *mut c_void, d, o)
    }))
}

pub(crate) struct VkRecorder {
    device: wgpu::Device,
    raw: ash::Device,
    params: *mut ffi::NVSDK_NGX_Parameter,
    handle: *mut ffi::NVSDK_NGX_Handle,
    images: [vk::Image; IMAGES],
    views: [vk::ImageView; IMAGES],
    /// NVSDK_NGX_Resource_VK per image, at stable heap addresses (NGX reads them at evaluation).
    resources: Box<[ffi::NVSDK_NGX_Resource_VK; IMAGES]>,
    query_pool: vk::QueryPool,
    timestamp_period: f64,
    ts_pending: [bool; RING],
    width: u32,
    height: u32,
    settings: NrSettings,
    shared: Arc<Shared>,
}

// Raw Vulkan handles and NGX pointers; used only on the recorder thread after construction.
unsafe impl Send for VkRecorder {}

/// Encodes raw commands into a fresh wgpu command buffer (raw encoding API).
fn raw_encode<R>(device: &wgpu::Device, label: &str, f: impl FnOnce(vk::CommandBuffer) -> R) -> Result<(wgpu::CommandBuffer, R)> {
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some(label) });
    let r = unsafe { enc.as_hal_mut::<Vulkan, _, _>(|e| e.map(|e| f(e.raw_handle()))) }.ok_or_else(|| NrError::Backend("wgpu encoder is not Vulkan".into()))?;
    Ok((enc.finish(), r))
}

impl VkRecorder {
    #[allow(clippy::too_many_arguments)]
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, tex: &Textures, width: u32, height: u32, settings: NrSettings, runtime_dir: &Path, log_dir: &Path, shared: Arc<Shared>) -> Result<Self> {
        let raw = raw_parts(device)?;
        // Extension requirements of feature 18 versus what the wgpu device enabled (diagnostic).
        match required_extensions(raw.instance, raw.physical, runtime_dir) {
            Ok((inst, dev)) => {
                let miss_i: Vec<&String> = inst.iter().filter(|e| !raw.instance_ext.contains(e)).collect();
                let miss_d: Vec<&String> = dev.iter().filter(|e| !raw.device_ext.contains(e)).collect();
                shared.line(format!("vulkan NGX feature 18 requires instance {inst:?} device {dev:?}"));
                shared.line(format!("vulkan wgpu enabled instance {:?} device {:?}", raw.instance_ext, raw.device_ext));
                shared.line(format!("vulkan missing instance {miss_i:?} device {miss_d:?}"));
            }
            Err(e) => shared.line(format!("vulkan extension requirement query failed: {e}")),
        }
        let images: [vk::Image; IMAGES] = {
            let one = |t: &wgpu::Texture| -> Result<vk::Image> { Ok(unsafe { t.as_hal::<Vulkan>().ok_or_else(|| NrError::Unavailable("wgpu texture is not Vulkan".into()))?.raw_handle() }) };
            [one(&tex.input)?, one(&tex.output)?, one(&tex.depth)?, one(&tex.mvec)?]
        };
        let formats = [vk::Format::R8G8B8A8_UNORM, vk::Format::R8G8B8A8_UNORM, vk::Format::R32_SFLOAT, vk::Format::R16G16_SFLOAT];
        let range = vk::ImageSubresourceRange { aspect_mask: vk::ImageAspectFlags::COLOR, base_mip_level: 0, level_count: 1, base_array_layer: 0, layer_count: 1 };
        let mut views = [vk::ImageView::null(); IMAGES];
        for k in 0..IMAGES {
            let ci = vk::ImageViewCreateInfo::default().image(images[k]).view_type(vk::ImageViewType::TYPE_2D).format(formats[k]).subresource_range(range);
            views[k] = unsafe { raw.device.create_image_view(&ci, None) }.map_err(|e| NrError::Backend(format!("vkCreateImageView: {e:?}")))?;
        }
        let resources = Box::new(std::array::from_fn(|k| ffi::NVSDK_NGX_Resource_VK {
            Resource: ffi::NVSDK_NGX_Resource_VK_Union {
                ImageViewInfo: ffi::NVSDK_NGX_ImageViewInfo_VK {
                    ImageView: views[k].as_raw(),
                    Image: images[k].as_raw(),
                    SubresourceRange: [range.aspect_mask.as_raw(), 0, 1, 0, 1],
                    Format: formats[k].as_raw(),
                    Width: width,
                    Height: height,
                },
            },
            Type: ffi::NVSDK_NGX_RESOURCE_VK_TYPE_VK_IMAGEVIEW,
            ReadWrite: k == 1,
        }));
        let qp = vk::QueryPoolCreateInfo::default().query_type(vk::QueryType::TIMESTAMP).query_count((2 * RING) as u32);
        let query_pool = unsafe { raw.device.create_query_pool(&qp, None) }.map_err(|e| NrError::Backend(format!("vkCreateQueryPool: {e:?}")))?;
        let mut rec = VkRecorder {
            device: device.clone(),
            raw: raw.device.clone(),
            params: std::ptr::null_mut(),
            handle: std::ptr::null_mut(),
            images,
            views,
            resources,
            query_pool,
            timestamp_period: raw.timestamp_period as f64,
            ts_pending: [false; RING],
            width,
            height,
            settings,
            shared,
        };
        rec.init_ngx(&raw, queue, runtime_dir, log_dir)?;
        Ok(rec)
    }

    fn init_ngx(&mut self, raw: &Raw, queue: &wgpu::Queue, runtime_dir: &Path, log_dir: &Path) -> Result<()> {
        let runtime_w = wide(runtime_dir);
        let paths = [runtime_w.as_ptr()];
        let info = ffi::NVSDK_NGX_FeatureCommonInfo {
            PathListInfo: ffi::NVSDK_NGX_PathListInfo { Path: paths.as_ptr(), Length: 1 },
            InternalData: std::ptr::null_mut(),
            LoggingInfo: ffi::NVSDK_NGX_LoggingInfo { LoggingCallback: Some(ngx_log), MinimumLoggingLevel: ffi::NVSDK_NGX_LOGGING_LEVEL_ON, DisableOtherLoggingSinks: false },
        };
        let logs_w = wide(log_dir);
        // A15: NGX's documented pre-Init requirements query (same rule as D3D12): only NGX's own AdapterUnsupported
        // verdict stops before Init and CreateFeature; any other answer or a failed query is reported and Init follows.
        if !requirements_off(Some(&*self.shared)) {
            let (instance, physical) = (raw.instance, raw.physical);
            let req = requirements_query(runtime_dir, &logs_w, Some(&*self.shared), |d, o| unsafe {
                ffi::NVSDK_NGX_VULKAN_GetFeatureRequirements(instance.as_raw() as *mut c_void, physical.as_raw() as *mut c_void, d, o)
            });
            if req.adapter_unsupported() {
                return Err(NrError::Unsupported { feature_supported: req.feature_supported, min_arch: req.min_arch, min_os: req.min_os });
            }
        }
        let r = unsafe {
            ffi::NVSDK_NGX_VULKAN_Init_with_ProjectID(
                PROJECT_ID.as_ptr(),
                c::ENGINE_TYPE_CUSTOM,
                ENGINE_VERSION.as_ptr(),
                logs_w.as_ptr(),
                raw.instance.as_raw() as *mut c_void,
                raw.physical.as_raw() as *mut c_void,
                self.raw.handle().as_raw() as *mut c_void,
                raw.gipa as *const c_void,
                raw.gdpa as *const c_void,
                &info,
                c::NGX_VERSION_API,
            )
        };
        self.shared.check("Init", r)?;
        let mut p = std::ptr::null_mut();
        let r = unsafe { ffi::NVSDK_NGX_VULKAN_GetCapabilityParameters(&mut p) };
        self.shared.check("Capability", r)?;
        self.params = p;
        capability_report(p, &self.shared);
        unsafe {
            ffi::NVSDK_NGX_Parameter_SetUI(p, c::DLSSNR_WIDTH.as_ptr(), self.width);
            ffi::NVSDK_NGX_Parameter_SetUI(p, c::DLSSNR_HEIGHT.as_ptr(), self.height);
            ffi::NVSDK_NGX_Parameter_SetI(p, c::DLSSNR_HINT_RENDER_PRESET.as_ptr(), self.settings.preset);
        }
        let dev = self.raw.handle();
        let (cb, (r, handle)) = raw_encode(&self.device, "911 NR create (raw Vulkan)", |cmd| {
            let mut handle = std::ptr::null_mut();
            let r = unsafe { ffi::NVSDK_NGX_VULKAN_CreateFeature1(dev.as_raw() as *mut c_void, cmd.as_raw() as *mut c_void, c::FEATURE_DLSSNR, p, &mut handle) };
            (r, handle)
        })?;
        queue.submit([cb]);
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| NrError::Backend(format!("poll: {e:?}")))?;
        self.shared.check("Create", r)?;
        self.handle = handle;
        self.shared.line(format!("loaded nvngx_dlssnr.dll: {}", loaded_runtime().as_deref().unwrap_or("NOT LOADED")));
        Ok(())
    }

    fn barrier(&self, cmd: vk::CommandBuffer, k: usize, old: vk::ImageLayout, new: vk::ImageLayout) -> vk::ImageMemoryBarrier<'static> {
        let _ = cmd;
        vk::ImageMemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::MEMORY_WRITE)
            .dst_access_mask(vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE)
            .old_layout(old)
            .new_layout(new)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(self.images[k])
            .subresource_range(vk::ImageSubresourceRange { aspect_mask: vk::ImageAspectFlags::COLOR, base_mip_level: 0, level_count: 1, base_array_layer: 0, layer_count: 1 })
    }
}

impl Recorder for VkRecorder {
    fn record(&mut self, job: &Job) -> Result<Recorded> {
        let slot = (job.index % RING as u64) as usize;
        if self.ts_pending[slot] {
            // Evaluation index-RING was submitted before this job was requested.
            self.ts_pending[slot] = false;
            let mut t = [0u64; 2];
            if unsafe { self.raw.get_query_pool_results(self.query_pool, (2 * slot) as u32, &mut t, vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WAIT) }.is_ok() && t[1] >= t[0] {
                if let Ok(mut g) = self.shared.gpu_ms.lock() {
                    g.push((t[1] - t[0]) as f64 * self.timestamp_period * 1e-6);
                }
            }
        }
        // wgpu-tracked layouts (constant between frames) <-> NGX layouts (inputs sampled, output storage).
        use vk::ImageLayout as L;
        let mut pairs = vec![(0usize, L::TRANSFER_DST_OPTIMAL, L::SHADER_READ_ONLY_OPTIMAL), (1, L::TRANSFER_SRC_OPTIMAL, L::GENERAL)];
        if self.settings.guides {
            pairs.push((2, L::GENERAL, L::SHADER_READ_ONLY_OPTIMAL));
            pairs.push((3, L::COLOR_ATTACHMENT_OPTIMAL, L::SHADER_READ_ONLY_OPTIMAL));
        }
        let p = self.params;
        let res = self.resources.as_mut_ptr();
        let guides = self.settings.guides;
        let (handle, pool, ts) = (self.handle, self.query_pool, (2 * slot) as u32);
        let reset = job.reset as i32;
        let (settings, w, h) = (self.settings.clone(), self.width, self.height);
        let this = &*self;
        let (cb, r) = raw_encode(&self.device, "911 NR evaluate (raw Vulkan)", |cmd| unsafe {
            let all = vk::PipelineStageFlags::ALL_COMMANDS;
            let to: Vec<_> = pairs.iter().map(|&(k, a, b)| this.barrier(cmd, k, a, b)).collect();
            let back: Vec<_> = pairs.iter().map(|&(k, a, b)| this.barrier(cmd, k, b, a)).collect();
            this.raw.cmd_pipeline_barrier(cmd, all, all, vk::DependencyFlags::empty(), &[], &[], &to);
            this.raw.cmd_reset_query_pool(cmd, pool, ts, 2);
            this.raw.cmd_write_timestamp(cmd, vk::PipelineStageFlags::BOTTOM_OF_PIPE, pool, ts);
            set_eval_params(p, &settings, w, h, reset, |name, which| {
                let r: *mut c_void = match which {
                    Res::Color => res.add(0).cast(),
                    Res::Output => res.add(1).cast(),
                    Res::Depth if guides => res.add(2).cast(),
                    Res::MVec if guides => res.add(3).cast(),
                    _ => std::ptr::null_mut(),
                };
                ffi::NVSDK_NGX_Parameter_SetVoidPointer(p, name.as_ptr(), r);
            });
            let r = ffi::NVSDK_NGX_VULKAN_EvaluateFeature_C(cmd.as_raw() as *mut c_void, handle, p, std::ptr::null());
            // NGX writes `output` as storage: make the writes available before the timestamp and the back transitions.
            let mem = vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::MEMORY_WRITE).dst_access_mask(vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE);
            this.raw.cmd_pipeline_barrier(cmd, all, all, vk::DependencyFlags::empty(), &[mem], &[], &[]);
            this.raw.cmd_write_timestamp(cmd, vk::PipelineStageFlags::BOTTOM_OF_PIPE, pool, ts + 1);
            this.raw.cmd_pipeline_barrier(cmd, all, all, vk::DependencyFlags::empty(), &[], &[], &back);
            r
        })?;
        self.ts_pending[slot] = true;
        log_evaluation(&self.shared, job, &self.settings, r)?;
        Ok(Recorded::Wgpu(cb))
    }

    fn wait_executed(&mut self, _executed: u64) {
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
    }
}

impl Drop for VkRecorder {
    fn drop(&mut self) {
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        unsafe {
            if !self.handle.is_null() {
                let r = ffi::NVSDK_NGX_VULKAN_ReleaseFeature(self.handle);
                self.shared.line(format!("Release=0x{r:X}"));
            }
            if !self.params.is_null() {
                ffi::NVSDK_NGX_VULKAN_DestroyParameters(self.params);
            }
            let r = ffi::NVSDK_NGX_VULKAN_Shutdown1(self.raw.handle().as_raw() as *mut c_void);
            self.shared.line(format!("Shutdown=0x{r:X}"));
            for v in self.views {
                self.raw.destroy_image_view(v, None);
            }
            self.raw.destroy_query_pool(self.query_pool, None);
        }
    }
}
