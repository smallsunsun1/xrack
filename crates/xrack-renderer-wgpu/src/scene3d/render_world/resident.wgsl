struct Transform { clip:mat4x4f, model:array<vec4f,3>, screen:vec4u, scissor:vec4f }
@group(0) @binding(0) var<uniform> data:Transform;
// MeshVertex is 14 scalar words. Read the exact position and vertex
// remap consumed by the native material pipeline (including packed u16).
@group(0) @binding(1) var<storage,read> source:array<f32>;
@group(0) @binding(2) var<storage,read> remap:array<u32>;
fn block_count()->u32{return (data.screen.z+95u)/96u;}
fn block_size(block:u32)->u32{return min(96u,data.screen.z-block*96u);}
fn target_size()->vec2f{return vec2f(data.screen.xy);}
fn scissor_bounds()->vec4f{return data.scissor;}
@group(0) @binding(9) var<storage,read> pyramid:array<vec2f>;
fn depth_extent()->vec2u{return data.screen.xy;}
fn one_sample()->bool{return (data.screen.w&3u)!=0u && (data.screen.w&16u)==0u;}
fn hidden(lo:vec3f,hi:vec3f)->bool{
    if (data.screen.w&3u)<2u || lo.z<=0. || hi.z>=1. {return false;}
    let z=select(lo.z,1.-hi.z,(data.screen.w&3u)==3u);
    return z>depth_bounds(lo.xy,hi.xy).y+0.00002;
}
fn clip_vertex(block:u32,k:u32)->vec4f {
    let start=14u*color_index(block,k);
    let v=vec4f(source[start],source[start+1u],source[start+2u],1.);
    return vec4f(dot(data.model[0],v),dot(data.model[1],v),dot(data.model[2],v),1.)*data.clip;
}
fn color_index(block:u32,k:u32)->u32{
    let i=96u*block+k;
    let format=(data.screen.w>>2u)&3u;
    if format==1u{return (remap[i>>1u]>>((i&1u)*16u))&65535u;}
    if format==2u{return remap[i];}
    return i;
}
fn cover(i:u32,p:vec2u,bary:vec3f,z:f32)->u32{return 1u;}
