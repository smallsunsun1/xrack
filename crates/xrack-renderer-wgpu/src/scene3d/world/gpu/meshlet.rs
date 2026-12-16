//! Same-frame, conservative hierarchical depth. No visibility readback
//! participates in choosing the geometry sent to the color pass.
use super::*;

pub(super) struct Inputs<'a> {
    pub uniforms: &'a Buffer,
    pub actors: &'a Buffer,
    pub mesh: &'a Buffer,
    pub poses: &'a Buffer,
    pub pose_map: &'a Buffer,
    pub visible: &'a Buffer,
    pub ranges: &'a Buffer,
}

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

struct Level {
    parameters: Buffer,
    size: [u32; 2],
    group: Option<wgpu::BindGroup>,
}
struct Pyramid {
    size: [u32; 2],
    reverse: bool,
    data: Buffer,
    levels: Vec<Level>,
    test: wgpu::BindGroup,
    select: wgpu::BindGroup,
}
impl Pyramid {
    fn new(d: &Device, size: [u32; 2], reverse: bool, pass: &Meshlets) -> Result<Self> {
        let mut input = size;
        let mut read = 0u32;
        let mut write = 0u32;
        let mut levels = vec![];
        loop {
            let [w, h] = input;
            let mut bytes = vec![];
            words(&mut bytes, [w, h, read, write, u32::from(reverse), 0, 0, 0]);
            let parameters = buffer(d, "Hi-Z level", &bytes, Use::UNIFORM);
            input = input.map(|v| v.div_ceil(2));
            levels.push(Level {
                parameters,
                size: input,
                group: None,
            });
            read = write;
            write = write
                .checked_add(input[0] * input[1])
                .ok_or("depth pyramid overflow")?;
            if input == [1, 1] {
                break;
            }
        }
        let bytes = 8 * u64::from(write);
        if bytes
            > d.limits()
                .max_storage_buffer_binding_size
                .min(d.limits().max_buffer_size)
        {
            return Err("depth pyramid exceeds hardware storage limit".into());
        }
        let data = storage(d, "Depth interval pyramid", bytes, Use::empty());
        for level in levels.iter_mut().skip(1) {
            level.group = Some(bind(
                d,
                &pass.reduce.get_bind_group_layout(0),
                &[(0, &level.parameters), (1, &data)],
            ));
        }
        let mut resources = pass.inputs.iter().map(|(k, b)| (*k, b)).collect::<Vec<_>>();
        resources.push((7, &data));
        let test = bind(d, &pass.test.get_bind_group_layout(0), &resources);
        let mut requested = pass
            .selection
            .iter()
            .map(|(k, b)| (*k, b))
            .collect::<Vec<_>>();
        requested.push((7, &data));
        let select = bind(d, &pass.select.get_bind_group_layout(0), &requested);
        Ok(Self {
            select,
            size,
            reverse,
            data,
            levels,
            test,
        })
    }
}

