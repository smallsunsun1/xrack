fn scene_effect(uv: vec2<f32>) -> vec4<f32> {
    let capture_uv = vec2(fract(uv.x * 2.0), uv.y);
    if uv.x < 0.5 {
        return scene_buffer_color(0u, capture_uv);
    }
    let surface = scene_buffer_world_position(2u, capture_uv);
    if surface.valid && scene_buffer_color(3u, capture_uv).z > 0.9 {
        return vec4(scene_buffer_color(1u, capture_uv).rgb, 1.0);
    }
    return scene_color(uv);
}
