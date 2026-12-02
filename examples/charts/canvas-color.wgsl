struct EffectUniforms {
    enabled: bool,
    mix_amount: f32,
    tint: vec4<f32>,
}

fn shade(uv: vec2<f32>, frame: vec4<f32>) -> vec4<f32> {
    let uniforms = effect_uniforms();
    if uniforms.enabled {
        return mix(sample_source(uv), sample_texture(1u, uv), uniforms.mix_amount) * uniforms.tint;
    }
    if any(source_size() != vec2<u32>(16u, 16u)) || frame.x < 16.0 {
        return vec4(0.0);
    }
    let color = sample_source(uv);
    return vec4(color.b, color.r, color.g, color.a);
}
