fn scene_effect(uv: vec2<f32>) -> vec4<f32> {
    let position = scene_buffer_world_position(0u, uv);
    return select(vec4(0.0, 0.0, 0.0, 1.0), scene_color(uv), position.valid);
}
