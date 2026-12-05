fn scene_capture_augment(
    input: XrMaterialInput, surface: XrMaterialSurface, index: u32,
) -> vec4<f32> {
    let source = capture_augment_texture(0u, vec2(0.5));
    return vec4(0.0, surface.base_color.g, source.b * capture_augment_parameters().x, 1.0);
}
