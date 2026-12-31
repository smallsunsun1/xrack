//! Primary-queue replay of fresh storage ranges. A zero-sized indirect
//! dispatch and a sparse store both leave part of the destination unwritten.
use super::*;
use wgpu::TextureUsages as T;

pub(in crate::rdg) fn initial_writes<'a>(
    plan: &'a Plan,
    pass: &'a Scheduled,
    shader: &'a Shader,
) -> impl Iterator<Item = (&'a Transition, &'a Lifetime)> {
    let complete = shader.full_store.and_then(|i| pass.uses.get(i));
    pass.barriers.iter().filter_map(move |b| {
        if pass.pipe != Pipe::Compute
            || b.to != Access::StorageWrite
            || b.from.is_some()
            || complete.is_some_and(|u| {
                u.resource == b.resource
                    && u.range.start <= b.range.start
                    && u.range.end >= b.range.end
            })
        {
            return None;
        }
        let life = plan.lifetime(b.resource)?;
        (!life.imported).then_some((b, life))
    })
}

pub(in crate::rdg) fn clear_usage(device: &wgpu::Device, format: wgpu::TextureFormat) -> T {
    if format
        .guaranteed_format_features(device.features())
        .allowed_usages
        .contains(T::RENDER_ATTACHMENT)
    {
        T::RENDER_ATTACHMENT
    } else {
        T::COPY_DST
    }
}

// Storage-only color formats cannot be render attachments. Reserve a
// shared zero prefix in the upload buffer and charge it to the same budget.
pub(in crate::rdg) fn clear_prefix(
    device: &wgpu::Device,
    graph: &FrameGraph,
    plan: &Plan,
) -> Result<u64, String> {
    let mut bytes = 0;
    for p in &plan.passes {
        let Some(Program::Shader(shader)) = &graph.tasks[p.index].program else {
            continue;
        };
        for (b, life) in initial_writes(plan, p, shader) {
            if let Kind::Image {
                size, format, mips, ..
            } = life.kind
                && clear_usage(device, format) == T::COPY_DST
            {
                let block = format
                    .block_copy_size(None)
                    .ok_or("invalid storage texture format")?;
                let mips = u64::from(mips);
                let first = if b.range.start / mips == (b.range.end - 1) / mips {
                    b.range.start % mips
                } else {
                    0
                };
                let row = u64::from((size[0] >> first).max(1)) * u64::from(block);
                bytes = bytes.max(row.next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT));
            }
        }
    }
    Ok(bytes)
}

enum Clear {
    Buffer(Resource, Range<u64>),
    Image(Resource, Range<u64>),
}

#[derive(Default)]
pub(super) struct Initial(BTreeMap<usize, Vec<Clear>>);

impl Initial {
    pub(super) fn new(
        plan: &Plan,
        heap: &HeapReport,
        entries: &[(&Scheduled, &Arc<Shader>)],
    ) -> Self {
        let mut ranges = BTreeMap::<_, Vec<_>>::new();
        for &(pass, shader) in entries {
            for (b, life) in initial_writes(plan, pass, shader) {
                let clear = if matches!(life.kind, Kind::Buffer { .. }) {
                    Clear::Buffer(b.resource, b.range.clone())
                } else {
                    // A placed image may already be cleared at heap activation.
                    if heap.slots.iter().any(|slot| {
                        Some(slot.slot) == life.slot
                            && slot.first == life.first
                            && slot
                                .initialize
                                .iter()
                                .any(|r| r.start <= b.range.start && r.end >= b.range.end)
                    }) {
                        continue;
                    }
                    Clear::Image(b.resource, b.range.clone())
                };
                ranges.entry(pass.index).or_default().push(clear);
            }
        }
        Self(ranges)
    }

    pub(super) fn record(
        &self,
        arena: &Arena,
        group: &[usize],
        io: &transfer::Transfers,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Result<(), String> {
        // Physical alias transitions cut a batch. Earlier dispatches
        // in this group cannot have touched these first-use ranges.
        for pass in group {
            let Some(ranges) = self.0.get(pass) else {
                continue;
            };
            for clear in ranges {
                match clear {
                    Clear::Buffer(id, bytes) => encoder.clear_buffer(
                        arena.buffer(*id)?,
                        arena.offset(*id) + bytes.start,
                        Some(bytes.end - bytes.start),
                    ),
                    Clear::Image(id, planes) => {
                        let image = arena.texture(*id)?;
                        for plane in planes.clone() {
                            if image.usage().contains(T::RENDER_ATTACHMENT) {
                                heap::prime(encoder, image, plane);
                            } else {
                                io.clear_plane(encoder, image, plane)?;
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
