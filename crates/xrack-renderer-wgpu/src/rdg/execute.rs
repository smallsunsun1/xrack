//! Bind logical versions to pooled wgpu handles. Encoding never submits.
//! A worker owns its encoder, and the resulting buffers are returned in graph order.
use super::*;
use wgpu::{BufferUsages as B, BufferUses as BS, TextureUsages as T, TextureUses as TS};
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Physical {
    Buffer(wgpu::Buffer),
    Texture(wgpu::Texture),
}

pub struct Arena {
    plan: Plan,
    sealed: bool,
    pub(super) tasks: Vec<Task>,
    desc: Vec<Declaration>,
    handles: Vec<Option<Physical>>,
    offsets: Vec<u64>,
    pub(super) device: wgpu::Device,
    #[cfg(not(target_family = "wasm"))]
    costs: workers::Costs,
}

#[derive(Clone, Copy)]
pub struct Bindings<'a> {
    arena: &'a Arena,
    task: &'a Task,
}
impl<'a> Bindings<'a> {
    fn usage(&self, name: &str) -> Result<Use, String> {
        let mut matches = self
            .task
            .uses
            .iter()
            .filter(|u| self.arena.desc[u.resource.0].name == name);
        let first = matches
            .next()
            .ok_or_else(|| format!("undeclared access to {name:?} by {}", self.task.name))?;
        if matches.next().is_some() {
            return Err(format!("ambiguous binding {name:?}"));
        }
        let mut u = first.clone();
        u.range.end = u.range.end.min(self.arena.desc[u.resource.0].kind.units());
        Ok(u)
    }
    pub(crate) fn named_buffer(&self, name: &str) -> Result<&'a wgpu::Buffer, String> {
        let u = self.usage(name)?;
        if u.range != (0..self.arena.desc[u.resource.0].kind.units()) {
            return Err(format!("use storage_binding for the range of {name}"));
        }
        self.buffer(u.resource)
    }
    pub(crate) fn named_storage(&self, name: &str) -> Result<wgpu::BufferBinding<'a>, String> {
        let u = self.usage(name)?;
        self.storage_range(u.resource, u.range)
    }
    pub(crate) fn named_texture(
        &self,
        name: &str,
        dimension: wgpu::TextureViewDimension,
    ) -> Result<wgpu::TextureView, String> {
        let u = self.usage(name)?;
        if !matches!(
            u.access,
            Access::Sample | Access::StorageRead | Access::StorageWrite | Access::StorageReadWrite
        ) {
            return Err(format!("{name} is not a shader binding"));
        }
        let t = self.texture(u.resource)?;
        use wgpu::TextureViewDimension as V;
        if !matches!(dimension, V::D2 | V::D2Array | V::Cube | V::CubeArray)
            || matches!(dimension, V::Cube | V::CubeArray) && t.width() != t.height()
            || t.sample_count() != 1 && dimension != V::D2
        {
            return Err(format!("invalid feature texture dimension for {name}"));
        }
        managed::shader_view(self.arena, &u, dimension)
    }
    /// The actual registered compute program for this scheduled pass.
    /// A fused pass keeps its tail's ID but has a different shader.
    pub fn kernel(&self) -> Option<(&'a str, Grid)> {
        self.task.kernel()
    }
    pub(super) fn offset(&self, id: Resource) -> u64 {
        self.arena.offset(id)
    }
    pub fn buffer(&self, id: Resource) -> Result<&'a wgpu::Buffer, String> {
        self.check(id)?;
        if self.arena.desc[id.0].sized_binding {
            return Err("use storage_binding for a sized buffer".into());
        }
        self.arena.buffer(id)
    }
    pub fn storage_binding(&self, id: Resource) -> Result<wgpu::BufferBinding<'a>, String> {
        self.check(id)?;
        let bytes = self.arena.desc[id.0].kind.bytes();
        self.storage_range(id, 0..bytes)
    }
    /// Resolve one explicit storage interval. A whole binding cannot silently
    /// expose bytes outside the declared version or the logical slice.
    pub fn storage_range(
        &self,
        id: Resource,
        range: Range<u64>,
    ) -> Result<wgpu::BufferBinding<'a>, String> {
        self.check(id)?;
        let desc = &self.arena.desc[id.0];
        let limits = self.arena.device.limits();
        let inside = self.task.uses.iter().any(|u| {
            u.resource == id
                && matches!(
                    u.access,
                    Access::StorageRead | Access::StorageWrite | Access::StorageReadWrite
                )
                && u.range.start <= range.start
                && range.end <= u.range.end
        });
        let size = range
            .end
            .checked_sub(range.start)
            .ok_or("reversed binding interval")?;
        if !inside
            || range.end > desc.kind.bytes()
            || !range
                .start
                .is_multiple_of(u64::from(limits.min_storage_buffer_offset_alignment).max(1))
            || !size.is_multiple_of(4)
            || size == 0
            || size > limits.max_storage_buffer_binding_size
        {
            return Err(format!("invalid storage interval for {}", desc.name));
        }
        Ok(wgpu::BufferBinding {
            buffer: self.arena.buffer(id)?,
            offset: self.offset(id) + range.start,
            size: wgpu::BufferSize::new(size),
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
pub(super) fn buffer_use(a: Access) -> (B, BS) {
    match a {
        Access::Uniform => (B::UNIFORM, BS::UNIFORM),
        Access::Vertex => (B::VERTEX, BS::VERTEX),
        Access::Index => (B::INDEX, BS::INDEX),
        Access::Indirect => (B::INDIRECT, BS::INDIRECT),
        Access::CopySrc => (B::COPY_SRC, BS::COPY_SRC),
        Access::CopyDst => (B::COPY_DST, BS::COPY_DST),
        a if a.writes() => (B::STORAGE, BS::STORAGE_READ_WRITE),
        _ => (B::STORAGE, BS::STORAGE_READ_ONLY),
    }
}
pub(super) fn texture_use(a: Access) -> (T, TS) {
    match a {
        Access::CopySrc => (T::COPY_SRC, TS::COPY_SRC),
        Access::CopyDst => (T::COPY_DST, TS::COPY_DST),
        Access::DepthRead => (T::RENDER_ATTACHMENT, TS::DEPTH_STENCIL_READ),
        Access::DepthWrite | Access::DepthLoad => (T::RENDER_ATTACHMENT, TS::DEPTH_STENCIL_WRITE),
        Access::Color | Access::ColorLoad => (T::RENDER_ATTACHMENT, TS::COLOR_TARGET),
        Access::StorageReadWrite => (T::STORAGE_BINDING, TS::STORAGE_READ_WRITE),
        Access::StorageWrite | Access::Write => (T::STORAGE_BINDING, TS::STORAGE_WRITE_ONLY),
        Access::StorageRead => (T::STORAGE_BINDING, TS::STORAGE_READ_ONLY),
        _ => (T::TEXTURE_BINDING, TS::RESOURCE),
    }
}
impl Plan {
    pub(super) fn check_frame_input(&self, id: Resource) -> Result<(), String> {
        if self.lifetime(id).is_none_or(|r| {
            !r.imported
                || r.exported
                || !matches!(r.kind, Kind::Image { .. } | Kind::Attachment { .. })
        }) || self
            .passes
            .iter()
            .flat_map(|p| &p.uses)
            .any(|u| u.resource == id && u.access.writes())
        {
            return Err("offscreen frames require a live, read-only image import".into());
        }
        Ok(())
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
        Self::allocate_images(device, graph, plan, copy, BTreeMap::new(), &[])
    }

    pub(super) fn allocate_images(
        device: &wgpu::Device,
        graph: &FrameGraph,
        plan: Plan,
        copy: &[Resource],
        mut placed: BTreeMap<usize, wgpu::Texture>,
        slices: &[PlacedBuffer],
    ) -> Result<Self, String> {
        let mut usage = vec![(B::empty(), T::empty()); plan.slots.len()];
        for &id in copy {
            let slot = plan
                .lifetime(id)
                .and_then(|v| v.slot)
                .ok_or("producer needs a transient slot")?;
            if matches!(plan.slots[slot], Kind::Buffer { .. }) {
                usage[slot].0 |= B::COPY_DST | B::COPY_SRC;
            } else {
                usage[slot].1 |= T::COPY_DST | T::COPY_SRC;
            }
        }
        for p in &plan.passes {
            for u in &graph.tasks[p.index].uses {
                if let Some(slot) = plan.lifetime(u.resource).and_then(|r| r.slot) {
                    usage[slot].0 |= buffer_use(u.access).0;
                    usage[slot].1 |= texture_use(u.access).0;
                }
            }
            if let Some(Program::Shader(shader)) = &graph.tasks[p.index].program {
                for (_, life) in managed::initial_writes(&plan, p, shader) {
                    let Some(slot) = life.slot else { continue };
                    match life.kind {
                        Kind::Buffer { .. } => usage[slot].0 |= B::COPY_DST,
                        Kind::Image { format, .. } => {
                            usage[slot].1 |= managed::clear_usage(device, format);
                        }
                        Kind::Attachment { .. } | Kind::Token => {}
                    }
                }
            }
        }
        let mut packed = heap::allocate_buffers(device, slices, &usage)?;
        let mut offsets = if slices.is_empty() {
            Vec::new()
        } else {
            vec![0; plan.slots.len()]
        };
        let sealed = !placed.is_empty() || !slices.is_empty();
        let mut physical = Vec::new();
        for (&kind, (buf, tex)) in plan.slots.iter().zip(usage) {
            let limits = device.limits();
            if let Some((buffer, offset)) = packed.remove(&physical.len()) {
                if !matches!(kind,Kind::Buffer{bytes} if bytes<=buffer.size().saturating_sub(offset))
                    || !buffer.usage().contains(buf)
                {
                    return Err("invalid placed buffer slot".into());
                }
                offsets[physical.len()] = offset;
                physical.push(Physical::Buffer(buffer));
                continue;
            }
            if let Some(texture) = placed.remove(&physical.len()) {
                if !texture.usage().contains(tex) {
                    return Err("missing native image usage".into());
                }
                physical.push(Physical::Texture(texture));
                continue;
            }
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
                Kind::Attachment {
                    size: [width, height],
                    format,
                    samples,
                } => {
                    let features = format.guaranteed_format_features(device.features());
                    let usage = tex | T::RENDER_ATTACHMENT;
                    if width.max(height) > limits.max_texture_dimension_2d
                        || !features.flags.sample_count_supported(samples)
                        || !features.allowed_usages.contains(usage)
                    {
                        return Err(format!("unsupported transient attachment {kind:?}"));
                    }
                    Physical::Texture(device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("XRG transient attachment"),
                        size: wgpu::Extent3d {
                            width,
                            height,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: samples,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage,
                        view_formats: &[],
                    }))
                }
                Kind::Token => return Err("cannot allocate a control token".into()),
            })
        }
        let handles = plan
            .resources
            .iter()
            .map(|r| r.as_ref()?.slot.map(|s| physical[s].clone()))
            .collect();
        Ok(Self {
            #[cfg(not(target_family = "wasm"))]
            costs: workers::Costs::new(plan.passes.len()),
            plan,
            sealed,
            handles,
            offsets,
            desc: graph.resources.clone(),
            tasks: graph.tasks.clone(),
            device: device.clone(),
        })
    }
    pub(super) fn bind_placed(
        &mut self,
        images: &BTreeMap<usize, wgpu::Texture>,
    ) -> Result<Vec<Resource>, String> {
        let mut changed = Vec::new();
        for life in self.plan.resources.iter().flatten() {
            if let Some(image) = life.slot.and_then(|slot| images.get(&slot)) {
                if !self.sealed || life.imported || life.exported || self.desc[life.id.0].dedicated
                {
                    return Err("cannot replace a visible image".into());
                }
                changed.push(life.id);
                self.handles[life.id.0] = Some(Physical::Texture(image.clone()));
            }
        }
        Ok(changed)
    }
    pub(super) fn declarations(&self) -> FrameGraph {
        FrameGraph {
            resources: self.desc.clone(),
            tasks: self.tasks.clone(),
        }
    }
    pub fn plan(&self) -> &Plan {
        &self.plan
    }
    /// Preserve the exact allocation partition of a retained executor.
    /// Slot numbering may change. Backing handles and offsets may not.
    pub(super) fn rebind_schedule(&self, plan: Plan, copies: &[Resource]) -> Result<Self, String> {
        if self.sealed
            || !self.offsets.is_empty()
            || self.plan.slots.len() != plan.slots.len()
            || self.plan.resources.len() != plan.resources.len()
        {
            return Err("schedule changes the retained storage layout".into());
        }
        let mut forward = vec![None; plan.slots.len()];
        let mut inverse = forward.clone();
        for (old, new) in self.plan.resources.iter().zip(&plan.resources) {
            match (old, new) {
                (None, None) => continue,
                (Some(a), Some(b))
                    if a.id == b.id
                        && a.kind == b.kind
                        && a.imported == b.imported
                        && a.residency == b.residency
                        && a.exported == b.exported =>
                {
                    match (a.slot, b.slot) {
                        (None, None) => continue,
                        (Some(i), Some(j))
                            if self.plan.slots[i] == plan.slots[j]
                                && forward[i].replace(j).is_none_or(|k| k == j)
                                && inverse[j].replace(i).is_none_or(|k| k == i) => {}
                        _ => return Err("schedule changes the retained alias partition".into()),
                    }
                }
                _ => return Err("schedule changes live resources".into()),
            }
        }
        for &id in copies {
            if !match self.handles.get(id.0).and_then(Option::as_ref) {
                Some(Physical::Buffer(b)) => b.usage().contains(B::COPY_SRC | B::COPY_DST),
                Some(Physical::Texture(t)) => t.usage().contains(T::COPY_SRC | T::COPY_DST),
                None => false,
            } {
                return Err("retained resource lacks transfer usage".into());
            }
        }
        Ok(Self {
            #[cfg(not(target_family = "wasm"))]
            costs: workers::Costs::new(plan.passes.len()),
            plan,
            sealed: self.sealed,
            handles: self.handles.clone(),
            offsets: Vec::new(),
            desc: self.desc.clone(),
            tasks: self.tasks.clone(),
            device: self.device.clone(),
        })
    }
    /// A different alias partition needs fresh private placement. Keep
    /// every caller-visible handle, including earlier users of an exported
    /// slot. Validate the new slot's full usage union before installation.
    pub(super) fn preserve_visible(&mut self, previous: &Self) -> Result<(), String> {
        let mut exports = BTreeMap::new();
        for (desc, handle) in previous.desc.iter().zip(&previous.handles) {
            if desc.imported {
                if let Some(handle) = handle {
                    self.bind(desc.id, handle.clone())?;
                }
                continue;
            }
            if !desc.exported || desc.kind == Kind::Token {
                continue;
            }
            let old = handle.as_ref().ok_or("missing retained output")?;
            let slot = self
                .plan
                .lifetime(desc.id)
                .and_then(|r| r.slot)
                .ok_or("missing output slot")?;
            let new = self.handles[desc.id.0]
                .as_ref()
                .ok_or("unbound output slot")?;
            let valid = match (old, new) {
                (Physical::Texture(a), Physical::Texture(b)) => {
                    a.size() == b.size()
                        && a.format() == b.format()
                        && a.sample_count() == b.sample_count()
                        && a.mip_level_count() == b.mip_level_count()
                        && a.usage().contains(b.usage())
                }
                (Physical::Buffer(a), Physical::Buffer(b)) => {
                    a.size() == b.size() && a.usage().contains(b.usage())
                }
                _ => false,
            };
            if !valid
                || self.offset(desc.id) != 0
                || previous.offset(desc.id) != 0
                || exports.insert(slot, old.clone()).is_some()
            {
                return Err("incompatible retained export".into());
            }
        }
        for life in self.plan.resources.iter().flatten() {
            if let Some(handle) = life.slot.and_then(|i| exports.get(&i)) {
                self.handles[life.id.0] = Some(handle.clone());
            }
        }
        Ok(())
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
            .plan
            .passes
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
    pub(super) fn release_image(&mut self, id: Resource) {
        if self
            .desc
            .get(id.0)
            .is_some_and(|d| d.id == id && d.imported)
            && matches!(self.handles.get(id.0), Some(Some(Physical::Texture(_))))
        {
            self.handles[id.0] = None;
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn release_import(&mut self, id: Resource) {
        if self
            .desc
            .get(id.0)
            .is_some_and(|d| d.id == id && d.imported)
        {
            self.handles[id.0] = None;
        }
    }
    pub(super) fn offset(&self, id: Resource) -> u64 {
        if self.offsets.is_empty() {
            return 0;
        }
        self.plan
            .lifetime(id)
            .and_then(|r| r.slot)
            .map_or(0, |i| self.offsets[i])
    }
    pub(super) fn byte_count(&self, id: Resource) -> Result<u64, String> {
        self.plan
            .lifetime(id)
            .map(|r| r.bytes)
            .ok_or_else(|| "missing buffer lifetime".into())
    }
    pub(super) fn subrange(&self, u: &Use) -> Range<u64> {
        let offset = self.offset(u.resource);
        offset + u.range.start..offset + u.range.end.min(self.desc[u.resource.0].kind.bytes())
    }
    pub(super) fn shader_binding(&self, id: Resource) -> Result<wgpu::BindingResource<'_>, String> {
        Ok(wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: self.buffer(id)?,
            offset: self.offset(id),
            size: wgpu::BufferSize::new(self.byte_count(id)?),
        }))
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
    pub(super) fn begin_inline(
        &self,
        p: &Scheduled,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Result<Bindings<'_>, String> {
        if self.sealed {
            return Err("placed resources require managed submission".into());
        }
        self.transitions(p, encoder)?;
        Ok(Bindings {
            arena: self,
            task: &self.tasks[p.index],
        })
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
        if self.sealed {
            return Err("placed resources require managed submission".into());
        }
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
    /// Zero selects an automatic worker count from the smoothed CPU costs.
    /// Nonzero counts cap the number of contiguous recording ranges.
    #[cfg(not(target_family = "wasm"))]
    pub fn recording_ranges(&self, workers: usize) -> Vec<std::ops::Range<usize>> {
        self.costs.ranges(workers)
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
        if self.sealed {
            return Err("placed resources require managed submission".into());
        }
        let schedule = self.costs.schedule(workers);
        let ranges = &schedule.ranges;
        let start = std::time::Instant::now();
        let trace = workers::Timeline::new(start, ranges.len());
        let buffers = workers::prepare_parallel(ranges.len(), |index| {
            let _span = trace.as_ref().map(|t| t.begin(index));
            let range = ranges[index].clone();
            let mut encoder = self.device.create_command_encoder(&Default::default());
            for position in range {
                let start = std::time::Instant::now();
                let p = &self.plan.passes[position];
                self.transitions(p, &mut encoder)?;
                record(
                    p,
                    Bindings {
                        arena: self,
                        task: &self.tasks[p.index],
                    },
                    &mut encoder,
                )?;
                self.costs.observe(
                    position,
                    start.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64,
                );
            }
            Ok(encoder.finish())
        })?;
        let elapsed_ns = start.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64;
        self.costs.finish(&schedule, elapsed_ns);
        if let Some(trace) = trace {
            trace
                .bind(self.plan(), |i| {
                    self.plan().passes[ranges[i].clone()]
                        .iter()
                        .map(|p| p.index)
                        .collect()
                })
                .report(
                    "recording",
                    "command encoders",
                    |i| [ranges[i].start, ranges[i].end],
                    &[],
                );
        }
        Ok(buffers)
    }
}
