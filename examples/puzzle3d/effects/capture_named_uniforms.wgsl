struct CaptureAugmentUniforms {
    gain: f32,
    tint: vec4<f32>,
    steps: u32,
    apply_gain: bool,
    bias: vec3<f32>,
}

@id(5) override EXPOSURE: f32 = 1.0;

fn scene_capture_output_shade(input: XrMaterialInput, surface: XrMaterialSurface) -> vec4<f32> {
    let values = capture_augment_uniforms();
    return vec4(
        select(0.0, values.gain * EXPOSURE, values.apply_gain),
        values.tint.g,
        f32(values.steps) * 0.125 + values.bias.z,
        1.0,
    );
}
