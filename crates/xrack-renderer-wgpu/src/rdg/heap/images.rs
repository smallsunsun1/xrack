//! Sealed image commands never hand placed textures to application code.
//! All sampling goes through the declared group-zero bindings. Each render
//! target is cleared or loads an initialized version of the same image.
use super::*;

pub enum ImageCommand<'a> {
    /// Clear all selected subresources. A first native use covers the whole image.
    Clear(wgpu::Color),
    ClearDepth(f32),
    /// One color target. The shader owns the fullscreen triangle and
    /// receives the declared sampled images at their explicit bindings.
    Draw {
        pipeline: &'a wgpu::RenderPipeline,
        images: &'a [(u32, Resource)],
        sampler: Option<(u32, &'a wgpu::Sampler)>,
        clear: Option<wgpu::Color>,
        /// Required for a fresh depth write. Loaded and read-only depth use None.
        depth_clear: Option<f32>,
    },
    /// Copy one mip of one array layer to the declared buffer range. Rows are padded
    /// to COPY_BYTES_PER_ROW_ALIGNMENT. The range starts at its declared offset.
    Readback,
    ClearBuffer,
    Culled,
}

fn unique(pass: &Scheduled, access: Access) -> Result<&Use, String> {
    let mut matching = pass.uses.iter().filter(|u| u.access == access);
    let Some(arg) = matching.next() else {
        return Err(format!("{} is missing {access:?}", pass.name));
    };
    if matching.next().is_some() {
        return Err(format!("{} has multiple {access:?} bindings", pass.name));
    }
    Ok(arg)
}

fn buffer_range(u: &Use, buffer: &wgpu::Buffer) -> Result<Range<u64>, String> {
    let end = u.range.end.min(buffer.size());
    if !u.range.start.is_multiple_of(4) || !end.is_multiple_of(4) || u.range.start >= end {
        return Err("invalid image transfer range".into());
    }
    Ok(u.range.start..end)
}

fn image<'a>(b: &Bindings<'a>, id: Resource) -> Result<&'a wgpu::Texture, String> {
    let t = b.texture(id)?;
    if t.dimension() != wgpu::TextureDimension::D2
        || (t.format().is_depth_stencil_format()
            && !matches!(
                t.format(),
                wgpu::TextureFormat::Depth16Unorm | wgpu::TextureFormat::Depth32Float
            ))
        || t.format().is_compressed()
    {
        return Err("expected a 2D color or depth image".into());
    }
    Ok(t)
}

fn units(texture: &wgpu::Texture, u: &Use) -> Range<u64> {
    let total = u64::from(texture.mip_level_count()) * u64::from(texture.depth_or_array_layers());
    u.range.start..u.range.end.min(total)
}

struct Plane<'a> {
    texture: &'a wgpu::Texture,
    mip: u32,
    layer: u32,
}

impl<'a> Plane<'a> {
    fn at(texture: &'a wgpu::Texture, unit: u64) -> Self {
        let mips = u64::from(texture.mip_level_count());
        Self {
            texture,
            mip: (unit % mips) as u32,
            layer: (unit / mips) as u32,
        }
    }

    fn single(b: &Bindings<'a>, u: &Use) -> Result<Self, String> {
        let texture = image(b, u.resource)?;
        let range = units(texture, u);
        if range.end != range.start + 1 {
            return Err("expected one mip of one array layer".into());
        }
        Ok(Self::at(texture, range.start))
    }

    fn extent(&self) -> wgpu::Extent3d {
        let mut result = self
            .texture
            .size()
            .mip_level_size(self.mip, wgpu::TextureDimension::D2);
        result.depth_or_array_layers = 1;
        result
    }

    fn view(&self) -> wgpu::TextureView {
        let view = self.texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2),
            base_mip_level: self.mip,
            mip_level_count: Some(1),
            base_array_layer: self.layer,
            array_layer_count: Some(1),
            ..Default::default()
        });
        let unit =
            u64::from(self.layer) * u64::from(self.texture.mip_level_count()) + u64::from(self.mip);
        inspect::frame::view_range(&view, unit..unit + 1);
        view
    }
}

