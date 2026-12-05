struct EffectUniforms {
    tint: vec4<f32>,
    gain: f32,
    enabled: bool,
    lift: i32,
    displacement: vec3<f32>,
    missing: f32,
}

struct XrEffectVertex {
    @builtin(position) position: vec4<f32>,
}

fn scene_effect_vertex(position: vec4<f32>, uv: vec2<f32>) -> XrEffectVertex {
    let settings = effect_uniforms();
    let xy = position.xy * vec2(0.72, 0.74) + settings.displacement.xy;
    return XrEffectVertex(vec4(xy, position.z, position.w));
}

fn scene_effect(vertex: XrEffectVertex) -> vec4<f32> {
    let settings = effect_uniforms();
    if !settings.enabled {
        return vec4(0.08, 0.23, 0.45, 1.0);
    }
    let lift = vec3(f32(settings.lift) / 32.0, settings.missing, settings.displacement.z);
    return vec4(settings.tint.rgb * settings.gain + lift, settings.tint.a);
}
