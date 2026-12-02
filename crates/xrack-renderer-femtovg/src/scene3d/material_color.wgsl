fn srgb_to_linear(color: vec3<f32>) -> vec3<f32> {
    return select(color / 12.92, pow((color + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4)), color > vec3<f32>(0.04045));
}

// Blend mode 2 takes opacity from the instance and tests the underlying
// material's mask separately. The other modes use the combined coverage.
fn material_coverage(mode: f32, surface_alpha: f32, tint_alpha: f32, opacity: f32, fades: bool) -> vec2<f32> {
    let coverage = surface_alpha * tint_alpha;
    let alpha = select(coverage, tint_alpha, mode > 1.5);
    let solid_fade = mode < 0.5 && fades;
    let blend_alpha = select(alpha, 1.0, solid_fade) * opacity;
    return vec2(blend_alpha, select(coverage, surface_alpha, mode > 1.5));
}
