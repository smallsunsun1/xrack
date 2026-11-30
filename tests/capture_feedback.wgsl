fn scene_effect(uv: vec2<f32>) -> vec4<f32> {
    let previous = scene_buffer_color(0u, uv);
    return vec4(min(previous.r + 0.125, 1.0), 0.0, 0.0, 1.0);
}
