//! Optional resident triangle data for the auxiliary sun and bounce passes.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Triangle {
    pub points: [[f32; 3]; 3],
    pub emission: [f32; 3],
}

pub(super) struct Cache {
    faces: Vec<Triangle>,
    resident: Vec<Triangle>,
    hierarchy: tree::Tree,
    nodes: Buffer,
    source: Buffer,
    edits: Buffer,
    repair: Buffer,
    #[cfg(test)]
    pub(super) cells: Buffer,
    pub(super) rebuild: bool,
    base: f32,
    side: u32,
    field: Compute,
    tiny: Compute,
    large: wgpu::RenderPipeline,
    vertices: wgpu::BindGroup,
    coverage: Buffer,
    depth: wgpu::TextureView,
    pub(super) raster: Compute,
    pub(super) light: Compute,
    pub(super) dirty: bool,
}

impl View {
    /// The first two u32 count cells rewritten and full hierarchy queries.
    /// Read with a GPU copy after encode. Both are zero on a clean frame.
    pub fn surface_counters(&self) -> Option<&Buffer> {
        self.cache.as_ref().map(|c| &c.repair)
    }
    /// The XZ footprint matches Config. The vertical interval starts at
    /// base and has the same span. The grid is unsigned to support open
    /// surfaces. Empty geometry restores the analytic proxy-only path.
    pub fn set_surface_mesh(
        &mut self,
        base: f32,
        side: u32,
        faces: &[Triangle],
    ) -> Result<(), String> {
        if faces.is_empty() {
            if self.cache.take().is_some() {
                self.reset();
            }
            return Ok(());
        }
        if self
            .cache
            .as_ref()
            .is_some_and(|c| c.faces == faces && c.side == side && c.base == base)
        {
            return Ok(());
        }
        let cfg = self.cfg;
        let d = &self.device;
        let l = d.limits();
        let origin = [cfg.origin[0], base, cfg.origin[1]];
        let width = cfg.pages_per_axis * cfg.edge;
        let limit = l.max_storage_buffer_binding_size.min(l.max_buffer_size);
        if !(4..=128).contains(&side)
            || !base.is_finite()
            || l.max_storage_buffers_per_shader_stage < 7
            || l.max_compute_workgroup_size_z < 4
            || l.max_bindings_per_bind_group < 17
            || width > l.max_texture_dimension_2d
            || width > 2048
            || u64::from(width).pow(2) * 4 > limit
            || u64::from(side).pow(3) * 16 > limit
            || faces.len() > 65535
            || faces.len() as u64 * 64 > limit
            || faces.len() > l.max_compute_workgroups_per_dimension as usize
            || origin
                .iter()
                .any(|&o| !(o + cfg.span).is_finite() || o + cfg.span <= o)
            || faces.iter().any(|face| {
                face.points
                    .iter()
                    .any(|p| (0..3).any(|i| !(origin[i]..=origin[i] + cfg.span).contains(&p[i])))
                    || face.emission.iter().any(|v| !(0.0..=65504.).contains(v))
            })
        {
            return Err("invalid mesh, field extent or device budget for surface cache".into());
        }
        if let Some(cache) = &mut self.cache
            && cache.side == side
            && cache.base == base
            && cache.faces.len() == faces.len()
        {
            cache.faces.copy_from_slice(faces);
            cache.dirty = cache.rebuild || cache.resident != cache.faces;
            return Ok(());
        }
        let shader = crate::rdg::ComputeModule::new(
            d,
            wgpu::ShaderModuleDescriptor {
                label: Some("Mesh field and hybrid directional shadows"),
                source: wgpu::ShaderSource::Wgsl(
                    concat!(
                        include_str!("../../surface.wgsl"),
                        "\n",
                        include_str!("../../resolve.wgsl")
                    )
                    .into(),
                ),
            },
        );
        let mut header = vec![];
        floats(&mut header, origin);
        floats(&mut header, [cfg.span]);
        words(&mut header, [side, width, faces.len() as u32, 0]);
        let info = buffer(d, "Field domain", &header, Use::UNIFORM);
        let storage = |label, size| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: Use::STORAGE | Use::COPY_DST | Use::COPY_SRC,
                mapped_at_creation: false,
            })
        };
        let hierarchy = tree::Tree::new(faces);
        let source = storage("Dynamic surface triangles", faces.len() as u64 * 64);
        let nodes = storage(
            "Surface acceleration hierarchy",
            hierarchy.len() as u64 * 32,
        );
        let edits = storage("Dirty surface IDs", (1 + 32) * 4);
        let repair = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Surface repair counters"),
            size: 8,
            usage: Use::STORAGE | Use::COPY_SRC | Use::COPY_DST,
            mapped_at_creation: false,
        });
        let owners = storage("Nearest surface by cell", u64::from(side).pow(3) * 4);
        let cells = storage("Distance and surface emission", u64::from(side).pow(3) * 16);
        let coverage = storage("Tiny triangle depth", u64::from(width).pow(2) * 4);
        let depth = crate::scene3d::attachment_view(
            d,
            [width; 2],
            wgpu::TextureFormat::Depth32Float,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            "Large triangle depth",
        );
        let field = Compute::new(
            d,
            &shader,
            "build_field",
            &[&[
                (8, &cells),
                (9, &source),
                (10, &info),
                (13, &nodes),
                (14, &owners),
                (15, &edits),
                (16, &repair),
            ]],
        );
        let tiny = Compute::new(
            d,
            &shader,
            "raster_micro",
            &[&[(9, &source), (10, &info), (12, &coverage)]],
        );
        let large = d.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Large sun triangles"),
            layout: None,
            vertex: wgpu::VertexState {
                module: shader.graphics(d),
                entry_point: Some("large_vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });
        let vertices = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Sun triangle vertices"),
            layout: &large.get_bind_group_layout(0),
            entries: &[(9, &source), (10, &info)].map(|(binding, b)| wgpu::BindGroupEntry {
                binding,
                resource: b.as_entire_binding(),
            }),
        });
        let shade = |label, with_color| {
            let mut kernel = Compute::new(d, &shader, label, &[]);
            let mut inputs = vec![
                (0, &self.params),
                (2, &self.obstacles),
                (3, &self.table),
                (4, &self.atlas),
                (10, &info),
                (12, &coverage),
            ];
            if with_color {
                inputs.extend([(1, &self.input), (5, &self.color), (8, &cells)]);
            }
            let mut entries = inputs
                .into_iter()
                .map(|(binding, b)| wgpu::BindGroupEntry {
                    binding,
                    resource: b.as_entire_binding(),
                })
                .collect::<Vec<_>>();
            entries.push(wgpu::BindGroupEntry {
                binding: 11,
                resource: wgpu::BindingResource::TextureView(&depth),
            });
            kernel
                .groups
                .push(d.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(label),
                    layout: &kernel.pipeline.get_bind_group_layout(0),
                    entries: &entries,
                }));
            kernel
        };
        let raster = shade("raster_pages", false);
        let light = shade("shade_surfaces", true);
        self.cache = Some(Cache {
            faces: faces.to_vec(),
            resident: vec![],
            hierarchy,
            source,
            nodes,
            edits,
            repair,
            rebuild: true,
            #[cfg(test)]
            cells,
            base,
            side,
            field,
            tiny,
            large,
            vertices,
            coverage,
            depth,
            raster,
            light,
            dirty: true,
        });
        self.reset();
        Ok(())
    }
}
impl Cache {
    pub(super) fn expand_shadow_damage(&self, rect: &mut [f32; 4]) {
        if !self.dirty {
            return;
        }
        for (old, new) in self.resident.iter().zip(&self.faces) {
            if old.points == new.points {
                continue;
            }
            for p in old.points.into_iter().chain(new.points) {
                for (axis, k) in [0, 2].into_iter().enumerate() {
                    rect[axis] = rect[axis].min(p[k]);
                    rect[axis + 2] = rect[axis + 2].max(p[k]);
                }
            }
        }
    }

