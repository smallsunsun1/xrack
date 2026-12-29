//! Decide which render surfaces are needed from the visible material set.
//! None of these decisions starts a color pass.
use super::*;
use multisampling::SampleCount;
use setup::Source;
use xrack_runtime::scene3d::{FogVolume3D, SceneModel};

pub(super) struct Visible<'a> {
    pub source: &'a Source<'a>,
    pub view: &'a View<'a>,
    pub instances: Option<&'a InstanceSet>,
    pub objects: Option<&'a Arc<[SceneObject]>>,
    pub visibility: &'a SceneVisibility,
    pub prepared_visibility: &'a SceneVisibility,
    pub mesh_draws: &'a [extensions::ExtensionMeshDraw],
    pub particles: Option<&'a ParticleDraw<'a>>,
    pub extensions: Option<&'a PreparedExtensions<'a>>,
    pub composite: Option<CompositeInput<'a>>,
}

#[derive(Clone, Copy)]
pub(super) struct TransmissionNeeds {
    pub blur: f32,
    pub writes_depth: bool,
    pub needs_depth: bool,
}

pub(super) struct Sampling {
    pub count: SampleCount,
    pub snapshot: Option<wgpu::Buffer>,
    pub soft_direct: bool,
    pub soft_depth: Option<ParticleDepth>,
}

pub(super) struct SampleInputs {
    pub requested: bool,
    pub weighted: bool,
    pub volume_depth: bool,
    pub particles: Option<(bool, [[f32; 4]; 3])>,
}

