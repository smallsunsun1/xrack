//! Bind logical versions to pooled wgpu handles. Encoding never submits.
//! A worker owns its encoder, and the resulting buffers are returned in graph order.
use super::*;
use wgpu::{BufferUsages as B, BufferUses as BS, TextureUsages as T, TextureUses as TS};
#[derive(Clone, Debug, PartialEq)]
enum Physical {
    Buffer(wgpu::Buffer),
    Texture(wgpu::Texture),
}

pub struct Arena {
    plan: Plan,
    tasks: Vec<Task>,
    desc: Vec<Declaration>,
    handles: Vec<Option<Physical>>,
    device: wgpu::Device,
}

pub struct Bindings<'a> {
    arena: &'a Arena,
    task: &'a Task,
}
impl<'a> Bindings<'a> {
    pub fn buffer(&self, id: Resource) -> Result<&'a wgpu::Buffer, String> {
        self.check(id)?;
        if self.arena.desc[id.0].sized_binding {
            return Err("use storage_binding for a sized buffer".into());
        }
        self.arena.buffer(id)
    }
    pub fn storage_binding(&self, id: Resource) -> Result<wgpu::BufferBinding<'a>, String> {
        self.check(id)?;
        let buffer = self.arena.buffer(id)?;
        Ok(wgpu::BufferBinding {
            buffer,
            offset: 0,
            size: wgpu::BufferSize::new(self.arena.desc[id.0].kind.bytes()),
        })
    }
    pub fn texture(&self, id: Resource) -> Result<&'a wgpu::Texture, String> {
        self.check(id)?;
        self.arena.texture(id)
    }
    fn check(&self, id: Resource) -> Result<(), String> {
        if self.task.uses.iter().any(|u| u.resource == id) {
            Ok(())
        } else {
            Err(format!("undeclared access by {}", self.task.name))
        }
    }
}
fn buffer_use(a: Access) -> (B, BS) {
    match a {
        Access::Uniform => (B::UNIFORM, BS::UNIFORM),
        Access::CopySrc => (B::COPY_SRC, BS::COPY_SRC),
        Access::CopyDst => (B::COPY_DST, BS::COPY_DST),
        a if a.writes() => (B::STORAGE, BS::STORAGE_READ_WRITE),
        _ => (B::STORAGE, BS::STORAGE_READ_ONLY),
    }
}
fn texture_use(a: Access) -> (T, TS) {
    match a {
        Access::CopySrc => (T::COPY_SRC, TS::COPY_SRC),
        Access::CopyDst => (T::COPY_DST, TS::COPY_DST),
        Access::Color | Access::ColorLoad => (T::RENDER_ATTACHMENT, TS::COLOR_TARGET),
        Access::StorageReadWrite => (T::STORAGE_BINDING, TS::STORAGE_READ_WRITE),
        Access::StorageWrite | Access::Write => (T::STORAGE_BINDING, TS::STORAGE_WRITE_ONLY),
        Access::StorageRead => (T::STORAGE_BINDING, TS::STORAGE_READ_ONLY),
        _ => (T::TEXTURE_BINDING, TS::RESOURCE),
    }
}
impl Arena {
    pub fn new(device: &wgpu::Device, graph: &FrameGraph) -> Result<Self, String> {
        let plan = graph.compile(false)?;
        Self::allocate(device, graph, plan)
    }

    /// Compile the memory plan and check its transient payload before making
    /// any GPU allocations. Imported handles are not charged to the arena.
    pub fn packed(
        device: &wgpu::Device,
        graph: &FrameGraph,
        limit: Option<u64>,
    ) -> Result<Self, String> {
        let plan = graph.compile_packed(false, limit)?;
        Self::allocate(device, graph, plan)
    }

