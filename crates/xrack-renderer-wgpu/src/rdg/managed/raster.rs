use super::*;

/// One MRT attachment. None in clear loads its preceding version.
#[derive(Clone, Copy)]
pub struct ColorOutput {
    pub plane: ImagePlane,
    pub clear: Option<wgpu::Color>,
    pub blend: Option<wgpu::BlendState>,
    pub resolve: Option<Resource>,
}
#[derive(Clone, Copy)]
pub struct DepthOutput {
    pub plane: ImagePlane,
    pub clear: Option<f32>,
    pub write: bool,
    pub compare: wgpu::CompareFunction,
}

pub struct VertexStream<'a> {
    pub buffer: Resource,
    pub range: Range<u64>,
    pub stride: u64,
    pub step: wgpu::VertexStepMode,
    pub attributes: &'a [wgpu::VertexAttribute],
}
pub struct IndexStream {
    pub buffer: Resource,
    pub range: Range<u64>,
    pub format: wgpu::IndexFormat,
    pub base_vertex: i32,
}
pub enum DrawWork {
    /// Elements are indices if an index buffer is supplied, vertices otherwise.
    Direct {
        elements: Range<u32>,
        instances: Range<u32>,
    },
    Indirect {
        buffer: Resource,
        offset: u64,
    },
}
pub struct Raster<'a> {
    pub source: &'a str,
    pub vertex: &'a str,
    pub fragment: Option<&'a str>,
    pub bindings: &'a [ShaderArgument],
    pub colors: &'a [ColorOutput],
    pub depth: Option<DepthOutput>,
    pub primitive: wgpu::PrimitiveState,
    pub streams: &'a [VertexStream<'a>],
    pub indices: Option<IndexStream>,
    pub work: DrawWork,
}
impl<'a> Raster<'a> {
    pub fn fullscreen(
        source: &'a str,
        vertex: &'a str,
        fragment: &'a str,
        colors: &'a [ColorOutput],
    ) -> Self {
        Self {
            source,
            vertex,
            fragment: Some(fragment),
            bindings: &[],
            colors,
            depth: None,
            primitive: Default::default(),
            streams: &[],
            indices: None,
            work: DrawWork::Direct {
                elements: 0..3,
                instances: 0..1,
            },
        }
    }
}

#[derive(Debug, Clone, Hash)]
pub(super) struct Color {
    pub target: usize,
    pub clear: Option<[u64; 4]>,
    pub state: wgpu::ColorTargetState,
}
#[derive(Debug, Clone, Hash)]
pub(super) struct Depth {
    pub target: usize,
    pub clear: Option<u32>,
    pub format: wgpu::TextureFormat,
    pub write: bool,
    pub compare: wgpu::CompareFunction,
}
#[derive(Debug, Clone, Hash)]
pub(super) struct Stream {
    pub index: usize,
    pub stride: u64,
    pub step: wgpu::VertexStepMode,
    pub attrs: Vec<wgpu::VertexAttribute>,
}
#[derive(Debug, Clone, Hash)]
pub(super) enum Work {
    Direct(Range<u32>, Range<u32>),
    Indirect(usize),
}
#[derive(Debug, Clone, Hash)]
pub(super) struct Pass {
    pub vertex: Arc<str>,
    pub fragment: Option<Arc<str>>,
    pub primitive: wgpu::PrimitiveState,
    pub streams: Vec<Stream>,
    pub indices: Option<(usize, wgpu::IndexFormat, i32)>,
    pub work: Work,
    pub colors: Vec<Color>,
    pub depth: Option<Depth>,
    pub samples: u32,
}

fn attachment(
    g: &FrameGraph,
    p: ImagePlane,
    access: Access,
    extent: &mut Option<([u32; 2], u32)>,
    uses: &mut Vec<Use>,
) -> Result<(usize, wgpu::TextureFormat), String> {
    let u = layout::plane(g, p, access)?;
    let (size, format, count) = match g.binding_kind(p.image)? {
        Kind::Image { size, format, .. } => (size.map(|s| (s >> p.mip).max(1)), format, 1),
        Kind::Attachment {
            size,
            format,
            samples,
        } => (size, format, samples),
        _ => return Err("expected an attachment".into()),
    };
    if matches!(
        access,
        Access::DepthRead | Access::DepthLoad | Access::DepthWrite
    ) != format.is_depth_stencil_format()
        || format.has_stencil_aspect()
        || extent.is_some_and(|v| v != (size, count))
    {
        return Err("incompatible color or depth attachment".into());
    }
    *extent = Some((size, count));
    let index = uses.len();
    uses.push(u);
    Ok((index, format))
}
fn input(
    g: &FrameGraph,
    id: Resource,
    span: Range<u64>,
    align: u64,
    access: Access,
) -> Result<Use, String> {
    let Kind::Buffer { bytes } = g.binding_kind(id)? else {
        return Err("expected geometry buffer".into());
    };
    if span.is_empty()
        || span.end > bytes
        || !span.start.is_multiple_of(align)
        || !span.end.is_multiple_of(align)
    {
        return Err("invalid geometry range".into());
    }
    Ok(id.at(span, access))
}

