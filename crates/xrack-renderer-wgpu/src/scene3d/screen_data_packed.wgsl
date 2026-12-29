@group(0) @binding(3) var surfaces: XRACK_SCREEN_TEXTURE<u32>;
@group(0) @binding(4) var factors: XRACK_SCREEN_TEXTURE<u32>;

fn surface_at(pixel: vec2<i32>, sample: u32) -> vec4<f32> {
    return reflection_surface(textureLoad(surfaces, pixel, sample));
}

fn reflection_surface(data: vec4<u32>) -> vec4<f32> {
    let roughness = f32(data.z & 16383u) / 16383.0;
    if (data.z & 16384u) == 0u || roughness >= settings.trace.z {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(unpack_screen_normal(data.x), roughness);
}

fn response_at(pixel: vec2<i32>, sample: u32) -> vec3<f32> {
    let encoded = vec3<f32>(textureLoad(factors, pixel, sample).rgb & vec3<u32>(255u)) / 255.0;
    return encoded * encoded;
}

fn indirect_normal(pixel: vec2<i32>, sample: u32) -> vec3<f32> {
    return diffuse_normal(textureLoad(surfaces, pixel, sample));
}

fn diffuse_normal(data: vec4<u32>) -> vec3<f32> {
    if (data.z & 32768u) == 0u {
        return vec3<f32>(0.0);
    }
    return unpack_screen_normal(data.y);
}

fn compact_response(data: vec4<u32>) -> vec3<f32> {
    let encoded = vec3<f32>(vec3<u32>(data.x & 255u, data.x >> 8u, data.z & 255u)) / 255.0;
    return encoded * encoded;
}

fn full_response(data: vec4<u32>) -> vec3<f32> {
    let encoded = vec3<f32>(data.rgb >> vec3<u32>(8u)) / 255.0;
    return encoded * encoded;
}

fn diffuse_response(pixel: vec2<i32>, sample: u32) -> vec3<f32> {
    if settings.reflection.z > 0.0 {
        return compact_response(textureLoad(surfaces, pixel, sample));
    }
    return full_response(textureLoad(factors, pixel, sample));
}

fn ambient_at(pixel: vec2<i32>, sample: u32) -> vec3<f32> {
    let low = textureLoad(surfaces, pixel, sample).w;
    let data = textureLoad(factors, pixel, sample);
    let high = select(data.w, data.x, settings.reflection.z > 0.0);
    return unpack_ambient(low | (high << 16u));
}

// The last probe lane (first for diffuse-only) carries the original scene-linear color peak,
// which bounds signed additive blending into a half-float MSAA sample.
fn sample_headroom(pixel: vec2<i32>, sample: u32) -> f32 {
    let data = textureLoad(probe, pixel, sample);
    return max(65000.0 - select(data.a, data.r, settings.reflection.z > 0.0), 0.0);
}
