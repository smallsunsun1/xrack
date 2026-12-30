//! Shared opaque data, tracing and composition for screen-space lighting.
use crate::viewport_gpu_timing::RecordedRenderPass;
use xrack_painter::renderer::programs::DevicePrograms as _;
use xrack_runtime::{
    Node,
    scene3d::{Mesh3D, MeshDepthDraw, SceneCamera},
};

use super::{
    Attachment, COLOR_FORMAT, HDR_FORMAT, append_floats, buffer, multisampling::SampleCount,
    screen_depth,
};

mod forward;
mod frame;
pub(super) use frame::Released;
mod pso;

pub(super) const REFLECTION_METADATA_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
pub(super) const INDIRECT_METADATA_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Uint;

#[derive(Clone, Copy)]
pub(super) struct ReflectionSettings {
    strength: f32,
    distance: f32,
    thickness: f32,
    steps: u32,
    roughness: f32,
    scale: f32,
    clip_depth: bool,
}

impl ReflectionSettings {
    pub fn from_node(node: &Node) -> Option<Self> {
        if !node.boolean("screen-space-reflections", false) {
            return None;
        }
        let read = |name, default, min, max| {
            node.float(name)
                .filter(|value| value.is_finite())
                .unwrap_or(default)
                .clamp(min, max)
        };
        let strength = read("ssr-strength", 1.0, 0.0, 1.0);
        (strength > 0.0).then(|| Self {
            strength,
            distance: read("ssr-distance", 24.0, 0.1, 1000.0),
            thickness: read("ssr-thickness", 0.2, 0.005, 20.0),
            steps: node.int("ssr-steps").unwrap_or(64).clamp(8, 256) as u32,
            roughness: read("ssr-roughness-cutoff", 0.65, 0.05, 1.0),
            scale: read("ssr-scale", 0.5, 0.25, 1.0),
            clip_depth: node.boolean("ssr-clip-depth", false),
        })
    }
    pub fn receives(self, mesh: &Mesh3D) -> bool {
        mesh.has_opaque_parts()
            && mesh.sections().any(|(_, material)| {
                material.is_some_and(|material| {
                    !material.is_blended()
                        && material.depth_draw_mode != MeshDepthDraw::Never
                        && material.pbr.as_ref().is_some_and(|pbr| {
                            material.transmission_blur().is_none()
                                && (pbr.roughness < self.roughness
                                    || pbr.surface_texture.is_some()
                                    || material.vertex_masks.masks_roughness()
                                    || pbr.clearcoat.as_ref().is_some_and(|coat| {
                                        coat.amount > 0.0
                                            && (coat.roughness < self.roughness
                                                || coat.roughness_texture.is_some()
                                                || material
                                                    .vertex_masks
                                                    .masks_clearcoat_roughness())
                                    }))
                        })
                })
            })
    }
}

#[derive(Clone, Copy)]
pub(super) struct IndirectSettings {
    radius: f32,
    thickness: f32,
    pub strength: f32,
    pub occlusion: f32,
    bounce: f32,
    scale: f32,
    rays: u32,
    steps: u32,
}

impl IndirectSettings {
    pub fn from_node(node: &Node) -> Option<Self> {
        if !node.boolean("screen-space-global-illumination", false) {
            return None;
        }
        let read = |name, default, low, high| {
            node.float(name)
                .filter(|value| value.is_finite())
                .unwrap_or(default)
                .clamp(low, high)
        };
        let strength = if node.boolean("ssgi-indirect-light-enabled", true) {
            read("ssgi-strength", 1.0, 0.0, 8.0)
        } else {
            0.0
        };
        let bounce = if strength > 0.0 && node.boolean("ssgi-simulated-bounce-enabled", false) {
            read("ssgi-simulated-bounce-factor", 0.5, 0.0, 1.0)
        } else {
            0.0
        };
        let occlusion = read("ssgi-occlusion", 0.5, 0.0, 1.0);
        (strength > 0.0 || occlusion > 0.0).then(|| Self {
            radius: read("ssgi-radius", 3.0, 0.1, 50.0),
            thickness: read("ssgi-thickness", 0.22, 0.005, 5.0),
            scale: read("ssgi-scale", 0.5, 0.25, 1.0),
            rays: node.int("ssgi-rays").unwrap_or(8).clamp(2, 32) as u32,
            steps: node.int("ssgi-steps").unwrap_or(24).clamp(4, 64) as u32,
            strength,
            occlusion,
            bounce,
        })
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct ScreenSettings {
    pub reflection: Option<ReflectionSettings>,
    pub indirect: Option<IndirectSettings>,
}

impl ScreenSettings {
    /// Describe the final eligible route after sample and depth checks.
    pub(super) fn indirect_group(self) -> xrack_runtime::scene3d::forward_view::Indirect {
        use xrack_runtime::scene3d::forward_view::Indirect;
        match self.indirect {
            None => Indirect::Off,
            Some(settings) if settings.bounce > 0. => Indirect::Bounce,
            Some(_) => Indirect::Filtered,
        }
    }

    pub fn active(self) -> bool {
        self.reflection.is_some() || self.indirect.is_some()
    }
}

/// The producer, pipeline caches and resolve must agree on the auxiliary MRTs.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub(super) enum IndirectLayout {
    #[default]
    Off,
    Full,
    Diffuse,
}

impl IndirectLayout {
    pub fn enabled(self) -> bool {
        self != Self::Off
    }

