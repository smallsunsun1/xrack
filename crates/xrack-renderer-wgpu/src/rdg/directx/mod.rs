//! Private storage producers on a second DX12 compute queue. A fence
//! publishes each producer to its own earliest graph consumer. All copies
//! and draws happen on the wgpu queue, after an explicit GPU wait.
use super::{
    Access,
    compute::ComputeCode,
    managed::native::{NativeGrid, View},
};
use std::{
    mem::ManuallyDrop,
    sync::{Arc, Mutex},
};
use wgpu::hal::api::Dx12;
use windows::{
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::*},
    core::Interface,
};
mod bind;
mod clock;
mod compiler;
mod dxc;

fn error(e: windows::core::Error) -> String {
    format!("DX12 compute queue: {e}")
}
#[derive(Clone)]
pub(super) struct Lane {
    graphics: ID3D12CommandQueue,
    queue: ID3D12CommandQueue,
    device: ID3D12Device,
    dispatch: Arc<std::sync::OnceLock<Result<ID3D12CommandSignature, String>>>,
    cache: super::native_cache::Pipelines<str, (ID3D12RootSignature, ID3D12PipelineState)>,
    samplers: super::native_cache::Samplers<bind::Samplers>,
    // Drop the native queues and device before releasing wgpu's backend library.
    // A lane can be the last surviving handle after RenderDevice is gone.
    owner: wgpu::Device,
}
impl Lane {
    fn signature(&self) -> Result<&ID3D12CommandSignature, String> {
        self.dispatch
            .get_or_init(|| {
                let arg = D3D12_INDIRECT_ARGUMENT_DESC {
                    Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH,
                    ..Default::default()
                };
                let desc = D3D12_COMMAND_SIGNATURE_DESC {
                    ByteStride: 12,
                    NumArgumentDescs: 1,
                    pArgumentDescs: &arg,
                    NodeMask: 0,
                };
                let mut signature = None;
                // SAFETY: DISPATCH alone has no root arguments. The device
                // copies the description and remains owned by the lane.
                unsafe {
                    self.device.CreateCommandSignature(
                        &desc,
                        None::<&ID3D12RootSignature>,
                        &mut signature,
                    )
                }
                .map_err(error)?;
                signature.ok_or_else(|| "missing indirect command signature".into())
            })
            .as_ref()
            .map_err(Clone::clone)
    }
    pub fn open(d: &wgpu::Device) -> Option<Self> {
        if d.adapter_info().backend != wgpu::Backend::Dx12 {
            return None;
        }
        // SAFETY: the device owns both queues. Native submissions below
        // touch only resources exclusively lent to this lane.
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
            dispatch: Default::default(),
            cache: Default::default(),
            samplers: Default::default(),
        })
    }
}

fn transition(
    list: &ID3D12GraphicsCommandList,
    resource: &ID3D12Resource,
    from: D3D12_RESOURCE_STATES,
    to: D3D12_RESOURCE_STATES,
    flags: D3D12_RESOURCE_BARRIER_FLAGS,
) {
    if from == to {
        // A same-layout UAV write still orders the following write.
        unsafe {
            list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                ..Default::default()
            }]);
        }
        return;
    }
    let mut b = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: flags,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: ManuallyDrop::new(Some(resource.clone())),
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: from,
                StateAfter: to,
            }),
        },
    };
    // SAFETY: single private resource. The union contains a temporary clone.
    unsafe {
        list.ResourceBarrier(std::slice::from_ref(&b));
        let t = &mut *b.Anonymous.Transition;
        ManuallyDrop::drop(&mut t.pResource);
    }
}

