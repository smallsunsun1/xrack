use super::light_table as table;
use super::primitive::register_shader_source;
pub(super) const LAYER_LIGHTING: &str = include_str!("layer_lighting.wgsl");
use crate::PaintRegistration;
use std::{borrow::Cow, collections::VecDeque, sync::Arc};
use wgpu::util::DeviceExt;
use xrack_assets::shader2d::{self, texture_binding, uniform_binding};
use xrack_painter::renderer::programs::DevicePrograms as _;
use xrack_runtime::{
    Color, RecordValue,
    shader_uniforms::{ShaderUniformField, pack_uniforms},
};

/// Register WGSL `shade(uv, frame)` for a `CustomRender` on this UI thread.
/// The shader may sample its live `texture-input` with `sample_source(uv)`.
/// Return a straight-alpha RGBA color.
pub fn register_shader_effect(
    name: impl Into<String>,
    wgsl: &str,
) -> Result<PaintRegistration, String> {
    register_shader_source(name.into(), wgsl.to_owned())
}

const CACHED_EFFECTS: usize = 16;

#[derive(Default)]
pub(crate) struct ShaderEffects {
    programs: VecDeque<CachedProgram>,
}

struct CachedProgram {
    source: String,
    textures: usize,
    result: Result<Arc<ShaderProgram>, String>,
}

impl ShaderEffects {
    pub(super) fn program(
        &mut self,
        device: &wgpu::Device,
        source: &str,
        textures: usize,
    ) -> Result<Arc<ShaderProgram>, String> {
        if let Some(index) = self
            .programs
            .iter()
            .position(|entry| entry.source == source && entry.textures == textures)
            && let Some(entry) = self.programs.remove(index)
        {
            let result = entry.result.clone();
            self.programs.push_back(entry);
            return result;
        }
        let program = ShaderProgram::new(device, source, textures).map(Arc::new);
        if source.len() > xrack_assets::shader2d::MAX_SOURCE_BYTES {
            return program;
        }
        if self.programs.len() >= CACHED_EFFECTS {
            self.programs.pop_front();
        }
        self.programs.push_back(CachedProgram {
            source: source.to_owned(),
            textures,
            result: program.clone(),
        });
        program
    }
}

pub(super) struct ShaderProgram {
    lighting: bool,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    empty: wgpu::TextureView,
    sampler: wgpu::Sampler,
    textures: usize,
    uniforms: Vec<ShaderUniformField>,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn precompile(
    device: &wgpu::Device,
    source: &str,
    textures: usize,
) -> Result<(), String> {
    ShaderProgram::compile(device, source, textures).map(drop)
}

struct CompiledEffect {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    uniforms: Vec<ShaderUniformField>,
}

impl ShaderProgram {
    fn compile(
        device: &wgpu::Device,
        source: &str,
        textures: usize,
    ) -> Result<CompiledEffect, String> {
        let lighting = source == LAYER_LIGHTING;
        let shader2d::ShaderSource { wgsl, uniforms } = if lighting {
            shader2d::validated_layer_source(source, textures)?
        } else {
            shader2d::validated_source(source, textures)?
        };
        #[cfg(not(target_arch = "wasm32"))]
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("XRack 2D shader effect"),
            source: crate::rdg::shader_values::source(
                device,
                wgpu::ShaderSource::Wgsl(Cow::Owned(wgsl)),
            ),
        });
        let mut entries = vec![
            uniform_entry(0, 16),
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ];
        entries.extend((0..textures).map(|index| wgpu::BindGroupLayoutEntry {
            binding: texture_binding(index),
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }));
        if !uniforms.is_empty() {
            let slots: usize = uniforms.iter().map(|field| field.kind.slots()).sum();
            entries.push(uniform_entry(
                uniform_binding(textures),
                (slots * 16) as u64,
            ));
        }
        if lighting {
            entries.push(wgpu::BindGroupLayoutEntry {
                binding: uniform_binding(textures) + 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                count: None,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            });
        }
        let layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("XRack 2D shader bindings"),
            entries: &entries,
        });
        let pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("XRack 2D shader pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("XRack 2D shader effect"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("xrack_vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("xrack_fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(format!("invalid WGSL shader effect: {error}"));
        }
        Ok(CompiledEffect {
            layout,
            pipeline,
            uniforms,
        })
    }

    fn new(device: &wgpu::Device, source: &str, textures: usize) -> Result<Self, String> {
        let CompiledEffect {
            layout,
            pipeline,
            uniforms,
        } = Self::compile(device, source, textures)?;
        let transparent = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("XRack missing shader input"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let empty = transparent.create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("XRack 2D shader sampling"),
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Ok(Self {
            lighting: source == LAYER_LIGHTING,
            layout,
            pipeline,
            empty,
            sampler,
            textures,
            uniforms,
        })
    }

    /// Validate application values before handing off any device work.
    pub(super) fn prepare(
        self: &Arc<Self>,
        target: wgpu::TextureView,
        params: [f32; 4],
        inputs: Vec<Option<wgpu::TextureView>>,
        uniforms: Option<&RecordValue>,
        uniform_color: fn(Color) -> [f32; 4],
    ) -> Result<ShaderDraw, String> {
        let words = pack_uniforms(&self.uniforms, uniforms, uniform_color, true)?;
        let lights = self
            .lighting
            .then(|| table::Table::build(uniforms, params, uniform_color))
            .transpose()?;
        Ok(ShaderDraw {
            lights,
            program: self.clone(),
            target,
            params,
            inputs,
            words,
        })
    }
}

