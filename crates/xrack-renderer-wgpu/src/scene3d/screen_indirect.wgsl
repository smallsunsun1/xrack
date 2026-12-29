@group(0) @binding(9) var indirect_light: texture_2d<f32>;
@group(0) @binding(10) var indirect_guides: texture_2d<f32>;
@group(0) @binding(11) var indirect_bounce: texture_2d<f32>;

struct Hemisphere {
    tangent: vec3<f32>,
    bitangent: vec3<f32>,
    normal: vec3<f32>,
    rotation: f32,
}

fn hemisphere(n: vec3<f32>, position: vec2<f32>) -> Hemisphere {
    let reference = select(vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, 1.0, 0.0), abs(n.z) > 0.9);
    let tangent = normalize(cross(reference, n));
    let rotation = f32((u32(position.x) * 13u + u32(position.y) * 7u) & 15u) * 0.39269908;
    return Hemisphere(tangent, cross(n, tangent), n, rotation);
}

fn hemisphere_ray(basis: Hemisphere, index: u32, count: u32) -> vec3<f32> {
    // Cosine-weighted hemisphere. The PDF cancels the receiver cosine and 1/pi.
    let fraction = (f32(index) + 0.5) / f32(count);
    let angle = basis.rotation + 2.3999632 * f32(index);
    return (basis.tangent * cos(angle) + basis.bitangent * sin(angle)) * sqrt(fraction)
        + basis.normal * sqrt(1.0 - fraction);
}

fn ray_falloff(distance: f32) -> f32 {
    return 1.0 - smoothstep(0.0, settings.indirect.x, distance);
}

@fragment
fn trace_indirect(@builtin(position) position: vec4<f32>) -> TraceOutput {
    let uv = position.xy / settings.indirect_buffer.xy;
    let pixel = address(uv);
    let sample = nearest_sample(pixel);
    let n = indirect_normal(pixel, sample);
    let receives_bounce = settings.indirect.z > 0.0 && any(diffuse_response(pixel, sample) > vec3<f32>(0.0));
    let receives_occlusion = settings.indirect.w > 0.0 && any(ambient_at(pixel, sample) > vec3<f32>(0.0));
    if dot(n, n) < 0.5 || (!receives_bounce && !receives_occlusion) {
        return TraceOutput(vec4<f32>(0.0), vec4<f32>(0.0));
    }
    let center_uv = (vec2<f32>(pixel) + 0.5) / settings.extents.xy;
    let origin = point(center_uv, scene_depth(pixel));
    return indirect_from(position, origin, n, receives_bounce);
}

fn indirect_from(position: vec4<f32>, origin: vec3<f32>, n: vec3<f32>, receives_bounce: bool) -> TraceOutput {
    let basis = hemisphere(n, position.xy);
    let count = u32(settings.indirect_buffer.z);
    var bounce = vec3<f32>(0.0);
    var obscured = 0.0;
    for (var index = 0u; index < count; index += 1u) {
        let ray = hemisphere_ray(basis, index, count);
        let hit = trace_ray(origin, n, ray,
            vec3<f32>(settings.indirect.xy, settings.indirect_buffer.w), true);
        if !hit.hit {
            continue;
        }
        let falloff = ray_falloff(hit.distance);
        obscured += falloff;
        if receives_bounce {
            let source = address(hit.uv);
            let sender = indirect_normal(source, nearest_sample(source));
            let facing = smoothstep(0.0, 0.35, dot(sender, -ray));
            bounce += textureLoad(radiance, source, 0).rgb * (facing * falloff);
        }
    }
    return TraceOutput(
        vec4<f32>(bounce, obscured) / f32(count),
        vec4<f32>(encode_screen_normal(n), log2(origin.z), 1.0),
    );
}

struct LightingPair {
    @location(0) specular: vec4<f32>,
    @location(1) specular_guide: vec4<f32>,
    @location(2) diffuse: vec4<f32>,
    @location(3) diffuse_guide: vec4<f32>,
}

