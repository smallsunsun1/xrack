use super::*;

/// A graphics submission only waits on the producers first used here.
pub(in crate::rdg) struct Join {
    pub slots: Vec<usize>,
    pub buffers: Vec<wgpu::CommandBuffer>,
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
        size: u64,
        words: &[u32],
        spec: ProducerSpec<'_>,
        timed: bool,
        seeded: bool,
        sizes: &[u64],
    ) -> Result<(), String> {
        let d = &lane.device;
        let inputs: std::sync::Arc<[wgpu::Buffer]> = sizes
            .iter()
            .map(|&size| {
                d.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("RDG compute input snapshot"),
                    size,
                    mapped_at_creation: false,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                })
            })
            .collect();
        let buffer = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("RDG private producer slot"),
            size,
            mapped_at_creation: false,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
        });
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
                    seeded,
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
        d: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
    ) -> Option<wgpu::BindGroup> {
        match self {
            Self::Serial => None,
            Self::Vulkan(v) => Some(v.first()?.read_group(d, layout)),
            #[cfg(target_os = "windows")]
            Self::Dx12(v) => Some(v.first()?.read_group(d, layout)),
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
    pub fn inputs(
        &self,
        enc: &mut wgpu::CommandEncoder,
        arena: &Arena,
        ids: &[Resource],
    ) -> Result<(), String> {
        let snapshots = match self {
            Self::Serial => return Err("missing compute input snapshots".into()),
            Self::Vulkan(v) => &v[0].inputs,
            #[cfg(target_os = "windows")]
            Self::Dx12(v) => &v[0].inputs,
        };
        if ids.len() != snapshots.len() || !self.available() {
            return Err("invalid compute fork".into());
        }
        for (&id, dst) in ids.iter().zip(snapshots.iter()) {
            let src = arena.buffer(id)?;
            if src.size() != dst.size() || !src.usage().contains(wgpu::BufferUsages::COPY_SRC) {
                return Err("invalid compute snapshot source".into());
            }
            enc.copy_buffer_to_buffer(src, 0, dst, 0, dst.size());
        }
        Ok(())
    }
    pub fn seed(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        src: &wgpu::Buffer,
    ) -> Result<(), String> {
        match self {
            Self::Serial => Err("no private input slot".into()),
            Self::Vulkan(v) => v[0].seed(encoder, src),
            #[cfg(target_os = "windows")]
            Self::Dx12(v) => v[0].seed(encoder, src),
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