    pub fn select(settings: ScreenSettings, compact_supported: bool) -> Self {
        if settings.indirect.is_none() {
            Self::Off
        } else if settings.reflection.is_none() && compact_supported {
            Self::Diffuse
        } else {
            Self::Full
        }
    }
}

#[derive(Default)]
pub(super) struct ScreenLighting {
    radiance: Option<Attachment>,
    data: [Option<Attachment>; 3],
    params: Option<(Vec<u8>, wgpu::Buffer)>,
    scratch: Vec<u8>,
    shaders: [Option<ScreenProgram>; 4],
    frames: frame::Frames,
    coverage: crate::rdg::PipelineCoverage,
    #[cfg(test)]
    pub(super) force_shared_trace: Option<bool>,
    #[cfg(test)]
    pub(super) force_general_composite: bool,
}

pub(super) struct OpaqueSurfaces {
    pub indirect: IndirectLayout,
    radiance: wgpu::TextureView,
    data: [wgpu::TextureView; 3],
}

impl OpaqueSurfaces {
    pub fn color_formats(&self) -> [wgpu::TextureFormat; 4] {
        [
            self.radiance.texture().format(),
            self.data[0].texture().format(),
            self.data[1].texture().format(),
            self.data[2].texture().format(),
        ]
    }

    pub fn begin<'a>(
        &self,
        encoder: &'a mut wgpu::CommandEncoder,
        depth: &wgpu::TextureView,
        clear: wgpu::Color,
        multisampled_color: Option<&wgpu::TextureView>,
        depth_load: wgpu::LoadOp<f32>,
    ) -> RecordedRenderPass<'a> {
        let colors = [
            Some(wgpu::RenderPassColorAttachment {
                resolve_target: multisampled_color.map(|_| &self.radiance),
                ..color_attachment(multisampled_color.unwrap_or(&self.radiance), clear)
            }),
            Some(color_attachment(&self.data[0], wgpu::Color::TRANSPARENT)),
            Some(color_attachment(&self.data[1], wgpu::Color::TRANSPARENT)),
            Some(color_attachment(&self.data[2], wgpu::Color::TRANSPARENT)),
        ];
        crate::viewport_gpu_timing::render_pass(
            encoder,
            &wgpu::RenderPassDescriptor {
                label: Some("XRack opaque radiance and screen lighting surfaces"),
                color_attachments: &colors,
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: depth_load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            },
        )
    }
}

pub(super) enum ScreenTarget<'a> {
    Single {
        color: &'a wgpu::TextureView,
        hdr: bool,
    },
    Multisampled {
        samples: SampleCount,
        color: &'a wgpu::TextureView,
        resolve: Option<&'a wgpu::TextureView>,
        keep_samples: bool,
        depth_snapshot: &'a wgpu::Buffer,
    },
}

impl ScreenLighting {
    pub fn surfaces(
        &mut self,
        device: &wgpu::Device,
        size: [u32; 2],
        samples: SampleCount,
        indirect: IndirectLayout,
    ) -> OpaqueSurfaces {
        // Match each attachment independently. Diffuse and full layouts
        // share the same wide normal target even when reflection visibility changes.
        let formats = surface_formats(samples.multisampled(), indirect);
        OpaqueSurfaces {
            indirect,
            radiance: Attachment::get(&mut self.radiance, device, size, HDR_FORMAT, 1, true)
                .clone(),
            data: std::array::from_fn(|index| {
                Attachment::get(
                    &mut self.data[index],
                    device,
                    size,
                    formats[index + 1],
                    samples.get(),
                    true,
                )
                .clone()
            }),
        }
    }

