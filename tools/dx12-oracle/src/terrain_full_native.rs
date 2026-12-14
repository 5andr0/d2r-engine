//! Original DXBC, no shader conversion, on wgpu's exact device, queue and inputs.
//! Full Terrain40 SourceBank pass, exact original four shader stages.
#![allow(non_snake_case)]
use crate::{Result, need};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, mem::ManuallyDrop, path::Path};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Direct3D::*, Direct3D12::*, Dxgi::Common::*},
        System::Threading::*,
    },
    core::{Interface, s},
};
const W: u32 = 1920;
const H: u32 = 1080;
fn hash(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}

struct Native {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    command: ID3D12GraphicsCommandList,
    _allocator: ID3D12CommandAllocator,
    resources: Vec<ID3D12Resource>,
    allocated: u64,
}
impl Native {
    unsafe fn resource(
        &mut self,
        desc: &D3D12_RESOURCE_DESC,
        heap: D3D12_HEAP_TYPE,
        state: D3D12_RESOURCE_STATES,
        clear: Option<&D3D12_CLEAR_VALUE>,
    ) -> Result<ID3D12Resource> {
        unsafe {
            self.allocated += self
                .device
                .GetResourceAllocationInfo(0, &[*desc])
                .SizeInBytes;
            need(
                self.allocated <= 256 * 1024 * 1024,
                "256MiB native allocation limit",
            )?;
            let hp = D3D12_HEAP_PROPERTIES {
                Type: heap,
                ..Default::default()
            };
            let mut resource = None;
            self.device.CreateCommittedResource(
                &hp,
                D3D12_HEAP_FLAG_NONE,
                desc,
                state,
                clear.map(|v| v as *const _),
                &mut resource,
            )?;
            let r: ID3D12Resource = resource.ok_or("Resource missing")?;
            self.resources.push(r.clone());
            Ok(r)
        }
    }
    unsafe fn readback(
        &mut self,
        desc: &D3D12_RESOURCE_DESC,
    ) -> Result<(ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)> {
        unsafe {
            let mut foot = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
            let mut size = 0;
            self.device.GetCopyableFootprints(
                desc,
                0,
                1,
                0,
                Some(&mut foot),
                None,
                None,
                Some(&mut size),
            );
            let d = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: size,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                ..Default::default()
            };
            Ok((
                self.resource(
                    &d,
                    D3D12_HEAP_TYPE_READBACK,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    None,
                )?,
                foot,
            ))
        }
    }
    unsafe fn barrier(
        &self,
        r: &ID3D12Resource,
        before: D3D12_RESOURCE_STATES,
        after: D3D12_RESOURCE_STATES,
    ) {
        unsafe {
            let mut b = D3D12_RESOURCE_BARRIER {
                Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
                Anonymous: D3D12_RESOURCE_BARRIER_0 {
                    Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                        pResource: ManuallyDrop::new(Some(r.clone())),
                        Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                        StateBefore: before,
                        StateAfter: after,
                    }),
                },
                ..Default::default()
            };
            self.command.ResourceBarrier(std::slice::from_ref(&b));
            // Generated unions do not implement Drop; release precisely our clone.
            ManuallyDrop::drop(&mut (*b.Anonymous.Transition).pResource);
        }
    }
    unsafe fn copy(
        &self,
        resource: &ID3D12Resource,
        readback: &ID3D12Resource,
        foot: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    ) {
        unsafe {
            let mut src = D3D12_TEXTURE_COPY_LOCATION {
                pResource: ManuallyDrop::new(Some(resource.clone())),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                ..Default::default()
            };
            let mut dst = D3D12_TEXTURE_COPY_LOCATION {
                pResource: ManuallyDrop::new(Some(readback.clone())),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: foot,
                },
            };
            self.command.CopyTextureRegion(&dst, 0, 0, 0, &src, None);
            ManuallyDrop::drop(&mut src.pResource);
            ManuallyDrop::drop(&mut dst.pResource);
        }
    }
}
unsafe fn raw_buffer(b: &wgpu::Buffer) -> Result<ID3D12Resource> {
    unsafe {
        Ok(b.as_hal::<wgpu::hal::api::Dx12>()
            .ok_or("DX12 buffer required")?
            .raw_resource()
            .clone())
    }
}
unsafe fn raw_texture(t: &wgpu::Texture) -> Result<ID3D12Resource> {
    unsafe {
        Ok(t.as_hal::<wgpu::hal::api::Dx12>()
            .ok_or("DX12 texture required")?
            .raw_resource()
            .clone())
    }
}

