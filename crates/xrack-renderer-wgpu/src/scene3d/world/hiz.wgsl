// A packed pyramid starts at half resolution. Each cell is the nearest and farthest
// depth in its footprint, normalized to 0 near, 1 far, including clear texels.
struct Mip { size:vec2u, read:u32, write:u32, reverse:u32, pad0:u32, pad1:u32, pad2:u32 }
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
@compute @workgroup_size(8,8)
fn seed(@builtin(global_invocation_id) id:vec3u){
    let size=(info.size+1u)/2u;
    if any(id.xy>=size){return;}
    let p=id.xy*2u;
    depths[id.y*size.x+id.x]=combine(combine(source(p),source(p+vec2u(1,0))),combine(source(p+vec2u(0,1)),source(p+vec2u(1,1))));
}
@compute @workgroup_size(8,8)
fn reduce_depth(@builtin(global_invocation_id) id:vec3u){
    let size=(info.size+1u)/2u;
    if any(id.xy>=size){return;}
    let p=id.xy*2u;
    depths[info.write+id.y*size.x+id.x]=combine(combine(previous(p),previous(p+vec2u(1,0))),combine(previous(p+vec2u(0,1)),previous(p+vec2u(1,1))));
}