    pub(super) fn prepare(&mut self, d: &Device, enc: &mut wgpu::CommandEncoder) {
        enc.clear_buffer(&self.repair, 0, None);
        if !self.dirty {
            return;
        }
        let updates: Vec<_> = (0..self.faces.len())
            .filter(|&i| self.rebuild || self.resident.get(i) != Some(&self.faces[i]))
            .collect();
        let positions: Vec<_> = updates
            .iter()
            .copied()
            .filter(|&i| self.rebuild || self.resident[i].points != self.faces[i].points)
            .collect();
        let full = self.rebuild || updates.len() > 32;
        let nodes = if self.rebuild || positions.len() > self.faces.len() / 4 {
            self.hierarchy = tree::Tree::new(&self.faces);
            (0..self.hierarchy.len()).collect::<Vec<_>>()
        } else {
            self.hierarchy.refit(&self.faces, positions.iter().copied())
        };
        let mut header = Vec::new();
        words(&mut header, [if full { 0 } else { updates.len() as u32 }]);
        if !full {
            words(&mut header, updates.iter().map(|&i| i as u32));
        }
        let edit = buffer(d, "Surface edits", &header, Use::COPY_SRC);
        enc.copy_buffer_to_buffer(&edit, 0, &self.edits, 0, header.len() as u64);
        upload_rows(d, enc, &self.source, &updates, 64, |out, i| {
            for v in self.faces[i]
                .points
                .into_iter()
                .chain([self.faces[i].emission])
            {
                floats(out, v);
                floats(out, [0.]);
            }
        });
        upload_rows(d, enc, &self.nodes, &nodes, 32, |out, i| {
            self.hierarchy.write(out, i)
        });
        self.field.dispatch(enc, 0, [self.side.div_ceil(4); 3]);
        self.resident.clone_from(&self.faces);
        self.rebuild = false;
        self.dirty = false;
        // Radiance-only edits cannot change the directional depth atlas.
        if positions.is_empty() {
            return;
        }
        enc.clear_buffer(&self.coverage, 0, None);
        self.tiny.dispatch(enc, 0, [self.faces.len() as u32, 1, 1]);
        let mut pass = crate::viewport_gpu_timing::render_pass(
            enc,
            &wgpu::RenderPassDescriptor {
                label: Some("Resident mesh directional depth"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            },
        );
        pass.set_pipeline(&self.large);
        pass.set_bind_group(0, &self.vertices, &[]);
        pass.draw(0..self.faces.len() as u32 * 3, 0..1);
        self.dirty = false;
    }
}

fn upload_rows(
    d: &Device,
    enc: &mut wgpu::CommandEncoder,
    dest: &Buffer,
    ids: &[usize],
    stride: u64,
    mut encode: impl FnMut(&mut Vec<u8>, usize),
) {
    if ids.is_empty() {
        return;
    }
    let mut rows = Vec::with_capacity(ids.len() * stride as usize);
    for &i in ids {
        encode(&mut rows, i);
    }
    let data = buffer(d, "Sparse surface upload", &rows, Use::COPY_SRC);
    let mut first = 0;
    for end in 1..=ids.len() {
        if end == ids.len() || ids[end] != ids[end - 1] + 1 {
            enc.copy_buffer_to_buffer(
                &data,
                first as u64 * stride,
                dest,
                ids[first] as u64 * stride,
                (end - first) as u64 * stride,
            );
            first = end;
        }
    }
}
