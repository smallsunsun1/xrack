// InstanceVertex is 18 words. Read the three affine rows directly from
// the full draw stream, before visibility compaction or material sorting.
struct Query {
    origin: vec3f, distance: f32,
    direction: vec3f, count: u32,
    low: vec4f, high: vec4f,
}
@group(0) @binding(0) var<storage, read> rows: array<f32>;
@group(0) @binding(1) var<storage, read> ray: Query;
@group(0) @binding(2) var<storage, read_write> candidates: array<atomic<u32>>;

@compute @workgroup_size(64)
fn screen_instances(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= ray.count { return; }
    var near = 0.0;
    var far = ray.distance;
    for (var axis = 0u; axis < 3u; axis++) {
        let p = id.x * 18u + axis * 4u;
        let basis = vec3f(rows[p], rows[p+1u], rows[p+2u]);
        let a = basis * ray.low.xyz;
        let b = basis * ray.high.xyz;
        let t = rows[p+3u];
        let offset = t - ray.origin[axis];
        // Inflate rather than discard hits near faces or parallel slabs.
        let pad = 0.00001 * (1.0 + abs(t) + abs(ray.origin[axis]) +
                              dot(max(abs(a), abs(b)), vec3f(1.0)));
        let lo = offset + dot(min(a,b), vec3f(1.0)) - pad;
        let hi = offset + dot(max(a,b), vec3f(1.0)) + pad;
        let d = ray.direction[axis];
        if d == 0.0 {
            if lo > 0.0 || hi < 0.0 { return; }
        } else {
            near = max(near, min(lo/d, hi/d));
            far = min(far, max(lo/d, hi/d));
            if near > far { return; }
        }
    }
    atomicOr(&candidates[id.x / 32u], 1u << (id.x % 32u));
}
