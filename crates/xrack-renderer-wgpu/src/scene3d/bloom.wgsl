@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;
struct HighlightOptions {
    extract: vec4<f32>,
    bleed: vec4<f32>,
}

@group(0) @binding(2) var<uniform> options: HighlightOptions;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> VertexOut {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return VertexOut(vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0), uv);
}

fn radiance_from(input_image: texture_2d<f32>, uv: vec2f) -> vec3f {
    return textureSampleLevel(input_image, source_sampler, uv, 0.0).rgb;
}

// A hardware sampler can round a filtered RGBA16F result back to half.
// At an exact 2:1 reduction all taps lie on a quarter-texel grid. Gather
// the footprint without filtering and apply the XRS shared-memory mix
// in the same order on both paths.
fn mix_footprint(t: vec4f, f: vec2f) -> f32 {
    let row = mix(t.wx, t.zy, vec2f(f.x));
    return mix(row.x, row.y, f.y);
}
fn quarter_radiance(input_image: texture_2d<f32>, uv: vec2f) -> vec3f {
    let dims = vec2f(textureDimensions(input_image));
    let q = round(uv * dims * 4.0 - 2.0) * 0.25;
    let base = floor(q);
    let f = q - base;
    let center = (base + 1.0) / dims;
    return vec3f(
        mix_footprint(textureGather(0, input_image, source_sampler, center), f),
        mix_footprint(textureGather(1, input_image, source_sampler, center), f),
        mix_footprint(textureGather(2, input_image, source_sampler, center), f));
}
fn reduction_radiance(input_image: texture_2d<f32>, uv: vec2f) -> vec3f {
    if all((textureDimensions(input_image) & vec2u(1)) == vec2u(0)) {
        return quarter_radiance(input_image, uv);
    }
    return radiance_from(input_image, uv);
}
fn radiance(uv: vec2f) -> vec3f {
    return quarter_radiance(source, uv);
}

fn highlight(color: vec3<f32>) -> vec3<f32> {
    return highlight_with(color, options);
}

fn highlight_with(color: vec3f, settings: HighlightOptions) -> vec3f {
    if settings.bleed.y != 0.0 {
        return min(vec3<f32>(settings.extract.z),
            max(color - vec3<f32>(settings.extract.x), vec3<f32>(0.0)) * settings.extract.w);
    }
    let brightness = dot(color, vec3<f32>(0.2126, 0.7152, 0.0722));
    let threshold = settings.extract.x;
    let knee = max(settings.extract.y, 0.0001);
    let soft = clamp(brightness - threshold + knee, 0.0, 2.0 * knee);
    let highlight = max(brightness - threshold, soft * soft / (4.0 * knee));
    let contribution = min(settings.extract.z, mix(highlight, brightness, settings.bleed.x) * settings.extract.w);
    return color * (contribution / max(brightness, 0.0001));
}

struct HighlightSamples {
    a: vec3f, b: vec3f, c: vec3f, d: vec3f,
}

fn highlight_samples(position: vec4f, uv: vec2f) -> HighlightSamples {
    // An exact 2:1 reduction samples four texel centers. Interpolated UVs
    // can drift across a center and blend a neighbor before thresholding.
    // Odd extents still need the normalized sampling path below.
    if all((textureDimensions(source) & vec2u(1)) == vec2u(0)) {
        let p = vec2i(position.xy) * 2;
        return HighlightSamples(textureLoad(source, p, 0).rgb,
            textureLoad(source, p + vec2i(1, 1), 0).rgb,
            textureLoad(source, p + vec2i(1, 0), 0).rgb,
            textureLoad(source, p + vec2i(0, 1), 0).rgb);
    }
    let d = 0.5 / vec2f(textureDimensions(source));
    return HighlightSamples(radiance_from(source, uv - d), radiance_from(source, uv + d),
        radiance_from(source, uv + vec2f(d.x, -d.y)), radiance_from(source, uv + vec2f(-d.x, d.y)));
}

