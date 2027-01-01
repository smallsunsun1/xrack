use std::collections::VecDeque;
use xrack_painter::renderer::programs::DevicePrograms as _;

use xrack_runtime::{ImageAsset, Node};

use super::{
    Attachment, HDR_FORMAT, append_floats, attachment_view,
    bloom::{Filter, HighlightSettings},
    buffer,
    lut::LutCache,
    postprocess::{DisplayLeases, RETAINED_VIEW_SIZES},
};

#[derive(Clone)]
pub(super) struct FlareSettings {
    pub strength: f32,
    pub source: HighlightSettings,
    optics: [f32; 8],
    maps: [Option<ImageAsset>; 3],
    blur: f32,
}

impl FlareSettings {
    pub const REPROCESS_PROPERTIES: &'static [&'static str] = &[
        "lens-flare-strength",
        "lens-flare-threshold",
        "lens-flare-bloom-bias",
        "lens-flare-bloom-scale",
        "lens-flare-blur-levels",
        "lens-flare-blur-amount",
        "lens-flare-ghost-count",
        "lens-flare-ghost-dispersal",
        "lens-flare-halo-width",
        "lens-flare-halo-strength",
        "lens-flare-distortion",
        "lens-flare-aspect-corrected",
        "lens-flare-stretch-to-aspect",
        "lens-flare-rotation",
        "lens-flare-camera-direction",
        "lens-flare-color-map",
        "lens-flare-dirt-map",
        "lens-flare-starburst-map",
        "lens-flare-apply-dirt-texture",
        "lens-flare-apply-starburst-texture",
    ];

    pub(super) fn strength(node: &Node) -> Option<f32> {
        let strength = node
            .float("lens-flare-strength")
            .filter(|value| value.is_finite())
            .unwrap_or(0.65)
            .clamp(0.0, 4.0);
        (node.boolean("lens-flare", false) && strength > 0.0).then_some(strength)
    }

    pub fn from_node(node: &Node) -> Option<Self> {
        let strength = Self::strength(node)?;
        let finite = |name, default| {
            node.float(name)
                .filter(|value| value.is_finite())
                .unwrap_or(default)
        };
        let ghosts = node.int("lens-flare-ghost-count").unwrap_or(4).clamp(0, 20);
        let halo_width = finite("lens-flare-halo-width", 0.30).clamp(0.0, 1.0);
        let halo_strength = if halo_width > 0.0 {
            finite("lens-flare-halo-strength", 0.65).clamp(0.0, 2.0)
        } else {
            0.0
        };
        let scale = finite("lens-flare-bloom-scale", 1.0).clamp(0.0, 20.0);
        if scale == 0.0 || ghosts == 0 && halo_strength == 0.0 {
            return None;
        }
        let levels = node.int("lens-flare-blur-levels").unwrap_or(3).clamp(1, 6) as usize;
        let threshold = finite("lens-flare-threshold", 1.0).clamp(0.0, 65_000.0);
        let bias = finite("lens-flare-bloom-bias", -1.0);
        let source = if bias >= 0.0 {
            HighlightSettings::color_bias(bias.min(65_000.0), scale, levels)
        } else {
            HighlightSettings::new(threshold, levels).with_gain(scale)
        };
        let aspect = finite(
            "lens-flare-stretch-to-aspect",
            f32::from(u8::from(node.boolean("lens-flare-aspect-corrected", true))),
        )
        .clamp(0.0, 1.0);
        let heading = match node.properties.get("lens-flare-camera-direction") {
            Some(xrack_runtime::PropertyRef::Vector3D(direction))
                if [direction.x, direction.y, direction.z]
                    .into_iter()
                    .all(f64::is_finite) =>
            {
                let horizontal = direction.x.hypot(direction.z);
                let yaw = if horizontal > 0.0 {
                    direction.x.atan2(-direction.z)
                } else {
                    0.0
                };
                yaw + direction.y.atan2(horizontal)
            }
            _ => 0.0,
        };
        let spin = f64::from(finite("lens-flare-rotation", 0.0).rem_euclid(360.0)).to_radians();
        let (sin, cos) = ((spin + heading) as f32).sin_cos();
        Some(Self {
            strength,
            source,
            optics: [
                ghosts as f32,
                finite("lens-flare-ghost-dispersal", 0.42).clamp(0.0, 5.0),
                halo_width,
                halo_strength,
                finite("lens-flare-distortion", 1.0).clamp(0.0, 20.0),
                aspect,
                sin,
                cos,
            ],
            maps: [
                ("lens-flare-color-map", true),
                (
                    "lens-flare-dirt-map",
                    node.boolean("lens-flare-apply-dirt-texture", true),
                ),
                (
                    "lens-flare-starburst-map",
                    node.boolean("lens-flare-apply-starburst-texture", true),
                ),
            ]
            .map(|(name, enabled)| {
                enabled
                    .then(|| node.image_asset(name))
                    .flatten()
                    .filter(|asset| {
                        asset.pixels().is_some_and(|pixels| {
                            pixels
                                .size
                                .into_iter()
                                .all(|side| (1..=1024).contains(&side))
                        })
                    })
            }),
            blur: finite("lens-flare-blur-amount", 0.0).clamp(0.0, 50.0),
        })
    }

    pub fn same_render(&self, other: &Self) -> bool {
        self.source == other.source
            && self.optics == other.optics
            && self.maps == other.maps
            && self.blur == other.blur
    }
}

pub(super) struct FlareOutput {
    pub view: wgpu::TextureView,
    pub passes: u64,
    pub pixels: u64,
    pub allocations: u64,
    pub uploads: u64,
}

