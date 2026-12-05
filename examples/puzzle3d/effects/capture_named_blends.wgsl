fn scene_capture_output_weight(input: XrMaterialInput, surface: XrMaterialSurface) -> vec4<f32> {
    return vec4(surface.base_color.r, 0.0, 0.0, 1.0);
}

fn scene_capture_output_mask(input: XrMaterialInput, surface: XrMaterialSurface) -> vec4<f32> {
    return vec4(surface.base_color.g, 0.0, 0.0, 1.0);
}