impl FrameGraph {
    /// The same binding and attachment declarations authorize scheduling
    /// and recording. A failed declaration adds no partial pass.
    pub fn raster(
        &mut self,
        name: impl Into<String>,
        command: Raster<'_>,
    ) -> Result<usize, String> {
        let name = name.into();
        if name.trim().is_empty() || command.colors.is_empty() && command.depth.is_none() {
            return Err("raster pass requires a label and an attachment".into());
        }
        let module = n::front::wgsl::parse_str(command.source)
            .map_err(|e| e.emit_to_string(command.source))?;
        let interface = ShaderInterface::reflect(&module)?;
        let vertex = interface.entry(command.vertex)?;
        if vertex.stage != n::ShaderStage::Vertex || !module.overrides.is_empty() {
            return Err("expected concrete vertex program".into());
        }
        let mut entries = vec![vertex];
        if let Some(fragment) = command.fragment {
            let f = interface.entry(fragment)?;
            if f.stage != n::ShaderStage::Fragment || f.colors != command.colors.len() {
                return Err("fragment outputs do not match attachment declarations".into());
            }
            entries.push(f);
        } else if !command.colors.is_empty() {
            return Err("color output needs a fragment entry".into());
        }
        let (mut uses, bindings) = layout::reflect(self, &module, &entries, command.bindings)?;
        let mut streams = Vec::new();
        let mut locations = BTreeSet::new();
        for stream in command.streams {
            if stream.stride == 0
                || !stream.stride.is_multiple_of(4)
                || stream.attributes.is_empty()
                || stream.attributes.iter().any(|a| {
                    a.offset
                        .checked_add(a.format.size())
                        .is_none_or(|n| n > stream.stride)
                        || !locations.insert(a.shader_location)
                })
            {
                return Err("invalid vertex layout".into());
            }
            streams.push(Stream {
                index: uses.len(),
                stride: stream.stride,
                step: stream.step,
                attrs: stream.attributes.to_vec(),
            });
            uses.push(input(
                self,
                stream.buffer,
                stream.range.clone(),
                4,
                Access::Vertex,
            )?);
        }
        let indices = if let Some(index) = command.indices {
            let align = if index.format == wgpu::IndexFormat::Uint16 {
                2
            } else {
                4
            };
            let slot = uses.len();
            uses.push(input(
                self,
                index.buffer,
                index.range,
                align,
                Access::Index,
            )?);
            Some((slot, index.format, index.base_vertex))
        } else {
            None
        };
        let work = match command.work {
            DrawWork::Direct {
                elements,
                instances,
            } => {
                if elements.is_empty() || instances.is_empty() {
                    return Err("empty draw".into());
                }
                if let Some((slot, format, _)) = indices {
                    let bytes = if format == wgpu::IndexFormat::Uint16 {
                        2
                    } else {
                        4
                    };
                    let span = &uses[slot].range;
                    if u64::from(elements.end) * bytes > span.end - span.start {
                        return Err("draw exceeds index range".into());
                    }
                }
                for stream in &streams {
                    let count = match stream.step {
                        wgpu::VertexStepMode::Instance => instances.end,
                        wgpu::VertexStepMode::Vertex if indices.is_none() => elements.end,
                        _ => continue,
                    };
                    let range = &uses[stream.index].range;
                    if u64::from(count) > (range.end - range.start) / stream.stride {
                        return Err("draw exceeds vertex range".into());
                    }
                }
                Work::Direct(elements, instances)
            }
            DrawWork::Indirect { buffer, offset } => {
                let slot = uses.len();
                uses.push(self.indirect_args(
                    buffer,
                    offset,
                    if indices.is_some() { 20 } else { 16 },
                )?);
                Work::Indirect(slot)
            }
        };
        let mut extent = None;
        let mut colors = Vec::new();
        for c in command.colors {
            let access = if c.clear.is_some() {
                Access::Color
            } else {
                Access::ColorLoad
            };
            let (target, format) = attachment(self, c.plane, access, &mut extent, &mut uses)?;
            let clear = c.clear.map(|v| [v.r, v.g, v.b, v.a].map(f64::to_bits));
            colors.push(Color {
                target,
                clear,
                state: wgpu::ColorTargetState {
                    format,
                    blend: c.blend,
                    write_mask: wgpu::ColorWrites::ALL,
                },
            });
        }
        let depth = if let Some(z) = command.depth {
            let access = match (z.write, z.clear) {
                (true, Some(x)) if (0.0..=1.0).contains(&x) => Access::DepthWrite,
                (true, None) => Access::DepthLoad,
                (false, None) => Access::DepthRead,
                _ => return Err("invalid depth load or clear".into()),
            };
            let (target, format) = attachment(self, z.plane, access, &mut extent, &mut uses)?;
            Some(Depth {
                target,
                clear: z.clear.map(f32::to_bits),
                format,
                write: z.write,
                compare: z.compare,
            })
        } else {
            None
        };
        let (_, samples) = extent.ok_or("missing raster extent")?;
        let op = Pass {
            vertex: command.vertex.into(),
            fragment: command.fragment.map(Into::into),
            primitive: command.primitive,
            streams,
            indices,
            work,
            colors,
            depth,
            samples,
        };
        let i = self.append_program(
            name,
            uses,
            Shader {
                builtin: false,
                full_store: None,
                source: command.source.into(),
                bindings,
                op: KindOfProgram::Render(Box::new(op)),
            },
            false,
        );
        for c in command.colors {
            if let Some(dst) = c.resolve
                && let Err(e) = self.resolve_color(i, c.plane.image, dst)
            {
                self.tasks.pop();
                return Err(e);
            }
        }
        Ok(i)
    }
}
