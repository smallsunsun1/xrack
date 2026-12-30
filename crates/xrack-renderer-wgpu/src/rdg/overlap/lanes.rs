use super::*;

/// Private, device-owned buffers never escape the executor. All declarations
/// for one resource point to the same allocation, even across linked regions.
pub(super) fn storage(
    device: &wgpu::Device,
    fork: &schedule::Fork,
    allow: bool,
) -> BTreeMap<Resource, wgpu::Buffer> {
    if !allow {
        return BTreeMap::new();
    }
    let physical = fork
        .sizes
        .iter()
        .map(|&size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("RDG private compute slot"),
                size,
                mapped_at_creation: false,
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
            })
        })
        .collect::<Vec<_>>();
    fork.slots
        .iter()
        .map(|(&id, &slot)| (id, physical[slot].clone()))
        .collect()
}

pub(super) fn upload(
    enc: &mut wgpu::CommandEncoder,
    arena: &Arena,
    buffers: &BTreeMap<Resource, wgpu::Buffer>,
    fork: &schedule::Fork,
    transfers: &BTreeMap<usize, pixels::Copy>,
) -> Result<(), String> {
    for &id in &fork.snapshots {
        if let Some(index) = fork.image_sources.get(&id) {
            let transfer = transfers.get(index).ok_or("missing pixel upload")?;
            transfer.record(
                arena,
                enc,
                Some(buffers.get(&id).ok_or("missing input snapshot")?),
            )?;
            continue;
        }
        let src = arena.buffer(id)?;
        let dst = buffers.get(&id).ok_or("missing compute snapshot")?;
        if src.size() != dst.size() || !src.usage().contains(wgpu::BufferUsages::COPY_SRC) {
            return Err("invalid compute snapshot source".into());
        }
        enc.copy_buffer_to_buffer(src, 0, dst, 0, dst.size());
    }
    Ok(())
}

/// A graphics submission only waits on the producers first used here.
pub(in crate::rdg) struct Join {
    pub slots: Vec<usize>,
    pub buffers: Vec<wgpu::CommandBuffer>,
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
    pub fn add(
        &mut self,
        lane: &ComputeLane,
        buffers: &BTreeMap<Resource, wgpu::Buffer>,
        kernel: &Prepared,
        words: &[u32],
        spec: ProducerSpec<'_>,
        timed: bool,
        fork: &schedule::Fork,
    ) -> Result<(), String> {
        let d = &lane.device;
        let inputs = kernel
            .inputs
            .iter()
            .map(|r| buffers.get(r).cloned().ok_or("missing private input"))
            .collect::<Result<std::sync::Arc<[_]>, _>>()?;
        let buffer = buffers
            .get(&kernel.output)
            .ok_or("missing private output")?
            .clone();
        let seeded = kernel.in_place;
        if let Some(native) = &lane.native
            && !words.is_empty()
        {
            if matches!(self, Self::Serial) {
                *self = Self::Vulkan(Vec::new());
            }
            if let Self::Vulkan(v) = self {
                v.push(crate::rdg::vulkan::Slot::new(
                    native.clone(),
                    d,
                    &lane.queue,
                    buffer,
                    words,
                    spec.groups,
                    timed,
                    crate::rdg::vulkan::Synchronization {
                        preserve: seeded,
                        wait_for_graphics: fork.seeded(),
                        after_compute: fork.after_compute.contains(&v.len()),
                    },
                    inputs,
                )?);
                return Ok(());
            }
        }
        #[cfg(target_os = "windows")]
        if let Some(native) = &lane.direct {
            if matches!(self, Self::Serial) {
                *self = Self::Dx12(Vec::new());
            }
            if let Self::Dx12(v) = self {
                v.push(crate::rdg::directx::Slot::new(
                    native.clone(),
                    d,
                    &lane.queue,
                    buffer,
                    spec.wgsl,
                    spec.groups,
                    timed,
                    seeded,
                    inputs,
                )?);
                return Ok(());
            }
        }
        Err("no eligible compute queue".into())
    }
    pub fn read_group(
        &self,
        slot: usize,
        d: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
    ) -> Option<wgpu::BindGroup> {
        match self {
            Self::Serial => None,
            Self::Vulkan(v) => Some(v.get(slot)?.read_group(d, layout)),
            #[cfg(target_os = "windows")]
            Self::Dx12(v) => Some(v.get(slot)?.read_group(d, layout)),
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
    pub fn copy(
        &self,
        i: usize,
        encoder: &mut wgpu::CommandEncoder,
        out: &wgpu::Buffer,
    ) -> Result<(), String> {
        match self {
            Self::Serial => Err("missing private queue storage".into()),
            Self::Vulkan(v) => v[i].copy(encoder, out),
            #[cfg(target_os = "windows")]
            Self::Dx12(v) => v[i].copy(encoder, out),
        }
    }
    pub fn submit(
        &mut self,
        q: &wgpu::Queue,
        prelude: Vec<wgpu::CommandBuffer>,
        prefix: wgpu::CommandBuffer,
        joins: Vec<Join>,
        stamp: Option<mpsc::SyncSender<Option<[u64; 3]>>>,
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
