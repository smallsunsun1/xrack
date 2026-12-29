//! Inline Ray Query backend. Only opt-in adapters request experimental features.
use wgpu::{self as w, util::DeviceExt};

// This software driver advertises ray queries but faults in the first BLAS
// submission, before wgpu can report an error or retry with a compute BVH.
fn broken_blas(backend: w::Backend, kind: w::DeviceType, driver: &str, version: &str) -> bool {
    backend == w::Backend::Vulkan
        && kind == w::DeviceType::Cpu
        && driver == "llvmpipe"
        && version.split([' ', '-']).take(2).eq(["Mesa", "25.2.8"])
}

pub(crate) fn query_blocker(adapter: &w::Adapter) -> Option<&'static str> {
    let feature = w::Features::EXPERIMENTAL_RAY_QUERY;
    let limits = adapter.limits();
    if !adapter.features().contains(feature)
        || limits.max_acceleration_structures_per_shader_stage == 0
        || limits.max_tlas_instance_count == 0
        || limits.max_blas_geometry_count == 0
        || limits.max_blas_primitive_count == 0
    {
        return Some("missing feature or acceleration structure limits");
    }
    let info = adapter.get_info();
    if broken_blas(
        info.backend,
        info.device_type,
        &info.driver,
        &info.driver_info,
    ) {
        return Some("Mesa 25.2.8 llvmpipe fails the first BLAS submission");
    }
    None
}

pub(crate) fn request(descriptor: &mut w::DeviceDescriptor<'_>, adapter: &w::Adapter) -> bool {
    if query_blocker(adapter).is_some() {
        return false;
    }
    let limits = adapter.limits();
    descriptor.required_features |= w::Features::EXPERIMENTAL_RAY_QUERY;
    descriptor.required_limits = descriptor
        .required_limits
        .clone()
        .using_acceleration_structure_values(limits);
    // SAFETY: The caller explicitly opted into wgpu's experimental Ray Query contract.
    // Use only after adapter capability checks, with validated triangles and instance bounds.
    descriptor.experimental_features = unsafe { w::ExperimentalFeatures::enabled() };
    true
}

pub(crate) fn triangles(d: &w::Device, enc: &mut w::CommandEncoder, vertices: &[u8]) -> w::Blas {
    let buffer = d.create_buffer_init(&w::util::BufferInitDescriptor {
        label: Some("Ray scene vertices"),
        contents: vertices,
        usage: w::BufferUsages::BLAS_INPUT,
    });
    let size = w::BlasTriangleGeometrySizeDescriptor {
        vertex_format: w::VertexFormat::Float32x3,
        vertex_count: (vertices.len() / 12) as u32,
        index_format: None,
        index_count: None,
        flags: w::AccelerationStructureGeometryFlags::OPAQUE,
    };
    let blas = d.create_blas(
        &w::CreateBlasDescriptor {
            label: Some("Ray mesh"),
            flags: w::AccelerationStructureFlags::PREFER_FAST_TRACE,
            update_mode: w::AccelerationStructureUpdateMode::Build,
        },
        w::BlasGeometrySizeDescriptors::Triangles {
            descriptors: vec![size.clone()],
        },
    );
    let entry = w::BlasBuildEntry {
        blas: &blas,
        geometry: w::BlasGeometries::TriangleGeometries(vec![w::BlasTriangleGeometry {
            size: &size,
            vertex_buffer: &buffer,
            vertex_stride: 12,
            first_vertex: 0,
            index_buffer: None,
            first_index: None,
            transform_buffer: None,
            transform_buffer_offset: None,
        }]),
    };
    enc.build_acceleration_structures([&entry], []);
    blas
}

pub(crate) fn update_flags() -> w::AccelerationStructureFlags {
    w::AccelerationStructureFlags::ALLOW_UPDATE | w::AccelerationStructureFlags::PREFER_FAST_BUILD
}
pub(crate) fn dynamic(d: &w::Device, count: u32) -> w::Blas {
    d.create_blas(
        &w::CreateBlasDescriptor {
            label: Some("Ray animated BLAS"),
            flags: update_flags(),
            update_mode: w::AccelerationStructureUpdateMode::Build,
        },
        w::BlasGeometrySizeDescriptors::Triangles {
            descriptors: vec![dynamic_size(count)],
        },
    )
}
pub(crate) fn dynamic_size(count: u32) -> w::BlasTriangleGeometrySizeDescriptor {
    w::BlasTriangleGeometrySizeDescriptor {
        vertex_format: w::VertexFormat::Float32x3,
        vertex_count: count,
        index_format: None,
        index_count: None,
        flags: w::AccelerationStructureGeometryFlags::OPAQUE,
    }
}
#[cfg(target_vendor = "apple")]
pub(crate) fn build_dynamic(
    enc: &mut w::CommandEncoder,
    blas: &w::Blas,
    buffer: &w::Buffer,
    count: u32,
) {
    build_batch(enc, [(blas, buffer, count)]);
}