    pub(super) fn allocate(
        device: &wgpu::Device,
        graph: &FrameGraph,
        plan: Plan,
    ) -> Result<Self, String> {
        Self::allocate_with_copy(device, graph, plan, &[])
    }
    fn allocate_with_copy(
        device: &wgpu::Device,
        graph: &FrameGraph,
        plan: Plan,
        copy: &[Resource],
    ) -> Result<Self, String> {
        let mut usage = vec![(B::empty(), T::empty()); plan.slots.len()];
        for &id in copy {
            let slot = plan
                .lifetime(id)
                .and_then(|v| v.slot)
                .ok_or("producer needs a transient slot")?;
            usage[slot].0 |= B::COPY_DST;
        }
        for p in &plan.passes {
            for u in &graph.tasks[p.index].uses {
                if let Some(slot) = plan.lifetime(u.resource).and_then(|r| r.slot) {
                    usage[slot].0 |= buffer_use(u.access).0;
                    usage[slot].1 |= texture_use(u.access).0;
                }
            }
        }
        let mut physical = Vec::new();
        for (&kind, (buf, tex)) in plan.slots.iter().zip(usage) {
            let limits = device.limits();
            physical.push(match kind {
                Kind::Buffer { bytes } => {
                    if bytes > limits.max_buffer_size {
                        return Err("buffer exceeds device limit".into());
                    }
                    Physical::Buffer(device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("XRG transient buffer"),
                        size: bytes,
                        usage: buf,
                        mapped_at_creation: false,
                    }))
                }
                Kind::Image {
                    size: [width, height],
                    mips,
                    layers,
                    format,
                } => {
                    let allowed = format
                        .guaranteed_format_features(device.features())
                        .allowed_usages;
                    if width.max(height) > limits.max_texture_dimension_2d
                        || layers > limits.max_texture_array_layers
                        || !allowed.contains(tex)
                        || format.is_depth_stencil_format()
                        || format.is_compressed()
                    {
                        return Err(format!("unsupported transient texture {kind:?}"));
                    }
                    Physical::Texture(device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("XRG transient image"),
                        size: wgpu::Extent3d {
                            width,
                            height,
                            depth_or_array_layers: layers,
                        },
                        mip_level_count: mips,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: tex,
                        view_formats: &[],
                    }))
                }
                Kind::Token | Kind::Attachment { .. } => {
                    return Err("cannot allocate external or token slot".into());
                }
            })
        }
        let handles = plan
            .resources
            .iter()
            .map(|r| r.as_ref()?.slot.map(|s| physical[s].clone()))
            .collect();
        Ok(Self {
            plan,
            handles,
            desc: graph.resources.clone(),
            tasks: graph.tasks.clone(),
            device: device.clone(),
        })
    }
    pub fn plan(&self) -> &Plan {
        &self.plan
    }
    pub(super) fn replace_plan(&mut self, graph: &FrameGraph, plan: Plan) -> Result<(), String> {
        self.replace_with_copy(graph, plan, &[])
    }
    pub(super) fn replace_with_copy(
        &mut self,
        graph: &FrameGraph,
        plan: Plan,
        copy: &[Resource],
    ) -> Result<(), String> {
        let mut next = Self::allocate_with_copy(&self.device, graph, plan, copy)?;
        for (desc, handle) in self.desc.iter().zip(&self.handles) {
            if desc.imported
                && let Some(handle) = handle
            {
                next.bind(desc.id, handle.clone())?;
            }
        }
        *self = next;
        Ok(())
    }
    fn bind(&mut self, id: Resource, handle: Physical) -> Result<(), String> {
        let d = self
            .desc
            .get(id.0)
            .filter(|d| d.imported && d.id == id)
            .ok_or("resource is not imported")?;
        let uses = self
            .tasks
            .iter()
            .flat_map(|p| &p.uses)
            .filter(|u| u.resource == id);
        let valid = match (&handle, d.kind) {
            (
                Physical::Texture(t),
                Kind::Attachment {
                    size,
                    format,
                    samples,
                },
            ) => {
                size == [t.width(), t.height()]
                    && t.format() == format
                    && t.sample_count() == samples
                    && t.dimension() == wgpu::TextureDimension::D2
                    && t.mip_level_count() == 1
                    && t.depth_or_array_layers() == 1
                    && uses
                        .into_iter()
                        .all(|u| t.usage().contains(texture_use(u.access).0))
            }
            (Physical::Buffer(b), Kind::Buffer { bytes }) => {
                b.size() == bytes
                    && uses
                        .into_iter()
                        .all(|u| b.usage().contains(buffer_use(u.access).0))
            }
            (
                Physical::Texture(t),
                Kind::Image {
                    size,
                    mips,
                    layers,
                    format,
                },
            ) => {
                t.format() == format
                    && t.sample_count() == 1
                    && t.dimension() == wgpu::TextureDimension::D2
                    && [t.width(), t.height()] == size
                    && t.mip_level_count() == mips
                    && t.depth_or_array_layers() == layers
                    && uses
                        .into_iter()
                        .all(|u| t.usage().contains(texture_use(u.access).0))
            }
            _ => false,
        };
        if !valid
            || self
                .handles
                .iter()
                .enumerate()
                .any(|(i, v)| i != id.0 && v.as_ref() == Some(&handle))
        {
            return Err(format!("invalid or aliased import {}", d.name));
        }
        self.handles[id.0] = Some(handle);
        Ok(())
    }
    pub fn import_buffer(&mut self, id: Resource, b: &wgpu::Buffer) -> Result<(), String> {
        self.bind(id, Physical::Buffer(b.clone()))
    }
    pub fn import_texture(&mut self, id: Resource, t: &wgpu::Texture) -> Result<(), String> {
        self.bind(id, Physical::Texture(t.clone()))
    }
    pub(super) fn buffer(&self, id: Resource) -> Result<&wgpu::Buffer, String> {
        match self.handles.get(id.0) {
            Some(Some(Physical::Buffer(b))) => Ok(b),
            _ => Err("unbound buffer".into()),
        }
    }
    pub(super) fn texture(&self, id: Resource) -> Result<&wgpu::Texture, String> {
        match self.handles.get(id.0) {
            Some(Some(Physical::Texture(t))) => Ok(t),
            _ => Err("unbound image".into()),
        }
    }
    pub fn output_buffer(&self, id: Resource) -> Option<&wgpu::Buffer> {
        self.plan.lifetime(id)?;
        self.desc
            .get(id.0)?
            .exported
            .then(|| self.buffer(id).ok())
            .flatten()
    }
    pub fn output_texture(&self, id: Resource) -> Option<&wgpu::Texture> {
        self.plan.lifetime(id)?;
        self.desc
            .get(id.0)?
            .exported
            .then(|| self.texture(id).ok())
            .flatten()
    }
    pub(super) fn storage_target(&self, cut: usize, source: Resource) -> Result<Resource, String> {
        let pass = &self.plan.passes[cut];
        let task = &self.tasks[pass.index];
        if pass.pipe != Pipe::Graphics
            || task.uses.len() != 2
            || self.desc[source.0].exported
            || self.plan.passes[cut + 1..].iter().any(|p| {
                self.tasks[p.index]
                    .uses
                    .iter()
                    .any(|u| u.resource == source)
            })
        {
            return Err("direct draw requires the sole reader of a private producer".into());
        }
        let whole = |u: &Use| {
            u.range.start == 0
                && (u.range.end == u64::MAX || u.range.end == self.desc[u.resource.0].kind.units())
        };
        if !task
            .uses
            .iter()
            .any(|u| u.resource == source && u.access == Access::StorageRead && whole(u))
        {
            return Err("expected a full read-only storage input".into());
        }
        let dst = task
            .uses
            .iter()
            .find(|u| u.access == Access::Color && whole(u))
            .ok_or("expected a single color output")?
            .resource;
        if self.desc[dst.0].imported
            || !matches!(
                self.desc[dst.0].kind,
                Kind::Image {
                    mips: 1,
                    layers: 1,
                    format: wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba16Float,
                    ..
                }
            )
        {
            return Err("expected an internal 2D RGBA8 or RGBA16F color target".into());
        }
        Ok(dst)
    }
    fn transitions(&self, p: &Scheduled, encoder: &mut wgpu::CommandEncoder) -> Result<(), String> {
        let mut buffers = Vec::new();
        let mut images = Vec::new();
        for b in &p.barriers {
            match self.desc[b.resource.0].kind {
                Kind::Token => {}
                Kind::Attachment { .. } => images.push(wgpu::TextureTransition {
                    texture: self.texture(b.resource)?,
                    selector: None,
                    state: texture_use(b.to).1,
                }),
                Kind::Buffer { .. } => {
                    // wgpu tracks whole buffers. Leave mixed ranged accesses
                    // to the actual recorded commands.
                    if p.barriers
                        .iter()
                        .filter(|x| x.resource == b.resource)
                        .count()
                        == 1
                    {
                        buffers.push(wgpu::BufferTransition {
                            buffer: self.buffer(b.resource)?,
                            state: buffer_use(b.to).1,
                        });
                    }
                }
                Kind::Image { mips, .. } => {
                    let mut start = b.range.start;
                    while start < b.range.end {
                        let n = u64::from(mips);
                        let layer = (start / n) as u32;
                        let first = (start % n) as u32;
                        let width = (b.range.end - start).min(n - u64::from(first)) as u32;
                        let selector = wgpu::wgt::TextureSelector {
                            mips: first..first + width,
                            layers: layer..layer + 1,
                        };
                        images.push(wgpu::TextureTransition {
                            texture: self.texture(b.resource)?,
                            selector: Some(selector),
                            state: texture_use(b.to).1,
                        });
                        start += u64::from(width);
                    }
                }
            }
        }
        if !buffers.is_empty() || !images.is_empty() {
            encoder.transition_resources(buffers.into_iter(), images.into_iter());
        }
        Ok(())
    }

    /// Callbacks may record only the declared accesses. Complete each declared
    /// write before returning. Do not retain handles or write through a queue.
    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        record: impl FnMut(&Scheduled, Bindings<'_>, &mut wgpu::CommandEncoder) -> Result<(), String>,
    ) -> Result<(), String> {
        self.record(&self.plan.passes, encoder, record)
    }
    pub(super) fn record(
        &self,
        passes: &[Scheduled],
        encoder: &mut wgpu::CommandEncoder,
        mut record: impl FnMut(
            &Scheduled,
            Bindings<'_>,
            &mut wgpu::CommandEncoder,
        ) -> Result<(), String>,
    ) -> Result<(), String> {
        for p in passes {
            self.transitions(p, encoder)?;
            record(
                p,
                Bindings {
                    arena: self,
                    task: &self.tasks[p.index],
                },
                encoder,
            )?;
        }
        Ok(())
    }
    /// CPU workers may record independent or dependent commands in parallel.
    /// Queue submission always preserves the validated serial dependency order.
    #[cfg(not(target_family = "wasm"))]
    pub fn record_parallel(
        &self,
        workers: usize,
        record: impl Fn(&Scheduled, Bindings<'_>, &mut wgpu::CommandEncoder) -> Result<(), String>
        + Sync,
    ) -> Result<Vec<wgpu::CommandBuffer>, String> {
        let n = self.plan.passes.len();
        if n == 0 {
            return Ok(Vec::new());
        }
        let width = n.div_ceil(workers.clamp(1, 8));
        std::thread::scope(|scope| {
            let mut jobs = Vec::new();
            for group in self.plan.passes.chunks(width) {
                let work = &record;
                jobs.push(
                    std::thread::Builder::new()
                        .name("xrack-rdg-record".into())
                        .spawn_scoped(scope, move || {
                            let mut encoder =
                                self.device.create_command_encoder(&Default::default());
                            self.record(group, &mut encoder, work)?;
                            Ok::<_, String>(encoder.finish())
                        })
                        .map_err(|e| e.to_string())?,
                );
            }
            jobs.into_iter()
                .map(|j| j.join().map_err(|_| "render graph recorder panicked")?)
                .collect()
        })
    }
}
