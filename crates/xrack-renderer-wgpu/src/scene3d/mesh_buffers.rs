//! Encode scene vertex, index, section, and instance data into GPU buffers.

use super::*;

pub(super) fn append_section_planes(
    bytes: &mut Vec<u8>,
    sections: &xrack_runtime::scene3d::SectionPlanes,
    transform: impl Fn([f32; 4]) -> [f32; 4],
) {
    append_floats(bytes, sections.padded().iter().copied().flat_map(transform));
    let count = sections.active().len() as u32;
    bytes.extend([count, 0, 0, 0].into_iter().flat_map(u32::to_ne_bytes));
    bytes.extend(
        sections
            .packed_ranges()
            .into_iter()
            .chain([0, 0])
            .flat_map(u32::to_ne_bytes),
    );
}

pub(super) fn append_floats(bytes: &mut Vec<u8>, values: impl IntoIterator<Item = f32>) {
    for value in values {
        bytes.extend_from_slice(&value.to_ne_bytes());
    }
}

pub(super) fn buffer(
    device: &wgpu::Device,
    label: &str,
    contents: &[u8],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents,
        usage,
    })
}

pub(super) fn mesh_rows<'a, T>(
    rows: &'a [T],
    source_rows: Option<&'a [u32]>,
) -> impl ExactSizeIterator<Item = &'a T> + Clone {
    let len = source_rows.map_or(rows.len(), <[u32]>::len);
    (0..len).map(move |index| {
        let source = source_rows.map_or(index, |source| source[index] as usize);
        &rows[source]
    })
}

fn mesh_row_buffer<const STRIDE: usize>(
    device: &wgpu::Device,
    label: &str,
    usage: wgpu::BufferUsages,
    rows: impl ExactSizeIterator<Item = [u8; STRIDE]> + Clone,
    shared_memory: bool,
) -> wgpu::Buffer {
    let size = (rows.len() * STRIDE) as u64;
    if shared_memory && size != 0 {
        let target = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: size.next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT),
            usage,
            mapped_at_creation: true,
        });
        let mapped = target.get_mapped_range_mut(..).is_ok_and(|mut upload| {
            let (destination, _) = upload.slice(..size as usize).into_chunks::<STRIDE>();
            destination.write_iter(rows.clone());
            true
        });
        target.unmap();
        if mapped {
            return target;
        }
    }
    let bytes: Vec<_> = rows.collect();
    buffer(device, label, bytes.as_flattened(), usage)
}

fn mesh_vertex_bytes(vertex: &MeshVertex) -> [u8; MeshVertex::STRIDE] {
    let [x, y, z] = vertex.position;
    let [nx, ny, nz] = vertex.normal;
    let [u, v] = vertex.uv;
    let [r, g, b, a] = vertex.color;
    let [u1, v1] = vertex.uv1;
    let fields = [x, y, z, nx, ny, nz, u, v, r, g, b, a, u1, v1].map(f32::to_ne_bytes);
    let mut bytes = [0; MeshVertex::STRIDE];
    bytes.copy_from_slice(fields.as_flattened());
    bytes
}

fn compact_mesh_vertex_bytes(vertex: &MeshVertex) -> [u8; size_of::<[f32; 6]>()] {
    let [x, y, z] = vertex.position;
    let [nx, ny, nz] = vertex.normal;
    let fields = [x, y, z, nx, ny, nz].map(f32::to_ne_bytes);
    let mut bytes = [0; size_of::<[f32; 6]>()];
    bytes.copy_from_slice(fields.as_flattened());
    bytes
}

