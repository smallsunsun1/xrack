// Vary the optical response independently of geometry, pigment and lighting.
fn scene_material(input: XrMaterialInput, surface: XrMaterialSurface) -> XrMaterialSurface {
    let controls = input.parameters;
    if controls.x > 0. {
        material_subsurface(controls.x, controls.y);
    } else {
        let angle=controls.z;
        material_hair(vec3f(sin(angle),cos(angle),0.),-controls.x);
    }
    return surface;
}
