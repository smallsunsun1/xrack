@group(0) @binding(0) var scene_color: texture_2d<f32>;
@group(0) @binding(1) var<uniform> output_size: vec2<u32>;

@vertex
fn vertex(@builtin(vertex_index) id: u32) -> @builtin(position) vec4<f32> {
    let x = f32((id << 1u) & 2u);
    let y = f32(id & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

fn area(position: vec4<f32>) -> vec4<f32> {
    let output_pixel = vec2<u32>(position.xy);
    let input_size = textureDimensions(scene_color);
    if all(input_size == output_size * 2u) {
        let p = vec2<i32>(output_pixel * 2u);
        return 0.25 * (textureLoad(scene_color, p, 0)
            + textureLoad(scene_color, p + vec2<i32>(1, 0), 0)
            + textureLoad(scene_color, p + vec2<i32>(0, 1), 0)
            + textureLoad(scene_color, p + vec2<i32>(1, 1), 0));
    }

    // In these integer coordinates each source texel has extent output_size
    // while each destination pixel has extent input_size.
    let start = output_pixel * input_size;
    let end = start + input_size;
    let first = start / output_size;
    let last = (end - 1u) / output_size;
    var sum = vec4<f32>(0.0);
    for (var y = first.y; y <= last.y; y++) {
        let weight_y = min(end.y, (y + 1u) * output_size.y) - max(start.y, y * output_size.y);
        for (var x = first.x; x <= last.x; x++) {
            let weight_x = min(end.x, (x + 1u) * output_size.x) - max(start.x, x * output_size.x);
            sum += textureLoad(scene_color, vec2<i32>(i32(x), i32(y)), 0) * f32(weight_x * weight_y);
        }
    }
    return sum / (f32(input_size.x) * f32(input_size.y));
}


@fragment
fn fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return area(position);
}

// The Metal color attachment truncates positive normalized half-floats.
// Clamp only after averaging. Values outside [0,1] map to endpoints.
fn truncated_half(value: vec3f) -> vec3f {
    let v=clamp(value,vec3f(0.),vec3f(1.));
    let normal=bitcast<vec3f>(bitcast<vec3u>(v)&vec3u(0xffffe000u));
    return select(normal,floor(v*16777216.)/16777216.,v<vec3f(0.00006103515625));
}
// Preserve the intermediate rgba16float rounding before the sRGB store.
// Clamping each original sample before averaging would lose highlights.
@fragment
fn area_display(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let rgba = area(position);
    return vec4f(truncated_half(rgba.rgb),1.);
}

@fragment
fn decode_item(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let texel = textureLoad(scene_color, vec2<i32>(position.xy), 0);
    let encoded = clamp(texel.rgb / max(texel.a, 1e-6), vec3<f32>(0.0), vec3<f32>(1.0));
    let linear = select(encoded / 12.92, pow((encoded + 0.055) / 1.055, vec3<f32>(2.4)),
                        encoded > vec3<f32>(0.04045));
    // The sRGB target preserves precision when it stores premultiplied radiance.
    return vec4<f32>(linear * texel.a, texel.a);
}

@fragment
fn viewport_display(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let texel = textureLoad(scene_color, vec2<i32>(position.xy), 0);
    let alpha = clamp(texel.a, 0.0, 1.0);
    let linear = clamp(texel.rgb / max(alpha, 1e-6), vec3<f32>(0.0), vec3<f32>(1.0));
    let encoded = select(12.92 * linear, 1.055 * pow(linear, vec3<f32>(1.0 / 2.4)) - 0.055,
                         linear > vec3<f32>(0.0031308)) * alpha;
    return vec4<f32>(encoded, alpha);
}

@fragment
fn capture_depth(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let depth = textureLoad(scene_color, vec2<i32>(position.xy), 0).r;
    return vec4<f32>(vec3<f32>(depth), 1.0);
}

// Only numeric previews cross this RGBA8 boundary. Choose a byte
// explicitly so masks at exactly 0.5 display as 128 across backends.
// Material sampling still reads the original high-precision attachment.
fn capture_display_bytes(value: vec3f) -> vec4f {
    let bytes = floor(saturate(value) * 255.0 + 0.5);
    return vec4f(bytes / 255.0, 1.0);
}

@fragment
fn capture_data_display(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let value = textureLoad(scene_color, vec2<i32>(position.xy), 0).rgb;
    return capture_display_bytes(value);
}

@fragment
fn capture_normal_display(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let normal = textureLoad(scene_color, vec2<i32>(position.xy), 0).rgb;
    return capture_display_bytes(normal * 0.5 + vec3(0.5));
}
