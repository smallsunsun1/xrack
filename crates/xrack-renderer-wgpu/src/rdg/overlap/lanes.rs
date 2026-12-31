use super::*;
use managed::native::{Native, NativeGrid, View};

impl ComputeLane {
    pub(in crate::rdg) fn image_features(
        &self,
        format: wgpu::TextureFormat,
    ) -> wgpu::TextureFormatFeatures {
        let features = self.device.features();
        if features.contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES)
            && let Some(adapter) = &self.adapter
        {
            adapter.get_texture_format_features(format)
        } else {
            format.guaranteed_format_features(features)
        }
    }
}

fn private_image(
    lane: &ComputeLane,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    mips: u32,
    layers: u32,
    write: bool,
) -> Result<Physical, String> {
    use wgpu::TextureUsages as U;
    let mut usage = U::COPY_SRC | U::COPY_DST | U::TEXTURE_BINDING | U::RENDER_ATTACHMENT;
    if write {
        usage |= U::STORAGE_BINDING;
    }
    let d = &lane.device;
    if layers == 0
        || layers > d.limits().max_texture_array_layers
        || mips == 0
        || (write && (mips != 1 || format.is_depth_stencil_format()))
        || !lane.image_features(format).allowed_usages.contains(usage)
        || size
            .iter()
            .any(|&v| v == 0 || v > d.limits().max_texture_dimension_2d)
    {
        return Err("unsupported private compute texture".into());
    }
    let desc = wgpu::TextureDescriptor {
        label: Some("RDG compute snapshot"),
        dimension: wgpu::TextureDimension::D2,
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: layers,
        },
        mip_level_count: mips,
        sample_count: 1,
        format,
        usage,
        view_formats: &[],
    };
    if let Some(native) = lane.sharing_lane() {
        return heap::shared_texture(d, native, &desc).map(Physical::Texture);
    }
    Ok(Physical::Texture(d.create_texture(&desc)))
}

/// Private, device-owned resources never escape the executor. All declarations
/// for one resource point to the same allocation, even across linked regions.
pub(super) fn storage(
    lane: &ComputeLane,
    layout: &schedule::Scratch,
    allow: bool,
) -> Result<Vec<Physical>, String> {
    if !allow {
        return Ok(Vec::new());
    }
    layout
        .kinds
        .iter()
        .enumerate()
        .map(|(i, &kind)| match kind {
            Kind::Buffer { bytes } => lane
                .private_buffer(
                    bytes,
                    layout
                        .extra
                        .get(&i)
                        .copied()
                        .unwrap_or_else(wgpu::BufferUsages::empty),
                )
                .map(Physical::Buffer),
            Kind::Attachment {
                size,
                format,
                samples: 1,
            } => private_image(lane, size, format, 1, 1, layout.storage_images.contains(&i)),
            Kind::Image {
                size,
                format,
                mips,
                layers,
            } => private_image(
                lane,
                size,
                format,
                mips,
                layers,
                layout.storage_images.contains(&i),
            ),
            _ => Err("invalid private compute kind".into()),
        })
        .collect()
}

pub(super) fn plane<'a>(
    t: &'a wgpu::Texture,
    fork: &schedule::Fork,
    id: schedule::ViewKey,
) -> wgpu::TexelCopyTextureInfo<'a> {
    let index = fork.slices[&id].span.start;
    let count = u64::from(t.mip_level_count());
    let mut copy = t.as_image_copy();
    copy.mip_level = (index % count) as u32;
    copy.origin.z = (index / count) as u32;
    copy
}

