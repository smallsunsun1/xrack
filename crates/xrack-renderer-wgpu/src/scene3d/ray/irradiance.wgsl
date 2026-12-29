// The built-in denoiser stores irradiance relative to a bounded diffuse
// albedo. Apply exactly the same scale at accumulation and reconstruction.
// Leave highlights on metals unscaled. Dark dielectrics retain a floor so
// division cannot magnify noise without bound. Negative alpha encodes an
// optical profile, so clamp the metalness before computing the scale.
fn pt_signal_gain(m:vec4f)->vec3f {
    return mix(vec3f(1.),clamp(m.rgb,vec3f(.08),vec3f(1.)),.8*(1.-clamp(m.a,0.,1.)));
}
fn pt_filter_surface(at:vec2i)->vec4f {
    if (u32(u.options.w)&1u)==0u {return vec4f(1.);}
    let dims=vec2i(textureDimensions(path_base));
    let uv=(vec2f(at)+.5)*u.viewport.z/u.viewport.xy;
    let pixel=min(vec2i(uv*vec2f(dims)),dims-1);
    return textureLoad(path_base,pixel,0);
}
