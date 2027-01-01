//! Prepare device resources, builtin meshes, and recorded mesh uploads.

use super::*;

impl SceneUploads {
    pub(super) fn supports_replay(device: &wgpu::Device) -> bool {
        if Self::supported(device) {
            return true;
        }
        if cfg!(any(
            target_family = "wasm",
            target_os = "ios",
            target_os = "android"
        )) {
            return false;
        }
        let info = device.adapter_info();
        matches!(info.backend, wgpu::Backend::Vulkan | wgpu::Backend::Dx12)
            && matches!(
                info.device_type,
                wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu
            )
            && std::env::var_os("XRACK_STAGED_BUNDLES").is_none_or(|v| v != "0")
    }

    pub(super) fn supported(device: &wgpu::Device) -> bool {
        device
            .features()
            .contains(wgpu::Features::MAPPABLE_PRIMARY_BUFFERS)
    }

    pub(super) fn copy(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Buffer,
        offset: u64,
        bytes: &[u8],
        size: wgpu::BufferSize,
    ) {
        if self.write_shared(device, target, offset..offset + size.get(), |destination| {
            destination.copy_from_slice(bytes);
        }) {
            return;
        }
        let belt = self
            .staging
            .get_or_insert_with(|| wgpu::util::StagingBelt::new(device.clone(), 8192));
        belt.write_buffer(encoder, target, offset, size)
            .copy_from_slice(bytes);
    }

    pub(super) fn write_shared(
        &mut self,
        device: &wgpu::Device,
        target: &wgpu::Buffer,
        range: Range<u64>,
        write: impl FnOnce(&mut wgpu::BufferViewMut),
    ) -> bool {
        use std::sync::atomic::{AtomicBool, Ordering};
        if self.mapping_busy
            || !target.usage().contains(wgpu::BufferUsages::MAP_WRITE)
            || !range.start.is_multiple_of(wgpu::MAP_ALIGNMENT)
        {
            return false;
        }
        let slice = target.slice(range);
        let mapped = Arc::new(AtomicBool::new(false));
        let notification = mapped.clone();
        slice.map_async(wgpu::MapMode::Write, move |result| {
            notification.store(result.is_ok(), Ordering::Release);
        });
        if !mapped.load(Ordering::Acquire) {
            let _ = device.poll(wgpu::PollType::Poll);
        }
        let completed = if mapped.load(Ordering::Acquire) {
            slice.get_mapped_range_mut().is_ok_and(|mut destination| {
                write(&mut destination);
                self.direct_writes += 1;
                true
            })
        } else {
            false
        };
        self.mapping_busy = !completed;
        // Cancel a pending map before recording an ordered GPU copy.
        target.unmap();
        completed
    }

    pub(super) fn finish(&mut self, encoder: &wgpu::CommandEncoder) {
        self.mapping_busy = false;
        if let Some(belt) = &mut self.staging {
            belt.finish_and_recall_on_submit(encoder);
        }
    }
}

impl<const LIMIT: usize> UniformUploads<LIMIT> {
    pub(super) fn upload(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        uploads: &mut SceneUploads,
        label: &str,
        bytes: &[u8],
    ) -> (wgpu::Buffer, bool) {
        let size = wgpu::BufferSize::new(bytes.len() as u64);
        let Some(size) = size.filter(|_| self.next < LIMIT && uploads.replay) else {
            return (
                buffer(
                    device,
                    label,
                    bytes,
                    wgpu::BufferUsages::UNIFORM
                        | wgpu::BufferUsages::COPY_DST
                        | wgpu::BufferUsages::COPY_SRC,
                ),
                true,
            );
        };

        let create = || UniformUpload {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size.get(),
                usage: wgpu::BufferUsages::UNIFORM
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            contents: Vec::with_capacity(bytes.len()),
        };
        if self.next == self.buffers.len() {
            self.buffers.push(create());
        }
        let slot = &mut self.buffers[self.next];
        if slot.buffer.size() != size.get() {
            *slot = create();
        }
        self.next += 1;

        // Keep unchanged constants resident. Copy changes before the passes that use them.
        let changed = slot.contents != bytes;
        if changed {
            uploads.copy(device, encoder, &slot.buffer, 0, bytes, size);
            slot.contents.clear();
            slot.contents.extend_from_slice(bytes);
        }
        (slot.buffer.clone(), changed)
    }
}

