fn scene_effect(uv: vec2<f32>) -> vec4<f32> {
    if scene_has_buffer(0u) && uv.x >= 0.5 {
        return scene_buffer_color(0u, vec2(uv.x * 2.0 - 1.0, uv.y));
    }

    let frame = scene_effect_frame();
    let elapsed = scene_effect_time();
    let delta = scene_effect_delta_time();
    let valid = select(elapsed >= delta && delta > 0.0,
        elapsed == 0.0 && delta == 0.0, frame == 0u);
    let level = 0.08 + f32(frame % 8u) * 0.095;
    return select(vec4(0.95, 0.0, 0.05, 1.0), vec4(level, 0.34, 0.64, 1.0), valid);
}