fn sample(b: &Bindings<'_>, u: &Use) -> Result<wgpu::TextureView, String> {
    let texture = image(b, u.resource)?;
    let range = units(texture, u);
    let first = Plane::at(texture, range.start);
    let last = Plane::at(texture, range.end - 1);
    // A linear range crossing a layer boundary is rectangular only when
    // it covers every mip of every included layer.
    if first.layer != last.layer && (first.mip != 0 || last.mip + 1 != texture.mip_level_count()) {
        return Err("sampled range spans partial array layers".into());
    }
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(if first.layer == last.layer {
            wgpu::TextureViewDimension::D2
        } else {
            wgpu::TextureViewDimension::D2Array
        }),
        base_mip_level: first.mip,
        mip_level_count: Some(last.mip - first.mip + 1),
        base_array_layer: first.layer,
        array_layer_count: Some(last.layer - first.layer + 1),
        ..Default::default()
    });
    inspect::frame::view_range(&view, range);
    Ok(view)
}

fn clear_planes(
    b: &Bindings<'_>,
    pass: &Scheduled,
    encoder: &mut wgpu::CommandEncoder,
    cmd: &ImageCommand<'_>,
) -> Result<(), String> {
    let u = &pass.uses[0];
    let texture = image(b, u.resource)?;
    let depth = texture.format().is_depth_stencil_format();
    let store = store(pass, u.resource);
    for unit in units(texture, u) {
        let view = Plane::at(texture, unit).view();
        match cmd {
            ImageCommand::Clear(value) if !depth && u.access == Access::Color => {
                drop(crate::viewport_gpu_timing::render_pass(
                    encoder,
                    &wgpu::RenderPassDescriptor {
                        label: Some(&pass.name),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(*value),
                                store,
                            },
                        })],
                        ..Default::default()
                    },
                ));
            }
            ImageCommand::ClearDepth(value) if depth && u.access == Access::DepthWrite => {
                check_depth(*value)?;
                let attachment = wgpu::RenderPassDepthStencilAttachment {
                    view: &view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(*value),
                        store,
                    }),
                    stencil_ops: None,
                };
                drop(crate::viewport_gpu_timing::render_pass(
                    encoder,
                    &wgpu::RenderPassDescriptor {
                        label: Some(&pass.name),
                        depth_stencil_attachment: Some(attachment),
                        ..Default::default()
                    },
                ));
            }
            _ => return Err("clear disagrees with the declared attachment".into()),
        }
    }
    Ok(())
}

fn store(pass: &Scheduled, id: Resource) -> wgpu::StoreOp {
    if pass.discard.contains(&id) {
        wgpu::StoreOp::Discard
    } else {
        wgpu::StoreOp::Store
    }
}
fn check_depth(clear: f32) -> Result<(), String> {
    if !(0.0..=1.0).contains(&clear) {
        return Err("invalid depth clear".into());
    }
    Ok(())
}

struct Depth {
    view: wgpu::TextureView,
    ops: Option<wgpu::Operations<f32>>,
}
impl Depth {
    fn new(
        b: &Bindings<'_>,
        pass: &Scheduled,
        clear: Option<f32>,
        color: Option<&Plane<'_>>,
    ) -> Result<Option<Self>, String> {
        let mut depths = pass.uses.iter().filter(|u| {
            matches!(
                u.access,
                Access::DepthWrite | Access::DepthLoad | Access::DepthRead
            )
        });
        let Some(u) = depths.next() else {
            if clear.is_some() {
                return Err("depth clear without an attachment".into());
            }
            return Ok(None);
        };
        let plane = Plane::single(b, u)?;
        if depths.next().is_some()
            || !plane.texture.format().is_depth_stencil_format()
            || color.is_some_and(|c| {
                c.extent() != plane.extent()
                    || c.texture.sample_count() != plane.texture.sample_count()
            })
        {
            return Err("incompatible depth attachment".into());
        }
        let load = match (u.access, clear) {
            (Access::DepthWrite, Some(value)) => {
                check_depth(value)?;
                Some(wgpu::LoadOp::Clear(value))
            }
            (Access::DepthLoad, None) => Some(wgpu::LoadOp::Load),
            (Access::DepthRead, None) => None,
            _ => return Err("depth operations disagree with the graph".into()),
        };
        Ok(Some(Self {
            view: plane.view(),
            ops: load.map(|load| wgpu::Operations {
                load,
                store: store(pass, u.resource),
            }),
        }))
    }
    fn attachment(&self) -> wgpu::RenderPassDepthStencilAttachment<'_> {
        wgpu::RenderPassDepthStencilAttachment {
            view: &self.view,
            depth_ops: self.ops,
            stencil_ops: None,
        }
    }
}

/// Hold the inputs until the last draw. The command encoder has applied
/// every input transition by then, and the graph proved that nothing
/// inside the run can overwrite a sampled range or change its owner.
struct RasterItem<'a> {
    label: String,
    clear: Option<wgpu::Color>,
    depth_load: Option<wgpu::LoadOp<f32>>,
    pipeline: Option<&'a wgpu::RenderPipeline>,
    group: Option<wgpu::BindGroup>,
    reads: Vec<(u32, wgpu::TextureView)>,
}

