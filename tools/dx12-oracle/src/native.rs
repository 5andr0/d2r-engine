//! Original DXBC, no shader conversion, on wgpu's exact device, queue and inputs.
//! Adapted pass contract: native/port/source09/d3d.cpp at 14b1cfae.
#![allow(non_snake_case)]
use crate::{Result, need, write_receipt};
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
    vertices: &wgpu::Buffer,
    indices: &wgpu::Buffer,
    raw: &wgpu::Buffer,
    cb: &[wgpu::Buffer],
    textures: &BTreeMap<u32, wgpu::Texture>,
    manifest: &serde_json::Value,
    data: &BTreeMap<String, Vec<u8>>,
    output: &Path,
    adapter: &wgpu::AdapterInfo,
) -> Result<()> {
    unsafe {
        execute_inner(
            device, queue, vertices, indices, raw, cb, textures, manifest, data, output, adapter,
        )
    }
}
unsafe fn execute_inner(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    vertices: &wgpu::Buffer,
    indices: &wgpu::Buffer,
    raw: &wgpu::Buffer,
    cb: &[wgpu::Buffer],
    textures: &BTreeMap<u32, wgpu::Texture>,
    manifest: &serde_json::Value,
    data: &BTreeMap<String, Vec<u8>>,
    output: &Path,
    adapter: &wgpu::AdapterInfo,
) -> Result<()> {
    unsafe {
        need(
            adapter.backend == wgpu::Backend::Dx12,
            "WGSL must run on DX12",
        )?;
        let compiler_module = windows::Win32::System::LibraryLoader::GetModuleHandleW(
            windows::core::w!("d3dcompiler_47.dll"),
        )?;
        let mut compiler_path16 = vec![0u16; 32768];
        let compiler_len = windows::Win32::System::LibraryLoader::GetModuleFileNameW(
            Some(compiler_module),
            &mut compiler_path16,
        ) as usize;
        need(
            compiler_len > 0 && compiler_len < compiler_path16.len(),
            "FXC module path unavailable",
        )?;
        let compiler_path = String::from_utf16(&compiler_path16[..compiler_len])?;
        let compiler_sha256 = hash(&std::fs::read(&compiler_path)?);
        let dev = device
            .as_hal::<wgpu::hal::api::Dx12>()
            .ok_or("DX12 device required")?
            .raw_device()
            .clone();
        let q = queue
            .as_hal::<wgpu::hal::api::Dx12>()
            .ok_or("DX12 queue required")?
            .as_raw()
            .clone();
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
        let vb = raw_buffer(vertices)?;
        let ib = raw_buffer(indices)?;
        let particle = raw_buffer(raw)?;
        let constants: Vec<_> = cb.iter().map(|b| raw_buffer(b)).collect::<Result<_>>()?;
        let texture_handles: BTreeMap<_, _> = textures
            .iter()
            .map(|(slot, t)| Ok((*slot, raw_texture(t)?)))
            .collect::<Result<_>>()?;
        let info_queue = dev.cast::<ID3D12InfoQueue>().ok();
        need(
            info_queue.is_some(),
            "D3D12 validation info queue required for this diagnostic",
        )?;
        let mut shared = vec![];
        for (name, r, bytes) in [
            ("vertices76.bin", &vb, 209 * 76),
            ("indices32.bin", &ib, 1116 * 4),
            ("particle-stream512.bin", &particle, 512),
        ] {
            shared.push(serde_json::json!({"name":name,"wgpu_resource_com_identity":r.as_raw() as usize,"native_resource_com_identity":r.as_raw() as usize,"gpu_virtual_address":r.GetGPUVirtualAddress(),"source_bytes":bytes,"same_resource":true}));
        }
        for (i, name) in [
            "vs-b3.bin",
            "vs-b4.bin",
            "vs-b10.bin",
            "ps-b4.bin",
            "ps-b10.bin",
        ]
        .iter()
        .enumerate()
        {
            shared.push(serde_json::json!({"name":name,"wgpu_resource_com_identity":constants[i].as_raw() as usize,"native_resource_com_identity":constants[i].as_raw() as usize,"gpu_virtual_address":constants[i].GetGPUVirtualAddress(),"source_bytes":data[*name].len(),"same_resource":true}));
        }
        for (slot, r) in &texture_handles {
            shared.push(serde_json::json!({"name":format!("t{slot}-unorm-rgba8.bin"),"wgpu_resource_com_identity":r.as_raw() as usize,"native_resource_com_identity":r.as_raw() as usize,"same_resource":true}));
        }
        let mut params = [D3D12_ROOT_PARAMETER::default(); 7];
        for (i, reg) in [3, 4, 10, 4, 10].iter().enumerate() {
            params[i] = D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_CBV,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Descriptor: D3D12_ROOT_DESCRIPTOR {
                        ShaderRegister: *reg,
                        RegisterSpace: 0,
                    },
                },
                ShaderVisibility: if i < 3 {
                    D3D12_SHADER_VISIBILITY_VERTEX
                } else {
                    D3D12_SHADER_VISIBILITY_PIXEL
                },
            };
        }
        params[5] = D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_SRV,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                Descriptor: D3D12_ROOT_DESCRIPTOR {
                    ShaderRegister: 4,
                    RegisterSpace: 0,
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_VERTEX,
        };
        let range = D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 10,
            BaseShaderRegister: 10,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: 0,
        };
        params[6] = D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                    NumDescriptorRanges: 1,
                    pDescriptorRanges: &range,
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        };
        let sm = &manifest["samplers"];
        let samplers: Vec<_> = (0..8)
            .map(|i| D3D12_STATIC_SAMPLER_DESC {
                Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D12_TEXTURE_ADDRESS_MODE(
                    sm["address_modes"][i].as_i64().unwrap() as i32
                ),
                AddressV: D3D12_TEXTURE_ADDRESS_MODE(
                    sm["address_modes"][i].as_i64().unwrap() as i32
                ),
                AddressW: D3D12_TEXTURE_ADDRESS_MODE(
                    sm["address_modes"][i].as_i64().unwrap() as i32
                ),
                MaxAnisotropy: 1,
                ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
                BorderColor: D3D12_STATIC_BORDER_COLOR_OPAQUE_WHITE,
                MaxLOD: 16.,
                ShaderRegister: sm["slots"][i].as_u64().unwrap() as u32,
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
                ..Default::default()
            })
            .collect();
        let rs = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: 7,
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
        let blob = blob.ok_or("Missing root signature blob")?;
        let root: ID3D12RootSignature = dev.CreateRootSignature(
            0,
            std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize()),
        )?;
        let layout: Vec<_> = [
            (0, DXGI_FORMAT_R32G32B32A32_FLOAT, 0),
            (1, DXGI_FORMAT_R32G32B32_FLOAT, 16),
            (2, DXGI_FORMAT_R32G32B32A32_FLOAT, 28),
            (3, DXGI_FORMAT_R32G32_FLOAT, 44),
        ]
        .iter()
        .map(|(semantic, format, offset)| D3D12_INPUT_ELEMENT_DESC {
            SemanticName: s!("ATTR"),
            SemanticIndex: *semantic,
            Format: *format,
            InputSlot: 0,
            AlignedByteOffset: *offset,
            InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA,
            InstanceDataStepRate: 0,
        })
        .collect();
        let mut p = D3D12_GRAPHICS_PIPELINE_STATE_DESC::default();
        p.pRootSignature = ManuallyDrop::new(Some(root.clone()));
        let vs = &data["original-vs.dxbc"];
        let ps = &data["original-ps.dxbc"];
        p.VS = D3D12_SHADER_BYTECODE {
            pShaderBytecode: vs.as_ptr().cast(),
            BytecodeLength: vs.len(),
        };
        p.PS = D3D12_SHADER_BYTECODE {
            pShaderBytecode: ps.as_ptr().cast(),
            BytecodeLength: ps.len(),
        };
        p.InputLayout = D3D12_INPUT_LAYOUT_DESC {
            pInputElementDescs: layout.as_ptr(),
            NumElements: 4,
        };
        p.SampleMask = u32::MAX;
        p.RasterizerState = D3D12_RASTERIZER_DESC {
            FillMode: D3D12_FILL_MODE_SOLID,
            CullMode: D3D12_CULL_MODE_NONE,
            DepthClipEnable: true.into(),
            ..Default::default()
        };
        p.BlendState.IndependentBlendEnable = true.into();
        for i in 0..2 {
            p.BlendState.RenderTarget[i] = D3D12_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: if i == 0 {
                    D3D12_BLEND_ONE
                } else {
                    D3D12_BLEND_ZERO
                },
                DestBlend: if i == 0 {
                    D3D12_BLEND_ONE
                } else {
                    D3D12_BLEND_INV_SRC_ALPHA
                },
                BlendOp: D3D12_BLEND_OP_ADD,
                SrcBlendAlpha: if i == 0 {
                    D3D12_BLEND_ONE
                } else {
                    D3D12_BLEND_ZERO
                },
                DestBlendAlpha: if i == 0 {
                    D3D12_BLEND_ONE
                } else {
                    D3D12_BLEND_INV_SRC_ALPHA
                },
                BlendOpAlpha: D3D12_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
                ..Default::default()
            };
        }
        p.DepthStencilState = D3D12_DEPTH_STENCIL_DESC {
            DepthEnable: true.into(),
            DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ZERO,
            DepthFunc: D3D12_COMPARISON_FUNC_LESS_EQUAL,
            ..Default::default()
        };
        p.PrimitiveTopologyType = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
        p.NumRenderTargets = 2;
        p.RTVFormats[0] = DXGI_FORMAT_R16G16B16A16_FLOAT;
        p.RTVFormats[1] = p.RTVFormats[0];
        p.DSVFormat = DXGI_FORMAT_D32_FLOAT;
        p.SampleDesc.Count = 1;
        let pipeline_result = dev.CreateGraphicsPipelineState::<ID3D12PipelineState>(&p);
        ManuallyDrop::drop(&mut p.pRootSignature);
        let pipeline = pipeline_result?;
        let descriptors: ID3D12DescriptorHeap =
            dev.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 10,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
        let step =
            dev.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
        for (slot, r) in &texture_handles {
            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_SRV {
                        MipLevels: 1,
                        ..Default::default()
                    },
                },
            };
            let handle = D3D12_CPU_DESCRIPTOR_HANDLE {
                ptr: descriptors.GetCPUDescriptorHandleForHeapStart().ptr
                    + (*slot as usize - 10) * step,
            };
            dev.CreateShaderResourceView(r, Some(&desc), handle);
        }
        let rtvs: ID3D12DescriptorHeap = dev.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
            NumDescriptors: 2,
            ..Default::default()
        })?;
        let dsv: ID3D12DescriptorHeap = dev.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_DSV,
            NumDescriptors: 1,
            ..Default::default()
        })?;
        let mut desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: W as u64,
            Height: H,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..Default::default()
        };
        let mut targets = vec![];
        let mut readbacks = vec![];
        let mut footprints = vec![];
        let mut handles = vec![];
        for i in 0..2 {
            let clear = D3D12_CLEAR_VALUE {
                Format: desc.Format,
                Anonymous: D3D12_CLEAR_VALUE_0 {
                    Color: [i as f32; 4],
                },
            };
            let r = n.resource(
                &desc,
                D3D12_HEAP_TYPE_DEFAULT,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                Some(&clear),
            )?;
            let handle = D3D12_CPU_DESCRIPTOR_HANDLE {
                ptr: rtvs.GetCPUDescriptorHandleForHeapStart().ptr
                    + i * dev.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV)
                        as usize,
            };
            dev.CreateRenderTargetView(&r, None, handle);
            n.command
                .ClearRenderTargetView(handle, &[i as f32; 4], None);
            let (rb, foot) = n.readback(&desc)?;
            targets.push(r);
            readbacks.push(rb);
            footprints.push(foot);
            handles.push(handle);
        }
        desc.Format = DXGI_FORMAT_D32_FLOAT;
        desc.Flags = D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL;
        let dc = D3D12_CLEAR_VALUE {
            Format: desc.Format,
            Anonymous: D3D12_CLEAR_VALUE_0 {
                DepthStencil: D3D12_DEPTH_STENCIL_VALUE {
                    Depth: 1.,
                    Stencil: 0,
                },
            },
        };
        let depth = n.resource(
            &desc,
            D3D12_HEAP_TYPE_DEFAULT,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
            Some(&dc),
        )?;
        let dh = dsv.GetCPUDescriptorHandleForHeapStart();
        dev.CreateDepthStencilView(&depth, None, dh);
        n.command
            .ClearDepthStencilView(dh, D3D12_CLEAR_FLAG_DEPTH, 1., 0, None);
        let (depth_rb, depth_foot) = n.readback(&desc)?;
        // Active inputs are all read-only in exactly the states left by wgpu.
        // Unused texture slots were uploaded but never used in the wgpu pass;
        // explicitly transition then restore them to preserve wgpu's tracker.
        let sampled_state = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE
            | D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        for slot in [14, 15, 16, 18, 19] {
            n.barrier(
                &texture_handles[&slot],
                D3D12_RESOURCE_STATE_COPY_DEST,
                sampled_state,
            );
        }
        n.command.SetPipelineState(&pipeline);
        n.command.SetGraphicsRootSignature(&root);
        for (i, r) in constants.iter().enumerate() {
            n.command
                .SetGraphicsRootConstantBufferView(i as u32, r.GetGPUVirtualAddress());
        }
        n.command
            .SetGraphicsRootShaderResourceView(5, particle.GetGPUVirtualAddress());
        n.command.SetDescriptorHeaps(&[Some(descriptors.clone())]);
        n.command
            .SetGraphicsRootDescriptorTable(6, descriptors.GetGPUDescriptorHandleForHeapStart());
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
        n.command
            .OMSetRenderTargets(2, Some(handles.as_ptr()), false, Some(&dh));
        n.command.IASetVertexBuffers(
            0,
            Some(&[D3D12_VERTEX_BUFFER_VIEW {
                BufferLocation: vb.GetGPUVirtualAddress(),
                SizeInBytes: 209 * 76,
                StrideInBytes: 76,
            }]),
        );
        n.command.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
            BufferLocation: ib.GetGPUVirtualAddress(),
            SizeInBytes: 1116 * 4,
            Format: DXGI_FORMAT_R32_UINT,
        }));
        n.command
            .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        n.command.DrawIndexedInstanced(1116, 1, 0, 0, 0);
        for i in 0..2 {
            n.barrier(
                &targets[i],
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            );
            n.copy(&targets[i], &readbacks[i], footprints[i]);
        }
        n.barrier(
            &depth,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        );
        n.copy(&depth, &depth_rb, depth_foot);
        for slot in [14, 15, 16, 18, 19] {
            n.barrier(
                &texture_handles[&slot],
                sampled_state,
                D3D12_RESOURCE_STATE_COPY_DEST,
            );
        }
        n.command.Close()?;
        let list: ID3D12CommandList = n.command.cast()?;
        let fence: ID3D12Fence = dev.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let event = CreateEventW(None, false, false, None)?;
        if let Err(error) = fence.SetEventOnCompletion(1, event) {
            CloseHandle(event)?;
            return Err(error.into());
        }
        n.queue.ExecuteCommandLists(&[Some(list)]);
        let signal_result = n.queue.Signal(&fence, 1);
        let wait = if signal_result.is_ok() {
            WaitForSingleObject(event, 30_000)
        } else {
            WAIT_FAILED
        };
        if signal_result.is_err() || wait != WAIT_OBJECT_0 {
            let _ = write_receipt(
                &output.join("native-fence-failure45.json"),
                &serde_json::json!({"signal_error":signal_result.err().map(|e|e.to_string()),"wait_code":wait.0,"timeout_seconds":30,"exit_without_resource_destructors":true}),
            );
            eprintln!(
                "Native fence failed; terminating the diagnostic without dropping in-flight shared allocations"
            );
            // OS process teardown cancels its work; Rust resource destructors must
            // not free shared allocations while an uncompleted draw may read them.
            std::process::exit(1);
        }
        CloseHandle(event)?;
        dev.GetDeviceRemovedReason()?;
        let native_output = output.join("original-dxbc");
        crate::new_output(&native_output)?;
        let mut comparisons = vec![];
        let mut all_equal = true;
        readbacks.push(depth_rb);
        footprints.push(depth_foot);
        for i in 0..3 {
            let name = ["accum.rgba16f", "reveal.rgba16f", "depth.d32f"][i];
            let bpp = if i == 2 { 4 } else { 8 };
            let foot = footprints[i];
            let mut ptr = std::ptr::null_mut();
            let range = D3D12_RANGE {
                Begin: 0,
                End: foot.Offset as usize + foot.Footprint.RowPitch as usize * H as usize,
            };
            readbacks[i].Map(0, Some(&range), Some(&mut ptr))?;
            let mut packed = vec![0; W as usize * H as usize * bpp];
            for y in 0..H as usize {
                std::ptr::copy_nonoverlapping(
                    (ptr as *const u8)
                        .add(foot.Offset as usize + y * foot.Footprint.RowPitch as usize),
                    packed.as_mut_ptr().add(y * W as usize * bpp),
                    W as usize * bpp,
                );
            }
            readbacks[i].Unmap(0, Some(&D3D12_RANGE::default()));
            std::fs::write(native_output.join(name), &packed)?;
            let translated = std::fs::read(output.join(name))?;
            let different_bytes = packed
                .iter()
                .zip(&translated)
                .filter(|(a, b)| a != b)
                .count();
            let baseline_hash = [
                "770060a92579319cb6ce639305a7b3f93f99be423e9b9eaeeb4baba245eed5d4",
                "e6152d25a5a25bff4fe32c04acf675c74f657561a746fc5830c751bce5856e07",
            ];
            let baseline_equal = i == 2 || hash(&packed) == baseline_hash[i];
            let equal = packed.len() == translated.len() && different_bytes == 0 && baseline_equal;
            all_equal &= equal;
            let mut coverage = [0usize; 4];
            let mut nonfinite = 0;
            if i < 2 {
                for (a, b) in packed.chunks_exact(8).zip(translated.chunks_exact(8)) {
                    let clear = if i == 0 { 0 } else { 0x3c00 };
                    let changed = |pixel: &[u8]| {
                        pixel
                            .chunks_exact(2)
                            .any(|v| u16::from_le_bytes(v.try_into().unwrap()) != clear)
                    };
                    let ca = changed(a);
                    let cb = changed(b);
                    coverage[0] += ca as usize;
                    coverage[1] += cb as usize;
                    coverage[2] += (ca && cb) as usize;
                    coverage[3] += (ca != cb) as usize;
                    nonfinite += a
                        .chunks_exact(2)
                        .chain(b.chunks_exact(2))
                        .filter(|v| u16::from_le_bytes((*v).try_into().unwrap()) & 0x7c00 == 0x7c00)
                        .count();
                }
                need(
                    coverage[0] > 0 && coverage[1] > 0,
                    "Empty target is not shader validation",
                )?;
                need(nonfinite == 0, "Nonfinite HDR target")?;
            }
            let numerical = if i < 2 {
                Some(crate::compare::metrics(
                    &packed,
                    &translated,
                    i,
                    W,
                    H,
                    output,
                    if i == 0 { "accum" } else { "reveal" },
                )?)
            } else {
                None
            };
            comparisons.push(serde_json::json!({"numerical":numerical,"name":name,"native_sha256":hash(&packed),"wgsl_sha256":hash(&translated),"bytes":packed.len(),"byte_exact":equal,"native_matches_independent_retained_cpp_baseline":if i<2 {Some(baseline_equal)} else {None},"different_bytes":different_bytes,"coverage_native":coverage[0],"coverage_wgsl":coverage[1],"coverage_intersection":coverage[2],"coverage_difference":coverage[3],"nonfinite_components_both":nonfinite,"depth_qualification":if i==2 {"Depth writes disabled in original pass; equality validates the retained clear/test state, not interpolated fragment depths"} else {"not depth"}}));
        }
        let mut validation_messages = vec![];
        let mut validation_errors = 0;
        if let Some(info) = &info_queue {
            for index in 0..info.GetNumStoredMessages() {
                let mut bytes = 0usize;
                info.GetMessage(index, None, &mut bytes)?;
                let words = bytes.div_ceil(std::mem::size_of::<usize>());
                let mut storage = vec![0usize; words];
                let message = storage.as_mut_ptr().cast::<D3D12_MESSAGE>();
                info.GetMessage(index, Some(message), &mut bytes)?;
                let message = &*message;
                if message.Severity.0 <= D3D12_MESSAGE_SEVERITY_ERROR.0 {
                    validation_errors += 1;
                }
                validation_messages.push(serde_json::json!({"severity":message.Severity.0,"id":message.ID.0,"description":String::from_utf8_lossy(std::slice::from_raw_parts(message.pDescription,message.DescriptionByteLength)).trim_end_matches('\0')}));
            }
        }
        write_receipt(
            &output.join("comparison45.json"),
            &serde_json::json!({"same_process":true,"wgsl_compiler":{"kind":"Fxc","loaded_module_path":compiler_path,"loaded_module_sha256":compiler_sha256},"d3d12_info_queue_available":info_queue.is_some(),"d3d12_validation_errors":validation_errors,"d3d12_validation_messages":validation_messages,"same_physical_device":true,"same_physical_queue":true,"wgpu_device_com_identity":dev.as_raw() as usize,"native_device_com_identity":dev.as_raw() as usize,"queue_com_identity":q.as_raw() as usize,"shared_inputs":shared,"native_input_allocations":0,"native_input_uploads":0,"synchronization":"wgpu poll complete, exclusive native submission on same queue, explicit native fence complete; input states restored","shader_only_raw76":true,"bevy_asset_prepare_tested":false,"width":W,"height":H,"draws_per_path":1,"original_vs_dxbc_sha256":hash(vs),"original_ps_dxbc_sha256":hash(ps),"targets":comparisons,"byte_exact_all":all_equal,"native_committed_bytes":n.allocated,"limitations":"One retained IceBolt component; decoded position.w=0 bridge, historical camera and qualified fixture constants, no live original native-VB proof, VM, trail, resolve or full-Bevy integration. Native DXBC is a Windows diagnostic only."}),
        )?;
        need(
            validation_errors == 0,
            "D3D12 validation errors; preserve evidence",
        )?;
        need(
            all_equal,
            "Original DXBC / WGSL mismatch; preserve evidence, no tuning/retry",
        )?;
        Ok(())
    }
}
