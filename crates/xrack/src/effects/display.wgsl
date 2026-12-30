// The compositor expects premultiplied display RGB on its unorm canvas.
// Blend layers in linear space and convert the combined color exactly once.
@group(0) @binding(0) var canvas:texture_2d<f32>;
@vertex fn vertex(@builtin(vertex_index) i:u32)->@builtin(position)vec4f{
    let uv=vec2f(f32((i<<1u)&2u),f32(i&2u));
    return vec4f(uv*2.-1.,0.,1.);
}
@fragment fn resolve(@builtin(position)p:vec4f)->@location(0)vec4f{
    let pixel=textureLoad(canvas,vec2i(p.xy),0);
    let a=clamp(pixel.a,0.,1.);
    if a<=0.{return vec4f(0.);}
    let c=clamp(pixel.rgb/a,vec3f(0.),vec3f(1.));
    let srgb=select(c*12.92,1.055*pow(c,vec3f(1./2.4))-0.055,c>vec3f(0.0031308));
    return vec4f(srgb*a,a);
}