impl Visible<'_> {
    pub(super) fn depth_prepasses(
        &self,
        storage: bool,
        path: world::TrianglePath,
    ) -> depth::Prepasses {
        let Self {
            view,
            source,
            objects,
            instances,
            visibility,
            ..
        } = *self;
        let depth_format = source.depth.format;
        let initial_depth = source.depth.initial;
        let node = source.node;
        let View {
            offscreen,
            depthless,
            inline_origin,
            stencil,
            renderables,
            pipeline: pipeline_state,
            ..
        } = *view;
        // Reuse an explicitly requested scene prepass. Opting in can
        // also request the prepass for large imported triangle streams.
        static MODE: std::sync::OnceLock<Option<std::ffi::OsString>> = std::sync::OnceLock::new();
        let depth_policy = MODE.get_or_init(|| std::env::var_os("XRACK_SCENE_HIZ"));
        let requested_depth = node.boolean("depth-prepass", false);
        let scene_hiz = depth_policy.as_deref() != Some(std::ffi::OsStr::new("0"))
            && storage
            && !offscreen
            && !depthless
            && inline_origin.is_none()
            && self.extensions.is_none()
            && depth_format == DEPTH_FORMAT
            && matches!(initial_depth, wgpu::LoadOp::Clear(_))
            && (requested_depth || depth_policy.as_deref() == Some(std::ffi::OsStr::new("1")))
            && ((requested_depth && instances.is_some_and(InstanceSet::supports_gpu_frustum))
                || (path != world::TrianglePath::Hardware
                    && objects.is_some_and(|rows| {
                        rows.iter().enumerate().any(|(i, obj)| {
                            visibility.contains(i as u32)
                                && matches!(obj.mesh, Mesh3D::Imported(_))
                                && obj.mesh.influences().is_none()
                                && obj.mesh.morph_geometry().is_none()
                                && path.wants(obj.mesh.vertices().len().div_ceil(96) as u32)
                        })
                    })));
        let (prepasses, scene_depth_prepass) = instances
            .as_ref()
            .filter(|_| stencil.is_none() && pipeline::uses_material_prepass(pipeline_state))
            .zip(objects)
            .map_or(([false; 2], false), |(set, objects)| {
                let explicit = set.visible_prepasses(visibility, objects, renderables);
                (
                    explicit,
                    !offscreen
                        && (requested_depth || (scene_hiz && !explicit[0]))
                        && set.has_visible_scene_depth(visibility, objects),
                )
            });
        depth::Prepasses {
            explicit: prepasses,
            scene: scene_depth_prepass,
            requested: requested_depth,
            hiz: scene_hiz,
        }
    }

    // An unlit material contributes its own radiance. A hidden caster
    // must not darken it when a native extension takes over a front mesh.
    // Unknown geometry and lit overrides still need the tracing path.
    fn needs_hybrid_lighting(&self) -> bool {
        let receives = |mesh: &Mesh3D| {
            mesh.parts().is_empty()
                || mesh
                    .sections()
                    .any(|(_, mat)| mat.is_none_or(|v| v.pbr.is_some()))
        };
        self.extensions.is_some_and(|e| e.managed_world())
            || self.mesh_draws.iter().any(|draw| {
                draw.material
                    .as_ref()
                    .is_some_and(|v| v.material().pbr.is_some())
            })
            || self
                .particles
                .is_some_and(|draw| draw.model_meshes().any(receives))
            || self
                .objects
                .is_none_or(|objects| objects.iter().any(|o| receives(&o.mesh)))
    }

    pub(super) fn screen_effects(&self) -> ScreenSettings {
        let Self {
            objects,
            particles,
            prepared_visibility,
            mesh_draws,
            ..
        } = *self;
        let node = self.source.node;
        let offscreen = self.view.offscreen;
        let debug_material = self.source.diagnostic.active();
        let depthless = self.view.depthless;
        let mut effects = ScreenSettings::default();
        if !offscreen && !debug_material && !depthless {
            let replacement_surfaces = mesh_draws.iter().any(|draw| {
                draw.material.as_ref().is_some_and(|replacement| {
                    let material = replacement.material();
                    material.pbr.is_some() && material.depth_draw_mode != MeshDepthDraw::Never
                })
            });
            let visible_material = |receives: &dyn Fn(&Mesh3D) -> bool| {
                replacement_surfaces
                    || objects.is_some_and(|objects| {
                        objects.iter().enumerate().any(|(index, object)| {
                            prepared_visibility.contains(index as u32) && receives(&object.mesh)
                        })
                    })
                    || particles.is_some_and(|draw| draw.model_meshes().any(receives))
            };
            effects.reflection = ReflectionSettings::from_node(node)
                .filter(|settings| visible_material(&|mesh| settings.receives(mesh)));
            effects.indirect =
                IndirectSettings::from_node(node).filter(|_| visible_material(&receives_occlusion));
        }
        effects
    }

    pub(super) fn transmission(&self) -> Option<TransmissionNeeds> {
        let Self {
            instances,
            objects,
            visibility,
            particles,
            ..
        } = *self;
        let renderables = self.view.renderables;
        if self.view.depthless {
            return None;
        }
        let mesh = instances
            .zip(objects)
            .and_then(|(set, objects)| set.visible_transmission(visibility, objects, renderables));
        mesh.into_iter()
            .chain(particles.and_then(|draw| draw.model_transmission(renderables)))
            .reduce(|a, b| (a.0.max(b.0), a.1 || b.1, a.2 || b.2))
            .map(|(blur, writes_depth, needs_depth)| TransmissionNeeds {
                blur,
                writes_depth,
                needs_depth,
            })
    }

    pub(super) fn particle_depth(&self, weighted: bool) -> Option<(bool, [[f32; 4]; 3])> {
        let Self {
            particles,
            objects,
            prepared_visibility,
            composite,
            extensions,
            ..
        } = *self;
        let View {
            raster_camera,
            raster_size,
            depthless,
            renderables,
            ..
        } = *self.view;
        let named_geometry = self.source.named_geometry();
        let depth_clear = self.source.depth.clear;
        particles.and_then(|draw| {
            let direct = draw.depth_fade(weighted)?;
            if named_geometry.is_some() || depthless {
                return None;
            }
            let opaque_geometry = || {
                objects.is_some_and(|objects| {
                    objects.iter().enumerate().any(|(index, object)| {
                        prepared_visibility.contains(index as u32) && object.mesh.has_opaque_parts()
                    })
                }) || draw
                    .model_meshes_with_fading()
                    .any(|(mesh, fading)| !fading && mesh.has_opaque_parts())
            };
            (composite.is_some_and(CompositeInput::has_depth)
                || extensions
                    .iter()
                    .flat_map(|extensions| extensions.replacements())
                    .any(CompositeInput::has_depth)
                || renderables.includes(false) && opaque_geometry())
            .then(|| ParticleDepth::parameters(*raster_camera, raster_size, depth_clear))
            .flatten()
            .map(|parameters| (direct, parameters))
        })
    }

    fn can_resolve_in_tile(
        &self,
        format: wgpu::TextureFormat,
        presentation: &presentation::Plan<'_>,
        blend: &Blending,
        effects: ScreenSettings,
        transmission: Option<TransmissionNeeds>,
        supersampled: bool,
    ) -> bool {
        static TILE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        // Linear MSAA samples must survive whenever blending or post effects
        // will read them. The sRGB attachment clamps each covered sample.
        !self.view.offscreen
            && !supersampled
            && self.view.inline_origin.is_none()
            && !presentation.retain_display
            && self.source.sample().is_none()
            && format == COLOR_FORMAT
            && !self.source.load_color()
            && !blend.weighted
            && !blend.visible_transparency
            && !blend.has_custom_blend
            && self.particles.is_none()
            && !blend.world_alpha
            && transmission.is_none()
            && !effects.active()
            && self.view.panels.is_empty()
            && self.composite.is_none()
            && self.extensions.is_none()
            && presentation.post.neutral()
            && *TILE.get_or_init(|| std::env::var("XRACK_TILE_RESOLVE").as_deref() == Ok("1"))
    }

    pub(super) fn samples(
        &self,
        device: &wgpu::Device,
        (support, opaque): (&multisampling::SampleSupport, &mut OpaqueDepth),
        post: &mut PostSettings<'_>,
        effects: &mut ScreenSettings,
        inputs: SampleInputs,
    ) -> Sampling {
        let requested = if !self.view.offscreen && inputs.requested {
            SampleCount::requested(self.source.node)
        } else {
            SampleCount::Single
        };
        let select = |effects| {
            self.source.color_pass.map_or_else(
                || {
                    support.select(
                        requested,
                        post.uses_linear_intermediate(),
                        inputs.weighted,
                        effects,
                    )
                },
                |capture| capture.samples,
            )
        };
        let mut count = select(*effects);
        let snapshot = (inputs.particles.is_some()
            || inputs.volume_depth
            || count.multisampled() && effects.active())
        .then(|| opaque.prepare(device, self.view.raster_size))
        .flatten();
        let (soft_direct, soft_depth) = match inputs.particles.zip(snapshot.as_ref()) {
            Some(((direct, parameters), pixels)) => (
                direct,
                Some(ParticleDepth::new(device, pixels.clone(), parameters)),
            ),
            None => (false, None),
        };
        if count.multisampled() && effects.active() && snapshot.is_none() {
            *effects = ScreenSettings::default();
            count = select(*effects);
        }
        // Screen and ray corrections must be added before quantization.
        // Otherwise toggling a fully covered ray pass changes the transfer
        // function even when no ray dispatch is needed.
        if effects.active() {
            post.require_linear_intermediate();
        }
        Sampling {
            count,
            snapshot,
            soft_direct,
            soft_depth,
        }
    }

    fn use_linked(
        &self,
        device: &wgpu::Device,
        blend: &Blending,
        method: Option<&str>,
        raster: RasterMode,
        multisampling: bool,
        support: &Support<'_>,
    ) -> bool {
        blend.weighted
            && !blend.world_alpha
            && method == Some("linked-list")
            && support.linked
            && (!multisampling
                || support.per_sample
                    && device.limits().max_inter_stage_shader_variables
                        >= 15 + u32::from(raster == RasterMode::ShaderLine))
            && !blend.ordered_material
            && !blend.has_custom_blend
            && linked_texture_budget(device, self.objects, self.visibility, self.particles)
    }
}

