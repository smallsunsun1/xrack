fn scene_effect(uv: vec2<f32>) -> vec4<f32> {
    if uv.y >= 0.08 {
        return scene_color(uv);
    }
    let hit = scene_buffer_world_position(0u, vec2(uv.x, 0.5));
    if !hit.valid {
        return vec4(0.39, 0.09, 0.32, 1.0);
    }
    return select(vec4(0.07, 0.28, 0.65, 1.0), vec4(0.12, 0.7, 0.24, 1.0), hit.position.z > 0.2);
}
