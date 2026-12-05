fn scene_capture_output_surface_tag(input: XrMaterialInput, surface: XrMaterialSurface) -> vec4<f32> {
    return vec4(0.25 + 0.5 * surface.base_color.r, 0.0, 0.0, 1.0);
}