    pub fn resolve(
        &mut self,
        (device, encoder): (&wgpu::Device, &mut wgpu::CommandEncoder),
        surfaces: &OpaqueSurfaces,
        (target, depth): (ScreenTarget<'_>, &wgpu::TextureView),
        size: [u32; 2],
        (camera, settings): (SceneCamera, ScreenSettings),
    ) -> Result<[u64; 3], String> {
        let extent = |scale: f32| size.map(|n| ((n as f32 * scale).ceil() as u32).max(1));
        let reflection_size = settings.reflection.map(|settings| extent(settings.scale));
        let indirect_size = settings.indirect.map(|settings| extent(settings.scale));
        let bounce = settings.indirect.map_or(0.0, |settings| settings.bounce);
        let [rw, rh] = reflection_size.unwrap_or([0; 2]).map(|axis| axis as f32);
        let [iw, ih] = indirect_size.unwrap_or([0; 2]).map(|axis| axis as f32);
        let mut bytes = std::mem::take(&mut self.scratch);
        bytes.clear();
        bytes.reserve(screen_depth::UNIFORM_BYTES + 80);
        screen_depth::write(&mut bytes, camera);
        append_floats(
            &mut bytes,
            [
                settings
                    .reflection
                    .map_or(0.0, |settings| settings.strength),
                bounce,
                f32::from(surfaces.indirect == IndirectLayout::Diffuse),
                0.0,
            ],
        );
        append_floats(
            &mut bytes,
            settings.reflection.map_or([0.0; 4], |settings| {
                [
                    settings.distance,
                    settings.thickness,
                    settings.roughness,
                    settings.steps as f32,
                ]
            }),
        );
        append_floats(&mut bytes, [size[0] as f32, size[1] as f32, rw, rh]);
        append_floats(
            &mut bytes,
            settings.indirect.map_or([0.0; 4], |settings| {
                [
                    settings.radius,
                    settings.thickness,
                    settings.strength,
                    settings.occlusion,
                ]
            }),
        );
        append_floats(
            &mut bytes,
            settings.indirect.map_or([0.0; 4], |settings| {
                [iw, ih, settings.rays as f32, settings.steps as f32]
            }),
        );
        // View motion usually leaves projection and lighting parameters
        // unchanged. Never rewrite a buffer referenced by an earlier viewport.
        if self.params.as_ref().is_some_and(|(old, _)| *old != bytes) {
            self.params = None;
        }
        let (_, params) = self.params.get_or_insert_with(|| {
            let params = buffer(
                device,
                "XRack screen lighting parameters",
                &bytes,
                wgpu::BufferUsages::UNIFORM,
            );
            (std::mem::take(&mut bytes), params)
        });
        self.scratch = bytes;
        let projection = screen_depth::mode(camera);
        let depth_mode = projection as usize;
        let samples = match target {
            ScreenTarget::Single { .. } => SampleCount::Single,
            ScreenTarget::Multisampled { samples, .. } => samples,
        };
        let multisampled = samples.multisampled();
        let packed = indirect_size.is_some();
        let shader_index = 2 * usize::from(packed) + usize::from(multisampled);
        let slot = &mut self.shaders[shader_index];
        let program = match slot {
            Some(program) => program,
            None => slot.insert(make_shader(device, multisampled, packed)?),
        };
        let snapshot = match &target {
            ScreenTarget::Multisampled { depth_snapshot, .. } => Some(*depth_snapshot),
            _ => None,
        };
        let clip = settings.reflection.is_some_and(|v| v.clip_depth)
            && matches!(
                projection,
                screen_depth::Mode::Flat | screen_depth::Mode::FlatReverse
            );
        let mut fixed_trace = false;
        #[cfg(all(xrg_bindings, not(target_arch = "wasm32")))]
        let mut can_pair = false;
        let mut combined = false;
        let mut probe = None;
        if let (Some(r), Some(i), Some(ssr), Some(gi)) = (
            reflection_size,
            indirect_size,
            settings.reflection,
            settings.indirect,
        ) && surfaces.indirect == IndirectLayout::Full
            && program.generated
            && crate::rdg::adaptive()
            && device.limits().max_color_attachments >= 4
            && device.limits().max_color_attachment_bytes_per_sample >= 32
        {
            if r == i {
                #[cfg(all(xrg_bindings, not(target_arch = "wasm32")))]
                {
                    can_pair = true;
                }
                // Equal receiver grids remove a full pass. Seed the shared
                // implementation, then let measured register pressure or
                // whole-frame regressions select the separate pipelines.
                let (a, b) = (("shared receivers", true), ("separate", false));
                let (preferred, other, counts) = if program.preference {
                    (a, b, [1, 2, 0])
                } else {
                    (b, a, [2, 1, 0])
                };
                let family = crate::specialization::Family::new("SSR + GI", 5, preferred, other);
                #[cfg(test)]
                let fixed = self.force_shared_trace;
                #[cfg(not(test))]
                let fixed: Option<bool> = None;
                if let Some(forced) = fixed {
                    fixed_trace = true;
                    combined = forced;
                } else if let Some(choice) = family.measure_stage(
                    crate::specialization::Stage::Screen,
                    size,
                    (
                        r,
                        samples.slot(),
                        depth_mode,
                        clip,
                        ssr.steps,
                        gi.rays,
                        gi.steps,
                        gi.strength > 0.,
                        gi.occlusion > 0.,
                        bounce > 0.,
                    ),
                    counts,
                ) {
                    combined = choice.value;
                    probe = choice.probe;
                } else {
                    combined = program.preference;
                }
                if let Some((cost, mlir)) = program.estimate {
                    cost.report("SSR + GI", 2, if combined { 1 } else { 2 }, mlir);
                }
            }
        }
        if reflection_size.is_none() && indirect_size.is_none() {
            return Ok([0; 3]);
        }
        #[cfg(all(xrg_bindings, not(target_arch = "wasm32")))]
        if can_pair && !fixed_trace && device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            program.warm(device, projection, clip, combined, &mut self.coverage);
        }
        // Alternate complete schedules only on unreserved frames. The
        // local comparison always measures consecutive trace passes.
        let diffuse_first = !combined
            && !fixed_trace
            && probe.is_none()
            && reflection_size.is_some()
            && indirect_size.is_some()
            && crate::specialization::Family::new(
                "lighting order",
                1,
                ("SSR first", false),
                ("GI first", true),
            )
            .choose_frame(
                size,
                (
                    reflection_size,
                    indirect_size,
                    bounce > 0.,
                    depth_mode,
                    samples.get(),
                    clip,
                ),
            );
        // The 4x single-bounce variants have smaller resource interfaces.
        // Keep the general pipeline for all other combinations.
        let single_bounce = samples == SampleCount::X4 && packed && bounce == 0.0;
        #[cfg(test)]
        let single_bounce = single_bounce && !self.force_general_composite;
        let diffuse_only = single_bounce && surfaces.indirect == IndirectLayout::Diffuse;
        let (fragment, format, attachment) = match target {
            ScreenTarget::Single { color, hdr } => (
                "composite",
                if hdr { HDR_FORMAT } else { COLOR_FORMAT },
                color_attachment(color, wgpu::Color::TRANSPARENT),
            ),
            ScreenTarget::Multisampled {
                color,
                resolve,
                keep_samples,
                ..
            } => (
                "composite_samples",
                HDR_FORMAT,
                wgpu::RenderPassColorAttachment {
                    view: color,
                    depth_slice: None,
                    resolve_target: resolve,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: if keep_samples {
                            wgpu::StoreOp::Store
                        } else {
                            wgpu::StoreOp::Discard
                        },
                    },
                },
            ),
        };
        let composite = if diffuse_only {
            "composite_diffuse_samples"
        } else if single_bounce {
            "composite_reflected_samples"
        } else {
            fragment
        };
        let key = frame::Key {
            size,
            ssr: reflection_size,
            gi: indirect_size,
            layout: surfaces.indirect,
            samples,
            format,
            depth: depth.texture().format(),
            bounce: bounce > 0.,
            combined,
            diffuse_first,
            composite,
            resolve: attachment.resolve_target.is_some(),
        };
        self.frames.encode(
            device,
            encoder,
            key,
            program,
            params,
            surfaces,
            depth,
            snapshot,
            attachment,
            probe,
            projection,
            clip,
            &mut self.coverage,
        )?;
        Ok([
            reflection_size,
            indirect_size,
            indirect_size.filter(|_| bounce > 0.0),
        ]
        .map(|size| size.map_or(0, |size| size.into_iter().map(u64::from).product())))
    }
}

