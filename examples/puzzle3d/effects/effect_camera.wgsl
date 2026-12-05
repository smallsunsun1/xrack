fn scene_effect(uv: vec2<f32>) -> vec4<f32> {
    if scene_has_buffer(0u) && uv.x >= 0.5 {
        return scene_buffer_color(0u, vec2(uv.x * 2.0 - 1.0, uv.y));
    }

    let world = vec4(0.0, 0.0, 0.0, 1.0);
    let view = scene_view_matrix() * world;
    let clip = scene_projection_matrix() * view;
    let restored = scene_inverse_projection_matrix() * clip;
    let expected = scene_effect_parameters();
    let valid = scene_has_camera()
        && all(abs(view.xyz - vec3(-expected.x, 0.0, -expected.y)) < vec3(0.001))
        && all(abs(restored - view) < vec4(0.001))
        && abs(clip.w - expected.z) < 0.001;
    if uv.y < 0.045 {
        return select(vec4(0.8, 0.0, 0.0, 1.0), vec4(0.0, 0.75, 0.0, 1.0), valid);
    }

    let anchor = clip.xy / clip.w * vec2(0.5, -0.5) + vec2(0.5);
    let pixels = abs(uv - anchor) * scene_size();
    if (pixels.x < 1.0 && pixels.y < 9.0) || (pixels.y < 1.0 && pixels.x < 9.0) {
        return vec4(0.0, 0.9, 1.0, 1.0);
    }
    return scene_color(uv);
}
