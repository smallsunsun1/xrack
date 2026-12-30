@group(0) @binding(0) var artwork:texture_2d<f32>;
@vertex fn vertex(@builtin(vertex_index) i:u32)->@builtin(position)vec4f{
    let uv=vec2f(f32((i<<1u)&2u),f32(i&2u));
    return vec4f(uv*2.-1.,0.,1.);
}
@fragment fn resolve(@builtin(position) p:vec4f)->@location(0)vec4f{
    return textureLoad(artwork,vec2i(p.xy),0);
}
