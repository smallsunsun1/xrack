//! Cache raster meshes and replay material and vertex bindings.

use super::*;

pub(super) fn mark_material_batches(parts: &mut [GpuPart]) {
    for i in 1..parts.len() {
        let a = &parts[i - 1];
        let b = &parts[i];
        parts[i].joined = a.material_slot == b.material_slot
            && a.visible
            && b.visible
            && a.surface == b.surface
            && a.depth_coverage == b.depth_coverage
            && a.flat_lighting == b.flat_lighting
            && !a.surface.blend
            && !a.surface.transmission
            && a.surface.topology == MeshTopology::Triangles
            && a.material.program(false).is_none()
            && a.material.vertex.is_none()
            && a.vertices.end == b.vertices.start
            && !a.vertices.is_empty()
            && !b.vertices.is_empty()
            && a.vertices.len().is_multiple_of(3)
            && b.vertices.len().is_multiple_of(3);
    }
    // Bake the immutable direct draw into the first part of each run.
    // No forward scan is needed when many actors share a material.
    let mut end = None;
    for part in parts.iter_mut().rev() {
        if part.joined {
            end.get_or_insert(part.vertices.end);
        } else {
            part.direct_end = end.take();
        }
    }
}

pub(super) fn direct_material_run(parts: &[GpuPart], index: usize) -> Option<Range<u32>> {
    let part = &parts[index];
    if part.joined {
        return None;
    }
    Some(part.vertices.start..part.direct_end.unwrap_or(part.vertices.end))
}

fn flat_triangle_attributes(vertices: &[MeshVertex]) -> bool {
    !vertices.is_empty()
        && vertices.len().is_multiple_of(3)
        && vertices.chunks_exact(3).all(|triangle| {
            let first = &triangle[0];
            first.normal != [0.0; 3]
                && triangle[1..]
                    .iter()
                    .all(|vertex| vertex.normal == first.normal && vertex.color == first.color)
        })
}

fn material_surface(material: &MeshMaterial, binding: &MaterialBindings) -> Surface {
    let pbr = material.pbr.as_ref();
    let transmission = material.transmission_blur().is_some();
    Surface {
        unlit_primitive: false,
        wide_points: false,
        wide_lines: false,
        replace_instance_rgb: false,
        topology: MeshTopology::Triangles,
        blend: material.is_blended(),
        alpha_mask: material.alpha_mode.cutoff().is_some(),
        texture_maps: binding.texture_maps,
        imported_material: binding.imported_material,
        pbr_material: binding.pbr_material,
        blend_mode: material.blend_mode,
        depth_draw: material.depth_draw_mode,
        channel_remapping: material.channels.has_remapping(),
        reflection_map: binding.reflection_map.is_some(),
        height_mapped: binding.height_mapped,
        tinted_dielectric: binding.tinted_dielectric,
        iridescent: binding.iridescent,
        sheen: binding.sheen,
        scattering: binding.scattering,
        diffuse_transmission: binding.diffuse_transmission,
        separate_surface_maps: pbr.is_some_and(|pbr| pbr.separate_surface_maps.is_some()),
        vertex_colors: material.vertex_colors,
        all_white_colors: false,
        packed_vertices: false,
        vertex_masks: pbr.is_some() && material.vertex_masks.uses_vertex_masks(),
        custom_base_fresnel: pbr.is_some_and(|pbr| pbr.fresnel.is_custom()),
        custom_coat_fresnel: binding.coated
            && pbr
                .and_then(|pbr| pbr.clearcoat.as_ref())
                .is_some_and(|coat| coat.fresnel.is_custom()),
        transmission,
        volume: pbr.filter(|_| transmission).map_or(VolumeMode::Off, |pbr| {
            if pbr.volume().is_none() {
                VolumeMode::Off
            } else if pbr.refraction_channels().dispersive() {
                VolumeMode::Dispersion
            } else {
                VolumeMode::Volume
            }
        }),
        cull: material.cull_mode,
        vertex_tangents: false,
        binormals: BinormalSource::Derived,
        anisotropy: pbr
            .and_then(|pbr| pbr.anisotropy.as_deref())
            .is_some_and(|term| term.strength > 0.0),
        clearcoat: binding.coated,
    }
}

