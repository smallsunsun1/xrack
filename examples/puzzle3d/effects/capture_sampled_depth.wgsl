fn scene_effect(uv: vec2<f32>) -> vec4<f32> {
    let color = scene_buffer_color(0u, uv);
    let point = scene_buffer_world_position(1u, uv);
    if !scene_has_buffer(2u) || !scene_has_buffer(3u) || !scene_has_buffer(4u) || !scene_has_buffer(5u) {
        return vec4(1.0, 0.0, 1.0, 1.0);
    }
    let normal = scene_buffer_color(2u, uv);
    let base = scene_buffer_color(3u, uv);
    let tag = scene_buffer_color(4u, uv).r;
    let occlusion = scene_buffer_color(5u, uv).a;
    // Blue marks a disagreement between color coverage and the resolved surface.
    if !point.valid {
        let covered = color.r + color.g > 0.01 || normal.z > 0.01 || base.r + base.g + tag + occlusion > 0.01;
        return vec4(color.r, 0.0, select(0.0, 1.0, covered), 1.0);
    }
    let near = point.position.z > 0.5;
    let near_data = abs(normal.x) > 0.14 && base.r > 0.9 && abs(tag - 0.75) < 0.01;
    let far_data = abs(normal.x) < 0.03 && base.g > 0.9 && abs(tag - 0.25) < 0.01;
    let correct = normal.z > 0.9 && occlusion > 0.99 && select(far_data && color.r <= 0.01, near_data, near);
    return vec4(color.r, select(0.25, 1.0, near), select(1.0, 0.0, correct), 1.0);
}
