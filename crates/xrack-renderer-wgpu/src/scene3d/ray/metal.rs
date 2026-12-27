//! wgpu-core 30 treats PreferUpdate as a full build. Metal has an explicit
//! update command. Keep raw encoding on a separate encoder and submit only
//! after the high-level skinning pass. Never mix encoding APIs on one encoder.
use super::{native, skin::Job};
use wgpu::{
    self as w,
    hal::{self, CommandEncoder as _, Device as _, api::Metal},
    util::DeviceExt,
};

use std::sync::Arc;

// A wgpu buffer and a BLAS/TLAS cannot have simultaneous as_hal guards:
// both take the same non-recursive device lock. Keep scratch and staging
// allocations owned by the Metal device outside that lock.
struct Allocation {
    device: w::Device,
    buffer: Option<hal::metal::Buffer>,
    size: u64,
}
impl Allocation {
    fn new(d: &w::Device, size: u64, usage: w::BufferUses) -> Option<Arc<Self>> {
        if size == 0 || size > d.limits().max_buffer_size {
            return None;
        }
        // SAFETY: Metal-only private storage. The queue completion closure
        // retains the allocation through its final use.
        let buffer = unsafe {
            d.as_hal::<Metal>()?
                .create_buffer(&hal::BufferDescriptor {
                    label: Some("XRack Metal AS temporary"),
                    size,
                    usage,
                    memory_flags: hal::MemoryFlags::empty(),
                })
                .ok()?
        };
        Some(Arc::new(Self {
            device: d.clone(),
            buffer: Some(buffer),
            size,
        }))
    }
    fn stage(
        d: &w::Device,
        encoder: &mut w::CommandEncoder,
        source: &w::Buffer,
        usage: w::BufferUses,
    ) -> Option<Arc<Self>> {
        let size = w::BufferSize::new(source.size())?;
        if !source.usage().contains(w::BufferUsages::COPY_SRC) {
            return None;
        }
        let output = Self::new(d, size.get(), w::BufferUses::COPY_DST | usage)?;
        let destination = output.buffer.as_ref()?;
        // SAFETY: Same device, distinct equal-sized allocations. End the
        // source guard before acquiring the acceleration structure guard.
        unsafe {
            let src = source.as_hal::<Metal>()?;
            encoder.as_hal_mut::<Metal, _, _>(|raw| {
                let raw = raw?;
                raw.copy_buffer_to_buffer(
                    &*src,
                    destination,
                    std::iter::once(hal::BufferCopy {
                        src_offset: 0,
                        dst_offset: 0,
                        size,
                    }),
                );
                raw.transition_buffers(std::iter::once(hal::BufferBarrier {
                    buffer: destination,
                    usage: hal::StateTransition {
                        from: w::BufferUses::COPY_DST,
                        to: usage,
                    },
                }));
                Some(())
            })?;
        }
        Some(output)
    }
}
impl Drop for Allocation {
    fn drop(&mut self) {
        // SAFETY: The last strong owner releases the buffer exactly once.
        unsafe {
            if let (Some(device), Some(raw)) = (self.device.as_hal::<Metal>(), self.buffer.take()) {
                device.destroy_buffer(raw);
            }
        }
    }
}
#[derive(Default)]
pub(super) struct Refits {
    scratch: Vec<Arc<Allocation>>,
}
impl Refits {
    fn reserve(&mut self, d: &w::Device, index: usize, size: u64) -> Option<&hal::metal::Buffer> {
        let n = size.max(256).checked_next_multiple_of(256)?;
        if self.scratch.get(index).is_none_or(|s| s.size < n) {
            let slot = Allocation::new(d, n, w::BufferUses::ACCELERATION_STRUCTURE_SCRATCH)?;
            if index == self.scratch.len() {
                self.scratch.push(slot);
            } else {
                self.scratch[index] = slot;
            }
        }
        self.scratch.get(index)?.buffer.as_ref()
    }

