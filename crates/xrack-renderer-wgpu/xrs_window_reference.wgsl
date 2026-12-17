// Independent, manually optimized control used only by the window benchmark.
// It shares the production shader's bindings. The center of the image uses
// explicit rows and unchecked offsets. The perimeter keeps the original order.
override BENCH_RADIUS: i32 = 1;

struct FilterState {
    index: i32,
    pitch: i32,
    support: f32,
    tolerance: f32,
    depth: f32,
}

fn weighted_tap(state: FilterState, x: i32, y: i32) -> vec2f {
    let index = state.index + y * state.pitch + x;
    let sample = input_samples.samples[u32(index)];
    if sample.y <= 0.0 { return vec2f(0.0); }
    let depth = 1.0 - smoothstep(0.0, state.tolerance, abs(sample.y - state.depth));
    let spatial = (state.support - f32(abs(x))) * (state.support - f32(abs(y)));
    let weight = spatial * depth;
    return vec2f(sample.x * weight, weight);
}

fn horizontal_row(state: FilterState, previous: vec2f, y: i32) -> vec2f {
    var pair = previous;
    if BENCH_RADIUS == 2 { pair += weighted_tap(state, -2, y); }
    pair += weighted_tap(state, -1, y);
    pair += weighted_tap(state, 0, y);
    pair += weighted_tap(state, 1, y);
    if BENCH_RADIUS == 2 { pair += weighted_tap(state, 2, y); }
    return pair;
}

@compute @workgroup_size(8, 8)
fn manual_soften(@builtin(global_invocation_id) id: vec3u) {
    let size = input_samples.size;
    if any(id.xy >= size) { return; }
    if all(id.xy == vec2u(0u)) { output_samples.size = size; }
    let index = id.y * size.x + id.x;
    let center = input_samples.samples[index];
    if center.y <= 0.0 {
        output_samples.samples[index] = center;
        return;
    }
    let amount = settings.softening.x;
    let support = 1.5 + 1.5 * amount;
    let radius = i32(ceil(support)) - 1;
    let state = FilterState(i32(index), i32(size.x), support,
        max(settings.options.x * 0.22, center.y * 0.003), center.y);
    var pair = vec2f(0.0);
    let r = vec2u(u32(BENCH_RADIUS));
    if radius == BENCH_RADIUS && all(id.xy >= r) && all(id.xy + r < size) {
        if BENCH_RADIUS == 2 { pair = horizontal_row(state, pair, -2); }
        pair = horizontal_row(state, pair, -1);
        pair = horizontal_row(state, pair, 0);
        pair = horizontal_row(state, pair, 1);
        if BENCH_RADIUS == 2 { pair = horizontal_row(state, pair, 2); }
    } else {
        for (var y = -radius; y <= radius; y += 1) {
            for (var x = -radius; x <= radius; x += 1) {
                let tap = vec2i(id.xy) + vec2i(x, y);
                if any(tap < vec2i(0)) || any(vec2u(tap) >= size) { continue; }
                pair += weighted_tap(state, x, y);
            }
        }
    }
    output_samples.samples[index] = vec2f(mix(center.x, pair.x / pair.y, amount), center.y);
}