struct ScreenProgram {
    pipelines: pso::Pipelines,
    shader: wgpu::ShaderModule,
    reflected: crate::rdg::ShaderInterface,
    generated: bool,
    preference: bool,
    estimate: Option<(crate::rdg::FusionCost, bool)>,
}

pub(super) fn pair_description() -> Result<crate::rdg::FragmentGraph, String> {
    let mut g = crate::rdg::FragmentGraph::default();
    for specular in [true, false] {
        let pos = g.position();
        let pixel = g.call("trace_pixel", &[pos])?;
        let sample = g.call("nearest_sample", &[pixel])?;
        let data = g.call("trace_data", &[pixel, sample])?;
        let origin = g.call("trace_origin", &[pixel])?;
        if specular {
            let surface = g.call("reflection_surface", &[data])?;
            let guard = g.call("specular_active", &[surface])?;
            let result = g.call("reflect_from", &[surface, origin])?;
            g.output(guard, result)?;
        } else {
            let normal = g.call("diffuse_normal", &[data])?;
            let material = g.call("trace_material", &[pixel, sample])?;
            let bounce = g.call("receives_diffuse", &[material])?;
            let guard = g.call("diffuse_active", &[normal, data, material, bounce])?;
            let result = g.call("indirect_from", &[pos, origin, normal, bounce])?;
            g.output(guard, result)?;
        }
    }
    Ok(g)
}

