fn encode_srgb(linear: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(max(linear, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055,
                  linear * 12.92, linear <= vec3<f32>(0.0031308));
}

fn decode_srgb(encoded: vec3<f32>) -> vec3<f32> {
    return select(pow(max((encoded + 0.055) / 1.055, vec3<f32>(0.0)), vec3<f32>(2.4)),
                  encoded / 12.92, encoded <= vec3<f32>(0.04045));
}

fn ordered_dither(position: vec2<f32>) -> f32 {
    let tile = vec2<u32>(position) % vec2<u32>(4u);
    // Interleave the two bits of each axis in the 4 x 4 Bayer pattern.
    let diagonal = tile.x ^ tile.y;
    let threshold = ((diagonal & 1u) << 3u) | ((tile.y & 1u) << 2u)
        | (diagonal & 2u) | (tile.y >> 1u);
    return ((f32(threshold) + 0.5) / 16.0 - 0.5) / 255.0;
}

fn dither_display_rgb(
    encoded: vec3<f32>, alpha: f32, position: vec2<f32>, enabled: bool,
) -> vec3<f32> {
    if enabled {
        let noise = ordered_dither(position) * alpha;
        return clamp(encoded + vec3<f32>(noise), vec3<f32>(0.0), vec3<f32>(alpha));
    }
    return encoded;
}
