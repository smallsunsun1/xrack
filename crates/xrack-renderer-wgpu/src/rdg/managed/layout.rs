//! Preserve only binding positions in the program. Linking a feature
//! remaps the task's use list and never has to rewrite embedded handles.
use super::*;
use wgpu::naga as n;

#[derive(Clone, Debug)]
pub(super) struct Sampler(pub wgpu::SamplerDescriptor<'static>);
impl std::hash::Hash for Sampler {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        let s = &self.0;
        (
            s.address_mode_u,
            s.address_mode_v,
            s.address_mode_w,
            s.mag_filter,
            s.min_filter,
            s.mipmap_filter,
            s.lod_min_clamp.to_bits(),
            s.lod_max_clamp.to_bits(),
            s.compare,
            s.anisotropy_clamp,
            s.border_color,
        )
            .hash(h)
    }
}
#[derive(Clone, Debug, Hash)]
pub(super) enum Location {
    Buffer(usize),
    Texture(usize, wgpu::TextureViewDimension, u32),
    Sampler(Sampler),
}
#[derive(Clone, Debug, Hash)]
pub(super) struct Binding {
    pub group: u32,
    pub binding: u32,
    pub location: Location,
}

fn variable(module: &n::Module, group: u32, binding: u32) -> Result<&n::GlobalVariable, String> {
    module
        .global_variables
        .iter()
        .find_map(|(_, v)| (v.binding == Some(n::ResourceBinding { group, binding })).then_some(v))
        .ok_or_else(|| format!("unreflected binding {group}:{binding}"))
}

fn dimension(
    module: &n::Module,
    group: u32,
    binding: u32,
    format: wgpu::TextureFormat,
) -> Result<wgpu::TextureViewDimension, String> {
    use n::ImageDimension as D;
    use wgpu::TextureViewDimension as V;
    let var = variable(module, group, binding)?;
    let n::TypeInner::Image {
        dim,
        arrayed,
        class,
    } = module.types[var.ty].inner
    else {
        return Err("expected an image".into());
    };
    let matches = match class {
        n::ImageClass::Sampled { kind, .. } => matches!(
            (kind, format.sample_type(None, None)),
            (
                n::ScalarKind::Float,
                Some(wgpu::TextureSampleType::Float { .. })
            ) | (n::ScalarKind::Uint, Some(wgpu::TextureSampleType::Uint))
                | (n::ScalarKind::Sint, Some(wgpu::TextureSampleType::Sint))
        ),
        n::ImageClass::Depth { .. } => format.has_depth_aspect(),
        #[cfg(not(target_family = "wasm"))]
        n::ImageClass::Storage {
            format: declared, ..
        } => wgpu::wgc::map_storage_format_from_naga(declared) == format,
        #[cfg(target_family = "wasm")]
        n::ImageClass::Storage { .. } => !format.is_depth_stencil_format(),
        _ => false,
    };
    if !matches {
        return Err(format!(
            "incompatible texture format {format:?} at {group}:{binding}"
        ));
    }
    match (dim, arrayed) {
        (D::D2, false) => Ok(V::D2),
        (D::D2, true) => Ok(V::D2Array),
        (D::Cube, false) => Ok(V::Cube),
        (D::Cube, true) => Ok(V::CubeArray),
        _ => Err("expected a 2D image, array, or cube".into()),
    }
}

pub(super) fn plane(g: &FrameGraph, p: ImagePlane, access: Access) -> Result<Use, String> {
    let (mips, layers) = match g.binding_kind(p.image)? {
        Kind::Image { mips, layers, .. } => (mips, layers),
        Kind::Attachment { .. } => (1, 1),
        _ => return Err("expected an image plane".into()),
    };
    if p.layer >= layers || p.mip >= mips || p.mip >= 32 {
        return Err("invalid image plane".into());
    }
    let start = u64::from(p.layer) * u64::from(mips) + u64::from(p.mip);
    Ok(p.image.at(start..start + 1, access))
}