impl MeshTransfers {
    pub(super) fn upload(&mut self, mesh: &MeshBuffers) {
        self.vertex_bytes += mesh.vertices.size();
        self.vertex_bytes += mesh.packed_vertices.as_ref().map_or(0, wgpu::Buffer::size);
        if let Some(lines) = &mesh.line_vertices {
            self.vertex_bytes += lines.endpoints.size();
        }
        if let Some(tangents) = &mesh.tangents {
            self.vertex_bytes += tangents.size();
        }
        if let Some(binormals) = &mesh.binormals {
            self.vertex_bytes += binormals.size();
        }
        if let Some(weights) = &mesh.skin_weights {
            self.deformation_bytes += weights.size();
        }
        if let Some(morph) = &mesh.morph {
            self.deformation_bytes += morph.entries.size();
            if let Some(remap) = &morph.remap {
                self.deformation_bytes += remap.size();
            }
        }
        if let Some((index, _)) = &mesh.index {
            self.index_bytes += index.size();
            self.indexed += 1;
        }
    }
}

impl MeshBuffer {
    pub(super) fn bind_geometry(&self, pass: &mut RecordedRenderPass<'_>) {
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        if let Some((buffer, format)) = &self.index {
            pass.set_index_buffer(buffer.slice(..), *format);
        }
    }

    pub(super) fn draw_range(
        &self,
        pass: &mut RecordedRenderPass<'_>,
        elements: Range<u32>,
        instances: Range<u32>,
    ) {
        self.draw_elements(
            pass,
            self.index.as_ref().map(|(index, _)| index),
            elements,
            instances,
        );
    }

    pub(super) fn draw_elements(
        &self,
        pass: &mut RecordedRenderPass<'_>,
        index: Option<&wgpu::Buffer>,
        elements: Range<u32>,
        instances: Range<u32>,
    ) {
        if !elements.is_empty() && !instances.is_empty() {
            pass.observe_mesh(self.label, &self.vertices, index);
        }
        if index.is_some() {
            pass.draw_indexed(elements, 0, instances);
        } else {
            pass.draw(elements, instances);
        }
    }

    pub(super) fn bind(&self, pass: &mut RecordedRenderPass<'_>) {
        self.bind_geometry(pass);
        if let Some(tangents) = &self.tangents {
            pass.set_vertex_buffer(2, tangents.slice(..));
        }
        if let Some(binormals) = &self.binormals {
            pass.set_vertex_buffer(5, binormals.slice(..));
        }
        self.bind_skin(pass);
    }

    pub(super) fn bind_lightmap_uv(
        &self,
        device: &wgpu::Device,
        pass: &mut RecordedRenderPass<'_>,
        mesh: &Mesh3D,
    ) {
        let uv = self.lightmap_uv.get_or_init(|| {
            let compact = self.index.as_ref().and_then(|_| mesh.draw_indices());
            let rows = self
                .point_rows
                .as_deref()
                .or_else(|| compact.map(|data| data.rows.as_ref()));
            let bytes: Vec<_> = mesh_rows(mesh.lightmap_uvs(), rows)
                .flatten()
                .copied()
                .flat_map(f32::to_ne_bytes)
                .collect();
            buffer(
                device,
                "XRack lightmap UV chart",
                &bytes,
                wgpu::BufferUsages::VERTEX,
            )
        });
        pass.set_vertex_buffer(3, uv.slice(..));
    }

    pub(super) fn bind_deformation(
        &self,
        pass: &mut RecordedRenderPass<'_>,
        binding: Option<&DeformationBinding>,
        wide_lines: bool,
    ) {
        let group = match (binding, wide_lines) {
            (Some(binding), true) => binding.wide.as_ref(),
            (Some(binding), false) => Some(&binding.group),
            (None, true) => self.line_vertices.as_ref().map(|line| &line.rigid),
            (None, false) => None,
        };
        if let Some(group) = group {
            pass.set_bind_group(3, group, &[]);
        }
    }