// The two traces use the same sample grid and the full packed layout.
// Skip invalid pixels before reconstructing their camera-space position.
@fragment
fn trace_shared(@builtin(position) position: vec4<f32>) -> LightingPair {
    let pixel = address(position.xy / settings.extents.zw);
    let sample = nearest_sample(pixel);
    let data = textureLoad(surfaces, pixel, sample);
    let material = textureLoad(factors, pixel, sample);
    let surface = reflection_surface(data);
    let n = diffuse_normal(data);
    let bounce = settings.indirect.z > 0.0 && any(full_response(material) > vec3<f32>(0.0));
    let ambient = unpack_ambient(data.w | (material.w << 16u));
    let occlusion = settings.indirect.w > 0.0 && any(ambient > vec3<f32>(0.0));
    let specular = dot(surface.xyz, surface.xyz) >= 0.5 && surface.w < settings.trace.z;
    let diffuse = dot(n, n) >= 0.5 && (bounce || occlusion);
    var a: TraceOutput;
    var b: TraceOutput;
    if specular || diffuse {
        let center = (vec2<f32>(pixel) + 0.5) / settings.extents.xy;
        let origin = point(center, scene_depth(pixel));
        if specular {
            a = reflect_from(surface, origin);
        }
        if diffuse {
            b = indirect_from(position, origin, n, bounce);
        }
    }
    return LightingPair(a.reflection, a.guide, b.reflection, b.guide);
}

fn guide_weight(guide: vec4<f32>, n: vec3<f32>, depth: f32) -> f32 {
    if guide.w <= 0.0 {
        return 0.0;
    }
    let scale = max(settings.indirect.y, depth * 0.02);
    let geometry = 1.0 - smoothstep(0.0, scale, abs(depth - exp2(guide.z)));
    let normal = smoothstep(0.75, 0.95, dot(decode_screen_normal(guide.xy), n));
    return geometry * normal;
}

@fragment
fn denoise_indirect(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(position.xy);
    let guide = textureLoad(indirect_guides, pixel, 0);
    if guide.w <= 0.0 {
        return vec4<f32>(0.0);
    }
    let n = decode_screen_normal(guide.xy);
    let depth = exp2(guide.z);
    let limit = vec2<i32>(settings.indirect_buffer.xy) - 1;
    var total = vec4<f32>(0.0);
    var sum = 0.0;
    for (var y = -1; y <= 1; y += 1) {
        for (var x = -1; x <= 1; x += 1) {
            let at = clamp(pixel + vec2<i32>(x, y), vec2<i32>(0), limit);
            let tap = textureLoad(indirect_guides, at, 0);
            let weight = f32((2 - abs(x)) * (2 - abs(y))) * guide_weight(tap, n, depth);
            total += textureLoad(indirect_light, at, 0) * weight;
            sum += weight;
        }
    }
    return total / max(sum, 1e-5);
}

@fragment
fn simulate_bounce(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = address(position.xy / settings.indirect_buffer.xy);
    let sample = nearest_sample(pixel);
    let n = indirect_normal(pixel, sample);
    if dot(n, n) < 0.5 || all(diffuse_response(pixel, sample) <= vec3<f32>(0.0)) {
        return vec4<f32>(0.0);
    }
    let origin = point((vec2<f32>(pixel) + 0.5) / settings.extents.xy, scene_depth(pixel));
    var basis = hemisphere(n, position.xy);
    basis.rotation += 1.57079633;
    let count = u32(settings.indirect_buffer.z);
    var bounced = vec3<f32>(0.0);
    for (var index = 0u; index < count; index += 1u) {
        let ray = hemisphere_ray(basis, index, count);
        let hit = trace_ray(origin, n, ray,
            vec3<f32>(settings.indirect.xy, settings.indirect_buffer.w), true);
        if !hit.hit {
            continue;
        }
        let source = address(hit.uv);
        let source_sample = nearest_sample(source);
        let source_normal = indirect_normal(source, source_sample);
        let faces_ray = smoothstep(0.0, 0.35, dot(source_normal, -ray));
        if faces_ray <= 0.0 {
            continue;
        }
        let low_limit = vec2<i32>(settings.indirect_buffer.xy) - 1;
        let low_uv = (vec2<f32>(source) + 0.5) / settings.extents.xy;
        let low = clamp(vec2<i32>(low_uv * settings.indirect_buffer.xy), vec2<i32>(0), low_limit);
        let source_depth = view_depth(source, sample_depth(source, source_sample));
        let weight = guide_weight(textureLoad(indirect_guides, low, 0), source_normal, source_depth);
        // Only the first bounce is an input here. The sender's diffuse
        // response turns incoming light into outgoing light for this ray.
        let incident = textureLoad(indirect_light, low, 0).rgb;
        bounced += incident * diffuse_response(source, source_sample)
            * (faces_ray * weight * ray_falloff(hit.distance));
    }
    return vec4<f32>(bounced / f32(count), 0.0);
}

