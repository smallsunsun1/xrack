struct Settings {
    depth_mapping: ClipDepthMapping,
    // Sampling radius, self-shadow bias, number of samples and dither flag.
    options: vec4<f32>,
    softening: vec4<f32>,
}

@group(0) @binding(0) var depth_buffer: texture_depth_2d;
@group(0) @binding(1) var<uniform> settings: Settings;

struct OcclusionSamples {
    size: vec2<u32>,
    padding: vec2<u32>,
    samples: array<vec2<f32>>,
}

@group(0) @binding(2) var<storage, read_write> output_samples: OcclusionSamples;
@group(0) @binding(3) var<storage, read> input_samples: OcclusionSamples;

fn spatial_noise(pixel: vec2<i32>) -> u32 {
    var hash = u32(pixel.x) * 0x9e3779b9u ^ u32(pixel.y) * 0x85ebca6bu;
    hash = (hash ^ (hash >> 16u)) * 0x7feb352du;
    hash = (hash ^ (hash >> 15u)) * 0x846ca68bu;
    return hash ^ (hash >> 16u);
}

fn orthographic() -> bool {
    return settings.depth_mapping.distances.z > 0.5;
}

fn view_point(pixel: vec2<i32>, size: vec2<i32>, depth: f32) -> vec3<f32> {
    let uv = (vec2<f32>(pixel) + 0.5) / vec2<f32>(size);
    return view_point_from_clip(settings.depth_mapping, uv, depth);
}

fn delta(pixel: vec2<i32>, size: vec2<i32>, center: vec3<f32>) -> vec3<f32> {
    let at = clamp(pixel, vec2<i32>(0), size - 1);
    let z = textureLoad(depth_buffer, at, 0);
    return view_point(at, size, z) - center;
}

fn evaluate(pixel: vec2<i32>, size: vec2<i32>) -> vec2<f32> {
    let depth = textureLoad(depth_buffer, pixel, 0);
    if is_clear_clip_depth(depth) {
        return vec2<f32>(0.0);
    }
    let center = view_point(pixel, size, depth);
    let left = delta(pixel - vec2<i32>(1, 0), size, center);
    let right = delta(pixel + vec2<i32>(1, 0), size, center);
    let up = delta(pixel - vec2<i32>(0, 1), size, center);
    let down = delta(pixel + vec2<i32>(0, 1), size, center);
    // Avoid using the far side of a depth discontinuity to build a normal.
    let dx = select(-left, right, dot(right, right) <= dot(left, left) || pixel.x == 0);
    let dy = select(-up, down, dot(down, down) <= dot(up, up) || pixel.y == 0);
    let facing = cross(dx, dy);
    if dot(facing, facing) <= 1e-20 {
        return vec2<f32>(0.0, center.z);
    }
    let n = normalize(facing);
    let radius = settings.options.x;
    var pixel_radius = radius * settings.depth_mapping.lens.xy * vec2<f32>(size) * 0.5
        / select(max(center.z, 1e-6), 1.0, orthographic());
    if MATRIX_CLIP_PROJECTION {
        let mapping = settings.depth_mapping;
        let clip = matrix_clip_from_view(mapping, center);
        let ndc = clip.xy / clip.w;
        let dx = mapping.view_to_clip[0].xyz - ndc.x * mapping.view_to_clip[3].xyz;
        let dy = mapping.view_to_clip[1].xyz - ndc.y * mapping.view_to_clip[3].xyz;
        pixel_radius = radius * vec2<f32>(length(dx), length(dy)) * vec2<f32>(size) * (0.5 / clip.w);
    }
    let extent = clamp(pixel_radius, vec2<f32>(1.0), vec2<f32>(64.0));
    // Keep the original spiral when dithering is disabled. The optional
    // per-pixel phase is static, so cached views do not shimmer.
    var angle = f32((u32(pixel.x) * 13u + u32(pixel.y) * 7u) & 7u) * 0.7853982;
    var phase = 0.5;
    if settings.options.w > 0.0 {
        let noise = spatial_noise(pixel);
        angle = f32(noise >> 8u) * (6.28318531 / 16777216.0);
        phase = (f32(noise & 255u) + 0.5) / 256.0;
    }
    let samples = u32(settings.options.z);
    var obscurance = 0.0;
    for (var i = 0u; i < samples; i += 1u) {
        let theta = angle + f32(i) * 2.3999632;
        let r = (0.22 + 0.78 * (f32(i) + phase) / f32(samples)) * extent;
        let step = vec2<i32>(round(vec2<f32>(cos(theta), sin(theta)) * r));
        let at = pixel + step;
        if all(step == vec2<i32>(0)) || any(at < vec2<i32>(0)) || any(at >= size) {
            continue;
        }
        let z = textureLoad(depth_buffer, at, 0);
        if is_clear_clip_depth(z) {
            continue;
        }
        let difference = (view_point(at, size, z) - center) / radius;
        let length_squared = dot(difference, difference);
        if length_squared <= 1e-12 || length_squared >= 1.0 {
            continue;
        }
        let hemisphere = max(dot(n, difference) - settings.options.y / radius, 0.0)
            * inverseSqrt(length_squared);
        let falloff = 1.0 - length_squared;
        obscurance += hemisphere * falloff * falloff;
    }
    return vec2<f32>(clamp(obscurance * (3.0 / f32(samples)), 0.0, 1.0), center.z);
}