impl MeshBundlePass<'_> {
    pub(super) fn draw<K: PartialEq>(
        &self,
        pass: &mut RecordedRenderPass<'_>,
        cache: &mut VecDeque<MeshBundle<K>>,
        limit: usize,
        key: Option<K>,
        stats: &mut SceneDrawStats,
        paint: impl FnOnce(&mut RecordedRenderPass<'_>, &mut SceneDrawStats, Option<&K>),
    ) -> bool {
        if pass.records_commands() {
            paint(pass, stats, key.as_ref());
            return false;
        }
        let Some(key) = key else {
            paint(pass, stats, None);
            return false;
        };
        let matched = cache
            .iter()
            .position(|bundle| bundle.key == key)
            .and_then(|index| cache.remove(index));
        let already_seen = matched.is_some();
        if let Some(mut bundle) = matched
            && let Some(recorded) = &bundle.recorded
        {
            bundle.frame = self.frame;
            let Some(commands) = recorded.commands.get() else {
                // The previous job may still be warming this signature.
                // Draw immediately using current bindings, without blocking.
                paint(pass, stats, Some(&key));
                bundle.frame = self.frame;
                cache.push_front(bundle);
                return false;
            };
            pass.execute_bundle(commands);
            pass.set_bind_group(0, self.bindings.0, &[]);
            pass.set_bind_group(2, self.bindings.1, &[]);
            stats.color_draws += recorded.draws;
            stats.gpu_indirect_draws += recorded.indirect;
            stats.gpu_material_ranges_saved += recorded.merged;
            stats.gpu_triangle_batches += recorded.triangle_batches;
            stats.color_instances += recorded.instances;
            stats.color_vertices += recorded.vertices;
            cache.push_front(bundle);
            return true;
        }
        let before = *stats;
        // Record a reusable bundle once the draw signature has repeated.
        if already_seen {
            pass.begin_bundle(self.bindings.0, self.bindings.1);
        }
        paint(pass, stats, Some(&key));
        let recorded = pass
            .finish_bundle(
                self.device,
                self.output.format(),
                self.output.depth_format(),
                self.output.samples(),
                self.builds,
            )
            .map(|commands| RecordedMeshBundle {
                commands,
                draws: stats.color_draws - before.color_draws,
                indirect: stats.gpu_indirect_draws - before.gpu_indirect_draws,
                merged: stats.gpu_material_ranges_saved - before.gpu_material_ranges_saved,
                triangle_batches: stats.gpu_triangle_batches - before.gpu_triangle_batches,
                instances: stats.color_instances - before.color_instances,
                vertices: stats.color_vertices - before.color_vertices,
            });
        cache.truncate(limit - 1);
        cache.push_front(MeshBundle {
            key,
            frame: self.frame,
            recorded,
        });
        false
    }
}

fn builtin_mesh(device: &wgpu::Device, mesh: &Mesh3D, material: MaterialBindings) -> MeshBuffer {
    MeshBuffer {
        geometry: Arc::new(mesh_buffer(device, mesh, false, None, false)),
        orthographic_indices: Default::default(),
        palette: Default::default(),
        parts: vec![GpuPart {
            material_slot: 0,
            joined: false,
            direct_end: None,
            vertices: 0..mesh.vertices().len() as u32,
            material,
            visible: true,
            flat_lighting: false,
            depth_coverage: Some(MeshDepthCoverage::Opaque),
            surface: Surface {
                unlit_primitive: false,
                wide_points: false,
                wide_lines: false,
                replace_instance_rgb: false,
                topology: MeshTopology::Triangles,
                blend: false,
                alpha_mask: false,
                texture_maps: false,
                imported_material: false,
                pbr_material: false,
                blend_mode: Default::default(),
                depth_draw: Default::default(),
                channel_remapping: false,
                separate_surface_maps: false,
                reflection_map: false,
                height_mapped: false,
                tinted_dielectric: false,
                iridescent: false,
                sheen: false,
                scattering: false,
                diffuse_transmission: false,
                vertex_colors: true,
                all_white_colors: false,
                packed_vertices: false,
                vertex_masks: false,
                custom_base_fresnel: false,
                custom_coat_fresnel: false,
                transmission: false,
                volume: VolumeMode::Off,
                cull: MeshCullMode::None,
                vertex_tangents: false,
                binormals: BinormalSource::Derived,
                anisotropy: false,
                clearcoat: false,
            },
        }],
    }
}

