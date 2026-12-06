struct Projection {
    right: vec4f,
    down: vec4f,
    origin: vec4f,
    appearance: vec4f,
    sections: array<vec4f, 6>,
    section_meta: vec4u,
    section_ranges: array<vec4<u32>, 2>,
}

@group(0) @binding(0) var<uniform> projection: Projection;
@group(0) @binding(1) var panel: texture_2d<f32>;
@group(0) @binding(2) var panel_sampler: sampler;

struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> Vertex {
    let uv = array(vec2f(0, 0), vec2f(1, 0), vec2f(0, 1),
                   vec2f(0, 1), vec2f(1, 0), vec2f(1, 1))[index];
    return Vertex(projection.origin + uv.x * projection.right + uv.y * projection.down, uv);
}

fn outside_section(uv: vec2f) -> bool {
    for (var index = 0u; index < projection.section_meta.x; index++) {
        if dot(projection.sections[index].xyz, vec3f(uv, 1.0)) < 0.0 {
            return true;
        }
    }
    return false;
}

@fragment
fn fragment(in: Vertex) -> @location(0) vec4f {
    if outside_section(in.uv) {
        discard;
    }
    let color = textureSampleLevel(panel, panel_sampler, in.uv, 0.0);
    let srgb = clamp(color.rgb / max(color.a, 1e-6), vec3f(0), vec3f(1));
    let linear = select(srgb / 12.92, pow((srgb + 0.055) / 1.055, vec3f(2.4)),
                        srgb > vec3f(0.04045));
    let opacity = color.a * projection.appearance.x;
    return vec4f(linear * opacity, opacity);
}

@fragment
fn coverage(in: Vertex) -> @location(0) vec4f {
    if projection.appearance.x < 1.0
        || outside_section(in.uv)
        || textureSampleLevel(panel, panel_sampler, in.uv, 0.0).a < 0.996 {
        discard;
    }
    return vec4f(0);
}