    pub(super) fn bind_skin(&self, pass: &mut RecordedRenderPass<'_>) {
        if let Some(weights) = &self.skin_weights {
            pass.set_vertex_buffer(3, weights.slice(..));
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) fn prepare_draw_indices<'a>(meshes: impl Iterator<Item = &'a Mesh3D>) -> bool {
    let candidate = meshes
        .map(|mesh| (mesh, mesh.pending_index_vertices()))
        .filter(|(_, vertices)| *vertices >= 4096)
        .max_by_key(|(_, vertices)| *vertices);
    let Some((mesh, _)) = candidate else {
        return false;
    };
    let mesh = mesh.clone();
    // Drawing can still prepare the same OnceLock on demand.
    std::thread::Builder::new()
        .name("xrack-mesh-draw-indices".into())
        .spawn(move || {
            mesh.draw_indices();
        })
        .is_ok()
}

#[cfg(target_os = "macos")]
pub(crate) fn prepare_initial_scene_indices(node: &Node) -> bool {
    fn visible_model(node: &Node) -> Option<&Arc<xrack_runtime::scene3d::SceneModel>> {
        if !node.is_visible() {
            return None;
        }
        if node.kind == xrack_runtime::ItemKind::SceneView3D
            && !node.scene_texture_only()
            && let Some(xrack_runtime::PropertyRef::SceneObjects(model)) =
                node.properties.get("model")
        {
            return Some(model);
        }
        node.children.iter().find_map(visible_model)
    }

    visible_model(node).is_some_and(|model| {
        prepare_draw_indices(model.objects().iter().map(|object| &object.mesh))
    })
}

impl MeshCache {
    pub(super) fn begin_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        self.model_blends.begin_frame(self.frame);
        self.imported
            .retain(|_, entry| entry.source.strong_count() != 0);
        self.captured.retain(|_, entry| {
            self.frame.wrapping_sub(entry.frame) <= 4 && entry.source.strong_count() != 0
        });
        self.geometry
            .retain(|_, (data, _)| data.strong_count() != 0);
        self.replay_materials
            .retain(|entry| entry.source.strong_count() != 0);
    }

    pub(super) fn get(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        kind: &Mesh3D,
    ) -> &MeshBuffer {
        self.get_for_raster(device, queue, kind, RasterMode::Fill)
    }

    pub(super) fn replay_material(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        source: &Arc<CaptureMaterial>,
    ) -> Arc<GpuReplayMaterial> {
        let material = source.material();
        let mut captures = material
            .shader
            .iter()
            .flat_map(|shader| shader.capture_sources(xrack_runtime::material_shader::MAX_TEXTURES))
            .peekable();
        let capture_bound = captures.peek().is_some();
        let reflected_item = material
            .pbr
            .as_ref()
            .and_then(|pbr| pbr.specular_reflection.as_deref())
            .and_then(|reflection| reflection.item.as_deref())
            .map(|item| item.source());
        let items = item_textures::material_item_sources(material).chain(reflected_item);
        let versions: Vec<_> = captures
            .map(|read| {
                capture_view(&self.materials.captures, read).map_or((0, 0), |(capture, _)| {
                    (
                        capture.allocation,
                        capture
                            .projection
                            .as_ref()
                            .map_or(0, |projection| projection.revision),
                    )
                })
            })
            .chain(items.map(|name| {
                (
                    self.materials
                        .items
                        .get(name)
                        .map_or(0, |item| item.allocation),
                    0,
                )
            }))
            .collect();
        let index = self.replay_materials.iter().position(|entry| {
            entry.source.as_ptr() == Arc::as_ptr(source) && entry.versions == versions
        });
        let entry = index
            .and_then(|index| self.replay_materials.remove(index))
            .unwrap_or_else(|| {
                self.capture_binding_builds += u64::from(capture_bound);
                let binding = self.materials.bind(device, queue, Some(material), None);
                let surface = Surface {
                    replace_instance_rgb: true,
                    ..material_surface(material, &binding)
                };
                CachedReplayMaterial {
                    source: Arc::downgrade(source),
                    versions,
                    gpu: Arc::new(GpuReplayMaterial {
                        binding,
                        surface,
                        depth_coverage: material.depth_coverage(),
                    }),
                }
            });
        let gpu = entry.gpu.clone();
        self.replay_materials.truncate(15);
        self.replay_materials.push_front(entry);
        gpu
    }