pub(super) fn builtin_sphere<'a>(
    slot: &'a mut Option<MeshBuffer>,
    transfers: &mut MeshTransfers,
    device: &wgpu::Device,
    material: &MaterialBindings,
) -> &'a MeshBuffer {
    slot.get_or_insert_with(|| {
        let mesh = builtin_mesh(device, &Mesh3D::Sphere, material.clone());
        transfers.upload(&mesh);
        mesh
    })
}

impl SceneGpu {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        item_textures: &Arc<ItemTextureViews>,
        textures: (material::SharedImages, SharedProjectionBuffers, bool),
        (compute_instances, storage_geometry): (bool, bool),
    ) -> Box<Self> {
        let pipelines = Pipelines::new(device);
        let environment = EnvironmentGpu::new(
            device,
            pipelines.environment.clone(),
            textures.0.clone(),
            textures.2,
        );
        let mut materials = Materials::new(
            device,
            queue,
            pipelines.materials.clone(),
            pipelines.shader_materials.clone(),
            textures,
        );
        materials.items.clone_from(item_textures);
        let default = materials.bind(device, queue, None, None);
        let box_mesh = builtin_mesh(device, &Mesh3D::Box, default.clone());
        let mut transfers = MeshTransfers::default();
        transfers.upload(&box_mesh);
        let line_layout = pipelines.deformations.wide(Deformation::Rigid).clone();
        Box::new(Self {
            depth_pyramid: None,
            depth_visibility: Default::default(),
            opaque_bundles: VecDeque::new(),
            transparent_bundles: VecDeque::new(),
            default_bindings: VecDeque::new(),
            uploads: SceneUploads {
                replay: SceneUploads::supports_replay(device),
                ..Default::default()
            },
            camera_uploads: Default::default(),
            shadow_uploads: Default::default(),
            shadows: Shadows::new(
                device,
                pipelines.materials[0].clone(),
                pipelines.deformations.clone(),
            ),
            background: attachment_view(
                device,
                [1, 1],
                COLOR_FORMAT,
                1,
                wgpu::TextureUsages::TEXTURE_BINDING,
                "XRack 3D fallback transmission background",
            ),
            background_depth: buffer(
                device,
                "XRack 3D no opaque depth snapshot",
                &1.0f32.to_ne_bytes(),
                wgpu::BufferUsages::STORAGE,
            ),
            background_sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("XRack 3D transmission sampler"),
                min_filter: wgpu::FilterMode::Linear,
                mag_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            }),
            environment,
            screen_sky: screen_sky::ScreenSky::default(),
            instances: instances::InstanceBuffers::new(device, compute_instances),
            triangles: Default::default(),
            planner: render_world::Planner::new(device),
            deformations: DeformationBuffers::new(pipelines.deformations.clone()),
            occlusion: AmbientOcclusion::new(device, queue),
            material_depth: HashMap::new(),
            pipelines,
            lights: LightBuffers::default(),
            lightmaps: LightmapTextures::default(),
            meshes: MeshCache {
                storage_geometry,
                line_layout,
                model_blends: Default::default(),
                box_mesh,
                sphere_mesh: None,
                builtin_material: default,
                wire_sphere: None,
                transfers,
                materials,
                imported: HashMap::new(),
                captured: HashMap::new(),
                frame: 0,
                capture_binding_builds: 0,
                replay_materials: VecDeque::new(),
                geometry: HashMap::new(),
                uploads: 0,
            },
        })
    }
}
