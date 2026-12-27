// Positions have a 16-byte stride for both storage and BLAS input.
// Each invocation owns all outputs for a single triangle.
struct Vertex {
    position: vec4f,
    joints: vec4u,
    weights: array<f32, 8>,
}
struct Rest {
    v: array<Vertex, 3>,
    material: vec4f,
}
struct Surface { a: vec4f, b: vec4f, c: vec4f, material: vec4f }
struct Joint { x: vec4f, y: vec4f, z: vec4f }
@group(0) @binding(0) var<storage, read> rest: array<Rest>;
@group(0) @binding(1) var<storage, read> palette: array<Joint>;
@group(0) @binding(2) var<storage, read_write> vertices: array<vec4f>;
@group(0) @binding(3) var<storage, read_write> surfaces: array<Surface>;

fn deform(v: Vertex) -> vec4f {
    var rows: Joint;
    for (var i=0u; i<8u; i++) {
        let weight=v.weights[i];
        if weight>0. {
            let id=(v.joints[i>>1u] >> ((i & 1u)*16u)) & 65535u;
            let j=palette[id];
            rows.x+=weight*j.x;
            rows.y+=weight*j.y;
            rows.z+=weight*j.z;
        }
    }
    let p=vec4f(v.position.xyz,1.);
    return vec4f(dot(rows.x,p),dot(rows.y,p),dot(rows.z,p),0.);
}
@compute @workgroup_size(128)
fn skin(@builtin(global_invocation_id) gid:vec3u) {
    let i=gid.x;
    if i>=arrayLength(&rest) {return;}
    let a=deform(rest[i].v[0]);
    let b=deform(rest[i].v[1]);
    let c=deform(rest[i].v[2]);
    vertices[i*3u]=a;
    vertices[i*3u+1u]=b;
    vertices[i*3u+2u]=c;
    surfaces[i]=Surface(vec4f(a.xyz,rest[i].v[0].position.w),
        vec4f(b.xyz,rest[i].v[1].position.w),vec4f(c.xyz,rest[i].v[2].position.w),rest[i].material);
}
