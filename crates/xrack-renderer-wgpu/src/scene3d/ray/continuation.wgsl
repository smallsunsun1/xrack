struct Hit {t:f32,id:u32,tri:u32}
// Pixel identity drives random sampling even if the GPU reorders the queues.
struct Receiver {
    pixel:vec2i, seed:u32, z:f32,
    n:vec3f, roughness:f32, origin:vec3f, view:vec3f,
    primary:Hit, old_pixel:vec2i, accept:bool, stable:bool, change:f32, live:bool, primary_surface:bool, cache_match:bool,
}

struct PathContinuation {
    point:vec3f, payload:u32,   // Previous PDF bits or a medium table offset.
    dir_dist:vec4f,             // Direction and mirror distance or roughness.
    weight:vec3f, bits:u32,     // Flags 0..3, medium or interface 4..29, filter 30..31.
    light:vec3f, seed:u32,      // Camera lighting and original sample seed.
    guide:vec3f, z:f32,         // RR normal or filter inputs, plus clip depth.
    origin:vec3f, pixel:u32,    // Unbiased receiver and packed pixel coordinates.
}

// The two dispatches share one 96-byte record. RR consumes the normal
// and specular distance after the first bounce. The built-in filter
// already has its normal and luminance in the guide texture.
const PT_ACCEPT=1u<<30u;
const PT_STABLE=1u<<31u;

// A reflected camera ray can stay inside a volume while its PDF is
// needed by emissive MIS. Store the face index plus one in the spare
// flag bits. It recovers both the IOR and the extinction record.
fn pt_inside_face(bits:u32)->u32 {
    return select((bits>>4u)&0x03ffffffu,0u,(bits&8u)!=0u);
}

fn pt_continue(r:Receiver,rr:bool,launch:vec4f,ray:vec4f,weight:vec3f,bits:u32,
               light:vec3f,sequence:u32,medium:u32)->PathContinuation {
    let pixel=u32(r.pixel.x)|(u32(r.pixel.y)<<16u);
    // A dielectric event has no competing diffuse proposal. Its PDF slot
    // carries the first active volume without changing the storage stride.
    let payload=select(bitcast<u32>(launch.w),medium,(bits&8u)!=0u);
    var q=PathContinuation(launch.xyz,payload,ray,weight,bits,light,sequence,r.n,r.z,r.origin,pixel);
    if pt_inside_face(bits)!=0u {
        q.bits=(bits&15u)|((r.primary.tri+1u)<<4u);
    }
    if !rr {
        // Both coordinates are at most 65535 and exact in f32.
        q.guide=vec3f(vec2f(r.old_pixel),r.change);
        q.dir_dist.w=r.roughness;
        q.bits|=select(0u,PT_ACCEPT,r.accept)|select(0u,PT_STABLE,r.stable);
    }
    return q;
}

fn pt_resume(q:PathContinuation,rr:bool)->Receiver {
    var r:Receiver;
    r.pixel=vec2i(i32(q.pixel&65535u),i32(q.pixel>>16u));
    r.z=q.z;
    r.origin=q.origin;
    if rr {
        r.n=q.guide;
    } else {
        r.old_pixel=vec2i(q.guide.xy);
        r.change=q.guide.z;
        r.roughness=q.dir_dist.w;
        r.accept=(q.bits&PT_ACCEPT)!=0u;
        r.stable=(q.bits&PT_STABLE)!=0u;
    }
    return r;
}
