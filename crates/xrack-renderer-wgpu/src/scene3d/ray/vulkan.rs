//! In-place updates of the existing Vulkan skinned BLAS. wgpu-core 30
//! currently records a full build even with PreferUpdate. A tracked prefix
//! writes vertices, this raw encoder updates just compatible poses, and the
//! regular wgpu tail builds the TLAS. All three use a single queue submission.
use super::{native, skin::Job};
use std::sync::Arc;
use wgpu::{
    self as w,
    hal::{self, CommandEncoder as _, Device as _, api::Vulkan},
};

const MAX_SCRATCH: u64 = 64 << 20;

struct Scratch {
    device: w::Device,
    raw: Option<hal::vulkan::Buffer>,
    size: u64,
}

impl Scratch {
    fn new(d: &w::Device, size: u64) -> Option<Arc<Self>> {
        if size > d.limits().max_buffer_size {
            return None;
        }
        // SAFETY: The HAL allocates scratch with the adapter's required
        // alignment. Offset zero is used for every independent slot.
        let raw = unsafe {
            d.as_hal::<Vulkan>()?
                .create_buffer(&hal::BufferDescriptor {
                    label: Some("XRack Vulkan BLAS update scratch"),
                    size,
                    usage: w::BufferUses::ACCELERATION_STRUCTURE_SCRATCH,
                    memory_flags: hal::MemoryFlags::empty(),
                })
                .ok()?
        };
        Some(Arc::new(Self {
            device: d.clone(),
            raw: Some(raw),
            size,
        }))
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        // SAFETY: Submitted batches retain a reference through queue
        // completion, including when the cache grows or the scene exits.
        unsafe {
            if let (Some(device), Some(raw)) = (self.device.as_hal::<Vulkan>(), self.raw.take()) {
                device.destroy_buffer(raw);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Refits {
    enabled: Option<bool>,
    scratch: Vec<Arc<Scratch>>,
}

pub(super) struct Batch {
    command: w::CommandBuffer,
    inputs: Vec<w::Buffer>,
    structures: Vec<w::Blas>,
    scratch: Vec<Arc<Scratch>>,
}

impl Batch {
    pub fn count(&self) -> usize {
        self.structures.len()
    }

    pub fn submit(
        self,
        queue: &w::Queue,
        prefix: w::CommandBuffer,
        tail: Option<w::CommandBuffer>,
    ) {
        let Self {
            command,
            inputs,
            structures,
            scratch,
        } = self;
        queue.submit([prefix, command].into_iter().chain(tail));
        queue.on_submitted_work_done(move || drop((inputs, structures, scratch)));
    }
}

fn barrier(encoder: &mut w::CommandEncoder, begin: bool) -> Option<()> {
    use hal::AccelerationStructureUses as Uses;
    let build = Uses::BUILD_INPUT | Uses::BUILD_OUTPUT;
    let readers = Uses::BUILD_INPUT | Uses::SHADER_INPUT;
    let (from, to) = if begin {
        (readers | Uses::BUILD_OUTPUT, build)
    } else {
        (build, readers)
    };
    // SAFETY: This encoder contains only Vulkan acceleration structure
    // commands. Order prior queries and scratch writes before updates, then
    // publish the BLASes to all subsequent TLAS builds and ray queries.
    unsafe {
        encoder.as_hal_mut::<Vulkan, _, _>(|e| {
            e?.place_acceleration_structure_barrier(hal::AccelerationStructureBarrier {
                usage: hal::StateTransition { from, to },
            });
            Some(())
        })
    }
}

impl Refits {
    pub fn enabled(&mut self, d: &w::Device) -> bool {
        // Never opt in a second device based on the first adapter's backend.
        *self.enabled.get_or_insert_with(|| {
            let info = d.adapter_info();
            super::settings().refit
                && info.backend == w::Backend::Vulkan
                && match std::env::var("XRACK_RT_VK_REFIT").as_deref() {
                    Ok("0") => false,
                    Ok("1") => true,
                    _ => cfg!(target_os = "windows") && info.vendor == 0x10de,
                }
        })
    }

    pub fn prepare(
        &mut self,
        d: &w::Device,
        prefix: &mut w::CommandEncoder,
        jobs: &[Job],
    ) -> Option<Batch> {
        if !self.enabled(d) {
            return None;
        }
        let updates = jobs.iter().filter(|j| j.refittable()).map(|j| {
            (
                &j.pose.vertices,
                &j.pose.blas,
                j.pose.input.count as u32 * 3,
            )
        });
        self.record(d, prefix, updates)
    }

    // The caller owns these private resources. Every candidate was initially
    // built by native::build_batch with this vertex span, layout and flags.
    fn record<'a>(
        &mut self,
        d: &w::Device,
        prefix: &mut w::CommandEncoder,
        jobs: impl IntoIterator<Item = (&'a w::Buffer, &'a w::Blas, u32)>,
    ) -> Option<Batch> {
        let mut jobs: Vec<_> = jobs.into_iter().collect();
        if jobs.is_empty() {
            return None;
        }
        // Keep the largest scratch slots at the front when actors enter
        // or leave the view. Never update a BLAS twice within a batch.
        jobs.sort_by_key(|(_, _, count)| std::cmp::Reverse(*count));
        let mut raw = d.create_command_encoder(&w::CommandEncoderDescriptor {
            label: Some("XRack Vulkan BLAS refits"),
        });
        barrier(&mut raw, true)?;
        let mut structures = Vec::with_capacity(jobs.len());
        let mut inputs = Vec::with_capacity(jobs.len());
        let mut budget = MAX_SCRATCH;
        for (vertex, blas, count) in jobs {
            if count == 0
                || !count.is_multiple_of(3)
                || vertex.size() != u64::from(count) * 16
                || !vertex.usage().contains(w::BufferUsages::BLAS_INPUT)
                || structures.contains(blas)
            {
                return None;
            }
            // SAFETY: Wgpu owns this unmapped, single-writer pose buffer.
            // Borrow only its Vulkan handle. Drop the resource guard before
            // acquiring the BLAS guard since they share a non-recursive lock.
            // The temporary external wrapper never frees the owned buffer.
            let vertices = unsafe {
                let handle = vertex.as_hal::<Vulkan>()?.raw_handle();
                hal::vulkan::Buffer::from_raw_externally_owned(handle, Box::new(|| {}))
            };
            let entries = hal::AccelerationStructureEntries::Triangles(vec![
                hal::AccelerationStructureTriangles {
                    vertex_buffer: Some(&vertices),
                    vertex_format: w::VertexFormat::Float32x3,
                    first_vertex: 0,
                    vertex_count: count,
                    vertex_stride: 16,
                    indices: None,
                    transform: None,
                    flags: w::AccelerationStructureGeometryFlags::OPAQUE,
                },
            ]);
            let flags = native::update_flags();
            // SAFETY: This queries the exact geometry used below. The
            // Vulkan input, scratch and BLAS are on the same device.
            let sizes = unsafe {
                d.as_hal::<Vulkan>()?
                    .get_acceleration_structure_build_sizes(
                        &hal::GetAccelerationStructureBuildSizesDescriptor {
                            entries: &entries,
                            flags,
                        },
                    )
            };
            let size = sizes
                .update_scratch_size
                .max(256)
                .checked_next_multiple_of(256)?;
            let index = structures.len();
            let previous = self.scratch.get(index).map_or(0, |s| s.size);
            budget = budget.checked_sub(previous.max(size))?;
            if previous < size {
                let slot = Scratch::new(d, size)?;
                if index == self.scratch.len() {
                    self.scratch.push(slot);
                } else {
                    self.scratch[index] = slot;
                    // The next job may reject the batch. Evict surplus slots
                    // now, before any early return can strand them in the pool.
                    let tail = &self.scratch[index + 1..];
                    let keep = spare_slots(budget, tail.iter().map(|s| s.size));
                    self.scratch.truncate(index + 1 + keep);
                }
            }
            let scratch = self.scratch[index].raw.as_ref()?;
            let mut owned_blas = blas.clone();
            // SAFETY: The prior build allowed updates. Only the vertex
            // positions have changed. There is no compaction or topology
            // change, and every update has a distinct scratch allocation.
            unsafe {
                let dst = owned_blas.as_hal::<Vulkan>()?;
                raw.as_hal_mut::<Vulkan, _, _>(|e| {
                    e?.build_acceleration_structures(
                        1,
                        [hal::BuildAccelerationStructureDescriptor {
                            entries: &entries,
                            mode: hal::AccelerationStructureBuildMode::Update,
                            flags,
                            source_acceleration_structure: Some(&*dst),
                            destination_acceleration_structure: &*dst,
                            scratch_buffer: scratch,
                            scratch_buffer_offset: 0,
                        }],
                    );
                    Some(())
                })?;
            }
            inputs.push(vertex.clone());
            structures.push(owned_blas);
        }
        barrier(&mut raw, false)?;
        // SAFETY: Every listed structure has exactly one recorded update.
        // No resource is marked and no partial command buffer is submitted
        // if any preceding capability, budget or allocation check failed.
        unsafe {
            raw.mark_acceleration_structures_built(&structures, []);
        }
        prefix.transition_resources(
            inputs.iter().map(|buffer| w::BufferTransition {
                buffer,
                state: w::BufferUses::BOTTOM_LEVEL_ACCELERATION_STRUCTURE_INPUT,
            }),
            std::iter::empty(),
        );
        Some(Batch {
            command: raw.finish(),
            scratch: self.scratch[..inputs.len()].to_vec(),
            inputs,
            structures,
        })
    }
}

// A growing slot consumes budget from its successors. Keep a contiguous
// prefix so the largest allocations can be reused after culling or a rebuild.
fn spare_slots(mut budget: u64, sizes: impl Iterator<Item = u64>) -> usize {
    sizes
        .take_while(|&size| {
            let Some(left) = budget.checked_sub(size) else {
                return false;
            };
            budget = left;
            true
        })
        .count()
}

#[test]
fn refit_growth_evicts_the_tail_even_if_a_later_job_rejects_the_batch() {
    let mib = 1 << 20;
    let tail = [16 * mib, 8 * mib, 4 * mib];
    assert_eq!(spare_slots(MAX_SCRATCH - 36 * mib, tail.into_iter()), 3);
    assert_eq!(spare_slots(MAX_SCRATCH - 43 * mib, tail.into_iter()), 1);
    assert_eq!(spare_slots(MAX_SCRATCH - 49 * mib, tail.into_iter()), 0);
}

#[test]
fn vulkan_refit_tracks_motion_and_never_updates_an_aliased_batch()
-> Result<(), Box<dyn std::error::Error>> {
    use wgpu::util::DeviceExt;
    let instance = w::Instance::new(w::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(crate::GpuSelection::from_env()?.select(&instance, None))?;
    let mut descriptor = w::DeviceDescriptor::default();
    if adapter.get_info().backend != w::Backend::Vulkan
        || !native::request(&mut descriptor, &adapter)
    {
        return Ok(());
    }
    descriptor.required_features |= crate::rdg::ComputeModule::features(&adapter);
    let (device, queue) = pollster::block_on(adapter.request_device(&descriptor))?;
    let triangle =
        |x: f32| [x - 1., -1., 0., 0., x + 1., -1., 0., 0., x, 1., 0., 0.].map(f32::to_le_bytes);
    let vertices = |x| {
        device.create_buffer_init(&w::util::BufferInitDescriptor {
            label: None,
            contents: triangle(x).as_flattened(),
            usage: w::BufferUsages::BLAS_INPUT | w::BufferUsages::COPY_DST,
        })
    };
    let a = vertices(0.);
    let b = vertices(3.);
    let p = native::dynamic(&device, 3);
    let q = native::dynamic(&device, 3);
    let mut top = native::instances(&device, 2);
    let place = |blas, id| {
        Some(w::TlasInstance::new(
            blas,
            [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 2.],
            id,
            255,
        ))
    };
    top[0] = place(&p, 7);
    top[1] = place(&q, 9);
    let mut encoder = device.create_command_encoder(&Default::default());
    native::build_batch(&mut encoder, [(&p, &a, 3), (&q, &b, 3)]);
    encoder.build_acceleration_structures([], [&top]);
    queue.submit([encoder.finish()]);
    let probe = || native::probe(&device, &queue, &top);
    assert_eq!(probe()?, [7, 9]);
    let mut pool = Refits::default();
    let mut invalid = device.create_command_encoder(&Default::default());
    assert!(pool.record(&device, &mut invalid, [(&a, &p, 6)]).is_none());
    assert!(
        pool.record(&device, &mut invalid, [(&a, &p, 3), (&a, &p, 3)])
            .is_none()
    );
    assert_eq!(probe()?, [7, 9]);
    for i in 0..12 {
        let x = if i % 2 == 0 { 3. } else { 0. };
        queue.write_buffer(&a, 0, triangle(x).as_flattened());
        queue.write_buffer(&b, 0, triangle(3. - x).as_flattened());
        let mut pre = device.create_command_encoder(&Default::default());
        let batch = pool
            .record(&device, &mut pre, [(&a, &p, 3), (&b, &q, 3)])
            .ok_or("no Vulkan update")?;
        assert_eq!(batch.count(), 2);
        let mut post = device.create_command_encoder(&Default::default());
        post.build_acceleration_structures([], [&top]);
        batch.submit(&queue, pre.finish(), Some(post.finish()));
        if i == 0 || i >= 9 {
            assert_eq!(probe()?, if x == 0. { [7, 9] } else { [9, 7] });
        }
    }
    drop(pool);
    assert_eq!(probe()?, [7, 9]);
    Ok(())
}