struct DiffuseGather {
    base: vec2<i32>,
    limit: vec2<i32>,
    fraction: vec2<f32>,
    depth: f32,
    normal: vec3<f32>,
}

fn diffuse_gather(position: vec2<f32>, sample: u32, n: vec3<f32>) -> DiffuseGather {
    let pixel = vec2<i32>(position);
    let depth = view_depth(pixel, sample_depth(pixel, sample));
    let site = position / settings.extents.xy * settings.indirect_buffer.xy - 0.5;
    return DiffuseGather(vec2<i32>(floor(site)), vec2<i32>(settings.indirect_buffer.xy) - 1, fract(site), depth, n);
}

fn tap_weight(gather: DiffuseGather, offset: vec2<i32>, at: vec2<i32>) -> f32 {
    let bilinear = select(1.0 - gather.fraction, gather.fraction, offset != vec2<i32>(0));
    let guide = textureLoad(indirect_guides, at, 0);
    return bilinear.x * bilinear.y * guide_weight(guide, gather.normal, gather.depth);
}

fn diffuse_tap(gather: DiffuseGather, offset: vec2<i32>) -> vec4<f32> {
    let at = clamp(gather.base + offset, vec2<i32>(0), gather.limit);
    return textureLoad(indirect_light, at, 0) * tap_weight(gather, offset, at);
}

// The caller specializes the metadata layout. Keep the four independent
// taps in the same accumulation order as the general bounce path.
fn single_bounce_delta(position: vec2<f32>, sample: u32, compact: bool) -> vec3<f32> {
    let pixel = vec2<i32>(position);
    let data = textureLoad(surfaces, pixel, sample);
    if (data.z & 32768u) == 0u {
        return vec3<f32>(0.0);
    }
    let material = textureLoad(factors, pixel, sample);
    var response: vec3<f32>;
    if compact {
        response = compact_response(data);
    } else {
        response = full_response(material);
    }
    response *= settings.indirect.z;
    let high = select(material.w, material.x, compact);
    let ambient = unpack_ambient(data.w | (high << 16u)) * settings.indirect.w;
    if all(response == vec3<f32>(0.0)) && all(ambient == vec3<f32>(0.0)) {
        return vec3<f32>(0.0);
    }
    let gather = diffuse_gather(position, sample, unpack_screen_normal(data.y));
    let light = diffuse_tap(gather, vec2<i32>(0, 0))
        + diffuse_tap(gather, vec2<i32>(1, 0))
        + diffuse_tap(gather, vec2<i32>(0, 1))
        + diffuse_tap(gather, vec2<i32>(1, 1));
    return light.rgb * response - ambient * clamp(light.a, 0.0, 1.0);
}

@fragment
fn composite_diffuse_samples(@builtin(position) position: vec4<f32>, @builtin(sample_index) sample: u32) -> @location(0) vec4<f32> {
    return sample_delta(position.xy, sample, single_bounce_delta(position.xy, sample, true));
}

@fragment
fn composite_reflected_samples(@builtin(position) position: vec4<f32>, @builtin(sample_index) sample: u32) -> @location(0) vec4<f32> {
    let delta = reflection_delta(position.xy, sample) + single_bounce_delta(position.xy, sample, false);
    return sample_delta(position.xy, sample, delta);
}

fn indirect_delta(position: vec2<f32>, sample: u32) -> vec3<f32> {
    let pixel = vec2<i32>(position);
    let n = indirect_normal(pixel, sample);
    if dot(n, n) < 0.5 {
        return vec3<f32>(0.0);
    }
    let response = diffuse_response(pixel, sample) * settings.indirect.z;
    let ambient = ambient_at(pixel, sample) * settings.indirect.w;
    if all(response == vec3<f32>(0.0)) && all(ambient == vec3<f32>(0.0)) {
        return vec3<f32>(0.0);
    }
    let gather = diffuse_gather(position, sample, n);
    var gathered = vec4<f32>(0.0);
    var bounced = vec3<f32>(0.0);
    for (var index = 0; index < 4; index += 1) {
        let offset = vec2<i32>(index & 1, index >> 1);
        let at = clamp(gather.base + offset, vec2<i32>(0), gather.limit);
        let weight = tap_weight(gather, offset, at);
        gathered += textureLoad(indirect_light, at, 0) * weight;
        if settings.reflection.y > 0.0 {
            bounced += textureLoad(indirect_bounce, at, 0).rgb * weight;
        }
    }
    return (gathered.rgb + bounced * settings.reflection.y) * response
        - ambient * clamp(gathered.a, 0.0, 1.0);
}
