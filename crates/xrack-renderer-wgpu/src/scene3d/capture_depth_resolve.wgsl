@group(0) @binding(0) var depth_samples: texture_multisampled_2d<f32>;
override reverse_depth: bool = false;

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4(2.0 * uv.x - 1.0, 1.0 - 2.0 * uv.y, 0.0, 1.0);
}

fn nearest_sample(pixel: vec2<i32>) -> i32 {
    // Negative values encode the exact clear depth. If every sample is clear,
    // sample zero supplies the clear or retained values of the other outputs.
    var best = 0;
    var nearest = textureLoad(depth_samples, pixel, best).r;
    for (var sample = 1u; sample < textureNumSamples(depth_samples); sample += 1u) {
        let depth = textureLoad(depth_samples, pixel, i32(sample)).r;
        let nearer = select((depth < nearest), (depth > nearest), reverse_depth);
        if depth >= 0.0 && (nearest < 0.0 || nearer) {
            best = i32(sample);
            nearest = depth;
        }
    }
    return best;
}