pub(crate) struct ShaderDraw {
    lights: Option<table::Table>,
    program: Arc<ShaderProgram>,
    target: wgpu::TextureView,
    params: [f32; 4],
    inputs: Vec<Option<wgpu::TextureView>>,
    words: Vec<[u32; 4]>,
}
impl ShaderDraw {
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn resources(&self) -> (&wgpu::Texture, impl Iterator<Item = &wgpu::Texture>) {
        (
            self.target.texture(),
            self.inputs.iter().flatten().map(|view| view.texture()),
        )
    }
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn table_size(&self) -> Option<[u32; 2]> {
        self.lights.as_ref().map(table::Table::extent)
    }

    pub(crate) fn encode(self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder) {
        self.encode_with_table(device, encoder, None)
    }

    pub(crate) fn encode_with_table(
        self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        table_slot: Option<&std::sync::OnceLock<wgpu::TextureView>>,
    ) {
        let program = &self.program;
        let params = self.params.map(f32::to_ne_bytes);
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("XRack shader parameters"),
            contents: params.as_flattened(),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let uniform_buffer = if self.words.is_empty() {
            None
        } else {
            let bytes: Vec<_> = self
                .words
                .into_iter()
                .flatten()
                .flat_map(u32::to_ne_bytes)
                .collect();
            Some(
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("XRack named effect uniforms"),
                    contents: &bytes,
                    usage: wgpu::BufferUsages::UNIFORM,
                }),
            )
        };
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&program.sampler),
            },
        ];
        entries.extend((0..program.textures).map(|index| {
            let view = self
                .inputs
                .get(index)
                .and_then(Option::as_ref)
                .unwrap_or(&program.empty);
            wgpu::BindGroupEntry {
                binding: texture_binding(index),
                resource: wgpu::BindingResource::TextureView(view),
            }
        }));
        if let Some(uniform_buffer) = &uniform_buffer {
            entries.push(wgpu::BindGroupEntry {
                binding: uniform_binding(program.textures),
                resource: uniform_buffer.as_entire_binding(),
            });
        }
        let lights = self
            .lights
            .map(|table| table.upload(device, encoder, table_slot));
        if let Some(view) = &lights {
            entries.push(wgpu::BindGroupEntry {
                binding: uniform_binding(program.textures) + 1,
                resource: wgpu::BindingResource::TextureView(view),
            });
        }
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XRack shader resources"),
            layout: &program.layout,
            entries: &entries,
        });
        let mut pass = xrack_painter::renderer::timing::render(
            encoder,
            &wgpu::RenderPassDescriptor {
                label: Some("XRack 2D shader effect"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            },
        );
        pass.set_pipeline(&program.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn uniform_entry(binding: u32, bytes: u64) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: wgpu::BufferSize::new(bytes),
        },
        count: None,
    }
}

// Lighting is evaluated in linear RGB. Decode each lamp once per update
// instead of once per covered pixel. User effects keep display RGB.
pub(super) fn linear_rgba(color: Color) -> [f32; 4] {
    let [r, g, b] = xrack_runtime::scene3d::linear_color(color);
    [r, g, b, f32::from(color.0 as u8) / 255.]
}

pub(super) fn display_rgba(color: Color) -> [f32; 4] {
    color
        .0
        .to_be_bytes()
        .map(|channel| f32::from(channel) / 255.0)
}