// Linear full-layer views remain a single use. A subset of the mips
// spans one disjoint interval per layer, but still has one descriptor.
fn resource(g: &FrameGraph, value: &ShaderInput, access: Access) -> Result<(Use, u32), String> {
    let mut u = match value {
        ShaderInput::Resource(id) => id.all(access),
        ShaderInput::Range(id, span) => id.at(span.clone(), access),
        ShaderInput::Plane(p) => plane(g, *p, access)?,
        ShaderInput::ImageView {
            image,
            mips,
            layers,
        } => {
            let Kind::Image {
                mips: levels,
                layers: depth,
                ..
            } = g.binding_kind(*image)?
            else {
                return Err("image view requires a texture".into());
            };
            if mips.is_empty()
                || mips.end > levels
                || layers.is_empty()
                || layers.end > depth
                || mips.end > 32
            {
                return Err("image view outside resource".into());
            }
            let first = u64::from(layers.start) * u64::from(levels);
            if mips.start == 0 && mips.end == levels {
                image.at(first..u64::from(layers.end) * u64::from(levels), access)
            } else {
                let span = first + u64::from(mips.start)..first + u64::from(mips.end);
                return Ok((image.at(span, access), layers.end - layers.start));
            }
        }
        ShaderInput::Sampler(_) => return Err("sampler in a resource binding".into()),
    };
    let limit = g.binding_kind(u.resource)?.units();
    if u.range.end == u64::MAX {
        u.range.end = limit
    }
    if u.range.is_empty() || u.range.end > limit {
        return Err("binding outside resource".into());
    }
    Ok((u, 1))
}

impl Task {
    pub(in crate::rdg) fn binding_rows(&self, index: usize) -> usize {
        let Some(Program::Shader(program)) = &self.program else {
            return 1;
        };
        program
            .bindings
            .iter()
            .find_map(|b| match b.location {
                Location::Texture(start, _, rows) if start == index => Some(rows as usize),
                _ => None,
            })
            .unwrap_or(1)
    }
}

