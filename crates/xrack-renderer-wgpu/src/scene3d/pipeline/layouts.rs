//! Build material and view layouts and prepare compact pipeline variants.

use super::*;

pub(in crate::scene3d) fn material_layout(
    device: &wgpu::Device,
    coated: bool,
    shader_slots: usize,
    positions: bool,
    kinds: ShaderTextureKinds,
) -> wgpu::BindGroupLayout {
    let uniform = |binding, visibility| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let mut bindings = vec![uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT)];
    bindings.extend(
        SCALAR_MAP_BINDINGS.map(|binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }),
    );
    for index in 0..MATERIAL_TEXTURES + u32::from(coated) * CLEARCOAT_TEXTURES {
        bindings.extend([
            wgpu::BindGroupLayoutEntry {
                binding: 1 + 2 * index,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2 + 2 * index,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ]);
    }
    if coated {
        bindings.push(uniform(
            CLEARCOAT_SETTINGS_BINDING,
            wgpu::ShaderStages::FRAGMENT,
        ));
    }
    for index in 0..shader_slots {
        let nonplanar = kinds.nonplanar() & (1 << index) != 0;
        bindings.push(wgpu::BindGroupLayoutEntry {
            binding: FIRST_SHADER_TEXTURE_BINDING + index as u32,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float {
                    filterable: nonplanar,
                },
                view_dimension: shader_view_dimension(kinds, index),
                multisampled: false,
            },
            count: None,
        });
    }
    if positions {
        bindings.push(uniform(
            SHADER_CAPTURE_BINDING,
            wgpu::ShaderStages::FRAGMENT,
        ));
    }
    if kinds.nonplanar() != 0 {
        bindings.push(wgpu::BindGroupLayoutEntry {
            binding: SHADER_SPATIAL_SAMPLER_BINDING,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        });
    }
    device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(if coated {
            "XRack 3D clearcoat layout"
        } else {
            "XRack 3D materials layout"
        }),
        entries: &bindings,
    })
}

fn global_layout(
    device: &wgpu::Device,
    augment_slots: usize,
    linked: Option<LinkedSamples>,
) -> wgpu::BindGroupLayout {
    let uniform = |binding, visibility| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let mut entries = vec![
        uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
        uniform(1, wgpu::ShaderStages::VERTEX_FRAGMENT),
        uniform(2, wgpu::ShaderStages::FRAGMENT),
        wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 4,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 5,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 6,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 7,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 8,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: PACKED_SHADOW_BINDING,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
    ];

    if augment_slots != 0 {
        entries.extend((0..augment_slots).map(|slot| wgpu::BindGroupLayoutEntry {
            binding: AUGMENT_TEXTURE_BINDING + slot as u32,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }));
        entries.push(uniform(
            AUGMENT_CAPTURE_BINDING,
            wgpu::ShaderStages::FRAGMENT,
        ));
    }
    if let Some(samples) = linked {
        entries.extend(linked_transparency::capture_layout_entries(samples));
    }
    device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("XRack 3D globals layout"),
        entries: &entries,
    })
}

pub(super) fn globals_layout<'a>(
    base: &'a wgpu::BindGroupLayout,
    augment: &'a [Option<wgpu::BindGroupLayout>],
    linked: Option<&'a wgpu::BindGroupLayout>,
    slots: usize,
    use_linked: bool,
) -> &'a wgpu::BindGroupLayout {
    if use_linked {
        linked.unwrap_or(base)
    } else {
        slots
            .checked_sub(1)
            .and_then(|index| augment.get(index)?.as_ref())
            .unwrap_or(base)
    }
}

