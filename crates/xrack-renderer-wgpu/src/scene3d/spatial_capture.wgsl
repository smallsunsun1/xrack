struct Projection {
    right: vec4f,
    down: vec4f,
    origin: vec4f,
    section: vec4f,
}

@group(0) @binding(0) var<uniform> projection: Projection;
@group(0) @binding(1) var panel: texture_2d<f32>;
@group(0) @binding(2) var panel_sampler: sampler;

struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) section: f32,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> Vertex {
    let uv = array(vec2f(0, 0), vec2f(1, 0), vec2f(0, 1),
                   vec2f(0, 1), vec2f(1, 0), vec2f(1, 1))[index];
    return Vertex(projection.origin + uv.x * projection.right + uv.y * projection.down, uv,
        dot(projection.section.xyz, vec3f(uv, 1.0)));
}

@fragment
fn fragment(in: Vertex) -> @location(0) vec4f {
    if in.section < 0.0 {
        discard;
    }
    let color = textureSampleLevel(panel, panel_sampler, in.uv, 0.0);
    let srgb = clamp(color.rgb / max(color.a, 1e-6), vec3f(0), vec3f(1));
    let linear = select(srgb / 12.92, pow((srgb + 0.055) / 1.055, vec3f(2.4)),
                        srgb > vec3f(0.04045));
    return vec4f(linear * color.a, color.a);
}

@fragment
fn coverage(in: Vertex) -> @location(0) vec4f {
    if in.section < 0.0 || textureSampleLevel(panel, panel_sampler, in.uv, 0.0).a < 0.996 {
        discard;
    }
    return vec4f(0);
}