impl HeapArena {
    /// Issue validated image operations in graph order. A fresh owner can
    /// only start at a full attachment clear. No transient handle can be retained.
    pub fn submit_images(
        self,
        queue: &wgpu::Queue,
        commands: &[ImageCommand<'_>],
    ) -> Result<wgpu::SubmissionIndex, String> {
        let device = self.device.clone();
        let join = batch::joined_draws(self.plan(), &self.epochs(), &self.cuts);
        let mut pending = Vec::new();
        // SAFETY: queue origin is validated by the native executor before
        // submission. A task can only use its declared bindings and views
        // are owned by this sealed callback. All encoders finish before submit.
        unsafe {
            self.submit(queue, |pass, b, encoder| {
                let cmd = commands.get(pass.index).ok_or("missing image command")?;
                match cmd {
                    ImageCommand::ClearBuffer
                        if pass.uses.len() == 1 && pass.pipe == Pipe::Copy =>
                    {
                        let arg = unique(pass, Access::CopyDst)?;
                        let target = b.buffer(arg.resource)?;
                        let range = buffer_range(arg, target)?;
                        encoder.clear_buffer(target, range.start, Some(range.end - range.start));
                    }
                    ImageCommand::Readback if pass.uses.len() == 2 && pass.pipe == Pipe::Copy => {
                        let plane = Plane::single(&b, unique(pass, Access::CopySrc)?)?;
                        let src = plane.texture;
                        let size = plane.extent();
                        let dst = unique(pass, Access::CopyDst)?;
                        let buffer = b.buffer(dst.resource)?;
                        let range = buffer_range(dst, buffer)?;
                        if src.sample_count() != 1 {
                            return Err("MSAA readback requires a resolve".into());
                        }
                        let mut source = src.as_image_copy();
                        source.mip_level = plane.mip;
                        source.origin.z = plane.layer;
                        if src.format().is_depth_stencil_format() {
                            source.aspect = wgpu::TextureAspect::DepthOnly;
                        }
                        let pixel = src
                            .format()
                            .block_copy_size(Some(source.aspect))
                            .ok_or("unsupported transfer format")?;
                        let bytes = size.width.checked_mul(pixel).ok_or("invalid row length")?;
                        let row = bytes
                            .checked_next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
                            .ok_or("row size overflow")?;
                        let payload =
                            u64::from(size.height - 1) * u64::from(row) + u64::from(bytes);
                        if range.end - range.start < payload
                            || !range.start.is_multiple_of(u64::from(pixel))
                        {
                            return Err("undersized or unaligned image readback range".into());
                        }
                        encoder.copy_texture_to_buffer(
                            source,
                            wgpu::TexelCopyBufferInfo {
                                buffer,
                                layout: wgpu::TexelCopyBufferLayout {
                                    offset: range.start,
                                    bytes_per_row: Some(row),
                                    rows_per_image: Some(size.height),
                                },
                            },
                            size,
                        );
                    }
                    ImageCommand::ClearDepth(_) | ImageCommand::Clear(_)
                        if pass.pipe == Pipe::Graphics && pass.uses.len() == 1
                        && !join.contains(&pass.index) && pending.is_empty() =>
                    {
                        clear_planes(&b, pass, encoder, cmd)?;
                    }
                    ImageCommand::Clear(_) | ImageCommand::Draw { .. }
                        if pass.pipe == Pipe::Graphics =>
                    {
                        let (clear, depth_clear, draw) = match cmd {
                            ImageCommand::Clear(color) => (Some(*color), None, None),
                            ImageCommand::Draw {
                                pipeline,
                                images,
                                sampler,
                                clear,
                                depth_clear,
                            } => (*clear, *depth_clear, Some((*pipeline, *images, *sampler))),
                            _ => unreachable!("render command"),
                        };
                        let access = if clear.is_some() {
                            Access::Color
                        } else {
                            Access::ColorLoad
                        };
                        let (output, resolve) = match pass.resolves.as_slice() {
                            [] => (unique(pass, access)?, None),
                            &[(source, dst)] => {
                                let output = pass
                                    .uses
                                    .iter()
                                    .find(|u| u.resource == source && u.access == access)
                                    .ok_or("missing resolve source")?;
                                let dest = image(&b, dst)?;
                                if dest.sample_count() != 1
                                    || dest.format().is_depth_stencil_format()
                                {
                                    return Err("invalid resolve target".into());
                                }
                                (output, Some(dest.create_view(&Default::default())))
                            }
                            _ => return Err("expected a single color resolve".into()),
                        };
                        let color = Plane::single(&b, output)?;
                        if color.texture.format().is_depth_stencil_format() {
                            return Err("expected color".into());
                        }
                        let depth = Depth::new(&b, pass, depth_clear, Some(&color))?;
                        let attachments =
                            1 + usize::from(resolve.is_some()) + usize::from(depth.is_some());
                        let mut reads = Vec::new();
                        let mut group = None;
                        if let Some((pipeline, inputs, sampler)) = draw {
                            let expected = pass
                                .uses
                                .iter()
                                .filter(|u| u.access == Access::Sample)
                                .map(|u| u.resource)
                                .collect::<BTreeSet<_>>();
                            let actual = inputs.iter().map(|&(_, id)| id).collect::<BTreeSet<_>>();
                            if actual != expected || pass.uses.len() != expected.len() + attachments
                            {
                                return Err("image reads do not match the declared pass".into());
                            }
                            let mut seen = BTreeSet::new();
                            let views = inputs
                                .iter()
                                .map(|&(index, id)| {
                                    if !seen.insert(index) {
                                        return Err("duplicate image binding".into());
                                    }
                                    let read = pass
                                        .uses
                                        .iter()
                                        .find(|u| u.access == Access::Sample && u.resource == id)
                                        .ok_or("missing image sample")?;
                                    Ok((index, sample(&b, read)?))
                                })
                                .collect::<Result<Vec<_>, String>>()?;
                            let mut entries = views
                                .iter()
                                .map(|(i, v)| wgpu::BindGroupEntry {
                                    binding: *i,
                                    resource: wgpu::BindingResource::TextureView(v),
                                })
                                .collect::<Vec<_>>();
                            if let Some((index, sampler)) = sampler {
                                if !seen.insert(index) {
                                    return Err("duplicate sampler binding".into());
                                }
                                entries.push(wgpu::BindGroupEntry {
                                    binding: index,
                                    resource: wgpu::BindingResource::Sampler(sampler),
                                });
                            }
                            if !entries.is_empty() {
                                group =
                                    Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                                        label: Some(&pass.name),
                                        layout: &pipeline.get_bind_group_layout(0),
                                        entries: &entries,
                                    }));
                            }
                            reads = views;
                        } else if pass.uses.len() != attachments {
                            return Err("unexpected clear inputs".into());
                        }
                        pending.push(RasterItem {
                            label: pass.name.clone(),
                            clear,
                            depth_load: depth.as_ref().and_then(|d| d.ops.map(|ops|ops.load)),
                            pipeline: draw.map(|d|d.0),
                            group,
                            reads,
                        });
                        if join.contains(&pass.index) {
                            return Ok(());
                        }
                        let target = color.view();
                        let first = &pending[0];
                        let mut depth = depth;
                        if let Some(ops) = depth.as_mut().and_then(|d|d.ops.as_mut()) {
                            ops.load = first.depth_load.ok_or("inconsistent depth load in raster run")?;
                        }
                        if pending.len() > 1 {
                            event(|| serde_json::json!({
                                "type":"batch","logical":pending.len(),"physical":1,
                                "compute":0,"raster":1,"copies":0,
                                "passes":pending.iter().map(|item|item.label.as_str()).collect::<Vec<_>>()
                            }));
                        }
                        crate::rdg::sample_images(pending.iter().flat_map(|item| item.reads.iter().map(|v|&v.1)));
                        let mut render = crate::viewport_gpu_timing::render_pass(
                            encoder,
                            &wgpu::RenderPassDescriptor {
                                label: Some(&first.label),
                                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                    view: &target,
                                    resolve_target: resolve.as_ref(),
                                    depth_slice: None,
                                    ops: wgpu::Operations {
                                        load: first.clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                                        store: store(pass, output.resource),
                                    },
                                })],
                                depth_stencil_attachment: depth.as_ref().map(Depth::attachment),
                                ..Default::default()
                            },
                        );
                        for item in &pending {
                            if let Some(pipeline) = item.pipeline {
                                render.set_pipeline(pipeline);
                                if let Some(group) = &item.group {
                                    render.set_bind_group(0, group, &[]);
                                }
                                render.draw(0..3, 0..1);
                            }
                        }
                        drop(render);
                        pending.clear();
                    }
                    _ => return Err(format!("invalid image command for {}", pass.name)),
                }
                Ok(())
            })
        }
    }
}
