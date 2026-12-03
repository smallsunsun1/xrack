fn scene_material(input: XrMaterialInput, surface: XrMaterialSurface) -> XrMaterialSurface {
    var reflected = surface;
    let sample = material_texture_project(0u, input.world_position);
    if sample.valid {
        reflected.base_color = material_texture(0u, sample.uv).rgb;
    }
    return reflected;
}
