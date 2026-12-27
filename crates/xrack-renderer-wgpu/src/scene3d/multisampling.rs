//! Scene sample counts shared by attachments and render pipelines.

use std::{collections::HashMap, fmt::Write};
use wgpu::{Features, TextureFormat, TextureFormatFeatureFlags as FormatFlags};
use xrack_painter::renderer::programs::DevicePrograms as _;
use xrack_runtime::{Node, scene_effect::CaptureAttachment};

use super::{
    COLOR_FORMAT, DEPTH_FORMAT, HDR_FORMAT, screen_lighting,
    transparency::{ACCUMULATION, REVEALAGE},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum SampleCount {
    #[default]
    Single = 1,
    X2 = 2,
    X4 = 4,
    X8 = 8,
}

impl SampleCount {
    pub fn from_count(count: u8) -> Self {
        match count {
            2 => Self::X2,
            4 => Self::X4,
            8 => Self::X8,
            _ => Self::Single,
        }
    }

    pub fn requested(node: &Node) -> Self {
        match node.int("multisample-count") {
            Some(1) => Self::Single,
            Some(2) => Self::X2,
            Some(4) => Self::X4,
            Some(8) => Self::X8,
            _ if node.boolean("multisampling", false) => Self::X4,
            _ => Self::Single,
        }
    }

    pub fn get(self) -> u32 {
        self as u32
    }

    pub fn multisampled(self) -> bool {
        self != Self::Single
    }

    pub fn slot(self) -> usize {
        self.get().ilog2() as usize
    }

    pub fn default_pipeline(self) -> bool {
        matches!(self, Self::Single | Self::X4)
    }

    fn supported(self, formats: FormatFlags) -> Self {
        [Self::X8, Self::X4, Self::X2]
            .into_iter()
            .find(|&count| count <= self && formats.sample_count_supported(count.get()))
            .unwrap_or(Self::Single)
    }
}

pub(super) struct SampleSupport {
    color: FormatFlags,
    hdr: FormatFlags,
    depth: FormatFlags,
    weighted: FormatFlags,
    reflection: FormatFlags,
    indirect: FormatFlags,
    diffuse: FormatFlags,
    capture_formats: HashMap<TextureFormat, FormatFlags>,
    capture_geometry_formats: HashMap<TextureFormat, FormatFlags>,
}

impl Default for SampleSupport {
    fn default() -> Self {
        Self {
            color: FormatFlags::empty(),
            hdr: FormatFlags::empty(),
            depth: FormatFlags::empty(),
            weighted: FormatFlags::empty(),
            reflection: FormatFlags::empty(),
            indirect: FormatFlags::empty(),
            diffuse: FormatFlags::empty(),
            capture_formats: HashMap::new(),
            capture_geometry_formats: HashMap::new(),
        }
    }
}

impl SampleSupport {
    #[cfg(test)]
    pub(in crate::scene3d) fn disable_compact_diffuse(&mut self) {
        self.diffuse = FormatFlags::empty();
    }

    pub fn compact_diffuse(&self, samples: SampleCount) -> bool {
        samples.multisampled() && self.diffuse.sample_count_supported(samples.get())
    }

    pub fn new(adapter: &wgpu::Adapter, features: Features) -> Self {
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let flags = |format: TextureFormat, resolve: bool| {
            let caps = if features.contains(Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES) {
                adapter.get_texture_format_features(format)
            } else {
                format.guaranteed_format_features(features)
            };
            if caps.allowed_usages.contains(usage)
                && (!resolve || caps.flags.contains(FormatFlags::MULTISAMPLE_RESOLVE))
            {
                caps.flags
            } else {
                FormatFlags::empty()
            }
        };
        let capture_formats = [
            TextureFormat::R8Unorm,
            TextureFormat::R16Unorm,
            TextureFormat::R16Float,
            TextureFormat::R32Float,
            TextureFormat::Rg8Unorm,
            TextureFormat::Rg16Float,
            TextureFormat::Rg32Float,
            TextureFormat::Rgba8Unorm,
            HDR_FORMAT,
            TextureFormat::Rgba32Float,
            TextureFormat::Depth16Unorm,
            TextureFormat::Depth24Plus,
            super::capture_stencil::FORMAT,
            DEPTH_FORMAT,
        ]
        .into_iter()
        .filter(|format| features.contains(format.required_features()));
        Self {
            color: flags(COLOR_FORMAT, true),
            hdr: flags(HDR_FORMAT, true),
            depth: flags(DEPTH_FORMAT, false),
            weighted: flags(ACCUMULATION, false) & flags(REVEALAGE, false),
            reflection: flags(screen_lighting::REFLECTION_METADATA_FORMAT, false),
            indirect: flags(screen_lighting::INDIRECT_METADATA_FORMAT, false),
            diffuse: flags(TextureFormat::R16Uint, false) & flags(TextureFormat::R16Float, false),
            capture_formats: capture_formats
                .clone()
                .map(|format| (format, flags(format, !format.is_depth_stencil_format())))
                .collect(),
            capture_geometry_formats: capture_formats
                .map(|format| (format, flags(format, false)))
                .collect(),
        }
    }

    pub fn select(
        &self,
        requested: SampleCount,
        hdr: bool,
        weighted: bool,
        effects: screen_lighting::ScreenSettings,
    ) -> SampleCount {
        if !requested.multisampled() {
            return requested;
        }
        // Screen lighting resolves radiance and then composites deltas into HDR samples.
        let mut formats = self.depth
            & if hdr || effects.active() {
                self.hdr
            } else {
                self.color
            };
        if weighted {
            formats &= self.weighted;
        }
        if effects.indirect.is_some() {
            formats &= self.indirect;
        } else if effects.active() {
            formats &= self.reflection;
        }
        requested.supported(formats)
    }

    pub fn select_geometry_capture(
        &self,
        requested: SampleCount,
        depth: TextureFormat,
        outputs: impl Iterator<Item = TextureFormat>,
    ) -> SampleCount {
        let flags = |format| {
            self.capture_geometry_formats
                .get(&format)
                .copied()
                .unwrap_or_else(FormatFlags::empty)
        };
        let formats = outputs.fold(flags(depth), |supported, format| supported & flags(format));
        requested.supported(formats)
    }

    pub fn select_capture(
        &self,
        requested: SampleCount,
        color: TextureFormat,
        depth: TextureFormat,
        weighted: bool,
    ) -> SampleCount {
        if !requested.multisampled() {
            return requested;
        }
        let flags = |format| {
            self.capture_formats
                .get(&format)
                .copied()
                .unwrap_or_else(FormatFlags::empty)
        };
        let mut supported = flags(color) & flags(depth);
        if weighted {
            supported &= self.weighted;
        }
        requested.supported(supported)
    }
}

/// Restore resolved color when a later stage needs a multisample target.
#[derive(Default)]
pub(super) struct ColorReload {
    layout: Option<wgpu::BindGroupLayout>,
    shader: Option<wgpu::ShaderModule>,
    pipelines: HashMap<(TextureFormat, SampleCount), wgpu::RenderPipeline>,
}

impl ColorReload {
    pub fn record(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        target: &wgpu::TextureView,
        samples: SampleCount,
    ) {
        let layout = self.layout.get_or_insert_with(|| {
            device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("XRack capture color reload"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                }],
            })
        });
        let format = target.texture().format();
        let pipeline = self.pipelines.entry((format, samples)).or_insert_with(|| {
            let shader = self.shader.get_or_insert_with(|| {
                device.cached_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("XRack capture color reload"),
                    source: wgpu::ShaderSource::Wgsl(
                        r#"
@group(0) @binding(0) var source: texture_2d<f32>;
@vertex fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4(2.0 * uv.x - 1.0, 1.0 - 2.0 * uv.y, 0.0, 1.0);
}
@fragment fn fragment(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(source, vec2<i32>(at.xy), 0);
}
"#
                        .into(),
                    ),
                })
            });
            let pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("XRack capture color reload"),
                bind_group_layouts: &[Some(layout)],
                immediate_size: 0,
            });
            device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("XRack reload multisampled capture color"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some("vertex"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some("fragment"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState {
                    count: samples.get(),
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XRack resolved capture color"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(source),
            }],
        });
        let mut pass = crate::viewport_gpu_timing::render_pass(
            encoder,
            &wgpu::RenderPassDescriptor {
                label: Some("XRack capture multisample reload"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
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
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}

type GeometryFormats = [Option<TextureFormat>; CaptureAttachment::ALL.len()];

/// Resolve all the requested geometry outputs using the same covered sample.
#[derive(Default)]
pub(super) struct GeometryResolve {
    pipelines: HashMap<(GeometryFormats, bool), GeometryResolvePipeline>,
}

struct GeometryResolvePipeline {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

impl GeometryResolvePipeline {
    fn new(device: &wgpu::Device, formats: &GeometryFormats, reverse: bool) -> Self {
        let depth = CaptureAttachment::Depth.index();
        let mut shader = include_str!("capture_depth_resolve.wgsl").to_owned();
        let mut outputs = String::new();
        let mut values = String::new();
        let mut targets = Vec::new();
        let mut bindings = vec![geometry_sample_binding(0)];
        for (index, format) in formats.iter().enumerate() {
            let Some(format) = *format else { continue };
            let slot = targets.len();
            targets.push(Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }));
            if index == depth {
                let _ = writeln!(outputs, "@location({slot}) depth: f32,");
                let _ = write!(values, "textureLoad(depth_samples, pixel, sample_index).r,");
            } else {
                let binding = (index + 1) as u32;
                bindings.push(geometry_sample_binding(binding));
                let _ = writeln!(
                    shader,
                    "@group(0) @binding({binding}) var values_{index}: texture_multisampled_2d<f32>;"
                );
                let _ = writeln!(outputs, "@location({slot}) value_{index}: vec4<f32>,");
                let _ = write!(values, "textureLoad(values_{index}, pixel, sample_index),");
            }
        }
        let _ = write!(
            shader,
            "
struct ResolvedGeometry {{
    {outputs}
}}
@fragment
fn fragment(@builtin(position) position: vec4<f32>) -> ResolvedGeometry {{
    let pixel = vec2<i32>(position.xy);
    let sample_index = nearest_sample(pixel);
    return ResolvedGeometry({values});
}}"
        );
        let layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("XRack capture geometry resolve inputs"),
            entries: &bindings,
        });
        let pipeline_layout = device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("XRack capture geometry resolve"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("XRack capture geometry resolve"),
            source: wgpu::ShaderSource::Wgsl(shader.into()),
        });
        let pipeline = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("XRack capture geometry resolve"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &[("reverse_depth", f64::from(reverse))],
                    ..Default::default()
                },
                targets: &targets,
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self { layout, pipeline }
    }
}

