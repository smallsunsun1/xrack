//! Explicit Vulkan queue for independent, one-output compute producers.
//! This path never extracts wgpu command buffers or uses wgpu's VkQueue.
//! The two queues are in one family. A binary semaphore gates the copy back
//! to a normal wgpu buffer. Other devices use an ordinary wgpu compute pass.
use ash::vk;
use std::sync::{Arc, Mutex};
use wgpu::hal::api::Vulkan;

#[derive(Clone)]
pub(crate) struct Lane {
    queue: Arc<Mutex<vk::Queue>>,
    family: u32,
    raw: ash::Device,
    pub(super) clock: bool,
}
pub(crate) fn open(
    adapter: &wgpu::Adapter,
    desc: &wgpu::DeviceDescriptor<'_>,
    independent: bool,
    extensions: &[&'static std::ffi::CStr],
) -> Option<(wgpu::Device, wgpu::Queue, Option<Lane>)> {
    if adapter.get_info().backend != wgpu::Backend::Vulkan {
        return None;
    }
    // SAFETY: preserve the HAL feature chain and first queue. Increase the
    // count only for a compute-capable family advertising a second queue.
    let (open, family, clock) = unsafe {
        let hal = adapter.as_hal::<Vulkan>()?;
        let available = hal
            .shared_instance()
            .raw_instance()
            .get_physical_device_queue_family_properties(hal.raw_physical_device());
        if extensions.is_empty()
            && (!independent
                || !available
                    .iter()
                    .any(|p| p.queue_count >= 2 && p.queue_flags.contains(vk::QueueFlags::COMPUTE)))
        {
            return None;
        }
        let mut family = None;
        let opened = hal
            .open_with_callback(
                desc.required_features,
                &desc.required_limits,
                &desc.memory_hints,
                Some(Box::new(|args| {
                    for &name in extensions {
                        if !args.extensions.contains(&name) {
                            args.extensions.push(name);
                        }
                    }
                    if independent
                        && let [q] = args.queue_create_infos.as_mut_slice()
                        && q.queue_count == 1
                        && let Some(properties) = available.get(q.queue_family_index as usize)
                        && properties.queue_count >= 2
                        && properties.queue_flags.contains(vk::QueueFlags::COMPUTE)
                    {
                        family = Some(q.queue_family_index);
                        *q = q.queue_priorities(&[1., 1.]);
                    }
                })),
            )
            .ok()?;
        let props = hal
            .shared_instance()
            .raw_instance()
            .get_physical_device_properties(hal.raw_physical_device());
        // Compare clocks only when both queues expose the full common
        // nanosecond counter and no scaling or wrap reconstruction is needed.
        let clock = family.is_some_and(|i| available[i as usize].timestamp_valid_bits == 64)
            && props.limits.timestamp_compute_and_graphics != 0
            && props.limits.timestamp_period == 1.0;
        (opened, family, clock)
    };
    // SAFETY: same adapter and descriptor as the HAL open above. Queue 1
    // exists only if the callback requested it and device creation succeeded.
    let (device, queue) = unsafe { adapter.create_device_from_hal::<Vulkan>(open, desc) }.ok()?;
    let Some(family) = family else {
        return Some((device, queue, None));
    };
    let raw = unsafe { device.as_hal::<Vulkan>()? }.raw_device().clone();
    let second = unsafe { raw.get_device_queue(family, 1) };
    Some((
        device,
        queue,
        Some(Lane {
            raw,
            clock,
            family,
            queue: Arc::new(Mutex::new(second)),
        }),
    ))
}

pub(super) struct Flight {
    lane: Lane,
    device: wgpu::Device,
    buffer: wgpu::Buffer,
    inputs: Arc<[wgpu::Buffer]>,
    command: vk::CommandBuffer,
    times: vk::QueryPool,
    pool: vk::CommandPool,
    module: vk::ShaderModule,
    pipeline: vk::Pipeline,
    layout: vk::PipelineLayout,
    descriptor_pool: vk::DescriptorPool,
    descriptor_layout: vk::DescriptorSetLayout,
    ready: vk::Semaphore,
    input: vk::Semaphore,
    fence: vk::Fence,
    submitted: bool,
}
impl Drop for Flight {
    fn drop(&mut self) {
        // SAFETY: each handle is exclusive to this dispatch. An abandoned
        // dispatch waits for its own fence. A joined flight is held until the
        // consuming queue has also retired. The owning device is still alive.
        unsafe {
            let d = &self.lane.raw;
            if self.submitted {
                let _ = d.wait_for_fences(&[self.fence], true, u64::MAX);
            }
            d.destroy_command_pool(self.pool, None);
            d.destroy_query_pool(self.times, None);
            d.destroy_pipeline(self.pipeline, None);
            d.destroy_shader_module(self.module, None);
            d.destroy_pipeline_layout(self.layout, None);
            d.destroy_descriptor_pool(self.descriptor_pool, None);
            d.destroy_descriptor_set_layout(self.descriptor_layout, None);
            d.destroy_semaphore(self.ready, None);
            d.destroy_semaphore(self.input, None);
            d.destroy_fence(self.fence, None);
        }
    }
}
fn error(e: vk::Result) -> String {
    format!("XRG Vulkan compute: {e:?}")
}
#[derive(Default, Clone, Copy)]
pub(super) struct Synchronization {
    pub preserve: bool,
    pub wait_for_graphics: bool,
    pub after_compute: bool,
}

impl Flight {
    pub(super) fn launch(
        lane: Lane,
        d: &wgpu::Device,
        buffer: wgpu::Buffer,
        words: &[u32],
        groups: [u32; 3],
    ) -> Result<Self, String> {
        let mut job = Self::prepare(
            lane,
            d,
            buffer,
            words,
            groups,
            false,
            Synchronization::default(),
            Arc::from([]),
        )?;
        job.start()?;
        Ok(job)
    }
    fn prepare(
        lane: Lane,
        d: &wgpu::Device,
        buffer: wgpu::Buffer,
        words: &[u32],
        groups: [u32; 3],
        timed: bool,
        sync: Synchronization,
        inputs: Arc<[wgpu::Buffer]>,
    ) -> Result<Self, String> {
        let raw = lane.raw.clone();
        let mut job = Self {
            lane,
            device: d.clone(),
            buffer,
            inputs,
            times: vk::QueryPool::null(),
            command: vk::CommandBuffer::null(),
            pool: vk::CommandPool::null(),
            module: vk::ShaderModule::null(),
            pipeline: vk::Pipeline::null(),
            layout: vk::PipelineLayout::null(),
            descriptor_pool: vk::DescriptorPool::null(),
            descriptor_layout: vk::DescriptorSetLayout::null(),
            ready: vk::Semaphore::null(),
            input: vk::Semaphore::null(),
            fence: vk::Fence::null(),
            submitted: false,
        };
        // SAFETY: all descriptors reference private storage kept alive by
        // Flight. Reads come from primary snapshots or earlier private jobs.
        // Only binding zero can be written by the validated entry. The
        // command pool belongs to the requested queue family.
        unsafe {
            let handle = job
                .buffer
                .as_hal::<Vulkan>()
                .ok_or("expected Vulkan storage")?
                .raw_handle();
            job.pool = raw
                .create_command_pool(
                    &vk::CommandPoolCreateInfo::default()
                        .queue_family_index(job.lane.family)
                        .flags(vk::CommandPoolCreateFlags::TRANSIENT),
                    None,
                )
                .map_err(error)?;
            let count = 1 + job.inputs.len() as u32;
            let bindings = (0..count)
                .map(|i| {
                    vk::DescriptorSetLayoutBinding::default()
                        .binding(i)
                        .descriptor_count(1)
                        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                        .stage_flags(vk::ShaderStageFlags::COMPUTE)
                })
                .collect::<Vec<_>>();
            job.descriptor_layout = raw
                .create_descriptor_set_layout(
                    &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                    None,
                )
                .map_err(error)?;
            let layouts = [job.descriptor_layout];
            job.layout = raw
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts),
                    None,
                )
                .map_err(error)?;
            let sizes = [vk::DescriptorPoolSize {
                ty: vk::DescriptorType::STORAGE_BUFFER,
                descriptor_count: count,
            }];
            job.descriptor_pool = raw
                .create_descriptor_pool(
                    &vk::DescriptorPoolCreateInfo::default()
                        .max_sets(1)
                        .pool_sizes(&sizes),
                    None,
                )
                .map_err(error)?;
            let sets = raw
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(job.descriptor_pool)
                        .set_layouts(&layouts),
                )
                .map_err(error)?;
            let mut info = Vec::with_capacity(count as usize);
            info.push(
                vk::DescriptorBufferInfo::default()
                    .buffer(handle)
                    .range(job.buffer.size()),
            );
            for input in job.inputs.iter() {
                let h = input
                    .as_hal::<Vulkan>()
                    .ok_or("expected a Vulkan storage input")?
                    .raw_handle();
                info.push(
                    vk::DescriptorBufferInfo::default()
                        .buffer(h)
                        .range(input.size()),
                );
            }
            let writes = info
                .iter()
                .enumerate()
                .map(|(i, b)| {
                    vk::WriteDescriptorSet::default()
                        .dst_set(sets[0])
                        .dst_binding(i as u32)
                        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                        .buffer_info(std::slice::from_ref(b))
                })
                .collect::<Vec<_>>();
            raw.update_descriptor_sets(&writes, &[]);
            job.module = raw
                .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(words), None)
                .map_err(error)?;
            let stage = vk::PipelineShaderStageCreateInfo::default()
                .module(job.module)
                .name(c"main")
                .stage(vk::ShaderStageFlags::COMPUTE);
            let desc = vk::ComputePipelineCreateInfo::default()
                .stage(stage)
                .layout(job.layout);
            job.pipeline =
                match raw.create_compute_pipelines(vk::PipelineCache::null(), &[desc], None) {
                    Ok(v) => v[0],
                    Err((partial, e)) => {
                        for p in partial {
                            raw.destroy_pipeline(p, None);
                        }
                        return Err(error(e));
                    }
                };
            let command = raw
                .allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default()
                        .command_pool(job.pool)
                        .level(vk::CommandBufferLevel::PRIMARY)
                        .command_buffer_count(1),
                )
                .map_err(error)?[0];
            job.command = command;
            raw.begin_command_buffer(command, &vk::CommandBufferBeginInfo::default())
                .map_err(error)?;
            if timed && job.lane.clock {
                job.times = raw
                    .create_query_pool(
                        &vk::QueryPoolCreateInfo::default()
                            .query_type(vk::QueryType::TIMESTAMP)
                            .query_count(3),
                        None,
                    )
                    .map_err(error)?;
                raw.cmd_reset_query_pool(command, job.times, 0, 3);
                raw.cmd_write_timestamp(command, vk::PipelineStageFlags::TOP_OF_PIPE, job.times, 0);
            }
            if sync.wait_for_graphics {
                job.input = raw
                    .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                    .map_err(error)?;
            }
            if sync.after_compute {
                // Synchronize previous dispatches on this same queue, including
                // WAW and read-before-overwrite edges. A fill is a transfer.
                let stages =
                    vk::PipelineStageFlags::COMPUTE_SHADER | vk::PipelineStageFlags::TRANSFER;
                let access = vk::AccessFlags::SHADER_WRITE
                    | vk::AccessFlags::SHADER_READ
                    | vk::AccessFlags::TRANSFER_WRITE;
                let memory = vk::MemoryBarrier::default()
                    .src_access_mask(access)
                    .dst_access_mask(access);
                raw.cmd_pipeline_barrier(
                    command,
                    stages,
                    stages,
                    vk::DependencyFlags::empty(),
                    &[memory],
                    &[],
                    &[],
                );
            }
            if !sync.preserve {
                raw.cmd_fill_buffer(command, handle, 0, job.buffer.size(), 0);
                let barrier = vk::MemoryBarrier::default()
                    .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                    .dst_access_mask(vk::AccessFlags::SHADER_WRITE | vk::AccessFlags::SHADER_READ);
                raw.cmd_pipeline_barrier(
                    command,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    vk::DependencyFlags::empty(),
                    &[barrier],
                    &[],
                    &[],
                );
            }
            raw.cmd_bind_pipeline(command, vk::PipelineBindPoint::COMPUTE, job.pipeline);
            raw.cmd_bind_descriptor_sets(
                command,
                vk::PipelineBindPoint::COMPUTE,
                job.layout,
                0,
                &sets,
                &[],
            );
            if job.times != vk::QueryPool::null() {
                raw.cmd_write_timestamp(
                    command,
                    vk::PipelineStageFlags::COMPUTE_SHADER,
                    job.times,
                    1,
                );
            }
            raw.cmd_dispatch(command, groups[0], groups[1], groups[2]);
            if job.times != vk::QueryPool::null() {
                raw.cmd_write_timestamp(
                    command,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    job.times,
                    2,
                );
            }
            raw.end_command_buffer(command).map_err(error)?;
            job.ready = raw
                .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                .map_err(error)?;
            job.fence = raw
                .create_fence(&vk::FenceCreateInfo::default(), None)
                .map_err(error)?;
        }
        Ok(job)
    }

    fn start(&mut self) -> Result<(), String> {
        self.start_batch(&[self.command])
    }
    fn start_batch(&mut self, commands: &[vk::CommandBuffer]) -> Result<(), String> {
        // SAFETY: a slot is returned only after the primary wait and copy
        // retire. The prior signal was consumed and the command is idle.
        unsafe {
            let raw = &self.lane.raw;
            raw.reset_fences(&[self.fence]).map_err(error)?;
            let signal = [self.ready];
            let submit = vk::SubmitInfo::default()
                .command_buffers(commands)
                .signal_semaphores(&signal);
            let inputs = [self.input];
            let stages = [vk::PipelineStageFlags::ALL_COMMANDS];
            let submit = if self.input != vk::Semaphore::null() {
                submit.wait_semaphores(&inputs).wait_dst_stage_mask(&stages)
            } else {
                submit
            };
            let q = self
                .lane
                .queue
                .lock()
                .map_err(|_| "compute lane poisoned")?;
            raw.queue_submit(*q, &[submit], self.fence).map_err(error)?;
            self.submitted = true;
        }
        Ok(())
    }
    pub(super) fn join(mut self, queue: &wgpu::Queue) -> Result<wgpu::Buffer, String> {
        let size = self.buffer.size();
        let output = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("XRG joined buffer"),
            size,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.buffer, 0, &output, 0, size);
        let command = encoder.finish();
        // SAFETY: guaranteed to be the primary queue of this device. Release
        // the HAL lock before submitting. The next submission waits for the
        // producer. If another submit wins, queue order still covers the copy.
        unsafe { queue.as_hal::<Vulkan>() }
            .ok_or("expected Vulkan queue")?
            .add_wait_semaphore(self.ready, None, vk::PipelineStageFlags::ALL_COMMANDS);
        queue.submit([command]);
        self.submitted = false;
        queue.on_submitted_work_done(move || drop(self));
        Ok(output)
    }
}