pub(super) struct Flight {
    views: Vec<View>,
    _grid: NativeGrid,
    commands: ID3D12CommandList,
    fence: ID3D12Fence,
    value: u64,
    stamps: Option<clock::Timestamps>,
    _allocator: ID3D12CommandAllocator,
    _pipeline: ID3D12PipelineState,
    _root: ID3D12RootSignature,
    _descriptors: bind::Table,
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
        views: Vec<View>,
        code: &ComputeCode,
        grid: NativeGrid,
        timed: bool,
    ) -> Result<Self, String> {
        let layout = compiler::Layout::inspect(&views)?;
        let key = code.key.as_str();
        let (root, pipeline) = lane.cache.acquire(key, views.len() as u32, || {
            compiler::build(&lane.device, code, layout)
        })?;
        let device = &lane.device;
        let table = bind::Table::create(&lane, &views, layout)?;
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
        // SAFETY: all resources are private, have matching descriptors and
        // return to their handoff states before the fence is signaled.
        unsafe {
            stamp(0);
            table.begin(&list, &root);
            stamp(1);
            match &grid {
                NativeGrid::Direct(n) => list.Dispatch(n[0], n[1], n[2]),
                NativeGrid::Indirect(args) => {
                    let data = args
                        .as_hal::<Dx12>()
                        .ok_or("missing DX12 indirect arguments")?
                        .raw_resource()
                        .clone();
                    transition(
                        &list,
                        &data,
                        D3D12_RESOURCE_STATE_COMMON,
                        D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT,
                        D3D12_RESOURCE_BARRIER_FLAG_NONE,
                    );
                    list.ExecuteIndirect(
                        lane.signature()?,
                        1,
                        &data,
                        0,
                        None::<&ID3D12Resource>,
                        0,
                    );
                    transition(
                        &list,
                        &data,
                        D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT,
                        D3D12_RESOURCE_STATE_COMMON,
                        D3D12_RESOURCE_BARRIER_FLAG_NONE,
                    );
                }
            }
            table.end(&list);
            stamp(2);
            list.Close().map_err(error)?;
        }
        let commands = list.cast().map_err(error)?;
        let fence = unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.map_err(error)?;
        Ok(Self {
            lane,
            views,
            _grid: grid,
            commands,
            fence,
            value: 0,
            stamps,
            _allocator: allocator,
            _pipeline: pipeline,
            _root: root,
            _descriptors: table,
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
        code: &ComputeCode,
        grid: [u32; 3],
    ) -> Result<Self, String> {
        let mut job = Self::prepare(
            lane,
            vec![View::Buffer(buffer, Access::StorageWrite)],
            code,
            NativeGrid::Direct(grid),
            false,
        )?;
        let mut init = d.create_command_encoder(&Default::default());
        init.clear_buffer(job.output()?, 0, None);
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
    pub(super) fn output(&self) -> Result<&wgpu::Buffer, String> {
        View::output_buffer(&self.views)
    }
    pub fn join(self, q: &wgpu::Queue) -> Result<wgpu::Buffer, String> {
        let output = self.output()?.clone();
        let cmd = super::compute::publish(&self.lane.owner, &output);
        self.wait(q)?;
        q.submit([cmd]);
        q.on_submitted_work_done(move || drop(self));
        Ok(output)
    }
}

pub(super) struct Slot {
    idle: Arc<Mutex<Option<Flight>>>,
    pub timed: bool,
}
impl Slot {
    pub fn new(
        lane: Lane,
        d: &wgpu::Device,
        views: Vec<View>,
        code: &ComputeCode,
        grid: NativeGrid,
        timed: bool,
    ) -> Result<Self, String> {
        let timed = timed && d.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        let job = Flight::prepare(lane, views, code, grid, timed)?;
        let timed = job.stamps.is_some();
        let idle = Arc::new(Mutex::new(Some(job)));
        Ok(Self { idle, timed })
    }
    pub fn available(&self) -> bool {
        self.idle.lock().is_ok_and(|slot| {
            slot.as_ref()
                .is_some_and(|job| unsafe { job.fence.GetCompletedValue() } >= job.value)
        })
    }
    pub fn submit(
        slots: &mut [Self],
        q: &wgpu::Queue,
        prelude: Vec<super::heap::Commands>,
        first: super::heap::Commands,
        joins: Vec<super::overlap::Join>,
        stamp: Option<super::overlap::Reporter>,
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
            super::heap::Commands::submit_many(q, prelude)?;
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
            super::heap::Commands::submit_many(q, prefix.take())?;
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
        let mut end = prefix.map(|cmd| cmd.submit(q)).transpose()?;
        for (join, group) in joins.into_iter().zip(&batches) {
            for batch in group {
                batch.leader.wait(q)?;
            }
            end = Some(super::heap::Commands::submit_many(q, join.buffers)?);
        }
        q.on_submitted_work_done(move || {
            if let Some(tx) = stamp {
                tx.finish(
                    batches
                        .iter()
                        .flatten()
                        .flat_map(|b| b.flights())
                        .map(|job| job.stamps.as_ref()?.times(&job.lane)),
                );
            }
            for batch in batches.into_iter().flatten() {
                batch.release();
            }
        });
        end.ok_or_else(|| "missing consuming submission".into())
    }
}