pub(crate) fn build_batch<'a>(
    enc: &mut w::CommandEncoder,
    jobs: impl IntoIterator<Item = (&'a w::Blas, &'a w::Buffer, u32)>,
) {
    let inputs: Vec<_> = jobs
        .into_iter()
        .map(|(blas, buffer, count)| (blas, buffer, dynamic_size(count)))
        .collect();
    let entries: Vec<_> = inputs
        .iter()
        .map(|&(blas, buffer, ref size)| w::BlasBuildEntry {
            blas,
            geometry: w::BlasGeometries::TriangleGeometries(vec![w::BlasTriangleGeometry {
                size,
                vertex_buffer: buffer,
                first_vertex: 0,
                vertex_stride: 16,
                index_buffer: None,
                first_index: None,
                transform_buffer: None,
                transform_buffer_offset: None,
            }]),
        })
        .collect();
    enc.build_acceleration_structures(entries.iter(), []);
}
pub(crate) fn instances(d: &w::Device, n: u32) -> w::Tlas {
    d.create_tlas(&w::CreateTlasDescriptor {
        label: Some("Ray scene"),
        max_instances: n,
        flags: update_flags(),
        update_mode: w::AccelerationStructureUpdateMode::Build,
    })
}

pub(crate) fn shaders(multi: bool, query: bool, wave: bool, gi: bool) -> [String; 2] {
    let header = if query {
        "enable wgpu_ray_query;\n"
    } else {
        ""
    };
    let depth = if multi {
        "texture_depth_multisampled_2d"
    } else {
        "texture_depth_2d"
    };
    let backend = if query {
        include_str!("query.wgsl")
    } else {
        include_str!("bvh.wgsl")
    };

    [
        [
            header,
            include_str!("../light_eval.wgsl"),
            include_str!("trace.wgsl"),
            include_str!("../material_layers.wgsl"),
            include_str!("path.wgsl"),
            backend,
            if wave { include_str!("wave.wgsl") } else { "" },
            if gi { include_str!("gi.wgsl") } else { "" },
        ]
        .concat()
        .replace("DEPTH_TYPE", depth),
        include_str!("filter.wgsl").replace("DEPTH_TYPE", depth),
    ]
}

#[cfg(test)]
pub(crate) mod tests {
    #[test]
    fn reject_only_the_affected_software_driver() {
        use w::Backend::{Metal, Vulkan};
        use w::DeviceType::{Cpu, DiscreteGpu};

        let version = "Mesa 25.2.8-0ubuntu0.24.04.5 (LLVM 20.1.2)";
        assert!(broken_blas(Vulkan, Cpu, "llvmpipe", version));
        assert!(!broken_blas(Vulkan, DiscreteGpu, "radv", version));
        assert!(!broken_blas(Metal, Cpu, "llvmpipe", version));
        assert!(!broken_blas(Vulkan, Cpu, "llvmpipe", "Mesa 25.2.9"));
    }

    #[test]
    fn shader_variants() {
        use wgpu::naga::{front::wgsl, valid};
        for multi in [false, true] {
            for query in [false, true] {
                for source in [(false, false), (true, false), (false, true)]
                    .into_iter()
                    .flat_map(|(wave, gi)| super::shaders(multi, query, wave, gi))
                {
                    let module = wgsl::parse_str(&source)
                        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
                    valid::Validator::new(
                        valid::ValidationFlags::all(),
                        valid::Capabilities::all(),
                    )
                    .validate(&module)
                    .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
                }
            }
        }
    }

    use super::*;
    #[test]
    fn software_bvh_closes_shared_edges_without_growing_the_silhouette()
    -> Result<(), Box<dyn std::error::Error>> {
        use wgpu::util::DeviceExt;
        let instance =
            w::Instance::new(w::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(crate::GpuSelection::from_env()?.select(&instance, None))?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&w::DeviceDescriptor::default()))?;
        // One instance with two triangles, in a two-node hierarchy.
        let nodes = [1u32, 2]
            .into_iter()
            .flat_map(|count| {
                [
                    -1.1f32,
                    -1.1,
                    -0.1,
                    0.,
                    1.1,
                    1.1,
                    0.1,
                    f32::from_bits(count),
                ]
            })
            .flat_map(f32::to_le_bytes)
            .collect::<Vec<_>>();
        let tree = device.create_buffer_init(&w::util::BufferInitDescriptor {
            label: None,
            contents: &nodes,
            usage: w::BufferUsages::STORAGE,
        });
        let errors = probe_pair(
            &device,
            &queue,
            concat!(include_str!("edge_test.wgsl"), include_str!("bvh.wgsl")),
            w::BindGroupEntry {
                binding: 3,
                resource: tree.as_entire_binding(),
            },
            4096,
        )?;
        assert_eq!(
            errors,
            [0, 0],
            "missed interior rays and false exterior hits"
        );
        Ok(())
    }

    #[test]
    fn ray_query_triangle() -> Result<(), Box<dyn std::error::Error>> {
        let selection = crate::GpuSelection::from_env()?;
        let instance =
            w::Instance::new(w::InstanceDescriptor::new_without_display_handle_from_env());
        let a = pollster::block_on(selection.select(&instance, None))?;
        let mut desc = w::DeviceDescriptor::default();
        eprintln!(
            "Ray adapter {:?} {} query={}",
            a.get_info().backend,
            a.get_info().name,
            a.features().contains(w::Features::EXPERIMENTAL_RAY_QUERY)
        );
        if !request(&mut desc, &a) {
            eprintln!("Checking the standard device without experimental Ray Query");
            assert!(
                !desc
                    .required_features
                    .contains(w::Features::EXPERIMENTAL_RAY_QUERY)
            );
            let (d, _) = pollster::block_on(a.request_device(&desc))?;
            assert!(!d.features().contains(w::Features::EXPERIMENTAL_RAY_QUERY));
            return Ok(());
        }
        let (d, q) = pollster::block_on(a.request_device(&desc))?;
        // Exercise the same acceleration structures across submissions,
        // including on software adapters using portable path traversal.
        verify_submissions(&d, &q, 4)?;
        Ok(())
    }
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn verify(d: &w::Device, q: &w::Queue) -> Result<(), Box<dyn std::error::Error>> {
    verify_submissions(d, q, 1)
}