pub(super) fn mesh_buffer(
    device: &wgpu::Device,
    mesh: &Mesh3D,
    expanded: bool,
    quad_ranges: Option<primitive_raster::QuadRanges<'_>>,
    storage_geometry: bool,
) -> MeshBuffers {
    use xrack_runtime::scene3d::MeshIndexElements;

    let shared_memory = SceneUploads::supported(device);
    let compact = if expanded { None } else { mesh.draw_indices() };
    let vertex_usage = if mesh.model_blend().is_some() {
        wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE
    } else {
        wgpu::BufferUsages::VERTEX
    };
    let vertices = mesh.vertices();
    let mut quads = quad_ranges.as_ref().map(|ranges| {
        primitive_raster::PrimitiveQuads::prepare(
            vertices.len(),
            compact,
            ranges.points,
            ranges.lines,
        )
    });
    let elements = quads.as_mut().map(|quads| {
        if quads.rows.len() <= u16::MAX as usize + 1 {
            MeshIndexElements::U16(
                quads
                    .indices
                    .iter()
                    .copied()
                    .map(|index| index as u16)
                    .collect(),
            )
        } else {
            MeshIndexElements::U32(std::mem::take(&mut quads.indices).into_boxed_slice())
        }
    });
    let source_rows = quads
        .as_ref()
        .map(|quads| quads.rows.as_slice())
        .or_else(|| compact.map(|data| data.rows.as_ref()));
    let rows = mesh_rows(vertices, source_rows);
    let all_white_colors = vertex_usage == wgpu::BufferUsages::VERTEX
        && rows.clone().all(|vertex| vertex.color == [1.0; 4]);
    // Reuse the native vertex/index allocations in the visibility pass.
    // Some downlevel backends prohibit combining INDEX and STORAGE.
    let shared = if storage_geometry
        && !expanded
        && quads.is_none()
        && mesh.influences().is_none()
        && mesh.morph_geometry().is_none()
    {
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC
    } else {
        wgpu::BufferUsages::empty()
    };
    let index = elements
        .as_ref()
        .or_else(|| compact.map(|data| &data.elements))
        .map(|elements| match elements {
            MeshIndexElements::U16(elements) => (
                mesh_row_buffer(
                    device,
                    "XRack 3D mesh indices",
                    wgpu::BufferUsages::INDEX | shared,
                    elements.iter().copied().map(u16::to_ne_bytes),
                    shared_memory,
                ),
                wgpu::IndexFormat::Uint16,
            ),
            MeshIndexElements::U32(elements) => (
                mesh_row_buffer(
                    device,
                    "XRack 3D mesh indices",
                    wgpu::BufferUsages::INDEX | shared,
                    elements.iter().copied().map(u32::to_ne_bytes),
                    shared_memory,
                ),
                wgpu::IndexFormat::Uint32,
            ),
        });
    let packed_vertices = (shared_memory
        && all_white_colors
        && !expanded
        && quads.is_none()
        && matches!(mesh, Mesh3D::Imported(_))
        && mesh.morph_geometry().is_none()
        && (1024..=65536).contains(&rows.len()))
    .then(|| {
        mesh_row_buffer(
            device,
            "XRack untextured mesh vertices",
            wgpu::BufferUsages::VERTEX,
            rows.clone().map(compact_mesh_vertex_bytes),
            shared_memory,
        )
    });
    let vertex_buffer = mesh_row_buffer(
        device,
        "XRack 3D unit mesh",
        vertex_usage | shared,
        rows.map(mesh_vertex_bytes),
        shared_memory,
    );
    MeshBuffers {
        packed_vertices,
        all_white_colors,
        label: match mesh {
            Mesh3D::Box => "Box",
            Mesh3D::Sphere => "Sphere",
            Mesh3D::Imported(_) => "Mesh geometry",
        },
        lightmap_uv: std::sync::OnceLock::new(),
        index,
        vertices: vertex_buffer,
        skin_weights: mesh.influences().map(|weights| {
            let packed: Vec<_> = mesh_rows(weights, source_rows)
                .copied()
                .flat_map(|weight| weight.packed())
                .collect();
            buffer(
                device,
                "XRack joint weights",
                &packed,
                wgpu::BufferUsages::VERTEX,
            )
        }),
        morph: mesh.morph_geometry().map(|geometry| {
            // Expanded quads reference the original sparse records. The row map
            // has its own storage binding to keep the size of the morph table stable.
            let remap = quads.as_ref().map(|quads| {
                let bytes: Vec<_> = quads
                    .rows
                    .iter()
                    .copied()
                    .flat_map(u32::to_ne_bytes)
                    .collect();
                buffer(
                    device,
                    "XRack morph vertex addresses",
                    &bytes,
                    wgpu::BufferUsages::STORAGE,
                )
            });
            let (bytes, table_rows) = match compact.filter(|_| remap.is_none()) {
                Some(data) => (
                    geometry
                        .packed_draw_rows(&data.rows)
                        .flat_map(u32::to_ne_bytes)
                        .collect::<Vec<_>>(),
                    data.rows.len(),
                ),
                None => (
                    geometry.packed_words().flat_map(u32::to_ne_bytes).collect(),
                    vertices.len(),
                ),
            };
            MorphBuffer {
                entries: buffer(
                    device,
                    "XRack morph deltas",
                    &bytes,
                    wgpu::BufferUsages::STORAGE,
                ),
                table_layout: [
                    table_rows as u32 + 1,
                    geometry.record_words() as u32,
                    u32::from(remap.is_some()),
                ],
                remap,
                binormals: geometry.has_binormals(),
            }
        }),
        tangents: (!mesh.tangents().is_empty()).then(|| {
            let bytes: Vec<_> = mesh_rows(mesh.tangents(), source_rows)
                .flatten()
                .copied()
                .flat_map(i16::to_ne_bytes)
                .collect();
            buffer(device, "XRack 3D mesh tangents", &bytes, vertex_usage)
        }),
        binormals: (!mesh.binormals().is_empty()).then(|| {
            let bytes: Vec<_> = mesh_rows(mesh.binormals(), source_rows)
                .flatten()
                .copied()
                .flat_map(i16::to_ne_bytes)
                .collect();
            buffer(device, "XRack 3D mesh bitangents", &bytes, vertex_usage)
        }),
        line_vertices: quads
            .as_ref()
            .zip(quad_ranges)
            .and_then(|(quads, ranges)| quads.line_vertices(device, mesh, ranges.line_layout)),
        line_ranges: quads
            .as_mut()
            .map(|quads| std::mem::take(&mut quads.lines))
            .unwrap_or_default(),
        point_ranges: quads
            .as_mut()
            .map(|quads| std::mem::take(&mut quads.points))
            .unwrap_or_default(),
        point_rows: quads.map(|quads| quads.rows),
    }
}