fn geometry_sample_binding(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: true,
        },
        count: None,
    }
}

impl GeometryResolve {
    pub fn record(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        samples: &[Option<wgpu::TextureView>; CaptureAttachment::ALL.len()],
        outputs: &[Option<super::color_capture::CapturedTexture>; CaptureAttachment::ALL.len()],
        reverse: bool,
    ) {
        let depth = CaptureAttachment::Depth.index();
        let Some(depth_view) = samples[depth].as_ref() else {
            return;
        };
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(depth_view),
        }];
        let mut attachments = Vec::new();
        let formats = std::array::from_fn(|index| {
            let (sample, output) = samples[index].as_ref().zip(outputs[index].as_ref())?;
            let output = output.render_view();
            if index != depth {
                entries.push(wgpu::BindGroupEntry {
                    binding: (index + 1) as u32,
                    resource: wgpu::BindingResource::TextureView(sample),
                });
            }
            attachments.push(Some(wgpu::RenderPassColorAttachment {
                view: output,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            }));
            Some(output.texture().format())
        });
        if attachments.is_empty() {
            return;
        }
        let pipeline = self
            .pipelines
            .entry((formats, reverse))
            .or_insert_with(|| GeometryResolvePipeline::new(device, &formats, reverse));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XRack capture geometry samples"),
            layout: &pipeline.layout,
            entries: &entries,
        });
        let mut pass = crate::viewport_gpu_timing::render_pass(
            encoder,
            &wgpu::RenderPassDescriptor {
                label: Some("XRack capture geometry resolve"),
                color_attachments: &attachments,
                ..Default::default()
            },
        );
        pass.set_pipeline(&pipeline.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_quality_uses_only_supported_counts_at_or_below_the_request() {
        let samples = FormatFlags::MULTISAMPLE_X4 | FormatFlags::MULTISAMPLE_X8;
        assert_eq!(SampleCount::X8.supported(samples), SampleCount::X8);
        assert_eq!(SampleCount::X4.supported(samples), SampleCount::X4);
        assert_eq!(SampleCount::X2.supported(samples), SampleCount::Single);
        assert_eq!(SampleCount::Single.supported(samples), SampleCount::Single);
        let supported = SampleSupport {
            color: samples,
            depth: samples,
            hdr: samples,
            weighted: FormatFlags::MULTISAMPLE_X4,
            ..Default::default()
        };
        assert_eq!(
            supported.select(SampleCount::X8, false, true, Default::default()),
            SampleCount::X4
        );
    }
}