#[cfg(not(target_family = "wasm"))]
fn verify_submissions(
    d: &w::Device,
    q: &w::Queue,
    count: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    if !d.features().contains(w::Features::EXPERIMENTAL_RAY_QUERY) {
        return Err("Native ray queries are not enabled".into());
    }
    let mut enc = d.create_command_encoder(&Default::default());
    let bytes: Vec<_> = [-1f32, -1., 0., 1., -1., 0., 0., 1., 0.]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    let blas = triangles(d, &mut enc, &bytes);
    let mut top = instances(d, 1);
    top[0] = Some(w::TlasInstance::new(
        &blas,
        [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 2.],
        7,
        255,
    ));
    enc.build_acceleration_structures([], [&top]);
    q.submit([enc.finish()]);
    for frame in 0..count {
        let result = probe(d, q, &top)?;
        if result != [7, 0] {
            return Err(format!(
                "Expected a triangle hit and a miss on frame {frame}, got {result:?}"
            )
            .into());
        }
    }
    Ok(())
}
#[cfg(not(target_family = "wasm"))]
pub(crate) fn probe(
    d: &w::Device,
    q: &w::Queue,
    top: &w::Tlas,
) -> Result<[u32; 2], Box<dyn std::error::Error>> {
    let source = r#"
enable wgpu_ray_query;
@group(0) @binding(0) var scene:acceleration_structure;
@group(0) @binding(1) var<storage,read_write> result:array<u32>;
@compute @workgroup_size(1)
fn main(@builtin(global_invocation_id) id:vec3u){
  var rq:ray_query;
  rayQueryInitialize(&rq,scene,RayDesc(0u,255u,0.001,10.0,vec3f(f32(id.x)*3.,0.,0.),vec3f(0.,0.,1.)));
  while rayQueryProceed(&rq) {}
  let h=rayQueryGetCommittedIntersection(&rq);
  result[id.x]=select(0u,h.instance_custom_data,h.kind!=0u);
}"#;
    probe_pair(
        d,
        q,
        source,
        w::BindGroupEntry {
            binding: 0,
            resource: top.as_binding(),
        },
        2,
    )
}

#[cfg(not(target_family = "wasm"))]
fn probe_pair(
    d: &w::Device,
    q: &w::Queue,
    source: &str,
    input: w::BindGroupEntry<'_>,
    groups: u32,
) -> Result<[u32; 2], Box<dyn std::error::Error>> {
    let mut enc = d.create_command_encoder(&Default::default());
    let shader = d.create_shader_module(w::ShaderModuleDescriptor {
        label: Some("Ray smoke test"),
        source: w::ShaderSource::Wgsl(source.into()),
    });
    let pipe = d.create_compute_pipeline(&w::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let buffer = |usage| {
        d.create_buffer(&w::BufferDescriptor {
            label: None,
            size: 8,
            usage,
            mapped_at_creation: false,
        })
    };
    let src = buffer(w::BufferUsages::STORAGE | w::BufferUsages::COPY_SRC);
    let dst = buffer(w::BufferUsages::MAP_READ | w::BufferUsages::COPY_DST);
    let group = d.create_bind_group(&w::BindGroupDescriptor {
        label: None,
        layout: &pipe.get_bind_group_layout(0),
        entries: &[
            input,
            w::BindGroupEntry {
                binding: 1,
                resource: src.as_entire_binding(),
            },
        ],
    });
    {
        let mut pass = enc.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipe);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(groups, 1, 1);
    }
    enc.copy_buffer_to_buffer(&src, 0, &dst, 0, 8);
    q.submit([enc.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    dst.slice(..).map_async(w::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    d.poll(w::PollType::Wait {
        submission_index: None,
        timeout: Some(std::time::Duration::from_secs(15)),
    })?;
    rx.recv_timeout(std::time::Duration::from_secs(5))??;
    let out = dst.slice(..).get_mapped_range()?;
    Ok([
        u32::from_le_bytes(out[..4].try_into()?),
        u32::from_le_bytes(out[4..8].try_into()?),
    ])
}
