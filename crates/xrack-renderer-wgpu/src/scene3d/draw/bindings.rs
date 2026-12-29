//! One globals layout for ordinary, sky, transmission and lightmapped draws.
//! Only the unaugmented default group participates in the view cache.
use super::*;

pub(super) struct Globals<'a> {
    pub device: &'a wgpu::Device,
    pub pipelines: &'a Pipelines,
    pub uniforms: &'a wgpu::Buffer,
    pub lights: &'a wgpu::Buffer,
    pub matrices: &'a wgpu::Buffer,
    pub shadow: &'a shadow::ShadowAtlas,
    pub sampler: &'a wgpu::Sampler,
    pub occlusion: &'a wgpu::Buffer,
    pub background: &'a wgpu::TextureView,
    pub texture_sampler: &'a wgpu::Sampler,
    pub fallback_depth: &'a wgpu::Buffer,
    pub depth: &'a wgpu::TextureView,
    pub linked_frame: Option<&'a linked_transparency::LinkedFrame<'a>>,
    pub augment_slots: usize,
    pub multisampling: bool,
    pub augment: Option<(&'a [wgpu::TextureView], &'a wgpu::Buffer)>,
}

impl Globals<'_> {
    fn observe(
        &self,
        group: &wgpu::BindGroup,
        uniforms: &wgpu::Buffer,
        shadow: &wgpu::TextureView,
        background: &wgpu::TextureView,
        captured_depth: &wgpu::Buffer,
    ) {
        use crate::rdg::Access::{StorageRead, Uniform};
        if crate::rdg::capturing() {
            crate::rdg::array_view(shadow, 0..shadow.texture().depth_or_array_layers());
        }
        crate::rdg::sampled_group(
            group,
            [shadow, background],
            [
                (uniforms, Uniform),
                (self.lights, Uniform),
                (self.matrices, Uniform),
                (self.occlusion, StorageRead),
                (&self.shadow.packed, StorageRead),
                (captured_depth, StorageRead),
            ],
        );
    }
    fn bind(
        &self,
        uniforms: &wgpu::Buffer,
        background: &wgpu::TextureView,
        texture_sampler: &wgpu::Sampler,
        captured_depth: &wgpu::Buffer,
        linked: bool,
    ) -> wgpu::BindGroup {
        let buffer = |binding, value| wgpu::BindGroupEntry {
            binding,
            resource: value,
        };
        let entries = [
            buffer(0, uniforms.as_entire_binding()),
            buffer(1, self.lights.as_entire_binding()),
            buffer(2, self.matrices.as_entire_binding()),
            buffer(3, wgpu::BindingResource::TextureView(&self.shadow.depth)),
            buffer(4, wgpu::BindingResource::Sampler(self.sampler)),
            buffer(5, self.occlusion.as_entire_binding()),
            buffer(6, wgpu::BindingResource::TextureView(background)),
            buffer(7, wgpu::BindingResource::Sampler(texture_sampler)),
            buffer(8, captured_depth.as_entire_binding()),
            buffer(
                pipeline::PACKED_SHADOW_BINDING,
                self.shadow.packed.as_entire_binding(),
            ),
        ];
        let extended;
        let entries = if let Some(frame) = self.linked_frame.filter(|_| linked) {
            extended = entries
                .into_iter()
                .chain(frame.capture_entries(self.depth))
                .collect::<Vec<_>>();
            extended.as_slice()
        } else if let Some((views, projections)) = self.augment {
            extended = entries
                .into_iter()
                .chain(
                    views
                        .iter()
                        .enumerate()
                        .map(|(slot, view)| wgpu::BindGroupEntry {
                            binding: pipeline::AUGMENT_TEXTURE_BINDING + slot as u32,
                            resource: wgpu::BindingResource::TextureView(view),
                        }),
                )
                .chain(std::iter::once(wgpu::BindGroupEntry {
                    binding: pipeline::AUGMENT_CAPTURE_BINDING,
                    resource: projections.as_entire_binding(),
                }))
                .collect::<Vec<_>>();
            extended.as_slice()
        } else {
            &entries
        };
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("XRack 3D globals"),
            layout: self
                .pipelines
                .globals_layout(self.augment_slots, linked, self.multisampling),
            entries,
        });
        self.observe(
            &group,
            uniforms,
            &self.shadow.depth,
            background,
            captured_depth,
        );
        group
    }

    pub(super) fn background_group(
        &self,
        image: &wgpu::TextureView,
        depth: Option<&wgpu::Buffer>,
        linked: bool,
    ) -> wgpu::BindGroup {
        self.bind(
            self.uniforms,
            image,
            self.texture_sampler,
            depth.unwrap_or(self.fallback_depth),
            linked,
        )
    }

    pub(super) fn base(
        &self,
        cache: &mut VecDeque<DefaultSceneBindings>,
        replay: bool,
        auxiliary: bool,
    ) -> wgpu::BindGroup {
        if self.augment.is_some() {
            return self.background_group(self.background, None, false);
        }
        let buffers = [
            self.uniforms,
            self.lights,
            self.matrices,
            &self.shadow.packed,
            self.occlusion,
        ];
        let previous = cache.iter().position(|cached| {
            // Native atlas views span the full D2Array. Redraws can return
            // a new view over the same texture when replay is enabled.
            let same_depth = cached.shadow_depth == self.shadow.depth
                || replay && cached.shadow_depth.texture() == self.shadow.depth.texture();
            same_depth && buffers == cached.buffers.each_ref()
        });
        if let Some(cached) = previous.and_then(|index| cache.remove(index)) {
            let group = cached.group.clone();
            self.observe(
                &group,
                self.uniforms,
                &cached.shadow_depth,
                self.background,
                self.fallback_depth,
            );
            cache.push_front(cached);
            return group;
        }
        let group = self.background_group(self.background, None, false);
        let limit = if replay {
            2
        } else if auxiliary {
            1
        } else {
            RETAINED_MESH_VIEWS
        };
        cache.truncate(limit - 1);
        cache.push_front(DefaultSceneBindings {
            buffers: buffers.map(wgpu::Buffer::clone),
            shadow_depth: self.shadow.depth.clone(),
            group: group.clone(),
        });
        group
    }

    pub(super) fn sky(
        &self,
        uniforms: Option<&wgpu::Buffer>,
        sky: Option<&wgpu::TextureView>,
    ) -> Option<wgpu::BindGroup> {
        (uniforms.is_some() || sky.is_some()).then(|| {
            self.bind(
                uniforms.unwrap_or(self.uniforms),
                sky.unwrap_or(self.background),
                self.texture_sampler,
                self.fallback_depth,
                false,
            )
        })
    }

    pub(super) fn lightmaps<'a>(
        &self,
        textures: &mut LightmapTextures,
        queue: &wgpu::Queue,
        base: &'a wgpu::BindGroup,
        draws: &MeshColorDraws<'_>,
        mesh_replays: &[(&extensions::ExtensionMeshDraw, Option<Arc<ColorPlan>>)],
        depthless: bool,
    ) -> Option<LightmapBindings<'a>> {
        let params = draws.set.lightmap_parameters.as_ref()?;
        let sampler = textures.sampler(self.device);
        let mut mapped = HashMap::new();
        let native = draws
            .set
            .color_draws(draws.plan, draws.visibility)
            .map(|draw| (draw.source, draw.compacted, draws.plan));
        let individually_sorted = depthless
            .then(|| {
                draws
                    .visibility
                    .runs(0..draws.objects.len() as u32)
                    .flatten()
            })
            .into_iter()
            .flatten()
            .map(|source| (source, false, None));
        let extension = mesh_replays.iter().flat_map(|(draw, plan)| {
            let plan = plan.as_deref();
            draws
                .set
                .color_draws(plan, &draw.visibility)
                .map(move |draw| (draw.source, draw.compacted, plan))
        });
        for (source, compacted, plan) in native.chain(individually_sorted).chain(extension) {
            let Some(map) = draws.objects[source as usize].lightmap.as_ref() else {
                continue;
            };
            let key = (map.identity(), compacted);
            if let std::collections::hash_map::Entry::Vacant(entry) = mapped.entry(key) {
                let buffer = if compacted {
                    plan.and_then(|plan| plan.compact_lightmaps.as_ref())
                } else {
                    Some(params)
                };
                if let Some((buffer, texture)) =
                    buffer.zip(textures.texture(self.device, queue, map))
                {
                    entry.insert(self.bind(self.uniforms, &texture, &sampler, buffer, false));
                }
            }
        }
        (!mapped.is_empty()).then_some(LightmapBindings { base, mapped })
    }
}

