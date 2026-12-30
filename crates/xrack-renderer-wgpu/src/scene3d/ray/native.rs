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
            include_str!("continuation.wgsl"),
            include_str!("trace.wgsl"),
            include_str!("irradiance.wgsl"),
            include_str!("depth.wgsl"),
            include_str!("../material_layers.wgsl"),
            include_str!("medium.wgsl"),
            include_str!("path.wgsl"),
            backend,
            if wave { include_str!("wave.wgsl") } else { "" },
            if gi { include_str!("gi.wgsl") } else { "" },
        ]
        .concat()
        .replace("DEPTH_TYPE", depth),
        concat!(
            include_str!("filter.wgsl"),
            include_str!("irradiance.wgsl"),
            include_str!("depth.wgsl")
        )
        .replace("DEPTH_TYPE", depth),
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
    fn skin_wrap_stays_continuous_and_preserves_hemisphere_energy()
    -> Result<(), Box<dyn std::error::Error>> {
        let instance =
            w::Instance::new(w::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(crate::GpuSelection::from_env()?.select(&instance, None))?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&w::DeviceDescriptor::default()))?;
        let count = device.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("Skin illumination quadrature"),
            contents: &2048u32.to_le_bytes(),
            usage: w::BufferUsages::STORAGE,
        });
        let errors = probe_pair(
            &device,
            &queue,
            concat!(
                include_str!("../material_layers.wgsl"),
                r#"
@group(0) @binding(0) var<storage,read> steps:u32;
@group(0) @binding(1) var<storage,read_write> failures:vec2u;
@compute @workgroup_size(1)
fn main() {
    let step=1./f32(steps);
    let near=tissue_cosine(step,1.);
    if any(tissue_cosine(0.,1.)!=vec3f(0.)) || any(tissue_cosine(-step,1.)!=vec3f(0.))
        || !(near.r>near.g && near.g>near.b && near.b>step && near.r<1.6*step) {
        failures.x=1u;
    }
    var sum=vec3f(0.);
    for(var i=0u;i<steps;i++){
        let n=(f32(i)+.5)*step;
        let value=tissue_cosine(n,1.);
        if any(value<vec3f(0.)) || any(value>vec3f(1.6*n)) || any(tissue_cosine(n,0.)!=vec3f(n)) {
            failures.x|=2u;
        }
        sum+=value;
    }
    if !all(abs(2.*step*sum-1.)<vec3f(.00004)) {failures.y=1u;}
}
"#
            ),
            w::BindGroupEntry {
                binding: 0,
                resource: count.as_entire_binding(),
            },
            1,
        )?;
        assert_eq!(errors, [0, 0]);
        Ok(())
    }

    #[test]
    fn path_irradiance_preserves_dark_surfaces_and_profile_words()
    -> Result<(), Box<dyn std::error::Error>> {
        let instance =
            w::Instance::new(w::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(crate::GpuSelection::from_env()?.select(&instance, None))?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&w::DeviceDescriptor::default()))?;
        let input = device.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("Path signal radiance"),
            contents: &[100f32, 0.003].map(f32::to_le_bytes).as_flattened(),
            usage: w::BufferUsages::STORAGE,
        });
        let errors = probe_pair(
            &device,
            &queue,
            concat!(
                include_str!("irradiance.wgsl"),
                r#"
struct Parameters {viewport:vec4f,options:vec4f}
var<private> u:Parameters;
@group(0) @binding(2) var path_base:texture_2d<f32>;
@group(0) @binding(0) var<storage,read> light:vec2f;
@group(0) @binding(1) var<storage,read_write> failures:vec2u;
@compute @workgroup_size(1)
fn main(){
    let pigment=vec3f(0.,.37,.81);
    let scale=pt_signal_gain(vec4f(pigment,0.));
    if scale.r<.25 || scale.b<=scale.g || scale.g<=scale.r
        || any(pt_signal_gain(vec4f(pigment,-2048.))!=scale)
        || any(pt_signal_gain(vec4f(pigment,-1.))!=scale)
        || any(pt_signal_gain(vec4f(pigment,1.))!=vec3f(1.)) {
        failures.x=1u;
    }
    let stored=pack2x16float(light/scale.xy);
    let restored=unpack2x16float(stored)*scale.xy;
    if any(abs(restored-light)>light*.001) {failures.y=1u;}
}
"#
            ),
            w::BindGroupEntry {
                binding: 0,
                resource: input.as_entire_binding(),
            },
            1,
        )?;
        assert_eq!(errors, [0, 0]);
        Ok(())
    }

    #[test]
    fn path_continuation_preserves_filter_inputs_and_rr_guides()
    -> Result<(), Box<dyn std::error::Error>> {
        let instance =
            w::Instance::new(w::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(crate::GpuSelection::from_env()?.select(&instance, None))?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&w::DeviceDescriptor::default()))?;
        let sample = device.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("Path continuation filter and guide sample"),
            contents: &[65535u32, 2741].map(u32::to_le_bytes).as_flattened(),
            usage: w::BufferUsages::STORAGE,
        });
        let errors = probe_pair(
            &device,
            &queue,
            concat!(
                include_str!("continuation.wgsl"),
                r#"
@group(0) @binding(0) var<storage,read> coord:vec2u;
@group(0) @binding(1) var<storage,read_write> failures:vec2u;
@compute @workgroup_size(1)
fn main(){
    var a:Receiver;
    a.pixel=vec2i(coord);
    a.old_pixel=a.pixel.yx;
    a.origin=vec3f(1.,2.,3.);
    a.z=.965;
    a.n=vec3f(0.,1.,0.);
    a.roughness=.43;
    a.change=.015;
    for (var i=0u;i<8u;i++) {
        let rr=i>=4u;
        a.accept=(i&1u)!=0u;
        a.stable=(i&2u)!=0u;
        let ray=vec4f(1.,0.,0.,23.);
        let q=pt_continue(a,rr,vec4f(a.origin,.7),ray,vec3f(1.),4095u,vec3f(2.),99881u,0x02abcdefu);
        let b=pt_resume(q,rr);
        let diffuse=pt_continue(a,rr,vec4f(a.origin,.7),ray,vec3f(1.),1u,vec3f(2.),99881u,0u);
        if q.payload!=0x02abcdefu || bitcast<f32>(diffuse.payload)!=.7 {failures.x|=2u;}
        // First and last admitted triangle, preserving the whole MIS PDF.
        a.primary.tri=select(0u,799999u,(i&1u)!=0u);
        let reflected=pt_continue(a,rr,vec4f(a.origin,13.751),ray,vec3f(1.),
                                  5u|(21u<<4u),vec3f(2.),99881u,0x02abcdefu);
        if pt_inside_face(reflected.bits)!=a.primary.tri+1u ||
           bitcast<f32>(reflected.payload)!=13.751 || (reflected.bits&15u)!=5u ||
           pt_inside_face(diffuse.bits)!=0u || pt_inside_face(q.bits)!=0u {failures.x|=4u;}
        if any(a.pixel!=b.pixel) || any(a.origin!=b.origin) || a.z!=b.z ||
            (q.bits&4095u)!=4095u || q.seed!=99881u || any(q.light!=vec3f(2.)) {
            failures.x|=1u;
        }
        if rr {
            if any(a.n!=b.n) || any(ray!=q.dir_dist) || q.bits!=4095u {failures.y|=1u;}
        } else if any(a.old_pixel!=b.old_pixel) || a.roughness!=b.roughness ||
            a.change!=b.change || a.accept!=b.accept || a.stable!=b.stable {
            failures.y|=2u;
        }
    }
}
"#
            ),
            w::BindGroupEntry {
                binding: 0,
                resource: sample.as_entire_binding(),
            },
            1,
        )?;
        assert_eq!(errors, [0, 0]);
        Ok(())
    }

    #[test]
    fn path_depth_rejects_hidden_surfaces_but_keeps_a_rounded_wall()
    -> Result<(), Box<dyn std::error::Error>> {
        use wgpu::util::DeviceExt;
        let instance =
            w::Instance::new(w::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(crate::GpuSelection::from_env()?.select(&instance, None))?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&w::DeviceDescriptor::default()))?;
        let sample = device.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("Opaque wall depth and distance"),
            contents: &[0.9997f32, 32.].map(f32::to_le_bytes).as_flattened(),
            usage: w::BufferUsages::STORAGE,
        });
        let errors = probe_pair(
            &device,
            &queue,
            concat!(
                include_str!("depth.wgsl"),
                r#"
struct Params { inv:mat4x4f, options:vec4f }
var<private> u:Params;
@group(0) @binding(0) var<storage,read> wall:vec2f;
@group(0) @binding(1) var<storage,read_write> failures:vec2u;
@compute @workgroup_size(1)
fn main(){
    let z=wall.x;
    let d=wall.y;
    if raster_occludes(z-1.2e-7,z,d-.011,d,false)
        || !raster_occludes(z-.001,z,d-.5,d,false)
        || !raster_occludes(1.-z+.001,1.-z,d-.5,d,true)
        || raster_occludes(0.,1.-z,d-.5,d,true)
        || raster_occludes(1.,z,d-.5,d,false) {
        failures.x=1u;
    }
    let at=vec3f(0.,0.,d);
    let next=at+vec3f(.01,.01,0.);
    let wall_normal=vec3f(0.,0.,1.);
    let grazing=normalize(vec3f(0.,1.,.04));
    if !same_raster_surface(at,next,at+vec3f(.001,.002,.008),wall_normal)
        || same_raster_surface(at,next,at+vec3f(0.,0.,.3),wall_normal)
        || !same_raster_surface(at,next,at+vec3f(0.,0.,.21),grazing)
        || same_raster_surface(at,next,at+vec3f(0.,0.,1.),vec3f(0.,1.,0.)) {
        failures.y=1u;
    }
}
"#
            ),
            w::BindGroupEntry {
                binding: 0,
                resource: sample.as_entire_binding(),
            },
            1,
        )?;
        assert_eq!(errors, [0, 0]);
        Ok(())
    }

    #[test]
    fn nested_refraction_stays_in_the_correct_medium() -> Result<(), Box<dyn std::error::Error>> {
        use wgpu::util::DeviceExt;
        let instance =
            w::Instance::new(w::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(crate::GpuSelection::from_env()?.select(&instance, None))?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&w::DeviceDescriptor::default()))?;
        let media = device.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("Glass and water indices"),
            contents: &[21u32, 14].map(u32::to_le_bytes).as_flattened(),
            usage: w::BufferUsages::STORAGE,
        });
        let errors = probe_pair(
            &device,
            &queue,
            concat!(
                include_str!("medium.wgsl"),
                r#"
@group(0) @binding(0) var<storage,read> index:vec2u;
@group(0) @binding(1) var<storage,read_write> failures:vec2u;
@compute @workgroup_size(1) fn main(){
    let glass=pt_boundary(vec2u(0u),index.x,true);
    let water=pt_boundary(glass.after,index.y,true);
    let exit_water=pt_boundary(water.after,index.y,false);
    let exit_glass=pt_boundary(exit_water.after,index.x,false);
    let n=vec3f(0.,0.,1.);
    let shallow=pt_dielectric(glass.after,exit_glass,vec3f(.8,0.,-.6),n,n);
    let normal=pt_dielectric(glass.after,exit_glass,-n,n,n);
    let original=pt_incident_stack(vec2u(0u),index.x,false,true);
    let inside=pt_boundary(original,index.x,false);
    let trapped=pt_dielectric(original,inside,vec3f(.8,0.,-.6),n,n);
    if trapped.transmitted || any(trapped.media!=glass.after) ||
       any(pt_incident_stack(original,index.y,false,false)!=original) ||
       any(pt_incident_stack(vec2u(0u),index.x,true,true)!=vec2u(0u)) {failures.y|=16u;}
    if abs(glass.eta-1./1.5)>1e-5 || abs(water.eta-1.5/1.325)>1e-5 ||
       abs(exit_water.eta-1.325/1.5)>1e-5 || abs(exit_glass.eta-1.5)>1e-5 ||
       abs(inside.eta-1.5)>1e-5 || any(exit_glass.after!=vec2u(0u)) ||
       shallow.transmitted || any(shallow.media!=glass.after) || shallow.direction.z<=0. ||
       !normal.transmitted || any(normal.media!=vec2u(0u)) || normal.direction.z>=0. {
        failures.x=1u;
    }
    var stack=vec2u(0u);
    for(var i=0u;i<8u;i++){stack=pt_boundary(stack,index.y+i,true).after;}
    for(var i=8u;i>0u;i--){
        if (stack.x&255u)!=index.y+i-1u {failures.y=1u;}
        stack=pt_boundary(stack,index.y+i-1u,false).after;
    }
    if any(stack!=vec2u(0u)) {failures.y=1u;}
    var volumes:VolumeLayers;
    pt_cross_volume(&volumes,vec2u(0),glass,true,27u);
    pt_cross_volume(&volumes,glass.after,water,true,0u);
    if pt_active_volume(&volumes)!=0u {failures.y|=2u;}
    pt_cross_volume(&volumes,water.after,exit_water,true,0u);
    pt_cross_volume(&volumes,glass.after,exit_glass,shallow.transmitted,27u);
    if pt_active_volume(&volumes)!=27u || volumes.count!=1u {failures.y|=4u;}
    pt_cross_volume(&volumes,glass.after,exit_glass,normal.transmitted,27u);
    let density=vec3f(1.,.5,0.);
    let beer=pt_beer(density,.75)*pt_beer(density,1.25);
    if volumes.count!=0u || any(abs(beer-vec3f(.25,.5,1.))>vec3f(.00001)) {failures.y|=8u;}
}
"#
            ),
            w::BindGroupEntry {
                binding: 0,
                resource: media.as_entire_binding(),
            },
            1,
        )?;
        assert_eq!(errors, [0, 0]);
        Ok(())
    }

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
pub(in crate::scene3d) fn probe_pair(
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
