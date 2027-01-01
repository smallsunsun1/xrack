//! A linear HDR bloom pyramid. The source has already resolved depth, MSAA and transparency.
use std::collections::VecDeque;
use xrack_painter::renderer::programs::DevicePrograms as _;

use xrack_runtime::Node;

use super::{
    HDR_FORMAT, append_floats, attachment_view, buffer,
    postprocess::{DisplayLeases, RETAINED_VIEW_SIZES},
};

mod paired;
pub(super) use paired::{HighlightPair, HighlightPlans};
#[cfg(test)]
thread_local! {pub(super) static TEST_DISJOINT:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
#[cfg(test)]
thread_local! {pub(super) static TEST_PAIRS:std::cell::Cell<usize>=const{std::cell::Cell::new(0)};}
mod shared;
#[cfg(xrg_live)]
pub(super) use shared::bake_expressions;
#[cfg(xrg_bindings)]
mod tiles;

pub(super) const MAX_LEVELS: usize = 7;
const DEFAULT_HDR_MAX: f32 = 65_504.0;

#[repr(u8)]
#[derive(Clone, Copy, Default)]
pub(super) enum BloomBlend {
    #[default]
    Additive,
    Screen,
    SoftLight,
    Replace,
}

#[derive(Clone, Copy)]
pub(super) struct BloomSettings {
    pub strength: f32,
    pub blend: BloomBlend,
    pub bicubic: bool,
    pub source: HighlightSettings,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct HighlightSettings {
    extract: [f32; 4],
    bleed: f32,
    per_channel: bool,
    mask: u8,
    quality: bool,
}

impl HighlightSettings {
    pub fn new(threshold: f32, levels: usize) -> Self {
        Self {
            extract: [threshold, threshold * 0.5, DEFAULT_HDR_MAX, 1.0],
            bleed: 0.0,
            per_channel: false,
            mask: (1 << levels) - 1,
            quality: false,
        }
    }

    pub fn color_bias(bias: f32, scale: f32, levels: usize) -> Self {
        Self {
            extract: [bias, 0.0, DEFAULT_HDR_MAX, scale],
            per_channel: true,
            ..Self::new(bias, levels)
        }
    }

    pub fn with_gain(mut self, scale: f32) -> Self {
        self.extract[3] = scale;
        self
    }

    fn uniforms(self) -> [[f32; 4]; 2] {
        [
            self.extract,
            [self.bleed, f32::from(u8::from(self.per_channel)), 0.0, 0.0],
        ]
    }

    pub(super) fn mask(self) -> u8 {
        self.mask
    }

    fn levels(self) -> usize {
        (u8::BITS - self.mask.leading_zeros()) as usize
    }
}

impl BloomSettings {
    pub fn from_node(node: &Node) -> Option<Self> {
        if !node.boolean("bloom", false) {
            return None;
        }
        let finite = |name, default| {
            node.float(name)
                .filter(|value| value.is_finite())
                .unwrap_or(default)
        };
        let strength = Self::strength(node);
        let threshold = finite("bloom-threshold", 1.0).clamp(0.0, DEFAULT_HDR_MAX);
        let levels = node.int("bloom-levels").unwrap_or(5).clamp(1, 6) as usize;
        let mut source = HighlightSettings::new(threshold, levels);
        if let Some(mask) = node.int("bloom-level-mask").filter(|mask| *mask >= 0) {
            source.mask = mask.clamp(0, (1 << MAX_LEVELS) - 1) as u8;
        }
        let maximum = finite("bloom-hdr-max", DEFAULT_HDR_MAX).clamp(0.0, DEFAULT_HDR_MAX);
        let scale = finite("bloom-hdr-scale", 1.0).clamp(0.0, 8.0);
        let knee = finite("bloom-soft-knee", 0.5).clamp(0.0, 1.0);
        source.extract = [threshold, threshold * knee, maximum, scale];
        source.bleed = finite("bloom-bleed", 0.0).clamp(0.0, 1.0);
        source.quality = node.boolean("bloom-high-quality", false);
        (strength > 0.0 && source.mask != 0 && maximum > 0.0 && scale > 0.0).then_some(Self {
            strength,
            source,
            bicubic: node.boolean("bloom-bicubic-upscale", false),
            blend: match node.properties.get("bloom-blend-mode") {
                Some(xrack_runtime::PropertyRef::String(mode)) if mode == "screen" => {
                    BloomBlend::Screen
                }
                Some(xrack_runtime::PropertyRef::String(mode)) if mode == "soft-light" => {
                    BloomBlend::SoftLight
                }
                Some(xrack_runtime::PropertyRef::String(mode)) if mode == "replace" => {
                    BloomBlend::Replace
                }
                _ => BloomBlend::Additive,
            },
        })
    }

    fn strength(node: &Node) -> f32 {
        node.float("bloom-strength")
            .filter(|value| value.is_finite())
            .unwrap_or(0.45)
            .clamp(0.0, 4.0)
    }
}

pub(super) struct BloomOutput {
    pub tile_savings: u64,
    pub shared: bool,
    pub view: wgpu::TextureView,
    pub passes: u64,
    pub pixels: u64,
    pub allocations: u64,
}

struct Level {
    borrowed: bool,
    size: [u32; 2],
    view: wgpu::TextureView,
    reduce_input: wgpu::BindGroup,
    expand_input: wgpu::BindGroup,
    high_reduce_input: Option<wgpu::BindGroup>,
    replace_input: Option<wgpu::BindGroup>,
}

struct Pyramid {
    size: [u32; 2],
    levels: Vec<Level>,
    branch: Vec<shared::Scratch>,
    #[cfg(xrg_bindings)]
    tile_bindings: [Option<tiles::Bindings>; 2],
    source_binding: Option<(wgpu::TextureView, [[f32; 4]; 2], wgpu::BindGroup)>,
}

pub(super) struct Bloom {
    paired: Option<paired::Program>,
    shared_plan: Option<shared::Plan>,
    #[cfg(test)]
    pub(super) force_shared: Option<bool>,
    #[cfg(xrg_bindings)]
    tiles: Option<tiles::Tiles>,
    pyramids: VecDeque<Pyramid>,
    sampler: wgpu::Sampler,
    extract: Filter,
    reduce: Filter,
    expand: Filter,
    shader: wgpu::ShaderModule,
    reduce_high: Option<Filter>,
    replace: Option<Filter>,
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn precompile(device: &wgpu::Device) {
    let _ = Bloom::filters(device);
}

impl Bloom {
    fn filters(device: &wgpu::Device) -> (wgpu::ShaderModule, Filter, Filter, Filter) {
        let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("XRack 3D bloom"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../bloom.wgsl").into()),
        });
        let extract = Filter::new(device, &shader, "extract", false, "XRack 3D bloom filter");
        let reduce = Filter::new(device, &shader, "reduce", false, "XRack 3D bloom filter");
        let expand = Filter::new(device, &shader, "expand", true, "XRack 3D bloom filter");
        (shader, extract, reduce, expand)
    }

    pub fn new(device: &wgpu::Device, _queue: &wgpu::Queue) -> Self {
        let (shader, extract, reduce, expand) = Self::filters(device);
        Self {
            paired: None,
            shared_plan: None,
            #[cfg(test)]
            force_shared: None,
            #[cfg(xrg_bindings)]
            tiles: tiles::Tiles::selected(device, _queue),
            pyramids: VecDeque::new(),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("XRack 3D bloom sampler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            extract,
            reduce,
            expand,
            shader,
            reduce_high: None,
            replace: None,
        }
    }

    pub fn render(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        size: [u32; 2],
        settings: HighlightSettings,
        (leases, protected): (&DisplayLeases, Option<&wgpu::TextureView>),
    ) -> Option<BloomOutput> {
        self.pyramid(
            device,
            encoder,
            source,
            size,
            settings,
            (leases, protected),
            None,
            None,
            None,
        )
        .map(|x| x.0)
    }

    fn pyramid(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        size: [u32; 2],
        settings: HighlightSettings,
        (leases, protected): (&DisplayLeases, Option<&wgpu::TextureView>),
        branch: Option<usize>,
        lighting: Option<(&super::screen_lighting::Released<'_>, bool)>,
        mut deferred: Option<&mut Vec<BloomDraw>>,
    ) -> Option<(BloomOutput, Option<BloomOutput>)> {
        let index = self.pyramids.iter().position(|entry| {
            entry.size == size
                && (branch.is_none()
                    || (entry.levels.iter().all(|l| {
                        l.view
                            .texture()
                            .usage()
                            .contains(wgpu::TextureUsages::COPY_SRC)
                    }) && entry
                        .branch
                        .first()
                        .is_none_or(|b| !leases.contains(&b.view))))
                && entry.levels.first().is_none_or(|first| {
                    !leases.contains(&first.view) && protected != Some(&first.view)
                })
        });
        let cached = index
            .and_then(|index| self.pyramids.remove(index))
            .unwrap_or_else(|| Pyramid {
                size,
                levels: Vec::new(),
                branch: Vec::new(),
                #[cfg(xrg_bindings)]
                tile_bindings: [None, None],
                source_binding: None,
            });
        self.pyramids.truncate(RETAINED_VIEW_SIZES - 1);
        self.pyramids.push_front(cached);
        let pyramid = self.pyramids.front_mut()?;
        let requested_levels = settings.levels();
        #[cfg(xrg_bindings)]
        let storage = (0..requested_levels).fold(0u8, |mask, i| {
            if self
                .tiles
                .as_ref()
                .is_some_and(|t| t.needs_storage(size, i))
            {
                mask | (1 << i)
            } else {
                mask
            }
        });
        #[cfg(not(xrg_bindings))]
        let storage = 0u8;
        let shared = lighting
            .and_then(|(released, retained)| {
                released.levels(size, settings.mask, retained, leases, storage)
            })
            .unwrap_or([None; MAX_LEVELS]);
        let mut allocations = 0;
        let mut next = size;
        for (i, &loan) in shared.iter().enumerate().take(requested_levels) {
            if i != 0 && next == [1, 1] {
                break;
            }
            next = next.map(|n| n.div_ceil(2));
            let mut usage =
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
            if branch.is_some() {
                usage |= wgpu::TextureUsages::COPY_SRC;
            }
            if storage & (1 << i) != 0 {
                usage |= wgpu::TextureUsages::STORAGE_BINDING;
            }
            if pyramid.levels.get(i).is_some_and(|old| match loan {
                Some(view) => old.view == *view,
                None => !old.borrowed && old.view.texture().usage().contains(usage),
            }) {
                continue;
            }
            let view = if let Some(v) = loan {
                v.clone()
            } else {
                allocations += 1;
                attachment_view(device, next, HDR_FORMAT, 1, usage, "XRack 3D bloom level")
            };
            let level = Level {
                size: next,
                borrowed: loan.is_some(),
                reduce_input: self.reduce.bind(device, &view, &self.sampler, None),
                expand_input: self.expand.bind(device, &view, &self.sampler, None),
                high_reduce_input: None,
                replace_input: None,
                view,
            };
            if let Some(old) = pyramid.levels.get_mut(i) {
                *old = level;
            } else {
                pyramid.levels.push(level);
            }
            // The workgroup bind groups contain the destination handles.
            #[cfg(xrg_bindings)]
            {
                pyramid.tile_bindings = [None, None];
            }
        }
        #[cfg(xrg_bindings)]
        let prefix = self.tiles.as_mut().and_then(|tiles| {
            // The forced comparison fixes the number of raster passes
            // in both arms. Do not vary the tile kernel in the same trial.
            #[cfg(test)]
            if self.force_shared.is_some() {
                return None;
            }
            tiles.encode(device, encoder, source, &self.sampler, settings, pyramid)
        });
        #[cfg(xrg_bindings)]
        let (compute_passes, blend_mask, start) =
            prefix.as_ref().map_or((0, settings.mask, 1), |p| {
                (p.compute, p.blend_mask, p.depth)
            });
        #[cfg(not(xrg_bindings))]
        let (compute_passes, blend_mask, start) = (0usize, settings.mask, 1usize);
        // Measurements must close in their originating command stream.
        // A tile prefix can still leave an unmeasured raster suffix.
        #[cfg(xrg_bindings)]
        let timed = prefix.as_ref().is_some_and(|p| p.probe.is_some());
        #[cfg(not(xrg_bindings))]
        let timed = false;
        // No native commands occur between these draws. Start a new
        // encoder after a timed tile prefix or a shared branch.
        let active_levels = pyramid.levels.len().min(requested_levels);
        let separate = timed || branch.is_some();
        let count = if separate {
            active_levels
        } else {
            active_levels.saturating_mul(2).saturating_sub(1)
        };
        if compute_passes == 0 {
            let uniforms = settings.uniforms();
            if pyramid
                .source_binding
                .as_ref()
                .is_none_or(|(view, cached, _)| view != source || *cached != uniforms)
            {
                let mut bytes = Vec::with_capacity(32);
                for row in uniforms {
                    append_floats(&mut bytes, row);
                }
                let threshold = buffer(
                    device,
                    "XRack 3D bloom highlight settings",
                    &bytes,
                    wgpu::BufferUsages::UNIFORM,
                );
                let inputs = self
                    .extract
                    .bind(device, source, &self.sampler, Some(&threshold));
                pyramid.source_binding = Some((source.clone(), uniforms, inputs));
            }
            let (_, _, inputs) = pyramid.source_binding.as_ref()?;
            let _stage = crate::viewport_gpu_timing::deferred::filter(
                crate::rdg::PassKind::BloomExtract,
                0,
                count,
            );
            self.extract.record(
                encoder,
                source,
                &pyramid.levels.first()?.view,
                inputs,
                deferred.as_deref_mut().filter(|_| !timed),
            );
        }
        let active = &mut pyramid.levels[..active_levels];
        let high = (settings.quality && start < active.len()).then(|| {
            self.reduce_high.get_or_insert_with(|| {
                Filter::new(
                    device,
                    &self.shader,
                    "reduce_high",
                    false,
                    "XRack 3D bloom filter",
                )
            })
        });
        for index in start..active.len() {
            let (larger, smaller) = active.split_at_mut(index);
            let previous = &mut larger[index - 1];
            let (filter, input) = if let Some(filter) = high.as_deref() {
                let input = previous.high_reduce_input.get_or_insert_with(|| {
                    filter.bind(device, &previous.view, &self.sampler, None)
                });
                (filter, &*input)
            } else {
                (&self.reduce, &previous.reduce_input)
            };
            let _stage = crate::viewport_gpu_timing::deferred::filter(
                crate::rdg::PassKind::BloomReduce,
                index,
                count,
            );
            filter.record(
                encoder,
                &previous.view,
                &smaller[0].view,
                input,
                deferred.as_deref_mut().filter(|_| !timed),
            );
        }
        #[cfg(xrg_bindings)]
        if let Some(probe) = prefix.and_then(|p| p.probe) {
            probe.finish(encoder);
        }
        // Reconstruct the shorter branch while all source levels are still
        // unmodified. The longer pyramid can then expand in place.
        let other = branch.map(|n| {
            shared::reconstruct(
                device,
                encoder,
                &self.expand,
                &self.sampler,
                &mut pyramid.branch,
                &active[..n.min(active.len())],
            )
        });
        for index in (1..active.len()).rev() {
            let (larger, smaller) = active.split_at_mut(index);
            let next = &mut smaller[0];
            let (filter, input) = if blend_mask & (1 << (index - 1)) != 0 {
                (&self.expand, &next.expand_input)
            } else {
                let filter = self.replace.get_or_insert_with(|| {
                    Filter::new(
                        device,
                        &self.shader,
                        "expand_only",
                        // This level is overwritten in full. In particular
                        // the fused producer may have skipped its old image.
                        false,
                        "XRack 3D bloom filter",
                    )
                });
                let input = next
                    .replace_input
                    .get_or_insert_with(|| filter.bind(device, &next.view, &self.sampler, None));
                (&*filter, &*input)
            };
            let (pos, total) = if separate {
                (active_levels - index - 1, active_levels - 1)
            } else {
                (count - index, count)
            };
            let _stage = crate::viewport_gpu_timing::deferred::filter(
                crate::rdg::PassKind::BloomExpand,
                pos,
                total,
            );
            filter.record(
                encoder,
                &next.view,
                &larger[index - 1].view,
                input,
                deferred.as_deref_mut(),
            );
        }
        let tile_savings = start - compute_passes.max(1);
        if tile_savings > 0 {
            crate::rdg::event(
                || serde_json::json!({"type":"fusion","name":"Bloom tile prefix","before":start,"after":compute_passes}),
            );
        }
        let area = |level: &Level| level.size.into_iter().map(u64::from).product::<u64>();
        Some((
            BloomOutput {
                shared: branch.is_some(),
                view: active.first()?.view.clone(),
                passes: (2 * active.len() - 1 - tile_savings) as u64,
                tile_savings: tile_savings as u64,
                allocations,
                pixels: active.iter().map(area).sum::<u64>()
                    + active.iter().rev().skip(1).map(area).sum::<u64>()
                    - if compute_passes == 1 {
                        active
                            .iter()
                            .take(start - 1)
                            .enumerate()
                            .filter(|(level, _)| blend_mask & (1 << level) == 0)
                            .map(|(_, level)| area(level))
                            .sum::<u64>()
                    } else {
                        0
                    },
            },
            other,
        ))
    }
}

#[derive(Clone)]
pub(super) struct Filter {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    expand: bool,
    label: &'static str,
}

/// Fully bound display work. Keep its inputs alive until it has been
/// recorded, including when a later viewport forces an early drain.
pub(crate) struct BloomDraw {
    filter: Filter,
    source: wgpu::TextureView,
    target: wgpu::TextureView,
    input: wgpu::BindGroup,
}
impl BloomDraw {
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn images(&self) -> (&wgpu::Texture, &wgpu::Texture, bool) {
        (
            self.source.texture(),
            self.target.texture(),
            self.filter.expand,
        )
    }
    pub(crate) fn encode(self, encoder: &mut wgpu::CommandEncoder) {
        crate::rdg::sample_images([&self.source]);
        self.filter.draw(encoder, &self.target, &self.input);
    }
}

impl Filter {
    fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        target: &wgpu::TextureView,
        input: &wgpu::BindGroup,
        deferred: Option<&mut Vec<BloomDraw>>,
    ) {
        if let Some(list) = deferred {
            list.push(BloomDraw {
                filter: self.clone(),
                source: source.clone(),
                target: target.clone(),
                input: input.clone(),
            });
        } else {
            crate::rdg::sample_images([source]);
            self.draw(encoder, target, input);
        }
    }
    pub fn new(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        entry: &str,
        expand: bool,
        label: &'static str,
    ) -> Self {
        Self::pipeline(device, shader, entry, expand, label, 1)
    }

    fn pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        entry: &str,
        expand: bool,
        label: &'static str,
        count: usize,
    ) -> Self {
        let pipeline = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: None,
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &vec![
                    Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: expand.then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    });
                    count
                ],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            layout: pipeline.get_bind_group_layout(0),
            pipeline,
            expand,
            label,
        }
    }

    pub fn bind(
        &self,
        device: &wgpu::Device,
        source: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        uniform: Option<&wgpu::Buffer>,
    ) -> wgpu::BindGroup {
        self.bind_inputs(device, source, sampler, uniform.as_slice())
    }

    fn bind_inputs(
        &self,
        device: &wgpu::Device,
        source: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        uniforms: &[&wgpu::Buffer],
    ) -> wgpu::BindGroup {
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(source),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ];
        for (i, uniform) in uniforms.iter().enumerate() {
            entries.push(wgpu::BindGroupEntry {
                binding: 2 + i as u32,
                resource: uniform.as_entire_binding(),
            });
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(self.label),
            layout: &self.layout,
            entries: &entries,
        })
    }

    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        input: &wgpu::BindGroup,
    ) {
        self.draw_targets(encoder, [target], input);
    }

    fn draw_targets<const N: usize>(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        targets: [&wgpu::TextureView; N],
        input: &wgpu::BindGroup,
    ) {
        let mut pass = crate::viewport_gpu_timing::render_pass(
            encoder,
            &wgpu::RenderPassDescriptor {
                label: Some(self.label),
                color_attachments: &targets.map(|view| {
                    Some(wgpu::RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: if self.expand {
                                wgpu::LoadOp::Load
                            } else {
                                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                            },
                            store: wgpu::StoreOp::Store,
                        },
                    })
                }),
                ..Default::default()
            },
        );
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, input, &[]);
        pass.draw(0..3, 0..1);
    }
}
