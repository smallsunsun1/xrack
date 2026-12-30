//! Private storage producers on a second DX12 compute queue. A fence
//! publishes each producer to its own earliest graph consumer. All copies
//! and draws happen on the wgpu queue, after an explicit GPU wait.
use std::{
    mem::ManuallyDrop,
    sync::{Arc, Mutex, mpsc},
};
use wgpu::hal::api::Dx12;
use windows::{
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::*},
    core::Interface,
};
mod clock;
mod compiler;

fn error(e: windows::core::Error) -> String {
    format!("DX12 compute queue: {e}")
}
#[derive(Clone)]
pub(super) struct Lane {
    graphics: ID3D12CommandQueue,
    queue: ID3D12CommandQueue,
    device: ID3D12Device,
    // Drop the native queues and device before releasing wgpu's backend library.
    // A lane can be the last surviving handle after RenderDevice is gone.
    owner: wgpu::Device,
}
impl Lane {
    pub fn open(d: &wgpu::Device) -> Option<Self> {
        if d.adapter_info().backend != wgpu::Backend::Dx12 {
            return None;
        }
        // SAFETY: the device owns both queues. Native submissions below
        // touch only buffers exclusively lent to this lane.
        let hal = unsafe { d.as_hal::<Dx12>() }?;
        let device = hal.raw_device().clone();
        let graphics = hal.raw_queue().clone();
        let desc = D3D12_COMMAND_QUEUE_DESC {
            Type: D3D12_COMMAND_LIST_TYPE_COMPUTE,
            ..Default::default()
        };
        let queue = unsafe { device.CreateCommandQueue(&desc) }.ok()?;
        Some(Self {
            device,
            graphics,
            queue,
            owner: d.clone(),
        })
    }
}

fn transition(
    list: &ID3D12GraphicsCommandList,
    resource: &ID3D12Resource,
    from: D3D12_RESOURCE_STATES,
    to: D3D12_RESOURCE_STATES,
) {
    let mut b = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: ManuallyDrop::new(Some(resource.clone())),
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: from,
                StateAfter: to,
            }),
        },
    };
    // SAFETY: single private buffer. The union contains a temporary clone.
    unsafe {
        list.ResourceBarrier(std::slice::from_ref(&b));
        let t = &mut *b.Anonymous.Transition;
        ManuallyDrop::drop(&mut t.pResource);
    }
}

pub(super) struct Flight {
    buffer: wgpu::Buffer,
    _inputs: Arc<[wgpu::Buffer]>,
    commands: ID3D12CommandList,
    fence: ID3D12Fence,
    value: u64,
    stamps: Option<clock::Timestamps>,
    _allocator: ID3D12CommandAllocator,
    _pipeline: ID3D12PipelineState,
    _root: ID3D12RootSignature,
    _descriptors: [ID3D12DescriptorHeap; 2],
    // The command list, fence and descriptor heaps also require a live backend.
    lane: Lane,
}
impl Drop for Flight {
    fn drop(&mut self) {
        // SAFETY: normal recycling occurs after queue retirement. A caller
        // discarding an unjoined producer must keep all handles alive.
        if self.value != 0 && unsafe { self.fence.GetCompletedValue() } < self.value {
            let _ = unsafe {
                self.fence
                    .SetEventOnCompletion(self.value, Default::default())
            };
        }
    }
}

