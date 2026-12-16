// The scalar curve can be selected for XRS compilation, or left as WGSL.
fn warm_curve(x: f32) -> f32 {
    let c = max(x, 0.0);
    return min(1.0, c + 0.12 * (c * c) / (1.0 + c * c));
}

// Receives display RGB after the LUT, before output encoding.
fn xrs_grade(color: vec4f) -> vec4f {
    if color.a == 0.0 {
        return color;
    }
    return vec4f(warm_curve(color.r), color.g, color.b * 0.92, color.a);
}
