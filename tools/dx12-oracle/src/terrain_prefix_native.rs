//! Actual original VS/HS/DS stream output and separate domain observation.
//! No original shader input allocations/uploads and no replacement original DS.
use crate::{
    Result, need,
    terrain_prefix::Inputs,
    terrain::{Fixture, hash},
};
use std::{ffi::CString, mem::ManuallyDrop, path::Path};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Direct3D::*, Direct3D12::*, Dxgi::Common::*},
        System::Threading::*,
    },
    core::{Interface, PCSTR},
};
const INDICES: u32 = 5547;
const PATCHES: u64 = 1849;
pub struct Captured {
    pub domains: Vec<u8>,
    pub original_ds: Vec<u8>,
    pub receipt: serde_json::Value,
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
    unsafe fn buffer(
        &mut self,
        bytes: u64,
        heap: D3D12_HEAP_TYPE,
        state: D3D12_RESOURCE_STATES,
    ) -> Result<ID3D12Resource> {
        unsafe {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: bytes,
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
            self.allocated += self
                .device
                .GetResourceAllocationInfo(0, &[desc])
                .SizeInBytes;
            need(
                self.allocated <= 16 * 1024 * 1024,
                "Terrain prefix native16MiB output allocation cap",
            )?;
            let hp = D3D12_HEAP_PROPERTIES {
                Type: heap,
                ..Default::default()
            };
            let mut value = None;
            self.device.CreateCommittedResource(
                &hp,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                state,
                None,
                &mut value,
            )?;
            let value: ID3D12Resource = value.ok_or("Native output resource missing")?;
            self.resources.push(value.clone());
            Ok(value)
        }
    }
    unsafe fn initialize_output(&mut self, bytes: &[u8]) -> Result<ID3D12Resource> {
        unsafe {
            // These uploads initialize private SO sentinels/counters, never source inputs.
            let value = self.buffer(
                bytes.len() as u64,
                D3D12_HEAP_TYPE_UPLOAD,
                D3D12_RESOURCE_STATE_GENERIC_READ,
            )?;
            let mut ptr = std::ptr::null_mut();
            value.Map(0, Some(&D3D12_RANGE::default()), Some(&mut ptr))?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast(), bytes.len());
            value.Unmap(0, None);
            Ok(value)
        }
    }
    unsafe fn barrier(
        &self,
        r: &ID3D12Resource,
        before: D3D12_RESOURCE_STATES,
        after: D3D12_RESOURCE_STATES,
    ) {
        unsafe {
            let mut barrier = D3D12_RESOURCE_BARRIER {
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
            self.command.ResourceBarrier(std::slice::from_ref(&barrier));
            ManuallyDrop::drop(&mut (*barrier.Anonymous.Transition).pResource);
        }
    }
    unsafe fn map(&self, buffer: &ID3D12Resource, size: usize) -> Result<Vec<u8>> {
        unsafe {
            let mut ptr = std::ptr::null_mut();
            buffer.Map(
                0,
                Some(&D3D12_RANGE {
                    Begin: 0,
                    End: size,
                }),
                Some(&mut ptr),
            )?;
            let bytes = std::slice::from_raw_parts(ptr.cast(), size).to_vec();
            buffer.Unmap(0, Some(&D3D12_RANGE::default()));
            Ok(bytes)
        }
    }
    unsafe fn query(&self, kind: D3D12_QUERY_HEAP_TYPE) -> Result<ID3D12QueryHeap> {
        unsafe {
            let mut value = None;
            self.device.CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC {
                    Type: kind,
                    Count: 1,
                    NodeMask: 0,
                },
                &mut value,
            )?;
            Ok(value.ok_or("Query heap missing")?)
        }
    }
    unsafe fn record_so(&mut self, pipeline: &ID3D12PipelineState, stride: u32) -> Result<SoJob> {
        unsafe {
            let expected = INDICES as usize * stride as usize;
            let capacity = expected + 64;
            let counter_offset = capacity.next_multiple_of(8);
            let stats_offset = counter_offset + 8;
            let pipeline_offset = stats_offset + 16;
            let readback_size = pipeline_offset + 88;
            let initial = self.initialize_output(&vec![0xcd; capacity])?;
            let zeros = self.initialize_output(&[0; 8])?;
            let output = self.buffer(
                capacity as u64,
                D3D12_HEAP_TYPE_DEFAULT,
                D3D12_RESOURCE_STATE_COPY_DEST,
            )?;
            let counter =
                self.buffer(8, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COPY_DEST)?;
            let readback = self.buffer(
                readback_size as u64,
                D3D12_HEAP_TYPE_READBACK,
                D3D12_RESOURCE_STATE_COPY_DEST,
            )?;
            self.command
                .CopyBufferRegion(&output, 0, &initial, 0, capacity as u64);
            self.command.CopyBufferRegion(&counter, 0, &zeros, 0, 8);
            if counter_offset > capacity {
                self.command.CopyBufferRegion(
                    &readback,
                    capacity as u64,
                    &zeros,
                    0,
                    (counter_offset - capacity) as u64,
                );
            }

            self.barrier(
                &output,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_STREAM_OUT,
            );
            self.barrier(
                &counter,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_STREAM_OUT,
            );
            let so_query = self.query(D3D12_QUERY_HEAP_TYPE_SO_STATISTICS)?;
            let pipeline_query = self.query(D3D12_QUERY_HEAP_TYPE_PIPELINE_STATISTICS)?;
            self.command.SetPipelineState(pipeline);
            self.command.SOSetTargets(
                0,
                Some(&[D3D12_STREAM_OUTPUT_BUFFER_VIEW {
                    BufferLocation: output.GetGPUVirtualAddress(),
                    SizeInBytes: capacity as u64,
                    BufferFilledSizeLocation: counter.GetGPUVirtualAddress(),
                }]),
            );
            self.command
                .BeginQuery(&so_query, D3D12_QUERY_TYPE_SO_STATISTICS_STREAM0, 0);
            self.command
                .BeginQuery(&pipeline_query, D3D12_QUERY_TYPE_PIPELINE_STATISTICS, 0);
            self.command.DrawIndexedInstanced(INDICES, 1, 0, 0, 0);
            self.command
                .EndQuery(&pipeline_query, D3D12_QUERY_TYPE_PIPELINE_STATISTICS, 0);
            self.command
                .EndQuery(&so_query, D3D12_QUERY_TYPE_SO_STATISTICS_STREAM0, 0);
            self.command.SOSetTargets(0, None);
            self.barrier(
                &output,
                D3D12_RESOURCE_STATE_STREAM_OUT,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            );
            self.barrier(
                &counter,
                D3D12_RESOURCE_STATE_STREAM_OUT,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            );
            self.command
                .CopyBufferRegion(&readback, 0, &output, 0, capacity as u64);
            self.command
                .CopyBufferRegion(&readback, counter_offset as u64, &counter, 0, 8);
            self.command.ResolveQueryData(
                &so_query,
                D3D12_QUERY_TYPE_SO_STATISTICS_STREAM0,
                0,
                1,
                &readback,
                stats_offset as u64,
            );
            self.command.ResolveQueryData(
                &pipeline_query,
                D3D12_QUERY_TYPE_PIPELINE_STATISTICS,
                0,
                1,
                &readback,
                pipeline_offset as u64,
            );
            Ok(SoJob {
                readback,
                expected,
                capacity,
                counter_offset,
                stats_offset,
                pipeline_offset,
                readback_size,
                _so_query: so_query,
                _pipeline_query: pipeline_query,
            })
        }
    }
    unsafe fn finish(&self, output: &Path) -> Result<()> {
        unsafe {
            self.command.Close()?;
            let list: ID3D12CommandList = self.command.cast()?;
            let fence: ID3D12Fence = self.device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
            let event = CreateEventW(None, false, false, None)?;
            if let Err(error) = fence.SetEventOnCompletion(1, event) {
                CloseHandle(event)?;
                return Err(error.into());
            }
            self.queue.ExecuteCommandLists(&[Some(list)]);
            let signaled = self.queue.Signal(&fence, 1);
            let wait = if signaled.is_ok() {
                WaitForSingleObject(event, 30_000)
            } else {
                WAIT_FAILED
            };
            if signaled.is_err() || wait != WAIT_OBJECT_0 {
                let _ = crate::write_receipt(
                    &output.join("native-fence-failure.json"),
                    &serde_json::json!({"signal_error":signaled.err().map(|e|e.to_string()),"wait":wait.0,"exit_without_inflight_destructors":true}),
                );
                eprintln!(
                    "Terrain45 native fence failed; terminate without freeing in-flight allocations"
                );
                std::process::exit(1);
            }
            CloseHandle(event)?;
            self.device.GetDeviceRemovedReason()?;
            Ok(())
        }
    }
}
struct SoJob {
    readback: ID3D12Resource,
    expected: usize,
    capacity: usize,
    counter_offset: usize,
    stats_offset: usize,
    pipeline_offset: usize,
    readback_size: usize,
    _so_query: ID3D12QueryHeap,
    _pipeline_query: ID3D12QueryHeap,
}
impl SoJob {
    fn read(&self, bytes: Vec<u8>) -> Result<(Vec<u8>, serde_json::Value)> {
        let read64 = |at| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        need(
            read64(self.counter_offset) == self.expected as u64,
            "Exact observed SO filled8B size",
        )?;
        need(
            bytes[self.expected..self.capacity]
                .iter()
                .all(|b| *b == 0xcd),
            "SO trailing sentinel changed",
        )?;
        need(
            read64(self.stats_offset) == PATCHES && read64(self.stats_offset + 8) == PATCHES,
            "Full1849 meaningful tessellated primitives",
        )?;
        let names = [
            "IA_vertices",
            "IA_primitives",
            "VS_invocations",
            "GS_invocations",
            "GS_primitives",
            "clip_invocations",
            "clip_primitives",
            "PS_invocations",
            "HS_invocations",
            "DS_invocations",
            "CS_invocations",
        ];
        let counts: serde_json::Map<_, _> = names
            .into_iter()
            .enumerate()
            .map(|(i, n)| {
                (
                    n.into(),
                    serde_json::json!(read64(self.pipeline_offset + i * 8)),
                )
            })
            .collect();
        let result = bytes[..self.expected].to_vec();
        Ok((
            result.clone(),
            serde_json::json!({"written_bytes":self.expected,"sha256":hash(&result),"counter_accessible_bytes":8,"sentinel_bytes":64,"sentinel_unchanged":true,"SO_primitives":PATCHES,"pipeline_statistics":counts}),
        ))
    }
}
unsafe fn raw(buffer: &wgpu::Buffer) -> Result<ID3D12Resource> {
    unsafe {
        Ok(buffer
            .as_hal::<wgpu::hal::api::Dx12>()
            .ok_or("DX12 shared buffer required")?
            .raw_resource()
            .clone())
    }
}
unsafe fn pipeline(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    f: &Fixture,
    ds: &[u8],
    signatures: &[(String, u32, u8)],
    stride: u32,
) -> Result<ID3D12PipelineState> {
    unsafe {
        let names: Vec<_> = signatures
            .iter()
            .map(|(s, _, _)| CString::new(s.as_str()))
            .collect::<std::result::Result<_, _>>()?;
        let so: Vec<_> = signatures
            .iter()
            .enumerate()
            .map(|(i, (_, index, count))| D3D12_SO_DECLARATION_ENTRY {
                Stream: 0,
                SemanticName: PCSTR(names[i].as_ptr().cast()),
                SemanticIndex: *index,
                StartComponent: 0,
                ComponentCount: *count,
                OutputSlot: 0,
            })
            .collect();
        let input: Vec<_> = [
            (0, DXGI_FORMAT_R32G32B32A32_FLOAT, 0),
            (1, DXGI_FORMAT_R32G32B32_FLOAT, 16),
            (2, DXGI_FORMAT_R32G32B32A32_FLOAT, 0),
            (3, DXGI_FORMAT_R32G32_FLOAT, 16),
        ]
        .into_iter()
        .map(|(i, format, offset)| D3D12_INPUT_ELEMENT_DESC {
            SemanticName: windows::core::s!("ATTR"),
            SemanticIndex: i,
            Format: format,
            InputSlot: 0,
            AlignedByteOffset: offset,
            InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA,
            InstanceDataStepRate: 0,
        })
        .collect();
        let bytecode = |b: &[u8]| D3D12_SHADER_BYTECODE {
            pShaderBytecode: b.as_ptr().cast(),
            BytecodeLength: b.len(),
        };
        let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC::default();
        desc.pRootSignature = ManuallyDrop::new(Some(root.clone()));
        desc.VS = bytecode(&f.originals["vs"]);
        desc.HS = bytecode(&f.originals["hs"]);
        desc.DS = bytecode(ds);
        desc.InputLayout = D3D12_INPUT_LAYOUT_DESC {
            pInputElementDescs: input.as_ptr(),
            NumElements: 4,
        };
        desc.StreamOutput = D3D12_STREAM_OUTPUT_DESC {
            pSODeclaration: so.as_ptr(),
            NumEntries: so.len() as u32,
            pBufferStrides: &stride,
            NumStrides: 1,
            RasterizedStream: D3D12_SO_NO_RASTERIZED_STREAM,
        };
        desc.PrimitiveTopologyType = D3D12_PRIMITIVE_TOPOLOGY_TYPE_PATCH;
        desc.SampleDesc.Count = 1;
        desc.SampleMask = u32::MAX;
        desc.RasterizerState.FillMode = D3D12_FILL_MODE_SOLID;
        desc.RasterizerState.CullMode = D3D12_CULL_MODE_NONE;
        desc.RasterizerState.DepthClipEnable = true.into();
        desc.DepthStencilState.DepthWriteMask = D3D12_DEPTH_WRITE_MASK_ZERO;
        desc.DepthStencilState.DepthFunc = D3D12_COMPARISON_FUNC_ALWAYS;
        let result = device.CreateGraphicsPipelineState(&desc);
        ManuallyDrop::drop(&mut desc.pRootSignature);
        Ok(result?)
    }
}
unsafe fn capture_inner(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    inputs: &Inputs,
    f: &Fixture,
    probe: &[u8],
    output: &Path,
) -> Result<Captured> {
    unsafe {
        let device = device
            .as_hal::<wgpu::hal::api::Dx12>()
            .ok_or("DX12 shared device")?
            .raw_device()
            .clone();
        let queue = queue
            .as_hal::<wgpu::hal::api::Dx12>()
            .ok_or("DX12 same queue")?
            .as_raw()
            .clone();
        let info = device.cast::<ID3D12InfoQueue>()?;
        let allocator: ID3D12CommandAllocator =
            device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
        let command: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
        let mut native = Native {
            device: device.clone(),
            queue: queue.clone(),
            command,
            _allocator: allocator,
            resources: vec![],
            allocated: 0,
        };
        let vb = raw(&inputs.vertices)?;
        let ib = raw(&inputs.indices)?;
        let cb: Vec<_> = inputs
            .constants
            .iter()
            .map(|b| raw(b))
            .collect::<Result<_>>()?;
        let roots: Vec<_> = [0, 3]
            .into_iter()
            .map(|r| D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_CBV,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Descriptor: D3D12_ROOT_DESCRIPTOR {
                        ShaderRegister: r,
                        RegisterSpace: 0,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_VERTEX,
            })
            .collect();
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: 2,
            pParameters: roots.as_ptr(),
            Flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT
                | D3D12_ROOT_SIGNATURE_FLAG_ALLOW_STREAM_OUTPUT,
            ..Default::default()
        };
        let mut bytes = None;
        let mut errors = None;
        D3D12SerializeRootSignature(
            &desc,
            D3D_ROOT_SIGNATURE_VERSION_1,
            &mut bytes,
            Some(&mut errors),
        )?;
        let bytes = bytes.ok_or("Root serialized bytes")?;
        let root: ID3D12RootSignature = device.CreateRootSignature(
            0,
            std::slice::from_raw_parts(bytes.GetBufferPointer().cast(), bytes.GetBufferSize()),
        )?;
        let probe_pso = pipeline(
            &device,
            &root,
            f,
            probe,
            &[("DOMAIN_BITS".into(), 0, 4)],
            16,
        )?;
        let signatures: Vec<_> = f
            .output_signature
            .iter()
            .map(|s| {
                (
                    s.semantic.clone(),
                    s.semantic_index,
                    s.mask.count_ones() as u8,
                )
            })
            .collect();
        need(
            signatures.len() == 6 && signatures.iter().map(|x| x.2 as u32).sum::<u32>() == 21,
            "Original DS exact6 signatures/21components",
        )?;
        let original_pso = pipeline(&device, &root, f, &f.originals["ds"], &signatures, 84)?;
        native.command.SetGraphicsRootSignature(&root);
        native
            .command
            .SetGraphicsRootConstantBufferView(0, cb[0].GetGPUVirtualAddress());
        native
            .command
            .SetGraphicsRootConstantBufferView(1, cb[3].GetGPUVirtualAddress());
        native.command.IASetVertexBuffers(
            0,
            Some(&[D3D12_VERTEX_BUFFER_VIEW {
                BufferLocation: vb.GetGPUVirtualAddress(),
                SizeInBytes: 151900,
                StrideInBytes: 28,
            }]),
        );
        native
            .command
            .IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
                BufferLocation: ib.GetGPUVirtualAddress(),
                SizeInBytes: 22188,
                Format: DXGI_FORMAT_R32_UINT,
            }));
        native
            .command
            .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_3_CONTROL_POINT_PATCHLIST);
        let domain_job = native.record_so(&probe_pso, 16)?;
        let original_job = native.record_so(&original_pso, 84)?;
        native.finish(output)?;
        let domain_bytes = native.map(&domain_job.readback, domain_job.readback_size)?;
        let original_bytes = native.map(&original_job.readback, original_job.readback_size)?;
        // Persist both complete raw captures, counters and queries before any
        // schema/numeric gate can fail. No failed evidence is reconstructed.
        std::fs::write(
            output.join("domain-probe-complete-readback.bin"),
            &domain_bytes,
        )?;
        std::fs::write(
            output.join("original-ds-complete-readback.bin"),
            &original_bytes,
        )?;
        let (domain_so, domain_stats) = domain_job.read(domain_bytes)?;
        let (original_ds, original_stats) = original_job.read(original_bytes)?;
        std::fs::write(output.join("observed-domain-patchid.u32x4"), &domain_so)?;
        std::fs::write(output.join("original-ds21.f32bits"), &original_ds)?;
        let domains = crate::terrain::observed_domains(&domain_so, PATCHES as u32)?;
        std::fs::write(output.join("observed-domain.xyzbits"), &domains)?;
        let mut diagnostics = vec![];
        let mut errors = 0;
        for i in 0..info.GetNumStoredMessages() {
            let mut size = 0;
            info.GetMessage(i, None, &mut size)?;
            let mut data = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
            let ptr = data.as_mut_ptr().cast::<D3D12_MESSAGE>();
            info.GetMessage(i, Some(ptr), &mut size)?;
            let m = &*ptr;
            if m.Severity.0 <= D3D12_MESSAGE_SEVERITY_ERROR.0 {
                errors += 1;
            }
            diagnostics.push(serde_json::json!({"severity":m.Severity.0,"id":m.ID.0,"message":String::from_utf8_lossy(std::slice::from_raw_parts(m.pDescription,m.DescriptionByteLength)).trim_end_matches('\0')}));
        }
        let mut shared = vec![];
        for (name, r) in [("raw28", &vb), ("wholeIB", &ib)] {
            shared.push(serde_json::json!({"name":name,"same_resource":true,"wgpu_COM_identity":r.as_raw()as usize,"native_COM_identity":r.as_raw()as usize,"GPU_address":r.GetGPUVirtualAddress(),"consumed_in_prefix":true}));
        }
        for (i, r) in cb.iter().enumerate() {
            shared.push(serde_json::json!({"name":format!("sourceCB{i}"),"source_bank_offset":i*1536,"view_bytes":1536,"same_resource":true,"wgpu_COM_identity":r.as_raw()as usize,"native_COM_identity":r.as_raw()as usize,"GPU_address":r.GetGPUVirtualAddress(),"consumed_in_prefix":i==0||i==3}));
        }
        let luid = device.GetAdapterLuid();
        let receipt = serde_json::json!({"scope":"Observed actual same-device domain and originalVS/HS/DS tessellation output; no PS/raster claim","same_device":true,"same_queue":true,"same_physical_inputs":true,"device_COM_identity":device.as_raw()as usize,"queue_COM_identity":queue.as_raw()as usize,"adapter_LUID":[luid.HighPart,luid.LowPart],"native_original_input_uploads":0,"private_output_initialization_uploads":true,"shared_inputs":shared,"input_states":"Public wgpu transition_resources established read-only combined VB/INDEX|STORAGE states; native input states untouched","explicit_fence_completed":true,"native_committed_output_bytes":native.allocated,"observational_probe":domain_stats,"original_DS":original_stats,"native_domain_scope":"This actual device/fixture/configuration only; originalDS untouched, historicalNative08cycle neverused","errors":errors,"diagnostics":diagnostics});
        crate::write_receipt(&output.join("native-prefix-receipt.json"), &receipt)?;
        need(errors == 0, "D3D12 prefix validation error")?;
        Ok(Captured {
            domains,
            original_ds,
            receipt,
        })
    }
}

