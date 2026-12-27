const MULTISAMPLED_SURFACES: bool = true;
@group(0) @binding(2) var depth_buffer: texture_depth_multisampled_2d;
@group(0) @binding(5) var probe: texture_multisampled_2d<f32>;
@group(0) @binding(7) var<storage, read> opaque_depth: array<f32>;

fn scene_depth(pixel: vec2<i32>) -> f32 {
    return opaque_depth[u32(pixel.y) * u32(settings.extents.x) + u32(pixel.x)];
}

fn sample_depth(pixel: vec2<i32>, sample: u32) -> f32 {
    return textureLoad(depth_buffer, pixel, sample);
}

fn nearest_sample(pixel: vec2<i32>) -> u32 {
    // Screen rays query both the receiver and every contributing source.
    // Let the four independent reads overlap. Strict comparisons keep the
    // first covered sample on ties for both forward and reversed depth.
    if textureNumSamples(depth_buffer) == 4u {
        let z0 = sample_depth(pixel, 0u);
        let z1 = sample_depth(pixel, 1u);
        let z2 = sample_depth(pixel, 2u);
        let z3 = sample_depth(pixel, 3u);
        let first = nearer_clip_depth(z1, z0);
        let second = nearer_clip_depth(z3, z2);
        let last_pair = nearer_clip_depth(select(z2, z3, second), select(z0, z1, first));
        return select(select(0u, 1u, first), select(2u, 3u, second), last_pair);
    }
    var nearest = 0u;
    var depth = sample_depth(pixel, 0u);
    for (var sample = 1u; sample < textureNumSamples(depth_buffer); sample += 1u) {
        let z = sample_depth(pixel, sample);
        if nearer_clip_depth(z, depth) {
            nearest = sample;
            depth = z;
        }
    }
    return nearest;
}

fn probe_at(pixel: vec2<i32>, sample: u32) -> vec3<f32> {
    return textureLoad(probe, pixel, sample).rgb;
}
