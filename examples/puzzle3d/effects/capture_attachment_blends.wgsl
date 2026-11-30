fn scene_effect(uv: vec2<f32>) -> vec4<f32> {
    let base = scene_buffer_color(0u, uv);
    let color = scene_buffer_color(1u, uv);
    let normal = scene_buffer_color(2u, uv);
    return vec4(base.r, color.b, max(normal.z, 0.0), 1.0);
}
