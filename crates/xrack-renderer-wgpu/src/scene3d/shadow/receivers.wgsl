// Sample one visible receiver per 4x4 pixel block. Position is reconstructed
// in the camera that produced this depth, before projection into each light.
// A local histogram keeps global atomics proportional to occupied pages.
struct Request {
    inverse: mat4x4f,
    rect: vec4u,
    control: vec4u,
    lights: array<mat4x4f,24>,
}
@group(0) @binding(0) var surface: texture_depth_2d;
@group(0) @binding(1) var<uniform> req: Request;
@group(0) @binding(2) var<storage,read_write> votes: array<atomic<u32>>;
@group(0) @binding(3) var<storage,read> intervals: array<vec2f>;
var<workgroup> bins: array<atomic<u32>,16>;

fn tally(id:vec3u,lane:u32,occupied:bool) {
    let at = id.xy*4u;
    if occupied && all(at<req.rect.zw) {
        let p=req.rect.xy+min(at+2u,req.rect.zw-1u);
        let z=textureLoad(surface,vec2i(p),0);
        if z!=bitcast<f32>(req.control.x) {
            let uv=(vec2f(p)+0.5)/vec2f(textureDimensions(surface));
            let ndc=uv*vec2f(2.,-2.)+vec2f(-1.,1.);
            let h=vec4f(ndc,z,1.)*req.inverse;
            if abs(h.w)>1.e-8 {
                let light=(h/h.w)*req.lights[id.z];
                if light.w>0. && all(abs(light.xy)<=vec2f(light.w)) && light.z>=0. && light.z<=light.w {
                    let q=min(vec2u((light.xy/light.w*vec2f(1.,-1.)+1.)*2.),vec2u(3u));
                    atomicAdd(&bins[q.x+4u*q.y],1u);
                }
            }
        }
    }
    workgroupBarrier();
    if lane<16u {
        let n=atomicLoad(&bins[lane]);
        if n!=0u {
            let total=atomicAdd(&votes[24u+16u*id.z+lane],n)+n;
            // A deterministic lowest-ID tie break. Only these 24 words
            // leave the GPU. Zero means that no receiver requested a page.
            atomicMax(&votes[id.z],total*16u+15u-lane);
        }
    }
}

@compute @workgroup_size(8,8)
fn vote(@builtin(global_invocation_id) id:vec3u,@builtin(local_invocation_index) lane:u32) {
    tally(id,lane,true);
}

@compute @workgroup_size(8,8)
fn vote_hiz(@builtin(global_invocation_id) id:vec3u,@builtin(local_invocation_index) lane:u32,
            @builtin(workgroup_id) group:vec3u) {
    // Each aligned 8x8 group covers a 32x32 region of the exact prepass.
    // Use the nearest bound only to reject a completely clear tile.
    let tile=req.rect.xy/32u+group.xy;
    let nearest=intervals[req.control.y+tile.y*req.control.z+tile.x].x;
    tally(id,lane,nearest!=1.0);
}