pub(super) struct Meshlets {
    pub stride: u32,
    pub clusters: Buffer,
    pub order: Buffer,
    pub args: Buffer,
    occluders: Vec<u64>,
    depth: [wgpu::RenderPipeline; 2],
    raster: [wgpu::BindGroup; 2],
    seed: wgpu::ComputePipeline,
    reduce: wgpu::ComputePipeline,
    test: wgpu::ComputePipeline,
    select: wgpu::ComputePipeline,
    selection: Vec<(u32, Buffer)>,
    grid: Buffer,
    pack: Compute,
    inputs: Vec<(u32, Buffer)>,
    pyramid: Option<Pyramid>,
    view: Option<wgpu::TextureView>,
}
fn storage(device: &Device, name: &str, bytes: u64, usage: Use) -> Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(name),
        size: bytes,
        usage: Use::STORAGE | usage,
        mapped_at_creation: false,
    })
}
fn bind(
    device: &Device,
    layout: &wgpu::BindGroupLayout,
    buffers: &[(u32, &Buffer)],
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Meshlet resources"),
        layout,
        entries: &buffers
            .iter()
            .map(|&(binding, b)| wgpu::BindGroupEntry {
                binding,
                resource: b.as_entire_binding(),
            })
            .collect::<Vec<_>>(),
    })
}
fn dispatch(
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::ComputePipeline,
    group: &wgpu::BindGroup,
    label: &str,
    [x, y]: [u32; 2],
) {
    let mut pass = crate::viewport_gpu_timing::compute_pass(
        encoder,
        &wgpu::ComputePassDescriptor {
            label: Some(label),
            timestamp_writes: None,
        },
    );
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.dispatch_workgroups(x, y, 1);
}
impl Meshlets {
    pub fn new(device: &Device, catalog: &Catalog, capacity: u32, i: Inputs<'_>) -> Result<Self> {
        let stride = catalog.max_triangles.div_ceil(64);
        let count = u64::from(stride) * u64::from(capacity);
        let limits = device.limits();
        if count > 1_048_576
            || count * 16
                > limits
                    .max_storage_buffer_binding_size
                    .min(limits.max_buffer_size)
            || limits.max_storage_buffers_per_shader_stage < 8
            || stride > limits.max_compute_workgroups_per_dimension
        {
            return Err("meshlet working set exceeds device budget, split this batch".into());
        }
        let mut occluders = Vec::new();
        for &key in &catalog.scene.occluders {
            let &start = catalog
                .roots
                .get(key as usize)
                .ok_or("unknown occluder mesh")?;
            for k in start..catalog.ranges[start as usize][3] {
                occluders.push(16 * u64::from(k + 1));
            }
        }
        occluders.sort_unstable();
        occluders.dedup();
        let clusters = storage(device, "Meshlet descriptors", count * 16, Use::empty());
        let bins = catalog.ranges.len() as u64;
        let order = storage(
            device,
            "Visible meshlet indices",
            (count + bins) * 4,
            Use::empty(),
        );
        let args = storage(
            device,
            "Meshlet draw and statistics",
            48 + bins * 16,
            Use::COPY_SRC | Use::COPY_DST | Use::INDIRECT,
        );
        let src = shader(
            device,
            "Meshlet visibility",
            concat!(
                include_str!("../geometry.wgsl"),
                "\n",
                include_str!("../meshlet.wgsl")
            ),
        );
        let depth = [false, true].map(|reverse| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Occluder depth"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &src,
                    entry_point: Some("depth_vertex"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(if reverse {
                        wgpu::CompareFunction::GreaterEqual
                    } else {
                        wgpu::CompareFunction::LessEqual
                    }),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: None,
                multiview_mask: None,
                cache: None,
            })
        });
        let raster = std::array::from_fn(|k| {
            bind(
                device,
                &depth[k].get_bind_group_layout(0),
                &[
                    (0, i.uniforms),
                    (1, i.actors),
                    (2, i.mesh),
                    (3, i.poses),
                    (14, i.pose_map),
                    (4, i.visible),
                ],
            )
        });
        let hz = shader(device, "Hi-Z reduction", include_str!("../hiz.wgsl"));
        let make = |module: &wgpu::ShaderModule, name: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: None,
                module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let seed = make(&hz, "seed");
        let reduce = make(&hz, "reduce_depth");
        let test = make(&src, "test_meshlets");
        let select = make(&src, "select_meshlets");
        let grid = storage(
            device,
            "Meshlet refinement dispatch",
            12,
            Use::INDIRECT | Use::COPY_DST,
        );
        let refine = storage(
            device,
            "Partial actor jobs",
            u64::from(capacity) * 16,
            Use::empty(),
        );
        let selection = [
            (0, i.uniforms),
            (1, i.actors),
            (4, i.visible),
            (5, &refine),
            (6, i.ranges),
            (8, &clusters),
            (9, &args),
            (11, &grid),
        ]
        .map(|(k, b)| (k, b.clone()))
        .to_vec();
        let pack = Compute::new(
            device,
            &src,
            "pack_meshlets",
            &[&[
                (0, i.uniforms),
                (6, i.ranges),
                (8, &clusters),
                (9, &args),
                (10, &order),
            ]],
        );
        let inputs = [
            (0, i.uniforms),
            (1, i.actors),
            (2, i.mesh),
            (3, i.poses),
            (14, i.pose_map),
            (5, &refine),
            (8, &clusters),
            (9, &args),
        ]
        .map(|(k, b)| (k, b.clone()))
        .to_vec();
        Ok(Self {
            select,
            selection,
            grid,
            stride,
            clusters,
            order,
            args,
            occluders,
            depth,
            raster,
            seed,
            reduce,
            test,
            pack,
            inputs,
            pyramid: None,
            view: None,
        })
    }
    pub fn resize(
        &mut self,
        d: &Device,
        size: [u32; 2],
        reverse: bool,
        enabled: bool,
        lease: &mut budget::Lease,
    ) -> Result<()> {
        let size = if enabled { size } else { [1, 1] };
        if self
            .pyramid
            .as_ref()
            .is_none_or(|p| p.size != size || p.reverse != reverse)
        {
            let mut dims = size;
            let mut bytes = 0u64;
            loop {
                dims = dims.map(|n| n.div_ceil(2));
                bytes += u64::from(dims[0]) * u64::from(dims[1]) * 8 + 32;
                if dims == [1, 1] {
                    break;
                }
            }
            let old = self
                .pyramid
                .as_ref()
                .map_or(0, |p| p.data.size() + 32 * p.levels.len() as u64);
            lease.charge(budget::Storage::Depth, bytes)?;
            match Pyramid::new(d, size, reverse, self) {
                Ok(p) => self.pyramid = Some(p),
                Err(e) => {
                    lease.charge(budget::Storage::Depth, old)?;
                    return Err(e);
                }
            }
        }
        Ok(())
    }
    pub fn depth(
        &mut self,
        d: &Device,
        enc: &mut wgpu::CommandEncoder,
        targets: &mut crate::transient_textures::TransientTextures,
        indirect: &Buffer,
    ) -> Result<()> {
        let p = self.pyramid.as_ref().ok_or("depth pyramid unavailable")?;
        let (texture, _) = targets.acquire_render_view(d, p.size, DEPTH);
        let view = texture.create_view(&Default::default());
        let pass = crate::viewport_gpu_timing::render_pass(
            enc,
            &wgpu::RenderPassDescriptor {
                label: Some("Occluder depth"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(if p.reverse { 0. } else { 1. }),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            },
        );
        let k = usize::from(p.reverse);
        let mut raw = pass.untracked();
        raw.set_pipeline(&self.depth[k]);
        raw.set_bind_group(0, &self.raster[k], &[]);
        for &offset in &self.occluders {
            raw.draw_indirect(indirect, offset);
        }
        drop(raw);
        self.view = Some(view);
        Ok(())
    }
    pub fn reduce(&mut self, d: &Device, enc: &mut wgpu::CommandEncoder) -> Result<()> {
        let p = self.pyramid.as_ref().ok_or("missing depth levels")?;
        let view = self.view.take().ok_or("missing occluder pass")?;
        let seed = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Hi-Z input"),
            layout: &self.seed.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: p.levels[0].parameters.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: p.data.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
            ],
        });
        for l in &p.levels {
            let (pipeline, group) = l
                .group
                .as_ref()
                .map_or((&self.seed, &seed), |g| (&self.reduce, g));
            dispatch(
                enc,
                pipeline,
                group,
                "Hi-Z reduce",
                l.size.map(|n| n.div_ceil(8)),
            );
        }
        Ok(())
    }
    pub fn cull(&self, enc: &mut wgpu::CommandEncoder, count: u32) -> Result<()> {
        let p = self.pyramid.as_ref().ok_or("missing meshlet pyramid")?;
        enc.clear_buffer(&self.args, 0, None);
        if count > 0 {
            enc.clear_buffer(&self.grid, 0, None);
            dispatch(
                enc,
                &self.select,
                &p.select,
                "Meshlet bounds",
                [count.div_ceil(64), 1],
            );
            let mut pass = crate::viewport_gpu_timing::compute_pass(
                enc,
                &wgpu::ComputePassDescriptor {
                    label: Some("Meshlet test"),
                    timestamp_writes: None,
                },
            );
            pass.set_pipeline(&self.test);
            pass.set_bind_group(0, &p.test, &[]);
            pass.dispatch_workgroups_indirect(&self.grid, 0);
        }
        self.pack.dispatch(enc, 0, [1; 3]);
        Ok(())
    }
}