/// Failure diagnostics are saved even if a PSO or SO validation fails before the
/// successful receipt is formed. The original raw observations are never deleted.
pub fn capture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    inputs: &Inputs,
    f: &Fixture,
    probe: &[u8],
    output: &Path,
) -> Result<Captured> {
    let result = unsafe { capture_inner(device, queue, inputs, f, probe, output) };
    if let Err(error) = &result {
        unsafe {
            let mut messages = vec![];
            if let Some(raw) = device.as_hal::<wgpu::hal::api::Dx12>() {
                if let Ok(info) = raw.raw_device().cast::<ID3D12InfoQueue>() {
                    for i in 0..info.GetNumStoredMessages() {
                        let mut size = 0;
                        if info.GetMessage(i, None, &mut size).is_err() {
                            continue;
                        }
                        let mut words = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
                        let ptr = words.as_mut_ptr().cast::<D3D12_MESSAGE>();
                        if info.GetMessage(i, Some(ptr), &mut size).is_ok() {
                            let m = &*ptr;
                            messages.push(serde_json::json!({"severity":m.Severity.0,"id":m.ID.0,"message":String::from_utf8_lossy(std::slice::from_raw_parts(m.pDescription,m.DescriptionByteLength)).trim_end_matches('\0')}));
                        }
                    }
                }
            }
            crate::write_receipt(
                &output.join("native-prefix-failure-debug.json"),
                &serde_json::json!({"error":error.to_string(),"messages":messages,"raw_evidence_preserved":true}),
            )?;
        }
    }
    result
}

