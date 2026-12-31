//! Deferred transfers share a single upload and a single asynchronous
//! readback allocation. Only live tasks get space. Neither uploads nor
//! copies touch the queue until the whole graph has been recorded.
use super::*;
use std::sync::{Arc, mpsc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Plane {
    extent: [u32; 2],
    mip: u32,
    layer: u32,
    aspect: wgpu::TextureAspect,
    format: wgpu::TextureFormat,
}
impl Plane {
    fn at(g: &FrameGraph, p: ImagePlane, dst: bool) -> Result<(Self, Use), String> {
        let kind = g.binding_kind(p.image)?;
        let (size, format, mips, layers) = match kind {
            Kind::Image {
                size,
                format,
                mips,
                layers,
            } => (size, format, mips, layers),
            Kind::Attachment {
                size,
                format,
                samples: 1,
            } => (size, format, 1, 1),
            _ => return Err("expected a single-sample image".into()),
        };
        if size.contains(&0)
            || p.mip >= mips
            || p.mip >= 32
            || p.layer >= layers
            || format.is_compressed()
            || (format.is_depth_stencil_format()
                && (dst
                    || !matches!(
                        format,
                        wgpu::TextureFormat::Depth32Float | wgpu::TextureFormat::Depth16Unorm
                    )))
        {
            return Err("unsupported transfer plane".into());
        }
        let unit = u64::from(p.layer) * u64::from(mips) + u64::from(p.mip);
        let access = if dst {
            Access::CopyDst
        } else {
            Access::CopySrc
        };
        let aspect = if format.is_depth_stencil_format() {
            wgpu::TextureAspect::DepthOnly
        } else {
            wgpu::TextureAspect::All
        };
        Ok((
            Self {
                extent: size.map(|x| (x >> p.mip).max(1)),
                format,
                mip: p.mip,
                layer: p.layer,
                aspect,
            },
            p.image.at(unit..unit + 1, access),
        ))
    }
    fn size(self) -> wgpu::Extent3d {
        wgpu::Extent3d {
            width: self.extent[0],
            height: self.extent[1],
            depth_or_array_layers: 1,
        }
    }
    fn image(self, t: &wgpu::Texture) -> wgpu::TexelCopyTextureInfo<'_> {
        wgpu::TexelCopyTextureInfo {
            texture: t,
            mip_level: self.mip,
            origin: wgpu::Origin3d {
                x: 0,
                y: 0,
                z: self.layer,
            },
            aspect: self.aspect,
        }
    }
    fn layout(self) -> Result<Rows, String> {
        let pixel = self
            .format
            .block_copy_size(Some(self.aspect))
            .ok_or("unsupported transfer aspect")?;
        let bytes = self.extent[0]
            .checked_mul(pixel)
            .ok_or("transfer row overflow")?;
        let stride = bytes
            .checked_next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            .ok_or("transfer alignment overflow")?;
        Ok(Rows {
            bytes,
            stride,
            count: self.extent[1],
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Rows {
    bytes: u32,
    stride: u32,
    count: u32,
}
impl Rows {
    fn len(self) -> u64 {
        u64::from(self.count) * u64::from(self.bytes)
    }
    fn padded(self) -> u64 {
        u64::from(self.count) * u64::from(self.stride)
    }
    fn at(self, offset: u64) -> wgpu::TexelCopyBufferLayout {
        wgpu::TexelCopyBufferLayout {
            offset,
            bytes_per_row: Some(self.stride),
            rows_per_image: Some(self.count),
        }
    }
    fn flat(size: u64) -> Result<Self, String> {
        let bytes = u32::try_from(size).map_err(|_| "transfer exceeds 32-bit row size")?;
        Ok(Self {
            bytes,
            stride: bytes,
            count: 1,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Payload {
    Data(Arc<[u8]>),
    Fill(u8),
}
impl std::hash::Hash for Payload {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        // Contents can change without invalidating the compiled plan.
        std::hash::Hash::hash(&std::mem::discriminant(self), h);
        if let Self::Data(data) = self {
            std::hash::Hash::hash(&data.len(), h)
        }
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
enum Op {
    Upload(Option<Plane>, Rows, Payload),
    Download(Option<Plane>, Rows),
    CopyBuffer(u64),
    CopyImage(Plane, Plane),
    Clear(u64),
    Transition,
}
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(super) struct Transfer(Op);
impl Transfer {
    pub fn download_size(&self) -> Option<u64> {
        if let Op::Download(_, rows) = &self.0 {
            Some(rows.len())
        } else {
            None
        }
    }
    pub fn direct_upload(&self) -> bool {
        matches!(self.0, Op::Upload(_, _, Payload::Data(_)))
    }
    pub fn direct_read(&self) -> bool {
        matches!(
            self.0,
            Op::Download(..) | Op::CopyBuffer(_) | Op::CopyImage(..)
        )
    }
    pub fn is_final(&self) -> bool {
        matches!(self.0, Op::Transition)
    }
}
impl FrameGraph {
    pub(super) fn binding_kind(&self, id: Resource) -> Result<Kind, String> {
        self.resources
            .get(id.0)
            .filter(|r| r.id == id)
            .map(|r| r.kind)
            .ok_or_else(|| "foreign graph resource".to_string())
    }
    fn transfer_range(
        &self,
        id: Resource,
        start: u64,
        len: u64,
        access: Access,
    ) -> Result<Use, String> {
        let Kind::Buffer { bytes } = self.binding_kind(id)? else {
            return Err("expected transfer buffer".into());
        };
        let end = start.checked_add(len).ok_or("transfer address overflow")?;
        if !start.is_multiple_of(4)
            || !len.is_multiple_of(4)
            || len == 0
            || end > bytes
            || self.resources[id.0].sized_binding
        {
            return Err("invalid, unaligned or private transfer range".into());
        }
        Ok(id.at(start..end, access))
    }
    fn transfer<const N: usize>(
        &mut self,
        name: impl Into<String>,
        op: Op,
        uses: [Use; N],
        keep: bool,
    ) -> usize {
        let i = self.pass(name, Pipe::Copy, uses, keep);
        self.tasks[i].program = Some(Program::Transfer(Transfer(op)));
        i
    }
    /// Initial bytes are retained by the declaration. A live upload is ordered
    /// like an ordinary copy and can also appear between two shader invocations.
    pub fn upload_buffer(
        &mut self,
        name: impl Into<String>,
        dst: Resource,
        offset: u64,
        data: impl Into<Arc<[u8]>>,
    ) -> Result<usize, String> {
        let data = data.into();
        let size = data.len() as u64;
        let target = self.transfer_range(dst, offset, size, Access::CopyDst)?;
        Ok(self.transfer(
            name,
            Op::Upload(None, Rows::flat(size)?, Payload::Data(data)),
            [target],
            false,
        ))
    }
    pub fn upload_image(
        &mut self,
        name: impl Into<String>,
        dst: ImagePlane,
        data: impl Into<Arc<[u8]>>,
    ) -> Result<usize, String> {
        let data = data.into();
        let (plane, target) = Plane::at(self, dst, true)?;
        let rows = plane.layout()?;
        if data.len() as u64 != rows.len() {
            return Err("expected tightly packed plane bytes".into());
        }
        Ok(self.transfer(
            name,
            Op::Upload(Some(plane), rows, Payload::Data(data)),
            [target],
            false,
        ))
    }
    pub(super) fn poison(&mut self, u: &Use, byte: u8) -> Result<Option<usize>, String> {
        let id = u.resource;
        let desc = &self.resources[id.0];
        if desc.imported || desc.sized_binding {
            return Ok(None);
        }
        let (plane, rows, dst) = match desc.kind {
            Kind::Buffer { bytes } => {
                let len = u.range.end.min(bytes) - u.range.start;
                (
                    None,
                    Rows::flat(len)?,
                    self.transfer_range(id, u.range.start, len, Access::CopyDst)?,
                )
            }
            Kind::Image { mips, .. } if u.range.end.min(desc.kind.units()) == u.range.start + 1 => {
                let (plane, dst) = Plane::at(
                    self,
                    id.plane(
                        (u.range.start % u64::from(mips)) as u32,
                        (u.range.start / u64::from(mips)) as u32,
                    ),
                    true,
                )?;
                (Some(plane), plane.layout()?, dst)
            }
            _ => return Ok(None),
        };
        Ok(Some(self.transfer(
            "debug fill",
            Op::Upload(plane, rows, Payload::Fill(byte)),
            [dst],
            false,
        )))
    }

    pub fn clear_buffer(
        &mut self,
        name: impl Into<String>,
        dst: Resource,
        range: Range<u64>,
    ) -> Result<usize, String> {
        let bytes = range.end.saturating_sub(range.start);
        let target = self.transfer_range(dst, range.start, bytes, Access::CopyDst)?;
        Ok(self.transfer(name, Op::Clear(bytes), [target], false))
    }
    pub fn copy_buffer(
        &mut self,
        name: impl Into<String>,
        src: Resource,
        range: Range<u64>,
        dst: Resource,
        to: u64,
    ) -> Result<usize, String> {
        if src == dst {
            return Err("a buffer copy needs distinct resources".into());
        }
        let size = range.end.saturating_sub(range.start);
        let from = self.transfer_range(src, range.start, size, Access::CopySrc)?;
        let target = self.transfer_range(dst, to, size, Access::CopyDst)?;
        Ok(self.transfer(name, Op::CopyBuffer(size), [from, target], false))
    }
    pub fn copy_image(
        &mut self,
        name: impl Into<String>,
        src: ImagePlane,
        dst: ImagePlane,
    ) -> Result<usize, String> {
        let (a, from) = Plane::at(self, src, false)?;
        let (b, to) = Plane::at(self, dst, true)?;
        if src.image == dst.image || a.extent != b.extent || a.format != b.format {
            return Err("expected separate compatible transfer planes".into());
        }
        Ok(self.transfer(name, Op::CopyImage(a, b), [from, to], false))
    }
    /// Return a pass index for looking up tightly packed results in Downloads.
    pub fn read_buffer(
        &mut self,
        name: impl Into<String>,
        src: Resource,
        range: Range<u64>,
    ) -> Result<usize, String> {
        let size = range.end.saturating_sub(range.start);
        let data = self.transfer_range(src, range.start, size, Access::CopySrc)?;
        Ok(self.transfer(name, Op::Download(None, Rows::flat(size)?), [data], true))
    }
    pub fn read_image(
        &mut self,
        name: impl Into<String>,
        src: ImagePlane,
    ) -> Result<usize, String> {
        let (p, from) = Plane::at(self, src, false)?;
        Ok(self.transfer(name, Op::Download(Some(p), p.layout()?), [from], true))
    }
    /// Publish a version in the requested read layout. Export pins it to
    /// the end of the submission, including when there is no shader reader.
    pub fn export_as(&mut self, id: Resource, access: Access) -> Result<usize, String> {
        let kind = self.binding_kind(id)?;
        let valid = match kind {
            Kind::Token => false,
            Kind::Buffer { .. } => matches!(
                access,
                Access::CopySrc
                    | Access::Uniform
                    | Access::StorageRead
                    | Access::Vertex
                    | Access::Index
                    | Access::Indirect
            ),
            Kind::Image { format, .. } | Kind::Attachment { format, .. } => match access {
                Access::Sample => true,
                Access::CopySrc => !matches!(kind,Kind::Attachment{samples,..} if samples>1),
                Access::DepthRead => format.is_depth_stencil_format(),
                Access::StorageRead => {
                    matches!(kind, Kind::Image { .. }) && !format.is_depth_stencil_format()
                }
                _ => false,
            },
        };
        if !valid {
            return Err("invalid final resource state".into());
        }
        self.export(id)?;
        let i = self.pass("external access", Pipe::Graphics, [id.all(access)], true);
        self.tasks[i].program = Some(Program::Transfer(Transfer(Op::Transition)));
        Ok(i)
    }
}

#[derive(Clone)]
struct Chunk {
    offset: u64,
    rows: Rows,
}
impl Chunk {
    fn allocate(cursor: &mut u64, rows: Rows, limit: u64) -> Result<Self, String> {
        // Padding also keeps every uncompressed texture block aligned.
        let offset = cursor
            .checked_next_multiple_of(16)
            .ok_or("staging range overflow")?;
        *cursor = offset
            .checked_add(rows.padded())
            .filter(|&b| b <= limit && b <= isize::MAX as u64)
            .ok_or("staging exceeds device limits")?;
        Ok(Self { offset, rows })
    }
    fn range(&self) -> Range<usize> {
        self.offset as usize..(self.offset + self.rows.padded()) as usize
    }
    fn write(&self, dst: &mut wgpu::BufferViewMut, data: &[u8]) {
        if self.rows.bytes == self.rows.stride {
            dst.slice(self.range()).copy_from_slice(data);
            return;
        }
        for (i, row) in data.chunks_exact(self.rows.bytes as usize).enumerate() {
            let start = self.offset as usize + i * self.rows.stride as usize;
            dst.slice(start..start + row.len()).copy_from_slice(row);
        }
    }
    fn collect(&self, src: &[u8]) -> Vec<u8> {
        let mut data = Vec::with_capacity(self.rows.len() as usize);
        for row in src[self.range()].chunks_exact(self.rows.stride as usize) {
            data.extend_from_slice(&row[..self.rows.bytes as usize]);
        }
        data
    }
}
#[derive(Default)]
pub(super) struct Transfers {
    ops: BTreeMap<usize, Op>,
    forwarded: BTreeMap<usize, (Physical, u64)>,
    writes: BTreeMap<usize, Chunk>,
    reads: BTreeMap<usize, Chunk>,
    upload_size: u64,
    download_size: u64,
    staging: Option<wgpu::Buffer>,
    dirty: bool,
}
impl Transfers {
    pub fn new(device: &wgpu::Device, graph: &FrameGraph, plan: &Plan) -> Result<Self, String> {
        let prefix = managed::clear_prefix(device, graph, plan)?;
        let mut t = Self {
            upload_size: prefix,
            dirty: prefix != 0,
            ..Self::default()
        };
        let limit = device.limits().max_buffer_size;
        if prefix > limit {
            return Err("storage clear exceeds device limits".into());
        }
        for p in &plan.passes {
            if let Some(Program::Transfer(Transfer(op))) = &graph.tasks[p.index].program {
                match op {
                    Op::Upload(_, rows, _) => {
                        t.writes
                            .insert(p.index, Chunk::allocate(&mut t.upload_size, *rows, limit)?);
                        t.dirty = true;
                    }
                    Op::Download(_, rows) => {
                        t.reads.insert(
                            p.index,
                            Chunk::allocate(&mut t.download_size, *rows, limit)?,
                        );
                    }
                    _ => {}
                }
                t.ops.insert(p.index, op.clone());
            }
        }
        Ok(t)
    }
    pub fn sizes(&self) -> (u64, u64) {
        (self.upload_size, self.download_size)
    }
    // Upload chunks start after the zero-initialized prefix. Use one row
    // per copy so an odd texture width needs no extra pitch alignment.
    pub(super) fn clear_plane(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        image: &wgpu::Texture,
        plane: u64,
    ) -> Result<(), String> {
        let buffer = self.staging.as_ref().ok_or("missing storage clear row")?;
        let mips = u64::from(image.mip_level_count());
        let mip = (plane % mips) as u32;
        let mut dst = image.as_image_copy();
        dst.mip_level = mip;
        dst.origin.z = (plane / mips) as u32;
        let row = wgpu::Extent3d {
            width: (image.width() >> mip).max(1),
            height: 1,
            depth_or_array_layers: 1,
        };
        for y in 0..(image.height() >> mip).max(1) {
            dst.origin.y = y;
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer,
                    layout: Default::default(),
                },
                dst,
                row,
            );
        }
        Ok(())
    }
    pub fn capture_uploads(&self, graph: &mut FrameGraph) -> Result<(), String> {
        for (&id, op) in &self.ops {
            if let Op::Upload(..) = op {
                let Some(Program::Transfer(t)) = &mut graph.tasks[id].program else {
                    return Err("missing managed upload".into());
                };
                t.0 = op.clone();
            }
        }
        Ok(())
    }
    pub fn copy_uploads(&mut self, prior: &Self) -> Result<(), String> {
        for (&pass, op) in &prior.ops {
            if let Op::Upload(_, _, Payload::Data(bytes)) = op {
                self.update(pass, bytes.clone())?;
            }
        }
        Ok(())
    }
    pub fn update(&mut self, pass: usize, bytes: Arc<[u8]>) -> Result<(), String> {
        let Some(Op::Upload(_, rows, payload)) = self.ops.get_mut(&pass) else {
            return Err("unknown or culled upload".into());
        };
        if rows.len() != bytes.len() as u64 {
            return Err("changed upload extent".into());
        }
        if !matches!(payload,Payload::Data(old) if Arc::ptr_eq(old,&bytes)) {
            self.dirty = true;
            *payload = Payload::Data(bytes);
        }
        Ok(())
    }
    pub fn begin(&mut self, d: &wgpu::Device) -> Result<Option<wgpu::Buffer>, String> {
        if self.dirty {
            let staging = d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("RDG batched upload"),
                size: self.upload_size,
                usage: wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: true,
            });
            {
                let mut bytes = staging
                    .slice(..)
                    .get_mapped_range_mut()
                    .map_err(|e| e.to_string())?;
                for (&pass, part) in &self.writes {
                    let Some(Op::Upload(_, _, data)) = self.ops.get(&pass) else {
                        return Err("lost staged upload".into());
                    };
                    match data {
                        Payload::Data(data) => part.write(&mut bytes, data),
                        Payload::Fill(value) => {
                            let chunk = [*value; 4096];
                            let range = part.range();
                            for start in range.clone().step_by(chunk.len()) {
                                let n = (range.end - start).min(chunk.len());
                                bytes.slice(start..start + n).copy_from_slice(&chunk[..n]);
                            }
                        }
                    }
                }
            }
            staging.unmap();
            self.staging = Some(staging);
            self.dirty = false;
        }
        Ok((self.download_size > 0).then(|| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("RDG batched readback"),
                size: self.download_size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        }))
    }
    pub fn has(&self, i: usize) -> bool {
        self.ops.contains_key(&i)
    }
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    pub fn forward(&mut self, pass: usize, source: &Physical, offset: u64) -> Result<(), String> {
        if self
            .forwarded
            .insert(pass, (source.clone(), offset))
            .is_some()
        {
            return Err("multiple private bindings for one transfer".into());
        }
        Ok(())
    }

    pub fn record(
        &self,
        pass: &Scheduled,
        b: Bindings<'_>,
        e: &mut wgpu::CommandEncoder,
        output: Option<&wgpu::Buffer>,
        split: bool,
        direct: bool,
    ) -> Result<(), String> {
        let op = self.ops.get(&pass.index).ok_or("missing transfer")?;
        let a = pass.uses.first().ok_or("missing transfer endpoint")?;
        let second = || pass.uses.get(1).ok_or("missing transfer destination");
        // The primary path always uses the declared resource. A native
        // snapshot addresses one complete plane or one exact slice at zero.
        let use_private = if matches!(op, Op::Upload(..)) {
            split
        } else {
            direct
        };
        let private = if use_private {
            self.forwarded.get(&pass.index)
        } else {
            None
        };
        let buffer_view = || -> Result<(&wgpu::Buffer, u64), String> {
            match private {
                Some((Physical::Buffer(v), offset))
                    if offset
                        .checked_add(a.range.end - a.range.start)
                        .is_some_and(|end| end <= v.size()) =>
                {
                    Ok((v, *offset))
                }
                Some(_) => Err("invalid private buffer copy range".into()),
                None => Ok((b.buffer(a.resource)?, b.offset(a.resource) + a.range.start)),
            }
        };
        let image_view = |p: Plane| -> Result<wgpu::TexelCopyTextureInfo<'_>, String> {
            match private {
                Some((Physical::Texture(t), 0))
                    if t.size() == p.size() && t.format() == p.format =>
                {
                    Ok(t.as_image_copy())
                }
                Some(_) => Err("invalid private transfer plane".into()),
                None => Ok(p.image(b.texture(a.resource)?)),
            }
        };
        match *op {
            Op::Upload(plane, rows, _) => {
                let offset = self.writes[&pass.index].offset;
                let buffer = self.staging.as_ref().ok_or("upload staging unavailable")?;
                if let Some(p) = plane {
                    e.copy_buffer_to_texture(
                        wgpu::TexelCopyBufferInfo {
                            buffer,
                            layout: rows.at(offset),
                        },
                        image_view(p)?,
                        p.size(),
                    );
                } else {
                    let (target, start) = buffer_view()?;
                    e.copy_buffer_to_buffer(buffer, offset, target, start, rows.len());
                }
            }
            Op::Download(plane, rows) => {
                let offset = self.reads[&pass.index].offset;
                let buffer = output.ok_or("missing download allocation")?;
                if let Some(p) = plane {
                    e.copy_texture_to_buffer(
                        image_view(p)?,
                        wgpu::TexelCopyBufferInfo {
                            buffer,
                            layout: rows.at(offset),
                        },
                        p.size(),
                    );
                } else {
                    let (source, start) = buffer_view()?;
                    e.copy_buffer_to_buffer(source, start, buffer, offset, rows.len());
                }
            }
            Op::CopyBuffer(bytes) => {
                let dst = second()?;
                let (source, start) = buffer_view()?;
                e.copy_buffer_to_buffer(
                    source,
                    start,
                    b.buffer(dst.resource)?,
                    b.offset(dst.resource) + dst.range.start,
                    bytes,
                );
            }
            Op::CopyImage(src, dst) => {
                e.copy_texture_to_texture(
                    image_view(src)?,
                    dst.image(b.texture(second()?.resource)?),
                    src.size(),
                );
            }
            Op::Clear(bytes) => e.clear_buffer(
                b.buffer(a.resource)?,
                b.offset(a.resource) + a.range.start,
                Some(bytes),
            ),
            Op::Transition => {}
        }
        Ok(())
    }
    pub fn finish(
        &self,
        d: &wgpu::Device,
        index: &wgpu::SubmissionIndex,
        buffer: Option<wgpu::Buffer>,
    ) -> Option<Readback> {
        if !self.ops.is_empty() {
            event(|| {
                serde_json::json!({"type":"transfer_batch","uploads":self.writes.len(),"downloads":self.reads.len(),
                "upload_bytes":self.upload_size,"download_bytes":self.download_size,
                "passes":self.ops.keys().copied().collect::<Vec<_>>() })
            });
        }
        let buffer = buffer?;
        let (tx, rx) = mpsc::sync_channel(1);
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |v| {
            let _ = tx.send(v.map_err(|e| e.to_string()));
        });
        Some(Readback {
            device: d.clone(),
            index: index.clone(),
            buffer,
            rx,
            layout: self.reads.clone(),
        })
    }
}

pub struct Readback {
    device: wgpu::Device,
    index: wgpu::SubmissionIndex,
    buffer: wgpu::Buffer,
    rx: mpsc::Receiver<Result<(), String>>,
    layout: BTreeMap<usize, Chunk>,
}
/// Keys are original pass IDs. Texture rows are tightly packed.
pub type Downloads = BTreeMap<usize, Vec<u8>>;
impl Readback {
    fn data(&self) -> Result<Downloads, String> {
        let result = {
            let bytes = self
                .buffer
                .slice(..)
                .get_mapped_range()
                .map_err(|e| e.to_string())?;
            self.layout
                .iter()
                .map(|(&id, chunk)| (id, chunk.collect(&bytes)))
                .collect()
        };
        self.buffer.unmap();
        Ok(result)
    }
    /// Consume a completed batch without waiting for an unfinished submission.
    pub fn poll(&mut self) -> Result<Option<Downloads>, String> {
        self.device
            .poll(wgpu::PollType::Poll)
            .map_err(|e| e.to_string())?;
        match self.rx.try_recv() {
            Ok(ready) => {
                ready?;
                self.data().map(Some)
            }
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("readback cancelled or already consumed".into())
            }
        }
    }
    /// Explicit synchronization for capture tools and tests only.
    pub fn wait(self) -> Result<Downloads, String> {
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(self.index.clone()),
                timeout: None,
            })
            .map_err(|e| e.to_string())?;
        self.rx.recv().map_err(|e| e.to_string())??;
        self.data()
    }
}
