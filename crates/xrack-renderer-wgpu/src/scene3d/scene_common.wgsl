// The volume uniforms follow the camera and material fog settings.
struct FogVolume {
    center_density: vec4<f32>,
    half_size_shape: vec4<f32>,
    // Linear color and noise modulation amount.
    color: vec4<f32>,
    // World Y at clear and dense endpoints, inverse span, enabled.
    height: vec4<f32>,
    local_x: vec4<f32>,
    local_y: vec4<f32>,
    local_z: vec4<f32>,
    // Periodic noise offset and reciprocal world period.
    noise: vec4<f32>,
}

struct Globals {
    clip0: vec4<f32>,
    clip1: vec4<f32>,
    clip2: vec4<f32>,
    clip3: vec4<f32>,
    sections: array<vec4<f32>, 6>,
    section_meta: vec4<u32>,
    section_ranges: array<vec4<u32>, 2>,
    eye: vec4<f32>,
    view_depth: vec4<f32>,
    // Linear fog RGB and overall density.
    fog: vec4<f32>,
    // Near depth, reciprocal depth span, depth curve, transmission curve (0 disables).
    fog_depth: vec4<f32>,
    // Clear world Y, reciprocal signed height span, height curve.
    fog_height: vec4<f32>,
    oit_depth_scale: f32,
    specular_aa: f32,
    background_alpha: f32,
    // 0 for conventional depth, 1 for oblique planes, 2 for an authored matrix.
    oblique_depth: f32,
    // Strength, radius and full-resolution target size.
    ao: vec4<f32>,
    // Lateral clip scales and offsets.
    lens: vec4<f32>,
    // RGB clear color and skybox-enable flag.
    volume_background: vec4<f32>,
    // Near depth, far depth, number of visible volumes, density sample budget.
    volume_clip_count: vec4<f32>,
    // Scattering strength, Henyey-Greenstein asymmetry, and ray sample budget.
    volume_lighting: vec4<f32>,
    volumes: array<FogVolume, 8>,
    camera_right: vec4<f32>,
    camera_up: vec4<f32>,
    custom_viewer: vec4<f32>,
    custom_inverse_clip: array<vec4<f32>, 4>,
    augment_parameters: vec3<f32>,
    material_debug: u32,
    augment_texture_flags: vec4<u32>,
}

fn mesh_section_distance(world: vec3<f32>, rank: u32) -> f32 {
    var distance = 0.0;
    for (var index = 0u; index < globals.section_meta.x; index++) {
        let range = globals.section_ranges[index / 4u][index % 4u];
        if range == 0u || (rank >= (range & 65535u) && rank <= range >> 16u) {
            distance = min(distance, dot(globals.sections[index], vec4<f32>(world, 1.0)));
        }
    }
    return distance;
}

fn mesh_clip_from_world(world: vec4<f32>) -> vec4<f32> {
    return  vec4<f32>(
        dot(globals.clip0, world),
        dot(globals.clip1, world),
        dot(globals.clip2, world),
        dot(globals.clip3, world),
    );
}

fn linear_to_srgb(color: vec3<f32>) -> vec3<f32> {
    return select(color * 12.92, 1.055 * pow(color, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055), color > vec3<f32>(0.0031308));
}

fn target_color(color: vec4<f32>) -> vec4<f32> {
    if ENCODE_SRGB {
        return vec4(linear_to_srgb(clamp(color.rgb, vec3<f32>(0.0), vec3<f32>(1.0))), color.a);
    }
    return color;
}

fn fresnel_edge(cosine: f32) -> f32 {
    let edge = 1.0 - cosine;
    let square = edge * edge;
    return square * square * edge;
}

fn ggx_scale(nl: f32, nv: f32, nh: f32, alpha2: f32, smith_v: f32) -> f32 {
    let d_denom = nh * nh * (alpha2 - 1.0) + 1.0;
    let distribution = alpha2 / (3.14159265 * d_denom * d_denom);
    let smith_l = sqrt(nl * nl * (1.0 - alpha2) + alpha2);
    let visibility = 0.5 / max(nl * smith_v + nv * smith_l, 0.00001);
    return distribution * visibility;
}