/// Guard native indirect commands on the GPU. No application buffer is
/// modified. The checked copy is immutable until all native consumers retire.
pub(super) struct ArgumentChecks {
    pipeline: wgpu::ComputePipeline,
    groups: Vec<wgpu::BindGroup>,
}
impl ArgumentChecks {
    pub fn new(
        d: &wgpu::Device,
        storage: &BTreeMap<schedule::ViewKey, Physical>,
        fork: &schedule::Fork,
    ) -> Result<Option<Self>, String> {
        if fork.indirect.is_empty() || storage.is_empty() {
            return Ok(None);
        }
        let limit = d.limits().max_compute_workgroups_per_dimension;
        let source = format!(
            r#"
            @group(0) @binding(0) var<storage,read_write> grid_words:array<u32,3>;
            @compute @workgroup_size(1) fn check_grid(){{
                let n=vec3u(grid_words[0],grid_words[1],grid_words[2]);
                if any(n>vec3u({limit}u)) {{grid_words=array<u32,3>(0u,0u,0u);}}
            }}
        "#
        );
        let module = d.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("RDG grid guard"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline = d.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("RDG grid guard"),
            layout: None,
            module: &module,
            entry_point: Some("check_grid"),
            compilation_options: Default::default(),
            cache: None,
        });
        let layout = pipeline.get_bind_group_layout(0);
        let mut groups = Vec::with_capacity(fork.indirect.len());
        for id in &fork.indirect {
            let b = storage
                .get(id)
                .ok_or("missing private arguments")?
                .buffer()?;
            if b.size() != 12
                || !b
                    .usage()
                    .contains(wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::STORAGE)
            {
                return Err("invalid dispatch argument allocation".into());
            }
            groups.push(d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("RDG guard arguments"),
                layout: &layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: b.as_entire_binding(),
                }],
            }));
        }
        Ok(Some(Self { pipeline, groups }))
    }
    pub fn record(&self, enc: &mut wgpu::CommandEncoder) {
        dispatches(
            enc,
            "RDG validate grid",
            self.groups.iter().map(|g| Dispatch {
                pipeline: &self.pipeline,
                groups: std::slice::from_ref(g),
                grid: [1; 3],
            }),
        );
    }
}

pub(super) fn upload(
    enc: &mut wgpu::CommandEncoder,
    arena: &Arena,
    buffers: &BTreeMap<schedule::ViewKey, Physical>,
    fork: &schedule::Fork,
    transfers: &BTreeMap<usize, pixels::Copy>,
    stamps: commands::Stamps<'_>,
) -> Result<(), String> {
    // Both ends of each native group use COPY_DST. Internal dispatches
    // may share a layout. The primary tracker always sees its own state.
    for (&id, store) in buffers {
        if fork.uploads.contains_key(&id) || fork.reused_images.contains(&id) {
            continue;
        }
        let Physical::Texture(dst) = store else {
            continue;
        };
        if fork.snapshots.contains(&id) {
            let src = arena.texture(id.resource)?;
            for level in 0..dst.mip_level_count() {
                let mut source = plane(src, fork, id);
                source.mip_level += level;
                let mut target = dst.as_image_copy();
                target.mip_level = level;
                let mut size = dst.size();
                size.width = (size.width >> level).max(1);
                size.height = (size.height >> level).max(1);
                enc.copy_texture_to_texture(source, target, size);
            }
        } else {
            for layer in 0..dst.depth_or_array_layers() {
                let view = dst.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                });
                let _clear = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("RDG initialize compute image"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
            }
        }
        enc.transition_resources(
            std::iter::empty(),
            std::iter::once(wgpu::TextureTransition {
                texture: dst,
                selector: None,
                state: wgpu::TextureUses::COPY_DST,
            }),
        );
    }
    for &id in &fork.snapshots {
        if fork.uploads.contains_key(&id) {
            continue;
        }
        let Some(Physical::Buffer(dst)) = buffers.get(&id) else {
            continue;
        };
        if let Some(index) = fork.image_sources.get(&id) {
            let transfer = transfers.get(index).ok_or("missing pixel upload")?;
            stamps.record(*index, enc, |e| transfer.record(arena, e, Some(dst)))?;
            continue;
        }
        let src = arena.buffer(id.resource)?;
        let slice = &fork.slices[&id].span;
        if slice.end > arena.byte_count(id.resource)?
            || slice.end - slice.start != dst.size()
            || !src.usage().contains(wgpu::BufferUsages::COPY_SRC)
        {
            return Err("invalid compute snapshot source".into());
        }
        enc.copy_buffer_to_buffer(
            src,
            arena.offset(id.resource) + slice.start,
            dst,
            0,
            dst.size(),
        );
    }
    Ok(())
}