pub(super) fn reflect(
    g: &FrameGraph,
    module: &n::Module,
    entries: &[&ShaderEntry],
    inputs: &[ShaderArgument],
) -> Result<(Vec<Use>, Vec<Binding>), String> {
    let mut provided = BTreeMap::new();
    for (group, binding, value) in inputs {
        if provided.insert((*group, *binding), value).is_some() {
            return Err("duplicate shader binding".into());
        }
    }
    let mut needed = BTreeMap::<(u32, u32), ShaderBinding>::new();
    for entry in entries {
        for b in &entry.bindings {
            let old = needed
                .entry((b.group, b.binding))
                .or_insert_with(|| b.clone());
            if old.kind != b.kind {
                return Err("vertex and fragment bindings disagree".into());
            }
            old.minimum_bytes = old.minimum_bytes.max(b.minimum_bytes);
            if old.access != b.access {
                let storage = |v| {
                    matches!(
                        v,
                        Some(Access::StorageRead | Access::StorageWrite | Access::StorageReadWrite)
                    )
                };
                if !storage(old.access) || !storage(b.access) {
                    return Err("incompatible binding uses".into());
                }
                old.access = Some(Access::StorageReadWrite)
            }
        }
    }
    let mut uses = Vec::new();
    let mut bindings = Vec::new();
    for ((group, binding), desc) in needed {
        let value = provided
            .remove(&(group, binding))
            .ok_or_else(|| format!("missing binding {group}:{binding}"))?;
        let location = if let Some(access) = desc.access {
            let (u, rows) = resource(g, value, access)?;
            let at = uses.len();
            let kind = g.binding_kind(u.resource)?;
            let pos = match (desc.kind, kind) {
                (BindingKind::Buffer, Kind::Buffer { .. }) => {
                    if u.range.end - u.range.start < desc.minimum_bytes
                        || !u.range.start.is_multiple_of(4)
                        || !u.range.end.is_multiple_of(4)
                    {
                        return Err(format!("invalid byte range at {group}:{binding}"));
                    }
                    Location::Buffer(at)
                }
                (
                    BindingKind::Texture {
                        depth,
                        multisampled,
                    },
                    Kind::Image { .. } | Kind::Attachment { .. },
                ) => {
                    let (format, mips, samples) = match kind {
                        Kind::Attachment {
                            format, samples, ..
                        } => (format, 1, samples),
                        Kind::Image { format, mips, .. } => (format, mips, 1),
                        _ => return Err("unexpected texture class".into()),
                    };
                    if mips == 0
                        || multisampled != (samples > 1)
                        || depth != format.is_depth_stencil_format()
                    {
                        return Err("texture binding sample or depth mismatch".into());
                    }
                    let dim = dimension(module, group, binding, format)?;
                    let (mip, _, _, _) = view_limits(&u.range, mips, dim, access, rows)?;
                    if matches!(
                        dim,
                        wgpu::TextureViewDimension::Cube | wgpu::TextureViewDimension::CubeArray
                    ) && !matches!(kind,Kind::Image{size,layers,..} if layers.is_multiple_of(6) && size[0]==size[1] && mip<32)
                    {
                        return Err("cube views require square, cube-compatible images".into());
                    }
                    Location::Texture(at, dim, rows)
                }
                _ => return Err("shader binding and resource class disagree".into()),
            };
            if rows > 1
                && let Kind::Image { mips, .. } = kind
            {
                // There is one declaration per selected layer. The native
                // descriptor still addresses the requested 2D/cube array.
                if rows > u32::from(u16::MAX) {
                    return Err("image view exceeds layer limits".into());
                }
                for layer in 0..rows {
                    let delta = u64::from(layer) * u64::from(mips);
                    uses.push(
                        u.resource
                            .at(u.range.start + delta..u.range.end + delta, access),
                    );
                }
            } else {
                uses.push(u);
            }
            pos
        } else if let ShaderInput::Sampler(sampler) = value {
            let var = variable(module, group, binding)?;
            if !matches!(module.types[var.ty].inner,n::TypeInner::Sampler{comparison} if comparison==sampler.compare.is_some())
            {
                return Err(format!("sampler comparison mismatch at {group}:{binding}"));
            }
            if !sampler.lod_min_clamp.is_finite()
                || !sampler.lod_max_clamp.is_finite()
                || sampler.lod_min_clamp < 0.
                || sampler.lod_max_clamp < sampler.lod_min_clamp
                || sampler.anisotropy_clamp == 0
                || sampler.anisotropy_clamp > 1
                    && (sampler.min_filter != wgpu::FilterMode::Linear
                        || sampler.mag_filter != wgpu::FilterMode::Linear
                        || sampler.mipmap_filter != wgpu::MipmapFilterMode::Linear)
            {
                return Err("invalid graph sampler".into());
            }
            Location::Sampler(Sampler(sampler.map_label(|_| None)))
        } else {
            return Err("expected a sampler".into());
        };
        bindings.push(Binding {
            group,
            binding,
            location,
        });
    }
    if !provided.is_empty() {
        return Err("unused shader bindings".into());
    }
    Ok((uses, bindings))
}

fn view_limits(
    span: &Range<u64>,
    levels: u32,
    dimension: wgpu::TextureViewDimension,
    access: Access,
    rows: u32,
) -> Result<(u32, u32, u32, u32), String> {
    use wgpu::TextureViewDimension as V;
    let n = u64::from(levels);
    if n == 0 || span.is_empty() {
        return Err("empty texture range".into());
    }
    let a = span.start / n;
    let b = (span.end - 1) / n;
    let mip = span.start % n;
    let end = (span.end - 1) % n + 1;
    if a != b && (mip != 0 || end != n) {
        return Err("non-rectangular texture range".into());
    }
    let layers = b - a + u64::from(rows);
    if (dimension == V::D2 && layers != 1)
        || (dimension == V::Cube && layers != 6)
        || (dimension == V::CubeArray && !layers.is_multiple_of(6))
        || (access != Access::Sample && end != mip + 1)
    {
        return Err("incompatible texture view".into());
    }
    Ok((mip as u32, (end - mip) as u32, a as u32, layers as u32))
}

pub(in crate::rdg) fn view(
    arena: &Arena,
    u: &Use,
    dim: wgpu::TextureViewDimension,
) -> Result<wgpu::TextureView, String> {
    subview(arena.texture(u.resource)?, 1, u, dim)
}