impl Flight {
    fn prepare(
        lane: Lane,
        buffer: wgpu::Buffer,
        wgsl: &str,
        grid: [u32; 3],
        timed: bool,
        seeded: bool,
        inputs: Arc<[wgpu::Buffer]>,
    ) -> Result<Self, String> {
        let n = inputs.len() as u32;
        let (root, pipeline) = compiler::build(&lane.device, wgsl, n)?;
        let device = &lane.device;
        // SAFETY: only a freshly allocated storage buffer can reach here.
        // Descriptor heaps and all referenced objects survive until the
        // fence wait and the consuming submission have both completed.
        let raw = unsafe {
            buffer
                .as_hal::<Dx12>()
                .ok_or("missing native UAV")?
                .raw_resource()
                .clone()
        };
        // SAFETY: all inputs are private. The queue orders the preceding
        // writer or waits for the primary snapshot. Repeated descriptors
        // still require just one transition per underlying buffer.
        let reads = inputs
            .iter()
            .map(|b| {
                let resource = unsafe {
                    b.as_hal::<Dx12>()
                        .ok_or("missing native SRV")?
                        .raw_resource()
                        .clone()
                };
                let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_SRV {
                            FirstElement: 0,
                            NumElements: u32::try_from(b.size() / 4)
                                .map_err(|_| "oversized SRV")?,
                            StructureByteStride: 0,
                            Flags: D3D12_BUFFER_SRV_FLAG_RAW,
                        },
                    },
                };
                Ok::<_, String>((resource, view))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let descriptors = |flags| {
            unsafe {
                device.CreateDescriptorHeap::<ID3D12DescriptorHeap>(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: kind,
                    NumDescriptors: 1 + n,
                    Flags: flags,
                    NodeMask: 0,
                })
            }
            .map_err(error)
        };
        let host = descriptors(D3D12_DESCRIPTOR_HEAP_FLAG_NONE)?;
        let visible = descriptors(D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE)?;
        let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_UAV {
                    FirstElement: 0,
                    NumElements: u32::try_from(buffer.size() / 4).map_err(|_| "oversized UAV")?,
                    StructureByteStride: 0,
                    CounterOffsetInBytes: 0,
                    Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                },
            },
        };
        let cpu = unsafe { host.GetCPUDescriptorHandleForHeapStart() };
        let gpu = unsafe { visible.GetGPUDescriptorHandleForHeapStart() };
        let allocator: ID3D12CommandAllocator =
            unsafe { device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COMPUTE) }
                .map_err(error)?;
        let list: ID3D12GraphicsCommandList = unsafe {
            device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COMPUTE, &allocator, &pipeline)
        }
        .map_err(error)?;
        let stamps = if timed {
            clock::Timestamps::new(device)
        } else {
            None
        };
        let stamp = |i| {
            if let Some(s) = &stamps {
                s.stamp(&list, i);
            }
        };
        // SAFETY: full bounds are described by a RAW UAV. The fresh buffer
        // has decayed to COMMON after the graphics initialization. Preserve
        // the zero-fill semantics even for partial shader writes.
        unsafe {
            device.CreateUnorderedAccessView(&raw, None::<&ID3D12Resource>, Some(&view), cpu);
            let stride = device.GetDescriptorHandleIncrementSize(kind) as usize;
            for (i, (src, desc)) in reads.iter().enumerate() {
                let at = D3D12_CPU_DESCRIPTOR_HANDLE {
                    ptr: cpu.ptr + (i + 1) * stride,
                };
                device.CreateShaderResourceView(src, Some(desc), at);
            }
            device.CopyDescriptorsSimple(
                1 + n,
                visible.GetCPUDescriptorHandleForHeapStart(),
                cpu,
                kind,
            );
            list.SetDescriptorHeaps(&[Some(visible.clone())]);
            list.SetComputeRootSignature(&root);
            list.SetComputeRootDescriptorTable(0, gpu);
            stamp(0);
            transition(
                &list,
                &raw,
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            );
            for (i, (src, _)) in reads.iter().enumerate() {
                if inputs[..i].contains(&inputs[i]) {
                    continue;
                }
                transition(
                    &list,
                    src,
                    D3D12_RESOURCE_STATE_COMMON,
                    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                );
            }
            if !seeded {
                list.ClearUnorderedAccessViewUint(gpu, cpu, &raw, &[0; 4], &[]);
                // A null UAV barrier orders all UAV writes on this private list.
                list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                    Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                    ..Default::default()
                }]);
            }
            stamp(1);
            list.Dispatch(grid[0], grid[1], grid[2]);
            for (i, (src, _)) in reads.iter().enumerate() {
                if inputs[..i].contains(&inputs[i]) {
                    continue;
                }
                transition(
                    &list,
                    src,
                    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                    D3D12_RESOURCE_STATE_COMMON,
                );
            }
            transition(
                &list,
                &raw,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_COMMON,
            );
            stamp(2);
            list.Close().map_err(error)?;
        }
        let commands = list.cast().map_err(error)?;
        let fence = unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.map_err(error)?;
        Ok(Self {
            lane,
            buffer,
            _inputs: inputs,
            commands,
            fence,
            value: 0,
            stamps,
            _allocator: allocator,
            _pipeline: pipeline,
            _root: root,
            _descriptors: [host, visible],
        })
    }

    fn start(&mut self) -> Result<(), String> {
        self.start_batch(&[Some(self.commands.clone())])
    }
    fn start_batch(&mut self, commands: &[Option<ID3D12CommandList>]) -> Result<(), String> {
        let next = self.value.checked_add(1).ok_or("compute fence exhausted")?;
        // SAFETY: the slot is idle and exclusively owned here. The command
        // allocator is immutable and is never reset between submissions.
        unsafe {
            self.lane.queue.ExecuteCommandLists(commands);
            self.lane.queue.Signal(&self.fence, next).map_err(error)?;
        }
        self.value = next;
        Ok(())
    }
    pub fn launch(
        lane: Lane,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        buffer: wgpu::Buffer,
        wgsl: &str,
        grid: [u32; 3],
    ) -> Result<Self, String> {
        let mut job = Self::prepare(lane, buffer, wgsl, grid, false, false, Arc::from([]))?;
        let mut init = d.create_command_encoder(&Default::default());
        init.clear_buffer(&job.buffer, 0, None);
        q.submit([init.finish()]);
        // SAFETY: signal after the wgpu submission, then make the compute
        // queue wait for initialization without blocking the host.
        unsafe {
            job.lane.graphics.Signal(&job.fence, 1).map_err(error)?;
            job.lane.queue.Wait(&job.fence, 1).map_err(error)?;
        }
        job.value = 1;
        job.start()?;
        Ok(job)
    }
    fn wait(&self, q: &wgpu::Queue) -> Result<(), String> {
        let hal = unsafe { q.as_hal::<Dx12>() }.ok_or("missing DX12 queue")?;
        if hal.as_raw() != &self.lane.graphics {
            return Err("foreign DX12 queue".into());
        }
        hal.add_wait_fence(self.fence.clone(), self.value);
        Ok(())
    }
    pub fn join(self, q: &wgpu::Queue) -> Result<wgpu::Buffer, String> {
        let output = self.lane.owner.create_buffer(&wgpu::BufferDescriptor {
            label: Some("DX12 joined output"),
            size: self.buffer.size(),
            mapped_at_creation: false,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
        });
        let mut enc = self.lane.owner.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&self.buffer, 0, &output, 0, self.buffer.size());
        let cmd = enc.finish();
        self.wait(q)?;
        q.submit([cmd]);
        q.on_submitted_work_done(move || drop(self));
        Ok(output)
    }
}

