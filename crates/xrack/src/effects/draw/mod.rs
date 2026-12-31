use super::{GpuSystem, Usage, data, fx, w};
use crate::renderer::SceneExtensionDepth;
use std::collections::HashMap;
mod volume;

#[derive(Clone, Copy)]
pub struct Vertex {
    pub position: fx::V3,
    pub normal: fx::V3,
    pub uv: [f32; 2],
}

#[derive(Clone, Copy, Debug)]
pub struct Projection {
    pub clip: [[f32; 4]; 4],
    pub origin: fx::V3,
    pub scale: f32,
    pub sun: fx::V4,
    pub reverse_depth: bool,
    /// Depth softening in hardware depth coordinates. Zero gives a hard edge.
    pub softness: f32,
}
impl Projection {
    pub fn world(camera: crate::runtime::scene3d::SceneCamera) -> Self {
        Self {
            clip: camera.clip_rows(),
            origin: [0.; 3],
            scale: 1.,
            sun: [0.36, 0.48, 0.8, 0.3],
            reverse_depth: camera.reverse_depth(),
            softness: 0.,
        }
    }
    pub fn canvas(width: f32, height: f32) -> Self {
        Self {
            clip: [
                [2. / width, 0., 0., -1.],
                [0., -2. / height, 0., 1.],
                [0., 0., 0., 0.5],
                [0., 0., 0., 1.],
            ],
            origin: [0.; 3],
            scale: 1.,
            sun: [0., 0., 1., 0.32],
            reverse_depth: false,
            softness: 0.,
        }
    }
    /// Frame a local effect at the center of a canvas. Keep the authored
    /// vertical axis, including when the same view is baked to a texture.
    pub fn centered(space: fx::Space, width: f32, height: f32, pixels_per_unit: f32) -> Self {
        let mut projection = Self::canvas(width, height);
        if space == fx::Space::World {
            projection.clip[1] = [0., 2. / height, 0., -1.];
        }
        projection.origin = [width * 0.5, height * 0.5, 0.];
        projection.scale = pixels_per_unit;
        projection
    }
}
pub struct Surface<'a> {
    pub target: &'a w::TextureView,
    pub format: w::TextureFormat,
    pub size: [u32; 2],
    pub scissor: Option<[u32; 4]>,
    pub depth: Option<SceneExtensionDepth<'a>>,
    pub clear: bool,
}
pub struct Streams<'a> {
    pub values: &'a [fx::V4],
    pub program: &'a fx::Compiled,
    pub tick: u64,
    pub particles: &'a w::Buffer,
    pub trails: &'a w::Buffer,
    pub volume: Option<&'a w::Buffer>,
}
impl GpuSystem {
    pub fn streams(&self) -> Streams<'_> {
        Streams {
            program: &self.program,
            volume: self.volume_buffer(),
            values: &self.values,
            tick: self.tick,
            particles: &self.particles,
            trails: &self.trails,
        }
    }
}
/// A software simulation can publish the identical vertex-stream layout.
/// This is also useful when scrubbing an offline simulation cache.
pub struct Upload {
    volume: Option<w::Buffer>,
    particles: w::Buffer,
    trails: w::Buffer,
}
impl Upload {
    pub fn new(device: &w::Device, state: &fx::Instance) -> Result<Self, String> {
        let count = state.program().count.max(1);
        if u64::from(count) * super::STRIDE > device.limits().max_storage_buffer_binding_size {
            return Err("Particle upload exceeds the binding limit".into());
        }
        let mut positions = vec![[0u32; 4]; state.program().trail_points.max(1)];
        let mut body = Vec::with_capacity(count as usize * super::WORDS);
        for (i, p) in state.particles().iter().enumerate() {
            body.extend(p.words());
            if !p.alive() {
                continue;
            }
            let layer = &state.program().emitters[p.tag[0] as usize];
            let n = layer.trail_count;
            if n == 0 {
                continue;
            }
            let base = layer.trail_base + (i - layer.start as usize) * n;
            for (j, t) in state.trail(i).iter().rev().enumerate() {
                let [x, y, z] = t.position;
                positions[base + ((state.tick() - 1 - j as u64) % n as u64) as usize] =
                    [x, y, z, t.width].map(f32::to_bits);
            }
        }
        body.resize(count as usize * super::WORDS, 0);
        let volume = if let Some(flow) = state.flow() {
            if flow.voxels().len() as u64 * 32 > device.limits().max_storage_buffer_binding_size {
                return Err("Volume upload exceeds the device binding limit".into());
            }
            let words = flow
                .voxels()
                .iter()
                .flat_map(|v| v.words())
                .collect::<Vec<_>>();
            Some(data(device, "Offline smoke state", &words, Usage::STORAGE))
        } else {
            None
        };
        Ok(Self {
            volume,
            particles: data(device, "Authored particle state", &body, Usage::STORAGE),
            trails: data(
                device,
                "Authored particle history",
                positions.as_flattened(),
                Usage::STORAGE,
            ),
        })
    }
    pub fn streams<'a>(&'a self, state: &'a fx::Instance) -> Streams<'a> {
        Streams {
            program: state.program(),
            volume: self.volume.as_ref(),
            values: state.uniforms(),
            tick: state.tick(),
            particles: &self.particles,
            trails: &self.trails,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Placement<'a> {
    pub layer: fx::CanvasSlot,
    pub stencil: Option<(&'a w::TextureView, u32, bool)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Key {
    format: w::TextureFormat,
    depth: u32,
    additive: bool,
    mask: Option<(u32, bool)>,
}
struct Batch {
    pipeline: w::RenderPipeline,
    bind: w::BindGroup,
    vertices: u32,
    instances: std::ops::Range<u32>,
}
pub struct Painter {
    device: w::Device,
    pipelines: HashMap<Key, w::RenderPipeline>,
    volumes: HashMap<(w::TextureFormat, u32), w::RenderPipeline>,
    images: HashMap<String, w::TextureView>,
    meshes: HashMap<String, (w::Buffer, u32)>,
    empty: w::TextureView,
    stub: w::Buffer,
    sampler: w::Sampler,
}
impl Painter {
    pub fn new(device: &w::Device) -> Self {
        let empty = device
            .create_texture(&w::TextureDescriptor {
                label: Some("Untextured effect"),
                size: w::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: w::TextureDimension::D2,
                format: w::TextureFormat::Rgba8Unorm,
                usage: w::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        Self {
            device: device.clone(),
            empty,
            images: HashMap::new(),
            meshes: HashMap::new(),
            pipelines: HashMap::new(),
            volumes: HashMap::new(),
            stub: super::storage(device, "Empty effect geometry", 48),
            sampler: device.create_sampler(&w::SamplerDescriptor {
                mag_filter: w::FilterMode::Linear,
                min_filter: w::FilterMode::Linear,
                ..Default::default()
            }),
        }
    }
    pub fn set_image(&mut self, name: String, image: w::TextureView) -> Result<(), String> {
        let t = image.texture();
        if name.is_empty()
            || t.dimension() != w::TextureDimension::D2
            || t.depth_or_array_layers() != 1
            || t.sample_count() != 1
            || !t.usage().contains(w::TextureUsages::TEXTURE_BINDING)
            || !matches!(
                t.format().sample_type(None, Some(self.device.features())),
                Some(w::TextureSampleType::Float { filterable: true })
            )
        {
            return Err("An effect sheet needs a filterable 2D image".into());
        }
        self.images.insert(name, image);
        Ok(())
    }
    pub fn set_mesh(&mut self, name: String, vertices: &[Vertex]) -> Result<(), String> {
        if name.is_empty()
            || vertices.is_empty()
            || !vertices.len().is_multiple_of(3)
            || vertices.len() as u64 * 48 > self.device.limits().max_storage_buffer_binding_size
        {
            return Err("Expected a triangle list within the device limit".into());
        }
        let mut words = vec![];
        for v in vertices {
            let [x, y, z] = v.position;
            let [a, b, c] = v.normal;
            let [u, t] = v.uv;
            let values = [x, y, z, 1., a, b, c, 0., u, t, 0., 0.];
            if !values.iter().all(|x| x.is_finite()) {
                return Err("Invalid effect vertex".into());
            }
            words.extend(values.map(f32::to_bits));
        }
        self.meshes.insert(
            name,
            (
                data(&self.device, "Effect mesh", &words, Usage::STORAGE),
                vertices.len() as u32,
            ),
        );
        Ok(())
    }

    fn pipeline(&mut self, key: Key) -> w::RenderPipeline {
        self.pipelines.entry(key).or_insert_with(||{
            let src=include_str!("../draw.wgsl");
            let source=if key.depth>0{
                let ty=if key.depth>1{"texture_depth_multisampled_2d"}else{"texture_depth_2d"};
                let depth_check=format!(r#"
                let at=clamp(vec2i(v.pos.xy),vec2i(0),vec2i(textureDimensions(opaque))-1);
                var vis=0.;
                for(var i=0i;i<{};i++){{
                    let d=textureLoad(opaque,at,i);
                    let gap=select(d-v.pos.z,v.pos.z-d,view.extent.z>0.);
                    vis+=select(clamp(gap/max(1e-8,view.extent.w),0.,1.),step(0.,gap),view.extent.w<=0.);
                }}
                coverage*=vis/{}.0;"#,key.depth,key.depth);
                src.replace("// DEPTH_DECLARATION",&format!("@group(0) @binding(6) var opaque:{ty};")).replace("// DEPTH_TEST",&depth_check)
            }else{src.to_string()};
            let shader=self.device.create_shader_module(w::ShaderModuleDescriptor{label:Some("Effect graph draw"),source:w::ShaderSource::Wgsl(source.into())});
            let mut blend=w::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
            if key.additive{blend.color.dst_factor=w::BlendFactor::One;}
            self.device.create_render_pipeline(&w::RenderPipelineDescriptor{
                label:Some("Particle surface"),layout:None,
                vertex:w::VertexState{module:&shader,entry_point:Some("vertex_main"),compilation_options:Default::default(),buffers:&[]},
                primitive:Default::default(),depth_stencil:key.mask.map(|(mask,outside)|{
                    let face=w::StencilFaceState{
                        compare:if outside{w::CompareFunction::NotEqual}else{w::CompareFunction::Equal},
                        ..w::StencilFaceState::IGNORE
                    };
                    w::DepthStencilState{format:w::TextureFormat::Stencil8,depth_write_enabled:Some(false),depth_compare:Some(w::CompareFunction::Always),stencil:w::StencilState{front:face,back:face,read_mask:mask,write_mask:0},bias:Default::default()}
                }),multisample:Default::default(),
                fragment:Some(w::FragmentState{module:&shader,entry_point:Some("fragment_main"),compilation_options:Default::default(),
                    targets:&[Some(w::ColorTargetState{format:key.format,blend:Some(blend),write_mask:w::ColorWrites::ALL})]}),
                multiview_mask:None,cache:None,
            })
        }).clone()
    }
    fn batch(
        &mut self,
        streams: &Streams<'_>,
        surface: &Surface<'_>,
        projection: Projection,
        e: &fx::CompiledEmitter,
        output: &fx::Output,
        mask: Option<(u32, bool)>,
    ) -> Result<Batch, String> {
        let mut options = [0f32; 4];
        let mut route = [e.start, 0, 0, 0];
        let mut sheet = [0.; 4];
        let mut key_image = None;
        let mut key_mesh = None;
        let mut vertices = 6;
        let mut additive = false;
        let kind = match output {
            fx::Output::Sprite {
                sheet: picture,
                additive: blend,
            } => {
                if let Some(s) = picture {
                    sheet = [s.columns as f32, s.rows as f32, s.fps, 1.];
                    key_image = Some(&s.image);
                }
                additive = *blend;
                0
            }
            fx::Output::Mesh { asset } => {
                key_mesh = Some(asset);
                1
            }
            fx::Output::Ribbon { width, taper, .. } => {
                options = [*width, *taper, 0., 0.];
                vertices = 6 * (e.trail_count as u32).saturating_sub(1);
                2
            }
            fx::Output::Beam {
                target,
                steps,
                branches,
                jitter,
            } => {
                route = [
                    e.start,
                    streams
                        .program
                        .attribute(target)
                        .ok_or("Invalid beam target")? as u32,
                    *steps,
                    *branches,
                ];
                vertices = 6 * steps * (branches + 1);
                additive = true;
                options[2] = *jitter;
                3
            }
            fx::Output::Light { range, intensity } => {
                options = [*range, *intensity, 0., 0.];
                additive = true;
                4
            }
            fx::Output::Volume { density } => {
                options[3] = *density;
                5
            }
        };
        let key = Key {
            format: surface.format,
            additive,
            depth: surface.depth.map_or(0, |d| d.sample_count),
            mask,
        };
        let pipeline = self.pipeline(key);
        let mesh = if let Some(name) = key_mesh {
            let (b, n) = self
                .meshes
                .get(name)
                .ok_or_else(|| format!("Missing particle mesh '{name}'"))?;
            vertices = *n;
            b
        } else {
            &self.stub
        };
        let image = if let Some(name) = key_image {
            self.images
                .get(name)
                .ok_or_else(|| format!("Missing particle sheet '{name}'"))?
        } else {
            &self.empty
        };
        let mut words: Vec<_> = projection
            .clip
            .into_iter()
            .flatten()
            .map(f32::to_bits)
            .collect();
        let [x, y, z] = projection.origin;
        let [w, h] = surface.size;
        words.extend(
            [
                w as f32,
                h as f32,
                if projection.reverse_depth { 1. } else { 0. },
                e.layer.soft_depth.unwrap_or(projection.softness),
                x,
                y,
                z,
                projection.scale,
            ]
            .map(f32::to_bits),
        );
        words.extend([
            kind,
            streams.tick as u32,
            e.trail_base as u32,
            e.trail_count as u32,
        ]);
        words.extend(route);
        words.extend(options.map(f32::to_bits));
        words.extend(sheet.map(f32::to_bits));
        words.extend(projection.sun.map(f32::to_bits));
        for op in &e.layer.shading {
            words.extend(op.encode().into_iter().flatten().map(f32::to_bits));
        }
        words.resize(44 + 12 * 12, 0);
        let params = data(&self.device, "Effect projection", &words, Usage::UNIFORM);
        let mut entries: Vec<_> = [&params, streams.particles, streams.trails, mesh]
            .iter()
            .enumerate()
            .map(|(i, b)| w::BindGroupEntry {
                binding: i as u32,
                resource: b.as_entire_binding(),
            })
            .collect();
        entries.push(w::BindGroupEntry {
            binding: 4,
            resource: w::BindingResource::TextureView(image),
        });
        entries.push(w::BindGroupEntry {
            binding: 5,
            resource: w::BindingResource::Sampler(&self.sampler),
        });
        if let Some(d) = surface.depth {
            entries.push(w::BindGroupEntry {
                binding: 6,
                resource: w::BindingResource::TextureView(d.view),
            })
        }
        let bind = self.device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("Particle material"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        Ok(Batch {
            pipeline,
            bind,
            vertices,
            instances: e.start..e.start + e.count,
        })
    }
    pub fn draw(
        &mut self,
        encoder: &mut w::CommandEncoder,
        streams: Streams<'_>,
        surface: Surface<'_>,
        projection: Projection,
    ) -> Result<usize, String> {
        self.draw_placed(encoder, streams, surface, projection, None)
    }
    pub(super) fn draw_placed(
        &mut self,
        encoder: &mut w::CommandEncoder,
        streams: Streams<'_>,
        surface: Surface<'_>,
        projection: Projection,
        placement: Option<Placement<'_>>,
    ) -> Result<usize, String> {
        let stencil = placement.and_then(|p| p.stencil);
        if surface.size.contains(&0)
            || surface.target.texture().sample_count() != 1
            || !projection
                .clip
                .iter()
                .flatten()
                .chain(projection.sun.iter())
                .chain(projection.origin.iter())
                .all(|x| x.is_finite())
            || !projection.scale.is_finite()
            || !projection.softness.is_finite()
        {
            return Err("Invalid effect projection".into());
        }
        let mut batches = Vec::new();
        if streams.program.flow.is_some() && placement.is_none_or(|p| p.layer.ordinary()) {
            batches.push(self.volume(&streams, &surface, projection)?);
        }
        for e in &streams.program.emitters {
            if e.count == 0 || placement.is_some_and(|p| p.layer != e.layer.canvas) {
                continue;
            }
            for o in &e.layer.outputs {
                let b = self.batch(
                    &streams,
                    &surface,
                    projection,
                    e,
                    o,
                    stencil.map(|(_, mask, outside)| (mask, outside)),
                )?;
                if b.vertices > 0 {
                    batches.push(b);
                }
            }
        }
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("Draw game effects"),
            depth_stencil_attachment: stencil.map(|(view, _, _)| {
                w::RenderPassDepthStencilAttachment {
                    view,
                    depth_ops: None,
                    stencil_ops: Some(w::Operations {
                        load: w::LoadOp::Load,
                        store: w::StoreOp::Store,
                    }),
                }
            }),
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: surface.target,
                resolve_target: None,
                depth_slice: None,
                ops: w::Operations {
                    load: if surface.clear {
                        w::LoadOp::Clear(w::Color::TRANSPARENT)
                    } else {
                        w::LoadOp::Load
                    },
                    store: w::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        if let Some([x, y, w, h]) = surface.scissor {
            pass.set_scissor_rect(x, y, w, h);
        }
        if let Some((_, mask, _)) = stencil {
            pass.set_stencil_reference(mask);
        }
        for b in &batches {
            pass.set_pipeline(&b.pipeline);
            pass.set_bind_group(0, &b.bind, &[]);
            pass.draw(0..b.vertices, b.instances.clone());
        }
        Ok(batches.len())
    }
}

impl Upload {
    pub(super) fn resident_bytes(&self) -> super::ResidentBytes {
        super::ResidentBytes {
            particles: self.particles.size(),
            trails: self.trails.size(),
            fluid: self.volume.as_ref().map_or(0, w::Buffer::size),
            ..Default::default()
        }
    }
}
impl Painter {
    pub(super) fn account(&self, bytes: &mut super::ResidentBytes) {
        bytes.meshes = self.stub.size() + self.meshes.values().map(|(v, _)| v.size()).sum::<u64>();
        bytes.images = 4 + self
            .images
            .values()
            .map(|v| {
                let t = v.texture();
                let (w, h) = t.format().block_dimensions();
                let block = u64::from(t.format().block_copy_size(None).unwrap_or_default());
                (0..t.mip_level_count())
                    .map(|mip| {
                        let x = (t.width() >> mip).max(1).div_ceil(w);
                        let y = (t.height() >> mip).max(1).div_ceil(h);
                        u64::from(x) * u64::from(y) * block * u64::from(t.depth_or_array_layers())
                    })
                    .sum::<u64>()
            })
            .sum::<u64>();
    }
}
