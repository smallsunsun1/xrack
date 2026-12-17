// A square box filter with a dynamic radius. Buffer 0 contains the extent
// and the radius. Buffers 1 and 2 must hold width * height scalar values.
struct Parameters {
    extent: vec2u,
    radius: i32,
}
@group(0) @binding(0) var<uniform> params: Parameters;
@group(0) @binding(1) var<storage, read> src: array<f32>;
@group(0) @binding(2) var<storage, read_write> dst: array<f32>;

@compute @workgroup_size(8, 8)
fn box_filter(@builtin(global_invocation_id) pixel: vec3u) {
    let extent = params.extent;
    if any(pixel.xy >= extent) { return; }
    let reach = clamp(params.radius, 0, 3);
    var sum = 0.0;
    var count = 0.0;
    for (var dy = -reach; dy <= reach; dy += 1) {
        for (var dx = -reach; dx <= reach; dx += 1) {
            let site = vec2i(pixel.xy) + vec2i(dx, dy);
            if any(site < vec2i(0)) || any(vec2u(site) >= extent) { continue; }
            let v = src[u32(site.y) * extent.x + u32(site.x)];
            if v < 0.0 { continue; }
            sum += v;
            count += 1.0;
        }
    }
    dst[pixel.y * extent.x + pixel.x] = sum / max(count, 1.0);
}
