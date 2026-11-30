fn scene_effect(uv: vec2<f32>) -> vec4<f32> {
    let point = scene_buffer_world_position(0u, uv);
    if point.valid {
        return vec4(0.0, 1.0, 0.0, 1.0);
    }
    return vec4(0.0, 0.0, 0.0, 1.0);
}