/// Safety is contained here: caller has completed its wgpu submission and keeps
/// the exact input owners alive. No wgpu work or mutations occur during this call.
pub fn execute(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    inputs: &crate::terrain_prefix::Inputs,
    m: &crate::terrain_full::Material,
    f: &crate::terrain::Fixture,
    output: &Path,
) -> Result<()> {
    let result = unsafe { inner(device, queue, inputs, m, f, output) };
    if let Err(e) = &result {
        let messages = validation(device)
            .unwrap_or_else(|error| serde_json::json!({"snapshot_error":error.to_string()}));
        crate::write_receipt(
            &output.join("native-full-failure.json"),
            &serde_json::json!({"error":e.to_string(),"D3D12_validation_snapshot":messages,"no_automatic_retry":true}),
        )?;
    }
    result
}
pub fn validation(device: &wgpu::Device) -> Result<serde_json::Value> {
    unsafe {
        let dev = device
            .as_hal::<wgpu::hal::api::Dx12>()
            .ok_or("DX12 validation device")?
            .raw_device()
            .clone();
        let info: ID3D12InfoQueue = dev.cast()?;
        let mut rows = vec![];
        let mut errors = 0;
        let mut warnings = 0;
        for index in 0..info.GetNumStoredMessages() {
            let mut size = 0;
            info.GetMessage(index, None, &mut size)?;
            let mut words = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
            let p = words.as_mut_ptr().cast::<D3D12_MESSAGE>();
            info.GetMessage(index, Some(p), &mut size)?;
            let m = &*p;
            errors += (m.Severity.0 <= D3D12_MESSAGE_SEVERITY_ERROR.0) as usize;
            warnings += (m.Severity == D3D12_MESSAGE_SEVERITY_WARNING) as usize;
            rows.push(serde_json::json!({"severity":m.Severity.0,"id":m.ID.0,"description":String::from_utf8_lossy(std::slice::from_raw_parts(m.pDescription,m.DescriptionByteLength)).trim_end_matches('\0')}));
        }
        Ok(serde_json::json!({"errors":errors,"warnings":warnings,"messages":rows}))
    }
}
unsafe fn inner(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    inputs: &crate::terrain_prefix::Inputs,
    m: &crate::terrain_full::Material,
    f: &crate::terrain::Fixture,
    output: &Path,
) -> Result<()> {
    unsafe {
        let dev = device
            .as_hal::<wgpu::hal::api::Dx12>()
            .ok_or("Native full DX12 device required")?
            .raw_device()
            .clone();
        let q = queue
            .as_hal::<wgpu::hal::api::Dx12>()
            .ok_or("Native full DX12 queue required")?
            .as_raw()
            .clone();
        let info: ID3D12InfoQueue = dev.cast()?;
        let first_message = info.GetNumStoredMessages();
        let allocator: ID3D12CommandAllocator =
            dev.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
        let command: ID3D12GraphicsCommandList =
            dev.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
        let mut n = Native {
            device: dev.clone(),
            queue: q.clone(),
            command,
            _allocator: allocator,
            resources: vec![],
            allocated: 0,
        };
        let vb = raw_buffer(&inputs.vertices)?;
        let ib = raw_buffer(&inputs.indices)?;
        let constants: Vec<_> = inputs
            .constants
            .iter()
            .map(|b| raw_buffer(b))
            .collect::<Result<_>>()?;
        let lights: BTreeMap<_, _> = m
            .lights
            .iter()
            .map(|(s, b)| Ok((*s, raw_buffer(b)?)))
            .collect::<Result<_>>()?;
        let images: BTreeMap<_, _> = m
            .textures
            .iter()
            .map(|(s, t)| Ok((*s, raw_texture(t)?)))
            .collect::<Result<_>>()?;
        let mut shared = vec![];
        for (name, r, bytes) in std::iter::once(("raw28".to_string(), &vb, 151900))
            .chain(std::iter::once(("wholeIB".to_string(), &ib, 22188)))
            .chain(
                constants
                    .iter()
                    .enumerate()
                    .map(|(i, r)| (format!("CB{i}"), r, 1536)),
            )
            .chain(
                lights
                    .iter()
                    .map(|(s, r)| (format!("PS_t{s}"), r, f.lights[s].len() as u64)),
            )
        {
            let mut owner: Option<ID3D12Device> = None;
            r.GetDevice(&mut owner)?;
            need(
                owner.ok_or("Shared resource owner missing")?.as_raw() == dev.as_raw(),
                "Same actual native device identity",
            )?;
            shared.push(serde_json::json!({"name":name,"COM_identity":r.as_raw()as usize,"GPU_address":r.GetGPUVirtualAddress(),"source_bytes":bytes,"same_wgpu_native_resource":true}));
        }
        for (s, r) in &images {
            let d = r.GetDesc();
            let mut owner: Option<ID3D12Device> = None;
            r.GetDevice(&mut owner)?;
            need(
                owner.ok_or("Texture device missing")?.as_raw() == dev.as_raw(),
                "Texture actual device identity",
            )?;
            shared.push(serde_json::json!({"name":format!("PS_t{s}"),"COM_identity":r.as_raw()as usize,"format":d.Format.0,"width":d.Width,"height":d.Height,"layers":d.DepthOrArraySize,"mips":d.MipLevels,"same_wgpu_native_resource":true}));
        }
        need(shared.len() == 37, "Exactly37 physical original inputs")?;
        let mut params = [D3D12_ROOT_PARAMETER::default(); 30];
        let mut ranges = [D3D12_DESCRIPTOR_RANGE::default(); 2];
        for stage in 0..2 {
            let vis = if stage == 0 {
                D3D12_SHADER_VISIBILITY_VERTEX
            } else {
                D3D12_SHADER_VISIBILITY_PIXEL
            };
            for b in 0..14 {
                params[stage * 14 + b] = D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_CBV,
                    Anonymous: D3D12_ROOT_PARAMETER_0 {
                        Descriptor: D3D12_ROOT_DESCRIPTOR {
                            ShaderRegister: b as u32,
                            RegisterSpace: 0,
                        },
                    },
                    ShaderVisibility: vis,
                };
            }
            ranges[stage] = D3D12_DESCRIPTOR_RANGE {
                RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
                NumDescriptors: 64,
                BaseShaderRegister: 0,
                RegisterSpace: 0,
                OffsetInDescriptorsFromTableStart: 0,
            };
            params[28 + stage] = D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: 1,
                        pDescriptorRanges: &ranges[stage],
                    },
                },
                ShaderVisibility: vis,
            };
        }
        let samplers: Vec<_> = (0..8)
            .map(|s| {
                let a = if s == 0 {
                    D3D12_TEXTURE_ADDRESS_MODE_WRAP
                } else {
                    D3D12_TEXTURE_ADDRESS_MODE_CLAMP
                };
                D3D12_STATIC_SAMPLER_DESC {
                    Filter: if s >= 6 {
                        D3D12_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT
                    } else {
                        D3D12_FILTER_MIN_MAG_MIP_LINEAR
                    },
                    AddressU: a,
                    AddressV: a,
                    AddressW: a,
                    ComparisonFunc: D3D12_COMPARISON_FUNC_LESS_EQUAL,
                    MaxLOD: f32::MAX,
                    ShaderRegister: s,
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
                    ..Default::default()
                }
            })
            .collect();
        let rs = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: 30,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 8,
            pStaticSamplers: samplers.as_ptr(),
            Flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT,
        };
        let mut blob = None;
        let mut errors = None;
        D3D12SerializeRootSignature(
            &rs,
            D3D_ROOT_SIGNATURE_VERSION_1,
            &mut blob,
            Some(&mut errors),
        )?;
        let blob = blob.ok_or("Missing full root signature")?;
        let root: ID3D12RootSignature = dev.CreateRootSignature(
            0,
            std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize()),
        )?;
        let layout: Vec<_> = [
            (0, DXGI_FORMAT_R32G32B32A32_FLOAT, 0),
            (1, DXGI_FORMAT_R32G32B32_FLOAT, 16),
            (2, DXGI_FORMAT_R32G32B32A32_FLOAT, 0),
            (3, DXGI_FORMAT_R32G32_FLOAT, 16),
        ]
        .into_iter()
        .map(|(i, fmt, offset)| D3D12_INPUT_ELEMENT_DESC {
            SemanticName: s!("ATTR"),
            SemanticIndex: i,
            Format: fmt,
            InputSlot: 0,
            AlignedByteOffset: offset,
            InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA,
            ..Default::default()
        })
        .collect();
        let mut p = D3D12_GRAPHICS_PIPELINE_STATE_DESC::default();
        p.pRootSignature = ManuallyDrop::new(Some(root.clone()));
        let bc = |s: &str| {
            let b = &f.originals[s];
            D3D12_SHADER_BYTECODE {
                pShaderBytecode: b.as_ptr().cast(),
                BytecodeLength: b.len(),
            }
        };
        p.VS = bc("vs");
        p.HS = bc("hs");
        p.DS = bc("ds");
        p.PS = bc("ps");
        p.InputLayout = D3D12_INPUT_LAYOUT_DESC {
            pInputElementDescs: layout.as_ptr(),
            NumElements: 4,
        };
        p.SampleMask = u32::MAX;
        p.SampleDesc.Count = 1;
        p.PrimitiveTopologyType = D3D12_PRIMITIVE_TOPOLOGY_TYPE_PATCH;
        p.RasterizerState = D3D12_RASTERIZER_DESC {
            FillMode: D3D12_FILL_MODE_SOLID,
            CullMode: D3D12_CULL_MODE_NONE,
            DepthClipEnable: true.into(),
            ..Default::default()
        };
        p.BlendState.IndependentBlendEnable = true.into();
        p.NumRenderTargets = 3;
        for i in 0..3 {
            p.BlendState.RenderTarget[i].RenderTargetWriteMask =
                D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
            p.RTVFormats[i] = if i == 2 {
                DXGI_FORMAT_R32G32_FLOAT
            } else {
                DXGI_FORMAT_R16G16B16A16_FLOAT
            };
        }
        p.DepthStencilState = D3D12_DEPTH_STENCIL_DESC {
            DepthEnable: true.into(),
            DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ALL,
            DepthFunc: D3D12_COMPARISON_FUNC_LESS_EQUAL,
            ..Default::default()
        };
        p.DSVFormat = DXGI_FORMAT_D32_FLOAT;
        let created = dev.CreateGraphicsPipelineState::<ID3D12PipelineState>(&p);
        ManuallyDrop::drop(&mut p.pRootSignature);
        let pipeline = created?;
        let descriptors: ID3D12DescriptorHeap =
            dev.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 128,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                ..Default::default()
            })?;
        let step =
            dev.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
        let cpu = |i: usize| D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: descriptors.GetCPUDescriptorHandleForHeapStart().ptr + i * step,
        };
        // Reproduce the host's NULL dimensions exactly. In particular30..32 stay2D
        // and are unobserved under this pinned bit16-off bank; no guessed array zeros.
        for stage in 0..2 {
            for slot in 0..64 {
                let mut s = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
                    ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Texture2D: D3D12_TEX2D_SRV {
                            MipLevels: 1,
                            ..Default::default()
                        },
                    },
                };
                if stage == 1 && [4, 5, 8].contains(&slot) {
                    s = D3D12_SHADER_RESOURCE_VIEW_DESC {
                        Format: if slot == 8 {
                            DXGI_FORMAT_R32G32B32A32_FLOAT
                        } else {
                            DXGI_FORMAT_UNKNOWN
                        },
                        ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                            Buffer: D3D12_BUFFER_SRV {
                                NumElements: 1,
                                StructureByteStride: if slot == 4 {
                                    4
                                } else if slot == 5 {
                                    1024
                                } else {
                                    0
                                },
                                ..Default::default()
                            },
                        },
                    };
                } else if stage == 1 && [33, 34].contains(&slot) {
                    s.ViewDimension = D3D12_SRV_DIMENSION_TEXTURECUBE;
                    s.Anonymous.TextureCube = D3D12_TEXCUBE_SRV {
                        MipLevels: 1,
                        ..Default::default()
                    };
                } else if stage == 1 && [39, 40].contains(&slot) {
                    s.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE2DARRAY;
                    s.Anonymous.Texture2DArray = D3D12_TEX2D_ARRAY_SRV {
                        MipLevels: 1,
                        ArraySize: 1,
                        ..Default::default()
                    };
                } else if stage == 1 && (45..=48).contains(&slot) {
                    s.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE3D;
                    s.Anonymous.Texture3D = D3D12_TEX3D_SRV {
                        MipLevels: 1,
                        ..Default::default()
                    };
                }
                dev.CreateShaderResourceView(None, Some(&s), cpu(stage * 64 + slot));
            }
        }
        for (slot, r) in &lights {
            let s = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: if *slot == 8 {
                    DXGI_FORMAT_R32G32B32A32_FLOAT
                } else {
                    DXGI_FORMAT_UNKNOWN
                },
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_SRV {
                        NumElements: if *slot == 8 { 10 } else { 1 },
                        StructureByteStride: if *slot == 4 {
                            4
                        } else if *slot == 5 {
                            1024
                        } else {
                            0
                        },
                        ..Default::default()
                    },
                },
            };
            dev.CreateShaderResourceView(r, Some(&s), cpu(64 + *slot as usize));
        }
        for (slot, r) in &images {
            let d = r.GetDesc();
            let mut s = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: d.Format,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_SRV {
                        MipLevels: d.MipLevels as u32,
                        ..Default::default()
                    },
                },
            };
            if *slot == 34 {
                s.ViewDimension = D3D12_SRV_DIMENSION_TEXTURECUBE;
                s.Anonymous.TextureCube = D3D12_TEXCUBE_SRV {
                    MipLevels: 9,
                    ..Default::default()
                };
            }
            dev.CreateShaderResourceView(r, Some(&s), cpu(64 + *slot as usize));
        }
        let rtvs: ID3D12DescriptorHeap = dev.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
            NumDescriptors: 3,
            ..Default::default()
        })?;
        let dsv: ID3D12DescriptorHeap = dev.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_DSV,
            NumDescriptors: 1,
            ..Default::default()
        })?;
        let mut outputs = vec![];
        let mut readbacks = vec![];
        let mut footprints = vec![];
        let mut handles = vec![];
        let colors = [
            crate::terrain_full::CLEAR_BITS.map(f32::from_bits),
            [0.; 4],
            [0.; 4],
        ];
        for i in 0..4 {
            let format = if i == 3 {
                DXGI_FORMAT_D32_FLOAT
            } else if i == 2 {
                DXGI_FORMAT_R32G32_FLOAT
            } else {
                DXGI_FORMAT_R16G16B16A16_FLOAT
            };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: W as u64,
                Height: H,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Flags: if i == 3 {
                    D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL
                } else {
                    D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET
                },
                ..Default::default()
            };
            let clear = if i == 3 {
                D3D12_CLEAR_VALUE {
                    Format: format,
                    Anonymous: D3D12_CLEAR_VALUE_0 {
                        DepthStencil: D3D12_DEPTH_STENCIL_VALUE {
                            Depth: 1.,
                            Stencil: 0,
                        },
                    },
                }
            } else {
                D3D12_CLEAR_VALUE {
                    Format: format,
                    Anonymous: D3D12_CLEAR_VALUE_0 { Color: colors[i] },
                }
            };
            let r = n.resource(
                &desc,
                D3D12_HEAP_TYPE_DEFAULT,
                if i == 3 {
                    D3D12_RESOURCE_STATE_DEPTH_WRITE
                } else {
                    D3D12_RESOURCE_STATE_RENDER_TARGET
                },
                Some(&clear),
            )?;
            // Outputs must not alias any original resource COM identity. Committed
            // output resources are distinct, never imported source heaps.
            need(
                ![&vb, &ib]
                    .into_iter()
                    .chain(constants.iter())
                    .chain(lights.values())
                    .chain(images.values())
                    .any(|source| source.as_raw() == r.as_raw()),
                "Native output aliases original resource",
            )?;
            if i == 3 {
                let h = dsv.GetCPUDescriptorHandleForHeapStart();
                dev.CreateDepthStencilView(&r, None, h);
                n.command
                    .ClearDepthStencilView(h, D3D12_CLEAR_FLAG_DEPTH, 1., 0, None);
            } else {
                let h = D3D12_CPU_DESCRIPTOR_HANDLE {
                    ptr: rtvs.GetCPUDescriptorHandleForHeapStart().ptr
                        + i * dev.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV)
                            as usize,
                };
                dev.CreateRenderTargetView(&r, None, h);
                n.command.ClearRenderTargetView(h, &colors[i], None);
                handles.push(h);
            }
            let (rb, foot) = n.readback(&desc)?;
            outputs.push(r);
            readbacks.push(rb);
            footprints.push(foot);
        }
        n.command.SetPipelineState(&pipeline);
        n.command.SetGraphicsRootSignature(&root);
        for (i, r) in constants.iter().enumerate() {
            n.command
                .SetGraphicsRootConstantBufferView(i as u32, r.GetGPUVirtualAddress());
        }
        n.command.SetDescriptorHeaps(&[Some(descriptors.clone())]);
        let base = descriptors.GetGPUDescriptorHandleForHeapStart();
        n.command.SetGraphicsRootDescriptorTable(28, base);
        n.command.SetGraphicsRootDescriptorTable(
            29,
            D3D12_GPU_DESCRIPTOR_HANDLE {
                ptr: base.ptr + 64 * step as u64,
            },
        );
        n.command.RSSetViewports(&[D3D12_VIEWPORT {
            Width: W as f32,
            Height: H as f32,
            MaxDepth: 1.,
            ..Default::default()
        }]);
        n.command.RSSetScissorRects(&[RECT {
            left: 0,
            top: 0,
            right: W as i32,
            bottom: H as i32,
        }]);
        let dh = dsv.GetCPUDescriptorHandleForHeapStart();
        n.command
            .OMSetRenderTargets(3, Some(handles.as_ptr()), false, Some(&dh));
        n.command.IASetVertexBuffers(
            0,
            Some(&[D3D12_VERTEX_BUFFER_VIEW {
                BufferLocation: vb.GetGPUVirtualAddress(),
                SizeInBytes: 151900,
                StrideInBytes: 28,
            }]),
        );
        n.command.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
            BufferLocation: ib.GetGPUVirtualAddress(),
            SizeInBytes: 22188,
            Format: DXGI_FORMAT_R32_UINT,
        }));
        n.command
            .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_3_CONTROL_POINT_PATCHLIST);
        n.command.DrawIndexedInstanced(5547, 1, 0, 0, 0);
        for i in 0..4 {
            n.barrier(
                &outputs[i],
                if i == 3 {
                    D3D12_RESOURCE_STATE_DEPTH_WRITE
                } else {
                    D3D12_RESOURCE_STATE_RENDER_TARGET
                },
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            );
            n.copy(&outputs[i], &readbacks[i], footprints[i]);
        }
        n.command.Close()?;
        let list: ID3D12CommandList = n.command.cast()?;
        let fence: ID3D12Fence = dev.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let event = CreateEventW(None, false, false, None)?;
        if let Err(e) = fence.SetEventOnCompletion(1, event) {
            CloseHandle(event)?;
            return Err(e.into());
        }
        n.queue.ExecuteCommandLists(&[Some(list)]);
        let signal = q.Signal(&fence, 1);
        let wait = if signal.is_ok() {
            WaitForSingleObject(event, 30000)
        } else {
            WAIT_FAILED
        };
        if signal.is_err() || wait != WAIT_OBJECT_0 {
            let _ = crate::write_receipt(
                &output.join("native-full-fence-failure.json"),
                &serde_json::json!({"signal_error":signal.err().map(|e|e.to_string()),"wait_code":wait.0,"exit_without_inflight_destructors":true}),
            );
            std::process::exit(1);
        }
        CloseHandle(event)?;
        dev.GetDeviceRemovedReason()?;
        let path = output.join("original-dxbc");
        crate::new_output(&path)?;
        let mut results = vec![];
        for i in 0..4 {
            let foot = footprints[i];
            let bpp = if i == 3 { 4 } else { 8 };
            let mut ptr = std::ptr::null_mut();
            readbacks[i].Map(
                0,
                Some(&D3D12_RANGE {
                    Begin: 0,
                    End: foot.Offset as usize + foot.Footprint.RowPitch as usize * H as usize,
                }),
                Some(&mut ptr),
            )?;
            let mut bytes = vec![0; W as usize * H as usize * bpp];
            for y in 0..H as usize {
                std::ptr::copy_nonoverlapping(
                    (ptr as *const u8)
                        .add(foot.Offset as usize + y * foot.Footprint.RowPitch as usize),
                    bytes.as_mut_ptr().add(y * W as usize * bpp),
                    W as usize * bpp,
                );
            }
            readbacks[i].Unmap(0, Some(&D3D12_RANGE::default()));
            std::fs::write(path.join(crate::terrain_full::NAMES[i]), &bytes)?;
            results.push(serde_json::json!({"name":crate::terrain_full::NAMES[i],"bytes":bytes.len(),"sha256":hash(&bytes),"output_COM_identity":outputs[i].as_raw()as usize,"input_COM_nonalias_checked":true}));
        }
        let mut messages = vec![];
        let mut validation_errors = 0;
        for index in first_message..info.GetNumStoredMessages() {
            let mut size = 0;
            info.GetMessage(index, None, &mut size)?;
            let mut storage = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
            let p = storage.as_mut_ptr().cast::<D3D12_MESSAGE>();
            info.GetMessage(index, Some(p), &mut size)?;
            let m = &*p;
            validation_errors += (m.Severity.0 <= D3D12_MESSAGE_SEVERITY_ERROR.0) as usize;
            messages.push(serde_json::json!({"severity":m.Severity.0,"id":m.ID.0,"description":String::from_utf8_lossy(std::slice::from_raw_parts(m.pDescription,m.DescriptionByteLength)).trim_end_matches('\0')}));
        }
        crate::write_receipt(
            &output.join("native-full-receipt.json"),
            &serde_json::json!({"device_COM_identity":dev.as_raw()as usize,"queue_COM_identity":q.as_raw()as usize,"shared_inputs":shared,"original_shader_sha256":f.originals.iter().map(|(s,b)|(s.clone(),hash(b))).collect::<BTreeMap<_,_>>(),"native_source_uploads":0,"native_source_allocations":0,"native_committed_output_readback_bytes":n.allocated,"native_cap":256*1024*1024,"original_input_states_changed":false,"same_queue_explicit_fence_complete":true,"native_draws":1,"indices":5547,"patches":1849,"untouched_original_PS":true,"diagnostic_sampler_table_not_native_game_recovery":true,"normal_and_unwritten_clear_diagnostic_zero":true,"HDR_clear_bits":crate::terrain_full::CLEAR_BITS,"unwritten_MRT2_not_velocity":true,"outputs":results,"validation_errors":validation_errors,"validation_messages":messages}),
        )?;
        need(
            validation_errors == 0,
            "Original native full draw validation errors; preserve raw outputs",
        )?;
        Ok(())
    }
}