pub(super) struct GeometryStyle {
    pub selected: bool,
    pub lod_fade: bool,
    pub sample_count: SampleCount,
    pub raster: RasterMode,
}

pub(super) struct Illumination {
    pub lights: LightSet,
    pub directional: bool,
    pub global_directional_count: Option<u8>,
    pub fog: Fog,
    pub specular_aa: f32,
    pub compact_view: bool,
    pub scattering: volumetric_fog::Scattering,
}

impl Illumination {
    pub(super) fn new(
        node: &Node,
        view: &View<'_>,
        model: Option<&SceneModel>,
        selection: Option<&SceneGeometry>,
        [r, g, b]: [f64; 3],
        fog_background: bool,
    ) -> Self {
        let camera = view.camera;
        let raster_camera = view.raster_camera;
        let lights = LightSet::from_node(node, model, selection, camera.layer_mask());
        let directional = lights.lights().iter().all(|light| {
            matches!(
                light.source,
                xrack_runtime::scene3d::SceneLightSource::Directional { .. }
            )
        });
        let global_directional_count = if directional
            && lights.lights().len() <= 2
            && lights
                .lights()
                .iter()
                .all(|light| light.scope.packed() == 0)
        {
            Some(lights.lights().len() as u8)
        } else {
            None
        };
        let fog = Fog::from_node(node, [r, g, b]);
        let specular_aa = f32::from(u8::from(node.boolean("specular-aa", false)));
        let compact_view = !lights.has_ambient() && !raster_camera.has_custom_projection();
        let scattering = volumetric_fog::Scattering::for_view(
            node,
            fog_background,
            fog_background
                && lights
                    .lights()
                    .iter()
                    .any(|light| light.radiance.iter().any(|&channel| channel > 0.0)),
        );
        Self {
            lights,
            directional,
            global_directional_count,
            fog,
            specular_aa,
            compact_view,
            scattering,
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn precompile(
        &self,
        pipelines: &mut Pipelines,
        device: &wgpu::Device,
        visible: &Visible<'_>,
        geometry: bool,
        environment: bool,
        complex: bool,
    ) {
        pipelines.prepare_compact_shader(device, || {
            geometry
                && !visible.view.offscreen
                && self.compact_view
                && self.global_directional_count.is_some()
                && !visible.source.node.boolean("shadows", false)
                && !environment
                && !complex
                && !visible.source.diagnostic.active()
                && self.fog.color_density[3] == 0.
                && self.specular_aa == 0.
        });
    }

    pub(super) fn output<'a>(
        &self,
        source: &Source<'a>,
        view: &View<'_>,
        format: wgpu::TextureFormat,
        post: &PostSettings<'_>,
        fog_volumes: &[std::borrow::Cow<'_, FogVolume3D>],
        style: GeometryStyle,
    ) -> ColorOutput<'a> {
        let GeometryStyle {
            selected,
            lod_fade,
            sample_count,
            raster,
        } = style;
        let View {
            camera,
            raster_camera,
            offscreen,
            inline_origin,
            depthless,
            reverse_depth,
            renderables,
            pipeline: pipeline_state,
            ..
        } = *view;
        let node = source.node;
        let named_geometry = source.named_geometry();
        let depth_format = source.depth.format;
        let attachment_blends = source.attachment_blends();
        let debug_material = source.diagnostic.active();
        let reflection = source.reflection();
        ColorOutput {
            hdr: offscreen || post.uses_linear_intermediate(),
            format_override: (inline_origin.is_some()
                || offscreen
                    && named_geometry.is_none_or(|geometry| geometry.combined)
                    && format != HDR_FORMAT)
                .then_some(format),
            encode_srgb: inline_origin.is_some() && !format.is_srgb(),
            reverse_winding: reflection ^ raster_camera.reverses_winding(),
            reverse_depth,
            lod_fade,
            sample_count,
            pass: ColorPass::Opaque,
            renderables,
            pipeline_state: {
                let mut baked = pipeline_state;
                if let Some(stencil) = &mut baked.stencil {
                    stencil.reference = 0;
                }
                baked
            },
            depth_format,
            attachment_blends,
            raster,
            screen_reflections: false,
            screen_indirect_light: Default::default(),
            capture_geometry: None,
            named_geometry: false,
            lightmapped: false,
            model_particles: false,
            linked_transparency: false,
            debug_material,
            depthless,
            light_ambient: self.lights.has_light_ambient(),
            direct_lighting: false,
            compact_view: false,
            compact_projection: if !camera.is_orthographic() {
                CompactProjection::Perspective
            } else {
                CompactProjection::General
            },
            // Keep a ready highlight variant for perspective views with an authored selection.
            selection_highlight: selected
                || (!raster_camera.is_orthographic()
                    && (node.properties.contains_key("selected-object")
                        || node.properties.contains_key("selected-nodes"))),
            receiver: Default::default(),
            no_sections: raster_camera.sections().is_empty(),
            global_directional_count: None,
            fog: self.scattering.mode(fog_volumes),
        }
    }
}

pub(super) struct Support<'a> {
    pub samples: &'a multisampling::SampleSupport,
    pub linked: bool,
    pub per_sample: bool,
    pub triangle_path: world::TrianglePath,
    pub storage: bool,
}