/// A graphics submission only waits on the producers first used here.
pub(in crate::rdg) struct Join {
    pub slots: Vec<usize>,
    pub buffers: Vec<heap::Commands>,
    #[cfg(test)]
    pub separate: bool,
}

type Idle<F> = std::sync::Arc<std::sync::Mutex<Option<F>>>;

/// One native submission per first-use boundary. The first flight owns
/// the signal and completion fence for ALL of its command lists. Rust drops
/// struct fields in declaration order, so its fence wait on an error path
/// precedes destruction of any of the other command pools and descriptors.
pub(in crate::rdg) struct NativeBatch<F> {
    pub leader: F,
    rest: Vec<F>,
    idle: Vec<Idle<F>>,
}

impl<F> NativeBatch<F> {
    pub fn claim(
        joins: &[Join],
        slot: impl Fn(usize) -> Idle<F>,
    ) -> Result<Vec<Vec<Self>>, String> {
        let mut batches = Vec::with_capacity(joins.len());
        for join in joins {
            if join.slots.is_empty() {
                return Err("empty queue join".into());
            }
            let width = join.slots.len();
            #[cfg(test)]
            let width = if join.separate { 1 } else { width };
            let mut group = Vec::new();
            for ids in join.slots.chunks(width) {
                let idle = ids.iter().map(|&i| slot(i)).collect::<Vec<_>>();
                let take = |job: &Idle<F>| -> Result<F, String> {
                    job.lock()
                        .map_err(|_| "compute slot poisoned")?
                        .take()
                        .ok_or_else(|| "compute slot busy".into())
                };
                let leader = take(&idle[0])?;
                let rest = idle[1..].iter().map(take).collect::<Result<Vec<_>, _>>()?;
                group.push(Self { leader, rest, idle });
            }
            batches.push(group);
        }
        Ok(batches)
    }
    pub fn flights(&self) -> impl Iterator<Item = &F> {
        std::iter::once(&self.leader).chain(&self.rest)
    }
    /// Called only by the primary queue's completion callback.
    pub fn release(self) {
        let jobs = std::iter::once(self.leader).chain(self.rest);
        for (slot, job) in self.idle.into_iter().zip(jobs) {
            if let Ok(mut idle) = slot.lock() {
                *idle = Some(job);
            }
        }
    }
}

#[derive(Default)]
pub(super) enum Slots {
    #[default]
    Serial,
    Vulkan(Vec<crate::rdg::vulkan::Slot>),
    #[cfg(target_os = "windows")]
    Dx12(Vec<crate::rdg::directx::Slot>),
}
impl Slots {
    pub fn len(&self) -> usize {
        match self {
            Self::Serial => 0,
            Self::Vulkan(v) => v.len(),
            #[cfg(target_os = "windows")]
            Self::Dx12(v) => v.len(),
        }
    }
    pub fn available(&self) -> bool {
        match self {
            Self::Serial => false,
            Self::Vulkan(v) => v.iter().all(|s| s.available()),
            #[cfg(target_os = "windows")]
            Self::Dx12(v) => v.iter().all(|s| s.available()),
        }
    }
    pub fn timed(&self) -> bool {
        match self {
            Self::Serial => false,
            Self::Vulkan(v) => v.iter().all(|s| s.timed),
            #[cfg(target_os = "windows")]
            Self::Dx12(v) => v.iter().all(|s| s.timed),
        }
    }
    pub fn submit(
        &mut self,
        q: &wgpu::Queue,
        prelude: Vec<heap::Commands>,
        prefix: heap::Commands,
        joins: Vec<Join>,
        stamp: Option<Reporter>,
        graphics_first: bool,
    ) -> Result<wgpu::SubmissionIndex, String> {
        let mut indices = joins
            .iter()
            .flat_map(|j| j.slots.iter().copied())
            .collect::<Vec<_>>();
        indices.sort_unstable();
        if indices.into_iter().ne(0..self.len()) || joins.iter().any(|j| j.buffers.is_empty()) {
            return Err("incomplete queue retirement".into());
        }
        match self {
            Self::Serial => Err("missing independent compute producers".into()),
            Self::Vulkan(v) => crate::rdg::vulkan::Slot::submit(
                v,
                q,
                prelude,
                prefix,
                joins,
                stamp,
                graphics_first,
            ),
            #[cfg(target_os = "windows")]
            Self::Dx12(v) => crate::rdg::directx::Slot::submit(
                v,
                q,
                prelude,
                prefix,
                joins,
                stamp,
                graphics_first,
            ),
        }
    }
}

