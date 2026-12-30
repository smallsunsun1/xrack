// The destination is sampled before this draw. The fixed-function
// premultiplied blend still supplies the uncovered destination term.
@group(0) @binding(9) var backdrop:texture_2d<f32>;
@group(0) @binding(10) var diffuse_backdrop:texture_2d<f32>;
fn display_value(v:vec3f)->vec3f{
    let s=clamp(v,vec3f(0.),vec3f(1.));
    return select(12.92*s,1.055*pow(s,vec3f(1./2.4))-.055,s>vec3f(.0031308));
}
fn over(src:vec4f,dst:vec4f)->vec4f{
    let a=display_value(src.rgb/max(src.a,1e-7));
    let b=display_value(dst.rgb/max(dst.a,1e-7));
    let c=DOC_OP;
    let rgb=mix(src.rgb,albedo_linear(c)*src.a,clamp(dst.a,0.,1.));
    return vec4f(rgb,src.a);
}