fn generate_pair(source: &str) -> Result<crate::rdg::FusedFragment, String> {
    pair_description()?.compile(source, "trace_shared", 4)
}

fn make_shader(
    device: &wgpu::Device,
    multisampled: bool,
    packed: bool,
) -> Result<ScreenProgram, String> {
    let (depth, texture) = if multisampled {
        (
            include_str!("../screen_reflection_msaa.wgsl"),
            "texture_multisampled_2d",
        )
    } else {
        (
            include_str!("../screen_reflection_single.wgsl"),
            "texture_2d",
        )
    };
    let (data, indirect) = if packed {
        (
            include_str!("../screen_data_packed.wgsl"),
            include_str!("../screen_indirect.wgsl"),
        )
    } else {
        (include_str!("../screen_data_float.wgsl"), "")
    };
    let source = [
        screen_depth::SHADER,
        include_str!("../screen_packing.wgsl"),
        depth,
        &data.replace("XRACK_SCREEN_TEXTURE", texture),
        include_str!("../screen_reflection.wgsl"),
        indirect,
    ]
    .join("\n");
    let fused = if packed && crate::rdg::adaptive() {
        generate_pair(&source)
            .inspect_err(|error| tracing::warn!(%error,"using separate screen traces"))
            .ok()
    } else {
        None
    };
    let estimate = fused.as_ref().map(|f| (f.cost, f.used_mlir));
    let preference = estimate
        .is_some_and(|(cost, _)| cost.prefer_fused(crate::rdg::FusionCost::budget_for(device)));
    let (source, reflected, generated) = if let Some(f) = fused {
        (f.source, f.interface, true)
    } else {
        let interface = crate::rdg::ShaderInterface::wgsl(&source)?;
        (source, interface, false)
    };
    let shader = device.cached_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("XRack screen-space lighting"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    Ok(ScreenProgram {
        pipelines: Default::default(),
        shader,
        reflected,
        generated,
        preference,
        estimate,
    })
}

fn color_attachment(
    view: &wgpu::TextureView,
    clear: wgpu::Color,
) -> wgpu::RenderPassColorAttachment<'_> {
    wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(clear),
            store: wgpu::StoreOp::Store,
        },
    }
}

pub(super) fn surface_targets(
    multisampled: bool,
    indirect: IndirectLayout,
) -> [Option<wgpu::ColorTargetState>; 4] {
    surface_formats(multisampled, indirect).map(|format| {
        Some(wgpu::ColorTargetState {
            format,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })
    })
}