fn highlight_average(s: HighlightSamples, settings: HighlightOptions) -> vec4f {
    let color = highlight_with(s.a, settings) + highlight_with(s.b, settings)
        + highlight_with(s.c, settings) + highlight_with(s.d, settings);
    return vec4f(color * 0.25, 1.0);
}

fn bloom_color(s: HighlightSamples) -> vec4f {
    return highlight_average(s, options);
}

@fragment
fn extract(vertex: VertexOut) -> @location(0) vec4f {
    return bloom_color(highlight_samples(vertex.position, vertex.uv));
}

fn reduce_filter(input_image: texture_2d<f32>, uv: vec2f) -> vec4f {
    let d = 0.75 / vec2<f32>(textureDimensions(input_image));
    let corners = reduction_radiance(input_image, uv - d) + reduction_radiance(input_image, uv + d)
        + reduction_radiance(input_image, uv + vec2<f32>(d.x, -d.y)) + reduction_radiance(input_image, uv + vec2<f32>(-d.x, d.y));
    return vec4<f32>(corners * 0.1875 + reduction_radiance(input_image, uv) * 0.25, 1.0);
}

@fragment
fn reduce(vertex: VertexOut) -> @location(0) vec4f {
    return reduce_filter(source, vertex.uv);
}

fn reduce_high_filter(input_image: texture_2d<f32>, uv: vec2f) -> vec4f {
    let d = 1.5 / vec2<f32>(textureDimensions(input_image));
    let x = vec2<f32>(d.x, 0.0);
    let y = vec2<f32>(0.0, d.y);
    let corners = reduction_radiance(input_image, uv - d) + reduction_radiance(input_image, uv + d) + reduction_radiance(input_image, uv + x - y) + reduction_radiance(input_image, uv - x + y);
    let edges = reduction_radiance(input_image, uv - x) + reduction_radiance(input_image, uv + x) + reduction_radiance(input_image, uv - y) + reduction_radiance(input_image, uv + y);
    let inner = reduction_radiance(input_image, uv - d * 0.5) + reduction_radiance(input_image, uv + d * 0.5)
        + reduction_radiance(input_image, uv + (x - y) * 0.5) + reduction_radiance(input_image, uv + (y - x) * 0.5);
    return vec4<f32>(corners * 0.03125 + edges * 0.0625 + (inner + reduction_radiance(input_image, uv)) * 0.125, 1.0);
}

@fragment
fn reduce_high(vertex: VertexOut) -> @location(0) vec4f {
    return reduce_high_filter(source, vertex.uv);
}

fn expanded(input_image: texture_2d<f32>, uv: vec2f) -> vec3<f32> {
    let d = 1.0 / vec2<f32>(textureDimensions(input_image));
    let x = vec2<f32>(d.x, 0.0);
    let y = vec2<f32>(0.0, d.y);
    let corners = radiance_from(input_image, uv - d) + radiance_from(input_image, uv + d) + radiance_from(input_image, uv + x - y) + radiance_from(input_image, uv - x + y);
    let edges = radiance_from(input_image, uv - x) + radiance_from(input_image, uv + x) + radiance_from(input_image, uv - y) + radiance_from(input_image, uv + y);
    return (corners + edges * 2.0 + radiance_from(input_image, uv) * 4.0) * 0.0625;
}

fn expand_filter(input_image: texture_2d<f32>, uv: vec2f) -> vec4f {
    // Mix with the target level at unit gain, including uniform highlights.
    return vec4<f32>(expanded(input_image, uv) * 0.67, 0.67);
}

@fragment
fn expand(vertex: VertexOut) -> @location(0) vec4f {
    return expand_filter(source, vertex.uv);
}

fn expand_only_filter(input_image: texture_2d<f32>, uv: vec2f) -> vec4f {
    return vec4<f32>(expanded(input_image, uv), 1.0);
}

@fragment
fn expand_only(vertex: VertexOut) -> @location(0) vec4f {
    return expand_only_filter(source, vertex.uv);
}