// A single reusable slot per graph bounds transient storage. If it is in
// flight the caller records the ordinary serial graph, without a fence wait.
pub(super) struct Slot {
    buffer: wgpu::Buffer,
    idle: Arc<Mutex<Option<Flight>>>,
    pub(super) timed: bool,
}

impl Slot {
    pub(super) fn new(
        lane: Lane,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        buffer: wgpu::Buffer,
        words: &[u32],
        groups: [u32; 3],
        timed: bool,
        sync: Synchronization,
        inputs: Arc<[wgpu::Buffer]>,
    ) -> Result<Self, String> {
        let timed = timed && lane.clock;
        let job = Flight::prepare(lane, d, buffer.clone(), words, groups, timed, sync, inputs)?;
        let idle = Arc::new(Mutex::new(None));
        let output = idle.clone();
        // Publish the buffer only once the wgpu initialization clear retires.
        // No raw queue can touch it while the tracker still owes a clear.
        let mut init = d.create_command_encoder(&Default::default());
        init.clear_buffer(&job.buffer, 0, None);
        q.submit([init.finish()]);
        q.on_submitted_work_done(move || {
            if let Ok(mut s) = output.lock() {
                *s = Some(job);
            }
        });
        Ok(Self {
            idle,
            timed,
            buffer,
        })
    }
    // Only the sealed executor may bind the private native buffer. A public
    // callback could otherwise retain a clone across queue submissions.
    pub(super) fn read_group(
        &self,
        d: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
    ) -> wgpu::BindGroup {
        d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("RDG private read"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: self.buffer.as_entire_binding(),
            }],
        })
    }
    pub(super) fn available(&self) -> bool {
        self.idle.lock().is_ok_and(|s| {
            s.as_ref().is_some_and(|job| {
                // SAFETY: the callback retired the waiting primary submission.
                // Check the native fence too before resetting it for another use.
                !job.submitted
                    || unsafe { job.lane.raw.get_fence_status(job.fence) }.unwrap_or(false)
            })
        })
    }
    pub(super) fn copy(
        &self,
        enc: &mut wgpu::CommandEncoder,
        out: &wgpu::Buffer,
    ) -> Result<(), String> {
        let s = self.idle.lock().map_err(|_| "compute slot poisoned")?;
        let job = s.as_ref().ok_or("compute slot busy")?;
        enc.copy_buffer_to_buffer(&job.buffer, 0, out, 0, job.buffer.size());
        Ok(())
    }
    pub(super) fn submit(
        slots: &mut [Self],
        queue: &wgpu::Queue,
        prelude: Vec<wgpu::CommandBuffer>,
        first: wgpu::CommandBuffer,
        joins: Vec<super::overlap::Join>,
        stamp: Option<std::sync::mpsc::SyncSender<Option<[u64; 3]>>>,
        graphics_first: bool,
    ) -> Result<wgpu::SubmissionIndex, String> {
        if slots.is_empty() {
            return Err("empty native batch".into());
        }
        let mut batches = super::overlap::NativeBatch::claim(&joins, |i| slots[i].idle.clone())?;
        if batches
            .iter()
            .flatten()
            .any(|batch| (batch.leader.input == vk::Semaphore::null()) != prelude.is_empty())
        {
            return Err("invalid seeded submission".into());
        }
        if !prelude.is_empty() {
            queue.submit(prelude);
            // Publish the signal AFTER the input copy was enqueued. Even if
            // another primary submission intervenes, it cannot signal early.
            {
                // Each binary semaphore has one writer and one compute waiter.
                let hal = unsafe { queue.as_hal::<Vulkan>() }.ok_or("expected Vulkan queue")?;
                for batch in batches.iter().flatten() {
                    hal.add_signal_semaphore(batch.leader.input, None);
                }
            }
            queue.submit([]);
        }
        let mut prefix = Some(first);
        if graphics_first {
            queue.submit(prefix.take());
        }
        for batch in batches.iter_mut().flatten() {
            let commands = batch
                .flights()
                .map(|flight| flight.command)
                .collect::<Vec<_>>();
            if let Err(error) = batch.leader.start_batch(&commands) {
                queue.on_submitted_work_done(move || drop(batches));
                return Err(error);
            }
        }
        let mut index = prefix.map(|buffer| queue.submit([buffer]));
        // Each batch signals once. Earlier primary work can still run
        // before the first consumer of a later batch.
        for (join, group) in joins.into_iter().zip(&batches) {
            {
                // SAFETY: jobs belong to this lane's device and are retained
                // through the final primary submission. A competing submit
                // can only bring the dependency earlier on the primary queue.
                let hal = unsafe { queue.as_hal::<Vulkan>() }.ok_or("expected Vulkan queue")?;
                for batch in group {
                    hal.add_wait_semaphore(
                        batch.leader.ready,
                        None,
                        vk::PipelineStageFlags::ALL_COMMANDS,
                    );
                }
            }
            index = Some(queue.submit(join.buffers));
        }
        queue.on_submitted_work_done(move || {
            if let Some(tx) = stamp {
                // The native interval is the envelope of the batch. A single
                // missing timestamp invalidates the entire observation.
                let times = batches.iter().flatten().flat_map(|b| b.flights()).try_fold(
                    [u64::MAX, u64::MAX, 0],
                    |[first, start, end], job| {
                        if job.times == vk::QueryPool::null() {
                            return None;
                        }
                        let mut ticks = [0u64; 3];
                        // SAFETY: all writes precede the semaphore waits and the
                        // consuming submission has retired. Never wait for results.
                        unsafe {
                            job.lane.raw.get_query_pool_results(
                                job.times,
                                0,
                                &mut ticks,
                                vk::QueryResultFlags::TYPE_64,
                            )
                        }
                        .ok()?;
                        let [a, b, c] = ticks;
                        (a != 0 && a <= b && b < c).then_some([
                            first.min(a),
                            start.min(b),
                            end.max(c),
                        ])
                    },
                );
                let _ = tx.try_send(times);
            }
            for batch in batches.into_iter().flatten() {
                batch.release();
            }
        });
        index.ok_or_else(|| "missing consuming submission".into())
    }
}
