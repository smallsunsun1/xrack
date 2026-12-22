// Matrices are rows in XRack. All lighting is linear.
struct Frame {
    clip: array<vec4f,4>,
    counts: vec4u,    // actors, joints, point lights, boxes
    atlas: vec4u,     // tile edge, tiles at mip zero, physical layers, upload cap
    volume: vec4f,    // world origin and probe spacing
    dims: vec4u,      // probe dimensions, page table length
    params: vec4f,    // seconds, previous-frame weight, bounce, indirect gain
    sky: vec4f,
    scene: vec4u,   // actor capacity, geometry ranges, voxelize, particle count
    view: vec4f,    // pixel half-height, hysteresis, particle dt and substeps
    screen:vec4u, // physical width, height, reversed depth, Hi-Z enabled
    work:vec4u, // meshlet stride, page feedback lanes, coarse Hz, flags and voxel LOD
    gravity: vec4f, // gravity, linear drag
    collision: vec4f, // restitution, expired, caster LOD, maximum local light range
    cache:vec4u, // layer count, current compute layer, probes per layer, dirty levels and partial brick levels (bits 8..11)
    grids:array<vec4f,4>,
    actor_offset:vec4f, // storage to current floating origin, wind radius
    wind:vec4f, // model-space XZ amplitude, reference height and Hz
    response:vec4f, // transmission, sheen, light radius and history rejection
    commit_low:vec4u, // history write box and packed dispatch offset
    commit_high:vec4u,
    viewer:vec4f, // eye and sign, or a forward vector with w=0
    oit_depth:vec4f, // scaled linear depth in the native accumulation pass

}
struct Actor {
    root: vec4f,      // xyz, uniform scale
    orientation: vec4f,
    clip: vec4f,      // start sample, sample count, Hz, phase in samples
    material: vec4f, // RGB emission, signed (base draw range + 1)
    tint: vec4f,      // RGB, animated bounding radius
}
struct Joint { rotation: vec4f, shift: vec4f }
struct Light { center: vec4f, energy: vec4f }
struct Block { lo: vec4f, hi: vec4f, albedo: vec4f, emissive: vec4f }
@group(0) @binding(0) var<uniform> frame: Frame;
fn rotate_by(q: vec4f, p: vec3f) -> vec3f {
    return p + 2.0 * cross(q.xyz, cross(q.xyz,p) + q.w*p);
}
fn project(world: vec3f) -> vec4f {
    let p=vec4f(world,1);
    return vec4f(dot(frame.clip[0],p),dot(frame.clip[1],p),dot(frame.clip[2],p),dot(frame.clip[3],p));
}
fn index3(p:vec3u)->u32 {
    return p.x + frame.dims.x*(p.y+frame.dims.y*p.z);
}
fn attenuate(light:Light,p:vec3f)->vec3f {
    let r = light.center.w;
    let to = light.center.xyz-p;
    let ds = dot(to,to);
    let factor = max(0.0,1.0-ds/(r*r));
    return light.energy.rgb * factor*factor/(1.0+ds);
}
fn occludes(b: Block, p:vec3f, ray:vec3f)->bool {
    let safe = select(ray,vec3f(1.e-7),abs(ray)<vec3f(1.e-7));
    let t0 = (b.lo.xyz-p)/safe;
    let t1 = (b.hi.xyz-p)/safe;
    let a=min(t0,t1);
    let c=max(t0,t1);
    return max(max(a.x,a.y),max(a.z,0.001))<min(min(c.x,c.y),min(c.z,0.999));
}

struct GeometryRange { first:u32, count:u32, threshold:f32, end:u32 }
fn inside_volume(p:vec3f)->bool{
    return all(p>=vec3f(-0.5))&&all(p<vec3f(frame.dims.xyz)-0.5);
}
fn cell_of(p:vec3f)->vec3u{
    return vec3u(clamp(floor(p+0.5),vec3f(0.),vec3f(frame.dims.xyz-1u)));
}

fn grid_offset()->u32{return frame.cache.y*frame.cache.z;}
fn grid_point(x:vec3f,level:u32)->vec3f{
    let grid=frame.grids[level];
    return (x-grid.xyz)/grid.w;
}

// Reuse the fixed 8192-cell budget for long roads and thin indoor floors.
fn grid_layout(extent:vec3f)->f32{
    if extent.z>=2.*extent.x && extent.z>=6.*extent.y{return 1.;}
    if extent.x>=2.*extent.z && extent.x>=6.*extent.y{return 2.;}
    if min(extent.x,extent.z)>=5.*extent.y{return 3.;}
    return 0.;
}
fn light_dims(id:f32)->vec3u{
    let low=select(vec3u(32u,8u,32u),vec3u(32u,2u,128u),id==1.);
    let high=select(vec3u(128u,2u,32u),vec3u(64u,2u,64u),id==3.);
    return select(low,high,id>=2.);
}
fn light_cell(p:vec3f,origin:vec3f,scale:vec3f,dims:vec3u)->vec3u{
    return vec3u(clamp((p-origin)*scale,vec3f(0.),vec3f(dims-1u)));
}
fn light_index(p:vec3u,dims:vec3u)->u32{
    return p.x+dims.x*(p.y+dims.y*p.z);
}

// A stable orthogonal cross on the emitter disk, shared by direct and cached paths.
fn disk_axes(ray:vec3f)->mat2x3f {
    let axis=ray*inverseSqrt(max(dot(ray,ray),1e-10));
    let tangent=cross(axis,select(vec3f(0.,1.,0.),vec3f(1.,0.,0.),abs(axis.y)>0.95));
    let u=tangent*inverseSqrt(max(dot(tangent,tangent),1e-10))*(frame.response.z*0.65);
    return mat2x3f(u,cross(axis,u));
}
fn disk_ray(ray:vec3f, tap:u32)->vec3f {
    let axes=disk_axes(ray);
    let d=select(axes[0],axes[1],tap>=2u);
    return ray+select(d,-d,(tap&1u)!=0u);
}