    pub(super) fn get_for_raster(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        kind: &Mesh3D,
        raster: RasterMode,
    ) -> &MeshBuffer {
        let expand_triangles = raster == RasterMode::ShaderLine;
        match kind {
            Mesh3D::Box => &self.box_mesh,
            Mesh3D::Sphere => {
                let sphere = builtin_sphere(
                    &mut self.sphere_mesh,
                    &mut self.transfers,
                    device,
                    &self.builtin_material,
                );
                if expand_triangles && sphere.index.is_some() {
                    self.wire_sphere.get_or_insert_with(|| {
                        let mesh = mesh_buffer(device, kind, true, None, false);
                        self.transfers.upload(&mesh);
                        self.transfers.wireframe_meshes += 1;
                        MeshBuffer {
                            geometry: Arc::new(mesh),
                            parts: sphere.parts.clone(),
                            orthographic_indices: Default::default(),
                            palette: Default::default(),
                        }
                    })
                } else {
                    sphere
                }
            }
            Mesh3D::Imported(data) => {
                let expanded = kind.model_blend().is_some()
                    || expand_triangles && kind.draw_indices().is_some();
                let posed_geometry = self.model_blends.get(kind).cloned();
                let box_mesh = &self.box_mesh;
                let sphere_mesh = &mut self.sphere_mesh;
                let builtin_material = &self.builtin_material;
                let materials = &mut self.materials;
                let capture_bound = !data.capture_sources().is_empty();
                let texture_bound = capture_bound || data.uses_item_textures();
                let identity = (Arc::as_ptr(data) as usize, expanded);
                let frame = self.frame;
                let builds = &mut self.capture_binding_builds;
                let uploads = &mut self.uploads;
                let transfers = &mut self.transfers;
                let geometry_cache = &mut self.geometry;
                let key = texture_bound.then(|| {
                    let positions = data.uses_capture_positions();
                    let bindings = data
                        .capture_sources()
                        .iter()
                        .map(|read| {
                            capture_view(&materials.captures, read).map_or(
                                (0, 0),
                                |(capture, _)| {
                                    let revision = if positions {
                                        capture
                                            .projection
                                            .as_ref()
                                            .map_or(0, |projection| projection.revision)
                                    } else {
                                        0
                                    };
                                    (capture.allocation, revision)
                                },
                            )
                        })
                        .chain(data.item_sources().iter().map(|name| {
                            let allocation = materials
                                .items
                                .get(name)
                                .map_or(0, |image| image.allocation);
                            (allocation, 0)
                        }))
                        .collect();
                    (identity, bindings)
                });
                let create = || {
                    *builds += u64::from(capture_bound);
                    let source = data.vertex_streams();
                    let point_ranges = data.wide_points();
                    let line_ranges = data.wide_lines();
                    let key = (
                        Arc::as_ptr(source) as usize,
                        expanded,
                        point_ranges.cloned(),
                        line_ranges.cloned(),
                    );
                    let posed_primitive = data.model_blend_primitive();
                    let instance_primitive = (!expanded)
                        .then(|| data.instance_blend_primitive())
                        .flatten();
                    let sphere = (matches!(posed_primitive, Some(Mesh3D::Sphere))
                        || matches!(instance_primitive, Some(Mesh3D::Sphere)))
                    .then(|| builtin_sphere(sphere_mesh, transfers, device, builtin_material));
                    let builtin = match instance_primitive {
                        Some(Mesh3D::Box) => Some(box_mesh.geometry.clone()),
                        Some(Mesh3D::Sphere) => sphere.as_ref().map(|mesh| mesh.geometry.clone()),
                        _ => None,
                    };
                    let geometry = posed_geometry.clone().or(builtin).unwrap_or_else(|| {
                        geometry_cache
                            .entry(key)
                            .or_insert_with(|| {
                                *uploads = uploads.saturating_add(1);
                                let quads = (point_ranges.is_some() || line_ranges.is_some())
                                    .then_some(primitive_raster::QuadRanges {
                                        points: point_ranges.map_or(&[], |ranges| ranges.as_ref()),
                                        lines: line_ranges.map_or(&[], |ranges| ranges.as_ref()),
                                        line_layout: &self.line_layout,
                                    });
                                let mesh = mesh_buffer(
                                    device,
                                    kind,
                                    expanded,
                                    quads,
                                    self.storage_geometry,
                                );
                                transfers.upload(&mesh);
                                transfers.wireframe_meshes += u64::from(expanded);
                                (Arc::downgrade(source), Arc::new(mesh))
                            })
                            .1
                            .clone()
                    });
                    let posed_builtin = match posed_primitive {
                        Some(Mesh3D::Box) => Some(&box_mesh.parts),
                        Some(Mesh3D::Sphere) => sphere.as_ref().map(|mesh| &mesh.parts),
                        _ => None,
                    };
                    if let Some(parts) = posed_builtin {
                        return ImportedMesh {
                            source: Arc::downgrade(data),
                            buffer: MeshBuffer {
                                geometry,
                                parts: parts.clone(),
                                orthographic_indices: Default::default(),
                                palette: Default::default(),
                            },
                            frame,
                        };
                    }
                    let mut bindings = HashMap::new();
                    let mut parts: Vec<_> = kind
                        .parts()
                        .iter()
                        .map(|part| {
                            let material = &kind.materials()[part.material];
                            let volume_inverse = material.volume_inverse(part.volume_inverse);
                            let key = (
                                part.material,
                                volume_inverse.map(|rows| rows.map(|row| row.map(f32::to_bits))),
                            );
                            let next = bindings.len();
                            let (material, surface, slot) =
                                bindings.entry(key).or_insert_with(|| {
                                    let binding = materials.bind(
                                        device,
                                        queue,
                                        Some(material),
                                        volume_inverse,
                                    );
                                    let pbr = material.pbr.as_ref();
                                    let mut surface = material_surface(material, &binding);
                                    surface.vertex_tangents = kind
                                        .uses_vertex_tangents(part.material)
                                        && (surface.anisotropy
                                            || !kind.binormals().is_empty()
                                            || kind
                                                .morph_geometry()
                                                .is_some_and(|geometry| geometry.has_binormals())
                                            || pbr
                                                .and_then(|pbr| pbr.tangent_normal_map())
                                                .is_some());
                                    (binding, surface, next)
                                });
                            let unlit_primitive = part.lighting == MeshLighting::BaseAndEmission;
                            let points = geometry
                                .point_ranges
                                .binary_search_by_key(&part.vertices.start, |(start, _)| *start)
                                .ok()
                                .map(|index| geometry.point_ranges[index].1.clone());
                            let lines = geometry
                                .line_ranges
                                .binary_search_by_key(&part.vertices.start, |(start, _)| *start)
                                .ok()
                                .map(|index| geometry.line_ranges[index].1.clone());
                            let wide_points = points.is_some();
                            let wide_lines = lines.is_some();
                            GpuPart {
                                material_slot: *slot,
                                joined: false,
                                direct_end: None,
                                vertices: points.or(lines).unwrap_or(
                                    part.vertices.start as u32..part.vertices.end as u32,
                                ),
                                material: material.clone(),
                                surface: Surface {
                                    topology: part.topology,
                                    wide_points,
                                    wide_lines,
                                    unlit_primitive,
                                    vertex_tangents: surface.vertex_tangents
                                        && part.lighting == MeshLighting::Material,
                                    transmission: surface.transmission && !unlit_primitive,
                                    volume: if unlit_primitive {
                                        VolumeMode::Off
                                    } else {
                                        surface.volume
                                    },
                                    ..*surface
                                },
                                visible: kind.materials()[part.material].is_visible(),
                                flat_lighting: part.topology == MeshTopology::Triangles
                                    && part.vertices.len() <= 384
                                    && kind.influences().is_none()
                                    && kind.morph_geometry().is_none()
                                    && kind.model_blend().is_none()
                                    && kind
                                        .vertices()
                                        .get(part.vertices.clone())
                                        .is_some_and(flat_triangle_attributes),
                                depth_coverage: kind.materials()[part.material].depth_coverage(),
                            }
                        })
                        .collect();
                    mark_material_batches(&mut parts);
                    ImportedMesh {
                        source: Arc::downgrade(data),
                        buffer: MeshBuffer {
                            geometry,
                            parts,
                            orthographic_indices: Default::default(),
                            palette: Default::default(),
                        },
                        frame,
                    }
                };
                let entry = if let Some(key) = key {
                    self.captured.entry(key).or_insert_with(create)
                } else {
                    self.imported.entry(identity).or_insert_with(create)
                };
                entry.frame = frame;
                if let Some(geometry) = posed_geometry {
                    entry.buffer.geometry = geometry;
                }
                &entry.buffer
            }
        }
    }
}
