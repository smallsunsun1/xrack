//! Offscreen supersampling and a linear-light area resolve.
use std::collections::HashMap;
use xrack_painter::renderer::programs::DevicePrograms as _;

use xrack_runtime::Node;

use super::{COLOR_FORMAT, HDR_FORMAT, buffer};

/// Limit the additional raster area, including at high device pixel ratios.
const EXTRA_PIXELS: f64 = 4_194_304.0;

/// The composited scene texture, before the optional supersampling resolve.
pub(crate) fn texture_extent(node: &Node, nominal: [u32; 2], limit: u32) -> [u32; 2] {
    let scale = node.number("render-scale").unwrap_or(1.0).clamp(0.125, 1.0);
    let requested = [node.int("texture-width"), node.int("texture-height")];
    if scale == 1.0
        && requested
            .iter()
            .all(|side| side.is_none_or(|side| side <= 0))
    {
        return nominal;
    }
    let extent: [f64; 2] = std::array::from_fn(|axis| {
        let side = requested[axis].filter(|&side| side > 0).map_or_else(
            || (f64::from(nominal[axis]) * scale).ceil(),
            |side| side as f64,
        );
        side.clamp(1.0, f64::from(limit))
    });
    let nominal_pixels = nominal.map(f64::from).into_iter().product::<f64>();
    // A desktop viewport can opt into a fixed raster even while its window
    // is small. Keep automatic axes, other views and implicit SSAA bounded.
    let area = nominal_pixels + EXTRA_PIXELS;
    #[cfg(not(any(target_family = "wasm", target_os = "android", target_os = "ios")))]
    let area = if requested.iter().all(|side| side.is_some_and(|s| s > 0)) {
        let uhd = 3840. * 2160.;
        if node.boolean("fixed-texture-size", false) {
            area.max(uhd)
        } else {
            area.max((nominal_pixels * 2.25).min(uhd))
        }
    } else {
        area
    };
    let area = area.min(crate::MAX_RENDER_PIXELS as f64);
    let scale = (area / (extent[0] * extent[1])).sqrt().min(1.0);
    extent.map(|side| (side * scale).floor().max(1.0) as u32)
}

pub(super) fn extent(device: &wgpu::Device, size: [u32; 2], requested: f32) -> [u32; 2] {
    if !requested.is_finite() || requested <= 1.0 {
        return size;
    }
    let [width, height] = size.map(f64::from);
    let pixels = width * height;
    let area_limit =
        (((pixels + EXTRA_PIXELS).min(crate::MAX_RENDER_PIXELS as f64)) / pixels).sqrt();
    let device_limit = f64::from(device.limits().max_texture_dimension_2d) / width.max(height);
    let scale = f64::from(requested)
        .min(2.0)
        .min(area_limit)
        .min(device_limit);
    size.map(|side| (f64::from(side) * scale.max(1.0)).floor() as u32)
}

#[derive(Clone, Copy)]
enum Filter {
    Area,
    AreaDisplay,
    DecodeItem,
    ViewportDisplay,
    CaptureDepth,
    CaptureDataDisplay,
    CaptureNormalDisplay,
}

pub(super) fn mip_count(size: [u32; 2]) -> u32 {
    size[0].max(size[1]).ilog2() + 1
}

pub(super) fn mip_extent(size: [u32; 2], level: usize) -> [u32; 2] {
    size.map(|side| (side >> level).max(1))
}

pub(super) fn mip_views(texture: &wgpu::Texture) -> Vec<wgpu::TextureView> {
    (0..texture.mip_level_count())
        .map(|base_mip_level| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level,
                mip_level_count: Some(1),
                ..Default::default()
            })
        })
        .collect()
}

pub(super) struct Supersampling {
    shader: wgpu::ShaderModule,
    pipelines: [Option<wgpu::RenderPipeline>; 8],
    capture_pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
}