fn surface_formats(multisampled: bool, indirect: IndirectLayout) -> [wgpu::TextureFormat; 4] {
    if indirect == IndirectLayout::Diffuse {
        // Keep the normal, response, ambient and per-sample peak at full
        // precision. Without SSR the specular and probe RGB lanes are dead.
        return [
            HDR_FORMAT,
            INDIRECT_METADATA_FORMAT,
            wgpu::TextureFormat::R16Uint,
            wgpu::TextureFormat::R16Float,
        ];
    }
    let metadata = if indirect.enabled() {
        INDIRECT_METADATA_FORMAT
    } else if multisampled {
        REFLECTION_METADATA_FORMAT
    } else {
        HDR_FORMAT
    };
    [HDR_FORMAT, metadata, metadata, HDR_FORMAT]
}

#[derive(Clone)]
struct PassPipeline {
    label: &'static str,
    render: wgpu::RenderPipeline,
    inputs: wgpu::BindGroupLayout,
}

impl PassPipeline {
    fn new(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        fragment: &str,
        format: wgpu::TextureFormat,
        samples: SampleCount,
        (projection, clip_depth): (screen_depth::Mode, bool),
        output_count: usize,
    ) -> Self {
        let compilation = screen_depth::compilation(projection);
        let mut constants;
        let compilation = if clip_depth {
            constants = compilation.constants.to_vec();
            constants.push(("SSR_CLIP_DEPTH", 1.0));
            wgpu::PipelineCompilationOptions {
                constants: &constants,
                ..compilation
            }
        } else {
            compilation
        };
        let apply_to_samples = samples.multisampled();
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let targets = [
            Some(wgpu::ColorTargetState {
                format,
                blend: apply_to_samples.then_some(wgpu::BlendState {
                    color: add,
                    alpha: wgpu::BlendComponent::REPLACE,
                }),
                write_mask: if apply_to_samples {
                    wgpu::ColorWrites::RED | wgpu::ColorWrites::GREEN | wgpu::ColorWrites::BLUE
                } else {
                    wgpu::ColorWrites::ALL
                },
            }),
            Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }),
        ];
        let [base, guide] = targets;
        let targets = [base, guide.clone(), guide.clone(), guide];
        let render = device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("XRack screen-space reflection pass"),
            layout: None,
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(fragment),
                compilation_options: compilation,
                targets: &targets[..output_count],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: samples.get(),
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        let inputs = render.get_bind_group_layout(0);
        let label = match fragment {
            "trace" => "XRack screen reflection trace",
            "trace_shared" => "XRack shared screen trace",
            "trace_indirect" => "XRack screen indirect trace",
            "denoise_indirect" => "XRack screen indirect denoise",
            "simulate_bounce" => "XRack screen indirect bounce",
            _ => "XRack screen reflection resolve",
        };
        Self {
            label,
            render,
            inputs,
        }
    }

    fn draw(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        inputs: &[wgpu::BindGroupEntry<'_>],
        attachments: &[Option<wgpu::RenderPassColorAttachment<'_>>],
    ) {
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XRack screen reflection attachments"),
            layout: &self.inputs,
            entries: inputs,
        });
        crate::rdg::sample_images(inputs.iter().filter_map(|b| match b.resource {
            wgpu::BindingResource::TextureView(v) => Some(v),
            _ => None,
        }));
        let mut pass = crate::viewport_gpu_timing::render_pass(
            encoder,
            &wgpu::RenderPassDescriptor {
                label: Some(self.label),
                color_attachments: attachments,
                ..Default::default()
            },
        );
        pass.set_pipeline(&self.render);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[test]
fn diffuse_layout_requires_supported_targets_and_no_specular_trace() {
    let mut node = Node::new("SceneView3D", None);
    node.set_property(
        "screen-space-global-illumination",
        xrack_runtime::Value::Bool(true),
    );
    node.set_property("screen-space-reflections", xrack_runtime::Value::Bool(true));
    let mut settings = ScreenSettings::default();
    assert_eq!(IndirectLayout::select(settings, true), IndirectLayout::Off);
    settings.indirect = IndirectSettings::from_node(&node);
    assert_eq!(
        IndirectLayout::select(settings, false),
        IndirectLayout::Full
    );
    assert_eq!(
        IndirectLayout::select(settings, true),
        IndirectLayout::Diffuse
    );
    settings.reflection = ReflectionSettings::from_node(&node);
    assert_eq!(IndirectLayout::select(settings, true), IndirectLayout::Full);
}