@compute @workgroup_size(8, 8)
fn compute(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(depth_buffer);
    let pixel = id.xy + vec2<u32>(settings.softening.yz);
    if any(pixel >= size) {
        return;
    }
    if all(id.xy == vec2<u32>(0u)) {
        output_samples.size = size;
        output_samples.padding = vec2<u32>(0u);
    }
    output_samples.samples[pixel.y * size.x + pixel.x] = evaluate(vec2<i32>(pixel), vec2<i32>(size));
}

@compute @workgroup_size(8, 8)
fn soften(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = input_samples.size;
    if any(id.xy >= size) {
        return;
    }
    if all(id.xy == vec2<u32>(0u)) {
        output_samples.size = size;
    }
    let index = id.y * size.x + id.x;
    let center = input_samples.samples[index];
    if center.y <= 0.0 {
        output_samples.samples[index] = center;
        return;
    }
    let amount = settings.softening.x;
    let support = 1.5 + 1.5 * amount;
    let radius = i32(ceil(support)) - 1;
    let tolerance = max(settings.options.x * 0.22, center.y * 0.003);
    var sum = 0.0;
    var weights = 0.0;
    for (var y = -radius; y <= radius; y += 1) {
        for (var x = -radius; x <= radius; x += 1) {
            let tap = vec2<i32>(id.xy) + vec2<i32>(x, y);
            if any(tap < vec2<i32>(0)) || any(vec2<u32>(tap) >= size) {
                continue;
            }
            let sample = input_samples.samples[u32(tap.y) * size.x + u32(tap.x)];
            if sample.y <= 0.0 {
                continue;
            }
            let depth_weight = 1.0 - smoothstep(0.0, tolerance, abs(sample.y - center.y));
            let kernel = (support - f32(abs(x))) * (support - f32(abs(y)));
            let weight = kernel * depth_weight;
            sum += sample.x * weight;
            weights += weight;
        }
    }
    output_samples.samples[index] = vec2<f32>(mix(center.x, sum / weights, amount), center.y);
}

// The AO kernel clamps the radius to 64 pixels. Expand every changed 16x16
// tile by four tiles per side, including changes outside the visible scissor.
@group(0) @binding(4) var<storage,read_write> previous_depth:array<u32>;
@group(0) @binding(5) var<storage,read_write> affected:array<atomic<u32>>;
var<workgroup> tile_changed:atomic<u32>;
@compute @workgroup_size(8,8)
fn mark_depth(@builtin(global_invocation_id) gid:vec3u,@builtin(local_invocation_index) lane:u32){
    let size=textureDimensions(depth_buffer);
    let valid=settings.softening.w>0.;
    if all(gid.xy<size){
        let i=gid.y*size.x+gid.x;
        let bits=bitcast<u32>(textureLoad(depth_buffer,vec2i(gid.xy),0));
        if valid && previous_depth[i]!=bits {atomicOr(&tile_changed,1u);}
        previous_depth[i]=bits;
    }
    workgroupBarrier();
    if lane!=0u || atomicLoad(&tile_changed)==0u {return;}
    let tile=gid.xy/16u;
    let lo=max(tile,vec2u(4))-4u;
    let hi=min(tile+4u,(size-1u)/16u);
    let stride=(size.x+511u)/512u;
    let start=lo.x>>5u;
    let end=hi.x>>5u;
    let left=0xffffffffu<<(lo.x&31u);
    let right=0xffffffffu>>(31u-(hi.x&31u));
    for(var y=lo.y;y<=hi.y;y+=1u){
        if start==end {atomicOr(&affected[y*stride+start],left&right);}
        else {
            atomicOr(&affected[y*stride+start],left);
            atomicOr(&affected[y*stride+end],right);
        }
    }
}

@compute @workgroup_size(8,8)
fn update_occlusion(@builtin(global_invocation_id) gid:vec3u){
    let size=textureDimensions(depth_buffer);
    let pixel=gid.xy+vec2u(settings.softening.yz);
    if any(pixel>=size){return;}
    if all(gid.xy==vec2u(0u)){output_samples.size=size;}
    let tile=pixel/16u;
    let word=tile.y*((size.x+511u)/512u)+(tile.x>>5u);
    if settings.softening.w>0. && (atomicLoad(&affected[word])&(1u<<(tile.x&31u)))==0u {return;}
    output_samples.samples[pixel.y*size.x+pixel.x]=evaluate(vec2i(pixel),vec2i(size));
}