pub(super) struct LensFlare {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    white: wgpu::TextureView,
    images: LutCache,
    targets: VecDeque<Attachment>,
    shader: wgpu::ShaderModule,
    blur: Option<FlareBlur>,
}

impl LensFlare {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("XRack 3D lens flare"),
            source: wgpu::ShaderSource::Wgsl(include_str!("lens_flare.wgsl").into()),
        });
        let pipeline = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("XRack 3D lens flare"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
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
        let white = attachment_view(
            device,
            [1, 1],
            wgpu::TextureFormat::Rgba8Unorm,
            1,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            "XRack neutral lens flare map",
        );
        queue.write_texture(
            white.texture().as_image_copy(),
            &[255; 4],
            Default::default(),
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        Self {
            layout: pipeline.get_bind_group_layout(0),
            pipeline,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("XRack 3D lens flare sampler"),
                min_filter: wgpu::FilterMode::Linear,
                mag_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            white,
            images: LutCache::new(device),
            targets: VecDeque::new(),
            shader,
            blur: None,
        }
    }

    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        highlights: &wgpu::TextureView,
        size: [u32; 2],
        settings: &FlareSettings,
        leases: &DisplayLeases,
    ) -> FlareOutput {
        let reduced = size.map(|side| side.div_ceil(4));
        let index = self
            .targets
            .iter()
            .position(|target| target.size == reduced && !leases.contains(&target.view));
        let cached = index.and_then(|index| self.targets.remove(index));
        let mut allocations = u64::from(cached.is_none());
        let target = cached.unwrap_or_else(|| Attachment {
            size: reduced,
            view: attachment_view(
                device,
                reduced,
                HDR_FORMAT,
                1,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                "XRack quarter-resolution lens flare",
            ),
        });
        let maps = settings.maps.each_ref().map(|map| {
            map.as_ref()
                .and_then(|asset| self.images.image(device, queue, asset))
        });
        let mut bytes = Vec::with_capacity(64);
        append_floats(&mut bytes, settings.optics);
        append_floats(
            &mut bytes,
            [
                reduced[0] as f32,
                reduced[1] as f32,
                size[0] as f32 / size[1] as f32,
                0.0,
            ],
        );
        append_floats(
            &mut bytes,
            std::array::from_fn::<_, 4, _>(|index| {
                f32::from(u8::from(maps.get(index).is_some_and(Option::is_some)))
            }),
        );
        let uniform = buffer(
            device,
            "XRack lens flare settings",
            &bytes,
            wgpu::BufferUsages::UNIFORM,
        );
        let view_entry = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        let [color, dirt, starburst] = maps
            .each_ref()
            .map(|map| map.as_ref().map_or(&self.white, |image| &image.view));
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XRack 3D lens flare inputs"),
            layout: &self.layout,
            entries: &[
                view_entry(0, highlights),
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform.as_entire_binding(),
                },
                view_entry(3, color),
                view_entry(4, dirt),
                view_entry(5, starburst),
            ],
        });
        crate::rdg::sample_images([highlights]);
        let mut pass = crate::viewport_gpu_timing::render_pass(
            encoder,
            &wgpu::RenderPassDescriptor {
                label: Some("XRack 3D lens flare"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.view,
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
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        let mut passes = 1;
        if settings.blur > 0.0 {
            let blur = self.blur.get_or_insert_with(|| FlareBlur {
                filter: Filter::new(
                    device,
                    &self.shader,
                    "blur_fragment",
                    false,
                    "XRack 3D lens flare blur",
                ),
                scratch: VecDeque::new(),
            });
            allocations += blur.draw(device, encoder, &self.sampler, &target, settings.blur, size);
            passes += 2;
        }
        let view = target.view.clone();
        self.targets.truncate(RETAINED_VIEW_SIZES - 1);
        self.targets.push_front(target);
        FlareOutput {
            view,
            passes,
            pixels: passes * reduced.into_iter().map(u64::from).product::<u64>(),
            allocations,
            uploads: maps
                .into_iter()
                .flatten()
                .filter(|image| image.uploaded)
                .count() as u64,
        }
    }
}

struct FlareBlur {
    filter: Filter,
    scratch: VecDeque<Attachment>,
}

impl FlareBlur {
    fn draw(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        sampler: &wgpu::Sampler,
        target: &Attachment,
        radius: f32,
        full_size: [u32; 2],
    ) -> u64 {
        let index = self
            .scratch
            .iter()
            .position(|entry| entry.size == target.size);
        let cached = index.and_then(|index| self.scratch.remove(index));
        let allocations = u64::from(cached.is_none());
        let scratch = cached.unwrap_or_else(|| Attachment {
            size: target.size,
            view: attachment_view(
                device,
                target.size,
                HDR_FORMAT,
                1,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                "XRack 3D lens flare blur scratch",
            ),
        });
        for (axis, input, output) in [
            (0, &target.view, &scratch.view),
            (1, &scratch.view, &target.view),
        ] {
            let mut step = [0.0; 4];
            step[axis] = radius / (3.230769 * full_size[axis] as f32);
            let mut bytes = Vec::with_capacity(64);
            append_floats(&mut bytes, step);
            append_floats(&mut bytes, [0.0; 12]);
            let uniform = buffer(
                device,
                "XRack 3D lens flare blur settings",
                &bytes,
                wgpu::BufferUsages::UNIFORM,
            );
            let inputs = self.filter.bind(device, input, sampler, Some(&uniform));
            crate::rdg::sample_images([input]);
            self.filter.draw(encoder, output, &inputs);
        }
        self.scratch.truncate(RETAINED_VIEW_SIZES - 1);
        self.scratch.push_front(scratch);
        allocations
    }
}