/// Compare actual live D3D12 resource identities and address ranges. Wgpu handles
/// alone are not used as proof that a writable output is disjoint from inputs.
pub fn validate_output_nonalias(
    output: &wgpu::Buffer,
    reads: &[&wgpu::Buffer],
) -> Result<serde_json::Value> {
    unsafe {
        let output = raw(output)?;
        let begin = output.GetGPUVirtualAddress();
        let end = begin
            .checked_add(output.GetDesc().Width)
            .ok_or("Output GPU address overflow")?;
        need(begin != 0 && end > begin, "Actual output GPU range")?;
        let mut rows = vec![];
        for source in reads {
            let source = raw(source)?;
            let first = source.GetGPUVirtualAddress();
            let last = first
                .checked_add(source.GetDesc().Width)
                .ok_or("Input GPU address overflow")?;
            need(
                source.as_raw() != output.as_raw() && (end <= first || last <= begin),
                "Writable compute output aliases actual input resource/range",
            )?;
            rows.push(serde_json::json!({"COM_identity":source.as_raw()as usize,"GPU_range":[first,last],"disjoint":true}));
        }
        Ok(
            serde_json::json!({"output_COM_identity":output.as_raw()as usize,"output_GPU_range":[begin,end],"all_actual_inputs_disjoint":true,"read_resources":rows}),
        )
    }
}