/// Capture overrides last for this view only. A subsequent viewport must
/// reset every pipeline input, including the empty augment layout.
pub(super) struct Augment {
    pub flags: [u32; 4],
    pub views: Vec<wgpu::TextureView>,
    pub projections: wgpu::Buffer,
}

impl Augment {
    pub(super) fn configure(
        scene: &mut SceneGpu,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &DrawTarget<'_>,
        items: &Arc<ItemTextureViews>,
        shader_constants: &CaptureShaderConstants,
        augment: Option<&CaptureAugment>,
    ) -> Option<Self> {
        scene.pipelines.capture_shader_constants = shader_constants.clone();
        scene.pipelines.capture_augment = augment.map(|augment| augment.source.clone());
        scene.pipelines.capture_augment_color = augment.is_some_and(|augment| augment.writes_color);
        let items = match &target.output {
            Destination::Reflection {
                items: Some(items), ..
            } => &items.views,
            _ => items,
        };
        scene.meshes.materials.items.clone_from(items);
        scene.meshes.materials.captures.clone_from(target.captures);
        let augment_slots = augment.map_or(0, |augment| augment.textures.len());
        scene
            .pipelines
            .prepare_augment_layout(device, augment_slots);
        scene.pipelines.capture_augment_slots = augment_slots;
        augment.filter(|_| augment_slots != 0).map(|augment| {
            let materials = &scene.meshes.materials;
            let (flags, views, _) =
                materials.external_textures(device, queue, &augment.textures, augment_slots, false);
            let projections =
                materials.external_projections(device, &augment.textures, augment_slots);
            Self {
                flags,
                views,
                projections,
            }
        })
    }
}

impl Frame<'_> {
    pub(super) fn material_probes(
        &self,
        ctx: &mut GpuPaintContext<'_>,
        queue: &wgpu::Queue,
        environment: &mut EnvironmentGpu,
        masks: &visibility::Masks,
    ) -> environment::MaterialProbes {
        let prepared_visibility = masks.prepared();
        let particles = self
            .source
            .captured_particles()
            .map(|p| p.draw)
            .or(self.particle_draw);
        let material_meshes = self
            .geometry
            .into_iter()
            .flat_map(|geometry| {
                geometry
                    .material_probe_rows()
                    .iter()
                    .filter(|&&row| prepared_visibility.contains(row))
                    .map(|&row| &geometry.objects()[row as usize].mesh)
            })
            .chain(particles.into_iter().flat_map(|draw| draw.model_meshes()));
        environment.material_probes(
            (ctx.device, queue, ctx.encoder),
            self.source.node,
            material_meshes.flat_map(Mesh3D::materials).chain(
                masks
                    .mesh_draws
                    .iter()
                    .filter_map(|draw| draw.material.as_ref().map(|material| material.material())),
            ),
        )
    }
}
