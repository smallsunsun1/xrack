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
    reflection: [Option<Attachment>; 2],
    indirect: [Option<Attachment>; 2],
    filtered: Option<Attachment>,
    shaders: [Option<wgpu::ShaderModule>; 4],
    trace: [[Option<PassPipeline>; 8]; screen_depth::MODES],
    shared_plan: Option<([u32; 2], [u32; 2], bool)>,
    shared_trace: [[Option<PassPipeline>; 4]; screen_depth::MODES],
    #[cfg(test)]
    pub(super) force_shared_trace: Option<bool>,
    indirect_trace: [[Option<PassPipeline>; 2]; screen_depth::MODES],
    bounce: [[Option<PassPipeline>; 2]; screen_depth::MODES],
    denoise: Option<PassPipeline>,
    composite: [[Option<PassPipeline>; 12]; screen_depth::MODES],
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
    ) -> [u64; 3] {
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
        let shader = self.shaders[shader_index]
            .get_or_insert_with(|| make_shader(device, multisampled, packed));
        let texture = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        let uniform = wgpu::BindGroupEntry {
            binding: 0,
            resource: params.as_entire_binding(),
        };
        let mut ray_inputs = vec![
            uniform.clone(),
            texture(1, &surfaces.radiance),
            texture(2, depth),
            texture(3, &surfaces.data[0]),
        ];
        if let ScreenTarget::Multisampled { depth_snapshot, .. } = target {
            ray_inputs.push(wgpu::BindGroupEntry {
                binding: 7,
                resource: depth_snapshot.as_entire_binding(),
            });
        }
        let reflected = reflection_size.map(|n| trace_targets(&mut self.reflection, device, n));
        let diffuse = indirect_size.map(|n| trace_targets(&mut self.indirect, device, n));
        let clip = settings.reflection.is_some_and(|v| v.clip_depth)
            && matches!(
                projection,
                screen_depth::Mode::Flat | screen_depth::Mode::FlatReverse
            );
        let ms = usize::from(multisampled);
        let mut combined = false;
        let mut probe = None;
        if let (Some(r), Some(i), Some(ssr), Some(gi)) = (
            reflection_size,
            indirect_size,
            settings.reflection,
            settings.indirect,
        ) && surfaces.indirect == IndirectLayout::Full
            && crate::rdg::adaptive()
            && device.limits().max_color_attachments >= 4
            && device.limits().max_color_attachment_bytes_per_sample >= 32
        {
            if self.shared_plan.is_none_or(|(a, b, _)| (a, b) != (r, i)) {
                self.shared_plan = Some((r, i, common_receivers(r, i).unwrap_or(false)));
            }
            if self.shared_plan.is_some_and(|(_, _, ok)| ok) {
                // Equal receiver grids remove a full pass. Seed the shared
                // implementation, then let measured register pressure or
                // whole-frame regressions select the separate pipelines.
                let family = crate::specialization::Family::new(
                    "SSR + GI",
                    2,
                    ("shared receivers", true),
                    ("separate", false),
                );
                #[cfg(test)]
                let fixed = self.force_shared_trace;
                #[cfg(not(test))]
                let fixed: Option<bool> = None;
                if let Some(forced) = fixed {
                    combined = forced;
                } else if let Some(choice) = family.measure(
                    size,
                    (
                        r,
                        samples.get(),
                        depth_mode,
                        clip,
                        ssr.steps,
                        gi.rays,
                        gi.steps,
                        gi.strength > 0.,
                        gi.occlusion > 0.,
                        bounce > 0.,
                    ),
                    [1, 2, 0],
                ) {
                    combined = choice.value;
                    probe = choice.probe;
                }
            }
        }
        if !combined && let Some(views) = reflected {
            let index = shader_index + usize::from(clip) * 4;
            let trace = self.trace[depth_mode][index].get_or_insert_with(|| {
                PassPipeline::new(
                    device,
                    shader,
                    "trace",
                    HDR_FORMAT,
                    SampleCount::Single,
                    (projection, clip),
                )
            });
            trace.draw(device, encoder, &ray_inputs, &effect_attachments(views));
        }
        let indirect = diffuse.zip(indirect_size).map(|(views, size)| {
            ray_inputs.push(texture(4, &surfaces.data[1]));
            if combined && let Some([color, guide]) = reflected {
                let trace = self.shared_trace[depth_mode][ms + usize::from(clip) * 2]
                    .get_or_insert_with(|| {
                        PassPipeline::new(
                            device,
                            shader,
                            "trace_shared",
                            HDR_FORMAT,
                            SampleCount::Single,
                            (projection, clip),
                        )
                    });
                let attachments = [color, guide, views[0], views[1]]
                    .map(|v| Some(color_attachment(v, wgpu::Color::TRANSPARENT)));
                trace.draw(device, encoder, &ray_inputs, &attachments);
            } else {
                let trace = self.indirect_trace[depth_mode][ms].get_or_insert_with(|| {
                    PassPipeline::new(
                        device,
                        shader,
                        "trace_indirect",
                        HDR_FORMAT,
                        SampleCount::Single,
                        (projection, false),
                    )
                });
                trace.draw(device, encoder, &ray_inputs, &effect_attachments(views));
            }
            if let Some(timer) = probe {
                timer.finish(encoder);
            }
            let filtered = Attachment::get(&mut self.filtered, device, size, HDR_FORMAT, 1, true);
            let filter = self.denoise.get_or_insert_with(|| {
                PassPipeline::new(
                    device,
                    shader,
                    "denoise_indirect",
                    HDR_FORMAT,
                    SampleCount::Single,
                    (screen_depth::Mode::Flat, false),
                )
            });
            filter.draw(
                device,
                encoder,
                &[uniform.clone(), texture(9, views[0]), texture(10, views[1])],
                &[Some(color_attachment(filtered, wgpu::Color::TRANSPARENT))],
            );
            let second = if bounce > 0.0 {
                let pipeline = self.bounce[depth_mode][usize::from(multisampled)]
                    .get_or_insert_with(|| {
                        PassPipeline::new(
                            device,
                            shader,
                            "simulate_bounce",
                            HDR_FORMAT,
                            SampleCount::Single,
                            (projection, false),
                        )
                    });
                // The first trace has already been filtered, so its raw buffer
                // can be overwritten without reading and writing the same texture.
                let mut inputs: Vec<_> = ray_inputs
                    .iter()
                    .filter(|input| input.binding != 1)
                    .cloned()
                    .collect();
                inputs.extend([texture(9, filtered), texture(10, views[1])]);
                pipeline.draw(
                    device,
                    encoder,
                    &inputs,
                    &[Some(color_attachment(views[0], wgpu::Color::TRANSPARENT))],
                );
                views[0]
            } else {
                filtered
            };
            [filtered, views[1], second]
        });
        let Some([reflected, reflection_guide]) =
            reflected.or(indirect.map(|[light, guide, _]| [light, guide]))
        else {
            return [0; 3];
        };
        // The 4x single-bounce variants have smaller resource interfaces.
        // Keep the general pipeline for all other combinations.
        let single_bounce = samples == SampleCount::X4 && packed && bounce == 0.0;
        #[cfg(test)]
        let single_bounce = single_bounce && !self.force_general_composite;
        let diffuse_only = single_bounce && surfaces.indirect == IndirectLayout::Diffuse;
        let mut composite_inputs = vec![
            uniform,
            texture(2, depth),
            texture(3, &surfaces.data[0]),
            texture(4, &surfaces.data[1]),
            texture(5, &surfaces.data[2]),
        ];
        if !diffuse_only {
            composite_inputs.extend([texture(6, reflected), texture(8, reflection_guide)]);
        }
        if let Some([light, guide, bounce]) = indirect {
            composite_inputs.extend([texture(9, light), texture(10, guide)]);
            if !single_bounce {
                composite_inputs.push(texture(11, bounce));
            }
        }
        let (mode, fragment, format, attachment) = match target {
            ScreenTarget::Single { color, hdr } => {
                composite_inputs.push(texture(1, &surfaces.radiance));
                (
                    usize::from(hdr),
                    "composite",
                    if hdr { HDR_FORMAT } else { COLOR_FORMAT },
                    color_attachment(color, wgpu::Color::TRANSPARENT),
                )
            }
            ScreenTarget::Multisampled {
                color,
                resolve,
                keep_samples,
                ..
            } => (
                1 + samples.slot(),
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
        let (slot, fragment) = if diffuse_only {
            (10, "composite_diffuse_samples")
        } else if single_bounce {
            (11, "composite_reflected_samples")
        } else {
            (5 * usize::from(packed) + mode, fragment)
        };
        let composite = self.composite[depth_mode][slot].get_or_insert_with(|| {
            PassPipeline::new(
                device,
                shader,
                fragment,
                format,
                samples,
                (projection, false),
            )
        });
        composite.draw(device, encoder, &composite_inputs, &[Some(attachment)]);
        [
            reflection_size,
            indirect_size,
            indirect_size.filter(|_| bounce > 0.0),
        ]
        .map(|size| size.map_or(0, |size| size.into_iter().map(u64::from).product()))
    }
}

// Both paths are bound to the same immutable opaque surface versions in
// this resolve. No value here is a cached texture or valid across views.
fn common_receivers(r: [u32; 2], i: [u32; 2]) -> Result<bool, String> {
    let mut graph = crate::rdg::CommonGraph::default();
    let depth = graph.import(([0, 0], "depth"));
    let surface = graph.import(([0, 0], "surface"));
    let mut describe = |size, kind| -> Result<_, String> {
        let pixel = graph.pure("address", (size, "pixel"), &[])?;
        let nearest = graph.pure("nearest", (size, "sample"), &[pixel, depth])?;
        let metadata = graph.pure("read surface", (size, "packed"), &[surface, nearest])?;
        let origin = graph.pure("unproject", (size, "position"), &[depth, pixel])?;
        let trace = graph.pure(kind, (size, "lighting"), &[metadata, origin])?;
        Ok((trace, metadata, origin))
    };
    let (ssr, a, b) = describe(r, "specular")?;
    let (gi, c, d) = describe(i, "indirect")?;
    let plan = graph.compile(&[ssr, gi])?;
    Ok(plan.shared(a, c) && plan.shared(b, d))
}

#[test]
fn common_receiver_grid_needs_matching_samples() {
    assert_eq!(common_receivers([321, 181], [321, 181]), Ok(true));
    assert_eq!(common_receivers([321, 181], [321, 180]), Ok(false));
}

fn make_shader(device: &wgpu::Device, multisampled: bool, packed: bool) -> wgpu::ShaderModule {
    let (depth, texture) = if multisampled {
        (
            include_str!("screen_reflection_msaa.wgsl"),
            "texture_multisampled_2d",
        )
    } else {
        (include_str!("screen_reflection_single.wgsl"), "texture_2d")
    };
    let (data, indirect) = if packed {
        (
            include_str!("screen_data_packed.wgsl"),
            include_str!("screen_indirect.wgsl"),
        )
    } else {
        (include_str!("screen_data_float.wgsl"), "")
    };
    let source = [
        screen_depth::SHADER,
        include_str!("screen_packing.wgsl"),
        depth,
        &data.replace("XRACK_SCREEN_TEXTURE", texture),
        include_str!("screen_reflection.wgsl"),
        indirect,
    ]
    .join("\n");
    device.cached_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("XRack screen-space lighting"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    })
}

fn trace_targets<'a>(
    pool: &'a mut [Option<Attachment>; 2],
    device: &wgpu::Device,
    size: [u32; 2],
) -> [&'a wgpu::TextureView; 2] {
    pool.each_mut()
        .map(|slot| Attachment::get(slot, device, size, HDR_FORMAT, 1, true))
}

fn effect_attachments(
    views: [&wgpu::TextureView; 2],
) -> [Option<wgpu::RenderPassColorAttachment<'_>>; 2] {
    views.map(|view| Some(color_attachment(view, wgpu::Color::TRANSPARENT)))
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
        let output_count = match fragment {
            "trace_shared" => 4,
            "trace" | "trace_indirect" => 2,
            _ => 1,
        };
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