pub(super) struct SurfacePlan {
    pub blend: Blending,
    pub depth: depth::Prepasses,
    pub effects: ScreenSettings,
    pub transmission: Option<TransmissionNeeds>,
    pub samples: Sampling,
    pub linked: bool,
}

impl Visible<'_> {
    /// Settle transparency and screen-space effects before allocating color and
    /// depth. A failed depth snapshot can still change the MSAA sample count.
    pub(super) fn plan(
        &self,
        ctx: &GpuPaintContext<'_>,
        support: Support<'_>,
        opaque: &mut OpaqueDepth,
        plan: &mut presentation::Plan<'_>,
        stats: &mut SceneDrawStats,
        raster: RasterMode,
    ) -> SurfacePlan {
        if plan.trace_rays
            && ray::automatic_lighting(self.source.node)
            && !self.needs_hybrid_lighting()
        {
            plan.trace_rays = false;
            plan.ray_motion = None;
        }
        let method = (!self.view.offscreen)
            .then(|| self.source.node.text("oit-method"))
            .flatten();
        let blend = Blending::plan(self, method);
        let depth = self.depth_prepasses(support.storage, support.triangle_path);
        let supersampled = self.view.raster_size != ctx.size;
        let mut effects = self.screen_effects();
        let transmission = self.transmission();
        if self.can_resolve_in_tile(
            ctx.format,
            plan,
            &blend,
            effects,
            transmission,
            supersampled,
        ) {
            plan.post.hdr = false;
            stats.tile_resolves += 1;
        }
        let samples = self.samples(
            ctx.device,
            (support.samples, opaque),
            &mut plan.post,
            &mut effects,
            SampleInputs {
                requested: (!supersampled || plan.reconstruction.is_some()) && plan.allow_msaa,
                weighted: blend.weighted,
                volume_depth: transmission.is_some_and(|t| t.needs_depth),
                particles: self.particle_depth(blend.weighted),
            },
        );
        if !self.view.offscreen {
            stats.last_sample_count = samples.count.get();
        }
        let linked = self.use_linked(
            ctx.device,
            &blend,
            method,
            raster,
            samples.count.multisampled(),
            &support,
        );
        SurfacePlan {
            blend,
            depth,
            effects,
            transmission,
            samples,
            linked,
        }
    }
}
