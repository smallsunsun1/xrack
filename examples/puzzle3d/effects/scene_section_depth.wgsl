fn scene_effect(uv: vec2<f32>) -> vec4<f32> {
    if uv.y >= 0.1 {
        return scene_color(uv);
    }
    // The strip visualizes valid depth from the alternate camera.
    let hit = scene_buffer_world_position(0u, vec2(uv.x, 0.3));
    return select(vec4(0.48, 0.15, 0.4, 1.0), vec4(0.04, 0.68, 0.25, 1.0), hit.valid);
}
