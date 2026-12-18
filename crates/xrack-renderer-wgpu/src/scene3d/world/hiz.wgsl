// A packed pyramid starts at half resolution. Each cell is the nearest and farthest
// depth in its footprint, normalized to 0 near, 1 far, including clear texels.
struct Mip { size:vec2u, read:u32, write:u32, reverse:u32, levels:u32, pad1:u32, pad2:u32 }
@group(0) @binding(0) var<uniform> info:Mip;
@group(0) @binding(1) var<storage,read_write> depths:array<vec2f>;
@group(0) @binding(2) var attachment:texture_depth_2d;
fn combine(a:vec2f,b:vec2f)->vec2f{return vec2f(min(a.x,b.x),max(a.y,b.y));}
fn source(p:vec2u)->vec2f {
    let d=textureLoad(attachment,vec2i(min(p,info.size-1u)),0);
    return vec2f(select(d,1.-d,info.reverse!=0u));
}
fn previous(p:vec2u)->vec2f {
    let q=min(p,info.size-1u);
    return depths[info.read+q.y*info.size.x+q.x];
}
// The workgroup owns an aligned 8x8 tile of first-level intervals. At
// each step one invocation per 2x2 cell merges its four children. Only
// the top-left child is overwritten and all reads are within the tile.
// Edge lanes replicate the final texel, as in the single-level kernels.
var<workgroup> tile: array<vec2f, 64>;
fn store_levels(id:vec2u, lane:u32, value:vec2f) {
    var size = (info.size + 1u) / 2u;
    var offset = info.write;
    if all(id < size) {
        depths[offset + id.y * size.x + id.x] = value;
    }
    if info.levels <= 1u { return; }
    tile[lane] = value;
    for (var step=1u; step<info.levels; step+=1u) {
        workgroupBarrier();
        offset += size.x * size.y;
        size = (size + 1u) / 2u;
        let stride = 1u << (step - 1u);
        let mask = (stride << 1u) - 1u;
        if ((id.x | id.y) & mask) == 0u {
            let other = lane + 8u * stride;
            let pair = combine(combine(tile[lane], tile[lane + stride]),
                               combine(tile[other], tile[other + stride]));
            tile[lane] = pair;
            let pos = id / (stride * 2u);
            if all(pos < size) {
                depths[offset + pos.y * size.x + pos.x] = pair;
            }
        }
    }
}
@compute @workgroup_size(8,8)
fn seed(@builtin(global_invocation_id) id:vec3u,@builtin(local_invocation_index) lane:u32){
    let p = min(id.xy * 2u, info.size - 1u);
    store_levels(id.xy, lane, combine(combine(source(p),source(p+vec2u(1,0))),
                                      combine(source(p+vec2u(0,1)),source(p+vec2u(1,1)))));
}
@compute @workgroup_size(8,8)
fn reduce_depth(@builtin(global_invocation_id) id:vec3u,@builtin(local_invocation_index) lane:u32){
    let p = min(id.xy * 2u, info.size - 1u);
    store_levels(id.xy, lane, combine(combine(previous(p),previous(p+vec2u(1,0))),
                                      combine(previous(p+vec2u(0,1)),previous(p+vec2u(1,1)))));
}

// The scene prepass can be multisampled. Every sample participates,
// including cleared background on a silhouette. One covered sample alone
// must never be allowed to hide a triangle in the color pass.
@group(0) @binding(3) var scene_ms:texture_depth_multisampled_2d;
fn source_ms(p:vec2u)->vec2f {
    let pixel=vec2i(min(p,info.size-1u));
    var result=vec2f(1.,0.);
    for(var i=0u;i<textureNumSamples(scene_ms);i+=1u){
        let z=textureLoad(scene_ms,pixel,i32(i));
        result=combine(result,vec2f(select(z,1.-z,info.reverse!=0u)));
    }
    return result;
}
@compute @workgroup_size(8,8)
fn seed_ms(@builtin(global_invocation_id) id:vec3u,@builtin(local_invocation_index) lane:u32){
    let p=min(id.xy*2u,info.size-1u);
    store_levels(id.xy,lane,combine(combine(source_ms(p),source_ms(p+vec2u(1,0))),
                                    combine(source_ms(p+vec2u(0,1)),source_ms(p+vec2u(1,1)))));
}
