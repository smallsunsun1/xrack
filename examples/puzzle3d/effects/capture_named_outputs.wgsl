fn scene_capture_output_mask(input: XrMaterialInput, surface: XrMaterialSurface) -> vec4<f32> {
    return vec4(0.5, 0.0, 0.0, 1.0);
}

fn scene_capture_output_quality(input: XrMaterialInput, surface: XrMaterialSurface) -> vec4<f32> {
    return vec4(0.75, 0.0, 0.0, 1.0);
}

fn scene_capture_output_peak(input: XrMaterialInput, surface: XrMaterialSurface) -> vec4<f32> {
    return vec4(98304.0, 0.0, 0.0, 1.0);
}

fn scene_capture_output_filtered(input: XrMaterialInput, surface: XrMaterialSurface) -> vec4<f32> {
    let sampled = capture_augment_texture(0u, vec2(0.5)).r;
    return vec4(select(0.0, sampled * 0.5, capture_augment_has_texture(0u)), 0.0, 0.0, 1.0);
}

fn scene_capture_output_beauty(input: XrMaterialInput, surface: XrMaterialSurface) -> vec4<f32> {
    return vec4(0.25, 0.5, 0.0, 1.0);
}
