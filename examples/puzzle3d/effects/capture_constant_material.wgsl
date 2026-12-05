@id(17) override MATERIAL_RED: i32 = 0;
override SHIFT: f32 = 0.0;
override MATERIAL_ENABLED: bool = false;

fn scene_vertex(input: XrVertexInput) -> vec3<f32> {
    return input.position + vec3(f32(SHIFT), 0.0, 0.0);
}

fn scene_material(input: XrMaterialInput, surface: XrMaterialSurface) -> XrMaterialSurface {
    var result = surface;
    result.base_color = vec3(select(0.0, f32(MATERIAL_RED) * 0.25, MATERIAL_ENABLED), 0.0, 0.0);
    return result;
}