pub(crate) fn prepare_inline_geometry(
    node: &Node,
    camera: &SceneCamera,
    format: wgpu::TextureFormat,
) -> Option<Arc<SceneGeometry>> {
    if !matches!(
        format,
        wgpu::TextureFormat::Rgba8Unorm
            | wgpu::TextureFormat::Bgra8Unorm
            | wgpu::TextureFormat::Rgba8UnormSrgb
            | wgpu::TextureFormat::Bgra8UnormSrgb
    ) || background(node).0 as u8 != 255
        || composite_input::viewport_sources(node).next().is_some()
        || !node.strings("render-extensions").is_empty()
        || multisampling::SampleCount::requested(node).multisampled()
        || [
            "cache-rendering",
            "ambient-occlusion",
            "screen-space-reflections",
            "screen-space-global-illumination",
            "order-independent-transparency",
        ]
        .into_iter()
        .any(|name| node.boolean(name, false))
        || matches!(node.text("oit-method"), Some("weighted" | "linked-list"))
        || retained_view::Sampling::from_node(node).is_active()
        || node.float("supersampling").is_some_and(|scale| scale > 1.0)
        || node.properties.contains_key("__xr-physics-debug-lines")
        || node.boolean("collision-debug", false)
        || shadow_debug::Settings::from_node(node).active()
        || matches!(node.properties.get("scene-captures"), Some(xrack_runtime::PropertyRef::SceneCaptures(captures)) if !captures.is_empty())
        || particles::has_active_emitters(node)
        || xrack_runtime::scene3d::has_viewport_fog_volumes(node)
    {
        return None;
    }
    let environment = EnvironmentInput::from_node(node);
    let hdr_environment = environment.is_some()
        || SkyboxInput::from_node(node, environment.as_ref()).is_some()
        || matches!(node.properties.get("reflection-probes"), Some(xrack_runtime::PropertyRef::SceneReflections(probes)) if !probes.is_empty())
        || matches!(node.properties.get("model"), Some(xrack_runtime::PropertyRef::SceneObjects(model)) if model.has_spatial_reflections());
    if PostSettings::from_node(node, hdr_environment, true, false).needs_target() {
        return None;
    }
    let Some(xrack_runtime::PropertyRef::SceneObjects(model)) = node.properties.get("model") else {
        return None;
    };
    let geometry = model
        .render_geometry(
            camera,
            xrack_runtime::scene3d::SceneLodFade::from_node(node),
        )
        .with_section_caps(camera, CaptureRenderables::All);
    (!geometry.lod_fade
        && geometry.material_probe_rows().is_empty()
        && (geometry.known_primitive_stream()
            || geometry.objects().iter().all(|object| {
                let mesh = &object.mesh;
                mesh.transmission_blur().is_none()
                    && mesh.depth_participation().0 == [false; 2]
                    && (format.is_srgb() || mesh.blended_parts().is_empty())
            })))
    .then_some(geometry)
}
