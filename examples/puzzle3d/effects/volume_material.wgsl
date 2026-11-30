fn scene_material(input: XrMaterialInput, surface: XrMaterialSurface) -> XrMaterialSurface {
    var result = surface;
    if material_has_volume(0u) && material_volume_size(0u).z > 0u {
        var coordinates = input.parameters;
        let lod = max(-coordinates.x, 0.0);
        if lod > 0.0 { coordinates.x = 0.75; }
        let sampled = material_volume_lod(0u, coordinates, lod);
        result.base_color = sampled.rgb * sampled.a;
    } else {
        result.base_color = material_texture(1u, vec2(0.35, 0.5)).rgb;
    }
    return result;
}
