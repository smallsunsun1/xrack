struct XrEffectVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) source_uv: vec2<f32>,
    @location(1) tint: vec3<f32>,
    @location(2) @interpolate(flat) camera_available: u32,
}

fn scene_effect_vertex(position: vec4<f32>, uv: vec2<f32>) -> XrEffectVertex {
    let eye_offset = scene_view_matrix()[3].x * 0.18;
    let has_camera = scene_has_camera() && scene_input_size().x > 0.0;
    let moved = vec4(position.x * 0.62 + scene_effect_parameters().x + eye_offset,
        position.y * 0.75, position.z, position.w);
    let tint = mix(vec3(0.04, 0.10, 0.78), vec3(0.82, 0.15, 0.04), uv.x);
    return XrEffectVertex(moved, vec2(1.0 - uv.x, uv.y), tint, u32(has_camera));
}

fn scene_effect(vertex: XrEffectVertex) -> vec4<f32> {
    if vertex.camera_available == 0u {
        return vec4(1.0, 0.0, 1.0, 1.0);
    }
    let surface = scene_color(vertex.source_uv);
    return vec4(mix(surface.rgb, vertex.tint, 0.72), 1.0);
}
