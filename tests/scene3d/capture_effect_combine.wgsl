fn scene_effect(uv: vec2<f32>) -> vec4<f32> {
    let point = scene_buffer_world_position(1u, uv);
    let gate = scene_buffer_color(2u, uv);
    if point.valid && gate.g > 0.5 {
        return scene_buffer_color(0u, uv).gbra;
    }
    return vec4(0.0);
}