fn subview(
    t: &wgpu::Texture,
    rows: u32,
    u: &Use,
    dim: wgpu::TextureViewDimension,
) -> Result<wgpu::TextureView, String> {
    let (mip, mips, layer, layers) =
        view_limits(&u.range, t.mip_level_count(), dim, u.access, rows)?;
    let v = t.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(dim),
        base_mip_level: mip,
        mip_level_count: Some(mips),
        base_array_layer: layer,
        array_layer_count: Some(layers),
        usage: Some(execute::texture_use(u.access).0),
        aspect: if t.format().is_depth_stencil_format() && u.access == Access::Sample {
            wgpu::TextureAspect::DepthOnly
        } else {
            wgpu::TextureAspect::All
        },
        ..Default::default()
    });
    inspect::frame::view_rows(&v, u.range.clone(), rows);
    Ok(v)
}

pub(super) fn bind(
    arena: &Arena,
    uses: &[Use],
    desc: &[Binding],
    forwarded: Option<&BTreeMap<usize, (Physical, u64)>>,
    layout: impl Fn(u32) -> wgpu::BindGroupLayout,
) -> Result<Vec<wgpu::BindGroup>, String> {
    let d = &arena.device;
    let source = |i: usize| forwarded.and_then(|map| map.get(&i));
    let limits = d.limits();
    let mut groups = Vec::new();
    let Some(last) = desc.last() else {
        return Ok(groups);
    };
    if last.group >= limits.max_bind_groups {
        return Err("too many bind groups".into());
    }
    for group in 0..=last.group {
        let fields = || desc.iter().filter(|b| b.group == group);
        let mut textures = BTreeMap::new();
        let mut samplers = BTreeMap::new();
        for b in fields() {
            if let Location::Sampler(s) = &b.location {
                samplers.insert(b.binding, d.create_sampler(&s.0));
            }
            if let Location::Texture(i, dim, rows) = b.location {
                let u = &uses[i];
                let image = match source(i) {
                    Some((Physical::Texture(t), 0))
                        if u.access == Access::Sample
                            && rows == 1
                            && u.range.end - u.range.start
                                == u64::from(t.mip_level_count())
                                    * u64::from(t.depth_or_array_layers()) =>
                    {
                        subview(
                            t,
                            1,
                            &u.resource.at(0..u.range.end - u.range.start, u.access),
                            dim,
                        )?
                    }
                    Some(_) => return Err("invalid forwarded texture binding".into()),
                    None => subview(arena.texture(u.resource)?, rows, u, dim)?,
                };
                textures.insert(i, image);
            }
        }
        let mut entries = Vec::new();
        for b in fields() {
            let resource = match &b.location {
                Location::Buffer(i) => {
                    let u = &uses[*i];
                    let (alignment, limit) = if u.access == Access::Uniform {
                        (
                            limits.min_uniform_buffer_offset_alignment,
                            limits.max_uniform_buffer_binding_size,
                        )
                    } else {
                        (
                            limits.min_storage_buffer_offset_alignment,
                            limits.max_storage_buffer_binding_size,
                        )
                    };
                    let count = u.range.end - u.range.start;
                    if !u.range.start.is_multiple_of(u64::from(alignment.max(1))) || count > limit {
                        return Err("binding violates device offset or size limits".into());
                    }
                    let (buffer, offset) = match source(*i) {
                        Some((Physical::Buffer(b), 0))
                            if !u.access.writes() && b.size() == count =>
                        {
                            (b, 0)
                        }
                        Some(_) => return Err("invalid forwarded buffer binding".into()),
                        None => (
                            arena.buffer(u.resource)?,
                            arena.offset(u.resource) + u.range.start,
                        ),
                    };
                    wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer,
                        offset,
                        size: wgpu::BufferSize::new(count),
                    })
                }
                Location::Texture(i, _, _) => wgpu::BindingResource::TextureView(&textures[i]),
                Location::Sampler(_) => wgpu::BindingResource::Sampler(&samplers[&b.binding]),
            };
            entries.push(wgpu::BindGroupEntry {
                binding: b.binding,
                resource,
            });
        }
        groups.push(d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("RDG reflected inputs"),
            layout: &layout(group),
            entries: &entries,
        }))
    }
    Ok(groups)
}