impl Pipelines {
    pub(in crate::scene3d) fn new(device: &wgpu::Device) -> Self {
        let uniform = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let globals = global_layout(device, 0, None);
        let texture_palette = texture_tables(device).then(|| {
            device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("XRack base texture descriptors"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: std::num::NonZeroU32::new(crate::scene3d::texture_slots(
                            &device.limits(),
                        )),
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: std::num::NonZeroU32::new(crate::scene3d::texture_slots(
                            &device.limits(),
                        )),
                    },
                ],
            })
        });
        let palette_material = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("XRack indexed material palette layout"),
            entries: &[uniform(1, wgpu::ShaderStages::VERTEX_FRAGMENT)],
        });
        let compact_material = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("XRack untextured 3D material layout"),
            entries: &[uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT)],
        });
        let materials = [false, true]
            .map(|coated| material_layout(device, coated, 0, false, ShaderTextureKinds::PLANAR));
        let shader_materials = [false, true].map(|coated| {
            let slots = shader_texture_slots(device, coated);
            [false, true].map(|positions| {
                (slots > 0).then(|| {
                    material_layout(device, coated, slots, positions, ShaderTextureKinds::PLANAR)
                })
            })
        });
        let environment_layout = |dimension| {
            device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("XRack environment layout"),
                entries: &[
                    uniform(0, wgpu::ShaderStages::FRAGMENT),
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: dimension,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            })
        };
        let environment = environment_layout(wgpu::TextureViewDimension::Cube);
        let panorama = environment_layout(wgpu::TextureViewDimension::D2);
        let deformations = DeformationLayouts::new(device);
        Self {
            #[cfg(xrg_live)]
            receiver_trials: Default::default(),
            specialize_materials: std::env::var_os("XRACK_GENERIC_SCENE_SHADERS")
                .is_none_or(|value| value != "1"),
            globals,
            compact_material,
            palette_material,
            texture_palette,
            materials,
            shader_materials,
            environment,
            panorama,
            deformations,
            layouts: Default::default(),
            receivers: Default::default(),
            shader: Default::default(),
            compact_shader: Default::default(),
            compact_layouts: Default::default(),
            compact_variants: HashMap::new(),
            #[cfg(target_os = "macos")]
            compact_preparation_attempted: false,
            #[cfg(target_os = "macos")]
            compact_shader_worker: None,
            wire_shader: None,
            line_shaders: HashMap::new(),
            linked_shaders: Default::default(),
            binormal_shaders: Default::default(),
            panorama_shaders: Default::default(),
            variants: [const { [const { None }; 64] }; 24],
            weighted: [const { [const { None }; 32] }; 24],
            skybox: [const { None }; 64 * FogMode::COUNT],
            skybox_formats: HashMap::new(),
            specialized: HashMap::new(),
            custom: CustomMaterials::default(),
            capture_augment: None,
            capture_augment_color: false,
            capture_augment_slots: 0,
            capture_shader_constants: CaptureShaderConstants::default(),
            augment_globals: Default::default(),
            linked_globals: Default::default(),
        }
    }

    #[cfg(target_os = "macos")]
    pub(in crate::scene3d) fn prepare_compact_shader(
        &mut self,
        device: &wgpu::Device,
        eligible: impl FnOnce() -> bool,
    ) {
        if self.specialize_materials
            && self.compact_shader.get().is_none()
            && self.compact_shader_worker.is_none()
            && device
                .features()
                .contains(wgpu::Features::MAPPABLE_PRIMARY_BUFFERS)
            && eligible()
        {
            let device = device.clone();
            self.compact_shader_worker = std::thread::Builder::new()
                .name("xrack-compact-mesh-shader".into())
                .spawn(move || compact_mesh_shader(&device))
                .ok();
        }
    }

    pub(in crate::scene3d) fn prepare_augment_layout(
        &mut self,
        device: &wgpu::Device,
        slots: usize,
    ) {
        if let Some(index) = slots.checked_sub(1)
            && let Some(layout) = self.augment_globals.get_mut(index)
        {
            layout.get_or_insert_with(|| global_layout(device, slots, None));
        }
    }

    pub(in crate::scene3d) fn prepare_linked_layout(
        &mut self,
        device: &wgpu::Device,
        multisampling: bool,
    ) {
        let samples = LinkedSamples::from_multisampling(multisampling);
        self.linked_globals[samples.slot()]
            .get_or_insert_with(|| global_layout(device, 0, Some(samples)));
    }

    pub(in crate::scene3d) fn globals_layout(
        &self,
        augment_slots: usize,
        linked: bool,
        multisampling: bool,
    ) -> &wgpu::BindGroupLayout {
        globals_layout(
            &self.globals,
            &self.augment_globals,
            self.linked_globals[usize::from(multisampling)].as_ref(),
            augment_slots,
            linked,
        )
    }

    pub(super) fn prepared_compact_shader(&mut self, device: &wgpu::Device) -> &wgpu::ShaderModule {
        #[cfg(target_os = "macos")]
        let worker = &mut self.compact_shader_worker;
        self.compact_shader.get_or_init(|| {
            #[cfg(target_os = "macos")]
            if let Some(shader) = worker.take().and_then(|worker| worker.join().ok()) {
                return shader;
            }
            compact_mesh_shader(device)
        })
    }

    pub(super) fn compact_layout(
        &self,
        device: &wgpu::Device,
        key: CompactPipelineKey,
    ) -> &wgpu::PipelineLayout {
        let slot = usize::from(key.deformation.morph()) + 2 * usize::from(key.wide_lines);
        self.compact_layouts[if key.textured {
            5
        } else if key.palette {
            4
        } else {
            slot
        }]
        .get_or_init(|| {
            let extra = if key.textured {
                self.texture_palette.as_ref()
            } else {
                self.deformations
                    .get_for_line(key.deformation, key.wide_lines)
            };
            let groups = [
                Some(&self.globals),
                Some(if key.palette {
                    &self.palette_material
                } else {
                    &self.compact_material
                }),
                Some(&self.environment),
                extra,
            ];
            device.cached_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("XRack untextured mesh pipeline layout"),
                bind_group_layouts: &groups[..if extra.is_some() { 4 } else { 3 }],
                immediate_size: 0,
            })
        })
    }

    #[cfg(target_os = "macos")]
    pub(in crate::scene3d) fn can_prepare_compact_pipelines(&self) -> bool {
        !self.compact_preparation_attempted
            && self.specialize_materials
            && self.compact_variants.is_empty()
    }

    #[cfg(target_os = "macos")]
    pub(in crate::scene3d) fn prepare_compact_pipelines(
        &mut self,
        device: &wgpu::Device,
        visit: impl FnOnce(&mut dyn FnMut(CompactPipelineKey)),
    ) {
        self.compact_preparation_attempted = true;
        let completed = std::thread::scope(|scope| {
            let mut workers = Vec::new();
            let mut completed = Vec::new();
            let mut submit = |key: CompactPipelineKey| {
                let shader = self.prepared_compact_shader(device).clone();
                let layout = self.compact_layout(device, key).clone();
                match std::thread::Builder::new()
                    .name("xrack-mesh-pipeline".into())
                    .spawn_scoped(scope, move || key.create(device, &shader, &layout))
                {
                    Ok(worker) => workers.push((key, worker)),
                    Err(_) => {
                        let shader = self.prepared_compact_shader(device).clone();
                        let layout = self.compact_layout(device, key);
                        completed.push((key, key.create(device, &shader, layout)));
                    }
                }
            };
            let mut requested = Vec::new();
            visit(&mut |key| {
                if requested.len() == MAX_INITIAL_PIPELINES || requested.contains(&key) {
                    return;
                }
                requested.push(key);
                // A lone variant compiles on first use. With several variants,
                // start compiling as the viewport visits the remaining meshes.
                if requested.len() == 1 {
                    return;
                }
                if requested.len() == 2 {
                    submit(requested[0]);
                }
                submit(key);
            });
            for (key, worker) in workers {
                let pipeline = match worker.join() {
                    Ok(pipeline) => pipeline,
                    Err(error) => std::panic::resume_unwind(error),
                };
                completed.push((key, pipeline));
            }
            completed
        });
        self.compact_variants.extend(completed);
    }

    pub(in crate::scene3d) fn palette_pipeline(
        &mut self,
        device: &wgpu::Device,
        key: CompactPipelineKey,
    ) -> Option<&wgpu::RenderPipeline> {
        if !self.specialize_materials || !key.palette {
            return None;
        }
        if !self.compact_variants.contains_key(&key) {
            let shader = self.prepared_compact_shader(device).clone();
            let pipeline = key.create(device, &shader, self.compact_layout(device, key));
            self.compact_variants.insert(key, pipeline);
        }
        self.compact_variants.get(&key)
    }
}
