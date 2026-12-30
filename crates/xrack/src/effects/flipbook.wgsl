// A six-vertex billboard. This playback path has no storage or compute stage.
struct Projection {
    center:vec4f, offset_scale:vec4f, uv0:vec4f, uv1:vec4f, depth:vec4f,
}
@group(0) @binding(0) var<uniform> params:Projection;
@group(0) @binding(1) var sheet:texture_2d<f32>;
@group(0) @binding(2) var filtering:sampler;
// DEPTH
struct Raster { @builtin(position) p:vec4f, @location(0) uv:vec2f }
@vertex fn vertex_main(@builtin(vertex_index) id:u32)->Raster{
    let corners=array<vec2f,6>(vec2f(0.,0.),vec2f(1.,0.),vec2f(0.,1.),vec2f(0.,1.),vec2f(1.,0.),vec2f(1.,1.));
    let t=corners[id];
    let xy=params.offset_scale.xy+params.offset_scale.zw*t;
    return Raster(params.center+vec4f(xy,0.,0.),params.uv0.xy+params.uv0.zw*t.x+params.uv1.xy*t.y);
}
@fragment fn fragment_main(v:Raster)->@location(0) vec4f {
    let c=textureSample(sheet,filtering,v.uv);
    var visibility=1.;
    // VISIBILITY
    return vec4f(c.rgb*c.a*params.uv1.z,c.a)*visibility;
}
