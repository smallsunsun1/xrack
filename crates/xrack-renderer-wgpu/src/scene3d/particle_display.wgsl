// The final image uses the unjittered camera. Transform only the lookup
// into the depth buffer's pixel coordinates and retain MSAA edge coverage.
struct ParticleDisplay {
    inverse_size_and_jitter: vec4f,
    reversed: vec4f,
}
@group(1) @binding(0) var display_depth: DEPTH_TYPE;
@group(1) @binding(1) var<uniform> display_info: ParticleDisplay;

fn display_coverage(position: vec4f) -> f32 {
    let size = textureDimensions(display_depth);
    let mapping = display_info.inverse_size_and_jitter;
    let raster = position.xy * mapping.xy * vec2f(size) + mapping.zw;
    let at = clamp(vec2i(floor(raster)), vec2i(0), vec2i(size) - 1);
    let samples = SAMPLE_COUNT;
    var covered = 0u;
    for (var i = 0u; i < samples; i++) {
        let z = textureLoad(display_depth, at, i32(i));
        let front = select((position.z < z), (position.z > z), display_info.reversed.x != 0.);
        covered += u32(front);
    }
    return f32(covered) / f32(samples);
}