    // Only the same Pose allocation used for the initial completed submission
    // can reach this path. The input format, count, flags and BLAS never change.
    pub fn update(&mut self, d: &w::Device, queue: &w::Queue, jobs: &[Job]) -> bool {
        self.bottom(
            d,
            queue,
            jobs.iter().filter(|j| j.update).map(|j| {
                (
                    &j.pose.vertices,
                    &j.pose.blas,
                    j.pose.input.count as u32 * 3,
                )
            }),
        )
    }
    fn bottom<'a>(
        &mut self,
        d: &w::Device,
        queue: &w::Queue,
        updates: impl Iterator<Item = (&'a w::Buffer, &'a w::Blas, u32)>,
    ) -> bool {
        let mut raw = d.create_command_encoder(&Default::default());
        let mut inputs = Vec::new();
        let mut blases = Vec::new();
        for (vertex_buffer, source, count) in updates {
            let mut blas = source.clone();
            let Some(staged) = Allocation::stage(
                d,
                &mut raw,
                vertex_buffer,
                w::BufferUses::BOTTOM_LEVEL_ACCELERATION_STRUCTURE_INPUT,
            ) else {
                return false;
            };
            // SAFETY: No handles escape these guards. This encoder has no
            // wgpu commands. Metal command buffers use one ordered queue.
            // The vertex data was written by an earlier compute submission.
            let ok = unsafe {
                let Some(vertices) = staged.buffer.as_ref() else {
                    return false;
                };
                let Some(dst) = blas.as_hal::<Metal>() else {
                    return false;
                };
                let entries = hal::AccelerationStructureEntries::Triangles(vec![
                    hal::AccelerationStructureTriangles {
                        vertex_buffer: Some(vertices),
                        vertex_format: w::VertexFormat::Float32x3,
                        first_vertex: 0,
                        vertex_count: count,
                        vertex_stride: 16,
                        indices: None,
                        transform: None,
                        flags: w::AccelerationStructureGeometryFlags::OPAQUE,
                    },
                ]);
                self.encode(d, &mut raw, blases.len(), &entries, &dst)
            };
            if !ok {
                return false;
            }
            inputs.push((vertex_buffer.clone(), staged));
            blases.push(blas);
        }
        if blases.is_empty() {
            return true;
        }
        // SAFETY: Each listed BLAS was updated once in this raw encoder.
        unsafe {
            raw.mark_acceleration_structures_built(&blases, []);
        }
        let scratch = self.scratch[..blases.len()].to_vec();
        queue.submit([raw.finish()]);
        queue.on_submitted_work_done(move || drop((inputs, blases, scratch)));
        true
    }

    pub fn top(&mut self, d: &w::Device, q: &w::Queue, t: &mut w::Tlas, refs: &[w::Blas]) -> bool {
        if t.get().len() != refs.len() || refs.is_empty() {
            return false;
        }
        let mut bytes = Vec::new();
        // SAFETY: These are the same BLAS handles, in the same slots, as
        // the previous build. Only their transforms and masks can differ.
        let Some(device) = (unsafe { d.as_hal::<Metal>() }) else {
            return false;
        };
        for (slot, blas) in t.get().iter().zip(refs) {
            let (Some(instance), Some(blas_address)) = (slot, blas.handle()) else {
                return false;
            };
            bytes.extend(device.tlas_instance_to_bytes(hal::TlasInstance {
                transform: instance.transform,
                mask: instance.mask,
                custom_data: instance.custom_data,
                blas_address,
                pipeline_intersection_data_offset: 0,
            }));
        }
        drop(device);
        let input = d.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("Ray refit instances"),
            contents: &bytes,
            usage: w::BufferUsages::TLAS_INPUT | w::BufferUsages::COPY_SRC,
        });
        let mut raw = d.create_command_encoder(&Default::default());
        let Some(staged) = Allocation::stage(
            d,
            &mut raw,
            &input,
            w::BufferUses::TOP_LEVEL_ACCELERATION_STRUCTURE_INPUT,
        ) else {
            return false;
        };
        // SAFETY: Exactly refs.len() Metal descriptors were initialized above.
        // The Metal resource is updated in place with its original count.
        let ok = unsafe {
            let Some(data) = staged.buffer.as_ref() else {
                return false;
            };
            let Some(dst) = t.as_hal::<Metal>() else {
                return false;
            };
            let entries =
                hal::AccelerationStructureEntries::Instances(hal::AccelerationStructureInstances {
                    buffer: Some(data),
                    offset: 0,
                    count: refs.len() as u32,
                });
            self.encode(d, &mut raw, 0, &entries, &dst)
        };
        if !ok {
            return false;
        }
        // SAFETY: All referenced BLAS builds precede this TLAS update on
        // the same queue. Marking the raw build preserves wgpu's ordering.
        unsafe {
            raw.mark_acceleration_structures_built([], [&*t]);
        }
        let keep = (input, staged, self.scratch[0].clone(), refs.to_vec());
        q.submit([raw.finish()]);
        q.on_submitted_work_done(move || drop(keep));
        true
    }

    unsafe fn encode(
        &mut self,
        d: &w::Device,
        raw: &mut w::CommandEncoder,
        index: usize,
        entries: &hal::AccelerationStructureEntries<'_, hal::metal::Buffer>,
        dst: &hal::metal::AccelerationStructure,
    ) -> bool {
        let flags = native::update_flags();
        // SAFETY: Sizes are queried for the exact descriptor of this build.
        // Distinct scratch areas are used within a submission. Their owners
        // are retained until completion. All resources belong to this device.
        unsafe {
            let Some(device) = d.as_hal::<Metal>() else {
                return false;
            };
            let sizes = device.get_acceleration_structure_build_sizes(
                &hal::GetAccelerationStructureBuildSizesDescriptor { entries, flags },
            );
            let Some(buffer) = self.reserve(d, index, sizes.update_scratch_size) else {
                return false;
            };
            raw.as_hal_mut::<Metal, _, _>(|e| {
                let Some(e) = e else { return false };
                e.build_acceleration_structures(
                    1,
                    [hal::BuildAccelerationStructureDescriptor {
                        entries,
                        mode: hal::AccelerationStructureBuildMode::Update,
                        flags,
                        source_acceleration_structure: Some(dst),
                        destination_acceleration_structure: dst,
                        scratch_buffer: buffer,
                        scratch_buffer_offset: 0,
                    }],
                );
                true
            })
        }
    }
}