impl Supersampling {
    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            shader: device.cached_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("XRack 3D supersampling"),
                source: wgpu::ShaderSource::Wgsl(include_str!("supersampling.wgsl").into()),
            }),
            pipelines: Default::default(),
            capture_pipelines: HashMap::new(),
        }
    }

    // Use the view's format, which can be sRGB over a linear backing texture.
    pub fn resolve(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        (source, target): (&wgpu::TextureView, &wgpu::TextureView),
        size: [u32; 2],
        format: wgpu::TextureFormat,
    ) {
        self.area(
            device,
            encoder,
            (source, target),
            size,
            format,
            Filter::Area,
        );
    }
    pub(super) fn resolve_display(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        views: (&wgpu::TextureView, &wgpu::TextureView),
        size: [u32; 2],
    ) {
        self.area(
            device,
            encoder,
            views,
            size,
            COLOR_FORMAT,
            Filter::AreaDisplay,
        );
    }
    fn area(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        (source, target): (&wgpu::TextureView, &wgpu::TextureView),
        size: [u32; 2],
        format: wgpu::TextureFormat,
        filter: Filter,
    ) {
        let mut bytes = [0; 8];
        bytes[..4].copy_from_slice(&size[0].to_ne_bytes());
        bytes[4..].copy_from_slice(&size[1].to_ne_bytes());
        let dimensions = buffer(
            device,
            "XRack 3D supersampling output dimensions",
            &bytes,
            wgpu::BufferUsages::UNIFORM,
        );
        let pipeline = self.pipeline(device, format, filter);
        Self::draw(
            device,
            encoder,
            (source, target),
            pipeline,
            Some(&dimensions),
        );
    }

    pub fn resolve_mips(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        levels: &[wgpu::TextureView],
        base_size: [u32; 2],
        format: wgpu::TextureFormat,
    ) {
        for (previous, pair) in levels.windows(2).enumerate() {
            self.resolve(
                device,
                encoder,
                (&pair[0], &pair[1]),
                mip_extent(base_size, previous + 1),
                format,
            );
        }
    }

    pub fn decode_item(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        views: (&wgpu::TextureView, &wgpu::TextureView),
    ) {
        let pipeline = self.pipeline(device, COLOR_FORMAT, Filter::DecodeItem);
        Self::draw(device, encoder, views, pipeline, None);
    }

    pub fn display_viewport(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        views: (&wgpu::TextureView, &wgpu::TextureView),
    ) {
        let pipeline = self.pipeline(
            device,
            wgpu::TextureFormat::Rgba8Unorm,
            Filter::ViewportDisplay,
        );
        Self::draw(device, encoder, views, pipeline, None);
    }

    pub fn export_depth(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        views: (&wgpu::TextureView, &wgpu::TextureView),
    ) {
        let pipeline = self.pipeline(device, HDR_FORMAT, Filter::CaptureDepth);
        Self::draw(device, encoder, views, pipeline, None);
    }

    pub fn display_capture_data(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        views: (&wgpu::TextureView, &wgpu::TextureView),
        normal: bool,
    ) {
        let filter = if normal {
            Filter::CaptureNormalDisplay
        } else {
            Filter::CaptureDataDisplay
        };
        let pipeline = self.pipeline(device, wgpu::TextureFormat::Rgba8Unorm, filter);
        Self::draw(device, encoder, views, pipeline, None);
    }

    fn pipeline(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        filter: Filter,
    ) -> &wgpu::RenderPipeline {
        let create = || {
            device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("XRack 3D supersampling resolve"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some("vertex"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some(match filter {
                        Filter::Area => "fragment",
                        Filter::AreaDisplay => "area_display",
                        Filter::DecodeItem => "decode_item",
                        Filter::ViewportDisplay => "viewport_display",
                        Filter::CaptureDepth => "capture_depth",
                        Filter::CaptureDataDisplay => "capture_data_display",
                        Filter::CaptureNormalDisplay => "capture_normal_display",
                    }),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let index = match (filter, format) {
            (Filter::AreaDisplay, _) => 7,
            (Filter::Area, COLOR_FORMAT) => 0,
            (Filter::Area, HDR_FORMAT) => 1,
            (Filter::DecodeItem, _) => 2,
            (Filter::ViewportDisplay, _) => 3,
            (Filter::CaptureDepth, _) => 4,
            (Filter::CaptureDataDisplay, _) => 5,
            (Filter::CaptureNormalDisplay, _) => 6,
            (Filter::Area, format) => {
                return self.capture_pipelines.entry(format).or_insert_with(create);
            }
        };
        self.pipelines[index].get_or_insert_with(create)
    }

    fn draw(
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        (source, target): (&wgpu::TextureView, &wgpu::TextureView),
        pipeline: &wgpu::RenderPipeline,
        dimensions: Option<&wgpu::Buffer>,
    ) {
        let source = wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(source),
        };
        let mut inputs = [source.clone(), source];
        let count = if let Some(dimensions) = dimensions {
            inputs[1] = wgpu::BindGroupEntry {
                binding: 1,
                resource: dimensions.as_entire_binding(),
            };
            2
        } else {
            1
        };
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XRack 3D area filter input"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &inputs[..count],
        });
        let mut pass = crate::viewport_gpu_timing::render_pass(
            encoder,
            &wgpu::RenderPassDescriptor {
                label: Some("XRack 3D supersampling resolve"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            },
        );
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(all(
    test,
    not(any(target_family = "wasm", target_os = "android", target_os = "ios"))
))]
#[test]
fn explicit_desktop_scene_extent_keeps_uhd_and_honors_caps() {
    use xrack_runtime::Value;
    let mut view = Node::new("SceneView3D", None);
    view.properties.insert("texture-width", Value::Int(3840));
    view.properties.insert("texture-height", Value::Int(2160));
    assert_eq!(texture_extent(&view, [2560, 1440], 8192), [3840, 2160]);
    assert_eq!(texture_extent(&view, [2560, 1440], 2048), [2048, 2048]);
    let [w, h] = texture_extent(&view, [128, 64], 8192);
    assert!(f64::from(w * h) <= EXTRA_PIXELS + 128. * 64.);
    view.properties
        .insert("fixed-texture-size", Value::Bool(true));
    for window in [[800, 450], [1280, 720], [3440, 1440]] {
        assert_eq!(texture_extent(&view, window, 8192), [3840, 2160]);
    }
    assert_eq!(texture_extent(&view, [800, 450], 2048), [2048, 2048]);
    view.properties.insert("texture-width", Value::Int(0));
    assert_eq!(texture_extent(&view, [800, 450], 8192), [800, 2160]);
    view.properties.insert("texture-height", Value::Int(0));
    assert_eq!(texture_extent(&view, [800, 450], 8192), [800, 450]);
}