impl Interval {
    pub fn add_kernel(
        &mut self,
        lane: &ComputeLane,
        kernel: &Prepared,
        task: &Task,
        compiled: Option<&compute::ComputeCode>,
        timed: bool,
    ) -> Result<(), String> {
        let fork = &self.region;
        let buffers = &self.private;
        let states = self.images.jobs.get(self.slots.len());
        let slots = &mut self.slots;
        let operands = fork
            .operands
            .get(slots.len())
            .filter(|ids| ids.len() == task.uses.len())
            .ok_or("missing native operand map")?;
        let bindings = || task.uses.iter().zip(operands);
        let d = &lane.device;
        let grid = match kernel.grid {
            Grid::Direct(n) => NativeGrid::Direct(n),
            Grid::Indirect { buffer, offset } => {
                let (_, key) = bindings()
                    .find(|(u, key)| {
                        u.access == Access::Indirect
                            && u.resource == buffer
                            && u.range.start == offset
                            && fork.indirect.contains(key)
                    })
                    .ok_or("missing native grid validation")?;
                NativeGrid::Indirect(
                    buffers
                        .get(key)
                        .ok_or("missing native grid")?
                        .buffer()?
                        .clone(),
                )
            }
        };
        let mut shader = None;
        let views = if kernel.pipeline.is_none() {
            let mut program = Native::bind(task, buffers, states, fork, operands, lane)?;
            let views = std::mem::take(&mut program.views);
            shader = Some(program);
            views
        } else {
            let mut views = Vec::with_capacity(1 + kernel.inputs.len());
            let (_, output) = bindings()
                .find(|(u, _)| u.access.writes() && u.resource == kernel.output)
                .ok_or("missing native writer")?;
            let b = buffers
                .get(output)
                .ok_or("missing private output")?
                .buffer()?;
            views.push(View::Buffer(
                b.clone(),
                if kernel.in_place {
                    Access::StorageReadWrite
                } else {
                    Access::StorageWrite
                },
            ));
            for (_, key) in bindings().filter(|(u, _)| u.access == Access::StorageRead) {
                let b = buffers.get(key).ok_or("missing private input")?.buffer()?;
                views.push(View::Buffer(b.clone(), Access::StorageRead))
            }
            views
        };
        let code = shader
            .as_ref()
            .map(|s| s.code.as_ref())
            .or(compiled)
            .ok_or("no compute IR")?;
        if let Some(native) = &lane.native {
            let words = code.spirv()?;
            if words.is_empty() {
                return Err("no SPIR-V for native dispatch".into());
            }
            if matches!(slots, Slots::Serial) {
                *slots = Slots::Vulkan(Vec::new());
            }
            if let Slots::Vulkan(v) = slots {
                let orders_storage = !task.dependencies.is_empty()
                    || views.iter().any(|v| matches!(v, View::Buffer(..)));
                v.push(crate::rdg::vulkan::Slot::new(
                    native.clone(),
                    d,
                    views,
                    words,
                    grid,
                    timed,
                    crate::rdg::vulkan::Synchronization {
                        wait_for_graphics: fork.seeded()
                            || native.families().0 == native.families().1,
                        after_compute: orders_storage && fork.after_compute.contains(&v.len()),
                    },
                )?);
                return Ok(());
            }
        }
        #[cfg(target_os = "windows")]
        if let Some(native) = &lane.direct {
            if matches!(slots, Slots::Serial) {
                *slots = Slots::Dx12(Vec::new());
            }
            if let Slots::Dx12(v) = slots {
                v.push(crate::rdg::directx::Slot::new(
                    native.clone(),
                    d,
                    views,
                    code,
                    grid,
                    timed,
                )?);
                return Ok(());
            }
        }
        Err("no eligible compute queue".into())
    }
}