#[test]
fn refit_moves_instance_and_geometry() -> Result<(), Box<dyn std::error::Error>> {
    let adapter = pollster::block_on(w::Instance::default().request_adapter(&Default::default()))?;
    let mut descriptor = w::DeviceDescriptor::default();
    if adapter.get_info().backend != w::Backend::Metal
        || !native::request(&mut descriptor, &adapter)
    {
        return Ok(());
    }
    let (device, queue) = pollster::block_on(adapter.request_device(&descriptor))?;
    let triangle = |x: f32| -> Vec<u8> {
        [x - 1., -1., 0., 0., x + 1., -1., 0., 0., x, 1., 0., 0.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect()
    };
    let verts = device.create_buffer_init(&w::util::BufferInitDescriptor {
        label: None,
        contents: &triangle(0.),
        usage: w::BufferUsages::BLAS_INPUT | w::BufferUsages::COPY_DST | w::BufferUsages::COPY_SRC,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    let blas = native::dynamic(&device, 3);
    native::build_dynamic(&mut encoder, &blas, &verts, 3);
    let mut top = native::instances(&device, 1);
    let place = |x| {
        Some(w::TlasInstance::new(
            &blas,
            [1., 0., 0., x, 0., 1., 0., 0., 0., 0., 1., 2.],
            7,
            255,
        ))
    };
    top[0] = place(0.);
    encoder.build_acceleration_structures([], [&top]);
    queue.submit([encoder.finish()]);
    let probe = |top: &w::Tlas| native::probe(&device, &queue, top);
    assert_eq!(probe(&top)?, [7, 0]);
    let mut refits = Refits::default();
    top[0] = Some(super::scene::masked(&blas));
    assert!(refits.top(&device, &queue, &mut top, std::slice::from_ref(&blas)));
    assert_eq!(probe(&top)?, [0, 0]);
    top[0] = place(3.);
    assert!(refits.top(&device, &queue, &mut top, std::slice::from_ref(&blas)));
    assert_eq!(probe(&top)?, [0, 7]);
    queue.write_buffer(&verts, 0, &triangle(-3.));
    queue.submit([]);

    assert!(refits.bottom(&device, &queue, std::iter::once((&verts, &blas, 3))));
    assert!(refits.top(&device, &queue, &mut top, std::slice::from_ref(&blas)));
    assert_eq!(probe(&top)?, [7, 0]);
    Ok(())
}
