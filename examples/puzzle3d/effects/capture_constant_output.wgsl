@id(17) override PASS_GREEN: f32 = 0.0;
override PASS_BLUE: bool = false;

fn scene_capture_output_shade(input: XrMaterialInput, surface: XrMaterialSurface) -> vec4<f32> {
    return vec4(surface.base_color.r, f32(PASS_GREEN), select(0.125, 0.5, PASS_BLUE), 1.0);
}