pub(super) struct Slot {
    buffer: wgpu::Buffer,
    idle: Arc<Mutex<Option<Flight>>>,
    pub timed: bool,
}
impl Slot {
    pub fn new(
        lane: Lane,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        buffer: wgpu::Buffer,
        source: &str,
        grid: [u32; 3],
        timed: bool,
        seeded: bool,
        inputs: Arc<[wgpu::Buffer]>,
    ) -> Result<Self, String> {
        let job = Flight::prepare(lane, buffer.clone(), source, grid, timed, seeded, inputs)?;
        let timed = job.stamps.is_some();
        let idle = Arc::new(Mutex::new(None));
        let output = idle.clone();
        let mut init = d.create_command_encoder(&Default::default());
        init.clear_buffer(&buffer, 0, None);
        q.submit([init.finish()]);
        q.on_submitted_work_done(move || {
            if let Ok(mut slot) = output.lock() {
                *slot = Some(job);
            }
        });
        Ok(Self {
            buffer,
            idle,
            timed,
        })
    }
    pub fn available(&self) -> bool {
        self.idle.lock().is_ok_and(|slot| {
            slot.as_ref()
                .is_some_and(|job| unsafe { job.fence.GetCompletedValue() } >= job.value)
        })
    }
    pub fn read_group(&self, d: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> wgpu::BindGroup {
        d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("DX12 private read"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: self.buffer.as_entire_binding(),
            }],
        })
    }
    pub fn copy(&self, enc: &mut wgpu::CommandEncoder, out: &wgpu::Buffer) -> Result<(), String> {
        if !self.available() {
            return Err("DX12 producer busy".into());
        }
        enc.copy_buffer_to_buffer(&self.buffer, 0, out, 0, self.buffer.size());
        Ok(())
    }
    pub fn submit(
        slots: &mut [Self],
        q: &wgpu::Queue,
        prelude: Vec<wgpu::CommandBuffer>,
        first: wgpu::CommandBuffer,
        joins: Vec<super::overlap::Join>,
        stamp: Option<mpsc::SyncSender<Option<[u64; 3]>>>,
        graphics_first: bool,
    ) -> Result<wgpu::SubmissionIndex, String> {
        let mut batches = super::overlap::NativeBatch::claim(&joins, |i| slots[i].idle.clone())?;
        if !prelude.is_empty() {
            let leader = &mut batches
                .first_mut()
                .and_then(|group| group.first_mut())
                .ok_or("no compute batch")?
                .leader;
            let next = leader.value.checked_add(1).ok_or("DX12 fence exhausted")?;
            q.submit(prelude);
            // SAFETY: the single compute queue waits once for ALL primary
            // snapshots. Later lists share that queue's ordered prefix.
            unsafe {
                leader
                    .lane
                    .graphics
                    .Signal(&leader.fence, next)
                    .map_err(error)?;
                leader.lane.queue.Wait(&leader.fence, next).map_err(error)?;
            }
            leader.value = next;
        }
        let mut prefix = Some(first);
        if graphics_first {
            q.submit(prefix.take());
        }
        for batch in batches.iter_mut().flatten() {
            // The lists end with explicit transitions back to COMMON.
            // No implicit resource decay between command lists is assumed.
            let commands = batch
                .flights()
                .map(|flight| Some(flight.commands.clone()))
                .collect::<Vec<_>>();
            batch.leader.start_batch(&commands)?;
        }
        let mut end = prefix.map(|v| q.submit([v]));
        for (join, group) in joins.into_iter().zip(&batches) {
            for batch in group {
                batch.leader.wait(q)?;
            }
            end = Some(q.submit(join.buffers));
        }
        q.on_submitted_work_done(move || {
            if let Some(tx) = stamp {
                let result = batches.iter().flatten().flat_map(|b| b.flights()).try_fold(
                    [u64::MAX, u64::MAX, 0],
                    |[a, b, c], job| {
                        let [x, y, z] = job.stamps.as_ref()?.times(&job.lane)?;
                        Some([a.min(x), b.min(y), c.max(z)])
                    },
                );
                let _ = tx.try_send(result);
            }
            for batch in batches.into_iter().flatten() {
                batch.release();
            }
        });
        end.ok_or_else(|| "missing consuming submission".into())
    }
}
